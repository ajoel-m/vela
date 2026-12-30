mod apps;
mod bar;
mod bar_fullscreen;
mod bar_refresh;
mod bar_reload;
mod bar_style;
mod bspwm;
mod eww;
mod fullscreen;
mod kitty;
pub mod native;
mod padding;
mod picker;
mod polybar_handoff;
mod recover;
mod resources;
mod space;
mod state;
mod studio;
mod switch;
mod system;
mod theme;
mod wallpaper;

use std::env;
use std::path::Path;
use std::process::ExitCode;

type CommandResult = Result<ExitCode, String>;

const QUICK_HELP: &str = "Usage: vela [command]

Open vela in a terminal for the daily dashboard.
  Up/Down or j/k         Move between Zero, Core, and Pulse
  Enter                  Review a profile; type apply to switch
  E / P                  Customize a preset / open saved profiles
  W                      Reclaim bar space without toggling window fullscreen
  G / T                  Indicators (3s) / toggle floating Eww widget
  F / S                  Toggle unified fullscreen / open system menu
  R                      Restore desktop settings; use W to show bars first
  Esc / q                Close the dashboard

Direct commands
  vela glance             Show the same panel; skip known fullscreen
  vela widget toggle      Toggle the floating Eww status and media widget
  vela fullscreen toggle  Toggle fullscreen with synchronized bar/padding hiding
  vela system --preview   Try the system menu without running actions
  vela --help all         Show the full command reference";

const USAGE: &str = "Usage: vela profile <zero|core|pulse> <abyss|forest|glacier|lunar|nocturne|nova|predator|silence|trench>
       vela profile <name|zero|core|pulse> [--check]
       vela profile --restore
       vela switcher [open|close|toggle]
       vela power [open|close|toggle]
       vela menu
       vela system [--preview]
       vela glance
       vela space enter|exit|status
       vela recover
       vela padding <original|top|bottom|left|right|hidden|restore|status>
       vela fullscreen <toggle|sync|watch>
       vela widget <open|close|toggle|refresh|status|glance [1..15]>
       vela eww <render|start|stop|status>
       vela profile list
       vela profile show <name>
       vela profile save <name> <zero|core|pulse> [<abyss|forest|glacier|lunar|nocturne|nova|predator|silence|trench>] [--wallpaper ID]
       vela switch [<zero|core|pulse> <abyss|forest|glacier|lunar|nocturne|nova|predator|silence|trench>] [--full [--motion]]
           --motion is only valid with Pulse and --full.
       vela switch [<zero|core|pulse> <abyss|forest|glacier|lunar|nocturne|nova|predator|silence|trench>] --full [--motion] --check
       vela switch [<zero|core|pulse> <abyss|forest|glacier|lunar|nocturne|nova|predator|silence|trench>] --full [--motion] --reload-bars
       vela switch --restore [--full]
       vela switch --restore --full --reload-bars
       vela picom <zero|core|pulse [--motion]|restore>
       vela measure [1..15]
       vela list [--themes DIR]
       vela plan <zero|core|pulse> <theme> [--themes DIR]
       vela apply <zero|core|pulse> <theme> --state-dir DIR [--themes DIR]
       vela restore --state-dir DIR
       vela native <check|restore>
       vela launcher <zero|core|pulse> <theme> [--themes DIR]
       vela terminal <zero|core|pulse> <theme> [--themes DIR]
       vela select <zero|core|pulse> <theme> --state-dir DIR [--themes DIR]
       vela pick [--state-dir DIR] [--themes DIR]
       vela use <plan|launcher|terminal|peek [1..15]|wallpaper|apply> [--state-dir DIR] [--themes DIR]
       vela widgets [1..15] [--motion] [--force] [--state-dir DIR] [--themes DIR]
       vela widgets [1..15] [--force] --profile NAME [--state-dir DIR]
           For 'pick', 'use' and 'widgets': --state-dir DIR, then VELA_STATE_DIR, then $HOME/.vela.
       vela <status|doctor|undo> --state-dir DIR [--themes DIR]
       vela bar <on|off|reserve|expand|ip-on|ip-off|status>
       vela bar reload
       vela bar refresh [--check]
       vela bar fullscreen <enter|exit>
       vela bar fullscreen exit --force
       vela bar polling <zero|restore>
       vela bar workspaces <compact|restore>
       vela bar preview <zero|core|pulse> <abyss|forest|glacier|lunar|nocturne|nova|predator|silence|trench> [1..15]
       vela bar peek [1..15] [--theme NAME [--themes DIR]]
       vela wallpaper list
       vela wallpaper set <abyss|forest|glacier|lunar|nocturne|nova|predator|silence|trench>
       vela wallpaper preview <id|absolute-path>
       vela wallpaper import <absolute-path>";

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let Some(args) = args.iter().map(|s| s.to_str()).collect::<Option<Vec<_>>>() else {
        eprintln!("vela: arguments must be UTF-8");
        return ExitCode::FAILURE;
    };
    match run(&args) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("vela: {error}");
            ExitCode::FAILURE
        }
    }
}

