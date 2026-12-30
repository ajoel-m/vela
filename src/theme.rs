use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub fn bundled_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/themes"))
}

pub const ANSI_KEYS: [&str; 16] = [
    "color0", "color1", "color2", "color3",
    "color4", "color5", "color6", "color7",
    "color8", "color9", "color10", "color11",
    "color12", "color13", "color14", "color15",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KittyTheme {
    pub background: &'static str,
    pub foreground: &'static str,
    pub selection_background: &'static str,
    pub selection_foreground: &'static str,
    pub cursor: &'static str,
    pub cursor_text_color: &'static str,
    pub active_border_color: &'static str,
    pub inactive_border_color: &'static str,
    pub tab_bar_background: &'static str,
    pub active_tab_background: &'static str,
    pub active_tab_foreground: &'static str,
    pub inactive_tab_background: &'static str,
    pub inactive_tab_foreground: &'static str,
    pub cursor_shape: &'static str,
    pub tab_bar_style: &'static str,
    pub ansi: [&'static str; 16],
}

// Forest: exact match to the user's original Kitty configuration.
const FOREST_KITTY: KittyTheme = KittyTheme {
    background: "#091624",
    foreground: "#DAEBF9",
    selection_background: "#2F4F6B",
    selection_foreground: "#DDEBF7",
    cursor: "#86C9F5",
    cursor_text_color: "#091624",
    active_border_color: "#86C9F5",
    inactive_border_color: "#365372",
    tab_bar_background: "#091624",
    active_tab_background: "#86C9F5",
    active_tab_foreground: "#091624",
    inactive_tab_background: "#091624",
    inactive_tab_foreground: "#DAEBF9",
    cursor_shape: "beam",
    tab_bar_style: "fade",
    ansi: [
        "#0D1017", "#C73550", "#7FA38B", "#CBAA74",
        "#81B9D0", "#B788B9", "#72B8B8", "#F0F2F5",
        "#566070", "#E0526C", "#9CC6A8", "#E4C38F",
        "#A6D5E7", "#D5A9D5", "#99D3D3", "#FFFFFF",
    ],
};

// Abyss v2: Pelagic Slate & Warm Pearl.
const ABYSS_KITTY: KittyTheme = KittyTheme {
    background: "#0A131E",
    foreground: "#DDEBF7",
    selection_background: "#2F4F6B",
    selection_foreground: "#DDEBF7",
    cursor: "#5FD3C4",
    cursor_text_color: "#0A131E",
    active_border_color: "#4E99A8",
    inactive_border_color: "#1B324A",
    tab_bar_background: "#0A131E",
    active_tab_background: "#132334",
    active_tab_foreground: "#E6B980",
    inactive_tab_background: "#0A131E",
    inactive_tab_foreground: "#6C8AA3",
    cursor_shape: "underline",
    tab_bar_style: "separator",
    ansi: [
        "#132334", "#E8747C", "#5FD3C4", "#E6B980",
        "#78A9E6", "#B695E8", "#66D4DF", "#C7DEF0",
        "#4E6A85", "#FF9199", "#84EAD9", "#F5CFA0",
        "#9BC2F5", "#CFB5FF", "#8EE6F0", "#EDF6FD",
    ],
};

// Predator v3: Orca Noir.
const PREDATOR_KITTY: KittyTheme = KittyTheme {
    background: "#08090C",
    foreground: "#ECEEF2",
    selection_background: "#3E4452",
    selection_foreground: "#C8D6E5",
    cursor: "#E61E3C",
    cursor_text_color: "#08090C",
    active_border_color: "#E61E3C",
    inactive_border_color: "#D8DCE3",
    tab_bar_background: "#08090C",
    active_tab_background: "#E8EAEE",
    active_tab_foreground: "#08090C",
    inactive_tab_background: "#15171D",
    inactive_tab_foreground: "#7D8390",
    cursor_shape: "beam",
    tab_bar_style: "powerline",
    ansi: [
        "#15171D", "#E61E3C", "#6FD4A8", "#E6C47A",
        "#7DA8E6", "#C78BD9", "#76C7D4", "#D8DCE3",
        "#5A606E", "#FF4762", "#92E6C1", "#F5DA9D",
        "#9EC2F5", "#DDA9EB", "#9ADCE6", "#F7F8FA",
    ],
};

// Silence v2: Warm Graphite & Botanical Muted.
const SILENCE_KITTY: KittyTheme = KittyTheme {
    background: "#0D0D10",
    foreground: "#E4E2DD",
    selection_background: "#424654",
    selection_foreground: "#E4E2DD",
    cursor: "#D96B6B",
    cursor_text_color: "#0D0D10",
    active_border_color: "#5A6577",
    inactive_border_color: "#23252C",
    tab_bar_background: "#0D0D10",
    active_tab_background: "#1B1C22",
    active_tab_foreground: "#D4B982",
    inactive_tab_background: "#0D0D10",
    inactive_tab_foreground: "#626570",
    cursor_shape: "beam",
    tab_bar_style: "fade",
    ansi: [
        "#1B1C22", "#D96B6B", "#8AB89A", "#D4B982",
        "#7FA6C7", "#A996C4", "#78B8B8", "#CFCED2",
        "#5E616E", "#EB8A8A", "#A7D1B5", "#E8D1A0",
        "#9EC0DE", "#C4B3DB", "#98D1D1", "#F0EFEA",
    ],
};

// Glacier: Arctic Cobalt & Aurora Lavender.
const GLACIER_KITTY: KittyTheme = KittyTheme {
    background: "#0A1226",
    foreground: "#E2ECFA",
    selection_background: "#32507A",
    selection_foreground: "#E2ECFA",
    cursor: "#94D0FF",
    cursor_text_color: "#0A1226",
    active_border_color: "#74B8F7",
    inactive_border_color: "#2E4A73",
    tab_bar_background: "#0A1226",
    active_tab_background: "#192C4D",
    active_tab_foreground: "#94D0FF",
    inactive_tab_background: "#0A1226",
    inactive_tab_foreground: "#6F8CB5",
    cursor_shape: "beam",
    tab_bar_style: "fade",
    ansi: [
        "#15223D", "#EE7B8B", "#6ED4B4", "#F0C67F",
        "#74B8F7", "#C19AF5", "#76D8E8", "#D0E0F5",
        "#4D6994", "#FF98A6", "#91E8CC", "#FFDA9C",
        "#99CFFF", "#D6B8FF", "#9BE9F5", "#F0F6FF",
    ],
};

// Nova: Solar Crimson & Warm Gold.
const NOVA_KITTY: KittyTheme = KittyTheme {
    background: "#080608",
    foreground: "#F4ECE6",
    selection_background: "#54303B",
    selection_foreground: "#F0BCC4",
    cursor: "#F2C166",
    cursor_text_color: "#080608",
    active_border_color: "#E63244",
    inactive_border_color: "#4A2A32",
    tab_bar_background: "#080608",
    active_tab_background: "#E63244",
    active_tab_foreground: "#080608",
    inactive_tab_background: "#181115",
    inactive_tab_foreground: "#B59BA2",
    cursor_shape: "beam",
    tab_bar_style: "powerline",
    ansi: [
        "#181115", "#F04A5B", "#74D4A0", "#F2C166",
        "#73A8E6", "#D48CE0", "#6AC6D9", "#E6DCD4",
        "#664E56", "#FF6E7D", "#96E8BA", "#FFD68A",
        "#98C3F5", "#E5AEF0", "#8EE0F0", "#FAF4F0",
    ],
};

// Trench: Deep Bathyal Teal & Warm Brass.
const TRENCH_KITTY: KittyTheme = KittyTheme {
    background: "#071113",
    foreground: "#DCECEB",
    selection_background: "#275259",
    selection_foreground: "#DCECEB",
    cursor: "#5FB8AD",
    cursor_text_color: "#071113",
    active_border_color: "#5FB8AD",
    inactive_border_color: "#26494D",
    tab_bar_background: "#071113",
    active_tab_background: "#112428",
    active_tab_foreground: "#DFC078",
    inactive_tab_background: "#071113",
    inactive_tab_foreground: "#6A9194",
    cursor_shape: "underline",
    tab_bar_style: "separator",
    ansi: [
        "#112428", "#EB7B82", "#5FB8AD", "#DFC078",
        "#6CA2D6", "#B796DE", "#6ED2CC", "#C7DFDE",
        "#46686C", "#FF9BA1", "#82D9CE", "#F2D799",
        "#8FC0EB", "#D0B4F2", "#92EBE5", "#EEF8F7",
    ],
};

// Nocturne: Velvet Plum & Antique Parchment.
const NOCTURNE_KITTY: KittyTheme = KittyTheme {
    background: "#0B090B",
    foreground: "#EFE6DC",
    selection_background: "#52353E",
    selection_foreground: "#EFE6DC",
    cursor: "#E8D7A8",
    cursor_text_color: "#0B090B",
    active_border_color: "#D64550",
    inactive_border_color: "#4B2D33",
    tab_bar_background: "#0B090B",
    active_tab_background: "#1C1418",
    active_tab_foreground: "#E8D7A8",
    inactive_tab_background: "#0B090B",
    inactive_tab_foreground: "#8A797E",
    cursor_shape: "beam",
    tab_bar_style: "fade",
    ansi: [
        "#1C1418", "#E55A65", "#86C49A", "#E8D7A8",
        "#8899C9", "#C48EC4", "#7BC2C2", "#DED4CA",
        "#615056", "#F77E88", "#A5DBB6", "#F7E9C4",
        "#A8B8E6", "#DBAEE0", "#9EDBDB", "#F8F2EC",
    ],
};

// Lunar: Midnight Violet & Moonlit Sand.
const LUNAR_KITTY: KittyTheme = KittyTheme {
    background: "#0B0910",
    foreground: "#EAE4F2",
    selection_background: "#43375E",
    selection_foreground: "#EAE4F2",
    cursor: "#A984DB",
    cursor_text_color: "#0B0910",
    active_border_color: "#A984DB",
    inactive_border_color: "#3E3354",
    tab_bar_background: "#0B0910",
    active_tab_background: "#1A1524",
    active_tab_foreground: "#D9C3A3",
    inactive_tab_background: "#0B0910",
    inactive_tab_foreground: "#7B7091",
    cursor_shape: "beam",
    tab_bar_style: "separator",
    ansi: [
        "#1A1524", "#E87488", "#6EC4A8", "#D9C3A3",
        "#84A6E3", "#A984DB", "#74C7D4", "#D8D1E3",
        "#584D6E", "#FA96A7", "#90DEC4", "#EDE0C7",
        "#A4C1F5", "#C4A6F0", "#96E0EB", "#F5F2FA",
    ],
};

const BUNDLED_KITTY_THEMES: [&KittyTheme; 9] = [
    &FOREST_KITTY,
    &ABYSS_KITTY,
    &GLACIER_KITTY,
    &PREDATOR_KITTY,
    &SILENCE_KITTY,
    &NOVA_KITTY,
    &TRENCH_KITTY,
    &NOCTURNE_KITTY,
    &LUNAR_KITTY,
];

const DEFAULT_ANSI: [&str; 16] = SILENCE_KITTY.ansi;

pub struct Palette {
    pub background: String,
    pub foreground: String,
    pub accent: String,
    pub border: String,
}

impl Palette {
    pub fn kitty_theme(&self) -> Option<&'static KittyTheme> {
        let bg = self.background.as_str();
        let ac = self.accent.as_str();
        if bg.eq_ignore_ascii_case("#0D1017") && ac.eq_ignore_ascii_case("#C73550") {
            Some(&FOREST_KITTY)
        } else if bg.eq_ignore_ascii_case("#091624") && ac.eq_ignore_ascii_case("#86C9F5") {
            Some(&ABYSS_KITTY)
        } else if bg.eq_ignore_ascii_case("#0A1226") && ac.eq_ignore_ascii_case("#74B8F7") {
            Some(&GLACIER_KITTY)
        } else if bg.eq_ignore_ascii_case("#100B0F") && ac.eq_ignore_ascii_case("#F53948") {
            Some(&PREDATOR_KITTY)
        } else if bg.eq_ignore_ascii_case("#040405") && ac.eq_ignore_ascii_case("#EE3E4D") {
            Some(&SILENCE_KITTY)
        } else if bg.eq_ignore_ascii_case("#080608") && ac.eq_ignore_ascii_case("#E63244") {
            Some(&NOVA_KITTY)
        } else if bg.eq_ignore_ascii_case("#071113") && ac.eq_ignore_ascii_case("#5FB8AD") {
            Some(&TRENCH_KITTY)
        } else if bg.eq_ignore_ascii_case("#0B090B") && ac.eq_ignore_ascii_case("#D64550") {
            Some(&NOCTURNE_KITTY)
        } else if bg.eq_ignore_ascii_case("#0B0910") && ac.eq_ignore_ascii_case("#A984DB") {
            Some(&LUNAR_KITTY)
        } else {
            None
        }
    }

    pub fn ansi_colors(&self) -> &'static [&'static str; 16] {
        self.kitty_theme()
            .map_or(&DEFAULT_ANSI, |theme| &theme.ansi)
    }

    pub fn bspwm_normal_border(&self) -> &str {
        if self.background.eq_ignore_ascii_case("#100B0F")
            && self.accent.eq_ignore_ascii_case("#F53948")
        {
            "#D8DCE3"
        } else {
            &self.border
        }
    }
}

