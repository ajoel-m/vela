use super::indicators::Reading;
use super::recipe::{Item, Mode, Motion, Position, Recipe, Size};
use crate::{apps::readable, theme};
use std::fmt::Write;

const EDGE_CLEARANCE: u16 = 68;
const SIDE_MARGIN: u16 = 12;
const PADDING: u16 = 8;
const MODULE_MARGIN: u16 = 4;

pub(crate) struct Layout {
    pub width: u16,
    pub height: u16,
    pub position: Position,
    font: u16,
}

impl Layout {
    // Return outer dimensions so a terminal sketch uses the same proportions.
    pub(crate) fn measure(recipe: &Recipe) -> Option<Self> {
        let items = recipe.panel_items.as_slice();
        if items.is_empty() {
            return None;
        }
        let (font, cell, content_height) = match recipe.panel_size {
            Size::Compact => (11, 8, 22),
            Size::Regular => (13, 9, 26),
            Size::Large => (15, 11, 30),
        };
        let (frame_width, frame_height, _) = frame(recipe.mode);
        let animated = motion(recipe);
        // Conservative monospace advances and the widest counters, including
        // the opt-in ramp. Polybar adds margins on both sides of every module.
        let chars: u16 = items
            .iter()
            .map(|item| match item {
                Item::Time if animated => 8,
                Item::Time => 5,
                Item::Date => 10,
                Item::Cpu if animated => 10,
                Item::Wifi => 10,
                Item::Volume => 9,
                Item::Battery | Item::Cpu | Item::Ram | Item::Brightness => 8,
            })
            .sum();
        let width =
            chars * cell + frame_width + 2 * PADDING + 2 * MODULE_MARGIN * items.len() as u16 + 4;
        Some(Self {
            width: (width + 1) & !1,
            height: content_height + frame_height,
            position: recipe.panel_position,
            font,
        })
    }

    fn offsets(&self) -> (String, String) {
        use Position::*;
        let x = match self.position {
            UpperLeft | LowerLeft => SIDE_MARGIN.to_string(),
            UpperCenter | LowerCenter => format!("50%:-{}", self.width / 2),
            UpperRight | LowerRight => format!("100%:-{}", self.width + SIDE_MARGIN),
        };
        // Keep a top-origin offset for both rows, avoiding any ambiguity about
        // the direction of positive offsets when Polybar's bottom flag is set.
        let y = match self.position {
            UpperLeft | UpperCenter | UpperRight => EDGE_CLEARANCE.to_string(),
            LowerLeft | LowerCenter | LowerRight => {
                format!("100%:-{}", self.height + EDGE_CLEARANCE)
            }
        };
        (x, y)
    }
}

fn frame(mode: Mode) -> (u16, u16, &'static str) {
    match mode {
        Mode::Zero => (
            3,
            0,
            "radius = 0\nborder-left-size = 3\nborder-left-color = @ACCENT@",
        ),
        Mode::Core => (2, 2, "radius = 8\nborder-size = 1\nborder-color = @BORDER@"),
        Mode::Pulse => (4, 4, "radius = 8\nborder-size = 2\nborder-color = @ACCENT@"),
    }
}

fn motion(recipe: &Recipe) -> bool {
    recipe.mode == Mode::Pulse && recipe.motion == Motion::On
}

pub(crate) struct Panel<'a> {
    recipe: &'a Recipe,
    layout: Layout,
    palette: theme::Palette,
}

impl<'a> Panel<'a> {
    pub(crate) fn new(recipe: &'a Recipe) -> Result<Option<Self>, String> {
        recipe.validate()?;
        let Some(layout) = Layout::measure(recipe) else {
            return Ok(None);
        };
        let palette = theme::load(theme::bundled_dir(), recipe.bar_palette.as_str())?;
        Ok(Some(Self {
            recipe,
            layout,
            palette,
        }))
    }

