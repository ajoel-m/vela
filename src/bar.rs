use crate::studio::{
    indicators, panel,
    recipe::{Edge, Recipe, ResolvedBackend},
};
use crate::{apps::readable, theme};
use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn run(args: &[&str]) -> Result<(), String> {
    match args {
        [action @ ("on" | "off" | "reserve" | "expand" | "ip-on" | "ip-off" | "status")] => {
            let home = env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .ok_or("bar controls require an absolute HOME")?;
            let controller = home.join(".local/bin/polybarctl");
            let error = Command::new(&controller).arg(action).exec();
            Err(format!("{controller:?}: {error}"))
        }
        ["peek", options @ ..] => peek(options),
        ["preview", mode, theme, duration @ ..] if duration.len() <= 1 => {
            let seconds = seconds("preview", duration.first().copied().unwrap_or("6"))?;
            supervise("preview", seconds, &preview(mode, theme)?)
        }
        ["polling", action] => crate::native::polling::run(action),
        ["reload"] => crate::bar_reload::run(),
        ["refresh", options @ ..] => crate::bar_refresh::run(options),
        ["fullscreen", options @ ..] => crate::bar_fullscreen::run(options),
        ["workspaces", action] => crate::native::workspaces::run(action),
        _ => Err(crate::USAGE.into()),
    }
}

fn preview(mode: &str, theme: &str) -> Result<String, String> {
    let style = crate::bar_style::lookup(mode, theme)?;
    let (width, height, radius, [left, center, right], workspaces, clock, status) = match mode {
        "zero" => (
            200, 24, 12,
            ["workspaces", "clock", "status"],
            "%{F@red@}● %{F@blue@}• %{F@white@}○ %{F@ac@}◇%{F-}",
            "@TIME@",
            "@CHARGE@",
        ),
        "core" => (
            340, 26, 8,
            ["clock", "workspaces", "status"],
            "%{F@red@}1  %{F@blue@}2  %{F@white@}3  %{F@ac@}4%{F-}",
            "%{F@gray@}Wed 23%{F-}  @TIME@",
            "%{F@gray@}CPU%{F-} 12%  %{F@gray@}RAM%{F-} 38%",
        ),
        "pulse" => (
            420, 28, 14,
            ["workspaces", "status", "clock"],
            "%{F@red@}%{T2}◉ 1%{T-}  %{F@blue@}2  %{F@white@}3  %{F@ac@}4%{F-}",
            "@TIME@  @CHARGE@",
            "%{F@gray@}CPU %{F@red@}▁▂▄▂▁%{F-} 12%  %{F@gray@}RAM %{F@blue@}▃▃▄▄▃%{F-} 38%",
        ),
        _ => return Err(crate::USAGE.into()),
    };
    let mut ini = include_str!("../assets/bar-preview.ini")
        .replace("@WIDTH@", &width.to_string())
        .replace("@HALF@", &(width / 2).to_string())
        .replace("@HEIGHT@", &height.to_string())
        .replace("@RADIUS@", &radius.to_string())
        .replace("@LEFT@", left)
        .replace("@CENTER@", center)
        .replace("@RIGHT@", right)
        .replace("@WORKSPACES@", workspaces)
        .replace("@CLOCK@", clock)
        .replace("@STATUS@", status)
        .replace("@TIME@", "%{T2}18:42%{T-}")
        .replace("@CHARGE@", "%{F@gray@}⚡%{F-} 84%");
    for (key, color) in style.colors() {
        ini = ini.replace(&format!("@{key}@"), color);
    }
    Ok(ini)
}

fn battery(read: impl Fn(&str) -> Option<String>) -> String {
    ["BAT0", "BAT1"]
        .into_iter()
        .find_map(|name| {
            let value = read(name)?.trim().parse::<u8>().ok()?;
            (value <= 100).then(|| format!("format-suffix = \"  BAT {value}%\""))
        })
        .unwrap_or_default()
}

fn polybar(seconds: u8) -> Command {
    // GNU timeout supervises the child in a separate group, even if VELA exits.
    let mut command = Command::new("timeout");
    command.args(["--kill-after=1s", &format!("{seconds}s"), "polybar"]);
    command
}