pub fn kitty_theme_by_colors(
    background: &str,
    foreground: &str,
    cursor: &str,
    inactive_border: &str,
) -> Option<&'static KittyTheme> {
    BUNDLED_KITTY_THEMES.into_iter().find(|kt| {
        kt.background.eq_ignore_ascii_case(background)
            && kt.foreground.eq_ignore_ascii_case(foreground)
            && kt.cursor.eq_ignore_ascii_case(cursor)
            && kt.inactive_border_color.eq_ignore_ascii_case(inactive_border)
    })
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn kitty_theme_by_name(theme_name: &str) -> Option<&'static KittyTheme> {
    match theme_name {
        "forest" => Some(&FOREST_KITTY),
        "abyss" => Some(&ABYSS_KITTY),
        "glacier" => Some(&GLACIER_KITTY),
        "predator" => Some(&PREDATOR_KITTY),
        "silence" => Some(&SILENCE_KITTY),
        "nova" => Some(&NOVA_KITTY),
        "trench" => Some(&TRENCH_KITTY),
        "nocturne" => Some(&NOCTURNE_KITTY),
        "lunar" => Some(&LUNAR_KITTY),
        _ => None,
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn ansi_palette(theme_name: &str) -> Option<&'static [&'static str; 16]> {
    kitty_theme_by_name(theme_name).map(|theme| &theme.ansi)
}

