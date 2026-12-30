use super::super::{
    preview,
    recipe::{Mode, Motion, Opacity, Recipe, ResolvedBackend},
    terminal::safe,
};
use std::fmt::Write as _;

const INK: &str = "\x1b[38;2;224;234;245m";
const SOFT: &str = "\x1b[38;2;153;173;194m";
const ACCENT: &str = "\x1b[1;38;2;161;210;243m";
const RESET: &str = "\x1b[0m";

// Dark swatches and accents follow Silence, Abyss, and Predator respectively.
// Highlight surfaces are a little lighter than the swatch backgrounds.
const COLORS: [(&str, &str, &str); 3] = [
    ("4;4;5", "238;62;77", "37;36;44"),
    ("9;22;36", "134;201;245", "31;51;71"),
    ("16;11;15", "245;57;72", "48;33;43"),
];

struct Card {
    text: String,
    width: usize,
    inset: usize,
    color: bool,
}

impl Card {
    fn new(columns: usize, color: bool) -> Self {
        let inset = if columns >= 72 { 5 } else { 2 };
        let width = columns.saturating_sub(inset + 1).clamp(1, 64);
        Self { text: "\n".into(), width, inset, color }
    }

    fn blank(&mut self) {
        self.text.push('\n');
    }

    fn line(&mut self, value: &str, style: &str) {
        let mut value = safe(value, if value.len() > self.width { self.width.saturating_sub(3) } else { self.width });
        value.truncate(self.width);
        let style = if self.color { style } else { "" };
        let reset = if self.color { RESET } else { "" };
        let _ = writeln!(self.text, "{:inset$}{style}{value}{reset}", "", inset = self.inset);
    }

    fn strip(&mut self, actions: &[&str]) {
        let mut row = String::new();
        for action in actions {
            if !row.is_empty() && row.len() + action.len() + 4 > self.width {
                self.line(&row, INK);
                row.clear();
            }
            if !row.is_empty() {
                row.push_str("    ");
            }
            row.push_str(action);
        }
        self.line(&row, INK);
    }

    fn profile(
        &mut self,
        index: usize,
        label: &str,
        wide: &str,
        medium: &str,
        compact: &str,
        selected: bool,
    ) {
        let mark = if selected { '>' } else { ' ' };
        let description = if self.width >= 52 {
            wide
        } else if self.width >= 42 {
            medium
        } else {
            compact
        };
        let prefix = format!("{mark} {label:<5}");
        let swatches = self.color && self.width >= 42 && self.width >= prefix.len() + description.len() + 8;
        if swatches {
            let (dark, accent, fill) = COLORS[index];
            let base = if selected { format!("\x1b[1;38;2;246;248;251;48;2;{fill}m") } else { INK.into() };
            let text = format!("{base}{prefix}  \x1b[48;2;{dark}m  \x1b[48;2;{accent}m  {RESET}{base}  {description}");
            let pad = self.width.saturating_sub(prefix.len() + description.len() + 8);
            let _ = writeln!(self.text, "{:inset$}{text}{:pad$}{RESET}", "", "", inset = self.inset);
        } else {
            self.line(&format!("{prefix}  {description}"), if selected { ACCENT } else { INK });
        }
    }
}

