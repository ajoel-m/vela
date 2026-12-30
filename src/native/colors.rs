use super::Files;
use crate::apps::readable;
use crate::bar_style::{Style, STYLES};
use crate::kitty;
use crate::theme::{is_color, kitty_theme_by_colors, KittyTheme, Palette, ANSI_KEYS};

enum Format {
    Rofi,
    Kitty,
    KittyOptional,
    Polybar,
    OptionalRoles,
}

// Start from the first snapshot, never from a previously generated policy.
// Keep overridden lines visible as comments and set each key once after includes.
fn kitty_policy(input: &str, options: &[(&str, &str)]) -> String {
    if options.is_empty() {
        return input.to_owned();
    }
    let newline = if input.contains("\r\n") { "\r\n" } else { "\n" };
    let mut output = String::new();
    for line in input.split_inclusive('\n') {
        let key = line.split_whitespace().next();
        if options.iter().any(|(name, _)| key == Some(*name)) {
            output.push_str("# VELA original: ");
        }
        output.push_str(line);
    }
    if !output.ends_with('\n') {
        output.push_str(newline);
    }
    for (name, value) in options {
        output.push_str(&format!("{name} {value}{newline}"));
    }
    output
}

pub(super) fn kitty_profile_for_theme(input: &str, mode: &str, theme: &KittyTheme) -> String {
    let options: Vec<_> = kitty::layout_for_theme(mode, theme)
        .into_iter()
        .chain(kitty::tabs_for_theme(theme))
        .chain(kitty::surface(mode))
        .chain(
            kitty::workload(mode)
                .iter()
                .copied()
                .filter(|(k, _)| *k != "background_opacity"),
        )
        .collect();
    kitty_policy(input, &options)
}

pub(super) fn v2_kitty_profile(input: &str, mode: &str, palette: &Palette) -> String {
    let options: Vec<_> = kitty::layout(mode)
        .into_iter()
        .chain(kitty::tabs(mode, palette))
        .chain(kitty::surface(mode))
        .chain(
            kitty::workload(mode)
                .iter()
                .copied()
                .filter(|(k, _)| *k != "background_opacity"),
        )
        .collect();
    kitty_policy(input, &options)
}

pub(super) fn kitty_profile(input: &str, mode: &str, palette: &Palette) -> String {
    match palette.kitty_theme() {
        Some(theme) => kitty_profile_for_theme(input, mode, theme),
        None => v2_kitty_profile(input, mode, palette),
    }
}

pub(super) fn previous_kitty_profile(input: &str, mode: &str, palette: &Palette) -> String {
    let options: Vec<_> = kitty::layout(mode)
        .into_iter()
        .chain(kitty::tabs(mode, palette))
        .chain(kitty::workload(mode).iter().copied())
        .collect();
    kitty_policy(input, &options)
}

pub(super) fn legacy_kitty_profile(input: &str, mode: &str) -> String {
    kitty_policy(input, kitty::workload(mode))
}

pub(super) fn managed_kitty(base: &str, normalized: &str, snapshot: &str) -> bool {
    let modes = ["core", "zero", "pulse"];
    if modes.iter().any(|mode| legacy_kitty_profile(base, mode) == normalized) {
        return true;
    }
    // The primary colors have already passed the exact shape checks in render.
    // Reconstruct the tab policy from these recorded colors, not today's theme
    // files or the tab colors being checked.
    let color = |key: &str| {
        snapshot.lines().find_map(|line| {
            let (name, value) = line.trim().split_once(char::is_whitespace)?;
            let value = value.trim();
            (name == key && is_color(value)).then(|| value.to_owned())
        })
    };
    let [Some(background), Some(foreground), Some(accent), Some(border)] =
        ["background", "foreground", "cursor", "inactive_border_color"].map(color)
    else {
        return false;
    };
    let kitty_theme = kitty_theme_by_colors(&background, &foreground, &accent, &border);
    let palette = Palette { background, foreground, accent, border };
    modes.iter().any(|mode| {
        kitty_theme.is_some_and(|theme| kitty_profile_for_theme(base, mode, theme) == normalized)
            || v2_kitty_profile(base, mode, &palette) == normalized
            || previous_kitty_profile(base, mode, &palette) == normalized
    })
}