pub fn list(dir: &Path) -> Result<Vec<String>, String> {
    Ok(inventory(dir)?.into_iter().map(|(name, _)| name).collect())
}

pub fn inventory(dir: &Path) -> Result<Vec<(String, Palette)>, String> {
    if dir == bundled_dir() {
        crate::state::validate_dir(dir)?;
    }
    let mut names = Vec::new();
    let entries = fs::read_dir(dir).map_err(|e| format!("{dir:?}: {e}"))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("{dir:?}: {e}"))?.path();
        if path.extension().is_some_and(|ext| ext == "theme") {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(|| format!("invalid theme name: {path:?}"))?;
            names.push(name.to_owned());
        }
    }
    names.sort();
    names
        .into_iter()
        .map(|name| load(dir, &name).map(|palette| (name, palette)))
        .collect()
}

pub fn validate_name(name: &str) -> Result<(), String> {
    if !name.starts_with(|c: char| c.is_ascii_lowercase())
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("invalid theme name; use [a-z][a-z0-9-]*".into());
    }
    Ok(())
}

pub fn load(dir: &Path, name: &str) -> Result<Palette, String> {
    validate_name(name)?;
    if dir == bundled_dir() {
        crate::state::validate_dir(dir)?;
    }
    let path = dir.join(format!("{name}.theme"));
    let metadata = fs::symlink_metadata(&path).map_err(|e| format!("{path:?}: {e}"))?;
    if !metadata.is_file() {
        return Err(format!("{path:?}: expected a regular theme file"));
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("{path:?}: {e}"))?;
    parse(&text).map_err(|e| format!("{path:?}: {e}"))
}

