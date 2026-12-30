use super::{
    art, catalog::Catalog, editor::Draft, menu, preview,
    recipe::{Mode, Recipe, ResolvedBackend},
    terminal::{safe, Navigation, Terminal},
};
use crate::space::{self, WorkspaceStatus};
use std::io;
use std::path::{Path, PathBuf};

mod view;

const PRESETS: [Mode; 3] = [Mode::Zero, Mode::Core, Mode::Pulse];
const RECOMMENDED: usize = 1;

fn preset(index: usize) -> Recipe {
    Recipe::daily(PRESETS[index], None)
}

pub(super) fn run(ui: &mut Terminal) -> io::Result<()> {
    let location = crate::default_state_dir().map(PathBuf::from);
    let home = art::home();
    let mut focus = RECOMMENDED;
    while !ui.closed {
        // Refresh the labels after an action, not during cursor movement.
        let columns = ui.columns();
        let selection = selection(location.as_deref().ok());
        let status = space::workspace_status();
        let (status_line, workspace_key) = workspace_labels(&status);
        let action = loop {
            ui.screen(&view::home(columns, ui.color, focus, &selection, &status_line, workspace_key))?;
            match ui.navigation()? {
                Navigation::Previous => focus = (focus + PRESETS.len() - 1) % PRESETS.len(),
                Navigation::Next => focus = (focus + 1) % PRESETS.len(),
                Navigation::Back => return Ok(()),
                Navigation::Open => break b'\r',
                Navigation::Shortcut(key @ (b'e' | b'p' | b'g' | b't' | b'f' | b's' | b'w' | b'r')) => break key,
                Navigation::Shortcut(_) => {}
            }
        };
        match action {
            b'\r' | b'e' | b'p' => match &location {
                Ok(state) => match action {
                    b'\r' => apply(ui, state, &preset(focus), None, &status)?,
                    b'e' => Draft::from_recipe(preset(focus)).edit(ui, &Catalog::new(state), state, &home)?,
                    _ => saved(ui, state, &home)?,
                },
                Err(error) => message(ui, "Profile storage unavailable", error)?,
            },
            b'g' => {
                ui.frame("Indicators", "  On demand / 3 seconds")?;
                if let Err(error) = super::glance() {
                    message(ui, "Indicators unavailable", &error)?;
                }
            }
            b't' => {
                if let Err(error) = crate::eww::run_widget(&["toggle"]) {
                    message(ui, "Floating widget unavailable", &error)?;
                }
            }
            b'f' => {
                if let Err(error) = crate::fullscreen::run(&["toggle"]) {
                    message(ui, "Fullscreen unavailable", &error)?;
                }
            }
            b's' => {
                if let Err(error) = crate::system::run(false) {
                    message(ui, "System menu unavailable", &error)?;
                }
            }
            b'w' => workspace(ui, &status)?,
            b'r' => restore(ui, &status)?,
            _ => unreachable!("only dashboard actions leave the selector"),
        }
    }
    Ok(())
}

fn selection(state: Option<&Path>) -> String {
    match state.map(crate::state::current_if_saved) {
        Some(Ok(Some((mode, theme)))) => format!(
            "Last saved: {} / {}",
            preview::title(&mode),
            preview::title(&theme),
        ),
        Some(Ok(None)) => "Last saved: none".into(),
        _ => "Last saved selection unavailable".into(),
    }
}

fn workspace_labels(status: &Result<WorkspaceStatus, String>) -> (String, &'static str) {
    let (label, action) = match status {
        Ok(WorkspaceStatus::Off) => (String::new(), "W  Full workspace"),
        Ok(WorkspaceStatus::Manual(mode)) => (format!("Bar controller: {mode}"), "W  Bar status"),
        Ok(WorkspaceStatus::SavedActive) => ("Full workspace: saved session".into(), "W  Show bars"),
        Ok(WorkspaceStatus::Recovering) => ("Full workspace recovery pending".into(), "W  Recover bars"),
        Ok(WorkspaceStatus::FullscreenRecovering) => ("Fullscreen bar recovery pending".into(), "W  Recover bars"),
        Err(_) => ("Workspace status unavailable".into(), "W  Bar status"),
    };
    (label, action)
}

fn message(ui: &mut Terminal, title: &str, detail: &str) -> io::Result<()> {
    ui.frame(title, &format!("  {}", safe(detail, 500)))?;
    ui.pause()
}

