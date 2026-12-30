use crate::apps::readable;
use crate::studio::recipe::{Edge, Mode, Opacity, Position, Recipe, Size, Theme};
use crate::theme::Palette;
use std::fmt::Write;
use std::path::Path;

pub(crate) const BAR_WINDOWS: [&str; 4] = [
    "vela_bar_top",
    "vela_bar_bottom",
    "vela_bar_left",
    "vela_bar_right",
];
pub(crate) const WIDGET_WINDOW: &str = "vela_widget";
pub(crate) const POWER_WINDOW: &str = "vela_power";
pub(crate) const SWITCHER_WINDOW: &str = "vela_switcher";

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RenderedScript {
    pub(crate) name: &'static str,
    pub(crate) contents: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RenderedConfig {
    pub(crate) yuck: String,
    pub(crate) scss: String,
    pub(crate) scripts: Vec<RenderedScript>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RenderPaths<'a> {
    pub(crate) config_dir: &'a Path,
    pub(crate) eww_bin: &'a str,
    pub(crate) vela_bin: &'a str,
    pub(crate) assets_dir: &'a Path,
}

pub(crate) fn bar_window_for_edge(edge: Edge) -> Option<&'static str> {
    match edge {
        Edge::Original | Edge::Top => Some("vela_bar_top"),
        Edge::Bottom => Some("vela_bar_bottom"),
        Edge::Left => Some("vela_bar_left"),
        Edge::Right => Some("vela_bar_right"),
        Edge::Hidden => None,
    }
}

pub(crate) fn edge_token(edge: Edge) -> &'static str {
    match edge {
        Edge::Original | Edge::Top => "top",
        Edge::Bottom => "bottom",
        Edge::Left => "left",
        Edge::Right => "right",
        Edge::Hidden => "hidden",
    }
}

pub(crate) fn horizontal_height_px(size: Size) -> u16 {
    match size {
        Size::Compact => 28,
        Size::Regular => 32,
        Size::Large => 36,
    }
}

pub(crate) fn vertical_width_px(size: Size) -> u16 {
    match size {
        Size::Compact => 34,
        Size::Regular => 36,
        Size::Large => 40,
    }
}

#[allow(dead_code)]
pub(crate) fn bar_thickness_px(recipe: &Recipe) -> u32 {
    match recipe.edge {
        Edge::Left | Edge::Right => u32::from(vertical_width_px(recipe.panel_size)),
        Edge::Original | Edge::Top | Edge::Bottom => {
            u32::from(horizontal_height_px(recipe.panel_size))
        }
        Edge::Hidden => 0,
    }
}

pub(crate) fn widget_width_px(_size: Size) -> u16 {
    348
}

pub(crate) fn power_width_px() -> u16 {
    520
}

pub(crate) fn switcher_width_px() -> u16 {
    460
}

pub(crate) fn widget_anchor(position: Position) -> &'static str {
    match position {
        Position::UpperLeft => "top left",
        Position::UpperCenter => "top center",
        Position::UpperRight => "top right",
        Position::LowerLeft => "bottom left",
        Position::LowerCenter => "bottom center",
        Position::LowerRight => "bottom right",
    }
}

fn widget_offsets(position: Position) -> (&'static str, &'static str) {
    match position {
        Position::UpperLeft => ("14px", "56px"),
        Position::UpperCenter => ("0px", "56px"),
        Position::UpperRight => ("-14px", "56px"),
        Position::LowerLeft => ("14px", "-56px"),
        Position::LowerCenter => ("0px", "-56px"),
        Position::LowerRight => ("-14px", "-56px"),
    }
}

pub(crate) fn is_safe_exec_path(candidate: &str) -> bool {
    if candidate == "eww" || candidate == "vela" {
        return true;
    }
    candidate.starts_with('/')
        && candidate.len() > 1
        && candidate.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-' | b'+' | b'@' | b':')
        })
}

fn validate_safe_dir(path: &Path, label: &str) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("{label} path must be valid UTF-8"))?;
    if text.is_empty()
        || text.contains('\0')
        || text.contains('\n')
        || text.contains('\r')
        || text.contains("${")
    {
        return Err(format!("unsupported characters in {label} path"));
    }
    Ok(text.to_owned())
}

fn shell_single_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn py_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn yuck_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    out
}

fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    if hex.len() == 7 && hex.starts_with('#') {
        let r = u8::from_str_radix(&hex[1..3], 16).ok()?;
        let g = u8::from_str_radix(&hex[3..5], 16).ok()?;
        let b = u8::from_str_radix(&hex[5..7], 16).ok()?;
        Some((r, g, b))
    } else {
        None
    }
}

fn rgba(hex: &str, alpha: f32) -> String {
    if let Some((r, g, b)) = parse_hex_rgb(hex) {
        format!("rgba({r}, {g}, {b}, {alpha:.2})")
    } else {
        hex.to_owned()
    }
}