pub fn is_color(value: &str) -> bool {
    value.starts_with('#')
        && value.len() == 7
        && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn parse(text: &str) -> Result<Palette, String> {
    let mut colors = HashMap::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let number = index + 1;
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("line {number}: expected key=value"))?;
        let (key, value) = (key.trim(), value.trim());
        if !matches!(key, "background" | "foreground" | "accent" | "border") {
            return Err(format!("line {number}: unknown field {key:?}"));
        }
        if !is_color(value) {
            return Err(format!("line {number}: expected #RRGGBB color for {key}"));
        }
        if colors.insert(key, value.to_owned()).is_some() {
            return Err(format!("line {number}: duplicate field {key}"));
        }
    }
    let mut take = |key: &str| {
        colors
            .remove(key)
            .ok_or_else(|| format!("missing field {key}"))
    };
    Ok(Palette {
        background: take("background")?,
        foreground: take("foreground")?,
        accent: take("accent")?,
        border: take("border")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: &str, b: &str) -> f64 {
        let lum = |hex: &str| {
            let chan = |start| {
                let c = u8::from_str_radix(&hex[start..start + 2], 16).unwrap() as f64 / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * chan(1) + 0.7152 * chan(3) + 0.0722 * chan(5)
        };
        let (la, lb) = (lum(a), lum(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn bundled_themes_have_distinct_high_contrast_16_color_ansi_palettes() {
        let names = [
            "forest", "abyss", "glacier", "predator", "silence", "nova", "trench", "nocturne",
            "lunar",
        ];
        let mut palettes = Vec::new();
        for name in names {
            let p = load(bundled_dir(), name).unwrap();
            let kt = p.kitty_theme().expect("bundled theme must have KittyTheme");
            assert_eq!(Some(kt), kitty_theme_by_name(name), "mismatch for {name}");
            let ansi = p.ansi_colors();
            assert_eq!(ansi, &kt.ansi, "ansi mismatch for {name}");
            assert_eq!(Some(ansi), ansi_palette(name), "mismatch for {name}");
            for color in [
                kt.background,
                kt.foreground,
                kt.selection_background,
                kt.selection_foreground,
                kt.cursor,
                kt.cursor_text_color,
                kt.active_border_color,
                kt.inactive_border_color,
                kt.tab_bar_background,
                kt.active_tab_background,
                kt.active_tab_foreground,
                kt.inactive_tab_background,
                kt.inactive_tab_foreground,
            ] {
                assert!(is_color(color), "{name} invalid Kitty color: {color}");
            }
            for (idx, color) in ansi.iter().enumerate() {
                assert!(is_color(color), "{name} color{idx} invalid: {color}");
                // Primary foreground hues (color1..=color7 and color9..=color15) must have
                // strong readability against the Kitty background.
                // Forest color1 (#C73550, exact user original) is 3.52 and Predator color1
                // (#E61E3C, Orca Noir crimson) is 4.38; all other foreground hues are >= 4.5.
                if (1..=7).contains(&idx) || (9..=15).contains(&idx) {
                    let ratio = contrast(kt.background, color);
                    let min_ratio = match (name, idx) {
                        ("forest", 1) => 3.5,
                        ("predator", 1) => 4.3,
                        _ => 4.5,
                    };
                    assert!(
                        ratio >= min_ratio,
                        "{name} color{idx} ({color}) contrast on {} too low: {ratio:.2} < {min_ratio}",
                        kt.background
                    );
                }
            }
            palettes.push((name, ansi));
        }
        for i in 0..palettes.len() {
            for j in (i + 1)..palettes.len() {
                assert_ne!(
                    palettes[i].1, palettes[j].1,
                    "{} and {} must have distinct ANSI palettes",
                    palettes[i].0, palettes[j].0
                );
            }
        }
    }

    #[test]
    fn predator_uses_glacier_silver_unfocused_bspwm_border() {
        let predator = load(bundled_dir(), "predator").unwrap();
        assert_eq!(predator.bspwm_normal_border(), "#D8DCE3");
        for name in [
            "forest", "abyss", "glacier", "silence", "nova", "trench", "nocturne", "lunar",
        ] {
            let p = load(bundled_dir(), name).unwrap();
            assert_eq!(p.bspwm_normal_border(), p.border);
        }
    }
}
