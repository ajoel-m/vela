use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

struct Session(PathBuf);

impl Session {
    fn new(label: &str) -> Self {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{label}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        for app in ["kitty", "rofi", "feh", "timeout", "polybar", "bspc"] {
            let file = dir.join(app);
            fs::write(
                &file,
                r#"#!/bin/sh
set -eu
app=${0##*/}
echo "$app" >> "$HOME/calls"
case "$app" in
    timeout)
        echo "$*" >> "$HOME/timers"
        echo "$2" >> "$HOME/durations"
        shift 2
        exec "$@" ;;
    bspc)
        printf '%s\n' "${NODE:-}"
        exit "${QUERY_STATUS:-0}" ;;
    polybar)
        if [ "$1" = --version ]; then echo "polybar ${VERSION:-3.7.2}"; exit; fi
        echo "$*" >> "$HOME/overlays"
        /bin/cat
        exit "${RESULT:-124}" ;;
    *) echo "$app $*" ;;
esac
"#,
            )
            .unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self(dir)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vela"));
        command
            .args(args)
            .env_clear()
            .env("PATH", &self.0)
            .env("HOME", &self.0)
            .env("VELA_STATE_DIR", &self.0);
        command
    }

    fn run(&self, args: &[&str], ok: bool) -> String {
        let result = self.command(args).output().unwrap();
        assert_eq!(result.status.success(), ok, "{args:?} {result:?}");
        String::from_utf8(result.stdout).unwrap()
    }

    fn select(&self, mode: &str, name: &str) {
        self.run(&["select", mode, name, "--state-dir", self.path()], true);
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn use_dispatches_just_one_action_without_overwriting_history() {
    let s = Session::new("daily");
    s.select("zero", "abyss");
    s.select("pulse", "predator");
    let state = s.0.join("vela.state");
    let before = fs::read(&state).unwrap();
    let plan = s.run(&["use", "plan"], true);
    assert_eq!(plan, s.run(&["plan", "pulse", "predator"], true));
    assert!(!s.0.join("calls").exists());
    let launcher = s.run(&["use", "launcher"], true);
    assert!(launcher.contains("-display-drun Applications"));
    assert!(launcher.contains("font: \"Sans 12\"") && launcher.contains("#F53948"));
    let terminal = s.run(&["use", "terminal"], true);
    assert!(terminal.contains("background=#100B0F"));
    assert!(terminal.contains("font_size=12"));
    assert!(terminal.contains("--override repaint_delay=16"));
    assert!(!terminal.contains("cursor_blink_interval="));
    let wallpaper = s.run(&["use", "wallpaper"], true);
    assert!(wallpaper.contains(concat!(
        "feh --no-fehbg --bg-fill ",
        env!("CARGO_MANIFEST_DIR"),
        "/assets/wallpapers/predator.png\n"
    )));
    assert!(wallpaper.contains("Wallpaper set: predator"));
    let calls = fs::read_to_string(s.0.join("calls")).unwrap();
    assert_eq!(calls, "rofi\nkitty\nfeh\n");
    assert_eq!(fs::read(state).unwrap(), before);
    s.run(&["undo", "--state-dir", s.path()], true);
    assert!(s.run(&["use", "plan"], true).contains("Theme: abyss"));
    let minimal = s.run(&["use", "terminal"], true);
    assert!(minimal.contains("--override cursor_blink_interval=0"));
    assert!(minimal.contains("--override repaint_delay=25"));
}

#[test]
fn fresh_shell_uses_home_state_and_trusted_assets_not_cwd() {
    let s = Session::new("fresh");
    let state = s.0.join(".vela");
    fs::create_dir(&state).unwrap();
    let saved = "VELA 1\nzero predator\ncore abyss\n";
    fs::write(state.join("vela.state"), saved).unwrap();
    let elsewhere = s.0.join("elsewhere");
    fs::create_dir_all(elsewhere.join("themes")).unwrap();
    fs::write(elsewhere.join("themes/predator.theme"), "not a palette").unwrap();
    let run = |args: &[&str]| {
        s.command(args)
            .env_remove("VELA_STATE_DIR")
            .current_dir(&elsewhere)
            .output()
            .unwrap()
    };
    let result = run(&["use", "wallpaper"]);
    assert!(result.status.success(), "{result:?}");
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(stdout.contains("Wallpaper set: predator"));
    assert!(stdout.contains(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/wallpapers/predator.png"
    )));
    let preview = run(&["use", "plan"]);
    assert!(String::from_utf8_lossy(&preview.stdout).contains("Mode: zero"));
    assert_eq!(fs::read_to_string(state.join("vela.state")).unwrap(), saved);
    let unsafe_home = s
        .command(&["use", "wallpaper"])
        .env_remove("VELA_STATE_DIR")
        .env("HOME", ".")
        .current_dir(&s.0)
        .output()
        .unwrap();
    assert!(!unsafe_home.status.success());
    assert_eq!(fs::read_to_string(s.0.join("calls")).unwrap(), "feh\n");
}

