use super::art::Wallpaper;
use std::str::FromStr;

const HEADER_V1: &str = "VELA PROFILE 1\n";
const HEADER_V2: &str = "VELA PROFILE 2\n";

// Keep each allowlist and its on-disk spelling in one place.
macro_rules! choices {
    ($type:ident, $field:literal, $($variant:ident => $value:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub(crate) enum $type {
            $($variant),+
        }

        impl $type {
            pub(crate) fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $value),+
                }
            }
        }

        impl FromStr for $type {
            type Err = String;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value {
                    $($value => Ok(Self::$variant),)+
                    _ => Err(concat!("invalid ", $field, "; expected ", $($value, " ",)+)
                        .trim_end()
                        .into()),
                }
            }
        }
    };
}

choices!(Mode, "mode", Zero => "zero", Core => "core", Pulse => "pulse");
choices!(Theme, "bundled theme",
    Abyss => "abyss",
    Forest => "forest",
    Glacier => "glacier",
    Lunar => "lunar",
    Nocturne => "nocturne",
    Nova => "nova",
    Predator => "predator",
    Silence => "silence",
    Trench => "trench",
);
choices!(Edge, "bar edge",
    Original => "original",
    Top => "top",
    Bottom => "bottom",
    Left => "left",
    Right => "right",
    Hidden => "hidden",
);
choices!(BarBackend, "bar backend",
    Auto => "auto",
    Polybar => "polybar",
    Eww => "eww",
);

impl Default for BarBackend {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResolvedBackend {
    Polybar,
    Eww,
    None,
}
choices!(Opacity, "opacity",
    Original => "original", Opaque => "opaque", Percent90 => "90", Percent80 => "80",
);
choices!(Motion, "motion", Off => "off", On => "on");
choices!(Item, "panel item",
    Time => "time", Date => "date", Battery => "battery", Cpu => "cpu", Ram => "ram",
    Brightness => "brightness", Wifi => "wifi", Volume => "volume",
);
choices!(Size, "panel size", Compact => "compact", Regular => "regular", Large => "large");
choices!(Position, "panel position",
    UpperLeft => "upper-left",
    UpperCenter => "upper-center",
    UpperRight => "upper-right",
    LowerLeft => "lower-left",
    LowerCenter => "lower-center",
    LowerRight => "lower-right",
);

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct PanelItems(Vec<Item>);

impl FromStr for PanelItems {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let mut items = Vec::new();
        if value != "off" {
            for token in value.split(',') {
                let item = token.parse()?;
                if items.contains(&item) {
                    return Err("duplicate panel item".into());
                }
                items.push(item);
            }
        }
        Ok(Self(items))
    }
}

impl PanelItems {
    pub(super) fn essentials() -> Self {
        use Item::*;
        Self(vec![Time, Battery, Cpu, Ram, Brightness, Wifi, Volume])
    }

    pub(crate) fn as_slice(&self) -> &[Item] {
        &self.0
    }

    pub(super) fn toggle(&mut self, item: Item) {
        if let Some(index) = self.0.iter().position(|current| *current == item) {
            self.0.remove(index);
        } else {
            self.0.push(item);
        }
    }

    pub(super) fn move_item(&mut self, index: usize, earlier: bool) {
        if let Some(other) = index.checked_add_signed(if earlier { -1 } else { 1 }) {
            if index < self.0.len() && other < self.0.len() {
                self.0.swap(index, other);
            }
        }
    }

