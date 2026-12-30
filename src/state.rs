use crate::{profile, theme, USAGE};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

const BUSY: &str = "vela.state.tmp exists: active or interrupted write; inspect before retrying";

#[derive(PartialEq)]
struct Selection {
    mode: String,
    theme: String,
}

impl Selection {
    fn new(mode: &str, name: &str) -> Result<Self, String> {
        profile(mode)?;
        theme::validate_name(name)?;
        Ok(Self {
            mode: mode.into(),
            theme: name.into(),
        })
    }

    fn parse(line: &str) -> Result<Self, String> {
        let (mode, name) = line.split_once(' ').ok_or("invalid selection")?;
        Self::new(mode, name)
    }

    fn label(&self) -> String {
        format!("{} {}", self.mode, self.theme)
    }
}

#[derive(Default, PartialEq)]
struct History {
    current: Option<Selection>,
    previous: Option<Selection>,
}

impl History {
    fn read(path: &Path) -> Result<Self, String> {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("{path:?}: {e}")),
            Ok(m) if !m.is_file() => return Err("expected a regular vela.state file".into()),
            _ => {}
        }
        let text = fs::read_to_string(path).map_err(|e| format!("{path:?}: {e}"))?;
        let body = text
            .strip_prefix("VELA 1\n")
            .and_then(|s| s.strip_suffix('\n'))
            .ok_or("invalid vela.state format")?;
        let mut lines = body.split('\n').map(Selection::parse);
        let current = lines.next().transpose()?;
        let previous = lines.next().transpose()?;
        if lines.next().is_some() || current == previous {
            return Err("invalid vela.state history".into());
        }
        Ok(Self { current, previous })
    }

    fn check(&self, themes: &Path) -> Result<(), String> {
        for selection in self.current.iter().chain(&self.previous) {
            theme::load(themes, &selection.theme)?;
        }
        Ok(())
    }

    fn show(&self) {
        for (label, entry) in [("Current", &self.current), ("Previous", &self.previous)] {
            let value = entry.as_ref().map(Selection::label);
            println!("{label}: {}", value.as_deref().unwrap_or("none"));
        }
    }
}

pub fn validate_dir(dir: &Path) -> Result<(), String> {
    let mut checked = PathBuf::new();
    for part in dir.components() {
        if part == Component::ParentDir {
            return Err("use a state directory without .. components".into());
        }
        checked.push(part);
        let meta = fs::symlink_metadata(&checked).map_err(|e| format!("{checked:?}: {e}"))?;
        if !meta.is_dir() {
            return Err(format!("expected a directory, not a link or file: {checked:?}"));
        }
    }
    Ok(())
}

pub fn current(dir: &Path) -> Result<(String, String), String> {
    current_selection(dir)?.ok_or_else(|| "no saved selection; run vela select first".into())
}

pub(crate) fn current_if_saved(dir: &Path) -> Result<Option<(String, String)>, String> {
    if fs::symlink_metadata(dir).is_err_and(|e| e.kind() == ErrorKind::NotFound) {
        return Ok(None);
    }
    current_selection(dir)
}

fn current_selection(dir: &Path) -> Result<Option<(String, String)>, String> {
    validate_dir(dir)?;
    Ok(History::read(&dir.join("vela.state"))?
        .current
        .map(|selection| (selection.mode, selection.theme)))
}

