pub(crate) mod art;
pub(crate) mod catalog;
mod daily;
mod editor;
pub(crate) mod indicators;
mod menu;
pub(crate) mod panel;
pub(crate) mod recipe;
mod preview;
mod terminal;

use catalog::Catalog;
use recipe::{Mode, Recipe};
use std::path::Path;

pub(crate) fn menu() -> Result<(), String> {
    menu::run()
}

pub(crate) fn interactive() -> bool {
    terminal::interactive()
}

pub(crate) fn glance() -> Result<(), String> {
    if let Some(recipe) = crate::native::last_committed_recipe()? {
        return crate::bar::recipe_glance(&recipe);
    }
    let dir = crate::default_state_dir()?;
    let (mode, theme) = match crate::state::current_if_saved(Path::new(&dir))? {
        Some((mode, theme)) => (mode.parse()?, Some(theme.parse()?)),
        None => (Mode::Core, None),
    };
    crate::bar::recipe_glance(&Recipe::daily(mode, theme))
}

pub(crate) fn run(args: &[&str]) -> Result<(), String> {
    let state = crate::default_state_dir()?;
    let catalog = Catalog::new(Path::new(&state));
    match args {
        ["list"] => {
            for name in catalog.names()? {
                println!("{name}");
            }
        }
        ["show", name] => {
            let saved = catalog.load(name)?;
            print!(
                "Saved profile: {name} (not applied by this command)\n{}",
                saved.recipe.encode()
            );
        }
        ["save", name, mode, options @ ..] => {
            let (theme, wallpaper) = match options {
                [theme, "--wallpaper", token] => (Some(*theme), Some(*token)),
                ["--wallpaper", token] => (None, Some(*token)),
                [theme] => (Some(*theme), None),
                [] => (None, None),
                _ => return Err(crate::USAGE.into()),
            };
            let mut recipe = Recipe::preset(mode.parse()?, theme.map(str::parse).transpose()?);
            if let Some(token) = wallpaper {
                art::Wallpaper::resolve_token(&art::home(), token)?;
                recipe.wallpaper = token.parse()?;
            }
            catalog.save(name, &recipe, None)?;
            println!("Saved profile: {name} (not applied)");
        }
        _ => return Err(crate::USAGE.into()),
    }
    Ok(())
}

pub(crate) fn widgets(args: &[&str]) -> Result<(), String> {
    let (options, dir) = match args {
        [options @ .., "--state-dir", dir] if !dir.is_empty() => (options, Some(*dir)),
        _ => (args, None),
    };
    let [options @ .., "--profile", name] = options else {
        return Err(crate::USAGE.into());
    };
    let (duration, force) = match options {
        [] => ("3", false),
        ["--force"] => ("3", true),
        [duration] if !duration.starts_with("--") => (*duration, false),
        [duration, "--force"] if !duration.starts_with("--") => (*duration, true),
        _ => return Err(crate::USAGE.into()),
    };
    let duration = crate::bar::seconds("widgets", duration)?;
    let root = match dir {
        Some(dir) => dir.to_owned(),
        None => crate::default_state_dir()?,
    };
    let saved = Catalog::new(Path::new(&root)).load(name)?;
    crate::bar::recipe_widgets(&saved.recipe, duration, force)
}