#[test]
fn explicit_state_works_from_an_unrelated_directory() {
    let s = Session::new("explicit-cwd");
    s.select("core", "abyss");
    let result = s
        .command(&["use", "wallpaper", "--state-dir", s.path()])
        .env_remove("VELA_STATE_DIR")
        .current_dir(&s.0)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout).contains("Wallpaper set: abyss"));
}

#[test]
fn saved_peek_changes_geometry_but_preserves_privacy_and_timeout() {
    let s = Session::new("peek-saved");
    for (mode, width) in [("zero", 150), ("core", 180), ("pulse", 300)] {
        s.select(mode, "abyss");
        let config = s.run(&["use", "peek", "4"], true);
        assert!(config.contains(&format!("width = {width}\n")));
        assert!(config.contains("override-redirect = true"));
        assert!(config.contains("enable-struts = false"));
        assert!(config.contains("%H:%M"));
        assert_eq!(config.contains("%Y-%m-%d"), mode == "pulse");
        assert_eq!(config.contains("border-left-color = #86C9F5"), mode == "zero");
        assert_eq!(config.contains("border-color = #365372"), mode == "core");
        assert_eq!(config.contains("border-color = #86C9F5"), mode == "pulse");
        assert!(!config.contains("network") && !config.contains("script"));
        if mode == "core" {
            assert_eq!(config, s.run(&["bar", "peek", "4"], true));
        }
    }
    s.run(&["use", "peek"], true);
    let durations = fs::read_to_string(s.0.join("durations")).unwrap();
    assert_eq!(durations.matches("4s").count(), 4);
    assert!(durations.ends_with("3s\n"));
}

#[test]
fn widgets_use_only_the_saved_profile_and_a_supervised_private_overlay() {
    let s = Session::new("widgets");
    for mode in ["zero", "core", "pulse"] {
        s.select(mode, "predator");
        let state = s.0.join("vela.state");
        let before = fs::read(&state).unwrap();
        let config = s.run(&["widgets", "15"], true);
        assert_eq!(fs::read(state).unwrap(), before);
        for required in [
            "[bar/widgets]",
            "override-redirect = true",
            "enable-struts = false",
            "enable-ipc = false",
            "background = #100B0F",
            "#F53948",
            "type = internal/date",
            "%H:%M",
        ] {
            assert!(config.contains(required), "{mode}: missing {required}");
        }
        for forbidden in [
            "@", "script", "network", "include", "exec", "click-", "bspc", "%S", "ramp-",
        ] {
            assert!(!config.contains(forbidden), "{mode}: found {forbidden}");
        }
        assert_eq!(config.contains("%Y-%m-%d"), mode != "zero");
        if mode == "zero" {
            assert!(config.contains("interval = 60\n"));
            assert!(!config.contains("BAT"));
        }
        for resource in [
            "modules-center = clock cpu ram",
            "internal/cpu",
            "internal/memory",
            "label = %percentage%%",
            "label = %percentage_used%%",
        ] {
            assert_eq!(config.contains(resource), mode == "pulse");
        }
    }
    let read = |file| fs::read_to_string(s.0.join(file)).unwrap();
    let calls = "timeout\nbspc\ntimeout\npolybar\ntimeout\npolybar\n";
    assert_eq!(read("calls"), calls.repeat(3));
    assert_eq!(read("durations"), "1s\n2s\n15s\n".repeat(3));
    assert_eq!(read("overlays"), "-c /dev/stdin widgets\n".repeat(3));
}

