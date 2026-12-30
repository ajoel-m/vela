use super::art::{PendingImport, Wallpaper};
use super::catalog::{Catalog, Snapshot};
use super::menu::{result, rows};
use super::preview;
use super::recipe::{BarBackend, Edge, Item, Mode, Motion, Opacity, PanelItems, Position, Recipe, Size, Theme};
use super::terminal::{safe, Terminal};
use std::io;
use std::path::Path;

const THEMES: [(Theme, &str); 9] = [
    (Theme::Abyss, "Abyss"),
    (Theme::Predator, "Predator"),
    (Theme::Silence, "Silence"),
    (Theme::Forest, "Forest"),
    (Theme::Glacier, "Glacier"),
    (Theme::Nova, "Nova"),
    (Theme::Trench, "Trench"),
    (Theme::Nocturne, "Nocturne"),
    (Theme::Lunar, "Lunar"),
];

pub(super) struct Draft {
    recipe: Recipe,
    baseline: Recipe,
    saved: Option<Snapshot>,
    pending: Option<PendingImport>,
    parked_items: PanelItems,
}

impl Draft {
    pub fn preset(mode: Mode) -> Self {
        Self::from_recipe(Recipe::preset(mode, None))
    }

    pub fn from_recipe(recipe: Recipe) -> Self {
        Self::new(recipe, None)
    }

    pub fn saved(saved: Snapshot) -> Self {
        Self::new(saved.recipe.clone(), Some(saved))
    }

    fn new(recipe: Recipe, saved: Option<Snapshot>) -> Self {
        Self {
            baseline: recipe.clone(),
            recipe,
            saved,
            pending: None,
            parked_items: PanelItems::default(),
        }
    }

    fn dirty(&self) -> bool {
        self.pending.is_some() || self.recipe != self.baseline
    }

