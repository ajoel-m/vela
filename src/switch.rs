use crate::studio::{
    art::Wallpaper,
    catalog::Catalog,
    panel,
    recipe::{Edge, Mode, Motion, Recipe, ResolvedBackend, Theme},
};
use crate::{
    bspwm, default_state_dir, eww, kitty, native, padding,
    polybar_handoff::{self, HandoffOutcome},
    profile, state, theme, wallpaper,
};
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn require_feh() -> Result<(), String> {
    let paths = env::var_os("PATH").ok_or("missing PATH")?;
    if env::split_paths(&paths).any(|dir| {
        fs::metadata(dir.join("feh"))
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }) {
        Ok(())
    } else {
        Err("cannot find executable feh on PATH".into())
    }
}

fn finish(
    home: &Path,
    image: &Path,
    previous: Option<&str>,
    commit: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if let Err(error) = wallpaper::set(image).and_then(|_| commit()) {
        // feh may already have changed the root pixmap when it reports failure.
        let Some(name) = previous else {
            return Err(format!("{error}; previous wallpaper unknown"));
        };
        return Err(match Wallpaper::resolve_token(home, name).and_then(|path| wallpaper::set(&path)) {
            Ok(()) => format!("{error}; reapplied last switch wallpaper ({name})"),
            Err(e) => format!("{error}; wallpaper rollback failed: {e}"),
        });
    }
    Ok(())
}

struct RestoreBarReport {
    eww_stopped: bool,
    polybar_restored: bool,
    polybarctl_restored: bool,
    polybar_notice: Option<String>,
    padding_restored: bool,
}

fn restore(full: bool) -> Result<(), String> {
    restore_with_report(full).map(|_| ())
}

fn restore_with_report(full: bool) -> Result<RestoreBarReport, String> {
    let home = native::preflight(true)?;
    let startup = wallpaper::startup(&home)?;
    if startup.is_some() {
        require_feh()?;
    }
    let extra = if full { native::Full::Restore } else { native::Full::PlainRestore };
    native::with_switch_lock(Some(extra), |switch| {
        bspwm::with_settings(&home.join(".vela"), None, || {
            switch.apply(None, |previous, commit| match &startup {
                Some(path) => finish(&home, path, previous, commit),
                None => commit(),
            })
        })?;
        Ok(())
    })?;
    kitty::reload_live_kitty();
    if full {
        native::picom::reload_live_picom(&native::picom::config_path(&home));
    }
    let vela_dir = home.join(".vela");
    let report = restore_managed_bar_and_padding(&home, &vela_dir)?;
    let result = if startup.is_some() {
        "Set the known startup wallpaper."
    } else {
        "Startup image missing; wallpaper unchanged."
    };
    println!("Restored native files and original bspwm settings. {result}");
    if full {
        println!("Restored Picom and Polybar settings. Their separate backups were retained.");
    }
    if report.eww_stopped {
        println!("Stopped managed Eww daemon and cleared state.");
    }
    if let Some(notice) = &report.polybar_notice {
        println!("{notice}");
    }
    if report.padding_restored {
        println!("Restored original bspwm monitor padding.");
    }
    Ok(report)
}

fn restore_managed_bar_and_padding(
    home: &Path,
    vela_dir: &Path,
) -> Result<RestoreBarReport, String> {
    eww::stop_pulse_wallpaper_in(vela_dir);
    let mut eww_stopped = false;
    if eww::state_exists(vela_dir) {
        let mut host = eww::ProcessEwwHost::open()?;
        eww::stop_all(&mut host)?;
        eww_stopped = true;
    }
    let mut padding_restored = false;
    if padding::backup_exists(vela_dir) {
        let mut host = padding::BspcPaddingHost::open()?;
        padding::restore(&mut host)?;
        padding_restored = true;
    }
    let mut polybar_restored = false;
    let mut polybarctl_restored = false;
    let mut polybar_notice = None;
    if polybar_handoff::polybarctl_state_exists(vela_dir) {
        padding::reset_all_edges_best_effort();
        padding::set_ignore_ewmh_struts(false);
        if polybar_handoff::restore_via_polybarctl(home, vela_dir)? {
            polybarctl_restored = true;
            polybar_notice = Some("Restored Polybar via polybarctl on.".into());
        }
    } else if polybar_handoff::state_exists(vela_dir) {
        padding::set_ignore_ewmh_struts(false);
        match polybar_handoff::restore_desktop()? {
            HandoffOutcome::Restored { shown, skipped } => {
                polybar_restored = shown > 0;
                polybar_notice = Some(if skipped == 0 {
                    format!("Restored {shown} hidden Polybar window(s).")
                } else {
                    format!("Restored {shown} hidden Polybar window(s) ({skipped} skipped).")
                });
            }
            HandoffOutcome::ClearedStale => {
                polybar_notice = Some(
                    "Cleared stale Polybar handoff state from a previous session.".into(),
                );
            }
            HandoffOutcome::AlreadyClear
            | HandoffOutcome::NoneFound
            | HandoffOutcome::Hidden(_)
            | HandoffOutcome::AlreadyHidden(_) => {}
        }
    } else if eww_stopped {
        padding::set_ignore_ewmh_struts(false);
    }
    Ok(RestoreBarReport {
        eww_stopped,
        polybar_restored,
        polybarctl_restored,
        polybar_notice,
        padding_restored,
    })
}

