use crate::{state, theme};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::Command;

const KEYS: [&str; 4] = [
    "focused_border_color",
    "normal_border_color",
    "border_width",
    "window_gap",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub border_width: Option<u8>,
    pub window_gap: Option<u8>,
}

type Settings = [String; 4];
type Request = (theme::Palette, Geometry);

fn validate(settings: Settings) -> Result<Settings, String> {
    let [focused, normal, width, gap] = &settings;
    if !theme::is_color(focused)
        || !theme::is_color(normal)
        || !matches!(width.parse::<u8>(), Ok(0..=64))
        || !matches!(gap.parse::<i16>(), Ok(-512..=512))
    {
        return Err("invalid or unsupported bspwm settings".into());
    }
    Ok(settings)
}

fn config(key: &str, value: Option<&str>) -> Result<String, String> {
    let output = Command::new("bspc")
        .args(["config", key])
        .args(value)
        .output()
        .map_err(|e| format!("cannot run bspc: {e}"))?;
    if !output.status.success() {
        return Err(format!("bspc config {key} failed: {}", output.status));
    }
    let result = String::from_utf8(output.stdout).map_err(|_| "invalid bspc output")?;
    Ok(result.trim().to_owned())
}

fn current() -> Result<Settings, String> {
    let mut values = Settings::default();
    for (slot, key) in values.iter_mut().zip(KEYS) {
        *slot = config(key, None)?;
    }
    validate(values)
}

fn read_backup(path: &Path) -> Result<Option<Settings>, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{path:?}: {e}")),
        Ok(m) if !m.is_file() || m.len() > 128 => return Err("invalid bspwm backup".into()),
        _ => {}
    }
    let text = fs::read_to_string(path).map_err(|e| format!("{path:?}: {e}"))?;
    let values = text
        .strip_prefix("VELA BSPWM 1\n")
        .and_then(|s| s.strip_suffix('\n'))
        .ok_or("invalid bspwm backup header")?
        .split('\n')
        .map(str::to_owned)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "invalid bspwm backup length")?;
    validate(values).map(Some)
}

fn verify(target: &Settings) -> Result<(), String> {
    let actual = current()?;
    if actual
        .iter()
        .zip(target)
        .all(|(a, b)| a.eq_ignore_ascii_case(b))
    {
        Ok(())
    } else {
        Err("bspwm readback mismatch".into())
    }
}

fn update(before: &Settings, target: &Settings) -> Result<(), String> {
    let mut attempted = Vec::new();
    let mut apply = || {
        for (i, key) in KEYS.iter().enumerate() {
            if !before[i].eq_ignore_ascii_case(&target[i]) {
                attempted.push(i);
                config(key, Some(&target[i]))?;
            }
        }
        verify(target)
    };
    if let Err(error) = apply() {
        // A failed setter may already have changed its own value.
        for i in attempted.into_iter().rev() {
            let _ = config(KEYS[i], Some(&before[i]));
        }
        return Err(match verify(before) {
            Ok(()) => format!("{error}; previous settings verified"),
            Err(e) => format!("{error}; rollback not verified ({e}); retry restore"),
        });
    }
    Ok(())
}

pub fn run(dir: &Path, request: Option<Request>) -> Result<(), String> {
    let borrowed = request.as_ref().map(|(p, geometry)| (p, *geometry));
    println!("{}", with_settings(dir, borrowed, || Ok(()))?);
    Ok(())
}

pub fn inspect_switch(dir: &Path) -> Result<(), String> {
    let lock = dir.join("vela.bspwm.lock");
    match fs::symlink_metadata(&lock) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        _ => return Err(format!("bspwm lock present or inaccessible: {lock:?}")),
    }
    read_backup(&dir.join("vela.bspwm.backup"))?;
    current()?;
    Ok(())
}

pub(crate) fn focus_window(fullscreen: bool) -> Result<u32, String> {
    let selector = if fullscreen { "focused.fullscreen.window" } else { "focused.!fullscreen.window" };
    let output = Command::new("timeout")
        .args(["--kill-after=1s", "1s", "bspc", "query", "-N", "-n", selector])
        .output().map_err(|e| format!("cannot query focused bspwm window: {e}"))?;
    let id = std::str::from_utf8(&output.stdout).ok()
        .and_then(|text| text.trim().strip_prefix("0x"))
        .and_then(|text| u32::from_str_radix(text, 16).ok())
        .filter(|&id| id > 0);
    match (output.status.success(), id) {
        (true, Some(id)) => Ok(id),
        _ => Err(if fullscreen {
            "could not verify a focused fullscreen window; enter fullscreen first"
        } else {
            "could not verify a focused non-fullscreen window; leave fullscreen first and focus a window"
        }.into()),
    }
}