fn check_version() -> Result<(), String> {
    let output = polybar(2)
        .arg("--version")
        .output()
        .map_err(|e| format!("cannot run timeout: {e}"))?;
    let version = String::from_utf8_lossy(&output.stdout);
    let mut parts = version
        .strip_prefix("polybar ")
        .unwrap_or_default()
        .split('.');
    let major = parts.next().and_then(|s| s.parse::<u32>().ok());
    let minor = parts.next().and_then(|s| s.parse::<u32>().ok());
    if !output.status.success() || major.zip(minor) < Some((3, 7)) {
        return Err("overlays require Polybar 3.7+ with enable-struts support".into());
    }
    Ok(())
}

fn peek(options: &[&str]) -> Result<(), String> {
    let (seconds, colors) = match options {
        [] | ["--theme", ..] => ("3", options),
        [duration, rest @ ..] => (*duration, rest),
    };
    let palette = match colors {
        [] => theme::parse(include_str!("../themes/abyss.theme"))?,
        ["--theme", name] => theme::load(theme::bundled_dir(), name)?,
        ["--theme", name, "--themes", dir] if !dir.is_empty() => {
            theme::load(Path::new(dir), name)?
        }
        _ => return Err(crate::USAGE.into()),
    };
    show("core", seconds, palette)
}

pub fn show(mode: &str, duration: &str, palette: theme::Palette) -> Result<(), String> {
    display(Panel::Peek, mode, seconds("peek", duration)?, palette)
}

pub(crate) fn seconds(name: &str, duration: &str) -> Result<u8, String> {
    duration
        .parse::<u8>()
        .ok()
        .filter(|v| (1..=15).contains(v))
        .ok_or_else(|| format!("{name} requires 1 to 15 seconds"))
}

fn focused_fullscreen() -> bool {
    let Ok(output) = Command::new("timeout")
        .args(["--kill-after=1s", "1s", "bspc", "query", "-N", "-n", "focused.fullscreen"])
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    // Only one positive window ID is evidence; errors and diagnostics are not.
    let text = String::from_utf8_lossy(&output.stdout);
    let id = text.trim();
    let (digits, radix) = match id.strip_prefix("0x").or_else(|| id.strip_prefix("0X")) {
        Some(hex) => (hex, 16),
        None => (id, 10),
    };
    !digits.starts_with('+') && u32::from_str_radix(digits, radix).is_ok_and(|id| id != 0)
}

pub fn widgets(mode: &str, options: &[&str], palette: theme::Palette) -> Result<(), String> {
    let (duration, flags) = match options {
        [duration, rest @ ..] if !duration.starts_with("--") => (*duration, rest),
        _ => ("3", options),
    };
    let (motion, force) = match flags {
        [] => (false, false),
        ["--motion"] => (true, false),
        ["--force"] => (false, true),
        ["--motion", "--force"] | ["--force", "--motion"] => (true, true),
        _ => return Err(crate::USAGE.into()),
    };
    let duration = seconds("widgets", duration)?;
    if !widgets_allowed(force) {
        return Ok(());
    }
    display(Panel::Widgets { motion }, mode, duration, palette)
}

fn widgets_allowed(force: bool) -> bool {
    if !force && focused_fullscreen() {
        println!("Widgets skipped: focused window is fullscreen. Use --force to show them.");
        return false;
    }
    true
}

/// Explicit short-lived preview from a recipe or draft. No storage or native
/// settings changes, and no desktop process is used for an off panel.
pub(crate) fn recipe_widgets(recipe: &Recipe, duration: u8, force: bool) -> Result<(), String> {
    if !(1..=15).contains(&duration) {
        return Err("widgets requires 1 to 15 seconds".into());
    }
    show_recipe_panel(recipe, duration, || widgets_allowed(force))
}

fn should_use_eww_glance(recipe: &Recipe) -> bool {
    (recipe.resolved_backend() == ResolvedBackend::Eww || recipe.edge == Edge::Hidden)
        && crate::eww::eww_in_path()
}