fn relative_luminance(hex: &str) -> f64 {
    let Some((r, g, b)) = parse_hex_rgb(hex) else {
        return 0.0;
    };
    let linear = |v: u8| {
        let c = f64::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

pub(crate) fn contrast_ratio(a: &str, b: &str) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

pub(crate) fn contrasting_foreground(bg: &str) -> &'static str {
    let dark = "#0B0E14";
    let light = "#F0F2F5";
    if contrast_ratio(bg, dark) >= contrast_ratio(bg, light) {
        dark
    } else {
        light
    }
}

fn island_alpha(opacity: Opacity) -> f32 {
    match opacity {
        Opacity::Opaque => 0.96,
        Opacity::Original => 0.92,
        Opacity::Percent90 => 0.90,
        Opacity::Percent80 => 0.82,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct BarPalette {
    emblem: &'static str,
    active: &'static str,
    ice: &'static str,
    ok: &'static str,
    warn: &'static str,
    surface: &'static str,
    border: &'static str,
}

impl BarPalette {
    fn resolve(theme: Theme, _palette: &Palette) -> Self {
        match theme {
            Theme::Forest => Self {
                emblem: "#C73550",
                active: "#C73550",
                ice: "#81B9D0",
                ok: "#7FA38B",
                warn: "#E4C38F",
                surface: "#0D1017",
                border: "#81B9D0",
            },
            Theme::Abyss => Self {
                emblem: "#5FD3C4",
                active: "#E6B980",
                ice: "#78A9E6",
                ok: "#5FD3C4",
                warn: "#E6B980",
                surface: "#0A131E",
                border: "#4E99A8",
            },
            Theme::Predator => Self {
                emblem: "#E61E3C",
                active: "#E8EAEE",
                ice: "#B8C0CC",
                ok: "#6FD4A8",
                warn: "#E6C47A",
                surface: "#08090C",
                border: "#D8DCE3",
            },
            Theme::Silence => Self {
                emblem: "#D96B6B",
                active: "#D4B982",
                ice: "#7FA6C7",
                ok: "#8AB89A",
                warn: "#D4B982",
                surface: "#0D0D10",
                border: "#5A6577",
            },
            Theme::Glacier => Self {
                emblem: "#74B8F7",
                active: "#C19AF5",
                ice: "#94D0FF",
                ok: "#6ED4B4",
                warn: "#F0C67F",
                surface: "#0A1226",
                border: "#74B8F7",
            },
            Theme::Nova => Self {
                emblem: "#E63244",
                active: "#F2C166",
                ice: "#6AC6D9",
                ok: "#74D4A0",
                warn: "#F2C166",
                surface: "#080608",
                border: "#E63244",
            },
            Theme::Trench => Self {
                emblem: "#5FB8AD",
                active: "#DFC078",
                ice: "#6CA2D6",
                ok: "#5FB8AD",
                warn: "#DFC078",
                surface: "#071113",
                border: "#5FB8AD",
            },
            Theme::Nocturne => Self {
                emblem: "#D64550",
                active: "#E8D7A8",
                ice: "#8899C9",
                ok: "#86C49A",
                warn: "#E8D7A8",
                surface: "#0B090B",
                border: "#D64550",
            },
            Theme::Lunar => Self {
                emblem: "#A984DB",
                active: "#D9C3A3",
                ice: "#84A6E3",
                ok: "#6EC4A8",
                warn: "#D9C3A3",
                surface: "#0B0910",
                border: "#A984DB",
            },
        }
    }
}

pub(crate) fn check_balanced_parens(yuck: &str) -> Result<(), String> {
    let mut depth: usize = 0;
    let mut in_string = false;
    let mut escaped = false;
    let mut in_comment = false;

    for ch in yuck.chars() {
        if in_comment {
            if ch == '\n' {
                in_comment = false;
            }
            continue;
        }
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            ';' => in_comment = true,
            '"' => in_string = true,
            '(' => depth += 1,
            ')' => {
                if depth == 0 {
                    return Err("unexpected closing parenthesis in eww.yuck".into());
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    if in_string {
        return Err("unterminated string literal in eww.yuck".into());
    }
    if depth != 0 {
        return Err(format!("unclosed parenthesis in eww.yuck (depth {depth})"));
    }
    Ok(())
}

pub(crate) fn render(recipe: &Recipe, palette: &Palette) -> Result<RenderedConfig, String> {
    let default_cfg = Path::new("/tmp/eww");
    let assets_dir = crate::resources::bundled_wallpapers_dir();
    render_with_paths(
        recipe,
        palette,
        RenderPaths {
            config_dir: default_cfg,
            eww_bin: "eww",
            vela_bin: "vela",
            assets_dir,
        },
    )
}

pub(crate) fn render_with_paths(
    recipe: &Recipe,
    palette: &Palette,
    paths: RenderPaths<'_>,
) -> Result<RenderedConfig, String> {
    recipe.validate()?;
    let cfg_dir = validate_safe_dir(paths.config_dir, "eww config")?;
    let assets_dir = validate_safe_dir(paths.assets_dir, "wallpapers")?;
    let eww_bin = if is_safe_exec_path(paths.eww_bin) {
        paths.eww_bin
    } else {
        "eww"
    };
    let vela_bin = if is_safe_exec_path(paths.vela_bin) {
        paths.vela_bin
    } else {
        "vela"
    };

    let yuck = render_yuck(recipe, &cfg_dir, eww_bin, vela_bin);
    check_balanced_parens(&yuck)?;
    let scss = render_scss(recipe, palette);
    if !scss.is_ascii() {
        return Err("generated eww.scss must be pure ASCII for GTK3 compatibility".into());
    }
    let scripts = render_scripts(&cfg_dir, eww_bin, &assets_dir);
    Ok(RenderedConfig {
        yuck,
        scss,
        scripts,
    })
}

fn render_yuck(recipe: &Recipe, cfg_dir: &str, eww_bin: &str, vela_bin: &str) -> String {
    let h = horizontal_height_px(recipe.panel_size);
    let w = vertical_width_px(recipe.panel_size);
    let ww = widget_width_px(recipe.panel_size);
    let pw = power_width_px();
    let sw = switcher_width_px();
    let anchor = widget_anchor(recipe.panel_position);
    let (wx, wy) = widget_offsets(recipe.panel_position);
    let active_edge = edge_token(recipe.edge);
    let current_mode = recipe.mode.as_str();
    let current_theme = recipe.theme.as_str();

    let scripts_dir = format!("{cfg_dir}/scripts");
    let ws_cmd = yuck_escape(&shell_single_quote(&format!("{scripts_dir}/workspaces.sh")));
    let sys_script = yuck_escape(&shell_single_quote(&format!("{scripts_dir}/sysinfo.sh")));
    let pulse_script = yuck_escape(&shell_single_quote(&format!(
        "{scripts_dir}/pulse_wallpaper.py"
    )));
    let eww_cmd = yuck_escape(&shell_single_quote(eww_bin));
    let vela_cmd = yuck_escape(&shell_single_quote(vela_bin));
    let cfg_quoted = yuck_escape(&shell_single_quote(cfg_dir));

    let mut out = String::with_capacity(16384);
    out.push_str(";; Managed Eww 0.6.0 X11 configuration\n");
    out.push_str(";; Native fullscreen friendly (:stacking \"bg\"), click-outside via XI2.\n\n");

    let _ = writeln!(out, "(defvar active_edge \"{active_edge}\")");
    let _ = writeln!(out, "(defvar active_mode \"{current_mode}\")");
    let _ = writeln!(out, "(defvar active_theme \"{current_theme}\")\n");

    // Event-driven bspwm workspace stream (0% idle CPU).
    let _ = writeln!(
        out,
        "(deflisten workspaces :initial \"[]\"\n  \"{ws_cmd}\")\n"
    );

    // Clock polls.
    out.push_str("(defpoll clock_time :interval \"5s\" \"date '+%H : %M'\")\n");
    out.push_str("(defpoll clock_date :interval \"60s\" \"date '+%b %d'\")\n");
    out.push_str("(defpoll clock_full :interval \"60s\" \"date '+%A, %B %d'\")\n");
    out.push_str("(defpoll clock_hh :interval \"10s\" \"date '+%H'\")\n");
    out.push_str("(defpoll clock_mm :interval \"10s\" \"date '+%M'\")\n\n");

    // Live telemetry polls with non-empty numeric initials so GTK scale never errors on "".
    let _ = writeln!(
        out,
        "(defpoll cpu_pct :interval \"4s\" :initial \"0\" \"{sys_script} cpu\")"
    );
    let _ = writeln!(
        out,
        "(defpoll ram_pct :interval \"8s\" :initial \"0\" \"{sys_script} ram\")"
    );
    let _ = writeln!(
        out,
        "(defpoll bat_pct :interval \"20s\" :initial \"0\" \"{sys_script} battery\")"
    );
    let _ = writeln!(
        out,
        "(defpoll bri_pct :interval \"4s\" :initial \"50\" \"{sys_script} brightness\")"
    );
    let _ = writeln!(
        out,
        "(defpoll vol_pct :interval \"3s\" :initial \"50\" \"{sys_script} volume\")"
    );
    let _ = writeln!(
        out,
        "(defpoll vol_muted :interval \"3s\" :initial \"false\" \"{sys_script} volume_muted\")"
    );
    let _ = writeln!(
        out,
        "(defpoll wifi_state :interval \"10s\" :initial \"Off\" \"{sys_script} wifi\")"
    );
    let _ = writeln!(
        out,
        "(defpoll media_title :interval \"4s\" :initial \"\" \"{sys_script} media\")"
    );
    let _ = writeln!(
        out,
        "(defpoll pulse_glow :interval \"3s\" :initial \"off\" \"{pulse_script} status\")"
    );
    let _ = writeln!(
        out,
        "(defpoll night_light :interval \"15s\" :initial \"off\" \"{sys_script} night_status\")\n"
    );

    // Declared defvar snapshot keys for CLI `widget open` / `widget refresh` updates.
    for (name, initial) in [
        ("borders_on", "off"),
        ("w_time", "--"),
        ("w_date", "--"),
        ("w_battery", "--"),
        ("w_cpu", "--"),
        ("w_ram", "--"),
        ("w_brightness", "--"),
        ("w_wifi", "--"),
        ("w_volume", "--"),
        ("w_media_status", "Unavailable"),
        ("w_media_track", "--"),
    ] {
        let _ = writeln!(out, "(defvar {name} \"{initial}\")");
    }
    out.push('\n');

    // Workspace dot strips (valign/halign centered so dots stay crisp circles).
    out.push_str(
        "(defwidget ws_dots_h []\n\
         \x20\x20(box :class \"ws-strip\" :orientation \"h\" :space-evenly false :spacing 8 :valign \"center\"\n\
         \x20\x20\x20\x20(for ws in workspaces\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"ws-dot ws-${ws.state}\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:valign \"center\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"Desktop ${ws.name}\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"bspc desktop -f '${ws.name}'\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(box :class \"dot-pip dot-${ws.state}\" :halign \"center\" :valign \"center\")))))\n\n",
    );

    out.push_str(
        "(defwidget ws_dots_v []\n\
         \x20\x20(box :class \"ws-strip-v\" :orientation \"v\" :space-evenly false :spacing 8 :halign \"center\"\n\
         \x20\x20\x20\x20(for ws in workspaces\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"ws-dot-v ws-${ws.state}\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:halign \"center\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"Desktop ${ws.name}\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"bspc desktop -f '${ws.name}'\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(box :class \"dot-pip-v dot-${ws.state}\" :halign \"center\" :valign \"center\")))))\n\n",
    );

    // Horizontal Floating Island Bar (Top / Bottom).
    let _ = writeln!(
        out,
        "(defwidget bar_h_content [pos_class]\n\
         \x20\x20(centerbox :class \"bar-shell ${{pos_class}}\" :orientation \"h\"\n\
         \x20\x20\x20\x20(box :class \"cluster\" :orientation \"h\" :space-evenly false :spacing 10 :halign \"start\"\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"island icon-island brand-badge\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"Apps (Left) - Control Center (Right)\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"rofi -show drun >/dev/null 2>&1 &\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onrightclick \"{sys_script} toggle_cc\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\"\u{E847}\")\n\
         \x20\x20\x20\x20\x20\x20(box :class \"island clock-island\" :orientation \"h\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"clock-date\" :text clock_date)\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"clock-sep\" :text \"|\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"clock-time\" :text clock_time)))\n\
         \x20\x20\x20\x20(box :class \"cluster\" :orientation \"h\" :space-evenly false :spacing 10 :halign \"center\"\n\
         \x20\x20\x20\x20\x20\x20(box :class \"island ws-island\" :orientation \"h\" :space-evenly false\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(ws_dots_h))\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"island media-island\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:visible \"${{media_title != ''}}\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"Play / Pause\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"playerctl play-pause >/dev/null 2>&1 || true\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 7\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"ic ic-accent\" :text \"\u{F001}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"media-txt\" :limit-width 28 :text media_title))))\n\
         \x20\x20\x20\x20(box :class \"cluster\" :orientation \"h\" :space-evenly false :spacing 10 :halign \"end\"\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"island metrics-island\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"Open Control Center\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"{sys_script} toggle_cc\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 14\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 5\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"m-key\" :text \"CPU\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"m-val\" :text \"${{cpu_pct}}%\"))\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 5\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"m-key\" :text \"RAM\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"m-val\" :text \"${{ram_pct}}%\"))\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 7\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"ic ic-ice\" :text \"\u{F185}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"m-val\" :text \"${{bri_pct}}%\"))\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 7\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"ic ic-ice\" :text \"${{vol_muted == 'true' ? '\u{F026}' : '\u{F028}'}}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"m-val\" :text \"${{vol_muted == 'true' ? 'Mute' : '${{vol_pct}}%'}}\"))\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 7\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"ic ic-ok\" :text \"\u{F240}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"m-val\" :text \"${{bat_pct}}%\"))\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"ic ${{wifi_state == 'On' ? 'ic-ice' : 'ic-muted'}}\" :text \"\u{F1EB}\")))\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"island icon-island power-badge\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"Power Menu\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"{sys_script} toggle_power\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\"\u{23FB}\"))))\n"
    );

    // Vertical Floating Island Rail (Left / Right).
    let _ = writeln!(
        out,
        "(defwidget bar_v_content [pos_class]\n\
         \x20\x20(centerbox :class \"bar-shell-v ${{pos_class}}\" :orientation \"v\"\n\
         \x20\x20\x20\x20(box :class \"cluster-v\" :orientation \"v\" :space-evenly false :spacing 10 :valign \"start\" :halign \"center\"\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"island-v brand-badge-v\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"Apps (Left) - Control Center (Right)\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"rofi -show drun >/dev/null 2>&1 &\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onrightclick \"{sys_script} toggle_cc\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\"\u{E847}\")\n\
         \x20\x20\x20\x20\x20\x20(box :class \"island-v ws-island-v\" :orientation \"v\" :space-evenly false :halign \"center\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(ws_dots_v)))\n\
         \x20\x20\x20\x20(box :class \"cluster-v\" :orientation \"v\" :space-evenly false :valign \"center\" :halign \"center\"\n\
         \x20\x20\x20\x20\x20\x20(box :class \"island-v clock-island-v\" :orientation \"v\" :space-evenly false :spacing 2 :halign \"center\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"clock-hh-v\" :text clock_hh)\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"clock-mm-v\" :text clock_mm)))\n\
         \x20\x20\x20\x20(box :class \"cluster-v\" :orientation \"v\" :space-evenly false :spacing 10 :valign \"end\" :halign \"center\"\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"island-v metrics-island-v\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"CPU ${{cpu_pct}}% | RAM ${{ram_pct}}% | Vol ${{vol_pct}}% | Bat ${{bat_pct}}%\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"{sys_script} toggle_cc\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"v\" :space-evenly false :spacing 10\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"v\" :space-evenly false :spacing 1\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"ic-v ic-ice\" :text \"${{vol_muted == 'true' ? '\u{F026}' : '\u{F028}'}}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"m-val-v\" :text \"${{vol_pct}}\"))\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"v\" :space-evenly false :spacing 1\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"ic-v ic-ice\" :text \"\u{F185}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"m-val-v\" :text \"${{bri_pct}}\"))\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"v\" :space-evenly false :spacing 1\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"ic-v ic-ok\" :text \"\u{F240}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"m-val-v\" :text \"${{bat_pct}}\"))\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"ic-v ${{wifi_state == 'On' ? 'ic-ice' : 'ic-muted'}}\" :text \"\u{F1EB}\")))\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"island-v power-badge-v\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"Power Menu\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"{sys_script} toggle_power\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\"\u{23FB}\"))))\n"
    );

    // Floating Control Center (Sliders, Media, 2x2 Cards, Edge Switcher, Pulse Wallpaper, Power Footer).
    let _ = writeln!(
        out,
        "(defwidget cc_content []\n\
         \x20\x20(box :class \"cc-root\" :orientation \"v\" :space-evenly false :spacing 14\n\
         \x20\x20\x20\x20(box :class \"cc-header\" :orientation \"h\" :space-evenly false :spacing 10\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"v\" :space-evenly false :spacing 2 :hexpand true\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"cc-clock\" :halign \"start\" :text clock_time)\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"cc-date\" :halign \"start\" :text clock_full))\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"cc-night ${{night_light == 'on' ? 'cc-night-active' : ''}}\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:valign \"start\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"Night Light (3800K)\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"{sys_script} toggle_night\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\"\u{F186}\")\n\
         \x20\x20\x20\x20\x20\x20(button\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:class \"cc-close\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:valign \"start\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:tooltip \"Close\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20:onclick \"{sys_script} close_cc\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\"×\"))\n\
         \x20\x20\x20\x20(box :class \"cc-card\" :orientation \"v\" :space-evenly false :spacing 12\n\
         \x20\x20\x20\x20\x20\x20(box :class \"slider-row\" :orientation \"h\" :space-evenly false :spacing 10\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"cc-ic ic-ice\" :text \"${{vol_muted == 'true' ? '\u{F026}' : '\u{F028}'}}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(scale\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:class \"cc-scale scale-vol\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:hexpand true\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:min 0\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:max 101\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:value vol_pct\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:onchange \"{sys_script} set_volume {{}}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"slider-val\" :halign \"end\" :text \"${{vol_pct}}%\"))\n\
         \x20\x20\x20\x20\x20\x20(box :class \"slider-row\" :orientation \"h\" :space-evenly false :spacing 10\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"cc-ic ic-warn\" :text \"\u{F185}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(scale\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:class \"cc-scale scale-bri\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:hexpand true\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:min 5\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:max 101\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:value bri_pct\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20:onchange \"{sys_script} set_brightness {{}}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"slider-val\" :halign \"end\" :text \"${{bri_pct}}%\")))\n\
         \x20\x20\x20\x20(box :class \"cc-card media-card\" :orientation \"v\" :space-evenly false :spacing 10 :visible \"${{media_title != ''}}\"\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"cc-ic ic-accent\" :text \"\u{F001}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"cc-media-title\" :halign \"start\" :hexpand true :limit-width 28 :text media_title))\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"cc-pill-btn\" :onclick \"playerctl previous >/dev/null 2>&1 || true\" \"\u{F048}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"cc-pill-btn cc-pill-accent\" :onclick \"playerctl play-pause >/dev/null 2>&1 || true\" \"\u{F04B}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"cc-pill-btn\" :onclick \"playerctl next >/dev/null 2>&1 || true\" \"\u{F051}\")))\n\
         \x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 10\n\
         \x20\x20\x20\x20\x20\x20(box :class \"cc-tile\" :orientation \"v\" :space-evenly false :spacing 4\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"tile-lbl\" :halign \"start\" :text \"CPU\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"tile-val\" :halign \"start\" :text \"${{cpu_pct}}%\"))\n\
         \x20\x20\x20\x20\x20\x20(box :class \"cc-tile\" :orientation \"v\" :space-evenly false :spacing 4\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"tile-lbl\" :halign \"start\" :text \"MEMORY\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"tile-val\" :halign \"start\" :text \"${{ram_pct}}%\")))\n\
         \x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 10\n\
         \x20\x20\x20\x20\x20\x20(box :class \"cc-tile\" :orientation \"v\" :space-evenly false :spacing 4\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"tile-lbl\" :halign \"start\" :text \"BATTERY\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"tile-val\" :halign \"start\" :text \"${{bat_pct}}%\"))\n\
         \x20\x20\x20\x20\x20\x20(box :class \"cc-tile\" :orientation \"v\" :space-evenly false :spacing 4\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"tile-lbl\" :halign \"start\" :text \"WI-FI\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"tile-val\" :halign \"start\" :text wifi_state)))\n\
         \x20\x20\x20\x20(box :class \"cc-card\" :orientation \"v\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20(label :class \"tile-lbl\" :halign \"start\" :text \"BAR POSITION\")\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 6\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{active_edge == 'top' ? 'edge-active' : ''}}\" :onclick \"{sys_script} switch_bar top\" \"Top\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{active_edge == 'bottom' ? 'edge-active' : ''}}\" :onclick \"{sys_script} switch_bar bottom\" \"Bot\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{active_edge == 'left' ? 'edge-active' : ''}}\" :onclick \"{sys_script} switch_bar left\" \"Left\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{active_edge == 'right' ? 'edge-active' : ''}}\" :onclick \"{sys_script} switch_bar right\" \"Right\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{active_edge == 'hidden' ? 'edge-active' : ''}}\" :onclick \"{sys_script} switch_bar hidden\" \"Hide\")))\n\
         \x20\x20\x20\x20(box :class \"cc-card\" :orientation \"v\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(label :class \"tile-lbl\" :halign \"start\" :hexpand true :valign \"center\" :text \"PULSE WALLPAPER\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn pulse-off-btn ${{pulse_glow == 'off' ? 'edge-active' : ''}}\" :onclick \"{pulse_script} stop >/dev/null 2>&1; {eww_cmd} -c {cfg_quoted} poll pulse_glow\" \"Off\"))\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 6\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{pulse_glow == 'forest' ? 'edge-active' : ''}}\" :onclick \"{pulse_script} start forest >/dev/null 2>&1; {eww_cmd} -c {cfg_quoted} poll pulse_glow\" \"Forest\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{pulse_glow == 'predator' ? 'edge-active' : ''}}\" :onclick \"{pulse_script} start predator >/dev/null 2>&1; {eww_cmd} -c {cfg_quoted} poll pulse_glow\" \"Orca\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{pulse_glow == 'abyss' ? 'edge-active' : ''}}\" :onclick \"{pulse_script} start abyss >/dev/null 2>&1; {eww_cmd} -c {cfg_quoted} poll pulse_glow\" \"Abyss\"))\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 6\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{pulse_glow == 'glacier' ? 'edge-active' : ''}}\" :onclick \"{pulse_script} start glacier >/dev/null 2>&1; {eww_cmd} -c {cfg_quoted} poll pulse_glow\" \"Seal\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{pulse_glow == 'silence' ? 'edge-active' : ''}}\" :onclick \"{pulse_script} start silence >/dev/null 2>&1; {eww_cmd} -c {cfg_quoted} poll pulse_glow\" \"Spider\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{pulse_glow == 'nova' ? 'edge-active' : ''}}\" :onclick \"{pulse_script} start nova >/dev/null 2>&1; {eww_cmd} -c {cfg_quoted} poll pulse_glow\" \"Nova\"))\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 6\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{pulse_glow == 'trench' ? 'edge-active' : ''}}\" :onclick \"{pulse_script} start trench >/dev/null 2>&1; {eww_cmd} -c {cfg_quoted} poll pulse_glow\" \"Trench\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{pulse_glow == 'nocturne' ? 'edge-active' : ''}}\" :onclick \"{pulse_script} start nocturne >/dev/null 2>&1; {eww_cmd} -c {cfg_quoted} poll pulse_glow\" \"Nocturne\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"edge-btn ${{pulse_glow == 'lunar' ? 'edge-active' : ''}}\" :onclick \"{pulse_script} start lunar >/dev/null 2>&1; {eww_cmd} -c {cfg_quoted} poll pulse_glow\" \"Lunar\")))\n\
         \x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 8\n\
         \x20\x20\x20\x20\x20\x20(button :class \"cc-pill-btn ${{borders_on == 'on' ? 'edge-active' : ''}}\" :tooltip \"Window Borders\" :onclick \"{sys_script} toggle_borders\" \"\u{F096}\")\n\
         \x20\x20\x20\x20\x20\x20(button :class \"cc-pill-btn\" :tooltip \"Lock\" :onclick \"{sys_script} close_cc; slimlock &\" \"\u{F023}\")\n\
         \x20\x20\x20\x20\x20\x20(button :class \"cc-pill-btn\" :tooltip \"Sleep\" :onclick \"{sys_script} close_cc; systemctl suspend\" \"\u{F186}\")\n\
         \x20\x20\x20\x20\x20\x20(button :class \"cc-pill-btn\" :tooltip \"Log out\" :onclick \"{sys_script} close_cc; bspc quit\" \"\u{F08B}\")\n\
         \x20\x20\x20\x20\x20\x20(button :class \"cc-pill-btn cc-pill-danger\" :tooltip \"Power Modal\" :onclick \"{sys_script} toggle_power\" \"\u{23FB}\"))))\n"
    );

    // Centered Obsidian Power Modal (replaces Rofi "System filter" dialog).
    let _ = writeln!(
        out,
        "(defwidget power_content []\n\
         \x20\x20(box :class \"pm-root\" :orientation \"v\" :space-evenly false :spacing 16\n\
         \x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 10\n\
         \x20\x20\x20\x20\x20\x20(label :class \"pm-title\" :halign \"start\" :hexpand true :text \"Session\")\n\
         \x20\x20\x20\x20\x20\x20(button :class \"cc-close\" :tooltip \"Close\" :onclick \"{sys_script} close_power\" \"×\"))\n\
         \x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 12\n\
         \x20\x20\x20\x20\x20\x20(button :class \"pm-btn\" :onclick \"{sys_script} close_power; slimlock &\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"v\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"pm-ic ic-ice\" :text \"\u{F023}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"pm-lbl\" :text \"Lock\")))\n\
         \x20\x20\x20\x20\x20\x20(button :class \"pm-btn\" :onclick \"{sys_script} close_power; systemctl suspend\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"v\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"pm-ic ic-ice\" :text \"\u{F186}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"pm-lbl\" :text \"Sleep\")))\n\
         \x20\x20\x20\x20\x20\x20(button :class \"pm-btn\" :onclick \"{sys_script} close_power; bspc quit\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"v\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"pm-ic ic-warn\" :text \"\u{F08B}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"pm-lbl\" :text \"Log out\")))\n\
         \x20\x20\x20\x20\x20\x20(button :class \"pm-btn\" :onclick \"{sys_script} close_power; systemctl reboot\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"v\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"pm-ic ic-warn\" :text \"\u{F021}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"pm-lbl\" :text \"Restart\")))\n\
         \x20\x20\x20\x20\x20\x20(button :class \"pm-btn pm-btn-danger\" :onclick \"{sys_script} close_power; systemctl poweroff\"\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(box :orientation \"v\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"pm-ic ic-accent\" :text \"\u{23FB}\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20(label :class \"pm-lbl\" :text \"Power off\"))))))\n"
    );

    // Centered Obsidian Profile & Theme Switcher Modal.
    let _ = writeln!(
        out,
        "(defwidget switcher_content []\n\
         \x20\x20(box :class \"sw-root\" :orientation \"v\" :space-evenly false :spacing 16\n\
         \x20\x20\x20\x20(box :orientation \"h\" :space-evenly false :spacing 10\n\
         \x20\x20\x20\x20\x20\x20(label :class \"sw-title\" :halign \"start\" :hexpand true :text \"Desktop Profile\")\n\
         \x20\x20\x20\x20\x20\x20(button :class \"cc-close\" :tooltip \"Close\" :onclick \"{sys_script} close_switcher\" \"×\"))\n\
         \x20\x20\x20\x20(box :class \"cc-card\" :orientation \"v\" :space-evenly false :spacing 10\n\
         \x20\x20\x20\x20\x20\x20(label :class \"tile-lbl\" :halign \"start\" :text \"MODE\")\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_mode == 'zero' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile zero {current_theme} </dev/null >/dev/null 2>&1 &\" \"Zero\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_mode == 'core' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile core {current_theme} </dev/null >/dev/null 2>&1 &\" \"Core\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_mode == 'pulse' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile pulse {current_theme} </dev/null >/dev/null 2>&1 &\" \"Pulse\")))\n\
         \x20\x20\x20\x20(box :class \"cc-card\" :orientation \"v\" :space-evenly false :spacing 8\n\
         \x20\x20\x20\x20\x20\x20(label :class \"tile-lbl\" :halign \"start\" :text \"THEME\")\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 6\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_theme == 'forest' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile {current_mode} forest </dev/null >/dev/null 2>&1 &\" \"Forest\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_theme == 'abyss' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile {current_mode} abyss </dev/null >/dev/null 2>&1 &\" \"Abyss\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_theme == 'predator' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile {current_mode} predator </dev/null >/dev/null 2>&1 &\" \"Predator\"))\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 6\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_theme == 'glacier' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile {current_mode} glacier </dev/null >/dev/null 2>&1 &\" \"Glacier\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_theme == 'silence' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile {current_mode} silence </dev/null >/dev/null 2>&1 &\" \"Silence\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_theme == 'nova' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile {current_mode} nova </dev/null >/dev/null 2>&1 &\" \"Nova\"))\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 6\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_theme == 'trench' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile {current_mode} trench </dev/null >/dev/null 2>&1 &\" \"Trench\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_theme == 'nocturne' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile {current_mode} nocturne </dev/null >/dev/null 2>&1 &\" \"Nocturne\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-btn ${{active_theme == 'lunar' ? 'sw-active' : ''}}\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile {current_mode} lunar </dev/null >/dev/null 2>&1 &\" \"Lunar\")))\n\
         \x20\x20\x20\x20(box :class \"cc-card\" :orientation \"v\" :space-evenly false :spacing 10\n\
         \x20\x20\x20\x20\x20\x20(label :class \"tile-lbl\" :halign \"start\" :text \"QUICK\")\n\
         \x20\x20\x20\x20\x20\x20(box :orientation \"h\" :space-evenly true :spacing 8\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-quick-btn\" :onclick \"{sys_script} open_cc\" \"Control Center\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-quick-btn\" :onclick \"{sys_script} open_power\" \"Power\")\n\
         \x20\x20\x20\x20\x20\x20\x20\x20(button :class \"sw-quick-btn sw-quick-danger\" :onclick \"{eww_cmd} -c {cfg_quoted} close {SWITCHER_WINDOW} >/dev/null 2>&1; nohup {vela_cmd} profile --restore </dev/null >/dev/null 2>&1 &\" \"Restore\")))))\n"
    );

    // 4-Edge Bar Windows (:stacking "bg" so bspwm fullscreen covers the bar natively).
    let _ = writeln!(
        out,
        "(defwindow vela_bar_top\n\
         \x20\x20:monitor 0\n\
         \x20\x20:geometry (geometry :x \"0px\" :y \"0px\" :width \"100%\" :height \"{h}px\" :anchor \"top center\")\n\
         \x20\x20:stacking \"bg\"\n\
         \x20\x20:reserve (struts :distance \"{h}px\" :side \"top\")\n\
         \x20\x20:windowtype \"dock\"\n\
         \x20\x20:wm-ignore false\n\
         \x20\x20(bar_h_content :pos_class \"pos-top\"))\n"
    );
    let _ = writeln!(
        out,
        "(defwindow vela_bar_bottom\n\
         \x20\x20:monitor 0\n\
         \x20\x20:geometry (geometry :x \"0px\" :y \"0px\" :width \"100%\" :height \"{h}px\" :anchor \"bottom center\")\n\
         \x20\x20:stacking \"bg\"\n\
         \x20\x20:reserve (struts :distance \"{h}px\" :side \"bottom\")\n\
         \x20\x20:windowtype \"dock\"\n\
         \x20\x20:wm-ignore false\n\
         \x20\x20(bar_h_content :pos_class \"pos-bottom\"))\n"
    );
    let _ = writeln!(
        out,
        "(defwindow vela_bar_left\n\
         \x20\x20:monitor 0\n\
         \x20\x20:geometry (geometry :x \"0px\" :y \"0px\" :width \"{w}px\" :height \"100%\" :anchor \"center left\")\n\
         \x20\x20:stacking \"bg\"\n\
         \x20\x20:reserve (struts :distance \"{w}px\" :side \"left\")\n\
         \x20\x20:windowtype \"dock\"\n\
         \x20\x20:wm-ignore false\n\
         \x20\x20(bar_v_content :pos_class \"pos-left\"))\n"
    );
    let _ = writeln!(
        out,
        "(defwindow vela_bar_right\n\
         \x20\x20:monitor 0\n\
         \x20\x20:geometry (geometry :x \"0px\" :y \"0px\" :width \"{w}px\" :height \"100%\" :anchor \"center right\")\n\
         \x20\x20:stacking \"bg\"\n\
         \x20\x20:reserve (struts :distance \"{w}px\" :side \"right\")\n\
         \x20\x20:windowtype \"dock\"\n\
         \x20\x20:wm-ignore false\n\
         \x20\x20(bar_v_content :pos_class \"pos-right\"))\n"
    );

    // Floating Control Center (click-outside handled via xinput XI2, zero backdrop windows).
    let _ = writeln!(
        out,
        "(defwindow {WIDGET_WINDOW}\n\
         \x20\x20:monitor 0\n\
         \x20\x20:geometry (geometry :x \"{wx}\" :y \"{wy}\" :width \"{ww}px\" :anchor \"{anchor}\")\n\
         \x20\x20:stacking \"fg\"\n\
         \x20\x20:windowtype \"dialog\"\n\
         \x20\x20:wm-ignore true\n\
         \x20\x20(cc_content))\n"
    );

    // Centered Obsidian Power Modal (click-outside handled via xinput XI2).
    let _ = writeln!(
        out,
        "(defwindow {POWER_WINDOW}\n\
         \x20\x20:monitor 0\n\
         \x20\x20:geometry (geometry :x \"0px\" :y \"0px\" :width \"{pw}px\" :anchor \"center\")\n\
         \x20\x20:stacking \"fg\"\n\
         \x20\x20:windowtype \"dialog\"\n\
         \x20\x20:wm-ignore true\n\
         \x20\x20(power_content))\n"
    );

    // Centered Obsidian Profile & Theme Switcher Modal (click-outside handled via xinput XI2).
    let _ = writeln!(
        out,
        "(defwindow {SWITCHER_WINDOW}\n\
         \x20\x20:monitor 0\n\
         \x20\x20:geometry (geometry :x \"0px\" :y \"0px\" :width \"{sw}px\" :anchor \"center\")\n\
         \x20\x20:stacking \"fg\"\n\
         \x20\x20:windowtype \"dialog\"\n\
         \x20\x20:wm-ignore true\n\
         \x20\x20(switcher_content))"
    );

    out
}

fn render_scss(recipe: &Recipe, palette: &Palette) -> String {
    let bp = BarPalette::resolve(recipe.bar_palette, palette);
    let transparent_core = recipe.mode == Mode::Core;
    let island_bg = if transparent_core {
        "transparent".to_owned()
    } else {
        rgba(bp.surface, island_alpha(recipe.opacity))
    };
    let cc_bg = rgba(bp.surface, 0.96);
    let pm_bg = rgba(bp.surface, 0.97);
    let card_bg = rgba(&palette.border, 0.34);
    let pill_bg = rgba(&palette.border, 0.44);
    let edge_btn_bg = rgba(bp.surface, 0.65);

    let fg = readable(bp.surface, &palette.foreground);
    let emblem = bp.emblem;
    let active = bp.active;
    let active_fg = contrasting_foreground(active);
    let ice = bp.ice;
    let ok = bp.ok;
    let warn = bp.warn;
    let muted_txt = "#9AA7B8";
    let dim_txt = "#7E8B9E";
    let muted_ic = "#566070";

    let border_island = if transparent_core {
        "transparent".to_owned()
    } else {
        rgba(bp.border, 0.22)
    };
    let core_hover_bg = "rgba(240, 242, 245, 0.10)";
    let interactive_hover_bg = if transparent_core {
        core_hover_bg.to_owned()
    } else {
        rgba(bp.surface, 0.96)
    };
    let border_cc = rgba(bp.border, 0.26);
    let border_card = rgba(bp.border, 0.16);
    let border_hover = rgba(bp.border, 0.48);
    let border_sep = rgba(bp.border, 0.35);
    let dot_empty = rgba(fg, 0.22);
    let trough_bg = rgba(fg, 0.12);
    let close_bg = rgba(fg, 0.06);
    let close_border = rgba(fg, 0.08);
    let emblem_hover_soft = if transparent_core {
        core_hover_bg.to_owned()
    } else {
        rgba(emblem, 0.24)
    };
    let emblem_hover_modal = rgba(emblem, 0.24);
    let emblem_hover_strong = rgba(emblem, 0.35);
    let emblem_border_soft = rgba(emblem, 0.55);
    let emblem_border_strong = rgba(emblem, 0.70);
    let active_hover_modal = rgba(active, 0.22);
    let active_border_soft = rgba(active, 0.55);
    let ice_hover_soft = rgba(ice, 0.22);
    let night_hover_bg = rgba(warn, 0.16);
    let night_active_bg = rgba(warn, 0.22);
    let night_active_border = rgba(warn, 0.65);

    format!(
        "/* Managed Eww 0.6.0 GTK3 CSS - Pure ASCII ONLY */\n\
         * {{\n\
         \x20\x20all: unset;\n\
         \x20\x20font-family: \"Inter\", \"Hack Nerd Font\", sans-serif;\n\
         }}\n\
         \n\
         window {{\n\
         \x20\x20background-color: transparent;\n\
         }}\n\
         \n\
         /* Horizontal Bar Shell */\n\
         .bar-shell {{\n\
         \x20\x20background-color: transparent;\n\
         }}\n\
         .pos-top {{\n\
         \x20\x20padding: 5px 10px 0px 10px;\n\
         }}\n\
         .pos-bottom {{\n\
         \x20\x20padding: 0px 10px 5px 10px;\n\
         }}\n\
         \n\
         /* Vertical Bar Shell */\n\
         .bar-shell-v {{\n\
         \x20\x20background-color: transparent;\n\
         }}\n\
         .pos-left {{\n\
         \x20\x20padding: 8px 0px 8px 7px;\n\
         }}\n\
         .pos-right {{\n\
         \x20\x20padding: 8px 7px 8px 0px;\n\
         }}\n\
         \n\
         /* Floating Islands (Horizontal) */\n\
         .island {{\n\
         \x20\x20background-color: {island_bg};\n\
         \x20\x20color: {fg};\n\
         \x20\x20border: 1px solid {border_island};\n\
         \x20\x20border-radius: 8px;\n\
         \x20\x20padding: 0px 8px;\n\
         \x20\x20min-height: 25px;\n\
         }}\n\
         \n\
         .icon-island {{\n\
         \x20\x20padding: 0px 7px;\n\
         \x20\x20min-width: 14px;\n\
         \x20\x20font-family: \"Hack Nerd Font\", \"FontAwesome\", sans-serif;\n\
         \x20\x20font-size: 16px;\n\
         }}\n\
         \n\
         .brand-badge {{\n\
         \x20\x20font-family: \"Hack Nerd Font Mono\", \"Hack Nerd Font\", sans-serif;\n\
         \x20\x20font-size: 20px;\n\
         \x20\x20padding: 0px 7px;\n\
         \x20\x20color: {emblem};\n\
         }}\n\
         .brand-badge:hover {{\n\
         \x20\x20background-color: {emblem_hover_soft};\n\
         \x20\x20border-color: {emblem_border_soft};\n\
         }}\n\
         \n\
         .power-badge {{\n\
         \x20\x20color: {ice};\n\
         }}\n\
         .power-badge:hover {{\n\
         \x20\x20background-color: {emblem_hover_soft};\n\
         \x20\x20border-color: {emblem_border_soft};\n\
         \x20\x20color: {fg};\n\
         }}\n\
         \n\
         .clock-date {{\n\
         \x20\x20font-size: 12px;\n\
         \x20\x20font-weight: 500;\n\
         \x20\x20color: {muted_txt};\n\
         }}\n\
         .clock-sep {{\n\
         \x20\x20font-size: 12px;\n\
         \x20\x20color: {border_sep};\n\
         }}\n\
         .clock-time {{\n\
         \x20\x20font-size: 14px;\n\
         \x20\x20font-weight: 700;\n\
         \x20\x20color: {fg};\n\
         }}\n\
         \n\
         /* Workspace Dots (Horizontal) */\n\
         .ws-island {{\n\
         \x20\x20padding: 0px 16px;\n\
         }}\n\
         .ws-dot {{\n\
         \x20\x20padding: 6px 2px;\n\
         }}\n\
         .dot-pip {{\n\
         \x20\x20min-width: 7px;\n\
         \x20\x20min-height: 7px;\n\
         \x20\x20border-radius: 99px;\n\
         \x20\x20background-color: {dot_empty};\n\
         }}\n\
         .dot-occupied {{\n\
         \x20\x20min-width: 8px;\n\
         \x20\x20min-height: 8px;\n\
         \x20\x20background-color: {ice};\n\
         }}\n\
         .dot-focused {{\n\
         \x20\x20min-width: 22px;\n\
         \x20\x20min-height: 7px;\n\
         \x20\x20background-color: {active};\n\
         }}\n\
         .dot-urgent {{\n\
         \x20\x20min-width: 10px;\n\
         \x20\x20min-height: 10px;\n\
         \x20\x20background-color: {warn};\n\
         }}\n\
         .ws-dot:hover .dot-pip {{\n\
         \x20\x20background-color: {fg};\n\
         }}\n\
         \n\
         /* Media and Metrics (Horizontal) */\n\
         .media-island {{\n\
         \x20\x20padding: 0px 9px;\n\
         }}\n\
         .media-island:hover {{\n\
         \x20\x20background-color: {interactive_hover_bg};\n\
         \x20\x20border-color: {emblem_border_soft};\n\
         }}\n\
         .media-txt {{\n\
         \x20\x20font-size: 12px;\n\
         \x20\x20font-weight: 500;\n\
         \x20\x20color: {fg};\n\
         }}\n\
         \n\
         .metrics-island:hover {{\n\
         \x20\x20background-color: {interactive_hover_bg};\n\
         \x20\x20border-color: {border_hover};\n\
         }}\n\
         .m-key {{\n\
         \x20\x20font-size: 11px;\n\
         \x20\x20font-weight: 600;\n\
         \x20\x20color: {dim_txt};\n\
         }}\n\
         .m-val {{\n\
         \x20\x20font-size: 13px;\n\
         \x20\x20font-weight: 600;\n\
         \x20\x20color: {fg};\n\
         }}\n\
         .ic {{\n\
         \x20\x20font-family: \"Hack Nerd Font\", \"FontAwesome\", sans-serif;\n\
         \x20\x20font-size: 15px;\n\
         \x20\x20min-width: 16px;\n\
         }}\n\
         .ic-accent {{ color: {emblem}; }}\n\
         .ic-ice    {{ color: {ice}; }}\n\
         .ic-ok     {{ color: {ok}; }}\n\
         .ic-warn   {{ color: {warn}; }}\n\
         .ic-muted  {{ color: {muted_ic}; }}\n\
         \n\
         /* Floating Islands (Vertical Rail) */\n\
         .island-v {{\n\
         \x20\x20background-color: {island_bg};\n\
         \x20\x20color: {fg};\n\
         \x20\x20border: 1px solid {border_island};\n\
         \x20\x20border-radius: 8px;\n\
         \x20\x20padding: 5px 0px;\n\
         \x20\x20min-width: 27px;\n\
         }}\n\
         .brand-badge-v {{\n\
         \x20\x20font-family: \"Hack Nerd Font Mono\", \"Hack Nerd Font\", sans-serif;\n\
         \x20\x20font-size: 20px;\n\
         \x20\x20color: {emblem};\n\
         \x20\x20padding: 3px 0px;\n\
         }}\n\
         .brand-badge-v:hover {{\n\
         \x20\x20background-color: {emblem_hover_soft};\n\
         \x20\x20border-color: {emblem_border_soft};\n\
         }}\n\
         .power-badge-v {{\n\
         \x20\x20font-family: \"Hack Nerd Font\", \"FontAwesome\", sans-serif;\n\
         \x20\x20font-size: 16px;\n\
         \x20\x20color: {ice};\n\
         \x20\x20padding: 4px 0px;\n\
         }}\n\
         .power-badge-v:hover {{\n\
         \x20\x20background-color: {emblem_hover_soft};\n\
         \x20\x20color: {fg};\n\
         }}\n\
         .ws-island-v {{\n\
         \x20\x20padding: 8px 0px;\n\
         }}\n\
         .ws-dot-v {{\n\
         \x20\x20padding: 2px 4px;\n\
         }}\n\
         .dot-pip-v {{\n\
         \x20\x20min-width: 8px;\n\
         \x20\x20min-height: 8px;\n\
         \x20\x20border-radius: 99px;\n\
         \x20\x20background-color: {dot_empty};\n\
         }}\n\
         .dot-pip-v.dot-occupied {{\n\
         \x20\x20min-width: 9px;\n\
         \x20\x20min-height: 9px;\n\
         \x20\x20background-color: {ice};\n\
         }}\n\
         .dot-pip-v.dot-focused {{\n\
         \x20\x20min-width: 8px;\n\
         \x20\x20min-height: 22px;\n\
         \x20\x20background-color: {active};\n\
         }}\n\
         .clock-island-v {{\n\
         \x20\x20padding: 6px 0px;\n\
         }}\n\
         .clock-hh-v {{\n\
         \x20\x20font-size: 14px;\n\
         \x20\x20font-weight: 700;\n\
         \x20\x20color: {fg};\n\
         }}\n\
         .clock-mm-v {{\n\
         \x20\x20font-size: 14px;\n\
         \x20\x20font-weight: 700;\n\
         \x20\x20color: {active};\n\
         }}\n\
         .metrics-island-v {{\n\
         \x20\x20padding: 8px 0px;\n\
         }}\n\
         .metrics-island-v:hover {{\n\
         \x20\x20background-color: {interactive_hover_bg};\n\
         \x20\x20border-color: {border_hover};\n\
         }}\n\
         .ic-v {{\n\
         \x20\x20font-family: \"Hack Nerd Font\", \"FontAwesome\", sans-serif;\n\
         \x20\x20font-size: 15px;\n\
         }}\n\
         .m-val-v {{\n\
         \x20\x20font-size: 11px;\n\
         \x20\x20font-weight: 600;\n\
         \x20\x20color: {muted_txt};\n\
         }}\n\
         \n\
         /* Floating Control Center */\n\
         .cc-root {{\n\
         \x20\x20background-color: {cc_bg};\n\
         \x20\x20color: {fg};\n\
         \x20\x20border: 1px solid {border_cc};\n\
         \x20\x20border-radius: 16px;\n\
         \x20\x20padding: 18px;\n\
         }}\n\
         \n\
         .cc-clock {{\n\
         \x20\x20font-size: 26px;\n\
         \x20\x20font-weight: 700;\n\
         \x20\x20color: {fg};\n\
         }}\n\
         .cc-date {{\n\
         \x20\x20font-size: 12px;\n\
         \x20\x20font-weight: 500;\n\
         \x20\x20color: {ice};\n\
         }}\n\
         .cc-close {{\n\
         \x20\x20font-size: 14px;\n\
         \x20\x20font-weight: 700;\n\
         \x20\x20color: {muted_txt};\n\
         \x20\x20background-color: {close_bg};\n\
         \x20\x20border: 1px solid {close_border};\n\
         \x20\x20border-radius: 8px;\n\
         \x20\x20padding: 5px 10px;\n\
         }}\n\
         .cc-close:hover {{\n\
         \x20\x20background-color: {emblem_hover_modal};\n\
         \x20\x20border-color: {emblem_border_soft};\n\
         \x20\x20color: {fg};\n\
         }}\n\
         .cc-night {{\n\
         \x20\x20font-family: \"Hack Nerd Font\", \"FontAwesome\", sans-serif;\n\
         \x20\x20font-size: 14px;\n\
         \x20\x20color: {muted_txt};\n\
         \x20\x20background-color: {close_bg};\n\
         \x20\x20border: 1px solid {close_border};\n\
         \x20\x20border-radius: 8px;\n\
         \x20\x20padding: 5px 10px;\n\
         }}\n\
         .cc-night:hover {{\n\
         \x20\x20background-color: {night_hover_bg};\n\
         \x20\x20border-color: {night_active_border};\n\
         \x20\x20color: {warn};\n\
         }}\n\
         .cc-night-active {{\n\
         \x20\x20background-color: {night_active_bg};\n\
         \x20\x20border-color: {night_active_border};\n\
         \x20\x20color: {warn};\n\
         }}\n\
         .cc-night-active:hover {{\n\
         \x20\x20background-color: {night_active_bg};\n\
         \x20\x20border-color: {warn};\n\
         \x20\x20color: {fg};\n\
         }}\n\
         \n\
         .cc-card {{\n\
         \x20\x20background-color: {card_bg};\n\
         \x20\x20border: 1px solid {border_card};\n\
         \x20\x20border-radius: 12px;\n\
         \x20\x20padding: 12px 14px;\n\
         }}\n\
         .cc-ic {{\n\
         \x20\x20font-family: \"Hack Nerd Font\", \"FontAwesome\", sans-serif;\n\
         \x20\x20font-size: 14px;\n\
         \x20\x20min-width: 18px;\n\
         }}\n\
         .slider-val {{\n\
         \x20\x20font-size: 12px;\n\
         \x20\x20font-weight: 600;\n\
         \x20\x20color: {muted_txt};\n\
         \x20\x20min-width: 34px;\n\
         }}\n\
         \n\
         scale trough {{\n\
         \x20\x20background-color: {trough_bg};\n\
         \x20\x20border-radius: 99px;\n\
         \x20\x20min-height: 6px;\n\
         }}\n\
         scale trough highlight {{\n\
         \x20\x20border-radius: 99px;\n\
         }}\n\
         .scale-vol trough highlight {{\n\
         \x20\x20background-color: {ice};\n\
         }}\n\
         .scale-bri trough highlight {{\n\
         \x20\x20background-color: {warn};\n\
         }}\n\
         scale slider {{\n\
         \x20\x20background-color: {fg};\n\
         \x20\x20border-radius: 99px;\n\
         \x20\x20min-width: 14px;\n\
         \x20\x20min-height: 14px;\n\
         \x20\x20margin: -4px 0px;\n\
         }}\n\
         \n\
         .cc-tile {{\n\
         \x20\x20background-color: {card_bg};\n\
         \x20\x20border: 1px solid {border_card};\n\
         \x20\x20border-radius: 12px;\n\
         \x20\x20padding: 10px 14px;\n\
         }}\n\
         .tile-lbl {{\n\
         \x20\x20font-size: 10px;\n\
         \x20\x20font-weight: 700;\n\
         \x20\x20color: {dim_txt};\n\
         }}\n\
         .tile-val {{\n\
         \x20\x20font-size: 16px;\n\
         \x20\x20font-weight: 700;\n\
         \x20\x20color: {fg};\n\
         }}\n\
         \n\
         .cc-media-title {{\n\
         \x20\x20font-size: 13px;\n\
         \x20\x20font-weight: 600;\n\
         \x20\x20color: {fg};\n\
         }}\n\
         \n\
         .cc-pill-btn {{\n\
         \x20\x20font-family: \"Hack Nerd Font\", \"FontAwesome\", sans-serif;\n\
         \x20\x20font-size: 13px;\n\
         \x20\x20color: {fg};\n\
         \x20\x20background-color: {pill_bg};\n\
         \x20\x20border: 1px solid {border_card};\n\
         \x20\x20border-radius: 10px;\n\
         \x20\x20padding: 9px 0px;\n\
         }}\n\
         .cc-pill-btn:hover {{\n\
         \x20\x20background-color: {ice_hover_soft};\n\
         \x20\x20border-color: {border_hover};\n\
         }}\n\
         .cc-pill-accent {{\n\
         \x20\x20background-color: {active_hover_modal};\n\
         \x20\x20border-color: {active_border_soft};\n\
         \x20\x20color: {fg};\n\
         }}\n\
         .cc-pill-accent:hover {{\n\
         \x20\x20background-color: {active};\n\
         \x20\x20color: {active_fg};\n\
         }}\n\
         .cc-pill-danger:hover {{\n\
         \x20\x20background-color: {emblem_hover_strong};\n\
         \x20\x20border-color: {emblem_border_strong};\n\
         }}\n\
         \n\
         .edge-btn {{\n\
         \x20\x20font-size: 11px;\n\
         \x20\x20font-weight: 600;\n\
         \x20\x20color: {muted_txt};\n\
         \x20\x20background-color: {edge_btn_bg};\n\
         \x20\x20border: 1px solid {border_card};\n\
         \x20\x20border-radius: 8px;\n\
         \x20\x20padding: 6px 0px;\n\
         }}\n\
         .edge-btn:hover {{\n\
         \x20\x20color: {fg};\n\
         \x20\x20border-color: {border_hover};\n\
         }}\n\
         .edge-active {{\n\
         \x20\x20background-color: {active};\n\
         \x20\x20border-color: {active};\n\
         \x20\x20color: {active_fg};\n\
         }}\n\
         .pulse-off-btn {{\n\
         \x20\x20padding: 2px 10px;\n\
         }}\n\
         \n\
         /* Centered Obsidian Power Modal */\n\
         .pm-root {{\n\
         \x20\x20background-color: {pm_bg};\n\
         \x20\x20color: {fg};\n\
         \x20\x20border: 1px solid {border_cc};\n\
         \x20\x20border-radius: 18px;\n\
         \x20\x20padding: 20px 22px 22px 22px;\n\
         }}\n\
         .pm-title {{\n\
         \x20\x20font-size: 16px;\n\
         \x20\x20font-weight: 700;\n\
         \x20\x20color: {fg};\n\
         }}\n\
         .pm-btn {{\n\
         \x20\x20background-color: {card_bg};\n\
         \x20\x20border: 1px solid {border_card};\n\
         \x20\x20border-radius: 14px;\n\
         \x20\x20padding: 18px 8px;\n\
         }}\n\
         .pm-btn:hover {{\n\
         \x20\x20background-color: {ice_hover_soft};\n\
         \x20\x20border-color: {border_hover};\n\
         }}\n\
         .pm-btn-danger:hover {{\n\
         \x20\x20background-color: {emblem_hover_modal};\n\
         \x20\x20border-color: {emblem_border_strong};\n\
         }}\n\
         .pm-ic {{\n\
         \x20\x20font-family: \"Hack Nerd Font\", \"FontAwesome\", sans-serif;\n\
         \x20\x20font-size: 22px;\n\
         }}\n\
         .pm-lbl {{\n\
         \x20\x20font-size: 12px;\n\
         \x20\x20font-weight: 600;\n\
         \x20\x20color: {fg};\n\
         }}\n\
         \n\
         /* Centered Obsidian Profile and Theme Switcher Modal */\n\
         .sw-root {{\n\
         \x20\x20background-color: {pm_bg};\n\
         \x20\x20color: {fg};\n\
         \x20\x20border: 1px solid {border_cc};\n\
         \x20\x20border-radius: 18px;\n\
         \x20\x20padding: 20px 22px 22px 22px;\n\
         }}\n\
         .sw-title {{\n\
         \x20\x20font-size: 16px;\n\
         \x20\x20font-weight: 700;\n\
         \x20\x20color: {fg};\n\
         }}\n\
         .sw-btn {{\n\
         \x20\x20font-size: 12px;\n\
         \x20\x20font-weight: 600;\n\
         \x20\x20color: {muted_txt};\n\
         \x20\x20background-color: {edge_btn_bg};\n\
         \x20\x20border: 1px solid {border_card};\n\
         \x20\x20border-radius: 10px;\n\
         \x20\x20padding: 9px 6px;\n\
         }}\n\
         .sw-btn:hover {{\n\
         \x20\x20color: {fg};\n\
         \x20\x20background-color: {ice_hover_soft};\n\
         \x20\x20border-color: {border_hover};\n\
         }}\n\
         .sw-active {{\n\
         \x20\x20background-color: {active};\n\
         \x20\x20border-color: {active};\n\
         \x20\x20color: {active_fg};\n\
         }}\n\
         .sw-active:hover {{\n\
         \x20\x20background-color: {active};\n\
         \x20\x20border-color: {active};\n\
         \x20\x20color: {active_fg};\n\
         }}\n\
         .sw-quick-btn {{\n\
         \x20\x20font-size: 12px;\n\
         \x20\x20font-weight: 600;\n\
         \x20\x20color: {fg};\n\
         \x20\x20background-color: {pill_bg};\n\
         \x20\x20border: 1px solid {border_card};\n\
         \x20\x20border-radius: 10px;\n\
         \x20\x20padding: 9px 6px;\n\
         }}\n\
         .sw-quick-btn:hover {{\n\
         \x20\x20background-color: {ice_hover_soft};\n\
         \x20\x20border-color: {border_hover};\n\
         }}\n\
         .sw-quick-danger:hover {{\n\
         \x20\x20background-color: {emblem_hover_strong};\n\
         \x20\x20border-color: {emblem_border_strong};\n\
         }}\n"
    )
}

fn render_scripts(cfg_dir: &str, eww_bin: &str, assets_dir: &str) -> Vec<RenderedScript> {
    vec![
        RenderedScript {
            name: "workspaces.sh",
            contents: render_workspaces_script(),
        },
        RenderedScript {
            name: "sysinfo.sh",
            contents: render_sysinfo_script(cfg_dir, eww_bin),
        },
        RenderedScript {
            name: "watch_outside.py",
            contents: render_watch_outside_script(cfg_dir, eww_bin),
        },
        RenderedScript {
            name: "pulse_wallpaper.py",
            contents: render_pulse_wallpaper_script(cfg_dir, assets_dir),
        },
    ]
}

fn render_workspaces_script() -> String {
    r#"#!/bin/sh
# Event-driven bspwm workspace monitor (0% idle CPU).
# Emits compact JSON array for Eww `for` loop.

emit() {
    line="$1"
    printf '%s\n' "$line" | awk -F':' '
    BEGIN { sep = ""; printf "[" }
    {
        for (i = 2; i <= NF; i++) {
            code = substr($i, 1, 1)
            name = substr($i, 2)
            if (code == "O" || code == "F") st = "focused"
            else if (code == "U") st = "urgent"
            else if (code == "o") st = "occupied"
            else if (code == "u") st = "urgent"
            else if (code == "f") st = "empty"
            else continue
            gsub(/["\\]/, "", name)
            printf "%s{\"name\":\"%s\",\"state\":\"%s\"}", sep, name, st
            sep = ","
        }
    }
    END { print "]" }'
}

if raw=$(bspc wm -g 2>/dev/null); then
    emit "$raw"
fi

bspc subscribe report 2>/dev/null | while IFS= read -r line; do
    emit "$line"
done
"#
    .to_owned()
}

fn render_sysinfo_script(cfg_dir: &str, eww_bin: &str) -> String {
    let eww_q = shell_single_quote(eww_bin);
    let cfg_q = shell_single_quote(cfg_dir);
    let pref_path = Path::new(cfg_dir)
        .parent()
        .unwrap_or_else(|| Path::new(cfg_dir))
        .join(super::BAR_EDGE_PREF_FILE);
    let pref_q = shell_single_quote(&pref_path.to_string_lossy());
    format!(
        r#"#!/bin/sh
# Fast, dash-safe telemetry and control helper for managed Eww desktop.

EWW_BIN={eww_q}
CFG={cfg_q}
PREF_FILE={pref_q}

force_close_win() {{
    win="$1"
    "$EWW_BIN" -c "$CFG" close "$win" >/dev/null 2>&1 || true
    if "$EWW_BIN" -c "$CFG" active-windows 2>/dev/null | grep -q "$win"; then
        sleep 0.05
        "$EWW_BIN" -c "$CFG" close "$win" >/dev/null 2>&1 || true
    fi
    if command -v xwininfo >/dev/null 2>&1 && command -v xdo >/dev/null 2>&1; then
        xid=$(xwininfo -name "Eww - $win" 2>/dev/null | awk '/Window id:/{{print $4; exit}}')
        if [ -n "$xid" ]; then
            "$EWW_BIN" -c "$CFG" close "$win" >/dev/null 2>&1 || true
            sleep 0.04
            xid=$(xwininfo -name "Eww - $win" 2>/dev/null | awk '/Window id:/{{print $4; exit}}')
            if [ -n "$xid" ]; then
                xdo close "$xid" >/dev/null 2>&1 || true
                xdo hide "$xid" >/dev/null 2>&1 || true
            fi
        fi
    fi
}}

maybe_stop_daemon() {{
    wins=$("$EWW_BIN" -c "$CFG" active-windows 2>/dev/null || true)
    case "$wins" in
        *vela_bar_top*|*vela_bar_bottom*|*vela_bar_left*|*vela_bar_right*|*{WIDGET_WINDOW}*|*{POWER_WINDOW}*|*{SWITCHER_WINDOW}*)
            return 0
            ;;
    esac
    if [ -f "$CFG/state" ] && grep -q '^bar=vela_bar_' "$CFG/state" 2>/dev/null; then
        return 0
    fi
    sleep 0.08
    "$EWW_BIN" -c "$CFG" kill >/dev/null 2>&1 || true
    rm -f "$CFG/state"
}}

case "${{1:-}}" in
    cpu)
        if read -r _ u1 n1 s1 i1 w1 q1 sq1 st1 _ < /proc/stat 2>/dev/null; then
            sleep 0.2
            if read -r _ u2 n2 s2 i2 w2 q2 sq2 st2 _ < /proc/stat 2>/dev/null; then
                awk -v u1="$u1" -v n1="$n1" -v s1="$s1" -v i1="$i1" -v w1="$w1" -v q1="$q1" -v sq1="$sq1" -v st1="$st1" \
                    -v u2="$u2" -v n2="$n2" -v s2="$s2" -v i2="$i2" -v w2="$w2" -v q2="$q2" -v sq2="$sq2" -v st2="$st2" \
                    'BEGIN {{
                        t1 = u1+n1+s1+i1+w1+q1+sq1+st1; t2 = u2+n2+s2+i2+w2+q2+sq2+st2;
                        dt = t2 - t1; di = (i2+w2) - (i1+w1);
                        if (dt > 0) printf "%d", ((dt - di) * 100) / dt; else printf "0"
                    }}'
                exit 0
            fi
        fi
        printf '0'
        ;;
    ram)
        awk '/^MemTotal:/{{t=$2}} /^MemAvailable:/{{a=$2}} END{{ if (t>0) printf "%d", ((t-a)*100)/t; else printf "0" }}' /proc/meminfo 2>/dev/null || printf '0'
        ;;
    battery)
        for f in /sys/class/power_supply/BAT*/capacity; do
            if [ -r "$f" ]; then
                tr -d '[:space:]' < "$f"
                exit 0
            fi
        done
        printf '0'
        ;;
    battery_status)
        for f in /sys/class/power_supply/BAT*/status; do
            if [ -r "$f" ]; then
                tr -d '[:space:]' < "$f"
                exit 0
            fi
        done
        printf 'AC'
        ;;
    brightness)
        if command -v brightnessctl >/dev/null 2>&1; then
            cur=$(brightnessctl g 2>/dev/null || printf '0')
            max=$(brightnessctl m 2>/dev/null || printf '100')
            awk -v c="$cur" -v m="$max" 'BEGIN{{ if (m>0) printf "%d", (c*100)/m; else printf "50" }}'
        else
            printf '50'
        fi
        ;;
    set_brightness)
        val="${{2:-50}}"
        command -v brightnessctl >/dev/null 2>&1 && brightnessctl set "${{val}}%" >/dev/null 2>&1 || true
        ;;
    volume)
        if out=$(wpctl get-volume @DEFAULT_AUDIO_SINK@ 2>/dev/null); then
            awk -v o="$out" 'BEGIN{{ sub(/^Volume: /, "", o); printf "%d", o * 100 }}'
        else
            printf '50'
        fi
        ;;
    volume_muted)
        if out=$(wpctl get-volume @DEFAULT_AUDIO_SINK@ 2>/dev/null); then
            case "$out" in
                *MUTED*) printf 'true' ;;
                *) printf 'false' ;;
            esac
        else
            printf 'false'
        fi
        ;;
    set_volume)
        val="${{2:-50}}"
        command -v wpctl >/dev/null 2>&1 && wpctl set-volume @DEFAULT_AUDIO_SINK@ "${{val}}%" >/dev/null 2>&1 || true
        ;;
    wifi)
        if command -v nmcli >/dev/null 2>&1; then
            state=$(nmcli -t -f TYPE,STATE device 2>/dev/null | awk -F: '$1=="wifi"{{print $2; exit}}')
            if [ "$state" = "connected" ]; then
                printf 'On'
            else
                printf 'Off'
            fi
        else
            printf 'Off'
        fi
        ;;
    media)
        if command -v playerctl >/dev/null 2>&1; then
            st=$(playerctl status 2>/dev/null || true)
            if [ "$st" = "Playing" ] || [ "$st" = "Paused" ]; then
                title=$(playerctl metadata --format '{{{{artist}}}} - {{{{title}}}}' 2>/dev/null | tr -d '[:cntrl:]' | sed 's/^ - //; s/ - $//' | cut -c1-34)
                if [ -n "$title" ]; then
                    printf '%s' "$title"
                fi
            fi
        fi
        ;;
    night_status)
        if [ -r "$CFG/night.state" ] && [ "$(tr -d '[:space:]' < "$CFG/night.state")" = "on" ]; then
            printf 'on'
        else
            printf 'off'
        fi
        ;;
    toggle_night)
        cur="off"
        if [ -r "$CFG/night.state" ] && [ "$(tr -d '[:space:]' < "$CFG/night.state")" = "on" ]; then
            cur="on"
        fi
        if [ "$cur" = "on" ]; then
            gammastep -x >/dev/null 2>&1 || true
            next="off"
        else
            gammastep -P -O 3800 >/dev/null 2>&1 || true
            next="on"
        fi
        (umask 077 && printf '%s\n' "$next" > "$CFG/night.state.tmp" && mv "$CFG/night.state.tmp" "$CFG/night.state") 2>/dev/null || true
        "$EWW_BIN" -c "$CFG" update night_light="$next" >/dev/null 2>&1 || true
        printf '%s' "$next"
        ;;
    toggle_power)
        "$EWW_BIN" -c "$CFG" close {WIDGET_WINDOW} {SWITCHER_WINDOW} >/dev/null 2>&1 || true
        if "$EWW_BIN" -c "$CFG" active-windows 2>/dev/null | grep -q '{POWER_WINDOW}'; then
            force_close_win {POWER_WINDOW}
            maybe_stop_daemon
        else
            "$EWW_BIN" -c "$CFG" open {POWER_WINDOW} >/dev/null 2>&1 || true
            "$CFG/scripts/watch_outside.py" {POWER_WINDOW} >/dev/null 2>&1 &
        fi
        ;;
    open_power)
        "$EWW_BIN" -c "$CFG" open {POWER_WINDOW} >/dev/null 2>&1 || true
        "$EWW_BIN" -c "$CFG" close {WIDGET_WINDOW} {SWITCHER_WINDOW} >/dev/null 2>&1 || true
        "$CFG/scripts/watch_outside.py" {POWER_WINDOW} >/dev/null 2>&1 &
        ;;
    close_power)
        force_close_win {POWER_WINDOW}
        maybe_stop_daemon
        ;;
    toggle_cc)
        "$EWW_BIN" -c "$CFG" close {POWER_WINDOW} {SWITCHER_WINDOW} >/dev/null 2>&1 || true
        if "$EWW_BIN" -c "$CFG" active-windows 2>/dev/null | grep -q '{WIDGET_WINDOW}'; then
            force_close_win {WIDGET_WINDOW}
            maybe_stop_daemon
        else
            "$EWW_BIN" -c "$CFG" open {WIDGET_WINDOW} >/dev/null 2>&1 || true
            "$CFG/scripts/watch_outside.py" {WIDGET_WINDOW} >/dev/null 2>&1 &
        fi
        ;;
    open_cc)
        "$EWW_BIN" -c "$CFG" open {WIDGET_WINDOW} >/dev/null 2>&1 || true
        "$EWW_BIN" -c "$CFG" close {POWER_WINDOW} {SWITCHER_WINDOW} >/dev/null 2>&1 || true
        "$CFG/scripts/watch_outside.py" {WIDGET_WINDOW} >/dev/null 2>&1 &
        ;;
    close_cc)
        force_close_win {WIDGET_WINDOW}
        maybe_stop_daemon
        ;;
    toggle_switcher)
        "$EWW_BIN" -c "$CFG" close {WIDGET_WINDOW} {POWER_WINDOW} >/dev/null 2>&1 || true
        if "$EWW_BIN" -c "$CFG" active-windows 2>/dev/null | grep -q '{SWITCHER_WINDOW}'; then
            force_close_win {SWITCHER_WINDOW}
            maybe_stop_daemon
        else
            "$EWW_BIN" -c "$CFG" open {SWITCHER_WINDOW} >/dev/null 2>&1 || true
            "$CFG/scripts/watch_outside.py" {SWITCHER_WINDOW} >/dev/null 2>&1 &
        fi
        ;;
    close_switcher)
        force_close_win {SWITCHER_WINDOW}
        maybe_stop_daemon
        ;;
    toggle_borders)
        cur=$(bspc config border_width 2>/dev/null || printf '0')
        if [ "${{cur:-0}}" -gt 0 ] 2>/dev/null; then
            bspc config border_width 0 >/dev/null 2>&1 || true
            next="off"
        else
            bspc config border_width 2 >/dev/null 2>&1 || true
            next="on"
        fi
        "$EWW_BIN" -c "$CFG" update borders_on="$next" >/dev/null 2>&1 || true
        ;;
    switch_bar)
        edge="${{2:-top}}"
        case "$edge" in
            top|bottom|left|right|hidden) ;;
            *) edge="top" ;;
        esac
        (umask 077 && printf '%s\n' "$edge" > "$PREF_FILE.tmp" && mv "$PREF_FILE.tmp" "$PREF_FILE") 2>/dev/null || true
        mon=$(bspc query -M -m focused --names 2>/dev/null || bspc query -M --names 2>/dev/null | head -n 1)
        case "$edge" in
            top)    "$EWW_BIN" -c "$CFG" close vela_bar_bottom vela_bar_left vela_bar_right >/dev/null 2>&1 || true ;;
            bottom) "$EWW_BIN" -c "$CFG" close vela_bar_top vela_bar_left vela_bar_right >/dev/null 2>&1 || true ;;
            left)   "$EWW_BIN" -c "$CFG" close vela_bar_top vela_bar_bottom vela_bar_right >/dev/null 2>&1 || true ;;
            right)  "$EWW_BIN" -c "$CFG" close vela_bar_top vela_bar_bottom vela_bar_left >/dev/null 2>&1 || true ;;
            hidden) "$EWW_BIN" -c "$CFG" close vela_bar_top vela_bar_bottom vela_bar_left vela_bar_right >/dev/null 2>&1 || true ;;
        esac
        sleep 0.08
        if [ -n "$mon" ]; then
            bspc config -m "$mon" top_padding 0
            bspc config -m "$mon" bottom_padding 0
            bspc config -m "$mon" left_padding 0
            bspc config -m "$mon" right_padding 0
        fi
        case "$edge" in
            top)    bspc config ignore_ewmh_struts false; "$EWW_BIN" -c "$CFG" open vela_bar_top ;;
            bottom) bspc config ignore_ewmh_struts false; "$EWW_BIN" -c "$CFG" open vela_bar_bottom ;;
            left)   bspc config ignore_ewmh_struts false; "$EWW_BIN" -c "$CFG" open vela_bar_left ;;
            right)  bspc config ignore_ewmh_struts false; "$EWW_BIN" -c "$CFG" open vela_bar_right ;;
            hidden) bspc config ignore_ewmh_struts true ;;
        esac
        "$EWW_BIN" -c "$CFG" update active_edge="$edge" >/dev/null 2>&1 || true
        if [ -f "$CFG/state" ]; then
            widget_st=$(awk -F= '$1=="widget"{{print $2}}' "$CFG/state" 2>/dev/null || printf 'closed')
            [ "$widget_st" = "open" ] || widget_st="closed"
            case "$edge" in
                top|bottom|left|right) bar_st="vela_bar_$edge" ;;
                *) bar_st="none" ;;
            esac
            (umask 077 && printf 'VELA EWW 1\nbar=%s\nwidget=%s\n' "$bar_st" "$widget_st" > "$CFG/state.tmp" && mv "$CFG/state.tmp" "$CFG/state") 2>/dev/null || true
        fi
        ;;