    fn encode(&self) -> String {
        if self.as_slice().is_empty() {
            return "off".into();
        }
        self.as_slice()
            .iter()
            .map(|item| item.as_str())
            .collect::<Vec<_>>()
            .join(",")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Recipe {
    pub mode: Mode,
    pub theme: Theme,
    pub wallpaper: Wallpaper,
    pub bar_palette: Theme,
    pub edge: Edge,
    pub bar_backend: BarBackend,
    pub opacity: Opacity,
    pub motion: Motion,
    pub panel_items: PanelItems,
    pub panel_size: Size,
    pub panel_position: Position,
}

impl Recipe {
    pub(crate) fn daily(mode: Mode, theme: Option<Theme>) -> Self {
        let default_theme = match mode {
            Mode::Zero => Theme::Silence,
            Mode::Core => Theme::Abyss,
            Mode::Pulse => Theme::Predator,
        };
        let theme = theme.unwrap_or(default_theme);
        let (edge, bar_backend, opacity, motion, panel_size, panel_position) = match mode {
            Mode::Zero => (
                Edge::Hidden,
                BarBackend::Auto,
                Opacity::Original,
                Motion::Off,
                Size::Compact,
                Position::UpperCenter,
            ),
            Mode::Core => (
                Edge::Top,
                BarBackend::Eww,
                Opacity::Original,
                Motion::Off,
                Size::Regular,
                Position::UpperRight,
            ),
            Mode::Pulse => (
                Edge::Top,
                BarBackend::Eww,
                Opacity::Original,
                Motion::On,
                Size::Regular,
                Position::UpperRight,
            ),
        };
        Self {
            mode,
            theme,
            wallpaper: Wallpaper::Bundled(theme),
            bar_palette: theme,
            edge,
            bar_backend,
            opacity,
            motion,
            panel_items: PanelItems::essentials(),
            panel_size,
            panel_position,
        }
    }

    pub(crate) fn preset(mode: Mode, theme: Option<Theme>) -> Self {
        use Item::{Battery, Cpu, Date, Ram, Time};
        let (default, size, items): (_, _, &[Item]) = match mode {
            Mode::Zero => (Theme::Silence, Size::Compact, &[Time]),
            Mode::Core => (Theme::Abyss, Size::Regular, &[Date, Time, Battery]),
            Mode::Pulse => (
                Theme::Predator,
                Size::Large,
                &[Date, Time, Battery, Cpu, Ram],
            ),
        };
        let theme = theme.unwrap_or(default);
        Self {
            mode,
            theme,
            wallpaper: Wallpaper::Bundled(theme),
            bar_palette: theme,
            edge: Edge::Original,
            bar_backend: BarBackend::Auto,
            opacity: Opacity::Original,
            motion: Motion::Off,
            panel_items: PanelItems(items.to_vec()),
            panel_size: size,
            panel_position: Position::UpperCenter,
        }
    }

    pub(crate) fn resolved_backend(&self) -> ResolvedBackend {
        match self.edge {
            Edge::Hidden => ResolvedBackend::None,
            Edge::Left | Edge::Right => ResolvedBackend::Eww,
            Edge::Original | Edge::Top | Edge::Bottom => match self.bar_backend {
                BarBackend::Auto | BarBackend::Polybar => ResolvedBackend::Polybar,
                BarBackend::Eww => ResolvedBackend::Eww,
            },
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.motion == Motion::On && self.mode != Mode::Pulse {
            return Err("motion is only available in Pulse".into());
        }
        if self.bar_backend == BarBackend::Polybar && matches!(self.edge, Edge::Left | Edge::Right) {
            return Err("Polybar only supports top or bottom bars; use eww or auto for vertical edges".into());
        }
        Ok(())
    }

    pub(crate) fn encode(&self) -> String {
        format!(
            "{HEADER_V2}mode={}\ntheme={}\nwallpaper={}\nbar_palette={}\nbar_edge={}\nbar_backend={}\nopacity={}\nmotion={}\npanel_items={}\npanel_size={}\npanel_position={}\n",
            self.mode.as_str(),
            self.theme.as_str(),
            self.wallpaper.token(),
            self.bar_palette.as_str(),
            self.edge.as_str(),
            self.bar_backend.as_str(),
            self.opacity.as_str(),
            self.motion.as_str(),
            self.panel_items.encode(),
            self.panel_size.as_str(),
            self.panel_position.as_str(),
        )
    }

    pub(crate) fn decode(text: &str) -> Result<Self, String> {
        let (version, body) = if let Some(rest) = text.strip_prefix(HEADER_V2) {
            (2u8, rest)
        } else if let Some(rest) = text.strip_prefix(HEADER_V1) {
            (1u8, rest)
        } else {
            return Err("invalid or unsupported profile format".into());
        };
        let mut lines = body
            .strip_suffix('\n')
            .ok_or("invalid or unsupported profile format")?
            .split('\n');
        let mut field = |key| {
            lines
                .next()
                .and_then(|line| line.split_once('='))
                .filter(|(actual, _)| *actual == key)
                .map(|(_, value)| value)
                .ok_or_else(|| format!("expected profile field {key}"))
        };
        let mode = field("mode")?.parse()?;
        let theme = field("theme")?.parse()?;
        let wallpaper = field("wallpaper")?.parse()?;
        let bar_palette = field("bar_palette")?.parse()?;
        let edge = field("bar_edge")?.parse()?;
        let bar_backend = if version == 2 {
            field("bar_backend")?.parse()?
        } else {
            BarBackend::Auto
        };
        let recipe = Self {
            mode,
            theme,
            wallpaper,
            bar_palette,
            edge,
            bar_backend,
            opacity: field("opacity")?.parse()?,
            motion: field("motion")?.parse()?,
            panel_items: field("panel_items")?.parse()?,
            panel_size: field("panel_size")?.parse()?,
            panel_position: field("panel_position")?.parse()?,
        };
        if lines.next().is_some() {
            return Err("unexpected data after profile fields".into());
        }
        recipe.validate()?;
        Ok(recipe)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_independent_choices_round_trip() {
        for (mode, theme, items) in [
            (Mode::Zero, Theme::Silence, "time"),
            (Mode::Core, Theme::Abyss, "date,time,battery"),
            (Mode::Pulse, Theme::Predator, "date,time,battery,cpu,ram"),
        ] {
            let recipe = Recipe::preset(mode, None);
            assert_eq!(
                (recipe.theme, &recipe.wallpaper, recipe.bar_palette),
                (theme, &Wallpaper::Bundled(theme), theme)
            );
            assert_eq!(recipe.panel_items.encode(), items);
            assert_eq!(Recipe::decode(&recipe.encode()).unwrap(), recipe);
        }

        let mut recipe = Recipe::preset(Mode::Pulse, Some(Theme::Abyss));
        recipe.wallpaper = Wallpaper::Bundled(Theme::Predator);
        recipe.bar_palette = Theme::Silence;
        recipe.edge = Edge::Bottom;
        recipe.opacity = Opacity::Percent80;
        recipe.motion = Motion::On;
        recipe.panel_items = "ram,time,cpu".parse().unwrap();
        recipe.panel_size = Size::Compact;
        recipe.panel_position = Position::LowerRight;
        let encoded = recipe.encode();
        assert!(encoded.contains("panel_items=ram,time,cpu\n"));
        assert_eq!(Recipe::decode(&encoded).unwrap(), recipe);

        recipe.panel_items = "off".parse().unwrap();
        assert_eq!(Recipe::decode(&recipe.encode()).unwrap(), recipe);
    }

    #[test]
    fn rejects_noncanonical_or_nonallowlisted_data() {
        let good = Recipe::preset(Mode::Core, None).encode();
        for bad in [
            good.replace("motion=off", "motion=on"),
            good.replace("motion=off", "motion=true"),
            good.replace("opacity=original", "opacity=1e0"),
            good.replace("wallpaper=abyss", "wallpaper=../abyss.png"),
            good.replace("bar_palette=abyss", "bar_palette=/tmp/colors"),
            good.replace("panel_items=date,time,battery", "panel_items=time,time"),
            good.replace("panel_items=date,time,battery", "panel_items="),
            good.replace("panel_items=date,time,battery", "panel_items=time,exec"),
            good.replace("theme=abyss", "mode=core"),
            good.replace("mode=core\ntheme=abyss", "theme=abyss\nmode=core"),
            good.replace('\n', "\r\n"),
            format!("{good}command=id\n"),
            good.trim_end().into(),
        ] {
            assert!(Recipe::decode(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn v2_edges_bar_backend_roundtrip_and_v1_backward_decoding() {
        let v1 = concat!(
            "VELA PROFILE 1\n",
            "mode=core\n",
            "theme=abyss\n",
            "wallpaper=abyss\n",
            "bar_palette=abyss\n",
            "bar_edge=bottom\n",
            "opacity=original\n",
            "motion=off\n",
            "panel_items=date,time,battery\n",
            "panel_size=regular\n",
            "panel_position=upper-center\n",
        );
        let decoded_v1 = Recipe::decode(v1).unwrap();
        assert_eq!(decoded_v1.edge, Edge::Bottom);
        assert_eq!(decoded_v1.bar_backend, BarBackend::Auto);
        assert_eq!(decoded_v1.resolved_backend(), ResolvedBackend::Polybar);

        let reencoded = decoded_v1.encode();
        assert!(reencoded.starts_with("VELA PROFILE 2\n"));
        assert!(reencoded.contains("bar_backend=auto\n"));
        assert_eq!(Recipe::decode(&reencoded).unwrap(), decoded_v1);

        for (edge, backend, expected) in [
            (Edge::Original, BarBackend::Auto, ResolvedBackend::Polybar),
            (Edge::Top, BarBackend::Polybar, ResolvedBackend::Polybar),
            (Edge::Bottom, BarBackend::Eww, ResolvedBackend::Eww),
            (Edge::Left, BarBackend::Auto, ResolvedBackend::Eww),
            (Edge::Right, BarBackend::Eww, ResolvedBackend::Eww),
            (Edge::Hidden, BarBackend::Auto, ResolvedBackend::None),
            (Edge::Hidden, BarBackend::Polybar, ResolvedBackend::None),
            (Edge::Hidden, BarBackend::Eww, ResolvedBackend::None),
        ] {
            let mut recipe = Recipe::preset(Mode::Core, None);
            recipe.edge = edge;
            recipe.bar_backend = backend;
            recipe.validate().unwrap();
            assert_eq!(recipe.resolved_backend(), expected);
            assert_eq!(Recipe::decode(&recipe.encode()).unwrap(), recipe);
        }

        for edge in [Edge::Left, Edge::Right] {
            let mut invalid = Recipe::preset(Mode::Core, None);
            invalid.edge = edge;
            invalid.bar_backend = BarBackend::Polybar;
            let err = invalid.validate().unwrap_err();
            assert!(err.contains("Polybar") && err.contains("top") && err.contains("bottom"), "{err}");
            assert!(Recipe::decode(&invalid.encode()).is_err());
        }
    }

    #[test]
    fn daily_presets_provide_distinct_out_of_the_box_profiles() {
        let zero = Recipe::daily(Mode::Zero, None);
        assert_eq!(zero.theme, Theme::Silence);
        assert_eq!(zero.bar_palette, Theme::Silence);
        assert_eq!(zero.edge, Edge::Hidden);
        assert_eq!(zero.bar_backend, BarBackend::Auto);
        assert_eq!(zero.resolved_backend(), ResolvedBackend::None);
        assert_eq!(zero.opacity, Opacity::Original);
        assert_eq!(zero.motion, Motion::Off);
        assert_eq!(zero.panel_size, Size::Compact);
        assert_eq!(zero.panel_position, Position::UpperCenter);
        zero.validate().unwrap();

        let core = Recipe::daily(Mode::Core, None);
        assert_eq!(core.theme, Theme::Abyss);
        assert_eq!(core.bar_palette, Theme::Abyss);
        assert_eq!(core.edge, Edge::Top);
        assert_eq!(core.bar_backend, BarBackend::Eww);
        assert_eq!(core.resolved_backend(), ResolvedBackend::Eww);
        assert_eq!(core.opacity, Opacity::Original);
        assert_eq!(core.motion, Motion::Off);
        assert_eq!(core.panel_size, Size::Regular);
        assert_eq!(core.panel_position, Position::UpperRight);
        core.validate().unwrap();

        let pulse = Recipe::daily(Mode::Pulse, None);
        assert_eq!(pulse.theme, Theme::Predator);
        assert_eq!(pulse.bar_palette, Theme::Predator);
        assert_eq!(pulse.edge, Edge::Top);
        assert_eq!(pulse.bar_backend, BarBackend::Eww);
        assert_eq!(pulse.resolved_backend(), ResolvedBackend::Eww);
        assert_eq!(pulse.opacity, Opacity::Original);
        assert_eq!(pulse.motion, Motion::On);
        assert_eq!(pulse.panel_size, Size::Regular);
        assert_eq!(pulse.panel_position, Position::UpperRight);
        pulse.validate().unwrap();

        for recipe in [zero, core, pulse] {
            assert_eq!(Recipe::decode(&recipe.encode()).unwrap(), recipe);
        }
    }
}