/// Confirm the focused node is not fullscreen. An empty desktop (no focused
/// window) is treated as non-fullscreen, while confirmed fullscreen or an
/// unreachable bspwm socket fails closed.
pub(crate) fn ensure_not_fullscreen() -> Result<(), String> {
    let mut command = Command::new("timeout");
    command.args([
        "--kill-after=1s",
        "1s",
        "bspc",
        "query",
        "-N",
        "-n",
        "focused.fullscreen",
    ]);
    check_not_fullscreen_command(command)
}

pub(crate) fn check_not_fullscreen_command(mut command: Command) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|e| format!("cannot query bspwm fullscreen state: {e}"))?;
    let stdout = std::str::from_utf8(&output.stdout).map_err(|_| "invalid bspc output")?;
    let trimmed = stdout.trim();
    if output.status.success() {
        if trimmed.is_empty() {
            return Ok(());
        }
        let is_xid = trimmed
            .strip_prefix("0x")
            .or_else(|| trimmed.strip_prefix("0X"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .is_some_and(|id| id > 0);
        if is_xid {
            return Err("focused window is fullscreen; leave fullscreen first".into());
        }
        return Err("unexpected bspc fullscreen query output".into());
    }
    if output.status.code() == Some(1) && trimmed.is_empty() && output.stderr.is_empty() {
        return Ok(());
    }
    Err(format!(
        "cannot verify bspwm fullscreen state ({})",
        output.status
    ))
}

pub fn with_settings(
    dir: &Path,
    request: Option<(&theme::Palette, Geometry)>,
    next: impl FnOnce() -> Result<(), String>,
) -> Result<String, String> {
    state::validate_dir(dir)?;
    let lock = dir.join("vela.bspwm.lock");
    let backup = dir.join("vela.bspwm.backup");
    let mut file = File::create_new(&lock).map_err(|e| format!("cannot acquire {lock:?}: {e}"))?;
    let transaction = || -> Result<String, String> {
        let saved = read_backup(&backup)?;
        if saved.is_none() && request.is_none() {
            return Err("no bspwm backup to restore".into());
        }
        let before = current()?;
        let mut target = match saved {
            Some(values) => values,
            None => {
                // Publish the synced lock contents without replacing any existing file.
                writeln!(file, "VELA BSPWM 1\n{}", before.join("\n"))
                    .and_then(|_| file.sync_all())
                    .and_then(|_| fs::hard_link(&lock, &backup))
                    .and_then(|_| File::open(dir)?.sync_all())
                    .map_err(|e| format!("cannot save bspwm backup: {e}"))?;
                before.clone()
            }
        };
        if let Some((palette, geometry)) = request {
            target[0].clone_from(&palette.accent);
            target[1] = palette.bspwm_normal_border().to_owned();
            if let Some(width) = geometry.border_width {
                target[2] = width.to_string();
            }
            if let Some(gap) = geometry.window_gap {
                target[3] = gap.to_string();
            }
        }
        update(&before, &target)?;
        if let Err(error) = next() {
            // A later step failed. Restore this invocation's snapshot, not
            // the original baseline, and keep trying if one setter fails.
            for (i, key) in KEYS.iter().enumerate().rev() {
                if before[i] != target[i] {
                    let _ = config(key, Some(&before[i]));
                }
            }
            return Err(match verify(&before) {
                Ok(()) => format!("{error}; previous bspwm settings verified"),
                Err(e) => format!("{error}; bspwm rollback not verified ({e}); backup retained"),
            });
        }
        if request.is_some() {
            Ok(format!("Applied bspwm settings. Original values: {backup:?}"))
        } else {
            fs::remove_file(&backup)
                .map_err(|e| format!("restored but cannot remove backup: {e}"))?;
            Ok("Restored original bspwm settings.".into())
        }
    };
    let result = transaction();
    fs::remove_file(&lock).map_err(|e| format!("cannot release {lock:?}: {e}"))?;
    result
}