// Only replace a single literal per required key within the supported block.
// Any other content, including comments and line endings, is copied verbatim.
fn patch(input: &str, format: Format, colors: &[(&str, &str)]) -> Result<String, String> {
    let mut output = String::new();
    let mut seen = vec![false; colors.len()];
    let mut active = matches!(format, Format::Kitty | Format::KittyOptional);
    let mut blocks = 0;
    for line in input.split_inclusive('\n') {
        let text = line.trim();
        let pair = match format {
            Format::Rofi => {
                if text == "* {" {
                    blocks += 1;
                    active = true;
                } else if text == "}" {
                    active = false;
                }
                text.split_once(':')
            }
            Format::Kitty | Format::KittyOptional => {
                if matches!(
                    text.split_whitespace().next(),
                    Some("include" | "globinclude" | "envinclude" | "geninclude")
                ) {
                    if text != "include kitty.conf" {
                        return Err("unexpected Kitty include".into());
                    }
                    blocks += 1;
                }
                text.split_once(char::is_whitespace)
            }
            Format::Polybar | Format::OptionalRoles => {
                if text.starts_with('[') {
                    active = text == "[color]";
                    blocks += usize::from(active);
                }
                text.split_once('=')
            }
        };
        let Some((key, value)) = pair.filter(|_| active) else {
            output.push_str(line);
            continue;
        };
        let Some(index) = colors.iter().position(|(k, _)| *k == key.trim()) else {
            output.push_str(line);
            continue;
        };
        let value = value.trim();
        let literal = if matches!(format, Format::Rofi) {
            value.strip_suffix(';').ok_or("missing Rofi semicolon")?.trim()
        } else {
            value
        };
        let (key, color) = colors[index];
        let argb = literal.len() == 9
            && (matches!(format, Format::OptionalRoles)
                || matches!(format, Format::Polybar) && key == "bg");
        let replacement = if argb
            && literal.starts_with('#')
            && literal[1..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            format!("{}{}", &literal[..3], &color[1..])
        } else if is_color(literal) {
            color.to_owned()
        } else {
            return Err(format!("invalid color for {key}"));
        };
        if seen[index] {
            return Err(format!("duplicate color key: {key}"));
        }
        seen[index] = true;
        output.push_str(&line.replacen(literal, &replacement, 1));
    }
    if blocks != 1
        || !matches!(format, Format::OptionalRoles | Format::KittyOptional)
            && !seen.into_iter().all(|present| present)
        || active && matches!(format, Format::Rofi)
    {
        return Err("unsupported palette block or missing required keys".into());
    }
    Ok(output)
}

pub(super) fn primary(input: &str, style: &Style) -> Result<String, String> {
    let colors = style.colors();
    let base = patch(input, Format::Polybar, &colors[..3])?;
    patch(&base, Format::OptionalRoles, &colors[3..])
}

// bg/fg/ac have already been normalized. Compare the remaining bytes to
// the original or one whole generated role set, never arbitrary literals.
pub(super) fn managed_bar(base: &str, snapshot: &str) -> bool {
    snapshot == base || STYLES.iter().any(|style| {
        patch(base, Format::OptionalRoles, &style.colors()[3..])
            .is_ok_and(|expected| expected == snapshot)
    })
}

#[cfg(test)]
pub(super) fn render_legacy_kitty(input: &str, p: &Palette) -> Result<String, String> {
    let fg = readable(&p.background, &p.foreground);
    let ink = readable(&p.accent, &p.background);
    let kitty = [
        ("background", p.background.as_str()),
        ("foreground", fg),
        ("selection_background", &p.accent),
        ("selection_foreground", ink),
        ("cursor", &p.accent),
        ("cursor_text_color", ink),
        ("active_border_color", &p.accent),
        ("inactive_border_color", &p.border),
    ];
    patch(input, Format::Kitty, &kitty).map_err(|e| format!("Kitty: {e}"))
}

pub(super) fn render(files: &Files, p: &Palette) -> Result<Files, String> {
    render_with_bar(files, p, &files[2], None)
}

pub(super) fn render_with_bar(
    files: &Files,
    p: &Palette,
    bar_input: &str,
    style: Option<&Style>,
) -> Result<Files, String> {
    if [&p.background, &p.foreground, &p.accent, &p.border]
        .iter()
        .any(|color| !is_color(color))
    {
        return Err("invalid palette".into());
    }
    let fg = readable(&p.background, &p.foreground);
    let accent = readable(&p.background, &p.accent);
    let ink = readable(&p.accent, &p.background);
    let rofi = [
        ("background", p.background.as_str()),
        ("bg-alt", &p.accent),
        ("fg", fg),
        ("accent-blue", ink),
        ("accent-crimson", accent),
    ];
    let kitty = match p.kitty_theme() {
        Some(theme) => [
            ("background", theme.background),
            ("foreground", theme.foreground),
            ("selection_background", theme.selection_background),
            ("selection_foreground", theme.selection_foreground),
            ("cursor", theme.cursor),
            ("cursor_text_color", theme.cursor_text_color),
            ("active_border_color", theme.active_border_color),
            ("inactive_border_color", theme.inactive_border_color),
        ],
        None => [
            ("background", p.background.as_str()),
            ("foreground", fg),
            ("selection_background", &p.accent),
            ("selection_foreground", ink),
            ("cursor", &p.accent),
            ("cursor_text_color", ink),
            ("active_border_color", &p.accent),
            ("inactive_border_color", &p.border),
        ],
    };
    let ansi = p.ansi_colors();
    let kitty_ansi: [(&str, &str); 16] = std::array::from_fn(|i| (ANSI_KEYS[i], ansi[i]));
    let bar = [("bg", p.background.as_str()), ("fg", fg), ("ac", accent)];
    Ok([
        patch(&files[0], Format::Rofi, &rofi).map_err(|e| format!("Rofi: {e}"))?,
        patch(&files[1], Format::Kitty, &kitty)
            .and_then(|patched| patch(&patched, Format::KittyOptional, &kitty_ansi))
            .map_err(|e| format!("Kitty: {e}"))?,
        match style {
            Some(style) => primary(bar_input, style),
            None => patch(bar_input, Format::Polybar, &bar),
        }
        .map_err(|e| format!("Polybar: {e}"))?,
    ])
}