    pub fn edit(
        &mut self,
        ui: &mut Terminal,
        catalog: &Catalog<'_>,
        state: &Path,
        home: &Path,
    ) -> io::Result<()> {
        let mut cursor = 0;
        let mut notice = String::new();
        while !ui.closed {
            let title = self.saved.as_ref().map_or_else(
                || format!("{} preset / new draft", preview::title(self.baseline.mode.as_str())),
                |saved| format!("Profile / {}", saved.name()),
            );
            let details = preview::summary(&self.recipe, self.pending.is_some(), ui.color);
            let options = rows(&[
                "Apply this recipe...",
                "Check readiness (read only)",
                "Appearance / mode, colors, edge and effects",
                "Wallpaper / choose or import",
                "Widgets / edit on-demand panel",
                "Preview and compare",
                "Save without applying",
                "Save a copy...",
                "Back",
            ]);
            let choice = ui.choose(&title, &details, &options, &mut cursor, &notice)?;
            notice.clear();
            match choice {
                Some(0) => {
                    if self.pending.is_some() {
                        notice = "Save the pending wallpaper first. Nothing applied.".into();
                        continue;
                    }
                    let details = format!("{details}\n  This changes the desktop, not the saved profile.\n  Bar backend and monitor padding update on apply. Full workspace,\n  manual bar visibility, and fullscreen are left alone.");
                    let word = ui.prompt("Apply this recipe", &details, "Type apply to confirm, or Esc to go back.", true)?;
                    if word.as_deref() == Some("apply") && !ui.closed {
                        result(ui, "Applying recipe", || crate::switch::apply_recipe(state, &self.recipe))?;
                    } else {
                        notice = "Nothing applied.".into();
                    }
                }
                Some(1) => {
                    if self.pending.is_some() {
                        notice = "The image is validated. Save it before checking its managed reference.".into();
                    } else {
                        result(ui, "Readiness check", || crate::switch::check_recipe(state, &self.recipe))?;
                    }
                }
                Some(2) => self.appearance(ui)?,
                Some(3) => self.wallpaper(ui, home, &mut notice)?,
                Some(4) => self.widgets(ui)?,
                Some(5) => self.review(ui, home)?,
                Some(6 | 7) => self.save(ui, catalog, home, choice == Some(7), &mut notice)?,
                _ => {
                    if ui.closed || !self.dirty() {
                        break;
                    }
                    let mut keep = 0;
                    let discarding = ui.choose(
                        "Discard changes?",
                        "  Your unsaved edits and wallpaper preview will be lost.",
                        &rows(&["Keep editing", "Discard changes"]),
                        &mut keep,
                        "",
                    )?;
                    if discarding == Some(1) {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn save(
        &mut self,
        ui: &mut Terminal,
        catalog: &Catalog<'_>,
        home: &Path,
        copy: bool,
        notice: &mut String,
    ) -> io::Result<()> {
        let expected = self.saved.as_ref().filter(|_| !copy);
        let name = if let Some(expected) = expected {
            expected.name().to_owned()
        } else {
            let Some(name) = ui.prompt(
                "Save without applying",
                "  Use lowercase letters, digits, and hyphens. Start with a letter.",
                "Profile name (Esc cancels):",
                false,
            )? else { return Ok(()) };
            name
        };
        let saved = catalog.save_with(&name, expected, || {
            let mut recipe = self.recipe.clone();
            if let Some(import) = self.pending.as_ref() {
                recipe.wallpaper = import.commit(home)?;
            }
            Ok(recipe)
        });
        match saved {
            Ok(saved) => {
                self.recipe = saved.recipe.clone();
                self.baseline = saved.recipe.clone();
                self.saved = Some(saved);
                self.pending = None;
                *notice = format!("Saved without applying: {name}.");
            }
            Err(error) => *notice = error,
        }
        Ok(())
    }

    fn appearance(&mut self, ui: &mut Terminal) -> io::Result<()> {
        let mut cursor = 0;
        let mut notice = "";
        while !ui.closed {
            let options = rows(&[
                "Performance mode",
                "Desktop theme",
                "Regular bar palette",
                "Regular bar edge",
                "Bar backend",
                "Window opacity rule",
                "Pulse motion",
                "Back",
            ]);
            let details = preview::summary(&self.recipe, self.pending.is_some(), ui.color);
            let choice = ui.choose("Appearance", &details, &options, &mut cursor, notice)?;
            notice = "";
            match choice {
                Some(0) => {
                    if let Some(mode) = pick(ui, "Performance mode", self.recipe.mode, &[
                        (Mode::Zero, "Zero / compact tiling and lighter bar workload"),
                        (Mode::Core, "Core / original geometry and effects"),
                        (Mode::Pulse, "Pulse / wider gaps, shadows and optional motion"),
                    ])? {
                        self.recipe.mode = mode;
                        if mode != Mode::Pulse {
                            self.recipe.motion = Motion::Off;
                        }
                    }
                }
                Some(1) => set(ui, "Desktop theme", &mut self.recipe.theme, &THEMES)?,
                Some(2) => set(ui, "Bar palette", &mut self.recipe.bar_palette, &THEMES)?,
                Some(3) => {
                    if let Some(edge) = pick(ui, "Regular bar edge", self.recipe.edge, &[
                        (Edge::Original, "Original / first saved placement"),
                        (Edge::Top, "Top / horizontal top bar"),
                        (Edge::Bottom, "Bottom / horizontal bottom bar"),
                        (Edge::Left, "Left / vertical dock (Eww)"),
                        (Edge::Right, "Right / vertical dock (Eww)"),
                        (Edge::Hidden, "Hidden / no bar, zero padding"),
                    ])? {
                        self.recipe.edge = edge;
                        if self.recipe.bar_backend == BarBackend::Polybar
                            && matches!(edge, Edge::Left | Edge::Right)
                        {
                            self.recipe.bar_backend = BarBackend::Auto;
                            notice = "Switched bar backend to Auto (Eww) for vertical edge.";
                        }
                    }
                }
                Some(4) => {
                    if let Some(backend) = pick(ui, "Bar backend", self.recipe.bar_backend, &[
                        (BarBackend::Auto, "Auto / Polybar on Top/Bottom, Eww on Left/Right"),
                        (BarBackend::Polybar, "Polybar / horizontal Top or Bottom bars"),
                        (BarBackend::Eww, "Eww / single-process GTK3 bar on any edge"),
                    ])? {
                        if backend == BarBackend::Polybar
                            && matches!(self.recipe.edge, Edge::Left | Edge::Right)
                        {
                            notice = "Polybar only supports Top or Bottom; kept current backend.";
                        } else {
                            self.recipe.bar_backend = backend;
                        }
                    }
                }
                Some(5) => set(ui, "Opacity / supported non-Rofi rule", &mut self.recipe.opacity, &[
                    (Opacity::Original, "Original / mode defaults"),
                    (Opacity::Opaque, "Opaque / 100% for this rule"),
                    (Opacity::Percent90, "90%"),
                    (Opacity::Percent80, "80%"),
                ])?,
                Some(6) if self.recipe.mode == Mode::Pulse => set(ui, "Pulse motion", &mut self.recipe.motion, &[
                    (Motion::Off, "Off / no native animations or fades"),
                    (Motion::On, "On / Native animations, fades, and ticking seconds"),
                ])?,
                Some(6) => notice = "Motion is only available in Pulse.",
                _ => break,
            }
        }
        Ok(())
    }

    fn wallpaper(&mut self, ui: &mut Terminal, home: &Path, notice: &mut String) -> io::Result<()> {
        let options = rows(&[
            "Abyss",
            "Predator",
            "Silence",
            "Forest",
            "Glacier",
            "Nova",
            "Trench",
            "Nocturne",
            "Lunar",
            "Import a local file...",
            "Use an imported asset ID...",
            "Back",
        ]);
        let mut current = format!(
            "  Current: {}",
            preview::wallpaper_label(&self.recipe.wallpaper, self.pending.is_some())
        );
        if self.pending.is_none() && matches!(self.recipe.wallpaper, Wallpaper::Local(_)) {
            current.push_str(&format!("\n  {}", self.recipe.wallpaper.token()));
        }
        let mut cursor = THEMES.iter().position(|(theme, _)| self.pending.is_none() && self.recipe.wallpaper == Wallpaper::Bundled(*theme)).unwrap_or(0);
        let choice = ui.choose("Wallpaper", &current, &options, &mut cursor, "")?;
        let candidate: Result<Art, String> = match choice {
            Some(i @ 0..=8) => Ok(Art::Known(Wallpaper::Bundled(THEMES[i].0))),
            Some(9) => {
                let Some(path) = ui.prompt(
                    "Import wallpaper",
                    "  Preview a static PNG or JPEG. The original is never edited.",
                    "Absolute path (spaces work; Esc cancels):",
                    false,
                )? else { return Ok(()) };
                PendingImport::load(Path::new(&path)).map(Art::Pending)
            }
            Some(10) => {
                let Some(id) = ui.prompt(
                    "Reuse wallpaper",
                    "  Paste the local-... ID shown on a profile's Wallpaper screen.",
                    "Managed wallpaper ID:",
                    false,
                )? else { return Ok(()) };
                id.parse::<Wallpaper>().map(Art::Known)
            }
            _ => return Ok(()),
        };
        let candidate = match candidate {
            Ok(candidate) => candidate,
            Err(error) => { *notice = error; return Ok(()); }
        };
        let view = match &candidate {
            Art::Known(wallpaper) => preview::thumbnail(wallpaper, None, home, ui.color),
            Art::Pending(import) => Ok(import.thumbnail().render(ui.color)),
        };
        let view = match view {
            Ok(view) => view,
            Err(error) => { *notice = error; return Ok(()); }
        };
        let options = rows(&["Use this wallpaper in the draft", "Back"]);
        if ui.choose("Wallpaper preview / not applied", &view, &options, &mut 0, "")? == Some(0) {
            match candidate {
                Art::Known(wallpaper) => {
                    self.recipe.wallpaper = wallpaper;
                    self.pending = None;
                }
                Art::Pending(import) => self.pending = Some(import),
            }
            *notice = "Wallpaper selected for the draft only.".into();
        }
        Ok(())
    }

    fn widgets(&mut self, ui: &mut Terminal) -> io::Result<()> {
        const ITEMS: [Item; 5] = [Item::Time, Item::Date, Item::Battery, Item::Cpu, Item::Ram];
        let mut cursor = 0;
        while !ui.closed {
            let active = !self.recipe.panel_items.as_slice().is_empty();
            let mut options = vec![format!("Visibility: {} (toggle)", if active { "On" } else { "Off" })];
            options.extend(ITEMS.map(|item| self.widget_row(item)));
            options.extend(rows(&["Reorder shown widgets", "Panel size", "Panel anchor", "Show on screen for 3 seconds...", "More indicators and presets", "Back"]));
            let details = preview::panel(&self.recipe);
            match ui.choose("Widgets / on demand", &details, &options, &mut cursor, "")? {
                Some(0) if active => {
                    self.parked_items = std::mem::take(&mut self.recipe.panel_items);
                }
                Some(0) => {
                    self.recipe.panel_items = if self.parked_items.as_slice().is_empty() {
                        Recipe::preset(self.recipe.mode, None).panel_items
                    } else {
                        self.parked_items.clone()
                    };
                }
                Some(i @ 1..=5) => self.recipe.panel_items.toggle(ITEMS[i - 1]),
                Some(6) => self.reorder(ui)?,
                Some(7) => set(ui, "Panel size", &mut self.recipe.panel_size, &[
                    (Size::Compact, "Compact"),
                    (Size::Regular, "Regular"),
                    (Size::Large, "Large"),
                ])?,
                Some(8) => set(ui, "Panel anchor", &mut self.recipe.panel_position, &[
                    (Position::UpperLeft, "Upper left"),
                    (Position::UpperCenter, "Upper center"),
                    (Position::UpperRight, "Upper right"),
                    (Position::LowerLeft, "Lower left"),
                    (Position::LowerCenter, "Lower center"),
                    (Position::LowerRight, "Lower right"),
                ])?,
                Some(9) => {
                    result(ui, "Temporary panel / fullscreen protection stays active", || {
                        crate::bar::recipe_widgets(&self.recipe, 3, false)
                    })?;
                    cursor = 0;
                }
                Some(10) => self.more_indicators(ui)?,
                _ => break,
            }
        }
        Ok(())
    }

    fn widget_row(&self, item: Item) -> String {
        let position = self.recipe.panel_items.as_slice().iter().position(|value| *value == item);
        let label = position.map_or_else(|| "not shown".into(), |index| format!("#{}", index + 1));
        format!("{} / {label}", preview::item(item))
    }

    fn more_indicators(&mut self, ui: &mut Terminal) -> io::Result<()> {
        const ITEMS: [Item; 3] = [Item::Brightness, Item::Wifi, Item::Volume];
        let mut cursor = 0;
        while !ui.closed {
            let mut options = ITEMS.map(|item| self.widget_row(item)).to_vec();
            options.extend(rows(&["Essentials / seven indicators", "Back"]));
            let details = preview::panel(&self.recipe);
            match ui.choose("More panel indicators", &details, &options, &mut cursor, "")? {
                Some(index @ 0..=2) => self.recipe.panel_items.toggle(ITEMS[index]),
                Some(3) => self.recipe.panel_items = PanelItems::essentials(),
                _ => break,
            }
        }
        Ok(())
    }

    fn reorder(&mut self, ui: &mut Terminal) -> io::Result<()> {
        let mut options: Vec<_> = self.recipe.panel_items.as_slice().iter()
            .map(|item| preview::item(*item).into()).collect();
        options.push("Back".into());
        let Some(index) = ui.choose("Choose widget to move", "", &options, &mut 0, "")? else {
            return Ok(());
        };
        if index + 1 == options.len() {
            return Ok(());
        }
        let options = rows(&["Move earlier", "Move later", "Back"]);
        if let Some(direction @ 0..=1) = ui.choose("Move widget", "", &options, &mut 0, "")? {
            self.recipe.panel_items.move_item(index, direction == 0);
        }
        Ok(())
    }

    fn review(&self, ui: &mut Terminal, home: &Path) -> io::Result<()> {
        let pending = self.pending.as_ref();
        let summary = preview::summary(&self.recipe, pending.is_some(), ui.color);
        let panel = preview::panel(&self.recipe);
        let changes = preview::compare(&self.recipe, &self.baseline, pending.is_some());
        let history = match crate::native::last_committed_recipe() {
            Ok(Some(recipe)) if &recipe == &self.recipe && pending.is_none() => "Matches the last committed recipe (not a live check).",
            Ok(Some(_)) => "Differs from the last committed recipe (not a live check).",
            Ok(None) => "No committed recipe recorded. Current desktop appearance is unknown.",
            Err(_) => "The last committed recipe could not be verified.",
        };
        let art = preview::thumbnail(&self.recipe.wallpaper, pending, home, ui.color)
            .unwrap_or_else(|e| format!("  Wallpaper preview unavailable: {}\n", safe(&e, 95)));
        ui.frame(
            "Recipe preview / compared with saved or preset",
            &format!("{summary}\n{panel}\n{changes}\n  {history}\n{art}"),
        )?;
        ui.pause()
    }
}

enum Art {
    Known(Wallpaper),
    Pending(PendingImport),
}

fn pick<T: Copy + PartialEq>(
    ui: &mut Terminal,
    title: &str,
    current: T,
    values: &[(T, &str)],
) -> io::Result<Option<T>> {
    let mut options = values.iter().map(|(_, label)| (*label).into()).collect::<Vec<_>>();
    options.push("Back".into());
    let mut cursor = values.iter().position(|(value, _)| *value == current).unwrap_or(0);
    let selected = ui.choose(title, "", &options, &mut cursor, "")?;
    Ok(selected.and_then(|i| values.get(i).map(|(value, _)| *value)))
}

fn set<T: Copy + PartialEq>(
    ui: &mut Terminal,
    title: &str,
    current: &mut T,
    values: &[(T, &str)],
) -> io::Result<()> {
    if let Some(value) = pick(ui, title, *current, values)? {
        *current = value;
    }
    Ok(())
}