fn readiness(dir: &Path, choice: &[&str], motion: bool) -> Result<(), String> {
    let (mode, name) = state::inspect_switch(dir, choice)?;
    if motion && mode != "pulse" {
        return Err("--motion requires Pulse and --full".into());
    }
    theme::load(theme::bundled_dir(), &name)?;
    wallpaper::image(&name)?;
    require_feh()?;
    let home = native::inspect_full_switch(&mode, &name, motion)?;
    bspwm::inspect_switch(&home.join(".vela"))?;
    println!("Full-switch readiness checks passed for {mode} {name}. No settings changed.");
    println!("Read-only snapshot: checks global bspwm values only and does not guarantee that a later switch will succeed.");
    Ok(())
}

pub fn run(args: &[&str]) -> Result<(), String> {
    run_with(args, apply, restore, crate::bar_reload::run)
}

fn parse_explicit_edge(raw: &str) -> Result<Edge, String> {
    match raw {
        "top" => Ok(Edge::Top),
        "bottom" => Ok(Edge::Bottom),
        "left" => Ok(Edge::Left),
        "right" => Ok(Edge::Right),
        "hidden" => Ok(Edge::Hidden),
        _ => Err("invalid bar edge; expected top, bottom, left, right or hidden".into()),
    }
}

fn daily_recipe_with_edge(
    mode: Mode,
    theme: Option<Theme>,
    vela_dir: &Path,
    explicit_edge: Option<Edge>,
) -> Recipe {
    let mut recipe = Recipe::daily(mode, theme);
    if mode == Mode::Zero {
        recipe.edge = Edge::Hidden;
    } else {
        recipe.edge = explicit_edge
            .or_else(|| eww::read_bar_edge_pref(vela_dir))
            .unwrap_or(Edge::Top);
    }
    recipe
}

fn bar_edge_pref_dir(fallback_dir: &Path) -> std::path::PathBuf {
    padding::home_vela_dir().unwrap_or_else(|_| fallback_dir.to_path_buf())
}

