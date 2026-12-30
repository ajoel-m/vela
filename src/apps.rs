use crate::theme::{self, Palette};
use std::env;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Style {
    size: u8,
    gap: u8,
    border: u8,
    width: u8,
    rows: u8,
}

impl Style {
    fn for_mode(mode: &str) -> Result<Self, String> {
        let (size, gap, border, width, rows) = match mode {
            "zero" => (10, 4, 0, 34, 5),
            "core" => (11, 8, 1, 40, 7),
            "pulse" => (12, 12, 2, 46, 6),
            _ => return Err("unknown mode; expected zero, core or pulse".into()),
        };
        Ok(Self {
            size,
            gap,
            border,
            width,
            rows,
        })
    }
}

// Inputs are already validated #RRGGBB colors from theme::load.
fn luminance(hex: &str) -> f64 {
    let channel = |start| {
        let c = u8::from_str_radix(&hex[start..start + 2], 16).unwrap() as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
}

pub(crate) fn readable<'a>(fill: &str, preferred: &'a str) -> &'a str {
    let bg = luminance(fill);
    let fg = luminance(preferred);
    if (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05) >= 4.5 {
        preferred
    } else if (bg + 0.05) / 0.05 >= 4.5 {
        "#000000"
    } else {
        "#FFFFFF"
    }
}

fn menu_theme(mode: &str, style: &Style, p: &Palette, placeholder: &str) -> String {
    let frame = if mode == "pulse" {
        &p.accent
    } else {
        &p.border
    };
    include_str!("../assets/launcher.rasi")
        .replace("{{placeholder}}", placeholder)
        .replace("{{size}}", &style.size.to_string())
        .replace("{{gap}}", &style.gap.to_string())
        .replace("{{outer}}", &(style.gap * 2).to_string())
        .replace("{{width}}", &style.width.to_string())
        .replace("{{rows}}", &style.rows.to_string())
        .replace("{{border}}", &style.border.to_string())
        .replace("{{radius}}", &(style.border * 8).to_string())
        .replace("{{inner}}", &(style.border * 4).to_string())
        .replace("{{background}}", &p.background)
        .replace("{{foreground}}", readable(&p.background, &p.foreground))
        .replace("{{rule}}", &p.border)
        .replace("{{frame}}", frame)
        .replace("{{heading}}", readable(&p.background, &p.accent))
        .replace("{{accent}}", &p.accent)
        .replace("{{ink}}", readable(&p.accent, &p.background))
}

pub fn picker_theme(palette: &Palette) -> Result<String, String> {
    let style = Style {
        rows: 9,
        gap: 6,
        ..Style::for_mode("core")?
    };
    Ok(menu_theme("core", &style, palette, "Search mode or theme"))
}

fn launcher(mode: &str, style: &Style, p: &Palette) -> Command {
    let mut cmd = Command::new("rofi");
    cmd.args(["-no-config", "-show", "drun", "-display-drun", "Applications"])
        .arg("-theme-str")
        .arg(menu_theme(mode, style, p, "Search applications"));
    cmd
}

fn terminal(mode: &str, style: &Style, p: &Palette) -> Result<Command, String> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("terminal requires an absolute HOME")?;
    let config = home.join(".config/kitty/bspwm.conf");
    let mut cmd = Command::new("kitty");
    match fs::metadata(&config) {
        Ok(metadata) if metadata.is_file() => {
            cmd.arg("--config").arg(&config);
        }
        Ok(_) => return Err(format!("expected a Kitty config file: {config:?}")),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{config:?}: {e}")),
    }
    let ink = readable(&p.accent, &p.background);
    for option in [
        format!("font_size={}", style.size),
        format!("background={}", p.background),
        format!("foreground={}", readable(&p.background, &p.foreground)),
        format!("active_border_color={}", p.accent),
        format!("inactive_border_color={}", p.border),
        format!("cursor={}", p.accent),
        format!("cursor_text_color={ink}"),
        format!("selection_background={}", p.accent),
        format!("selection_foreground={ink}"),
    ] {
        cmd.arg("--override").arg(option);
    }
    for (key, value) in crate::kitty::layout(mode)
        .into_iter()
        .chain(crate::kitty::tabs(mode, p))
        .chain(crate::kitty::workload(mode).iter().copied())
    {
        cmd.arg("--override").arg(format!("{key}={value}"));
    }
    Ok(cmd)
}

pub fn run(app: &str, mode: &str, name: &str, themes: &Path) -> Result<(), String> {
    let style = Style::for_mode(mode)?;
    let palette = theme::load(themes, name)?;
    let mut cmd = match app {
        "launcher" => launcher(mode, &style, &palette),
        "terminal" => terminal(mode, &style, &palette)?,
        _ => return Err(crate::USAGE.into()),
    };
    let error = cmd.exec();
    Err(format!("cannot start {:?}: {error}", cmd.get_program()))
}
