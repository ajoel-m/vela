use super::recipe::Recipe;
use std::env;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

const MAX_RECORD: u64 = 4096;
const PENDING: &str = ".pending";
// Linux metadata-only open. Resolving a raced link here never opens its
// inode for I/O; we verify its identity before reopening via /proc/self/fd.
const O_PATH: i32 = 0o10000000;

pub(crate) struct Catalog<'a> {
    state_dir: &'a Path,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Snapshot {
    name: String,
    pub recipe: Recipe,
    stamp: Stamp,
}

impl Snapshot {
    pub(super) fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct Stamp {
    dev: u64,
    ino: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl From<&Metadata> for Stamp {
    fn from(meta: &Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        }
    }
}

impl<'a> Catalog<'a> {
    pub(crate) fn new(state_dir: &'a Path) -> Self {
        Self { state_dir }
    }

    pub(crate) fn names(&self) -> Result<Vec<String>, String> {
        let Some((directory, uid)) = self.location(false)? else {
            return Ok(Vec::new());
        };
        let dir = fd_path(&directory);
        let mut names = Vec::new();
        for entry in fs::read_dir(&dir).map_err(|e| format!("cannot list profiles: {e}"))? {
            let path = entry
                .map_err(|e| format!("cannot list profiles: {e}"))?
                .path();
            if path.extension().is_some_and(|ext| ext == "profile") {
                let name = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .ok_or("invalid profile filename")?;
                validate_name(name)?;
                read_record(&dir, uid, name)?;
                names.push(name.to_owned());
            }
        }
        names.sort_unstable();
        Ok(names)
    }

    pub(crate) fn load(&self, name: &str) -> Result<Snapshot, String> {
        validate_name(name)?;
        let (directory, uid) = self
            .location(false)?
            .ok_or_else(|| format!("no saved profile: {name}"))?;
        read_record(&fd_path(&directory), uid, name)
    }

    // None creates a new recipe; Some replaces only the exact loaded revision.
    // The staging file serializes VELA writers; it is never followed or reused.
    pub(crate) fn save(
        &self,
        name: &str,
        recipe: &Recipe,
        expected: Option<&Snapshot>,
    ) -> Result<(), String> {
        validate_name(name)?;
        recipe.validate()?;
        self.save_with(name, expected, || Ok(recipe.clone())).map(|_| ())
    }