fn apply(
    ui: &mut Terminal,
    state: &Path,
    recipe: &Recipe,
    name: Option<&str>,
    status: &Result<WorkspaceStatus, String>,
) -> io::Result<()> {
    let title = name.map_or_else(
        || format!("Review {} preset", preview::title(recipe.mode.as_str())),
        |name| format!("Review saved profile / {}", safe(name, 48)),
    );
    let bars = match recipe.resolved_backend() {
        ResolvedBackend::Eww => "Polybar hides reversibly; Eww pill bar and monitor padding update on apply.",
        ResolvedBackend::None => "Polybar hides reversibly, Eww stops (0 MB), and monitor padding clears on apply.",
        ResolvedBackend::Polybar => match status {
            Ok(WorkspaceStatus::Off) => "Visible regular bars refresh and padding syncs when supported.",
            Ok(WorkspaceStatus::SavedActive) => "Full workspace stays active; bar refresh waits.",
            Ok(WorkspaceStatus::Recovering) => "Workspace recovery stays pending; bar refresh waits.",
            Ok(WorkspaceStatus::FullscreenRecovering) => "Fullscreen bar recovery stays pending; bar refresh waits.",
            Ok(WorkspaceStatus::Manual("hidden")) => "The manually hidden bars stay hidden.",
            Ok(WorkspaceStatus::Manual(_)) => "The controller's expanded mode is unchanged.",
            Err(_) => "Bar visibility is unchanged; workspace status unavailable.",
        },
    };
    let details = view::review(recipe, bars);
    if ui.prompt(&title, &details, "Type apply to switch, or Esc to cancel.", true)?.as_deref() == Some("apply") {
        menu::result(ui, "Applying recipe", || crate::switch::apply_recipe(state, recipe))?;
    }
    Ok(())
}