    pub(crate) fn render(&self, sample: impl Fn(Item) -> Option<Reading>) -> String {
        let (x, y) = self.layout.offsets();
        let (_, extra_height, frame) = frame(self.recipe.mode);
        let items = self.recipe.panel_items.as_slice();
        let order = items
            .iter()
            .map(|item| item.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let highlight = readable(&self.palette.background, &self.palette.accent);
        let mut ini = include_str!("../../assets/panel.ini")
            .replace("@WIDTH@", &self.layout.width.to_string())
            .replace("@HEIGHT@", &(self.layout.height - extra_height).to_string())
            .replace("@X@", &x)
            .replace("@Y@", &y)
            .replace("@FRAME@", frame)
            .replace("@BACKGROUND@", &self.palette.background)
            .replace(
                "@FOREGROUND@",
                readable(&self.palette.background, &self.palette.foreground),
            )
            .replace("@BORDER@", &self.palette.border)
            .replace("@ACCENT@", &self.palette.accent)
            .replace("@FONT@", &self.layout.font.to_string())
            .replace("@PADDING@", &PADDING.to_string())
            .replace("@MARGIN@", &MODULE_MARGIN.to_string())
            .replace("@MODULES@", &order);
        let animated = motion(self.recipe);
        for item in items {
            let _ = writeln!(ini, "\n[module/{}]", item.as_str());
            match item {
                Item::Time => {
                    let (interval, format) = if animated {
                        (1, "%H:%M:%S")
                    } else {
                        (15, "%H:%M")
                    };
                    let _ = writeln!(
                        ini,
                        "type = internal/date\ninterval = {interval}\ntime = {format}\nlabel = %time%\nlabel-foreground = {highlight}"
                    );
                }
                Item::Date => ini.push_str(
                    "type = internal/date\ninterval = 60\ndate = %Y-%m-%d\nlabel = %date%\n",
                ),
                Item::Cpu | Item::Ram => resource(&mut ini, *item, animated, highlight),
                Item::Battery | Item::Brightness | Item::Wifi | Item::Volume => {
                    indicator(&mut ini, *item, sample(*item), highlight);
                }
            }
        }
        ini
    }
}

fn indicator(ini: &mut String, item: Item, reading: Option<Reading>, color: &str) {
    let prefix = match item {
        Item::Battery => "BAT",
        Item::Brightness => "BRT",
        Item::Wifi => "Wi-Fi",
        Item::Volume => "VOL",
        _ => unreachable!("only snapshot modules have indicators"),
    };
    let label = match reading {
        Some(Reading::Percent(value)) => format!("{value}%"),
        Some(Reading::Link) => "Link".into(),
        Some(Reading::Down) => "Down".into(),
        Some(Reading::Mute) => "Mute".into(),
        None => "--".into(),
    };
    let _ = writeln!(
        ini,
        "type = custom/text\nformat = <label>\nformat-prefix = \"{prefix} \"\nformat-prefix-foreground = {color}\nlabel = {label}"
    );
}

fn resource(ini: &mut String, item: Item, animated: bool, color: &str) {
    let (module, interval, prefix, label) = match item {
        Item::Cpu => (
            "cpu",
            if animated { 1 } else { 2 },
            "CPU",
            "%percentage%%",
        ),
        Item::Ram => ("memory", 2, "RAM", "%percentage_used%%"),
        _ => unreachable!("called only for resource modules"),
    };
    let _ = writeln!(
        ini,
        "type = internal/{module}\ninterval = {interval}\nformat-prefix = \"{prefix} \"\nformat-prefix-foreground = {color}\nlabel = {label}"
    );
    if item == Item::Cpu && animated {
        ini.push_str("format = <label> <ramp-load>\n");
        for (step, glyph) in "▁▂▃▄▅▆▇█".chars().enumerate() {
            let _ = writeln!(ini, "ramp-load-{step} = {glyph}");
        }
        let _ = writeln!(ini, "ramp-load-foreground = {color}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn only_selected_snapshot_modules_are_queried_and_can_render_unavailable() {
        let mut recipe = Recipe::preset(Mode::Core, None);
        let calls = Cell::new(0);
        let ini = Panel::new(&recipe).unwrap().unwrap().render(|item| {
            calls.set(calls.get() + 1);
            assert_eq!(item, Item::Battery);
            None
        });
        assert_eq!(calls.get(), 1);
        assert!(ini.contains("label = --\n"));
        let ini = Panel::new(&recipe).unwrap().unwrap().render(|item| {
            assert_eq!(item, Item::Battery);
            Some(Reading::Percent(100))
        });
        assert!(ini.contains("label = 100%\n"));

        recipe.panel_items = "date,ram".parse().unwrap();
        let ini = Panel::new(&recipe)
            .unwrap()
            .unwrap()
            .render(|_| panic!("unused battery must not be read"));
        assert!(!ini.contains("[module/battery]"));
        assert!(!ini.contains("[module/time]"));
        assert!(!ini.contains("[module/cpu]"));

        recipe.panel_items = "off".parse().unwrap();
        assert!(Panel::new(&recipe).unwrap().is_none());
        assert!(Layout::measure(&recipe).is_none());
    }

    #[test]
    fn all_six_anchors_clear_either_edge_and_fit_widest_labels() {
        let mut recipe = Recipe::preset(Mode::Pulse, None);
        recipe.motion = Motion::On;
        for (size, cell) in [(Size::Compact, 8), (Size::Regular, 9), (Size::Large, 11)] {
            recipe.panel_size = size;
            for (position, lower, alignment) in [
                (Position::UpperLeft, false, 0),
                (Position::UpperCenter, false, 1),
                (Position::UpperRight, false, 2),
                (Position::LowerLeft, true, 0),
                (Position::LowerCenter, true, 1),
                (Position::LowerRight, true, 2),
            ] {
                recipe.panel_position = position;
                let layout = Layout::measure(&recipe).unwrap();
                assert!(layout.width >= cell * 44 + 2 * 8 + 5 * 2 * 4 + 4);
                let (x, y) = layout.offsets();
                let expected_x = match alignment {
                    0 => "12".into(),
                    1 => format!("50%:-{}", layout.width / 2),
                    _ => format!("100%:-{}", layout.width + 12),
                };
                let expected_y = if lower {
                    format!("100%:-{}", layout.height + 68)
                } else {
                    "68".into()
                };
                assert_eq!((x, y), (expected_x, expected_y));
            }
        }
    }

    #[test]
    fn motion_is_never_inferred_from_pulse_or_emitted_for_missing_modules() {
        let mut recipe = Recipe::preset(Mode::Pulse, None);
        recipe.panel_items = "time,cpu".parse().unwrap();
        let config = |recipe: &Recipe| Panel::new(recipe).unwrap().unwrap().render(|_| None);
        assert!(!config(&recipe).contains("ramp-load"));
        recipe.motion = Motion::On;
        assert!(config(&recipe).contains("ramp-load"));
        recipe.panel_items = "ram,date".parse().unwrap();
        let ini = config(&recipe);
        assert!(!ini.contains("ramp-load") && !ini.contains("%S"));
        recipe.mode = Mode::Core;
        assert!(Panel::new(&recipe).is_err());
    }
}
