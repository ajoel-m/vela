use crate::studio::art;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const BUNDLED: [&str; 9] = [
    "abyss", "forest", "glacier", "lunar", "nocturne", "nova", "predator", "silence", "trench",
];

pub fn image(name: &str) -> Result<PathBuf, String> {
    let root = crate::resources::bundled_wallpapers_dir();
    validated_image(root, name)
}

fn validated_image(root: &Path, name: &str) -> Result<PathBuf, String> {
    if !BUNDLED.contains(&name) {
        return Err("unknown wallpaper; see vela wallpaper list".into());
    }
    crate::state::validate_dir(root)?;
    check_png(root.join(format!("{name}.png")))
}

pub fn startup(home: &Path) -> Result<Option<PathBuf>, String> {
    let mut path = home.to_owned();
    for part in [".config", "bspwm", "wallpapers", "parrot-night-forest-feathers.png"] {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{path:?}: {e}")),
            Ok(m) if m.is_symlink() => return Err(format!("unexpected link: {path:?}")),
            _ => {}
        }
    }
    check_png(path).map(Some)
}

fn check_png(path: PathBuf) -> Result<PathBuf, String> {
    let metadata = fs::symlink_metadata(&path).map_err(|e| format!("{path:?}: {e}"))?;
    if !metadata.is_file() {
        return Err(format!("expected a regular wallpaper file: {path:?}"));
    }
    let mut header = [0; 16];
    File::open(&path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|e| format!("{path:?}: {e}"))?;
    if &header != b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR" {
        return Err(format!("invalid PNG signature or header: {path:?}"));
    }
    Ok(path)
}

pub fn set(path: &Path) -> Result<(), String> {
    let status = Command::new("feh")
        .args(["--no-fehbg", "--bg-fill"])
        .arg(path)
        .status()
        .map_err(|e| format!("cannot start feh: {e}"))?;
    if !status.success() {
        return Err(format!("feh failed: {status}"));
    }
    Ok(())
}

pub fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["list"] => {
            for name in BUNDLED {
                image(name)?;
            }
            println!("{}", BUNDLED.join("\n"));
        }
        ["preview", source] => art::preview(source)?,
        ["import", source] => {
            let saved = art::PendingImport::load(Path::new(source))?.commit(&art::home())?;
            println!("Imported wallpaper: {} (not applied)", saved.token());
        }
        ["set", name] => {
            set(&image(name)?)?;
            println!("Wallpaper set: {name}");
        }
        _ => return Err(crate::USAGE.into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn rejects_missing_malformed_or_linked_images_and_directories() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("wallpaper-validation-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let image = root.join("abyss.png");
        assert!(validated_image(&root, "abyss").is_err());
        fs::write(&image, "not a png").unwrap();
        assert!(validated_image(&root, "abyss").is_err());
        fs::remove_file(&image).unwrap();
        let target = root.join("real.png");
        fs::write(&target, b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR").unwrap();
        symlink(&target, &image).unwrap();
        assert!(validated_image(&root, "abyss").is_err());
        fs::remove_file(&image).unwrap();
        fs::rename(target, &image).unwrap();
        let link = root.join("link");
        symlink(&root, &link).unwrap();
        assert!(validated_image(&link, "abyss").is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