fn saved(ui: &mut Terminal, state: &Path, home: &Path) -> io::Result<()> {
    let catalog = Catalog::new(state);
    let mut focus = 0;
    while !ui.closed {
        let names = match catalog.names() {
            Ok(names) => names,
            Err(error) => return message(ui, "Saved profiles unavailable", &error),
        };
        let columns = ui.columns();
        focus = focus.min(names.len().saturating_sub(1));
        let edit = loop {
            ui.screen(&view::saved(columns, ui.color, &names, focus))?;
            match ui.navigation()? {
                Navigation::Back => return Ok(()),
                Navigation::Previous if !names.is_empty() => focus = (focus + names.len() - 1) % names.len(),
                Navigation::Next if !names.is_empty() => focus = (focus + 1) % names.len(),
                Navigation::Open if !names.is_empty() => break false,
                Navigation::Shortcut(b'e') if !names.is_empty() => break true,
                _ => {}
            }
        };
        match catalog.load(&names[focus]) {
            Ok(profile) if edit => Draft::saved(profile).edit(ui, &catalog, state, home)?,
            Ok(profile) => apply(ui, state, &profile.recipe, Some(profile.name()), &space::workspace_status())?,
            Err(error) => message(ui, "Saved profile unavailable", &error)?,
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceAction {
    Hide,
    Show,
    RecoverSpace,
    RecoverFullscreen,
}

fn workspace_prompt(status: WorkspaceStatus) -> Option<(&'static str, &'static str, &'static str, WorkspaceAction)> {
    match status {
        WorkspaceStatus::Off => Some((
            "Full workspace",
            "  Reclaim the area held by the five regular bars.\n  This does not toggle window fullscreen or touch the IP bar.",
            "hide",
            WorkspaceAction::Hide,
        )),
        WorkspaceStatus::SavedActive => Some((
            "Show bars and refresh",
            "  Bring back the regular bars and their saved padding.\n  If the active workspace closes, request deferred styling.",
            "show",
            WorkspaceAction::Show,
        )),
        WorkspaceStatus::Recovering => Some((
            "Recover regular bars",
            "  Resume pending recovery in the recorded session.\n  No bar refresh will be requested.",
            "recover",
            WorkspaceAction::RecoverSpace,
        )),
        WorkspaceStatus::FullscreenRecovering => Some((
            "Recover fullscreen bars",
            "  Clear stale fullscreen bar state or restore bars from the recorded session.\n  This unblocks Full workspace and regular bar refresh.",
            "recover",
            WorkspaceAction::RecoverFullscreen,
        )),
        WorkspaceStatus::Manual(_) => None,
    }
}

fn workspace(ui: &mut Terminal, status: &Result<WorkspaceStatus, String>) -> io::Result<()> {
    let status = match status {
        Ok(WorkspaceStatus::Manual(mode)) => return message(
            ui, "Bar controller",
            &format!("The controller is {mode}. Return it to normal with your existing controls before using Full workspace."),
        ),
        Ok(status) => *status,
        Err(error) => return message(ui, "Workspace status unavailable", error),
    };
    let Some((title, details, word, action)) = workspace_prompt(status) else {
        return Ok(());
    };
    let prompt = format!("Type {word} to confirm, or Esc to cancel.");
    if ui.prompt(title, details, &prompt, true)?.as_deref() != Some(word) {
        return Ok(());
    }
    menu::result(ui, title, || match action {
        WorkspaceAction::Hide => space::enter_space(),
        WorkspaceAction::Show => show_bars(space::exit_space, crate::bar_refresh::refresh_now),
        WorkspaceAction::RecoverSpace => space::exit_space().map(|_| ()),
        WorkspaceAction::RecoverFullscreen => crate::bar_fullscreen::exit_or_clear_stale().map(|_| ()),
    })
}

fn show_bars(
    exit: impl FnOnce() -> Result<bool, String>,
    refresh: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if exit()? {
        refresh().map_err(|error| format!("Bars restored; refresh unavailable or incomplete: {error}"))?;
    }
    Ok(())
}

fn restore(ui: &mut Terminal, status: &Result<WorkspaceStatus, String>) -> io::Result<()> {
    match status {
        Ok(
            WorkspaceStatus::SavedActive
            | WorkspaceStatus::Recovering
            | WorkspaceStatus::FullscreenRecovering,
        ) => message(
            ui, "Restore desktop",
            "Use W to Show bars or Recover bars before restoring the desktop.",
        ),
        Err(error) => message(ui, "Restore unavailable until workspace status can be read", error),
        _ => menu::restore(ui),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::recipe::{Item, Motion};

    #[test]
    fn daily_reviews_the_essentials_and_pulse_motion() {
        assert_eq!(PRESETS[RECOMMENDED], Mode::Core);
        for index in 0..PRESETS.len() {
            let recipe = preset(index);
            assert_eq!(
                recipe.panel_items.as_slice(),
                &[Item::Time, Item::Battery, Item::Cpu, Item::Ram, Item::Brightness, Item::Wifi, Item::Volume],
            );
            assert_eq!(recipe.motion, if recipe.mode == Mode::Pulse { Motion::On } else { Motion::Off });
        }
    }

    #[test]
    fn workspace_routing_distinguishes_a_saved_session_from_recovery_and_manual_mode() {
        assert_eq!(workspace_labels(&Ok(WorkspaceStatus::SavedActive)).1, "W  Show bars");
        assert_eq!(workspace_labels(&Ok(WorkspaceStatus::Recovering)).1, "W  Recover bars");
        assert_eq!(
            workspace_labels(&Ok(WorkspaceStatus::FullscreenRecovering)),
            ("Fullscreen bar recovery pending".into(), "W  Recover bars"),
        );
        assert_eq!(workspace_labels(&Ok(WorkspaceStatus::Manual("hidden"))).1, "W  Bar status");
        assert_eq!(workspace_labels(&Err("not readable".into())).1, "W  Bar status");

        let (title, _, word, action) = workspace_prompt(WorkspaceStatus::FullscreenRecovering).unwrap();
        assert_eq!(title, "Recover fullscreen bars");
        assert_eq!(word, "recover");
        assert_eq!(action, WorkspaceAction::RecoverFullscreen);
    }

    #[test]
    fn show_bars_refreshes_only_after_closing_a_live_workspace() {
        let unexpected = || panic!("refresh requested without a restored active workspace");
        assert!(show_bars(|| Ok(false), unexpected).is_ok());
        assert_eq!(show_bars(|| Err("interrupted".into()), unexpected), Err("interrupted".into()));
        assert_eq!(
            show_bars(|| Ok(true), || Err("deferred".into())),
            Err("Bars restored; refresh unavailable or incomplete: deferred".into()),
        );
    }
}