pub(crate) fn recipe_glance(recipe: &Recipe) -> Result<(), String> {
    recipe.validate()?;
    if recipe.panel_items.as_slice().is_empty() {
        println!("Widgets skipped: the profile panel is off.");
        return Ok(());
    }
    if should_use_eww_glance(recipe) {
        if focused_fullscreen() {
            println!("Glance skipped: focused window is fullscreen.");
            return Ok(());
        }
        return crate::eww::glance_for_recipe(recipe, 3);
    }
    show_recipe_panel(recipe, 3, || {
        if focused_fullscreen() {
            println!("Glance skipped: focused window is fullscreen.");
            return false;
        }
        true
    })
}

fn show_recipe_panel(
    recipe: &Recipe,
    duration: u8,
    allowed: impl FnOnce() -> bool,
) -> Result<(), String> {
    let Some(panel) = panel::Panel::new(recipe)? else {
        println!("Widgets skipped: the profile panel is off.");
        return Ok(());
    };
    if !allowed() {
        return Ok(());
    }
    let config = panel.render(indicators::sample);
    supervise("widgets", duration, &config)
}

#[derive(Clone, Copy)]
enum Panel {
    Peek,
    Widgets { motion: bool },
}

impl Panel {
    fn name(self) -> &'static str {
        match self {
            Self::Peek => "peek",
            Self::Widgets { .. } => "widgets",
        }
    }
}

const RAIL: &str = "radius = 0\nborder-left-size = 3\nborder-left-color = @ACCENT@";
const OUTLINE: &str = "radius = 12\nborder-size = 1\nborder-color = @BORDER@";
const FRAME: &str = "radius = 8\nborder-size = 2\nborder-color = @ACCENT@";
const METER: &str = "format = <label> <ramp-load>
ramp-load-0 = ▁
ramp-load-1 = ▂
ramp-load-2 = ▃
ramp-load-3 = ▄
ramp-load-4 = ▅
ramp-load-5 = ▆
ramp-load-6 = ▇
ramp-load-7 = █";

fn overlay(
    panel: Panel,
    mode: &str,
    read: impl Fn(&str) -> Option<String>,
) -> Result<String, String> {
    use Panel::{Peek, Widgets};
    let (width, height, size, detail, date) = match (panel, mode) {
        (Peek, "zero") => (150, 26, 16, RAIL, false),
        (Peek, "core") => (180, 34, 19, OUTLINE, false),
        (Peek, "pulse") => (300, 38, 21, FRAME, true),
        (Widgets { .. }, "zero") => (96, 30, 16, RAIL, false),
        (Widgets { .. }, "core") => (288, 40, 19, OUTLINE, true),
        (Widgets { .. }, "pulse") => (512, 44, 21, FRAME, true),
        _ => return Err("unknown overlay mode".into()),
    };
    let ticking = matches!((panel, mode), (Widgets { motion: true }, "pulse"));
    let minimal = matches!((panel, mode), (Widgets { .. }, "zero"));
    let power = if minimal { String::new() } else { battery(read) };
    let mut ini = include_str!("../assets/peek.ini")
        .replace("@NAME@", panel.name())
        .replace("@WIDTH@", &width.to_string())
        .replace("@HALF@", &(width / 2).to_string())
        .replace("@HEIGHT@", &height.to_string())
        .replace("@SIZE@", &size.to_string())
        .replace("@DATE@", if date { "date = %Y-%m-%d" } else { "" })
        .replace("@LABEL@", if date { "%date%  " } else { "" })
        .replace("@TIME@", if ticking { "%H:%M:%S" } else { "%H:%M" })
        .replace("@DETAIL@", detail)
        .replace("@INTERVAL@", if minimal { "60" } else { "1" })
        .replace("@BATTERY@", &power);
    if let (Widgets { motion }, "pulse") = (panel, mode) {
        ini.push('\n');
        ini.push_str(include_str!("../assets/widgets.ini"));
        Ok(ini
            .replace("@MODULES@", "clock cpu ram\nmodule-margin = 10px")
            .replace("@SAMPLE@", if motion { "1" } else { "2" })
            .replace("@METER@", if motion { METER } else { "" }))
    } else {
        Ok(ini.replace("@MODULES@", "clock"))
    }
}