esac
"#
    )
}

fn render_watch_outside_script(cfg_dir: &str, eww_bin: &str) -> String {
    let eww_q = py_quote(eww_bin);
    let cfg_q = py_quote(cfg_dir);
    format!(
        r#"#!/usr/bin/env python3
"""Close an Eww popup window immediately on any mouse click outside its bounds.
Runs only while the popup is open (0% idle CPU, zero backdrop windows, clicks pass through).
"""
import ctypes
import os
import re
import signal
import subprocess
import sys
import time

EWW = {eww_q}
CFG = {cfg_q}


class X11Pointer:
    def __init__(self):
        self.lib = ctypes.CDLL("libX11.so.6")
        self.lib.XOpenDisplay.restype = ctypes.c_void_p
        self.lib.XOpenDisplay.argtypes = [ctypes.c_char_p]
        self.lib.XDefaultRootWindow.restype = ctypes.c_ulong
        self.lib.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
        self.lib.XQueryPointer.restype = ctypes.c_int
        self.lib.XQueryPointer.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_uint),
        ]
        self.dpy = self.lib.XOpenDisplay(None)
        self.root = self.lib.XDefaultRootWindow(self.dpy) if self.dpy else 0

    def pos(self):
        if not self.dpy:
            return None
        r = ctypes.c_ulong()
        c = ctypes.c_ulong()
        rx = ctypes.c_int()
        ry = ctypes.c_int()
        wx = ctypes.c_int()
        wy = ctypes.c_int()
        mask = ctypes.c_uint()
        ok = self.lib.XQueryPointer(
            self.dpy, self.root,
            ctypes.byref(r), ctypes.byref(c),
            ctypes.byref(rx), ctypes.byref(ry),
            ctypes.byref(wx), ctypes.byref(wy),
            ctypes.byref(mask),
        )
        return (rx.value, ry.value) if ok else None


