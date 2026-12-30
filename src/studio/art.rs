use super::catalog::{directory, fd_path, open_directory, pin, Stamp};
use super::recipe::Theme;
use std::env;
use std::fmt::Write as _;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{ErrorKind, IsTerminal, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus, Stdio};
use std::str::FromStr;

const MAX_INPUT: u64 = 16 << 20;
const MAX_OUTPUT: usize = 11 + 32 * 20 * 3;
const DECODER: &str = include_str!("decoder.py");

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Wallpaper {
    Bundled(Theme),
    Local(AssetId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AssetId(String);

impl FromStr for Wallpaper {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if let Ok(theme) = value.parse() {
            return Ok(Self::Bundled(theme));
        }
        if let Some((sum, "png" | "jpg")) = value
            .strip_prefix("local-")
            .and_then(|s| s.rsplit_once('-'))
        {
            if valid_digest(sum) {
                return Ok(Self::Local(AssetId(value.into())));
            }
        }
        Err("invalid wallpaper; expected a bundled name or managed asset ID".into())
    }
}

impl Wallpaper {
    pub(crate) fn token(&self) -> &str {
        match self {
            Self::Bundled(theme) => theme.as_str(),
            Self::Local(id) => &id.0,
        }
    }

    // Native recovery must resolve its recorded token, not reread a profile
    // that may now point to a different wallpaper.
    pub(crate) fn resolve_token(home: &Path, token: &str) -> Result<PathBuf, String> {
        match token.parse()? {
            Self::Bundled(theme) => crate::wallpaper::image(theme.as_str()),
            Self::Local(id) => {
                load_asset(home, &id)?;
                Ok(home.join(".vela").join("wallpapers").join(id.filename()))
            }
        }
    }

    pub(crate) fn thumbnail(&self, home: &Path) -> Result<Thumbnail, String> {
        let bytes = match self {
            Self::Bundled(theme) => read_source(&crate::wallpaper::image(theme.as_str())?)?,
            Self::Local(id) => load_asset(home, id)?,
        };
        decode(&bytes)
    }
}

impl AssetId {
    fn filename(&self) -> String {
        let extension = &self.0[self.0.len() - 3..];
        format!("{}.{}", self.0, extension)
    }
}

pub(crate) struct PendingImport {
    bytes: Vec<u8>,
    thumbnail: Thumbnail,
}

impl PendingImport {
    pub(crate) fn load(source: &Path) -> Result<Self, String> {
        let bytes = read_source(source)?;
        let thumbnail = decode(&bytes)?;
        Ok(Self { bytes, thumbnail })
    }

    pub(crate) fn thumbnail(&self) -> &Thumbnail {
        &self.thumbnail
    }

    // Only explicit confirmation calls this. Use the exact validated draft
    // bytes even if the original source was edited after the preview.
    pub(crate) fn commit(&self, home: &Path) -> Result<Wallpaper, String> {
        let digest = checksum(&self.bytes)?;
        let id = AssetId(format!("local-{digest}-{}", self.thumbnail.extension));
        let (directory, uid) = asset_directory(home, true)?;
        let dir = fd_path(&directory);
        let target = dir.join(id.filename());
        if existing_asset(&target, uid, &self.bytes)? {
            return Ok(Wallpaper::Local(id));
        }

        let stage = target.with_extension(format!("{}.pending", std::process::id()));
        let mut file = OpenOptions::new()
            .mode(0o600)
            .write(true)
            .create_new(true)
            .open(&stage)
            .map_err(|e| format!("cannot stage wallpaper: {e}"))?;
        let write = file
            .write_all(&self.bytes)
            .and_then(|_| file.set_permissions(fs::Permissions::from_mode(0o400)))
            .and_then(|_| file.sync_all())
            .map_err(|e| format!("cannot write wallpaper: {e}"));
        let published = write.and_then(|()| match fs::hard_link(&stage, &target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                if existing_asset(&target, uid, &self.bytes)? {
                    Ok(())
                } else {
                    Err("managed wallpaper changed while publishing".into())
                }
            }
            Err(e) => Err(format!("cannot publish wallpaper: {e}")),
        });
        if let Err(e) = fs::remove_file(&stage) {
            return Err(match published {
                Ok(()) => format!("wallpaper published but staging cleanup failed: {e}"),
                Err(error) => format!("{error}; staging cleanup failed: {e}"),
            });
        }
        published?;
        File::open(dir)
            .and_then(|dir| dir.sync_all())
            .map_err(|e| format!("wallpaper published but directory sync failed: {e}"))?;
        Ok(Wallpaper::Local(id))
    }
}

fn valid_digest(sum: &str) -> bool {
    sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn existing_asset(path: &Path, uid: u32, expected: &[u8]) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot inspect managed wallpaper: {e}")),
        Ok(_) if read_image(path, Some(uid))? == expected => Ok(true),
        Ok(_) => Err("existing managed wallpaper does not match its ID".into()),
    }
}