    // Run the builder only after reserving a free name or verifying the
    // expected revision. A stale or duplicate save must not import an asset.
    pub(super) fn save_with(
        &self,
        name: &str,
        expected: Option<&Snapshot>,
        build: impl FnOnce() -> Result<Recipe, String>,
    ) -> Result<Snapshot, String> {
        validate_name(name)?;
        if expected.is_some_and(|old| old.name != name) {
            return Err("profile revision belongs to a different name".into());
        }
        let (directory, uid) = self
            .location(expected.is_none())?
            .ok_or("profile catalog disappeared; reopen the draft")?;
        let dir = fd_path(&directory);
        let path = record_path(&dir, name);
        let pending = dir.join(PENDING);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&pending)
            .map_err(|e| match e.kind() {
                ErrorKind::AlreadyExists => {
                    "profile write already in progress or interrupted; inspect profiles/.pending".into()
                }
                _ => format!("cannot stage profile: {e}"),
            })?;
        let written = (|| -> Result<Recipe, String> {
            if let Some(expected) = expected {
                if &read_record(&dir, uid, name)? != expected {
                    return Err("saved profile changed; reopen the draft before replacing it".into());
                }
            } else {
                match fs::symlink_metadata(&path) {
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) => return Err(format!("cannot inspect profile {name}: {e}")),
                    Ok(_) => return Err(format!("profile already exists: {name}")),
                }
            }
            let recipe = build()?;
            recipe.validate()?;
            let contents = recipe.encode();
            if contents.len() as u64 > MAX_RECORD {
                return Err(format!("profile {name} exceeds {MAX_RECORD} bytes"));
            }
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .and_then(|_| file.write_all(contents.as_bytes()))
                .and_then(|_| file.sync_all())
                .map_err(|e| format!("cannot stage profile: {e}"))?;
            if let Some(expected) = expected {
                if &read_record(&dir, uid, name)? != expected {
                    return Err("saved profile changed during save; preserve your draft".into());
                }
                fs::rename(&pending, &path).map_err(|e| format!("cannot replace profile: {e}"))?;
            } else {
                // Publish complete contents without replacing even an unexpected
                // existing link or file. Remove the staging link before returning.
                fs::hard_link(&pending, &path).map_err(|e| match e.kind() {
                    ErrorKind::AlreadyExists => format!("profile already exists: {name}"),
                    _ => format!("cannot publish profile: {e}"),
                })?;
            }
            Ok(recipe)
        })();
        if expected.is_none() || written.is_err() {
            if let Err(e) = fs::remove_file(&pending) {
                return Err(match written {
                    Ok(_) => format!("profile published but staging cleanup failed: {e}"),
                    Err(error) => format!("{error}; staging cleanup failed: {e}"),
                });
            }
        }
        let recipe = written?;
        File::open(dir)
            .and_then(|file| file.sync_all())
            .map_err(|e| format!("profile published but directory sync failed: {e}"))?;
        let metadata = file.metadata()
            .map_err(|e| format!("profile published but revision could not be read: {e}"))?;
        Ok(Snapshot { name: name.into(), recipe, stamp: Stamp::from(&metadata) })
    }

    fn location(&self, create: bool) -> Result<Option<(File, u32)>, String> {
        if self.state_dir.as_os_str().is_empty()
            || self
                .state_dir
                .components()
                .any(|part| part == Component::ParentDir)
        {
            return Err("use a nonempty state directory without .. components".into());
        }
        let root = if self.state_dir.is_absolute() {
            self.state_dir.to_path_buf()
        } else {
            env::current_dir()
                .map_err(|e| e.to_string())?
                .join(self.state_dir)
        };
        let name = root
            .file_name()
            .ok_or("expected a state directory below the filesystem root")?;
        let parent = root.parent().unwrap();
        let uid = fs::metadata("/proc/self")
            .map_err(|e| format!("cannot verify current process owner: {e}"))?
            .uid();

        let current = open_directory(parent)?;
        let Some(state) = directory(&fd_path(&current).join(name), create)? else {
            return Ok(None);
        };
        let info = state.metadata().map_err(|e| e.to_string())?;
        if info.uid() != uid || info.mode() & 0o7022 != 0 {
            return Err("expected an owned state directory without shared write access".into());
        }
        let Some(profiles) = directory(&fd_path(&state).join("profiles"), create)? else {
            return Ok(None);
        };
        let info = profiles.metadata().map_err(|e| e.to_string())?;
        if info.uid() != uid || info.mode() & 0o7777 != 0o700 {
            return Err("expected an owned profiles directory with mode 0700".into());
        }
        Ok(Some((profiles, uid)))
    }
}

pub(super) fn open_directory(path: &Path) -> Result<File, String> {
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return Err("expected an absolute directory path without .. components".into());
    }
    // Validate and pin each component before resolving children below it.
    let mut current = File::open("/").map_err(|e| e.to_string())?;
    for part in path.components() {
        if let Component::Normal(name) = part {
            current = directory(&fd_path(&current).join(name), false)?
                .ok_or_else(|| format!("directory does not exist: {path:?}"))?;
        }
    }
    Ok(current)
}

pub(super) fn fd_path(file: &File) -> PathBuf {
    Path::new("/proc/self/fd").join(file.as_raw_fd().to_string())
}

pub(super) fn pin(path: &Path, before: &Metadata) -> Result<File, String> {
    let handle = OpenOptions::new()
        .read(true)
        .custom_flags(O_PATH)
        .open(path)
        .map_err(|e| format!("cannot open {path:?}: {e}"))?;
    let after = handle.metadata().map_err(|e| format!("{path:?}: {e}"))?;
    if (after.dev(), after.ino()) != (before.dev(), before.ino()) {
        return Err(format!("path changed while opening: {path:?}"));
    }
    Ok(handle)
}