def find_bounds(win_name):
    title = f"Eww - {{win_name}}"
    for _ in range(25):
        out = subprocess.run(
            ["xwininfo", "-name", title],
            capture_output=True, text=True, check=False,
        )
        if out.returncode == 0:
            x = re.search(r"Absolute upper-left X:\s*(-?\d+)", out.stdout)
            y = re.search(r"Absolute upper-left Y:\s*(-?\d+)", out.stdout)
            w = re.search(r"Width:\s*(\d+)", out.stdout)
            h = re.search(r"Height:\s*(\d+)", out.stdout)
            if x and y and w and h:
                return int(x.group(1)), int(y.group(1)), int(w.group(1)), int(h.group(1))
        time.sleep(0.04)
    return None


def find_xid(win_name):
    title = f"Eww - {{win_name}}"
    try:
        out = subprocess.run(
            ["xwininfo", "-name", title],
            capture_output=True, text=True, check=False,
        )
    except OSError:
        return None
    if out.returncode == 0:
        m = re.search(r"Window id:\s*(0x[0-9a-fA-F]+)", out.stdout)
        if m:
            return m.group(1)
    return None


def is_open(win_name):
    out = subprocess.run(
        [EWW, "-c", CFG, "active-windows"],
        capture_output=True, text=True, check=False,
    )
    return win_name in out.stdout