fn asset_directory(home: &Path, create: bool) -> Result<(File, u32), String> {
    let pinned = open_directory(home)?;
    let uid = fs::metadata("/proc/self").map_err(|e| e.to_string())?.uid();
    let info = pinned.metadata().map_err(|e| e.to_string())?;
    if home.file_name().is_none() || info.uid() != uid || info.mode() & 0o022 != 0 {
        return Err("managed wallpapers require an owned HOME without shared write access".into());
    }
    let private = |parent: &File, child| {
        let Some(dir) = directory(&fd_path(parent).join(child), create)? else {
            return Err("managed wallpaper store does not exist".into());
        };
        let meta = dir.metadata().map_err(|e| e.to_string())?;
        if meta.uid() != uid || meta.mode() & 0o7777 != 0o700 {
            return Err("managed wallpaper directories must be owned and mode 0700".into());
        }
        Ok::<_, String>(dir)
    };
    let state = private(&pinned, ".vela")?;
    Ok((private(&state, "wallpapers")?, uid))
}

fn load_asset(home: &Path, id: &AssetId) -> Result<Vec<u8>, String> {
    let (dir, uid) = asset_directory(home, false)?;
    let bytes = read_image(&fd_path(&dir).join(id.filename()), Some(uid))?;
    if checksum(&bytes)? != id.0[6..70] {
        return Err("managed wallpaper does not match its ID".into());
    }
    Ok(bytes)
}

fn read_source(path: &Path) -> Result<Vec<u8>, String> {
    let parent = open_directory(path.parent().ok_or("expected an absolute image path")?)?;
    let name = path.file_name().ok_or("expected an image file")?;
    read_image(&fd_path(&parent).join(name), None)
}