pub(crate) fn run_profile(args: &[&str]) -> Result<(), String> {
    if args == ["--restore"] {
        let previous_backend = native::last_committed_recipe()
            .ok()
            .flatten()
            .map(|r| r.resolved_backend())
            .unwrap_or(ResolvedBackend::Polybar);
        let report = restore_with_report(true)?;
        if report.polybarctl_restored {
            return Ok(());
        } else if report.polybar_restored || previous_backend == ResolvedBackend::Polybar {
            return refresh_profile("restored", None);
        } else {
            return Ok(());
        }
    }

    let (args, check) = match args.split_last() {
        Some((&"--check", rest)) => (rest, true),
        _ => (args, false),
    };
    let (args, explicit_edge) = match args {
        [rest @ .., "--edge", raw] => (rest, Some(parse_explicit_edge(raw)?)),
        _ => (args, None),
    };

    match args {
        [mode @ ("zero" | "core" | "pulse"), theme_name @ ("abyss" | "forest" | "glacier" | "lunar" | "nocturne" | "nova" | "predator" | "silence" | "trench")] => {
            if eww::eww_in_path() {
                let dir = default_state_dir()?;
                let dir = Path::new(&dir);
                let pref_dir = bar_edge_pref_dir(dir);
                let mode: Mode = mode.parse()?;
                let theme_choice: Theme = theme_name.parse()?;
                let recipe = daily_recipe_with_edge(mode, Some(theme_choice), &pref_dir, explicit_edge);
                if check {
                    check_recipe(dir, &recipe)
                } else {
                    apply_recipe(dir, &recipe)?;
                    if let Some(edge) = explicit_edge.filter(|_| mode != Mode::Zero) {
                        let _ = eww::write_bar_edge_pref(&pref_dir, edge);
                    }
                    Ok(())
                }
            } else if !check && explicit_edge.is_none() {
                apply(args, true, false, false)?;
                let vela_dir = padding::home_vela_dir()?;
                let home = vela_dir.parent().unwrap_or(Path::new("/"));
                restore_managed_bar_and_padding(home, &vela_dir)?;
                refresh_profile("applied", None)
            } else {
                Err(crate::USAGE.into())
            }
        }
        [name] if !name.starts_with('-') => {
            let dir = default_state_dir()?;
            let dir = Path::new(&dir);
            let pref_dir = bar_edge_pref_dir(dir);
            let (recipe, daily_mode) = match name.parse::<Mode>() {
                Ok(mode) => (
                    daily_recipe_with_edge(mode, None, &pref_dir, explicit_edge),
                    Some(mode),
                ),
                Err(_) if explicit_edge.is_none() => (Catalog::new(dir).load(name)?.recipe, None),
                Err(_) => return Err(crate::USAGE.into()),
            };
            if check {
                check_recipe(dir, &recipe)
            } else {
                apply_recipe(dir, &recipe)?;
                if let (Some(mode), Some(edge)) = (daily_mode, explicit_edge) {
                    if mode != Mode::Zero {
                        let _ = eww::write_bar_edge_pref(&pref_dir, edge);
                    }
                }
                Ok(())
            }
        }
        _ => Err(crate::USAGE.into()),
    }
}

fn refresh_profile(completed: &str, edge: Option<Edge>) -> Result<(), String> {
    crate::bar_refresh::after_profile(edge).map_err(|e| {
        format!("Profile {completed}; bar refresh unavailable or incomplete: {e}. Check the bars before running `vela bar refresh` again.")
    })
}

/// Inspect the reviewed recipe without acquiring locks or modifying state.
pub(crate) fn check_recipe(dir: &Path, recipe: &Recipe) -> Result<(), String> {
    recipe.validate()?;
    state::validate_recipe_switch_dir(dir)?;
    let (mode, name) = (recipe.mode.as_str(), recipe.theme.as_str());
    state::inspect_switch(dir, &[mode, name])?;
    let palette = theme::load(theme::bundled_dir(), name)?;
    if recipe.resolved_backend() == ResolvedBackend::Eww {
        let bar_palette = theme::load(theme::bundled_dir(), recipe.bar_palette.as_str())?;
        eww::render::render(recipe, &bar_palette)?;
    }
    panel::Panel::new(recipe)?;
    require_feh()?;
    let home = native::inspect_recipe_switch(recipe, &palette)?;
    Wallpaper::resolve_token(&home, recipe.wallpaper.token())?;
    bspwm::inspect_switch(&home.join(".vela"))?;
    println!("Profile readiness checks passed for {mode} {name}. No settings changed.");
    println!("Read-only snapshot: checks global bspwm values only and does not guarantee that a later switch will succeed.");
    Ok(())
}

/// Apply exactly the value the caller reviewed; never look up its name again.
pub(crate) fn apply_recipe(dir: &Path, recipe: &Recipe) -> Result<(), String> {
    recipe.validate()?;
    state::validate_recipe_switch_dir(dir)?;
    panel::Panel::new(recipe)?;
    let choice = [recipe.mode.as_str(), recipe.theme.as_str()];
    state::switch(dir, &choice, |mode, name, save| {
        apply_selection(
            mode,
            name,
            true,
            recipe.motion == Motion::On,
            Some(recipe),
            save,
        )
    })?;
    apply_recipe_bars(recipe)
}

fn pulse_wallpaper_name(wallpaper: &Wallpaper) -> Option<&'static str> {
    match wallpaper {
        Wallpaper::Bundled(theme) => Some(theme.as_str()),
        Wallpaper::Local(_) => None,
    }
}