#[test]
fn legacy_widget_theme_directory_can_be_named_like_a_profile_flag() {
    let s = Session::new("widget-legacy-flag-path");
    s.select("zero", "abyss");
    let themes = s.0.join("--profile");
    fs::create_dir(&themes).unwrap();
    fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/themes/abyss.theme"),
        themes.join("abyss.theme"),
    )
    .unwrap();
    let result = s
        .command(&["widgets", "--force", "--themes", "--profile"])
        .current_dir(&s.0)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let ini = String::from_utf8(result.stdout).unwrap();
    assert!(ini.contains("modules-center = clock"));
}

#[test]
fn fullscreen_widgets_skip_polybar_after_one_bounded_query() {
    let s = Session::new("widgets-fullscreen");
    for (mode, id) in [("zero", "0x0040000A"), ("core", "12"), ("pulse", "0Xf")] {
        s.select(mode, "abyss");
        let result = s.command(&["widgets", "4", "--motion"]).env("NODE", id).output().unwrap();
        assert!(result.status.success());
        let notice = String::from_utf8(result.stdout).unwrap();
        assert!(notice.contains("fullscreen") && notice.contains("--force"), "{notice}");
        assert!(!notice.contains(id));
    }
    let timers = fs::read_to_string(s.0.join("timers")).unwrap();
    assert_eq!(
        timers,
        "--kill-after=1s 1s bspc query -N -n focused.fullscreen\n".repeat(3)
    );
    assert_eq!(fs::read_to_string(s.0.join("calls")).unwrap(), "timeout\nbspc\n".repeat(3));
    assert!(!s.0.join("overlays").exists());
}

#[test]
fn forced_widgets_and_peeks_do_not_query_bspwm() {
    let s = Session::new("widgets-force");
    s.select("pulse", "predator");
    for args in [
        &["widgets", "--force"][..],
        &["widgets", "--motion", "--force"],
        &["widgets", "5", "--force", "--motion"],
        &["bar", "peek"],
        &["use", "peek"],
    ] {
        let result = s.command(args).env("NODE", "0x1").output().unwrap();
        assert!(result.status.success(), "{args:?}: {result:?}");
        let ini = String::from_utf8(result.stdout).unwrap();
        assert!(ini.contains("enable-struts = false"));
        assert_eq!(ini.contains("<ramp-load>"), args.contains(&"--motion"));
    }
    assert!(!fs::read_to_string(s.0.join("calls")).unwrap().contains("bspc"));
}

#[test]
fn widgets_still_open_if_fullscreen_cannot_be_confirmed() {
    let s = Session::new("widgets-fallback");
    s.select("core", "abyss");
    for (node, status) in [
        ("", "1"),
        ("0x1", "124"),
        ("0", "0"),
        ("0x00000000", "0"),
        ("0x1\n0x2", "0"),
        ("+3", "0"),
        ("0x100000000", "0"),
        ("not a node", "0"),
    ] {
        let result = s.command(&["widgets"])
            .env("NODE", node)
            .env("QUERY_STATUS", status)
            .output()
            .unwrap();
        assert!(result.status.success());
        assert!(String::from_utf8_lossy(&result.stdout).contains("[bar/widgets]"), "{node}");
    }
    fs::remove_file(s.0.join("bspc")).unwrap();
    assert!(s.run(&["widgets"], true).contains("[bar/widgets]"));
}