fn profile(mode: &str) -> Result<(&'static str, bspwm::Geometry), String> {
    match mode {
        "zero" => Ok((
            "minimal; compact tiling",
            bspwm::Geometry {
                border_width: Some(0),
                window_gap: Some(4),
            },
        )),
        "core" => Ok((
            "baseline; original gap and borderless windows",
            bspwm::Geometry {
                border_width: Some(0),
                window_gap: None,
            },
        )),
        "pulse" => Ok((
            "visual; wider gaps and visible borders",
            bspwm::Geometry {
                border_width: Some(2),
                window_gap: Some(14),
            },
        )),
        _ => Err("unknown mode; expected zero, core or pulse".into()),
    }
}

fn run(args: &[&str]) -> CommandResult {
    if args == ["--help", "all"] {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    if args == ["menu"] || (args.is_empty() && studio::interactive()) {
        studio::menu()?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["system", options @ ..] = args {
        system::run(match options {
            [] => false,
            ["--preview"] => true,
            _ => return Err("Usage: vela system [--preview]".into()),
        })?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["glance", options @ ..] = args {
        if !options.is_empty() {
            return Err("Usage: vela glance".into());
        }
        studio::glance()?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["space", options @ ..] = args {
        space::run(options)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["recover", options @ ..] = args {
        recover::run(options)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["padding", action @ ..] = args {
        padding::run(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["fullscreen", action @ ..] = args {
        fullscreen::run(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["widget", action @ ..] = args {
        eww::run_widget(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["switcher", action @ ..] = args {
        eww::run_switcher(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["power", action @ ..] = args {
        eww::run_power(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["eww", action @ ..] = args {
        eww::run_eww(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["picom", action @ ..] = args {
        native::picom::run(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["measure", options @ ..] = args {
        let report = resources::measure(options, Path::new("/proc"), std::thread::sleep)?;
        print!("{report}");
        return Ok(ExitCode::SUCCESS);
    }
    if let ["switch", action @ ..] = args {
        switch::run(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["profile", action @ ..] = args {
        match action {
            ["list" | "show" | "save", ..] => studio::run(action)?,
            _ => switch::run_profile(action)?,
        }
        return Ok(ExitCode::SUCCESS);
    }
    if let ["native", action] = args {
        native::run(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["bar", action @ ..] = args {
        bar::run(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let ["wallpaper", action @ ..] = args {
        wallpaper::run(action)?;
        return Ok(ExitCode::SUCCESS);
    }
    let (command, dir) = match args {
        [command @ .., "--themes", dir] if !dir.is_empty() => (command, Path::new(dir)),
        _ => (args, theme::bundled_dir()),
    };
    if let ["widgets", options @ ..] = command {
        let flags = match options {
            [flags @ .., "--state-dir", _] => flags,
            _ => options,
        };
        if flags.contains(&"--profile") {
            if command.len() != args.len() {
                return Err(USAGE.into()); // named recipes only use bundled palettes
            }
            studio::widgets(options)?;
            return Ok(ExitCode::SUCCESS);
        }
    }
    if args == ["widgets"] {
        if let Some(recipe) = native::last_committed_recipe()? {
            bar::recipe_widgets(&recipe, 3, false)?;
            return Ok(ExitCode::SUCCESS);
        }
    }
    if matches!(command, ["use" | "widgets", ..]) {
        return use_saved(command, dir);
    }
    dispatch(command, dir)
}

fn default_state_dir() -> Result<String, String> {
    match env::var("VELA_STATE_DIR") {
        Ok(dir) if !dir.is_empty() => Ok(dir),
        Err(env::VarError::NotPresent) => {
            let home = env::var("HOME")
                .ok()
                .filter(|path| Path::new(path).is_absolute())
                .ok_or("provide --state-dir DIR or an absolute HOME")?;
            Ok(format!("{home}/.vela"))
        }
        _ => Err("VELA_STATE_DIR must be a nonempty UTF-8 path".into()),
    }
}

fn use_saved(args: &[&str], themes: &Path) -> CommandResult {
    let (action, dir) = match args {
        [action @ .., "--state-dir", dir] => (action, dir.to_string()),
        _ => (args, default_state_dir()?),
    };
    if dir.is_empty() {
        return Err("--state-dir requires a nonempty path".into());
    }
    let (mode, name) = state::current(Path::new(&dir))?;
    match action {
        ["use", app @ ("launcher" | "terminal" | "plan")] => {
            return dispatch(&[app, &mode, &name], themes);
        }
        ["use", "apply"] => return dispatch(&["apply", &mode, &name, "--state-dir", &dir], themes),
        ["use", "wallpaper"] => {
            theme::load(themes, &name)?;
            wallpaper::run(&["set", &name])?;
        }
        ["use", "peek", duration @ ..] if duration.len() <= 1 => {
            let seconds = duration.first().copied().unwrap_or("3");
            bar::show(&mode, seconds, theme::load(themes, &name)?)?;
        }
        ["widgets", options @ ..] => {
            bar::widgets(&mode, options, theme::load(themes, &name)?)?;
        }
        _ => return Err(USAGE.into()),
    }
    Ok(ExitCode::SUCCESS)
}

fn dispatch(command: &[&str], dir: &Path) -> CommandResult {
    match command {
        ["pick"] => {
            let target = default_state_dir()?;
            return state::run(command, Path::new(&target), dir);
        }
        [app @ ("launcher" | "terminal"), mode, name] => {
            apps::run(app, mode, name, dir)?;
        }
        ["list"] => {
            for name in theme::list(dir)? {
                println!("{name}");
            }
        }
        ["plan", mode, name] => {
            let (profile, geometry) = profile(mode)?;
            let palette = theme::load(dir, name)?;
            println!("VELA preview only");
            println!("Mode: {mode} ({profile})");
            println!("Theme: {name}");
            println!("Background: {}", palette.background);
            println!("Foreground: {}", palette.foreground);
            println!("bspwm.focused_border_color = {}", palette.accent);
            println!("bspwm.normal_border_color = {}", palette.bspwm_normal_border());
            match (geometry.border_width, geometry.window_gap) {
                (Some(width), Some(gap)) => {
                    println!("bspwm.border_width = {width}");
                    println!("bspwm.window_gap = {gap}");
                }
                (Some(width), None) => {
                    println!("bspwm.border_width = {width}");
                    println!("bspwm.window_gap = original value");
                }
                _ => println!("bspwm.border_width and window_gap = original values"),
            }
            println!("Preserve bar visibility, reserved space and IP visibility.");
        }
        ["apply", mode, name, "--state-dir", path] if !path.is_empty() => {
            let (_, geometry) = profile(mode)?;
            let palette = theme::load(dir, name)?;
            bspwm::run(Path::new(path), Some((palette, geometry)))?;
        }
        ["restore", "--state-dir", path] if !path.is_empty() => {
            bspwm::run(Path::new(path), None)?;
        }
        [action @ .., "--state-dir", path] if !path.is_empty() => {
            return state::run(action, Path::new(path), dir);
        }
        ["--help"] | ["-h"] => println!("{QUICK_HELP}"),
        _ => return Err(USAGE.into()),
    }
    Ok(ExitCode::SUCCESS)
}