fn handoff_polybar_away(home: &Path, vela_dir: &Path, for_eww: bool) -> Result<(), String> {
    if polybar_handoff::hide_via_polybarctl(home, vela_dir)
        .map_err(|e| format!("Profile applied; Polybar handoff failed: {e}"))?
    {
        if for_eww {
            println!("Stopped Polybar via polybarctl expand for managed Eww bar.");
        } else {
            println!("Stopped Polybar via polybarctl expand.");
        }
        return Ok(());
    }
    match polybar_handoff::hide_desktop()
        .map_err(|e| format!("Profile applied; Polybar handoff failed: {e}"))?
    {
        HandoffOutcome::Hidden(count) => {
            if for_eww {
                println!("Hid {count} Polybar window(s) for managed Eww bar.");
            } else {
                println!("Hid {count} Polybar window(s).");
            }
        }
        HandoffOutcome::AlreadyHidden(_)
        | HandoffOutcome::NoneFound
        | HandoffOutcome::Restored { .. }
        | HandoffOutcome::AlreadyClear
        | HandoffOutcome::ClearedStale => {}
    }
    Ok(())
}

fn apply_recipe_bars(recipe: &Recipe) -> Result<(), String> {
    let vela_dir = padding::home_vela_dir()?;
    let home = vela_dir.parent().unwrap_or(Path::new("/"));
    match recipe.resolved_backend() {
        ResolvedBackend::Eww => {
            handoff_polybar_away(home, &vela_dir, true)?;
            let mut pad_host = padding::BspcPaddingHost::open()?;
            padding::apply_edge(&mut pad_host, Edge::Hidden, 0)
                .map_err(|e| format!("Profile applied; monitor padding update failed: {e}"))?;
            padding::set_ignore_ewmh_struts(false);
            let palette = theme::load(theme::bundled_dir(), recipe.bar_palette.as_str())?;
            let mut eww_host = eww::ProcessEwwHost::open()?;
            let outcome = eww::apply_bar(&mut eww_host, recipe, &palette)
                .map_err(|e| format!("Profile applied; Eww bar failed: {e}"))?;
            if recipe.mode == Mode::Pulse && recipe.motion == Motion::On {
                if let Some(name) = pulse_wallpaper_name(&recipe.wallpaper) {
                    eww::start_pulse_wallpaper_in(&vela_dir, name);
                }
            } else {
                eww::stop_pulse_wallpaper_in(&vela_dir);
            }
            if let eww::BarOutcome::Started(win) = outcome {
                println!("Managed Eww bar active ({win}); EWMH struts enabled.");
            }
            Ok(())
        }
        ResolvedBackend::None => {
            handoff_polybar_away(home, &vela_dir, false)?;
            eww::stop_pulse_wallpaper_in(&vela_dir);
            if eww::state_exists(&vela_dir) {
                let mut eww_host = eww::ProcessEwwHost::open()?;
                eww::stop_all(&mut eww_host)
                    .map_err(|e| format!("Profile applied; failed to stop Eww: {e}"))?;
            }
            let mut pad_host = padding::BspcPaddingHost::open()?;
            padding::apply_edge(&mut pad_host, Edge::Hidden, 0)
                .map_err(|e| format!("Profile applied; failed to clear monitor padding: {e}"))?;
            padding::set_ignore_ewmh_struts(true);
            println!("Bar hidden; monitor padding cleared.");
            Ok(())
        }
        ResolvedBackend::Polybar => {
            eww::stop_pulse_wallpaper_in(&vela_dir);
            if eww::state_exists(&vela_dir) {
                let mut eww_host = eww::ProcessEwwHost::open()?;
                eww::stop_all(&mut eww_host)
                    .map_err(|e| format!("Profile applied; failed to stop Eww: {e}"))?;
            }
            padding::set_ignore_ewmh_struts(false);
            if polybar_handoff::polybarctl_state_exists(&vela_dir) {
                if padding::backup_exists(&vela_dir) {
                    let mut pad_host = padding::BspcPaddingHost::open()?;
                    let _ = padding::restore(&mut pad_host);
                }
                padding::reset_all_edges_best_effort();
                if polybar_handoff::restore_via_polybarctl(home, &vela_dir)
                    .map_err(|e| format!("Profile applied; Polybar restore failed: {e}"))?
                {
                    println!("Restored Polybar via polybarctl on.");
                }
                return Ok(());
            }
            if polybar_handoff::state_exists(&vela_dir) {
                match polybar_handoff::restore_desktop()
                    .map_err(|e| format!("Profile applied; Polybar restore failed: {e}"))?
                {
                    HandoffOutcome::Restored { shown, skipped } => {
                        if skipped == 0 {
                            println!("Restored {shown} hidden Polybar window(s).");
                        } else {
                            println!(
                                "Restored {shown} hidden Polybar window(s) ({skipped} skipped)."
                            );
                        }
                    }
                    HandoffOutcome::ClearedStale => {
                        println!("Cleared stale Polybar handoff state from a previous session.");
                    }
                    HandoffOutcome::AlreadyClear
                    | HandoffOutcome::NoneFound
                    | HandoffOutcome::Hidden(_)
                    | HandoffOutcome::AlreadyHidden(_) => {}
                }
            }
            let mut pad_host = padding::BspcPaddingHost::open()?;
            match padding::sync_polybar_edge(&mut pad_host, recipe.edge)
                .map_err(|e| format!("Profile applied; monitor padding sync failed: {e}"))?
            {
                padding::SyncOutcome::Synced(_)
                | padding::SyncOutcome::Restored(_)
                | padding::SyncOutcome::Unchanged => {}
                padding::SyncOutcome::Skipped(reason) => {
                    println!("Monitor padding sync skipped: {reason}.");
                }
            }
            refresh_profile("applied", Some(recipe.edge))
        }
    }
}