def maybe_stop_daemon():
    out = subprocess.run(
        [EWW, "-c", CFG, "active-windows"],
        capture_output=True, text=True, check=False,
    )
    active = out.stdout or ""
    keep_names = (
        "vela_bar_top", "vela_bar_bottom", "vela_bar_left", "vela_bar_right",
        "vela_widget", "vela_power", "vela_switcher",
    )
    if any(name in active for name in keep_names):
        return
    state_path = os.path.join(CFG, "state")
    try:
        if "bar=vela_bar_" in open(state_path).read():
            return
    except Exception:
        pass
    time.sleep(0.08)
    subprocess.run(
        [EWW, "-c", CFG, "kill"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=False,
    )
    try:
        os.remove(state_path)
    except OSError:
        pass


def main():
    if len(sys.argv) < 2:
        return
    win_name = sys.argv[1]
    if not re.fullmatch(r"[A-Za-z0-9_-]+", win_name):
        return
    pid_file = os.path.join(CFG, f"watch-{{win_name}}.pid")

    for other in ("vela_widget", "vela_power", "vela_switcher"):
        other_pid_file = os.path.join(CFG, f"watch-{{other}}.pid")
        try:
            old = int(open(other_pid_file).read().strip())
            if old != os.getpid():
                os.kill(old, signal.SIGTERM)
        except Exception:
            pass
    try:
        with open(pid_file, "w") as f:
            f.write(str(os.getpid()))
    except Exception:
        pass

    bounds = find_bounds(win_name)
    if not bounds:
        return

    ptr = X11Pointer()
    time.sleep(0.18)

    proc = subprocess.Popen(
        ["xinput", "test-xi2", "--root"],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        bufsize=1,
    )

    def cleanup(*_):
        proc.terminate()
        try:
            os.remove(pid_file)
        except Exception:
            pass
        sys.exit(0)

    signal.signal(signal.SIGTERM, cleanup)
    signal.signal(signal.SIGINT, cleanup)

    def close_and_exit():
        subprocess.run(
            [EWW, "-c", CFG, "close", win_name],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False,
        )
        if is_open(win_name) or find_xid(win_name):
            time.sleep(0.05)
            subprocess.run(
                [EWW, "-c", CFG, "close", win_name],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                check=False,
            )
            time.sleep(0.04)
            xid = find_xid(win_name)
            if xid:
                for verb in ("close", "hide"):
                    try:
                        subprocess.run(
                            ["xdo", verb, xid],
                            stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL,
                            check=False,
                        )
                    except OSError:
                        break
        maybe_stop_daemon()

    event_kind = None
    try:
        for line in proc.stdout:
            if "RawButtonPress" in line:
                event_kind = "button"
                continue
            if "RawKeyPress" in line:
                event_kind = "key"
                continue
            if event_kind and "detail:" in line:
                kind = event_kind
                event_kind = None
                m = re.search(r"detail:\s*(\d+)", line)
                detail = int(m.group(1)) if m else 0
                if kind == "key":
                    # X11 evdev Escape keycode is 9
                    if detail != 9:
                        continue
                    if not (is_open(win_name) or find_xid(win_name)):
                        break
                    close_and_exit()
                    break
                if detail not in (1, 2, 3):
                    continue
                if not (is_open(win_name) or find_xid(win_name)):
                    break
                cur = find_bounds(win_name) or bounds
                pos = ptr.pos()
                if not pos:
                    continue
                px, py = pos
                x, y, w, h = cur
                if not (x <= px <= x + w and y <= py <= y + h):
                    close_and_exit()
                    break
    finally:
        proc.terminate()
        try:
            os.remove(pid_file)
        except Exception:
            pass


if __name__ == "__main__":
    main()
"#
    )
}

