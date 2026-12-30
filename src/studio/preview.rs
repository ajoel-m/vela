use super::art::{PendingImport, Wallpaper};
use super::panel::Layout;
use super::recipe::{Item, Opacity, Recipe, ResolvedBackend};
use crate::{bar_style, theme};
use std::path::Path;

pub(super) fn title(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

pub(super) fn item(item: Item) -> &'static str {
    match item {
        Item::Time => "Time",
        Item::Date => "Date",
        Item::Battery => "Battery",
        Item::Cpu => "CPU",
        Item::Ram => "RAM",
        Item::Brightness => "Brightness",
        Item::Wifi => "Wi-Fi",
        Item::Volume => "Volume",
    }
}

fn swatch(hex: &str, color: bool) -> String {
    if !color || !theme::is_color(hex) {
        return hex.into();
    }
    let (r, g, b) = (
        u8::from_str_radix(&hex[1..3], 16).unwrap(),
        u8::from_str_radix(&hex[3..5], 16).unwrap(),
        u8::from_str_radix(&hex[5..7], 16).unwrap(),
    );
    format!("\x1b[48;2;{r};{g};{b}m  \x1b[0m")
}

pub(super) fn wallpaper_label(wallpaper: &Wallpaper, has_draft: bool) -> String {
    if has_draft {
        return "Local image (not saved)".into();
    }
    match wallpaper {
        Wallpaper::Bundled(theme) => title(theme.as_str()),
        Wallpaper::Local(_) => format!("Imported {}", &wallpaper.token()[6..14]),
    }
}

pub(super) fn thumbnail(
    wallpaper: &Wallpaper,
    pending: Option<&PendingImport>,
    home: &Path,
    color: bool,
) -> Result<String, String> {
    match pending {
        Some(import) => Ok(import.thumbnail().render(color)),
        None => wallpaper.thumbnail(home).map(|image| image.render(color)),
    }
}

pub(super) fn summary(recipe: &Recipe, pending: bool, color: bool) -> String {
    let colors = theme::load(theme::bundled_dir(), recipe.theme.as_str()).ok();
    let desktop = colors.as_ref().map_or(String::new(), |p| {
        format!(" {} {}", swatch(&p.background, color), swatch(&p.accent, color))
    });
    let bar = bar_style::lookup(recipe.mode.as_str(), recipe.bar_palette.as_str())
        .map(|style| {
            let colors = style.colors();
            format!(" {} {}", swatch(colors[0].1, color), swatch(colors[4].1, color))
        })
        .unwrap_or_default();
    let opacity = match recipe.opacity {
        Opacity::Original => "Mode default",
        Opacity::Opaque => "Opaque (100%)",
        Opacity::Percent90 => "90%",
        Opacity::Percent80 => "80%",
    };
    let edge = match recipe.resolved_backend() {
        ResolvedBackend::None => "Hidden".into(),
        ResolvedBackend::Polybar => format!("{} (Polybar)", title(recipe.edge.as_str())),
        ResolvedBackend::Eww => format!("{} (Eww)", title(recipe.edge.as_str())),
    };
    format!(
        "  {} · Desktop {}{desktop} · Bar {}{bar}\n  Edge: {edge}   Opacity: {opacity}   Motion: {}\n  Wallpaper: {}",
        title(recipe.mode.as_str()),
        title(recipe.theme.as_str()),
        title(recipe.bar_palette.as_str()),
        title(recipe.motion.as_str()),
        wallpaper_label(&recipe.wallpaper, pending),
    )
}

pub(super) fn panel(recipe: &Recipe) -> String {
    let Some(layout) = Layout::measure(recipe) else {
        return "  On-demand panel: Off".into();
    };
    let labels = recipe.panel_items.as_slice().iter()
        .map(|value| item(*value)).collect::<Vec<_>>().join(" | ");
    let label = format!("[ {labels} ]");
    let anchor = layout.position.as_str();
    let max = 70_usize;
    let pad = if anchor.ends_with("right") {
        max.saturating_sub(label.len())
    } else if anchor.ends_with("center") {
        max.saturating_sub(label.len()) / 2
    } else {
        0
    };
    let (upper, lower) = if anchor.starts_with("upper") {
        (format!("{}{label}", " ".repeat(pad)), String::new())
    } else {
        (String::new(), format!("{}{label}", " ".repeat(pad)))
    };
    format!(
        "  On-demand panel: {} · {} · {} × {} px\n  {upper}\n  {lower}",
        title(recipe.panel_size.as_str()),
        anchor,
        layout.width,
        layout.height,
    )
}

pub(super) fn compare(recipe: &Recipe, baseline: &Recipe, pending: bool) -> String {
    let old_items = baseline.panel_items.as_slice().iter()
        .map(|value| item(*value)).collect::<Vec<_>>().join("/");
    let fields = [
        (recipe.mode != baseline.mode, format!("mode {}", title(baseline.mode.as_str()))),
        (recipe.theme != baseline.theme, format!("desktop {}", title(baseline.theme.as_str()))),
        (recipe.bar_palette != baseline.bar_palette, format!("bar palette {}", title(baseline.bar_palette.as_str()))),
        (recipe.edge != baseline.edge, format!("edge {}", baseline.edge.as_str())),
        (recipe.bar_backend != baseline.bar_backend, format!("backend {}", baseline.bar_backend.as_str())),
        (recipe.opacity != baseline.opacity, format!("opacity {}", baseline.opacity.as_str())),
        (recipe.motion != baseline.motion, format!("motion {}", baseline.motion.as_str())),
        (recipe.wallpaper != baseline.wallpaper || pending, format!("wallpaper {}", wallpaper_label(&baseline.wallpaper, false))),
        (recipe.panel_items != baseline.panel_items, format!("widgets {}", if old_items.is_empty() { "off" } else { &old_items })),
        (recipe.panel_size != baseline.panel_size, format!("size {}", baseline.panel_size.as_str())),
        (recipe.panel_position != baseline.panel_position, format!("anchor {}", baseline.panel_position.as_str())),
    ];
    let mut result = String::from("  Previous values: ");
    let mut width = result.len();
    let mut changed = false;
    for (different, field) in fields {
        if !different {
            continue;
        }
        if changed {
            if width + 2 + field.len() > 72 {
                result.push_str("\n                   ");
                width = 19;
            } else {
                result.push_str(", ");
                width += 2;
            }
        }
        result.push_str(&field);
        width += field.len();
        changed = true;
    }
    if changed {
        result
    } else {
        "  No changes from the saved recipe or preset.".into()
    }
}