fn display(panel: Panel, mode: &str, seconds: u8, palette: theme::Palette) -> Result<(), String> {
    let name = panel.name();
    let power = Path::new("/sys/class/power_supply");
    let ini = overlay(panel, mode, |device| {
        fs::read_to_string(power.join(device).join("capacity")).ok()
    })?
    .replace("@BACKGROUND@", &palette.background)
    .replace(
        "@FOREGROUND@",
        readable(&palette.background, &palette.foreground),
    )
    .replace("@HIGHLIGHT@", readable(&palette.background, &palette.accent))
    .replace("@BORDER@", &palette.border)
    .replace("@ACCENT@", &palette.accent);
    supervise(name, seconds, &ini)
}

fn supervise(name: &str, seconds: u8, ini: &str) -> Result<(), String> {
    check_version()?;
    let mut process = polybar(seconds)
        .args(["-c", "/dev/stdin", name])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start {name}: {e}"))?;
    let sent = process
        .stdin
        .take()
        .expect("requested piped stdin")
        .write_all(ini.as_bytes());
    let status = process.wait().map_err(|e| format!("{name}: {e}"))?;
    sent.map_err(|e| format!("cannot send {name} configuration: {e}"))?;
    if status.success() || status.code() == Some(124) {
        Ok(())
    } else {
        Err(format!("{name} failed: {status}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widest_samples_leave_room_inside_the_frame() {
        // DejaVu Sans Mono advances rounded up to whole pixels. Count both
        // module margins at each gap and budget for counters at 100%.
        for panel in [
            Panel::Peek,
            Panel::Widgets { motion: false },
            Panel::Widgets { motion: true },
        ] {
            for (mode, clock_cell, sides) in [("zero", 10, 3), ("core", 12, 2), ("pulse", 13, 4)] {
                let ini = overlay(panel, mode, |_| Some("100".into())).unwrap();
                let width: usize = ini
                    .lines()
                    .find_map(|line| line.strip_prefix("width = "))
                    .unwrap()
                    .parse()
                    .unwrap();
                let mut used = sides + clock_cell * if ini.contains("%S") { 8 } else { 5 };
                if ini.contains("%date%") {
                    used += "2026-12-31  ".len() * 8;
                }
                if ini.contains("BAT") {
                    used += "  BAT 100%".len() * 8;
                }
                if ini.contains("internal/cpu") {
                    assert!(ini.contains("module-margin = 10px"));
                    used += 4 * 10 + 2 * "CPU 100%".len() * 8;
                    if ini.contains("<ramp-load>") {
                        used += 2 * 8;
                    }
                }
                assert!(used + 10 <= width, "{} {mode}: {used}/{width}", panel.name());
            }
        }
    }

    #[test]
    fn battery_snapshot_is_optional_and_numeric() {
        assert!(!battery(|_| None).contains("BAT"));
        assert!(!battery(|_| Some("101".into())).contains("BAT"));
        let config = battery(|name| match name {
            "BAT0" => Some("bad\nexec = unsafe".into()),
            "BAT1" => Some("75\n".into()),
            _ => None,
        });
        assert!(config.contains("BAT 75%"));
        assert!(!config.contains("exec"));
        assert!(battery(|_| Some("0".into())).contains("BAT 0%"));
    }

    #[test]
    fn zero_skips_power_queries_and_other_widgets_work_without_a_battery() {
        let panel = Panel::Widgets { motion: true };
        overlay(panel, "zero", |_| panic!("unexpected power query")).unwrap();
        for mode in ["core", "pulse"] {
            let config = overlay(panel, mode, |_| None).unwrap();
            assert!(config.contains("%Y-%m-%d"));
            assert!(!config.contains("BAT"));
            let powered = overlay(panel, mode, |_| Some("91".into())).unwrap();
            assert!(powered.contains("BAT 91%"));
        }
    }
}
