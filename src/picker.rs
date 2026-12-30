use crate::{apps, theme};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

pub fn choose(
    dir: &Path,
    current: Option<(&str, &str)>,
) -> Result<Option<(&'static str, String)>, String> {
    let inventory = theme::inventory(dir)?;
    let Some((_, default_palette)) = inventory.first() else {
        return Err(format!("no themes in {dir:?}"));
    };
    let mut rows = String::new();
    let mut choices = Vec::new();
    let mut selected = None;
    let mut colors = default_palette;
    for (mode, title) in [("zero", "Zero"), ("core", "Core"), ("pulse", "Pulse")] {
        for (name, palette) in &inventory {
            let marker = if current == Some((mode, name.as_str())) {
                selected = Some(choices.len());
                colors = palette;
                "    ·    Current"
            } else {
                ""
            };
            // Only validated names and hex colors enter the Pango markup.
            rows.push_str(&format!(
                "<span foreground=\"{}\">■</span>   <b>{title}</b>   /   {name}{marker}\n",
                palette.accent
            ));
            choices.push((mode, name));
        }
    }

    let mut cmd = Command::new("rofi");
    cmd.args(["-no-config", "-dmenu", "-sync", "-no-custom", "-i"])
        .args(["-markup-rows", "-format", "i", "-p", "Profiles"])
        .arg("-theme-str")
        .arg(apps::picker_theme(colors)?);
    if let Some(index) = selected {
        cmd.arg("-selected-row").arg(index.to_string());
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start Rofi picker: {e}"))?;
    let sent = child
        .stdin
        .take()
        .expect("requested piped stdin")
        .write_all(rows.as_bytes());
    let output = child
        .wait_with_output()
        .map_err(|e| format!("cannot wait for Rofi picker: {e}"))?;
    if output.status.code() == Some(1) && output.stdout.is_empty() {
        return Ok(None);
    }
    if !output.status.success() {
        return Err(format!("Rofi picker failed: {}", output.status));
    }
    sent.map_err(|e| format!("cannot send picker choices: {e}"))?;

    let invalid = "Rofi returned an invalid selection";
    let text = std::str::from_utf8(&output.stdout).map_err(|_| invalid)?;
    let value = text.strip_suffix('\n').unwrap_or(text);
    let index = value.parse::<usize>().map_err(|_| invalid)?;
    if index.to_string() != value {
        return Err(invalid.into());
    }
    let &(mode, name) = choices.get(index).ok_or(invalid)?;
    Ok(Some((mode, name.clone())))
}