fn read_image(path: &Path, owner: Option<u32>) -> Result<Vec<u8>, String> {
    let metadata =
        || fs::symlink_metadata(path).map_err(|e| format!("cannot inspect wallpaper: {e}"));
    let check = |meta: &Metadata| {
        if !meta.is_file() || meta.nlink() != 1 {
            return Err("wallpaper must be a regular file without links");
        }
        if owner.is_some_and(|uid| meta.uid() != uid || meta.mode() & 0o7777 != 0o400) {
            return Err("managed wallpaper must be an owned mode-0400 file");
        }
        if meta.len() == 0 || meta.len() > MAX_INPUT {
            return Err("wallpaper file must be between 1 byte and 16 MiB");
        }
        Ok(Stamp::from(meta))
    };
    let before = metadata()?;
    let stamp = check(&before)?;
    let handle = pin(path, &before)?;
    if check(&handle.metadata().map_err(|e| e.to_string())?)? != stamp
        || check(&metadata()?)? != stamp
    {
        return Err("wallpaper changed while opening".into());
    }
    let mut bytes = Vec::new();
    File::open(fd_path(&handle))
        .and_then(|file| file.take(MAX_INPUT + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("cannot read wallpaper: {e}"))?;
    if bytes.len() as u64 != before.len() || check(&metadata()?)? != stamp {
        return Err("wallpaper changed while reading".into());
    }
    Ok(bytes)
}

fn filter(args: &[&str], bytes: &[u8], max_output: usize) -> Result<(ExitStatus, Vec<u8>), String> {
    let mut child = Command::new("/usr/bin/timeout")
        .args(["--kill-after=1s", "5s"])
        .args(args)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start wallpaper helper: {e}"))?;
    // Both helpers consume stdin before emitting a small fixed response.
    // On a blocked write/read the watchdog closes the pipes.
    let sent = child.stdin.take().unwrap().write_all(bytes);
    let mut output = Vec::new();
    let received = child
        .stdout
        .take()
        .unwrap()
        .take((max_output + 1) as u64)
        .read_to_end(&mut output);
    let status = child
        .wait()
        .map_err(|e| format!("cannot wait for wallpaper helper: {e}"))?;
    if matches!(status.code(), Some(124 | 137)) || status.signal() == Some(9) {
        return Err("wallpaper helper exceeded its time limit".into());
    }
    if status.success() {
        sent.and(received)
            .map_err(|e| format!("wallpaper helper I/O failed: {e}"))?;
        if output.len() > max_output {
            return Err("wallpaper helper returned too much data".into());
        }
    }
    Ok((status, output))
}

fn checksum(bytes: &[u8]) -> Result<String, String> {
    let (status, output) = filter(&["/usr/bin/sha256sum", "-"], bytes, 68)?;
    let hash = std::str::from_utf8(&output)
        .ok()
        .and_then(|text| text.strip_suffix("  -\n"))
        .filter(|sum| status.success() && valid_digest(sum))
        .ok_or("cannot verify wallpaper identity with sha256sum")?;
    Ok(hash.into())
}

pub(crate) struct Thumbnail {
    extension: &'static str,
    width: u32,
    height: u32,
    columns: usize,
    rows: usize,
    pixels: Vec<u8>,
}

fn decode(bytes: &[u8]) -> Result<Thumbnail, String> {
    let (status, output) = filter(
        &["/usr/bin/python3", "-I", "-B", "-c", DECODER],
        bytes,
        MAX_OUTPUT,
    )?;
    if !status.success() {
        return Err(match status.code() {
            Some(3 | 127) => "wallpaper preview and import require /usr/bin/python3 with Pillow",
            _ => "expected a complete static PNG or JPEG within the image size limit",
        }
        .into());
    }
    let [kind, w1, w2, w3, w4, h1, h2, h3, h4, tw, th, pixels @ ..] = output.as_slice() else {
        return Err("invalid wallpaper thumbnail response".into());
    };
    let extension = match kind {
        b'P' => "png",
        b'J' => "jpg",
        _ => return Err("invalid decoded wallpaper format".into()),
    };
    let (width, height) = (
        u32::from_be_bytes([*w1, *w2, *w3, *w4]),
        u32::from_be_bytes([*h1, *h2, *h3, *h4]),
    );
    let (columns, rows) = (*tw as usize, *th as usize);
    if width == 0
        || height == 0
        || width > 8192
        || height > 8192
        || u64::from(width) * u64::from(height) > 16_000_000
        || !(1..=32).contains(&columns)
        || !(1..=20).contains(&rows)
        || pixels.len() != columns * rows * 3
    {
        return Err("invalid wallpaper thumbnail dimensions".into());
    }
    if extension == "jpg" {
        // Pillow can silently fill missing scan data when an early EOI
        // marker is present. Treat libjpeg's corruption warnings as errors.
        let (strict, _) = filter(
            &[
                "/usr/bin/djpeg",
                "-strict",
                "-maxmemory",
                "128m",
                "-maxscans",
                "100",
                "-scale",
                "1/8",
                "-outfile",
                "/dev/null",
            ],
            bytes,
            0,
        )?;
        if !strict.success() {
            return Err(if strict.code() == Some(127) {
                "JPEG preview and import require /usr/bin/djpeg".into()
            } else {
                "expected a complete static JPEG without corrupt scan data".into()
            });
        }
    }
    Ok(Thumbnail {
        extension,
        width,
        height,
        columns,
        rows,
        pixels: pixels.into(),
    })
}

impl Thumbnail {
    pub(crate) fn render(&self, color: bool) -> String {
        let label = if self.extension == "png" { "PNG" } else { "JPEG" };
        let mut result = format!("{label} image: {} x {} pixels\n", self.width, self.height);
        if color {
            for y in (0..self.rows).step_by(2) {
                for x in 0..self.columns {
                    let rgb = |row| {
                        let index = 3 * (row * self.columns + x);
                        &self.pixels[index..index + 3]
                    };
                    let top = rgb(y);
                    let bottom = rgb((y + 1).min(self.rows - 1));
                    let _ = write!(
                        result,
                        "\x1b[38;2;{};{};{};48;2;{};{};{}m▀",
                        top[0], top[1], top[2], bottom[0], bottom[1], bottom[2]
                    );
                }
                result.push_str("\x1b[0m\n");
            }
        }
        result
    }
}

pub(crate) fn home() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

pub(crate) fn supports_color() -> bool {
    std::io::stdout().is_terminal()
        && (env::var("COLORTERM").is_ok_and(|value| matches!(value.as_str(), "truecolor" | "24bit"))
            || env::var("TERM").is_ok_and(|value| value == "xterm-kitty"))
        && env::var("TERM").map_or(true, |value| value != "dumb")
        && env::var_os("NO_COLOR").is_none()
}

pub(crate) fn preview(source: &str) -> Result<(), String> {
    let path = Path::new(source);
    let color = supports_color();
    let text = if path.is_absolute() {
        PendingImport::load(path)?.thumbnail().render(color)
    } else {
        source.parse::<Wallpaper>()?.thumbnail(&home())?.render(color)
    };
    print!("{text}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::DirBuilderExt;

    #[test]
    fn cancellation_and_commit_use_only_the_captured_draft() {
        let home = env::temp_dir().join(format!("vela-art-draft-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
        let source = home.join("photo.png");
        let original = fs::read(crate::wallpaper::image("abyss").unwrap()).unwrap();
        fs::write(&source, &original).unwrap();

        let cancelled = PendingImport::load(&source).unwrap();
        assert!(cancelled.thumbnail().render(false).contains("1920 x 1080"));
        drop(cancelled);
        assert!(!home.join(".vela").exists());

        let confirmed = PendingImport::load(&source).unwrap();
        fs::write(&source, "replaced after preview").unwrap();
        let saved = confirmed.commit(&home).unwrap();
        let stored = Wallpaper::resolve_token(&home, saved.token()).unwrap();
        assert_eq!(fs::read(stored).unwrap(), original);
        assert_eq!(fs::read(&source).unwrap(), b"replaced after preview");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn thumbnail_emits_only_pixel_colors_in_a_color_terminal() {
        let image = Thumbnail {
            extension: "png",
            width: 10,
            height: 20,
            columns: 1,
            rows: 2,
            pixels: vec![1, 2, 3, 4, 5, 6],
        };
        assert_eq!(image.render(false), "PNG image: 10 x 20 pixels\n");
        assert_eq!(
            image.render(true),
            "PNG image: 10 x 20 pixels\n\x1b[38;2;1;2;3;48;2;4;5;6m▀\x1b[0m\n"
        );
    }
}