pub fn run(action: &[&str], dir: &Path, themes: &Path) -> crate::CommandResult {
    validate_dir(dir)?;
    let path = dir.join("vela.state");
    let tmp = dir.join("vela.state.tmp");
    let mut expected = None;
    let choice = match action {
        ["pick"] => {
            let snapshot = History::read(&path)?;
            let current = snapshot
                .current
                .as_ref()
                .map(|s| (s.mode.as_str(), s.theme.as_str()));
            let Some((mode, name)) = crate::picker::choose(themes, current)? else {
                // Escape and startup failures both return 1. Rofi owns its diagnostics.
                return Ok(ExitCode::FAILURE);
            };
            expected = Some(snapshot);
            Change::Select(Selection::new(mode, &name)?)
        }
        ["status"] => {
            History::read(&path)?.show();
            return Ok(ExitCode::SUCCESS);
        }
        ["doctor"] => {
            match fs::symlink_metadata(&tmp) {
                Ok(_) => return Err(BUSY.into()),
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{tmp:?}: {e}")),
            }
            History::read(&path)?.check(themes)?;
            println!("Sandbox state and referenced themes: OK");
            return Ok(ExitCode::SUCCESS);
        }
        ["select", mode, name] => Change::Select(Selection::new(mode, name)?),
        ["undo"] => Change::Undo,
        _ => return Err(USAGE.into()),
    };

    stage(dir, themes, choice, expected, |_, _, save| save())?.show();
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn validate_recipe_switch_dir(dir: &Path) -> Result<(), String> {
    validate_dir(dir)?;
    let owner = fs::metadata("/proc/self").map_err(|e| e.to_string())?.uid();
    let info = fs::metadata(dir).map_err(|e| format!("{dir:?}: {e}"))?;
    if info.uid() != owner || info.mode() & 0o7777 != 0o700 {
        return Err("profiles require an owned private state directory (mode 700)".into());
    }
    Ok(())
}

pub fn inspect_switch(dir: &Path, args: &[&str]) -> Result<(String, String), String> {
    validate_dir(dir)?;
    if fs::metadata(dir).map_err(|e| format!("{dir:?}: {e}"))?.permissions().mode() & 0o777 != 0o700 {
        return Err("readiness requires a private state directory (mode 700)".into());
    }
    let tmp = dir.join("vela.state.tmp");
    match fs::symlink_metadata(&tmp) {
        Ok(_) => return Err(BUSY.into()),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{tmp:?}: {e}")),
    }
    let history = History::read(&dir.join("vela.state"))?;
    let selection = match args {
        [mode, name] => Selection::new(mode, name)?,
        [] => history.current.ok_or("no saved selection; run vela select first")?,
        _ => return Err(USAGE.into()),
    };
    Ok((selection.mode, selection.theme))
}

// The caller runs under the selection lock and publishes only after its
// other steps succeed. A no-argument switch reads the choice under that lock.
pub fn switch(
    dir: &Path,
    args: &[&str],
    apply: impl FnOnce(&str, &str, &dyn Fn() -> Result<(), String>) -> Result<(), String>,
) -> Result<(), String> {
    validate_dir(dir)?;
    let choice = match args {
        [mode, name] => Change::Select(Selection::new(mode, name)?),
        [] => Change::Reuse,
        _ => return Err(USAGE.into()),
    };
    stage(dir, theme::bundled_dir(), choice, None, apply)?;
    Ok(())
}

enum Change {
    Select(Selection),
    Undo,
    Reuse,
}

fn stage(
    dir: &Path,
    themes: &Path,
    choice: Change,
    expected: Option<History>,
    next: impl FnOnce(&str, &str, &dyn Fn() -> Result<(), String>) -> Result<(), String>,
) -> Result<History, String> {
    let path = dir.join("vela.state");
    let tmp = dir.join("vela.state.tmp");
    // Acquire the staging file before reading history to serialize competing writers.
    let mut staging = File::create_new(&tmp).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => BUSY.to_string(),
        _ => format!("{tmp:?}: {e}"),
    })?;
    let published = std::cell::Cell::new(false);
    let commit = || -> Result<History, String> {
        let mut history = History::read(&path)?;
        if expected.is_some_and(|snapshot| snapshot != history) {
            return Err("selection changed while the picker was open; reopen it".into());
        }
        match choice {
            Change::Select(next) => {
                theme::load(themes, &next.theme)?;
                history.previous = history
                    .current
                    .into_iter()
                    .chain(history.previous)
                    .find(|old| old != &next && theme::load(themes, &old.theme).is_ok());
                history.current = Some(next);
            }
            Change::Reuse => {}
            Change::Undo => {
                history.current = Some(history.previous.take().ok_or("nothing to undo")?);
                history.check(themes)?;
            }
        }
        let mut data = String::from("VELA 1\n");
        for entry in history.current.iter().chain(&history.previous) {
            data.push_str(&entry.label());
            data.push('\n');
        }
        let selected = history
            .current
            .as_ref()
            .ok_or("no saved selection; run vela pick first")?;
        staging
            .write_all(data.as_bytes())
            .and_then(|_| staging.sync_all())
            .map_err(|e| format!("cannot stage sandbox state: {e}"))?;
        next(&selected.mode, &selected.theme, &|| {
            fs::rename(&tmp, &path).map_err(|e| format!("cannot commit sandbox state: {e}"))?;
            published.set(true);
            Ok(())
        })?;
        Ok(history)
    };
    let result = commit();
    if let Err(error) = &result {
        if !published.get() {
            fs::remove_file(&tmp).map_err(|e| format!("{error}; cannot remove {tmp:?}: {e}"))?;
        }
    }
    result
}