pub(super) fn directory(path: &Path, create: bool) -> Result<Option<File>, String> {
    let mut created = false;
    let info = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound && !create => return Ok(None),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            match fs::DirBuilder::new().mode(0o700).create(path) {
                Ok(()) => created = true,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("cannot create {path:?}: {e}")),
            }
            fs::symlink_metadata(path)
        }
        other => other,
    }
    .map_err(|e| format!("{path:?}: {e}"))?;
    if !info.is_dir() {
        return Err(format!("expected a directory, not a link or file: {path:?}"));
    }
    let handle = pin(path, &info)?;
    if created {
        // Never change permissions on an existing directory. A restrictive
        // umask may have removed owner bits from the directory we just made.
        if info.mode() & 0o7777 != 0o700 {
            fs::set_permissions(fd_path(&handle), fs::Permissions::from_mode(0o700))
                .map_err(|e| format!("cannot set private directory permissions: {e}"))?;
        }
        File::open(path.parent().unwrap())
            .and_then(|dir| dir.sync_all())
            .map_err(|e| format!("cannot sync profile directory parent: {e}"))?;
    }
    Ok(Some(handle))
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.len() > 48
        || !name.starts_with(|c: char| c.is_ascii_lowercase())
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("invalid profile name; use [a-z][a-z0-9-]* (up to 48 characters)".into());
    }
    if matches!(name, "list" | "show" | "save" | "zero" | "core" | "pulse") {
        return Err("reserved profile name; choose a different name".into());
    }
    Ok(())
}

fn record_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.profile"))
}

fn read_record(dir: &Path, uid: u32, name: &str) -> Result<Snapshot, String> {
    let path = record_path(dir, name);
    let metadata = || {
        fs::symlink_metadata(&path).map_err(|e| match e.kind() {
            ErrorKind::NotFound => format!("no saved profile: {name}"),
            _ => format!("cannot inspect profile {name}: {e}"),
        })
    };
    let check = |info: &Metadata| {
        if !info.is_file()
            || info.nlink() != 1
            || info.uid() != uid
            || info.mode() & 0o7777 != 0o600
        {
            return Err(format!(
                "profile {name} must be an owned regular file (mode 0600, no links)"
            ));
        }
        if info.len() > MAX_RECORD {
            return Err(format!("profile {name} exceeds {MAX_RECORD} bytes"));
        }
        Ok(Stamp::from(info))
    };
    let before = metadata()?;
    let stamp = check(&before)?;
    let handle = pin(&path, &before)?;
    let read_error = |e| format!("cannot read profile {name}: {e}");
    if check(&handle.metadata().map_err(read_error)?)? != stamp
        || check(&metadata()?)? != stamp
    {
        return Err(format!("profile {name} changed while opening"));
    }
    let file = File::open(fd_path(&handle)).map_err(read_error)?;
    let mut bytes = Vec::new();
    file.take(MAX_RECORD + 1)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() as u64 > MAX_RECORD {
        return Err(format!("profile {name} exceeds {MAX_RECORD} bytes"));
    }
    if check(&metadata()?)? != stamp {
        return Err(format!("profile {name} changed while reading"));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| format!("profile {name} is not UTF-8"))?;
    let recipe = Recipe::decode(text).map_err(|e| format!("profile {name}: {e}"))?;
    Ok(Snapshot {
        name: name.into(),
        recipe,
        stamp,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::recipe::Mode;

    #[test]
    fn guarded_replace_refuses_stale_revisions_even_after_same_values_return() {
        let root = env::temp_dir().join(format!("vela-studio-replace-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let catalog = Catalog::new(&root);
        let first = Recipe::preset(Mode::Zero, None);
        let next = Recipe::preset(Mode::Core, None);
        catalog.save("desk", &first, None).unwrap();
        let stale = catalog.load("desk").unwrap();
        catalog.save("desk", &next, Some(&stale)).unwrap();
        assert!(catalog
            .save("desk", &first, Some(&stale))
            .unwrap_err()
            .contains("changed"));
        let current = catalog.load("desk").unwrap();
        assert_eq!(current.recipe, next);
        catalog.save("desk", &first, Some(&current)).unwrap();
        assert!(catalog
            .save("desk", &next, Some(&stale))
            .unwrap_err()
            .contains("changed"));
        let current = catalog.load("desk").unwrap();
        assert_eq!(current.recipe, first);
        assert!(catalog.save("other", &next, Some(&current)).is_err());

        let pending = root.join("profiles").join(PENDING);
        fs::write(&pending, "interrupted").unwrap();
        assert!(catalog.save("other", &next, None).is_err());
        assert_eq!(fs::read_to_string(&pending).unwrap(), "interrupted");
        assert_eq!(catalog.names().unwrap(), ["desk"]);
        fs::remove_dir_all(root).unwrap();
    }
}