fn run_with(
    args: &[&str],
    apply: impl FnOnce(&[&str], bool, bool, bool) -> Result<(), String>,
    restore: impl FnOnce(bool) -> Result<(), String>,
    reload: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let (args, reload_bars) = match args.split_last() {
        Some((&"--reload-bars", args)) => (args, true),
        _ => (args, false),
    };
    let completed = match args {
        ["--restore"] if !reload_bars => return restore(false),
        ["--restore", "--full"] => {
            restore(true)?;
            "restored"
        }
        _ => {
            let (choice, full, motion, check) = match args {
                [choice @ .., "--full", "--motion", "--check"] => (choice, true, true, true),
                [choice @ .., "--full", "--check"] => (choice, true, false, true),
                [choice @ .., "--full", "--motion"] => (choice, true, true, false),
                [choice @ .., "--full"] => (choice, true, false, false),
                _ => (args, false, false, false),
            };
            if !matches!(choice, [] | [_, _])
                || choice.iter().any(|s| s.starts_with("--"))
                || (reload_bars && (!full || check))
            {
                return Err(crate::USAGE.into());
            }
            apply(choice, full, motion, check)?;
            "applied"
        }
    };
    // Apply and restore must return success, including lock cleanup, before IPC.
    // Do not send a reload failure back through their rollback closures.
    if reload_bars {
        reload().map_err(|e| format!("Profile {completed}; bar reload failed: {e}; retry with `vela bar reload`"))?;
    }
    Ok(())
}

fn apply(choice: &[&str], full: bool, motion: bool, check: bool) -> Result<(), String> {
    let dir = default_state_dir()?;
    let dir = Path::new(&dir);
    if check {
        return readiness(dir, choice, motion);
    }
    if motion {
        let pulse = match choice.first() {
            Some(mode) => *mode == "pulse",
            None => state::current(dir)?.0 == "pulse",
        };
        if !pulse {
            return Err("--motion requires Pulse and --full".into());
        }
    }
    state::switch(dir, choice, |mode, name, save| {
        // A picker may have changed the saved pair before we acquired the lock.
        if motion && mode != "pulse" {
            return Err("--motion requires Pulse and --full".into());
        }
        apply_selection(mode, name, full, motion, None, save)
    })
}