#[test]
fn motion_is_optional_per_invocation_and_only_in_pulse() {
    let s = Session::new("motion");
    for mode in ["zero", "core", "pulse"] {
        s.select(mode, "abyss");
        let config = s.run(&["widgets", "--motion"], true);
        assert_eq!(config.contains("%H:%M:%S"), mode == "pulse");
        assert_eq!(config.contains("<ramp-load>"), mode == "pulse");
        if mode == "pulse" {
            assert!(config.contains("ramp-load-0"));
            assert!(config.contains("#86C9F5"));
        }
        let quiet = s.run(&["widgets"], true);
        assert!(!quiet.contains("%S") && !quiet.contains("ramp-"));
    }
    assert!(s.run(&["widgets", "1", "--motion"], true).contains("%S"));
    let durations = fs::read_to_string(s.0.join("durations")).unwrap();
    assert_eq!(durations.matches("3s\n").count(), 6);
    assert!(durations.ends_with("1s\n"));
}

#[test]
fn widgets_reject_old_polybar_and_propagate_startup_failure() {
    let s = Session::new("widgets-errors");
    s.select("pulse", "predator");
    let old = s.command(&["widgets"]).env("VERSION", "3.6.3").output().unwrap();
    assert!(!old.status.success());
    assert!(!s.0.join("overlays").exists());
    let error = s.command(&["widgets"]).env("RESULT", "1").output().unwrap();
    assert!(!error.status.success());
    assert!(String::from_utf8_lossy(&error.stderr).contains("widgets failed"));
}

#[test]
fn invalid_requests_and_missing_or_corrupt_state_never_launch_anything() {
    let s = Session::new("invalid-daily");
    s.run(&["widgets"], false);
    s.run(&["use", "launcher"], false);
    s.select("core", "abyss");
    let missing = s
        .command(&["use", "launcher"])
        .env_remove("VELA_STATE_DIR")
        .output()
        .unwrap();
    assert!(!missing.status.success());
    s.run(&["status"], false);
    s.run(&["select", "zero", "abyss"], false);
    s.run(&["use", "peek", "0"], false);
    s.run(&["use", "peek", "16"], false);
    s.run(&["use", "peek", "3", "other"], false);
    s.run(&["widgets", "0"], false);
    s.run(&["widgets", "16", "--motion"], false);
    s.run(&["widgets", "2", "--unknown"], false);
    s.run(&["widgets", "--motion", "--motion"], false);
    s.run(&["widgets", "--force", "--force"], false);
    s.run(&["widgets", "--force", "--motion", "--force"], false);
    s.run(&["widgets", "0", "--force"], false);
    s.run(&["widgets", "--motion", "4"], false);
    s.run(&["use", "bar", "ip-on"], false);
    s.run(&["use", "wallpaper", "--themes", s.path()], false);
    s.run(&["use", "terminal", "--state-dir", ""], false);
    fs::write(s.0.join("vela.state"), "VELA 1\npulse ../bad\n").unwrap();
    s.run(&["widgets", "--motion"], false);
    s.run(&["use", "terminal"], false);
    assert!(!s.0.join("calls").exists());
}

#[test]
fn explicit_directory_overrides_environment_and_loads_custom_theme() {
    let s = Session::new("dir-env");
    let other = Session::new("dir-explicit");
    s.select("zero", "abyss");
    fs::copy("themes/silence.theme", other.0.join("ink.theme")).unwrap();
    let options = ["--state-dir", other.path(), "--themes", other.path()];
    let mut select = vec!["select", "core", "ink"];
    select.extend(options);
    s.run(&select, true);
    let mut plan = vec!["use", "plan"];
    plan.extend(options);
    let preview = s.run(&plan, true);
    assert!(preview.contains("Mode: core") && preview.contains("Theme: ink"));
    plan[1] = "wallpaper";
    s.run(&plan, false);
    assert!(!s.0.join("calls").exists());
    let mut widgets = vec!["widgets", "5", "--motion"];
    widgets.extend(options);
    let config = s.run(&widgets, true);
    assert!(config.contains("background = #040405"));
    assert!(config.contains("%Y-%m-%d") && !config.contains("%S"));
    assert!(s.run(&["use", "plan"], true).contains("Theme: abyss"));
}
