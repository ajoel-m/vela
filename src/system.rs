use crate::studio::recipe::Mode;
use crate::theme::{self, Palette};
use crate::{apps, default_state_dir, state};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Clone, Copy)]
enum Action {
    Lock,
    Sleep,
    Logout,
    Restart,
    Shutdown,
}

impl Action {
    const ALL: [Self; 5] = [
        Self::Lock,
        Self::Sleep,
        Self::Logout,
        Self::Restart,
        Self::Shutdown,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Lock => "Lock",
            Self::Sleep => "Sleep",
            Self::Logout => "Log out",
            Self::Restart => "Restart",
            Self::Shutdown => "Shut down",
        }
    }

    fn confirmation(self) -> Option<&'static str> {
        match self {
            Self::Lock => None,
            Self::Sleep => Some("Suspend this computer."),
            Self::Logout => Some("End this desktop session. Save your work first."),
            Self::Restart => Some("Restart this computer. Save your work first."),
            Self::Shutdown => Some("Turn off this computer. Save your work first."),
        }
    }

    fn execute(self) -> Result<(), String> {
        let (program, args): (_, &[_]) = match self {
            Self::Lock => ("slimlock", &[]),
            Self::Sleep => ("systemctl", &["--no-ask-password", "suspend"]),
            Self::Logout => ("bspc", &["quit"]),
            Self::Restart => ("systemctl", &["--no-ask-password", "reboot"]),
            Self::Shutdown => ("systemctl", &["--no-ask-password", "poweroff"]),
        };
        let status = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| format!("cannot start {program} for {}: {e}", self.label()))?;
        if !status.success() {
            return Err(format!(
                "{} failed: {program} returned {status}",
                self.label()
            ));
        }
        Ok(())
    }
}

pub(crate) fn run(preview: bool) -> Result<(), String> {
    let dir = default_state_dir()?;
    let (mode, name) = state::current_if_saved(Path::new(&dir))?
        .unwrap_or_else(|| ("core".into(), "abyss".into()));
    let mode = mode.parse()?;
    let palette = theme::load(theme::bundled_dir(), &name)?;
    let mut rows = vec!["Cancel"];
    rows.extend(Action::ALL.map(Action::label));
    let Some(index) = choose(
        &rows,
        "System",
        "Choose a session or power action.",
        mode,
        &palette,
        preview,
    )? else {
        return Ok(());
    };
    let Some(action) = index
        .checked_sub(1)
        .and_then(|i| Action::ALL.get(i))
        .copied()
    else {
        return Ok(());
    };
    if let Some(message) = action.confirmation() {
        let rows = ["Cancel", action.label()];
        if choose(&rows, "Confirm action", message, mode, &palette, preview)? != Some(1) {
            return Ok(());
        }
    }
    if !preview {
        action.execute()?;
    }
    Ok(())
}

fn choose(
    rows: &[&str],
    title: &str,
    message: &str,
    mode: Mode,
    palette: &Palette,
    preview: bool,
) -> Result<Option<usize>, String> {
    let message = if preview {
        format!("Preview: no actions will run\n{message}")
    } else {
        message.to_owned()
    };
    let mut child = Command::new("rofi")
        // User config, plugins and auto-select may change how a choice gets accepted.
        .args([
            "-no-config",
            "-no-plugins",
            "-no-auto-select",
            "-dmenu",
            "-sync",
            "-i",
        ])
        .args(["-no-custom", "-format", "i", "-selected-row", "0", "-p", title])
        .args(["-mesg", &message])
        .arg("-theme-str")
        .arg(menu_theme(mode, palette, rows.len()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot open system menu with Rofi: {e}"))?;
    let sent = child
        .stdin
        .take()
        .expect("requested piped stdin")
        .write_all(format!("{}\n", rows.join("\n")).as_bytes());
    let output = child
        .wait_with_output()
        .map_err(|e| format!("cannot wait for system menu: {e}"))?;
    if output.status.code() == Some(1) && output.stdout.is_empty() && output.stderr.is_empty() {
        return Ok(None);
    }
    if !output.status.success() || !output.stderr.is_empty() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail = detail.trim();
        let status = output.status;
        return Err(if detail.is_empty() {
            format!("Rofi system menu failed ({status})")
        } else {
            format!("Rofi system menu failed ({status}): {detail}")
        });
    }
    sent.map_err(|e| format!("cannot send system menu choices: {e}"))?;
    // Rofi emits exactly a zero-based ASCII row index followed by a newline.
    // Both surfaces have fewer than ten rows; don't accept alternate spellings.
    match output.stdout.as_slice() {
        [digit @ b'0'..=b'9', b'\n'] if usize::from(digit - b'0') < rows.len() => {
            Ok(Some(usize::from(digit - b'0')))
        }
        _ => Err("Rofi returned an invalid system menu selection".into()),
    }
}

fn menu_theme(mode: Mode, p: &Palette, rows: usize) -> String {
    let (width, font, pad, radius, border, frame) = match mode {
        Mode::Zero => (22, 10, 10, 3, 1, &p.border),
        Mode::Core => (23, 11, 14, 8, 1, &p.border),
        Mode::Pulse => (24, 12, 16, 13, 2, &p.accent),
    };
    include_str!("../assets/system.rasi")
        .replace("{{width}}", &width.to_string())
        .replace("{{font}}", &font.to_string())
        .replace("{{title}}", &(font + 3).to_string())
        .replace("{{pad}}", &pad.to_string())
        .replace("{{radius}}", &radius.to_string())
        .replace("{{border}}", &border.to_string())
        .replace("{{rows}}", &rows.to_string())
        .replace("{{panel}}", &p.background)
        .replace("{{ink}}", apps::readable(&p.background, &p.foreground))
        .replace("{{heading}}", apps::readable(&p.background, &p.accent))
        .replace("{{rule}}", &p.border)
        .replace("{{frame}}", frame)
        .replace("{{focus}}", &p.accent)
        .replace("{{focus-ink}}", apps::readable(&p.accent, &p.background))
}