fn apply_selection(
    mode: &str,
    name: &str,
    full: bool,
    motion: bool,
    recipe: Option<&Recipe>,
    save: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let (_, geometry) = profile(mode)?;
    let palette = theme::load(theme::bundled_dir(), name)?;
    require_feh()?;
    let home = native::preflight(false)?;
    let token = recipe.map_or(name, |r| r.wallpaper.token());
    let image = Wallpaper::resolve_token(&home, token)?;
    let extra = if let Some(recipe) = recipe {
        Some(native::Full::Recipe(recipe, &palette))
    } else {
        full.then_some(native::Full::Apply(mode, name, motion))
    };
    let picom_path = native::picom::config_path(&home);
    let picom_before = full.then(|| std::fs::read(&picom_path).ok()).flatten();
    native::with_switch_lock(extra, |switch| {
        bspwm::with_settings(&home.join(".vela"), Some((&palette, geometry)), || {
            let finalize = |previous: Option<&str>, commit: &dyn Fn() -> Result<(), String>| {
                finish(&home, &image, previous, || {
                    commit()?;
                    save()
                })
            };
            match recipe {
                Some(recipe) => switch.apply_recipe(&palette, recipe, finalize),
                None => switch.apply(Some((&palette, name, mode)), finalize),
            }
        })?;
        Ok(())
    })?;
    kitty::reload_live_kitty();
    if full {
        let picom_changed = picom_before != std::fs::read(&picom_path).ok();
        native::picom::reload_live_picom_if_changed(&picom_path, picom_changed);
    }
    println!("Switched to {mode} {name}. Wallpaper: {token}.");
    println!("Rofi, Kitty and Polybar will read their colors on next launch.");
    if full {
        println!("Picom may reload immediately. Bar layout and polling changes take effect on reload or next launch.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn switch_reload_flags_are_explicit_and_strict() {
        let not_called = || -> Result<(), String> { panic!("unexpected reload") };
        for args in [
            &["core", "abyss", "--reload-bars"][..],
            &["--restore", "--reload-bars"],
            &["--full", "--check", "--reload-bars"],
            &["--full", "--reload-bars", "--check"],
            &["--full", "--reload-bars", "--motion"],
            &["--restore", "--full", "--motion", "--reload-bars"],
        ] {
            assert!(run_with(args, |_, _, _, _| panic!("unexpected apply"),
                |_| panic!("unexpected restore"), not_called).is_err());
        }
        run_with(&["core", "abyss", "--full"],
            |choice, full, motion, check| {
                assert_eq!((choice, full, motion, check), (&["core", "abyss"][..], true, false, false));
                Ok(())
            }, |_| panic!("unexpected restore"), not_called).unwrap();
        run_with(&["--full", "--check"],
            |choice, full, motion, check| {
                assert_eq!((choice, full, motion, check), (&[][..], true, false, true));
                Ok(())
            }, |_| panic!("unexpected restore"), not_called).unwrap();
    }

    #[test]
    fn switch_reload_runs_after_success_and_reports_post_commit_failure() {
        let committed = Cell::new(false);
        let error = run_with(&["pulse", "abyss", "--full", "--motion", "--reload-bars"],
            |choice, full, motion, check| {
                assert_eq!((choice, full, motion, check), (&["pulse", "abyss"][..], true, true, false));
                committed.set(true);
                Ok(())
            },
            |_| panic!("unexpected restore"),
            || {
                assert!(committed.get());
                Err("fake IPC failure".into())
            }).unwrap_err();
        assert!(error.contains("Profile applied") && error.contains("vela bar reload") && error.contains("fake IPC failure"));

        committed.set(false);
        let error = run_with(&["--restore", "--full", "--reload-bars"],
            |_, _, _, _| panic!("unexpected apply"),
            |full| {
                assert!(full);
                committed.set(true);
                Ok(())
            },
            || {
                assert!(committed.get());
                Err("fake IPC failure".into())
            }).unwrap_err();
        assert!(error.contains("Profile restored") && error.contains("vela bar reload"));

        let error = run_with(&["--full", "--reload-bars"],
            |choice, full, motion, check| {
                assert_eq!((choice, full, motion, check), (&[][..], true, false, false));
                Err("fake lock cleanup failure".into())
            }, |_| panic!("unexpected restore"), || panic!("reload despite failed apply")).unwrap_err();
        assert_eq!(error, "fake lock cleanup failure");

        run_with(&["--full", "--reload-bars"],
            |_, _, _, _| Ok(()),
            |_| panic!("unexpected restore"),
            || Ok(())).unwrap();
    }

    #[test]
    fn pulse_wallpaper_name_resolves_all_nine_bundled_themes() {
        for (theme, expected) in [
            (Theme::Abyss, "abyss"),
            (Theme::Forest, "forest"),
            (Theme::Glacier, "glacier"),
            (Theme::Lunar, "lunar"),
            (Theme::Nocturne, "nocturne"),
            (Theme::Nova, "nova"),
            (Theme::Predator, "predator"),
            (Theme::Silence, "silence"),
            (Theme::Trench, "trench"),
        ] {
            assert_eq!(
                pulse_wallpaper_name(&Wallpaper::Bundled(theme)),
                Some(expected)
            );
        }
    }
}