fn render_pulse_wallpaper_script(cfg_dir: &str, assets_dir: &str) -> String {
    let cfg_q = py_quote(cfg_dir);
    let assets_q = py_quote(assets_dir);
    format!(
        r#"#!/usr/bin/env python3
"""Lightweight X11 desktop-layer animated wallpaper host using libX11 + mpv.
- Zero external wrappers needed (no xwinwrap).
- Places a _NET_WM_WINDOW_TYPE_DESKTOP window at the bottom of the X11 stack.
- Sets _NET_WM_WINDOW_OPACITY = 0xFFFFFFFF so picom never blends two wallpapers.
- Auto-pauses mpv whenever a fullscreen window is active on the focused desktop.
- Clean start / stop / toggle / status lifecycle (0 MB RAM when stopped).
"""
import ctypes
import fcntl
import hashlib
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import threading
import time

CFG = {cfg_q}
ASSETS_DIR = {assets_q}
PID_FILE = os.path.join(CFG, "pulse.pid")
STATE_FILE = os.path.join(CFG, "pulse.name")
LOCK_FILE = os.path.join(CFG, "pulse.lock")
_SOCK_CANDIDATE = os.path.join(CFG, "pulse.sock")
if len(_SOCK_CANDIDATE.encode("utf-8")) < 95:
    MPV_SOCK = _SOCK_CANDIDATE
else:
    _digest = hashlib.sha256(CFG.encode("utf-8")).hexdigest()[:12]
    MPV_SOCK = f"/tmp/vela-pulse-mpv-{{_digest}}.sock"

WALLPAPERS = {{
    "forest": os.path.join(ASSETS_DIR, "forest-pulse.mp4"),
    "predator": os.path.join(ASSETS_DIR, "predator-pulse.mp4"),
    "abyss": os.path.join(ASSETS_DIR, "abyss-pulse.mp4"),
    "silence": os.path.join(ASSETS_DIR, "silence-pulse.mp4"),
    "glacier": os.path.join(ASSETS_DIR, "glacier-pulse.mp4"),
    "nova": os.path.join(ASSETS_DIR, "nova-pulse.mp4"),
    "trench": os.path.join(ASSETS_DIR, "trench-pulse.mp4"),
    "nocturne": os.path.join(ASSETS_DIR, "nocturne-pulse.mp4"),
    "lunar": os.path.join(ASSETS_DIR, "lunar-pulse.mp4"),
}}
STATIC_WALLPAPERS = {{
    "forest": os.path.join(ASSETS_DIR, "forest.png"),
    "predator": os.path.join(ASSETS_DIR, "predator.png"),
    "abyss": os.path.join(ASSETS_DIR, "abyss.png"),
    "silence": os.path.join(ASSETS_DIR, "silence.png"),
    "glacier": os.path.join(ASSETS_DIR, "glacier.png"),
    "nova": os.path.join(ASSETS_DIR, "nova.png"),
    "trench": os.path.join(ASSETS_DIR, "trench.png"),
    "nocturne": os.path.join(ASSETS_DIR, "nocturne.png"),
    "lunar": os.path.join(ASSETS_DIR, "lunar.png"),
}}


def set_matching_static(name: str):
    path = STATIC_WALLPAPERS.get(name)
    if path and os.path.isfile(path) and shutil.which("feh"):
        subprocess.run(
            ["feh", "--no-fehbg", "--bg-fill", path],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False,
        )


def is_running():
    try:
        pid = int(open(PID_FILE).read().strip())
        os.kill(pid, 0)
        return pid
    except Exception:
        return None


def find_all_runner_pids():
    pids = set()
    pid = is_running()
    if pid:
        pids.add(pid)
    my_uid = os.getuid()
    my_pid = os.getpid()
    script_path = os.path.abspath(__file__)
    try:
        entries = os.listdir("/proc")
    except OSError:
        return pids
    for entry in entries:
        if not entry.isdigit():
            continue
        p = int(entry)
        if p == my_pid:
            continue
        try:
            if os.stat(f"/proc/{{p}}").st_uid != my_uid:
                continue
            raw = open(f"/proc/{{p}}/cmdline", "rb").read()
        except OSError:
            continue
        parts = [part.decode("utf-8", "ignore") for part in raw.split(b"\x00") if part]
        if script_path in parts and "_run" in parts:
            pids.add(p)
    return pids


def stop_wallpaper_unlocked():
    pids = find_all_runner_pids()
    for pid in pids:
        try:
            os.kill(pid, signal.SIGTERM)
        except OSError:
            pass
    for _ in range(25):
        alive = []
        for pid in pids:
            try:
                os.kill(pid, 0)
                alive.append(pid)
            except OSError:
                pass
        if not alive:
            break
        time.sleep(0.05)
    for pid in find_all_runner_pids():
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass
    for f in (PID_FILE, STATE_FILE, MPV_SOCK):
        try:
            os.remove(f)
        except OSError:
            pass


def acquire_lock():
    os.makedirs(CFG, exist_ok=True)
    fd = os.open(LOCK_FILE, os.O_CREAT | os.O_RDWR, 0o600)
    fcntl.flock(fd, fcntl.LOCK_EX)
    return fd


def release_lock(fd):
    try:
        fcntl.flock(fd, fcntl.LOCK_UN)
    finally:
        os.close(fd)


def stop_wallpaper():
    fd = acquire_lock()
    try:
        stop_wallpaper_unlocked()
    finally:
        release_lock(fd)


def mpv_set_pause(paused: bool):
    try:
        s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        s.settimeout(0.5)
        s.connect(MPV_SOCK)
        payload = json.dumps({{"command": ["set_property", "pause", paused]}}) + "\n"
        s.sendall(payload.encode("utf-8"))
        s.close()
    except Exception:
        pass


def check_fullscreen() -> bool:
    r = subprocess.run(
        ["bspc", "query", "-N", "-d", "focused", "-n", ".fullscreen"],
        capture_output=True, text=True, check=False,
    )
    return bool(r.stdout.strip())


def fullscreen_watcher(stop_evt: threading.Event):
    last = None
    while not stop_evt.is_set():
        proc = subprocess.Popen(
            ["bspc", "subscribe", "node_state", "desktop_focus", "node_remove"],
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1,
        )
        try:
            fs = check_fullscreen()
            if fs != last:
                mpv_set_pause(fs)
                last = fs
            for _ in proc.stdout:
                if stop_evt.is_set():
                    break
                fs = check_fullscreen()
                if fs != last:
                    mpv_set_pause(fs)
                    last = fs
        finally:
            proc.terminate()
        if not stop_evt.is_set():
            time.sleep(0.5)


class XSetWindowAttributes(ctypes.Structure):
    _fields_ = [
        ("background_pixmap", ctypes.c_ulong),
        ("background_pixel", ctypes.c_ulong),
        ("border_pixmap", ctypes.c_ulong),
        ("border_pixel", ctypes.c_ulong),
        ("bit_gravity", ctypes.c_int),
        ("win_gravity", ctypes.c_int),
        ("backing_store", ctypes.c_int),
        ("backing_planes", ctypes.c_ulong),
        ("backing_pixel", ctypes.c_ulong),
        ("save_under", ctypes.c_int),
        ("event_mask", ctypes.c_long),
        ("do_not_propagate_mask", ctypes.c_long),
        ("override_redirect", ctypes.c_int),
        ("colormap", ctypes.c_ulong),
        ("cursor", ctypes.c_ulong),
    ]


def run_daemon(video_path: str):
    if not os.path.isfile(video_path) or not shutil.which("mpv"):
        for f in (PID_FILE, STATE_FILE, MPV_SOCK):
            try:
                os.remove(f)
            except OSError:
                pass
        sys.exit(1)

    with open(PID_FILE, "w") as f:
        f.write(str(os.getpid()))

    x11 = ctypes.CDLL("libX11.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XDefaultScreen.restype = ctypes.c_int
    x11.XDefaultScreen.argtypes = [ctypes.c_void_p]
    x11.XDisplayWidth.restype = ctypes.c_int
    x11.XDisplayWidth.argtypes = [ctypes.c_void_p, ctypes.c_int]
    x11.XDisplayHeight.restype = ctypes.c_int
    x11.XDisplayHeight.argtypes = [ctypes.c_void_p, ctypes.c_int]
    x11.XRootWindow.restype = ctypes.c_ulong
    x11.XRootWindow.argtypes = [ctypes.c_void_p, ctypes.c_int]
    x11.XBlackPixel.restype = ctypes.c_ulong
    x11.XBlackPixel.argtypes = [ctypes.c_void_p, ctypes.c_int]
    x11.XInternAtom.restype = ctypes.c_ulong
    x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
    x11.XCreateWindow.restype = ctypes.c_ulong
    x11.XCreateWindow.argtypes = [
        ctypes.c_void_p, ctypes.c_ulong,
        ctypes.c_int, ctypes.c_int, ctypes.c_uint, ctypes.c_uint,
        ctypes.c_uint, ctypes.c_int, ctypes.c_uint, ctypes.c_void_p,
        ctypes.c_ulong, ctypes.POINTER(XSetWindowAttributes),
    ]
    x11.XChangeProperty.argtypes = [
        ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_ulong,
        ctypes.c_int, ctypes.c_int, ctypes.c_void_p, ctypes.c_int,
    ]
    x11.XMapWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    x11.XLowerWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    x11.XFlush.argtypes = [ctypes.c_void_p]
    x11.XDestroyWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]

    dpy = x11.XOpenDisplay(None)
    if not dpy:
        for f in (PID_FILE, STATE_FILE, MPV_SOCK):
            try:
                os.remove(f)
            except OSError:
                pass
        sys.exit(0)

    scr = x11.XDefaultScreen(dpy)
    w = x11.XDisplayWidth(dpy, scr)
    h = x11.XDisplayHeight(dpy, scr)
    root = x11.XRootWindow(dpy, scr)

    CWBackPixel = 1 << 1
    CWOverrideRedirect = 1 << 9
    CopyFromParent = 0
    InputOutput = 1
    PropModeReplace = 0
    XA_ATOM = 4
    XA_CARDINAL = 6

    attrs = XSetWindowAttributes()
    attrs.background_pixel = x11.XBlackPixel(dpy, scr)
    attrs.override_redirect = 1

    win = x11.XCreateWindow(
        dpy, root, 0, 0, w, h, 0,
        CopyFromParent, InputOutput, None,
        CWBackPixel | CWOverrideRedirect, ctypes.byref(attrs),
    )

    atom_type = x11.XInternAtom(dpy, b"_NET_WM_WINDOW_TYPE", 0)
    atom_desktop = x11.XInternAtom(dpy, b"_NET_WM_WINDOW_TYPE_DESKTOP", 0)
    val = ctypes.c_ulong(atom_desktop)
    x11.XChangeProperty(dpy, win, atom_type, XA_ATOM, 32, PropModeReplace, ctypes.byref(val), 1)

    atom_state = x11.XInternAtom(dpy, b"_NET_WM_STATE", 0)
    states = (ctypes.c_ulong * 4)(
        x11.XInternAtom(dpy, b"_NET_WM_STATE_BELOW", 0),
        x11.XInternAtom(dpy, b"_NET_WM_STATE_STICKY", 0),
        x11.XInternAtom(dpy, b"_NET_WM_STATE_SKIP_TASKBAR", 0),
        x11.XInternAtom(dpy, b"_NET_WM_STATE_SKIP_PAGER", 0),
    )
    x11.XChangeProperty(dpy, win, atom_state, XA_ATOM, 32, PropModeReplace, states, 4)

    atom_opacity = x11.XInternAtom(dpy, b"_NET_WM_WINDOW_OPACITY", 0)
    full_opaque = ctypes.c_ulong(0xFFFFFFFF)
    x11.XChangeProperty(dpy, win, atom_opacity, XA_CARDINAL, 32, PropModeReplace, ctypes.byref(full_opaque), 1)

    x11.XMapWindow(dpy, win)
    x11.XLowerWindow(dpy, win)
    x11.XFlush(dpy)

    try:
        os.remove(MPV_SOCK)
    except OSError:
        pass

    mpv = subprocess.Popen(
        [
            "mpv",
            f"--wid={{win}}",
            "--loop-file=inf",
            "--no-audio",
            "--no-osc",
            "--no-osd-bar",
            "--no-input-default-bindings",
            "--really-quiet",
            "--cache=no",
            "--demuxer-max-bytes=1MiB",
            "--demuxer-max-back-bytes=512KiB",
            "--vd-lavc-threads=1",
            "--hwdec=auto-safe",
            "--scale=bilinear",
            "--cscale=bilinear",
            "--panscan=1.0",
            "--profile=fast",
            f"--input-ipc-server={{MPV_SOCK}}",
            video_path,
        ],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )

    stop_evt = threading.Event()
    watcher = threading.Thread(target=fullscreen_watcher, args=(stop_evt,), daemon=True)
    watcher.start()

    def handle_stop(*_):
        stop_evt.set()
        mpv.terminate()

    signal.signal(signal.SIGTERM, handle_stop)
    signal.signal(signal.SIGINT, handle_stop)

    try:
        while mpv.poll() is None and not stop_evt.is_set():
            x11.XLowerWindow(dpy, win)
            x11.XFlush(dpy)
            time.sleep(0.5)
    finally:
        stop_evt.set()
        if mpv.poll() is None:
            mpv.terminate()
            try:
                mpv.wait(timeout=2)
            except Exception:
                mpv.kill()
        x11.XDestroyWindow(dpy, win)
        x11.XFlush(dpy)
        x11.XCloseDisplay(dpy)
        for f in (PID_FILE, STATE_FILE, MPV_SOCK):
            try:
                os.remove(f)
            except OSError:
                pass


def active_name():
    if not is_running():
        return "off"
    try:
        return open(STATE_FILE).read().strip() or "predator"
    except Exception:
        return "predator"


def start_wallpaper_unlocked(name: str, video: str, keep_static: bool):
    stop_wallpaper_unlocked()
    if not keep_static:
        set_matching_static(name)
    if not os.environ.get("DISPLAY") or not shutil.which("mpv") or not os.path.isfile(video):
        return
    with open(STATE_FILE, "w") as f:
        f.write(name)
    proc = subprocess.Popen(
        [sys.executable, os.path.abspath(__file__), "_run", video],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )
    with open(PID_FILE, "w") as f:
        f.write(str(proc.pid))


def start_wallpaper(name: str, video: str, keep_static: bool):
    fd = acquire_lock()
    try:
        start_wallpaper_unlocked(name, video, keep_static)
    finally:
        release_lock(fd)


def main():
    action = sys.argv[1] if len(sys.argv) > 1 else "status"
    arg = sys.argv[2] if len(sys.argv) > 2 else "predator"
    keep_static = "--keep-static" in sys.argv[3:]
    video = WALLPAPERS.get(arg, arg)
    name = arg if arg in WALLPAPERS else "custom"

    if action == "start":
        start_wallpaper(name, video, keep_static)
    elif action == "_run":
        run_daemon(video)
    elif action == "stop":
        stop_wallpaper()
    elif action == "toggle":
        if is_running() and (len(sys.argv) < 3 or active_name() == name):
            stop_wallpaper()
            print("off")
        else:
            start_wallpaper(name, video, keep_static)
            print(name)
    elif action == "status":
        print(active_name())


if __name__ == "__main__":
    main()
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::recipe::{BarBackend, Mode, Motion, Opacity, Theme};
    use crate::theme;

    fn load_palette(t: Theme) -> Palette {
        theme::load(theme::bundled_dir(), t.as_str()).unwrap()
    }

    fn visible_yuck_texts(yuck: &str) -> Vec<String> {
        let mut texts = Vec::new();
        for (idx, _) in yuck.match_indices(":text \"") {
            let rest = &yuck[idx + ":text \"".len()..];
            let mut end = 0;
            let mut escaped = false;
            for (pos, ch) in rest.char_indices() {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    end = pos;
                    break;
                }
            }
            texts.push(rest[..end].to_owned());
        }
        texts
    }

    fn top_level_forms<'a>(yuck: &'a str, head: &str) -> Vec<&'a str> {
        let mut forms = Vec::new();
        let needle = format!("({head} ");
        let mut offset = 0;
        while let Some(rel) = yuck[offset..].find(&needle) {
            let start = offset + rel;
            let mut depth = 0usize;
            let mut in_string = false;
            let mut escaped = false;
            let mut end = yuck.len();
            for (pos, ch) in yuck[start..].char_indices() {
                if in_string {
                    if escaped {
                        escaped = false;
                    } else if ch == '\\' {
                        escaped = true;
                    } else if ch == '"' {
                        in_string = false;
                    }
                    continue;
                }
                match ch {
                    '"' => in_string = true,
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = start + pos + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            forms.push(&yuck[start..end]);
            offset = end;
        }
        forms
    }

    #[test]
    fn balanced_parens_helper_handles_strings_comments_and_mismatches() {
        check_balanced_parens(
            "(defwindow a (box :text \"(unbalanced\" ; ) comment\n  (label :text \"ok\")))",
        )
        .unwrap();
        assert!(check_balanced_parens("(defwindow a (box)").is_err());
        assert!(check_balanced_parens("(defwindow a))").is_err());
        assert!(check_balanced_parens("(defwindow a \"unterminated)").is_err());
    }

    #[test]
    fn scss_is_100_percent_pure_ascii_and_gtk3_safe_across_all_combinations() {
        for mode in [Mode::Zero, Mode::Core, Mode::Pulse] {
            for theme_choice in [
                Theme::Abyss,
                Theme::Forest,
                Theme::Glacier,
                Theme::Lunar,
                Theme::Nocturne,
                Theme::Nova,
                Theme::Predator,
                Theme::Silence,
                Theme::Trench,
            ] {
                let palette = load_palette(theme_choice);
                let bp = BarPalette::resolve(theme_choice, &palette);
                for opacity in [
                    Opacity::Original,
                    Opacity::Opaque,
                    Opacity::Percent90,
                    Opacity::Percent80,
                ] {
                    let mut recipe = Recipe::daily(mode, Some(theme_choice));
                    recipe.opacity = opacity;
                    let rendered = render(&recipe, &palette).unwrap();
                    assert!(
                        rendered.scss.is_ascii(),
                        "non-ASCII byte in eww.scss for {mode:?}/{theme_choice:?}/{opacity:?}"
                    );
                    assert!(!rendered.scss.contains("gap:"), "unsupported CSS gap");
                    assert!(
                        !rendered.scss.contains("backdrop-filter"),
                        "unsupported backdrop-filter"
                    );
                    assert!(
                        !rendered.scss.contains("grid-template-columns"),
                        "unsupported grid-template-columns"
                    );
                    assert!(
                        !rendered.scss.contains("box-shadow"),
                        "unsupported box-shadow"
                    );
                    assert!(rendered.scss.contains("background-color: transparent;"));
                    if mode == Mode::Core {
                        assert!(
                            rendered.scss.contains(".island {\n  background-color: transparent;\n"),
                            "Core .island must be transparent"
                        );
                        assert!(
                            rendered.scss.contains("border: 1px solid transparent;"),
                            "Core .island must have transparent border"
                        );
                        assert!(
                            rendered.scss.contains(".island-v {\n  background-color: transparent;\n"),
                            "Core .island-v must be transparent"
                        );
                        assert!(
                            rendered.scss.contains("rgba(240, 242, 245, 0.10)"),
                            "Core must include subtle translucent hover state"
                        );
                    } else if mode == Mode::Pulse && opacity == Opacity::Percent90 {
                        let expected_bg = rgba(bp.surface, 0.90);
                        let expected_border = rgba(bp.border, 0.22);
                        assert!(
                            rendered.scss.contains(&format!(".island {{\n  background-color: {expected_bg};\n")),
                            "Pulse .island must keep elevated translucent pill"
                        );
                        assert!(
                            rendered.scss.contains(&format!("border: 1px solid {expected_border};")),
                            "Pulse .island must tint border to theme border"
                        );
                    }
                    assert!(rendered.scss.contains("min-width: 16px;"));
                    assert!(rendered.scss.contains(".cc-night {"));
                    assert!(rendered.scss.contains(".cc-night-active {"));
                    assert!(rendered.scss.contains("font-family: \"Inter\", \"Hack Nerd Font\", sans-serif;"));
                    assert!(rendered.scss.contains("font-family: \"Hack Nerd Font Mono\", \"Hack Nerd Font\", sans-serif;"));
                    let active_fg = contrasting_foreground(bp.active);
                    assert!(
                        contrast_ratio(bp.active, active_fg) >= 4.5,
                        "insufficient active button contrast for {theme_choice:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn live_verified_windows_stacking_bg_sliders_control_center_and_power_modal() {
        for mode in [Mode::Zero, Mode::Core, Mode::Pulse] {
            for theme_choice in [
                Theme::Abyss,
                Theme::Forest,
                Theme::Glacier,
                Theme::Lunar,
                Theme::Nocturne,
                Theme::Nova,
                Theme::Predator,
                Theme::Silence,
                Theme::Trench,
            ] {
                let palette = load_palette(theme_choice);
                for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
                    for size in [Size::Compact, Size::Regular, Size::Large] {
                        let mut recipe = Recipe::preset(mode, Some(theme_choice));
                        recipe.edge = edge;
                        recipe.bar_backend = BarBackend::Eww;
                        recipe.panel_size = size;
                        if mode == Mode::Pulse {
                            recipe.motion = Motion::On;
                        }

                        let rendered = render(&recipe, &palette).unwrap();
                        check_balanced_parens(&rendered.yuck).unwrap();

                        // All 4 bar windows use :stacking "bg" for native bspwm fullscreen.
                        for win in BAR_WINDOWS {
                            let form = top_level_forms(&rendered.yuck, "defwindow")
                                .into_iter()
                                .find(|f| f.starts_with(&format!("(defwindow {win}\n")))
                                .unwrap_or_else(|| panic!("missing {win}"));
                            assert!(form.contains(":stacking \"bg\""), "{win} must use :stacking \"bg\"");
                            assert!(form.contains(":windowtype \"dock\""), "{win}");
                            assert!(form.contains(":wm-ignore false"), "{win}");
                        }

                        let h = horizontal_height_px(size);
                        let w = vertical_width_px(size);
                        assert!(rendered.yuck.contains(&format!(":distance \"{h}px\" :side \"top\"")));
                        assert!(rendered.yuck.contains(&format!(":distance \"{h}px\" :side \"bottom\"")));
                        assert!(rendered.yuck.contains(&format!(":distance \"{w}px\" :side \"left\"")));
                        assert!(rendered.yuck.contains(&format!(":distance \"{w}px\" :side \"right\"")));

                        // Control Center (348px), centered Power Modal (520px), and Switcher Modal (460px).
                        assert!(rendered.yuck.contains("(defwindow vela_widget\n"));
                        assert!(rendered.yuck.contains(":width \"348px\""));
                        assert!(rendered.yuck.contains("(defwindow vela_power\n"));
                        assert!(rendered.yuck.contains(":width \"520px\""));
                        assert!(rendered.yuck.contains("(defwindow vela_switcher\n"));
                        assert!(rendered.yuck.contains(":width \"460px\""));
                        assert!(rendered.yuck.contains(":anchor \"center\""));
                        assert!(rendered.yuck.contains("Desktop Profile"));
                        for label in [
                            "Zero", "Core", "Pulse", "Forest", "Abyss", "Predator", "Glacier",
                            "Silence", "Nova", "Trench", "Nocturne", "Lunar", "Control Center",
                            "Power", "Restore",
                        ] {
                            assert!(rendered.yuck.contains(&format!("\"{label}\"")), "missing switcher label {label}");
                        }

                        // Numeric initials prevent GTK scale empty-string errors.
                        assert!(rendered.yuck.contains("(defpoll vol_pct :interval \"3s\" :initial \"50\""));
                        assert!(rendered.yuck.contains("(defpoll bri_pct :interval \"4s\" :initial \"50\""));
                        assert!(rendered.yuck.contains("(scale\n"));

                        // Brand emblem, workspace dots, bar position & pulse wallpaper switchers, power modal cards.
                        assert!(rendered.yuck.contains("\u{E847}"));
                        assert!(rendered.yuck.contains("rofi -show drun"));
                        assert!(rendered.yuck.contains(":valign \"center\""));
                        assert!(rendered.yuck.contains("BAR POSITION"));
                        assert!(rendered.yuck.contains("PULSE WALLPAPER"));
                        for label in [
                            "Forest", "Orca", "Abyss", "Seal", "Spider", "Nova", "Trench",
                            "Nocturne", "Lunar", "Off",
                        ] {
                            assert!(rendered.yuck.contains(&format!("\"{label}\"")), "missing {label}");
                        }
                        for label in ["Lock", "Sleep", "Log out", "Restart", "Power off"] {
                            assert!(rendered.yuck.contains(&format!("\"{label}\"")), "missing {label}");
                        }

                        // Zero forbidden patterns.
                        assert!(!rendered.yuck.contains("\\000"));
                        assert!(!rendered.yuck.contains("\\0"));
                        assert!(!rendered.yuck.contains('\0'));
                        assert!(!rendered.yuck.contains("printf '--'"));
                        for head in ["defpoll", "deflisten"] {
                            for form in top_level_forms(&rendered.yuck, head) {
                                assert!(
                                    !form.contains("${"),
                                    "found ${{ in {head}: {form}"
                                );
                            }
                        }
                        for text in visible_yuck_texts(&rendered.yuck) {
                            assert!(
                                !text.to_ascii_lowercase().contains("vela"),
                                "found branding in visible label: {text:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn renders_all_six_floating_widget_anchors_and_defvar_telemetry() {
        let palette = load_palette(Theme::Abyss);
        for (position, expected_anchor) in [
            (Position::UpperLeft, "top left"),
            (Position::UpperCenter, "top center"),
            (Position::UpperRight, "top right"),
            (Position::LowerLeft, "bottom left"),
            (Position::LowerCenter, "bottom center"),
            (Position::LowerRight, "bottom right"),
        ] {
            let mut recipe = Recipe::daily(Mode::Core, Some(Theme::Abyss));
            recipe.panel_position = position;
            let rendered = render(&recipe, &palette).unwrap();
            check_balanced_parens(&rendered.yuck).unwrap();
            assert!(
                rendered
                    .yuck
                    .contains(&format!(":anchor \"{expected_anchor}\"")),
                "missing anchor {expected_anchor} for {position:?}"
            );
            for var in [
                "(defvar active_edge",
                "(defvar w_time",
                "(defvar w_date",
                "(defvar w_battery",
                "(defvar w_cpu",
                "(defvar w_ram",
                "(defvar w_brightness",
                "(defvar w_wifi",
                "(defvar w_volume",
                "(defvar w_media_status",
                "(defvar w_media_track",
            ] {
                assert!(rendered.yuck.contains(var), "missing {var}");
            }
        }
    }

    #[test]
    fn renders_parameterized_scripts_without_hardcoded_lab_paths() {
        let palette = load_palette(Theme::Predator);
        let recipe = Recipe::daily(Mode::Pulse, Some(Theme::Predator));
        let cfg = Path::new("/home/alice/.vela/eww");
        let assets = Path::new("/opt/vela/assets/wallpapers");
        let rendered = render_with_paths(
            &recipe,
            &palette,
            RenderPaths {
                config_dir: cfg,
                eww_bin: "/home/alice/.local/bin/eww",
                vela_bin: "/home/alice/.local/bin/vela",
                assets_dir: assets,
            },
        )
        .unwrap();

        assert!(rendered.yuck.contains("'/home/alice/.local/bin/vela' profile pulse forest"));
        assert!(rendered.yuck.contains("'/home/alice/.local/bin/vela' profile --restore"));

        assert_eq!(rendered.scripts.len(), 4);
        let script = |name: &str| {
            rendered
                .scripts
                .iter()
                .find(|s| s.name == name)
                .map(|s| s.contents.as_str())
                .unwrap()
        };

        let ws = script("workspaces.sh");
        assert!(ws.contains("bspc subscribe report"));
        assert!(!ws.contains("eww-lab"));

        let sys = script("sysinfo.sh");
        assert!(sys.contains("EWW_BIN='/home/alice/.local/bin/eww'"));
        assert!(sys.contains("CFG='/home/alice/.vela/eww'"));
        assert!(sys.contains("PREF_FILE='/home/alice/.vela/bar-edge.pref'"));
        assert!(sys.contains("vela_bar_top"));
        assert!(sys.contains("close vela_bar_bottom vela_bar_left vela_bar_right"));
        assert!(sys.contains("vela_widget"));
        assert!(sys.contains("vela_power"));
        assert!(sys.contains("vela_switcher"));
        assert!(sys.contains("close_switcher"));
        assert!(sys.contains("maybe_stop_daemon"));
        assert!(sys.contains("ignore_ewmh_struts false"));
        assert!(!sys.contains("eww-lab"));
        assert!(!sys.contains("printf '--'"));

        let watch = script("watch_outside.py");
        assert!(watch.contains("EWW = \"/home/alice/.local/bin/eww\""));
        assert!(watch.contains("CFG = \"/home/alice/.vela/eww\""));
        assert!(watch.contains("xinput"));
        assert!(watch.contains("maybe_stop_daemon"));
        assert!(!watch.contains("eww-lab"));

        let pulse = script("pulse_wallpaper.py");
        assert!(pulse.contains("ASSETS_DIR = \"/opt/vela/assets/wallpapers\""));
        assert!(pulse.contains("os.path.join(ASSETS_DIR, \"forest.png\")"));
        assert!(pulse.contains("os.path.join(ASSETS_DIR, \"glacier-pulse.mp4\")"));
        assert!(pulse.contains("os.path.join(ASSETS_DIR, \"glacier.png\")"));
        for name in ["nova", "trench", "nocturne", "lunar"] {
            assert!(pulse.contains(&format!("os.path.join(ASSETS_DIR, \"{name}-pulse.mp4\")")));
            assert!(pulse.contains(&format!("os.path.join(ASSETS_DIR, \"{name}.png\")")));
        }
        assert!(pulse.contains("CFG = \"/home/alice/.vela/eww\""));
        assert!(pulse.contains("_NET_WM_WINDOW_OPACITY"));
        assert!(pulse.contains("0xFFFFFFFF"));
        assert!(pulse.contains("feh"));
        assert!(!pulse.contains("eww-lab"));
    }

    #[test]
    fn night_light_toggle_and_hardened_modal_close_render_and_execute_offline() {
        use std::fs;
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        use std::path::PathBuf;
        use std::process::Command;

        let palette = load_palette(Theme::Abyss);
        let recipe = Recipe::daily(Mode::Core, Some(Theme::Abyss));

        let root = PathBuf::from(format!("/tmp/vela-eww-render-ux-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Cleanup(root.clone());

        let cfg = root.join("eww");
        let bin = root.join("bin");
        let scripts_dir = cfg.join("scripts");
        fs::create_dir_all(&scripts_dir).unwrap();
        fs::create_dir_all(&bin).unwrap();

        let stub_eww = bin.join("eww");
        let rendered = render_with_paths(
            &recipe,
            &palette,
            RenderPaths {
                config_dir: &cfg,
                eww_bin: stub_eww.to_str().unwrap(),
                vela_bin: "vela",
                assets_dir: &root,
            },
        )
        .unwrap();

        assert!(rendered.scss.is_ascii(), "eww.scss must be pure ASCII");
        assert!(
            rendered
                .yuck
                .contains("(defpoll night_light :interval \"15s\" :initial \"off\""),
            "missing night_light defpoll"
        );
        assert!(rendered.yuck.contains("night_status"));
        assert!(rendered.yuck.contains("toggle_night"));
        assert!(rendered.yuck.contains("Night Light (3800K)"));
        assert!(rendered
            .yuck
            .contains("cc-night ${night_light == 'on' ? 'cc-night-active' : ''}"));
        assert!(rendered.scss.contains(".cc-night {"));
        assert!(rendered.scss.contains(".cc-night-active {"));

        let sys_contents = rendered
            .scripts
            .iter()
            .find(|s| s.name == "sysinfo.sh")
            .unwrap()
            .contents
            .as_str();
        assert!(sys_contents.contains("gammastep -P -O 3800"));
        assert!(sys_contents.contains("gammastep -x"));
        assert!(sys_contents.contains("xwininfo -name \"Eww - "));
        assert!(sys_contents.contains("xdo close"));
        assert!(sys_contents.contains("xdo hide"));

        let sys_path = scripts_dir.join("sysinfo.sh");
        fs::write(&sys_path, sys_contents).unwrap();
        fs::set_permissions(&sys_path, fs::Permissions::from_mode(0o700)).unwrap();

        // Install offline stub tools in temp bin directory.
        let write_stub = |name: &str, body: &str| {
            let p = bin.join(name);
            fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        };
        let log_file = root.join("calls.log");
        write_stub(
            "gammastep",
            &format!("printf 'gammastep %s\\n' \"$*\" >> '{}'", log_file.display()),
        );
        write_stub(
            "eww",
            &format!(
                "printf 'eww %s\\n' \"$*\" >> '{}'\n\
                 case \"$3\" in\n\
                   active-windows) printf '101: vela_bar_top\\n102: vela_widget\\n' ;;\n\
                 esac\n",
                log_file.display()
            ),
        );
        write_stub(
            "xwininfo",
            "printf 'xwininfo: Window id: 0x3800099 \"Eww - vela_widget\"\\n'",
        );
        write_stub(
            "xdo",
            &format!("printf 'xdo %s\\n' \"$*\" >> '{}'", log_file.display()),
        );

        let path_env = format!("{}:/usr/bin:/bin", bin.display());
        let run_sys = |arg: &str| {
            let out = Command::new(&sys_path)
                .arg(arg)
                .env("PATH", &path_env)
                .output()
                .unwrap();
            assert!(out.status.success(), "{arg}: {out:?}");
            String::from_utf8_lossy(&out.stdout).into_owned()
        };

        // Initial night_status is off -> toggle_night activates 3800K -> toggle_night resets.
        assert_eq!(run_sys("night_status"), "off");
        assert_eq!(run_sys("toggle_night"), "on");
        assert_eq!(run_sys("night_status"), "on");
        let mode = fs::metadata(cfg.join("night.state"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "night.state must be private (umask 077)");
        assert_eq!(run_sys("toggle_night"), "off");
        assert_eq!(run_sys("night_status"), "off");

        let log = fs::read_to_string(&log_file).unwrap();
        assert!(log.contains("gammastep -P -O 3800"), "{log}");
        assert!(log.contains("gammastep -x"), "{log}");
        assert!(log.contains("update night_light=on"), "{log}");
        assert!(log.contains("update night_light=off"), "{log}");

        // Stuck Control Center close retries eww close and falls back to xdo close/hide on exact XID.
        run_sys("close_cc");
        let log = fs::read_to_string(&log_file).unwrap();
        assert!(log.contains("xdo close 0x3800099"), "{log}");
        assert!(log.contains("xdo hide 0x3800099"), "{log}");
    }

    #[test]
    fn each_bundled_theme_has_distinct_bar_color_signature() {
        let themes = [
            Theme::Forest,
            Theme::Abyss,
            Theme::Predator,
            Theme::Silence,
            Theme::Glacier,
            Theme::Nova,
            Theme::Trench,
            Theme::Nocturne,
            Theme::Lunar,
        ];
        let mut core_signatures = Vec::new();
        let mut pulse_signatures = Vec::new();
        for theme_choice in themes {
            let palette = load_palette(theme_choice);
            let bp = BarPalette::resolve(theme_choice, &palette);
            let expected_fg = contrasting_foreground(bp.active);
            assert!(
                contrast_ratio(bp.active, expected_fg) >= 4.5,
                "{theme_choice:?} active contrast too low"
            );
            if matches!(
                theme_choice,
                Theme::Abyss
                    | Theme::Predator
                    | Theme::Silence
                    | Theme::Glacier
                    | Theme::Nova
                    | Theme::Trench
                    | Theme::Nocturne
                    | Theme::Lunar
            ) {
                assert_eq!(
                    expected_fg, "#0B0E14",
                    "{theme_choice:?} light active pill must use dark foreground"
                );
            } else {
                assert_eq!(expected_fg, "#F0F2F5");
            }

            let core = render(&Recipe::daily(Mode::Core, Some(theme_choice)), &palette).unwrap();
            assert!(core.scss.is_ascii());
            assert!(core.scss.contains(&format!("color: {};", bp.emblem)));
            assert!(core.scss.contains(&format!(
                ".dot-focused {{\n  min-width: 22px;\n  min-height: 7px;\n  background-color: {};",
                bp.active
            )));
            assert!(core.scss.contains(&format!(
                ".clock-mm-v {{\n  font-size: 14px;\n  font-weight: 700;\n  color: {};",
                bp.active
            )));
            assert!(core.scss.contains(&format!(".ic-ice    {{ color: {}; }}", bp.ice)));
            assert!(core.scss.contains(&format!(".ic-ok     {{ color: {}; }}", bp.ok)));
            assert!(core.scss.contains(&format!(".ic-warn   {{ color: {}; }}", bp.warn)));
            assert!(core.scss.contains(&format!(
                ".edge-active {{\n  background-color: {};\n  border-color: {};\n  color: {};",
                bp.active, bp.active, expected_fg
            )));
            assert!(core.scss.contains(&format!(
                ".sw-active {{\n  background-color: {};\n  border-color: {};\n  color: {};",
                bp.active, bp.active, expected_fg
            )));
            core_signatures.push((theme_choice, core.scss));

            let pulse = render(&Recipe::daily(Mode::Pulse, Some(theme_choice)), &palette).unwrap();
            assert!(pulse.scss.is_ascii());
            assert!(pulse.scss.contains(&format!(
                ".island {{\n  background-color: {};",
                rgba(bp.surface, 0.92)
            )));
            assert!(pulse.scss.contains(&format!(
                "border: 1px solid {};",
                rgba(bp.border, 0.22)
            )));
            pulse_signatures.push((theme_choice, pulse.scss));
        }

        for signatures in [&core_signatures, &pulse_signatures] {
            for i in 0..signatures.len() {
                for j in (i + 1)..signatures.len() {
                    assert_ne!(
                        signatures[i].1, signatures[j].1,
                        "{:?} and {:?} must produce distinct eww.scss",
                        signatures[i].0, signatures[j].0
                    );
                }
            }
        }
    }
}
