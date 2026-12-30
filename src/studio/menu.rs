use super::{art, catalog::Catalog, editor::Draft, recipe::Mode, terminal::{safe, Terminal}};
use std::io;
use std::path::Path;

pub(super) fn run() -> Result<(), String> {
    let mut term = Terminal::open().map_err(|e| format!("cannot open desktop menu: {e}"))?;
    if term.raw() {
        return super::daily::run(&mut term).map_err(|e| format!("desktop menu I/O: {e}"));
    }
    let root = crate::default_state_dir()?;
    home(&mut term, Path::new(&root), &art::home()).map_err(|e| format!("editor I/O: {e}"))
}

pub(super) fn rows(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|label| (*label).into()).collect()
}

pub(super) fn result(ui: &mut Terminal, title: &str, action: impl FnOnce() -> Result<(), String>) -> io::Result<()> {
    ui.frame(title, "")?;
    match action() {
        Ok(()) => println!("  Finished."),
        Err(error) => println!("  {}", safe(&error, 510)),
    }
    ui.pause()
}

fn home(ui: &mut Terminal, state: &Path, home: &Path) -> io::Result<()> {
    let catalog = Catalog::new(state);
    let options = rows(&[
        "Zero  /  compact tiles, lighter bars, no shadows",
        "Core  /  keep original geometry and effects  (start here)",
        "Pulse /  wider gaps, shadows, optional motion",
        "Saved profiles",
        "Restore desktop...",
        "Exit",
    ]);
    let mut cursor = 1;
    while !ui.closed {
        let Some(choice) = ui.choose(
            "Desktop profiles",
            "  Pick a preset to review or customize. Nothing changes until you apply.",
            &options,
            &mut cursor,
            "",
        )? else { break };
        match choice {
            0..=2 => {
                let modes = [Mode::Zero, Mode::Core, Mode::Pulse];
                Draft::preset(modes[choice]).edit(ui, &catalog, state, home)?;
            }
            3 => browser(ui, &catalog, state, home)?,
            4 => restore(ui)?,
            _ => break,
        }
    }
    Ok(())
}

fn browser(ui: &mut Terminal, catalog: &Catalog<'_>, state: &Path, home: &Path) -> io::Result<()> {
    let mut cursor = 0;
    let mut notice = String::new();
    while !ui.closed {
        let mut names = match catalog.names() {
            Ok(names) => names,
            Err(error) => {
                ui.frame("Saved profiles", &safe(&error, 400))?;
                ui.pause()?;
                return Ok(());
            }
        };
        let details = if names.is_empty() {
            "  No saved profiles. Choose a preset and save a draft to get started."
        } else {
            "  Open a profile to review, customize, or save a copy."
        };
        names.push("Back".into());
        let Some(index) = ui.choose("Saved profiles", details, &names, &mut cursor, &notice)? else {
            break;
        };
        if index + 1 == names.len() {
            break;
        }
        match catalog.load(&names[index]) {
            Ok(saved) => {
                notice.clear();
                Draft::saved(saved).edit(ui, catalog, state, home)?;
            }
            Err(error) => notice = error,
        }
    }
    Ok(())
}

pub(super) fn restore(ui: &mut Terminal) -> io::Result<()> {
    let details = "  Restore original app, bar, compositor, padding, and geometry settings.\n  Stops any managed Eww bar and sets the known startup wallpaper if\n  present; bar visibility, expanded mode, and fullscreen stay separate.";
    let word = ui.prompt("Restore desktop", details, "Type restore to confirm, or Esc to go back.", true)?;
    if word.as_deref() == Some("restore") && !ui.closed {
        result(ui, "Restoring desktop", || crate::switch::run_profile(&["--restore"]))?;
    }
    Ok(())
}