pub(super) fn home(columns: usize, color: bool, focus: usize, saved: &str, space: &str, action: &str) -> String {
    let mut card = Card::new(columns, color);
    card.line("Desktop", ACCENT);
    card.line("Choose how your session feels.", SOFT);
    card.blank();
    card.line(saved, SOFT);
    if !space.is_empty() {
        card.line(space, SOFT);
    }
    card.blank();
    for (index, (name, wide, medium, compact)) in [
        (
            "Zero",
            "Void / Hidden bar / 0 animations",
            "Void, Hidden bar, 0 animations",
            "Void, Hidden bar, 0 anim",
        ),
        (
            "Core",
            "Baseline / Eww static bar",
            "Baseline, Eww static bar",
            "Baseline, Eww static",
        ),
        (
            "Pulse",
            "Fluid / Eww + Pulse glow",
            "Fluid, Eww + Pulse glow",
            "Fluid, Eww + Pulse glow",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        card.profile(index, name, wide, medium, compact, focus == index);
    }
    card.blank();
    card.strip(&["Enter  Review", "E  Customize", "P  Saved"]);
    card.strip(&["G  Indicators (3s)", action]);
    card.strip(&["T  Toggle widget", "F  Fullscreen"]);
    card.strip(&["S  System", "R  Restore"]);
    card.blank();
    card.line("Up/Down or j/k   Esc closes", SOFT);
    card.text
}

pub(super) const PAGE: usize = 8;

pub(super) fn saved(columns: usize, color: bool, names: &[String], focus: usize) -> String {
    let mut card = Card::new(columns, color);
    card.line("Saved profiles", ACCENT);
    card.blank();
    if names.is_empty() {
        card.line("No saved profiles yet.", INK);
        card.line("Save a draft from Customize.", SOFT);
    } else {
        let start = focus / PAGE * PAGE;
        for (i, name) in names.iter().enumerate().skip(start).take(PAGE) {
            let (mark, style) = if focus == i { ('>', ACCENT) } else { (' ', INK) };
            card.line(&format!("{mark} {name}"), style);
        }
        if names.len() > PAGE {
            card.line(&format!("{} / {}", focus + 1, names.len()), SOFT);
        }
        card.blank();
        card.strip(&["Enter  Review", "E  Customize"]);
    }
    card.line("Esc goes back", SOFT);
    card.text
}

pub(super) fn review(recipe: &Recipe, space: &str) -> String {
    let (kitty, effects) = match recipe.mode {
        Mode::Zero => ("Compact, block cursor", "No shadows, fades or animations"),
        Mode::Core => ("Balanced, beam cursor", "Original compositor effects"),
        Mode::Pulse if recipe.motion == Motion::On => (
            "Roomy, underline cursor",
            "Picom v12.5 native animations, shadows and fades",
        ),
        Mode::Pulse => ("Roomy, underline cursor", "Shadows, no animations or fades"),
    };
    let bar_summary = match recipe.resolved_backend() {
        ResolvedBackend::Polybar => format!(
            "{} / Polybar ({})",
            preview::title(recipe.bar_palette.as_str()),
            recipe.edge.as_str(),
        ),
        ResolvedBackend::Eww => format!(
            "{} / Eww pill bar ({})",
            preview::title(recipe.bar_palette.as_str()),
            recipe.edge.as_str(),
        ),
        ResolvedBackend::None => "Hidden (Polybar hidden, 0 MB Eww)".into(),
    };
    let opacity = match recipe.opacity {
        Opacity::Original => "mode default",
        Opacity::Opaque => "opaque",
        Opacity::Percent90 => "90%",
        Opacity::Percent80 => "80%",
    };
    let items = recipe.panel_items.as_slice();
    let panel = if items.is_empty() {
        "  Indicators   Off".into()
    } else {
        let labels = items.iter().map(|&item| preview::item(item)).collect::<Vec<_>>();
        let items = labels.chunks(4).map(|chunk| chunk.join(", ")).collect::<Vec<_>>().join("\n               ");
        format!(
            "  Indicators   {} / {} / on demand\n               {items}",
            preview::title(recipe.panel_size.as_str()),
            recipe.panel_position.as_str(),
        )
    };
    format!(
        "\n  Desktop      {} / {}\n  Wallpaper    {}\n  Bar          {bar_summary}\n  Kitty (new)  {kitty}\n  Effects      {effects}\n               Window opacity: {opacity}\n{panel}\n\n  {space}\n  Fullscreen and saved profiles are unchanged.\n",
        preview::title(recipe.mode.as_str()),
        preview::title(recipe.theme.as_str()),
        preview::wallpaper_label(&recipe.wallpaper, false),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::recipe::{BarBackend, Edge};

    fn strip_ansi(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\x1b' && chars.peek() == Some(&'[') {
                chars.next();
                for esc in chars.by_ref() {
                    if esc.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn dashboard_fits_small_terminals_without_color_or_numbered_rows() {
        for columns in [36, 48, 80] {
            let card = home(columns, false, 1, "Saved selection: none", "", "W  Full workspace");
            assert!(card.contains("> Core") && card.contains("Zero") && card.contains("Pulse"), "{card}");
            assert!(card.contains("Customize") && card.contains("Full workspace") && card.contains("Saved"), "{card}");
            assert!(card.contains("T  Toggle widget") && card.contains("F  Fullscreen"), "{card}");
            assert!(card.lines().all(|line| line.chars().count() < columns), "{card}");
            assert!(card.lines().count() < 24 && !card.contains('\x1b'), "{card}");
        }
    }

    #[test]
    fn dashboard_shows_all_three_preset_identities_across_terminal_widths() {
        for columns in [36, 48, 80] {
            for color in [false, true] {
                let card = home(
                    columns,
                    color,
                    2,
                    "Last saved: Core / Abyss",
                    "Bar controller: normal",
                    "W  Full workspace",
                );
                let plain = strip_ansi(&card);
                assert!(!plain.contains('?'), "unexpected non-ASCII fallback in {columns} cols:\n{plain}");
                assert!(plain.contains("Zero") && plain.contains("Core") && plain.contains("> Pulse"), "{plain}");
                assert!(plain.contains("Void") && plain.contains("Hidden bar"), "{plain}");
                assert!(plain.contains("Baseline") && plain.contains("Eww static"), "{plain}");
                assert!(plain.contains("Fluid") && plain.contains("Eww + Pulse glow"), "{plain}");
                if columns >= 48 {
                    assert!(plain.contains("0 animations"), "{plain}");
                    assert!(plain.contains("Eww static bar"), "{plain}");
                } else {
                    assert!(plain.contains("0 anim"), "{plain}");
                }
                for line in plain.lines() {
                    assert!(
                        line.chars().count() < columns,
                        "line overflow at {columns} cols (color={color}): {line:?} (len={})",
                        line.chars().count()
                    );
                    if line.contains("Zero") || line.contains("Core") || line.contains("Pulse") {
                        assert!(!line.contains("..."), "truncated preset line at {columns} cols: {line:?}");
                    }
                }
                assert!(
                    plain.lines().count() < 24,
                    "too many lines at {columns} cols: {}",
                    plain.lines().count()
                );
            }
        }
    }

    #[test]
    fn review_shows_backend_edge_and_pulse_native_animations() {
        let mut pulse = Recipe::daily(Mode::Pulse, None);
        let default_pulse = review(&pulse, "Polybar hides reversibly.");
        assert!(default_pulse.contains("Predator / Eww pill bar (top)"), "{default_pulse}");
        assert!(default_pulse.contains("Picom v12.5 native animations, shadows and fades"), "{default_pulse}");
        assert!(default_pulse.contains("Window opacity: mode default"), "{default_pulse}");

        pulse.edge = Edge::Left;
        pulse.bar_backend = BarBackend::Eww;
        let text = review(&pulse, "Managed Eww bar updates.");
        assert!(text.contains("Predator / Eww pill bar (left)"), "{text}");
        assert!(text.contains("Picom v12.5 native animations, shadows and fades"), "{text}");

        pulse.motion = Motion::Off;
        let static_pulse = review(&pulse, "Managed Eww bar updates.");
        assert!(static_pulse.contains("Shadows, no animations or fades"), "{static_pulse}");
        assert!(!static_pulse.contains("Picom v12.5 native animations"), "{static_pulse}");

        let core = Recipe::daily(Mode::Core, None);
        let text = review(&core, "Polybar hides reversibly.");
        assert!(text.contains("Abyss / Eww pill bar (top)"), "{text}");
        assert!(text.contains("Original compositor effects"), "{text}");

        let hidden = Recipe::daily(Mode::Zero, None);
        let text = review(&hidden, "Polybar hides reversibly, Eww stops (0 MB).");
        assert!(text.contains("Hidden (Polybar hidden, 0 MB Eww)"), "{text}");
        assert!(text.contains("No shadows, fades or animations"), "{text}");
        assert!(text.contains("Window opacity: mode default"), "{text}");
    }
}
