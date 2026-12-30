mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};

const ORIGINAL: [&str; 4] = ["#123456", "#334455", "1", "12"];
const KEYS: [&str; 4] = [
    "focused_border_color",
    "normal_border_color",
    "border_width",
    "window_gap",
];

struct Session(PathBuf);

impl Session {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        for (key, value) in KEYS.into_iter().zip(ORIGINAL) {
            fs::write(dir.join(key), format!("{value}\n")).unwrap();
        }
        let fake = dir.join("bspc");
        fs::write(
            &fake,
            r#"#!/bin/sh
set -eu
echo "$*" >> "$HOME/log"
[ "$1" = config ]
case "$2" in
  focused_border_color|normal_border_color|border_width|window_gap) ;;
  *) exit 9 ;;
esac
if [ "$#" = 2 ]; then
  if [ "$FAIL" = readiness ]; then
    for path in "$HOME/.vela/native.lock" "$HOME/.vela/vela.bspwm.lock" "$HOME/.vela/vela.state.tmp"; do
      [ ! -e "$path" ] || exit 8
    done
  fi
  read -r value < "$HOME/$2"
  echo "$value"
  exit
fi
[ "$#" = 3 ]
[ -s "$HOME/vela.bspwm.backup" ] || [ -s "$HOME/.vela/vela.bspwm.backup" ]
if [ "$FAIL" = "ignore-$2" ]; then exit 0; fi
echo "$3" > "$HOME/$2"
if [ "$2" = window_gap ]; then
  case "$FAIL" in
    component) echo busy > "$HOME/.config/polybar/current.vela-$PPID.tmp" ;;
    early) echo manual >> "$HOME/.config/picom/picom.conf" ;;
  esac
fi
if [ "$FAIL" = "$2" ] && [ ! -e "$HOME/failed" ]; then
  : > "$HOME/failed"
  exit 1
fi
"#,
        )
        .unwrap();
        fs::set_permissions(fake, fs::Permissions::from_mode(0o700)).unwrap();
        Self(dir)
    }

    fn run(&self, args: &[&str], fail: &str, ok: bool) {
        let result = Command::new(env!("CARGO_BIN_EXE_vela"))
            .args(args)
            .arg("--state-dir")
            .arg(&self.0)
            .env_clear()
            .env("PATH", &self.0)
            .env("HOME", &self.0)
            .env("FAIL", fail)
            .output()
            .unwrap();
        assert_eq!(result.status.success(), ok, "{args:?}: {result:?}");
    }

    fn values(&self) -> [String; 4] {
        KEYS.map(|key| fs::read_to_string(self.0.join(key)).unwrap().trim().into())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn modes_share_the_original_baseline_until_restore() {
    let s = Session::new("modes");
    let backup = s.0.join("vela.bspwm.backup");
    s.run(&["apply", "zero", "abyss"], "", true);
    assert_eq!(s.values(), ["#86C9F5", "#365372", "0", "4"]);
    let saved = fs::read(&backup).unwrap();
    s.run(&["apply", "pulse", "predator"], "", true);
    assert_eq!(s.values(), ["#F53948", "#D8DCE3", "2", "14"]);
    s.run(&["apply", "core", "silence"], "", true);
    assert_eq!(s.values(), ["#EE3E4D", "#29292F", "0", "12"]);
    assert_eq!(fs::read(&backup).unwrap(), saved);
    s.run(&["restore"], "", true);
    assert_eq!(s.values(), ORIGINAL);
    assert!(!backup.exists());
    s.run(&["restore"], "", false);
}

#[test]
fn partial_apply_and_restore_roll_back_to_pre_call_values() {
    for action in [&["apply", "pulse", "predator"][..], &["restore"]] {
        let s = Session::new("rollback");
        s.run(&["apply", "zero", "abyss"], "", true);
        let before = s.values();
        s.run(action, "border_width", false);
        assert!(s.0.join("failed").exists());
        assert_eq!(s.values(), before);
        s.run(&["restore"], "", true);
        assert_eq!(s.values(), ORIGINAL);
    }
}

#[test]
fn detects_unapplied_writes_and_rejects_invalid_live_values() {
    let s = Session::new("readback");
    s.run(&["apply", "pulse", "abyss"], "ignore-window_gap", false);
    assert_eq!(s.values(), ORIGINAL);
    s.run(&["restore"], "", true);
    fs::write(s.0.join("window_gap"), "broken\n").unwrap();
    s.run(&["apply", "zero", "abyss"], "", false);
    assert!(!s.0.join("vela.bspwm.backup").exists());
}

#[test]
fn rejects_invalid_requests_locks_and_untrusted_backups_before_contact() {
    let s = Session::new("blocked");
    let backup = s.0.join("vela.bspwm.backup");
    let lock = s.0.join("vela.bspwm.lock");
    let apply = ["apply", "zero", "abyss"];
    s.run(&["apply", "bad", "abyss"], "", false);
    s.run(&["apply", "zero", "../abyss"], "", false);
    fs::write(&lock, "busy").unwrap();
    s.run(&apply, "", false);
    assert_eq!(fs::read_to_string(&lock).unwrap(), "busy");
    fs::remove_file(&lock).unwrap();
    symlink(s.0.join("window_gap"), &backup).unwrap();
    s.run(&apply, "", false);
    fs::remove_file(&backup).unwrap();
    fs::write(&backup, "VELA BSPWM 1\n#123456\n#332255\n2\n999999999\n").unwrap();
    s.run(&apply, "", false);
    s.run(&["restore"], "", false);
    assert!(!s.0.join("log").exists());
}

#[test]
fn saved_apply_uses_the_same_backup_without_changing_selection() {
    let s = Session::new("apply-saved");
    s.run(&["select", "pulse", "predator"], "", true);
    let state = s.0.join("vela.state");
    let before = fs::read(&state).unwrap();
    s.run(&["use", "apply"], "", true);
    assert_eq!(s.values(), ["#F53948", "#D8DCE3", "2", "14"]);
    assert_eq!(fs::read(state).unwrap(), before);
    s.run(&["restore"], "", true);
    assert_eq!(s.values(), ORIGINAL);
}

const STARTUP: &str = ".config/bspwm/wallpapers/parrot-night-forest-feathers.png";

impl Session {
    fn desktop(name: &str) -> Self {
        let s = Self::new(name);
        common::native_files(&s.0);
        let feh = s.0.join("feh");
        fs::write(
            &feh,
            r#"#!/bin/sh
set -eu
[ "$#" = 3 ] && [ "$1" = --no-fehbg ] && [ "$2" = --bg-fill ] || exit 7
[ -f "$3" ]
echo "${3##*/}" > "$HOME/wallpaper"
if [ "${3##*/}" = silence.png ]; then
  case "$FAIL" in
    edit) echo manual >> "$HOME/.config/polybar/current.ini" ;;
    backup) echo manual >> "$HOME/.vela/picom.backup" ;;
    save) /bin/rm "$HOME/.vela/vela.state.tmp" ;;
    cleanup) /bin/rm "$HOME/.vela/native.lock" ;;
  esac
fi
if [ "$FAIL" = journal ] && [ "${3##*/}" = silence.png ]; then
  echo busy > "$HOME/.vela/native.vela-$PPID.tmp"
  echo "$PPID" > "$HOME/blocked"
fi
[ "$FAIL" != "${3##*/}" ]
"#,
        )
        .unwrap();
        fs::set_permissions(feh, fs::Permissions::from_mode(0o700)).unwrap();
        s
    }

    fn switch(&self, args: &[&str], fail: &str, ok: bool) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .env("FAIL", fail)
            .arg("switch")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok, "{args:?}: {output:?}");
        if !ok {
            assert!(output.stdout.is_empty());
        }
        String::from_utf8(output.stderr).unwrap()
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn colors(&self) -> [String; 3] {
        ["rofi/themes/nord.rasi", "kitty/bspwm.conf", "polybar/colors.ini"]
            .map(|file| self.read(&format!(".config/{file}")))
    }
}

const PICOM: &str = ".config/picom/picom.conf";
const POLLING: &str = ".config/polybar/current.ini";
const COMPONENTS: [&str; 2] = [".vela/picom.backup", ".vela/polybar-polling.backup"];
const ZERO_LAYOUT: &str = "[bar/main]\r\n[bar/top]\r\ninherit = bar/main\r\nwidth = 25%\r\n\
    modules-center = cpu ram brightness alsa battery network  \r\n\
    [bar/secondary]\r\nmodules-center = date\r\n[bar/terciary]\r\nmodules-center = ethernet_status\r\n\
    [module/date]\r\ntype = internal/date\r\ninterval = 1.0\r\n\
    time = %k : %M\r\ndate = %b %e\r\nformat = <label>\r\nlabel = %date%  |  %time% \r\n";

impl Session {
    fn full(label: &str) -> Self {
        let s = Self::desktop(label);
        fs::create_dir(s.0.join(".config/picom")).unwrap();
        fs::write(
            s.0.join(PICOM),
            "shadow = false; fading = true; corner-radius = 15.0;\n\
             active-opacity = 1.0; inactive-opacity = 0.8; frame-opacity = 0.5;\n\
             opacity-rule = [ \"90:class_g != 'Rofi'\" ];\n",
        )
        .unwrap();
        fs::write(
            s.0.join(POLLING),
            "[module/cpu]\ntype = internal/cpu\ninterval = 1\n\
             [module/ram]\ntype = internal/memory\ninterval = 2\n",
        )
        .unwrap();
        s
    }

    fn components(&self) -> [String; 2] {
        [self.read(PICOM), self.read(POLLING)]
    }

    fn command(&self, args: &[&str]) {
        let output = Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }
}

#[test]
fn profile_preserves_hidden_and_expanded_modes_on_apply_and_restore() {
    for mode in ["hidden", "expanded"] {
        let s = Session::full(mode);
        fs::create_dir(s.0.join(".cache")).unwrap();
        let path = s.0.join(".cache/bspwm-polybar-mode");
        let contents = format!("{mode}\n");
        fs::write(&path, &contents).unwrap();
        let original = (s.colors(), s.components(), s.values());
        let command = |args: &[&str]| {
            let result = profile_command(&s, args);
            assert!(result.status.success(), "{result:?}");
            assert!(String::from_utf8_lossy(&result.stdout).contains(&format!("bar refresh skipped: controller mode is {mode}")));
            assert_eq!(fs::read_to_string(&path).unwrap(), contents);
        };
        command(&["core", "abyss"]);
        assert_ne!(s.colors(), original.0);
        assert_eq!(s.read(".vela/vela.state"), "VELA 1\ncore abyss\n");
        command(&["--restore"]);
        assert_eq!((s.colors(), s.components(), s.values()), original);
        assert_eq!(fs::read_dir(s.0.join(".cache")).unwrap().count(), 1);
    }
}

fn profile_command(s: &Session, args: &[&str]) -> process::Output {
    Command::new(env!("CARGO_BIN_EXE_vela"))
        .env_clear()
        .env("HOME", &s.0)
        .env("PATH", &s.0)
        .env("FAIL", "")
        .arg("profile")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn zero_profile_updates_the_essential_bar_and_accepts_legacy_backups() {
    let s = Session::full("zero-essential");
    let file = s.0.join(POLLING);
    let original = ZERO_LAYOUT.to_owned() + &s.read(POLLING);
    fs::write(&file, &original).unwrap();
    fs::create_dir(s.0.join(".cache")).unwrap();
    let mode = ".cache/bspwm-polybar-mode";
    fs::write(s.0.join(mode), "expanded\n").unwrap();
    let legacy = original.replace("interval = 1\n", "interval = 5\n")
        .replace("interval = 2\n", "interval = 5\n");
    let backup = format!("VELA POLLING 1\n{original}");
    fs::write(s.0.join(COMPONENTS[1]), &backup).unwrap();
    fs::set_permissions(s.0.join(COMPONENTS[1]), std::fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&file, &legacy).unwrap();
    let expected = legacy.replace("cpu ram brightness alsa battery network", "brightness alsa battery")
        .replace("interval = 1.0\r\n", "interval = 5\r\n");
    let run = |args: &[&str]| {
        let result = profile_command(&s, args);
        assert!(result.status.success(), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stdout).contains("refresh skipped: controller mode is expanded"));
        assert_eq!(s.read(mode), "expanded\n");
        assert_eq!(s.read(COMPONENTS[1]), backup);
    };
    run(&["zero", "abyss"]);
    assert_eq!(s.read(POLLING), expected);
    s.command(&["bar", "polling", "zero"]);
    assert_eq!(s.read(POLLING), expected);
    let manual = expected.replace("width = 25%", "width = 24%");
    fs::write(&file, &manual).unwrap();
    let log = s.read("log");
    assert!(!profile_command(&s, &["core", "abyss"]).status.success());
    assert_eq!(s.read("log"), log);
    assert_eq!(s.read(POLLING), manual);
    fs::write(&file, &expected).unwrap();

    run(&["core", "abyss"]);
    assert_eq!(s.read(POLLING), original);
    run(&["zero", "abyss"]);
    run(&["--restore"]);
    assert_eq!(s.read(POLLING), original);
    assert_eq!(s.values(), ORIGINAL);
    run(&["zero", "abyss"]);
    s.command(&["bar", "polling", "restore"]);
    assert_eq!(s.read(POLLING), original);
    assert!(!s.0.join(COMPONENTS[1]).exists());
}

#[test]
fn zero_profile_keeps_second_precision_clocks_and_rejects_ambiguous_top() {
    let s = Session::full("zero-ambiguity");
    let file = s.0.join(POLLING);
    let original = ZERO_LAYOUT.to_owned() + &s.read(POLLING);
    for ambiguous in [
        format!("{original}\n[bar/top]\n"),
        original.replace("inherit = bar/main", "inherit = bar/main\r\nmodules-left = cpu"),
        original.replace("width = 25%", "width = 25%\r\nmodules-center = network"),
    ] {
        fs::write(&file, &ambiguous).unwrap();
        assert!(!profile_command(&s, &["zero", "abyss"]).status.success());
        assert_eq!(s.read(POLLING), ambiguous);
        assert!(!s.0.join(COMPONENTS[1]).exists());
        assert!(!s.0.join("log").exists());
    }
    for (alternate, expected_interval) in [
        ("time-alt = %H:%M:%S", "1.0"),
        ("date-alt = %Y-%m-%d %H:%M:%S", "1.0"),
        ("time-alt = ${clock.alternate}", "1.0"),
        ("time-alt = %H:%M", "5"),
    ] {
        let config = original.replace("time = %k : %M\r\n", &format!("time = %k : %M\r\n{alternate}\r\n"));
        fs::write(&file, &config).unwrap();
        s.switch(&["zero", "abyss", "--full"], "", true);
        let current = s.read(POLLING);
        assert!(current.contains(&format!("interval = {expected_interval}\r\n")));
        assert!(current.contains(alternate));
        assert!(current.contains("modules-center = brightness alsa battery  \r\n"));
        s.command(&["bar", "polling", "restore"]);
        assert_eq!(s.read(POLLING), config);
    }
}

#[test]
fn profile_preserves_opaque_fullscreen_recovery_and_reports_committed_refresh_errors() {
    let s = Session::full("profile-refresh");
    let original = (s.colors(), s.components(), s.values());
    for args in [&[][..], &["--restore", "--full"], &["core", "abyss", "--reload-bars"], &["core", "unknown"]] {
        assert!(!profile_command(&s, args).status.success());
    }
    assert!(!s.0.join("log").exists());
    let recovery = ".vela/bar-fullscreen.state";
    fs::write(s.0.join(recovery), b"malformed\0").unwrap();
    let pending = profile_command(&s, &["core", "abyss"]);
    assert!(pending.status.success(), "{pending:?}");
    assert!(String::from_utf8_lossy(&pending.stdout).contains("fullscreen recovery is pending"));
    assert_eq!(fs::read(s.0.join(recovery)).unwrap(), b"malformed\0");
    fs::remove_file(s.0.join(recovery)).unwrap();

    fs::create_dir(s.0.join(".cache")).unwrap();
    let mode = ".cache/bspwm-polybar-mode";
    fs::write(s.0.join(mode), "normal\ninvalid\n").unwrap();
    let unsafe_mode = profile_command(&s, &["core", "silence"]);
    assert!(!unsafe_mode.status.success());
    let stderr = String::from_utf8_lossy(&unsafe_mode.stderr);
    assert!(stderr.contains("Profile applied") && stderr.contains("controller mode"), "{stderr}");
    assert!(s.read(".vela/vela.state").starts_with("VELA 1\ncore silence\n"));
    assert_eq!(s.read(mode), "normal\ninvalid\n");

    // An absent mode defaults to normal, but the isolated session has no DISPLAY.
    fs::remove_file(s.0.join(mode)).unwrap();
    let no_display = profile_command(&s, &["--restore"]);
    assert!(!no_display.status.success());
    let stderr = String::from_utf8_lossy(&no_display.stderr);
    assert!(stderr.contains("Profile restored")
        && stderr.contains("bar refresh unavailable")
        && stderr.contains("local DISPLAY"), "{stderr}");
    assert_eq!((s.colors(), s.components(), s.values()), original);
    assert!(!s.0.join(".vela/native.lock").exists());
    assert!(!s.0.join(".vela/vela.state.tmp").exists());
    assert!(!s.0.join(".vela/vela.bspwm.lock").exists());
}

#[test]
fn readiness_checks_explicit_and_saved_profiles_without_writing() {
    let s = Session::full("readiness");
    let original = (s.colors(), s.components(), s.values());
    let state = s.0.join(".vela/vela.state");
    s.switch(&["--full", "--check"], "", false);
    s.switch(&["core", "abyss", "--full", "--check"], "readiness", true);
    assert_eq!(fs::read_dir(s.0.join(".vela")).unwrap().count(), 0);
    let saved = "VELA 1\npulse predator\n";
    fs::write(&state, saved).unwrap();
    s.switch(&["--full", "--check"], "readiness", true);
    s.switch(&["--full", "--motion", "--check"], "readiness", true);
    assert_eq!(fs::read_dir(s.0.join(".vela")).unwrap().count(), 1);
    assert_eq!(fs::read_to_string(state).unwrap(), saved);
    assert!(!s.0.join("wallpaper").exists());
    assert_eq!((s.colors(), s.components(), s.values()), original);
    let expected: Vec<_> = KEYS.iter().map(|key| format!("config {key}")).collect();
    assert!(s.read("log").lines().eq(expected.iter().cycle().take(12).map(String::as_str)));
}

#[test]
fn readiness_refuses_invalid_flags_locks_files_and_backups() {
    let s = Session::full("readiness-refusals");
    let check = ["core", "abyss", "--full", "--check"];
    for args in [
        &["--check"][..],
        &["--restore", "--full", "--check"],
        &["core", "abyss", "--full", "--motion", "--check"],
        &["core", "unknown", "--full", "--check"],
    ] {
        s.switch(args, "", false);
    }
    for path in [
        ".vela/vela.state", ".vela/vela.state.tmp", ".vela/native.lock", ".vela/vela.bspwm.lock",
        ".vela/native.backup", ".vela/vela.bspwm.backup", COMPONENTS[0], COMPONENTS[1],
    ] {
        let path = s.0.join(path);
        fs::write(&path, "invalid").unwrap();
        s.switch(&check, "", false);
        assert_eq!(fs::read_to_string(&path).unwrap(), "invalid");
        fs::remove_file(path).unwrap();
    }
    for path in [PICOM, POLLING, ".config/polybar/colors.ini"] {
        let original = s.read(path);
        fs::write(s.0.join(path), "invalid").unwrap();
        s.switch(&check, "", false);
        assert_eq!(s.read(path), "invalid");
        fs::write(s.0.join(path), original).unwrap();
    }
    let feh = s.0.join("feh");
    fs::set_permissions(&feh, fs::Permissions::from_mode(0o600)).unwrap();
    s.switch(&check, "", false);
    fs::set_permissions(&feh, fs::Permissions::from_mode(0o700)).unwrap();
    let dir = s.0.join(".vela");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    s.switch(&check, "", false);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!s.0.join("log").exists());
    fs::write(s.0.join("window_gap"), "unsupported\n").unwrap();
    s.switch(&check, "readiness", false);
    assert!(s.read("log").lines().all(|line| line.split_whitespace().count() == 2));
    assert!(!s.0.join("wallpaper").exists());
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
}

#[test]
fn readiness_reuses_valid_backups_and_rejects_a_conflicting_edit() {
    let s = Session::full("readiness-existing");
    s.switch(&["zero", "abyss", "--full"], "", true);
    let candidate = ["core", "predator", "--full", "--check"];
    let paths = [
        ".vela/native.backup", ".vela/vela.bspwm.backup", ".vela/vela.state",
        COMPONENTS[0], COMPONENTS[1], PICOM, POLLING, "wallpaper",
    ];
    let before = paths.map(|path| s.read(path));
    let values = s.values();
    s.switch(&candidate, "readiness", true);
    assert_eq!(paths.map(|path| s.read(path)), before);
    assert_eq!(s.values(), values);
    let edit = s.read(POLLING).replace("interval = 5", "interval = 7");
    fs::write(s.0.join(POLLING), &edit).unwrap();
    let log = s.read("log");
    s.switch(&candidate, "readiness", false);
    assert_eq!(s.read("log"), log);
    assert_eq!(s.read(POLLING), edit);
    assert_eq!(s.read(COMPONENTS[1]), before[4]);
}

#[test]
fn full_switch_styles_named_roles_without_replacing_the_bar_layout() {
    let s = Session::full("full-bar");
    let path = s.0.join(".config/polybar/colors.ini");
    let original = "[color]\r\nbg = #F00D1017\r\nfg = #FFFFFF\r\nac = #FFEEDD\r\n\
                    ; keep this\r\nwhite=#AAAAAA\r\nred = #FF0000\r\nblue= #0000FF\r\n\
                    gray = #D0888888\r\n[other]\r\nred = #123456";
    fs::write(&path, original).unwrap();
    let layout = s.read(POLLING);
    s.switch(&["zero", "abyss"], "", true);
    assert!(s.colors()[2].ends_with(original.split_once("; ").unwrap().1));

    s.switch(&["pulse", "predator", "--full"], "", true);
    let styled = s.colors()[2].clone();
    assert_eq!(styled,
        "[color]\r\nbg = #F00D0D10\r\nfg = #FFF1E8\r\nac = #FFCE65\r\n\
         ; keep this\r\nwhite=#C6A4B6\r\nred = #FF7A8B\r\nblue= #67F1D8\r\n\
         gray = #D0DFBBBC\r\n[other]\r\nred = #123456"
    );
    assert_eq!(s.read(POLLING), layout);
    s.switch(&["core", "abyss"], "", true);
    let plain = s.colors()[2].clone();
    assert!(plain.contains("bg = #F0091624\r\n"));
    assert!(plain.ends_with(styled.split_once("; ").unwrap().1));
    s.switch(&["--full"], "", true);
    let core = s.colors()[2].clone();
    assert!(core.contains("red = #86C9F5\r\n"));
    let manual = core.replace("#86C9F5", "#AABBCC");
    fs::write(&path, &manual).unwrap();
    s.switch(&["--restore", "--full"], "", false);
    assert_eq!(s.colors()[2], manual);
    fs::write(&path, core).unwrap();
    s.switch(&["--restore", "--full"], "", true);
    assert_eq!(s.colors()[2], original);
}

#[test]
fn full_switch_rejects_ambiguous_roles_before_geometry_but_plain_ignores_them() {
    let s = Session::full("bad-roles");
    let path = s.0.join(".config/polybar/colors.ini");
    let original = s.colors()[2].clone();
    for suffix in ["red=#123456\nred=#456789\n", "white=not-a-color\n"] {
        fs::write(&path, format!("{original}{suffix}")).unwrap();
        s.switch(&["pulse", "silence", "--full"], "", false);
        assert!(!s.0.join("log").exists());
        assert!(!s.0.join(".vela/native.backup").exists());
    }
    s.switch(&["core", "abyss"], "", true);
    assert!(s.colors()[2].ends_with("white=not-a-color\n"));
    s.switch(&["--restore"], "", true);
}

#[test]
fn full_switch_uses_first_component_backups_and_is_not_sticky() {
    let s = Session::full("full");
    let baseline = s.components();
    let colors = s.colors();
    s.command(&["picom", "zero"]);
    s.command(&["bar", "polling", "zero"]);
    let zero = s.components();
    let backups = COMPONENTS.map(|name| s.read(name));
    s.switch(&["pulse", "predator", "--full"], "", true);
    assert!(s.read(PICOM).contains("shadow = true; fading = false;"));
    assert_eq!(s.read(POLLING), baseline[1]);
    s.switch(&["--full", "--motion"], "", true);
    assert!(s.read(PICOM).contains("shadow = true; fading = true;"));
    let motion = s.components();
    s.switch(&["zero", "abyss"], "", true);
    assert_eq!(s.components(), motion);
    s.switch(&["--full"], "", true);
    assert_eq!(s.components(), zero);
    s.switch(&["core", "silence", "--full"], "", true);
    let core_picom = s.read(PICOM);
    assert!(core_picom.contains("fading = false;"), "{core_picom}");
    assert!(core_picom.contains("inactive-opacity = 0.7;"), "{core_picom}");
    assert!(core_picom.contains("frame-opacity = 1.0;"), "{core_picom}");
    assert!(core_picom.contains("inactive-opacity-override = false;"), "{core_picom}");
    assert!(core_picom.contains("100:class_g = 'eww'"), "{core_picom}");
    assert!(core_picom.contains("90:focused &&"), "{core_picom}");
    assert!(!core_picom.contains("90:class_g != 'Rofi'"), "{core_picom}");
    assert_eq!(s.read(POLLING), baseline[1]);
    s.switch(&["zero", "abyss", "--full"], "", true);
    s.switch(&["--restore", "--full"], "", true);
    assert_eq!(s.components(), baseline);
    assert_eq!(s.colors(), colors);
    assert_eq!(s.values(), ORIGINAL);
    assert_eq!(COMPONENTS.map(|name| s.read(name)), backups);
    s.command(&["picom", "restore"]);
    s.command(&["bar", "polling", "restore"]);
    assert!(COMPONENTS.iter().all(|name| !s.0.join(name).exists()));
}

#[test]
fn full_switch_preflights_flags_both_files_and_required_restore_backups() {
    let s = Session::full("full-preflight");
    fs::write(s.0.join(".vela/vela.state"), "VELA 1\nzero abyss\n").unwrap();
    for args in [
        &["--full", "--motion"][..],
        &["core", "abyss", "--full", "--motion"],
        &["pulse", "abyss", "--motion"],
        &["--restore", "--full", "--motion"],
        &["--full", "--full"],
    ] {
        s.switch(args, "", false);
    }
    for name in [PICOM, POLLING] {
        let original = s.read(name);
        fs::write(s.0.join(name), "invalid").unwrap();
        s.switch(&["--full"], "", false);
        fs::write(s.0.join(name), original).unwrap();
    }
    assert!(!s.0.join("log").exists());
    assert!(COMPONENTS.iter().all(|name| !s.0.join(name).exists()));
    s.switch(&[], "", true);
    s.command(&["picom", "zero"]);
    let log = s.read("log");
    s.switch(&["--restore", "--full"], "", false);
    assert_eq!(s.read("log"), log);
    let zero = s.components();
    s.switch(&["--restore"], "", true);
    assert_eq!(s.components(), zero);
}

#[test]
fn full_switch_rechecks_preflight_and_recovers_a_failed_second_component_write() {
    for failure in ["early", "component"] {
        let s = Session::full(failure);
        let original = s.components();
        let colors = s.colors();
        s.switch(&["zero", "abyss", "--full"], failure, false);
        assert_eq!(s.values(), ORIGINAL);
        assert_eq!(s.colors(), colors);
        assert_eq!(s.read(POLLING), original[1]);
        assert!(!s.0.join("wallpaper").exists());
        assert!(!s.0.join(".vela/vela.state").exists());
        if failure == "early" {
            assert!(s.read(PICOM).ends_with("manual\n"));
        } else {
            assert_eq!(s.read(PICOM), original[0]);
            assert!(COMPONENTS.iter().all(|name| s.0.join(name).exists()));
        }
    }
}

#[test]
fn full_switch_unwinds_late_failures_to_previous_settings_not_first_baseline() {
    let s = Session::full("full-late");
    fs::write(s.0.join(POLLING), ZERO_LAYOUT.to_owned() + &s.read(POLLING)).unwrap();
    s.switch(&["zero", "abyss", "--full"], "", true);
    let previous = s.components();
    assert!(previous[1].contains("modules-center = brightness alsa battery"));
    let colors = s.colors();
    let selection = s.read(".vela/vela.state");
    let settings = s.values();
    let backups = COMPONENTS.map(|name| s.read(name));
    for fail in ["silence.png", "journal", "save"] {
        s.switch(&["pulse", "silence", "--full", "--motion"], fail, false);
        assert_eq!(s.components(), previous);
        assert_eq!(s.colors(), colors);
        assert_eq!(s.read(".vela/vela.state"), selection);
        assert_eq!(s.read("wallpaper"), "abyss.png\n");
        assert_eq!(s.values(), settings);
        assert_eq!(COMPONENTS.map(|name| s.read(name)), backups);
    }
}

#[test]
fn full_switch_preserves_concurrent_edits_and_reports_the_unrecovered_component() {
    for failure in ["edit", "backup"] {
        let s = Session::full(failure);
        s.switch(&["zero", "abyss", "--full"], "", true);
        let previous = s.components();
        let error = s.switch(&["core", "silence", "--full"], failure, false);
        assert_eq!(s.read(PICOM), previous[0]);
        if failure == "edit" {
            assert!(s.read(POLLING).ends_with("manual\n"));
            assert!(error.contains(POLLING), "{error}");
        } else {
            assert_eq!(s.read(POLLING), previous[1]);
            assert!(s.read(COMPONENTS[0]).ends_with("manual\n"));
            assert!(error.contains(COMPONENTS[0]), "{error}");
        }
        assert_eq!(s.read("wallpaper"), "abyss.png\n");
        let log = s.read("log");
        s.switch(&["--full"], "", false);
        assert_eq!(s.read("log"), log);
    }
}

#[test]
fn full_switch_native_unlock_failure_does_not_revert_only_geometry() {
    let s = Session::full("full-cleanup");
    let error = s.switch(&["pulse", "silence", "--full"], "cleanup", false);
    assert!(error.contains("native.lock"), "{error}");
    assert_eq!(s.values(), ["#EE3E4D", "#29292F", "2", "14"]);
    assert_eq!(s.read(".vela/vela.state"), "VELA 1\npulse silence\n");
    assert_eq!(s.read("wallpaper"), "silence.png\n");
    assert!(s.read(PICOM).contains("shadow = true; fading = false;"));
}

#[test]
fn switch_applies_kitty_workload_once_and_core_reuses_the_first_config() {
    let s = Session::desktop("switch-kitty");
    let path = s.0.join(".config/kitty/bspwm.conf");
    let original = format!(
        "{}# keep this preference\nbackground_opacity 0.8\nrepaint_delay 20\nmap ctrl+f new_tab",
        s.colors()[1]
    );
    fs::write(&path, &original).unwrap();
    let workload = |config: &str| {
        config
            .lines()
            .filter(|line| {
                matches!(
                    line.split_whitespace().next(),
                    Some("background_opacity" | "cursor_blink_interval" | "repaint_delay")
                )
            })
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    s.switch(&["core", "abyss"], "", true);
    let core = s.colors()[1].clone();
    assert!(core.contains("dynamic_background_opacity yes\n"));
    assert_eq!(workload(&core), ["repaint_delay 20", "background_opacity 0.94"]);
    s.switch(&["zero", "abyss"], "", true);
    let zero = s.colors()[1].clone();
    assert!(zero.contains("dynamic_background_opacity yes\n"));
    assert_eq!(
        workload(&zero),
        ["background_opacity 1.0", "cursor_blink_interval 0", "repaint_delay 25"]
    );
    assert!(zero.contains("# keep this preference\n"));
    assert!(zero.contains("map ctrl+f new_tab\n"));
    s.switch(&["zero", "abyss"], "", true);
    assert_eq!(s.colors()[1], zero);
    s.switch(&["pulse", "predator"], "", true);
    assert!(s.colors()[1].contains("dynamic_background_opacity yes\n"));
    assert_eq!(workload(&s.colors()[1]), ["background_opacity 0.88", "repaint_delay 16"]);
    s.switch(&["core", "abyss"], "", true);
    assert_eq!(s.colors()[1], core);
    s.switch(&["zero", "silence"], "", true);
    s.switch(&["--restore"], "", true);
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[test]
fn switch_refuses_a_manual_edit_even_when_it_looks_like_a_valid_kitty_policy() {
    let s = Session::desktop("switch-kitty-conflict");
    s.switch(&["pulse", "predator"], "", true);
    let path = s.0.join(".config/kitty/bspwm.conf");
    let edited = s.colors()[1].replace("repaint_delay 16", "repaint_delay 25");
    fs::write(&path, &edited).unwrap();
    let log = s.read("log");
    s.switch(&["core", "abyss"], "", false);
    s.switch(&["--restore"], "", false);
    assert_eq!(fs::read_to_string(path).unwrap(), edited);
    assert_eq!(s.read("log"), log);
}

#[test]
fn atmosphere_native_profiles_keep_the_user_font_shortcuts_and_restore_originals() {
    let s = Session::full("kitty-atmosphere");
    let path = s.0.join(".config/kitty/bspwm.conf");
    let shared = s.0.join(".config/kitty/kitty.conf");
    let original = s.colors()[1].clone()
        + "font_size 13\nmap ctrl+f new_tab\nwindow_padding_width 19\nactive_tab_background #112233\n";
    let shared_original = fs::read(&shared).unwrap();
    let picom_original = s.read(PICOM);
    fs::write(&path, &original).unwrap();
    s.switch(&["zero", "abyss", "--full"], "", true);
    let zero = s.colors()[1].clone();
    assert!(zero.contains("\ncursor_shape underline\n") && zero.contains("\ntab_bar_style separator\n"));
    assert!(zero.contains("\nwindow_padding_width 4\n") && zero.contains("\nfont_size 13\n"));
    s.switch(&["pulse", "predator", "--full", "--motion"], "", true);
    let pulse = s.colors()[1].clone();
    assert!(pulse.contains("\ncursor_shape beam\n") && pulse.contains("\ntab_bar_style powerline\n"));
    assert!(pulse.contains("\nactive_tab_background #E8EAEE\n"));
    assert!(pulse.contains("\nmap ctrl+f new_tab\n"));
    assert!(s.read(PICOM).contains("\nfade-in-step = 0.16;\n"));
    assert!(s.read(PICOM).contains("\nanimations = (\n"));
    let edited = pulse.replace("tab_bar_style powerline", "tab_bar_style fade");
    fs::write(&path, &edited).unwrap();
    s.switch(&["--restore", "--full"], "", false);
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    fs::write(&path, pulse).unwrap();
    s.switch(&["--restore", "--full"], "", true);
    assert_eq!(fs::read_to_string(path).unwrap(), original);
    assert_eq!(fs::read(shared).unwrap(), shared_original);
    assert_eq!(s.read(PICOM), picom_original);
}

#[test]
fn switch_saves_reuses_and_restores_originals_and_known_startup_image() {
    let s = Session::desktop("switch");
    let original = s.colors();
    s.switch(&["pulse", "predator"], "", true);
    assert_eq!(s.values(), ["#F53948", "#D8DCE3", "2", "14"]);
    assert_eq!(s.read(".vela/vela.state"), "VELA 1\npulse predator\n");
    assert_eq!(s.read("wallpaper"), "predator.png\n");
    let predator_colors = s.colors();
    assert!(predator_colors[0].contains("#F53948"));
    assert!(predator_colors[1].contains("#E61E3C"));
    assert!(predator_colors[2].contains("#F53948"));
    fs::write(s.0.join(".vela/vela.state"), "VELA 1\ncore abyss\n").unwrap();
    s.switch(&[], "", true);
    assert_eq!(s.values(), ["#86C9F5", "#365372", "0", "12"]);
    assert_eq!(s.read("wallpaper"), "abyss.png\n");
    let startup = s.0.join(STARTUP);
    fs::create_dir_all(startup.parent().unwrap()).unwrap();
    fs::write(startup, b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR").unwrap();
    s.switch(&["--restore"], "parrot-night-forest-feathers.png", false);
    assert_eq!(s.read("wallpaper"), "abyss.png\n");
    assert_eq!(s.values(), ["#86C9F5", "#365372", "0", "12"]);
    s.switch(&["--restore"], "", true);
    assert_eq!(s.values(), ORIGINAL);
    assert_eq!(s.colors(), original);
    assert_eq!(s.read("wallpaper"), "parrot-night-forest-feathers.png\n");
    assert!(!s.0.join(".vela/native.backup").exists());
    assert!(!s.0.join(".vela/vela.bspwm.backup").exists());
}

#[test]
fn failed_switch_returns_to_previous_application_not_selection_or_baseline() {
    let s = Session::desktop("switch-rollback");
    s.switch(&["zero", "abyss"], "", true);
    let before = s.colors();
    let selection = "VELA 1\npulse predator\nzero abyss\n";
    fs::write(s.0.join(".vela/vela.state"), selection).unwrap();
    for fail in ["window_gap", "silence.png"] {
        s.switch(&["pulse", "silence"], fail, false);
        assert_eq!(s.values(), ["#86C9F5", "#365372", "0", "4"]);
        assert_eq!(s.colors(), before);
        assert_eq!(s.read(".vela/vela.state"), selection);
        assert_eq!(s.read("wallpaper"), "abyss.png\n");
    }
    s.switch(&["--restore"], "", true);
    assert_eq!(s.values(), ORIGINAL);
    assert_eq!(s.read("wallpaper"), "abyss.png\n");
}

#[test]
fn failed_switch_journal_commit_reverts_desktop_before_publishing_selection() {
    let s = Session::desktop("switch-journal");
    let original = s.colors();
    s.switch(&["zero", "abyss"], "", true);
    let before = s.colors();
    let previous = s.read(".vela/native.backup");
    let choice = "VELA 1\ncore predator\nzero abyss\n";
    fs::write(s.0.join(".vela/vela.state"), choice).unwrap();

    let error = s.switch(&["pulse", "silence"], "journal", false);
    assert_eq!(s.read(".vela/vela.state"), choice);
    assert!(!s.0.join(".vela/vela.state.tmp").exists());
    assert_eq!(s.colors(), before);
    assert_eq!(s.values(), ["#86C9F5", "#365372", "0", "4"]);
    assert_eq!(s.read("wallpaper"), "abyss.png\n");
    assert_eq!(s.read(".vela/native.backup"), previous);
    assert!(error.contains("native journal"), "{error}");
    assert!(error.contains("reapplied last switch wallpaper (abyss)"), "{error}");

    let obstacle = format!(".vela/native.vela-{}.tmp", s.read("blocked").trim());
    assert_eq!(s.read(&obstacle), "busy\n");
    fs::remove_file(s.0.join(obstacle)).unwrap();
    s.switch(&["pulse", "silence"], "", true);
    s.switch(&["--restore"], "", true);
    assert_eq!(s.colors(), original);
    assert_eq!(s.values(), ORIGINAL);
}

#[test]
fn switch_rejects_invalid_resources_and_busy_state_before_live_changes() {
    let s = Session::desktop("switch-reject");
    let valid = ["zero", "abyss"];
    s.switch(&[], "", false);
    s.switch(&["zero", "../abyss"], "", false);
    fs::write(s.0.join(".vela/vela.state.tmp"), "busy").unwrap();
    s.switch(&valid, "", false);
    fs::remove_file(s.0.join(".vela/vela.state.tmp")).unwrap();
    fs::remove_file(s.0.join("feh")).unwrap();
    s.switch(&valid, "", false);
    assert!(!s.0.join("log").exists());
    assert!(!s.0.join(".vela/native.backup").exists());
    assert!(!s.0.join(".vela/vela.state").exists());
}

#[test]
fn switch_checks_native_conflicts_and_unsafe_startup_before_bspwm_writes() {
    let s = Session::desktop("switch-conflict");
    s.switch(&["zero", "predator"], "", true);
    let log = s.read("log");
    let startup = s.0.join(STARTUP);
    fs::create_dir_all(startup.parent().unwrap()).unwrap();
    symlink(s.0.join("wallpaper"), &startup).unwrap();
    s.switch(&["--restore"], "", false);
    fs::remove_file(startup).unwrap();
    let kitty = ".config/kitty/bspwm.conf";
    let edited = s.read(kitty) + "# user edit\n";
    fs::write(s.0.join(kitty), &edited).unwrap();
    s.switch(&["core", "silence"], "", false);
    s.switch(&["--restore"], "", false);
    assert_eq!(s.read(kitty), edited);
    assert_eq!(s.read("log"), log);
    assert_eq!(s.read("wallpaper"), "predator.png\n");
    assert_eq!(s.read(".vela/vela.state"), "VELA 1\nzero predator\n");
}

#[test]
fn switch_keeps_recovery_at_home_even_with_a_separate_choice_directory() {
    let s = Session::desktop("switch-state");
    let selection = s.0.join("selection");
    fs::create_dir(&selection).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vela"))
        .env_clear()
        .env("HOME", &s.0)
        .env("PATH", &s.0)
        .env("VELA_STATE_DIR", &selection)
        .env("FAIL", "")
        .args(["switch", "pulse", "abyss"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(s.read("selection/vela.state"), "VELA 1\npulse abyss\n");
    assert!(!s.0.join(".vela/vela.state").exists());
    assert!(s.0.join(".vela/native.backup").exists());
    assert!(s.0.join(".vela/vela.bspwm.backup").exists());
    fs::remove_file(s.0.join("feh")).unwrap();
    s.switch(&["--restore"], "", true);
    assert_eq!(s.values(), ORIGINAL);
}

impl Session {
    fn studio(&self, args: &[&str], state: &str, fail: &str) -> process::Output {
        Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .env("VELA_STATE_DIR", self.0.join(state))
            .env("FAIL", fail)
            .args(args)
            .output()
            .unwrap()
    }

    fn studio_ok(&self, args: &[&str], state: &str) -> String {
        let result = self.studio(args, state, "");
        assert!(result.status.success(), "{args:?}: {result:?}");
        String::from_utf8(result.stdout).unwrap()
    }

    fn studio_setup(&self) {
        fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700)).unwrap();
        fs::create_dir(self.0.join(".cache")).unwrap();
        fs::write(self.0.join(".cache/bspwm-polybar-mode"), "hidden\n").unwrap();
        for (name, body) in [
            ("timeout", "#!/bin/sh\nshift 2\nexec \"$@\"\n"),
            ("polybar", "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'polybar 3.7.2'; exit; fi\n/bin/cat\n"),
        ] {
            let path = self.0.join(name);
            fs::write(&path, body).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
}

#[test]
fn named_profile_checks_without_writing_and_widgets_use_its_applied_snapshot() {
    let s = Session::full("studio-named");
    s.studio_setup();
    let original = (s.colors(), s.components(), s.values());
    s.studio_ok(
        &["profile", "save", "desk", "pulse", "predator", "--wallpaper", "abyss"],
        "choices",
    );
    let record = "choices/profiles/desk.profile";
    let recipe = s.read(record)
        .replace("motion=off", "motion=on")
        .replace("bar_palette=predator", "bar_palette=silence")
        .replace("panel_items=date,time,battery,cpu,ram", "panel_items=ram,time");
    fs::write(s.0.join(record), &recipe).unwrap();
    fs::set_permissions(s.0.join("choices"), fs::Permissions::from_mode(0o755)).unwrap();
    for args in [&["profile", "desk"][..], &["profile", "desk", "--check"]] {
        let rejected = s.studio(args, "choices", "");
        assert!(!rejected.status.success(), "{rejected:?}");
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("private state directory"));
    }
    assert!(!s.0.join("log").exists());
    fs::set_permissions(s.0.join("choices"), fs::Permissions::from_mode(0o700)).unwrap();
    let check = s.studio_ok(&["profile", "desk", "--check"], "choices");
    assert!(check.contains("No settings changed"), "{check}");
    assert_eq!((s.colors(), s.components(), s.values()), original);
    assert_eq!(fs::read_dir(s.0.join(".vela")).unwrap().count(), 0);
    assert!(!s.0.join("choices/vela.state").exists());
    assert!(!s.0.join("wallpaper").exists());

    s.studio_ok(&["profile", "desk"], "choices");
    assert_eq!(s.read(record), recipe);
    assert_eq!(s.read("choices/vela.state"), "VELA 1\npulse predator\n");
    assert!(!s.0.join(".vela/vela.state").exists());
    assert_eq!(s.read("wallpaper"), "abyss.png\n");
    assert!(s.colors()[0].contains("#F53948"));
    assert!(s.colors()[1].contains("repaint_delay 16"));
    assert!(s.colors()[2].contains("bg = #E0261321"));
    assert!(s.read(PICOM).contains("shadow = true; fading = true;"));

    fs::write(s.0.join(record), recipe.replace("panel_items=ram,time", "panel_items=date")).unwrap();
    assert!(s.studio_ok(&["widgets"], "choices").contains("modules-center = ram time"));
    assert!(s.studio_ok(&["widgets", "--profile", "desk"], "choices").contains("modules-center = date"));
    assert!(s.studio_ok(&["widgets", "--state-dir", s.0.join("choices").to_str().unwrap()], "choices").contains("modules-center = clock cpu ram"));

    let kitty = ".config/kitty/bspwm.conf";
    let bytes = s.read(kitty);
    let edited = format!("{bytes}# manual edit\n");
    fs::write(s.0.join(kitty), &edited).unwrap();
    let log = s.read("log");
    assert!(!s.studio(&["profile", "desk"], "choices", "").status.success());
    assert_eq!(s.read(kitty), edited);
    assert_eq!(s.read("log"), log);
    fs::write(s.0.join(kitty), bytes).unwrap();

    fs::write(s.0.join(".cache/bspwm-polybar-mode"), "invalid\n").unwrap();
    let refresh = s.studio(&["profile", "desk"], "choices", "");
    assert!(!refresh.status.success());
    assert!(String::from_utf8_lossy(&refresh.stderr).contains("Profile applied; bar refresh"));
    assert!(s.studio_ok(&["widgets"], "choices").contains("modules-center = date"));
    fs::write(s.0.join(".cache/bspwm-polybar-mode"), "hidden\n").unwrap();

    s.studio_ok(&["profile", "core", "abyss"], "choices");
    let legacy = s.studio_ok(&["widgets"], "choices");
    assert!(legacy.contains("modules-center = clock") && !legacy.contains("modules-center = ram time"));
    s.studio_ok(&["profile", "--restore"], "choices");
    assert_eq!((s.colors(), s.components(), s.values()), original);
}

#[test]
fn named_failure_uses_the_tracked_local_asset_not_the_edited_recipe() {
    let s = Session::full("studio-local-rollback");
    s.studio_setup();
    let source = s.0.join("source.png");
    fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/wallpapers/abyss.png"), &source).unwrap();
    let local = s.studio_ok(&["wallpaper", "import", source.to_str().unwrap()], ".vela");
    let token = local.split_whitespace().find(|text| text.starts_with("local-")).unwrap();
    s.studio_ok(&["profile", "save", "desk", "pulse", "predator", "--wallpaper", token], ".vela");
    s.studio_ok(&["profile", "desk"], ".vela");
    fs::remove_file(source).unwrap();
    let old_wallpaper = format!("{token}.png\n");
    assert_eq!(s.read("wallpaper"), old_wallpaper);
    let record = ".vela/profiles/desk.profile";
    fs::write(s.0.join(record), s.read(record).replace(token, "silence")).unwrap();
    let journal = fs::read(s.0.join(".vela/native.backup")).unwrap();
    let previous = (s.colors(), s.components(), s.values(), s.read(".vela/vela.state"));
    for failure in ["silence.png", "save"] {
        let failed = s.studio(&["profile", "desk"], ".vela", failure);
        assert!(!failed.status.success(), "{failed:?}");
        assert!(String::from_utf8_lossy(&failed.stderr).contains(&format!("reapplied last switch wallpaper ({token})")));
        assert_eq!(s.read("wallpaper"), old_wallpaper);
        assert_eq!(fs::read(s.0.join(".vela/native.backup")).unwrap(), journal);
        assert_eq!((s.colors(), s.components(), s.values(), s.read(".vela/vela.state")), previous);
    }
    let startup = s.0.join(STARTUP);
    fs::create_dir_all(startup.parent().unwrap()).unwrap();
    fs::write(&startup, b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR").unwrap();
    let failed_restore = s.studio(&["profile", "--restore"], ".vela", "parrot-night-forest-feathers.png");
    assert!(!failed_restore.status.success());
    assert_eq!(s.read("wallpaper"), old_wallpaper);
    assert_eq!(fs::read(s.0.join(".vela/native.backup")).unwrap(), journal);
    fs::remove_file(startup).unwrap();

    fs::remove_file(s.0.join(format!(".vela/wallpapers/{token}.png"))).unwrap();
    let log = s.read("log");
    for args in [&["profile", "desk"][..], &["profile", "desk", "--check"]] {
        let refused = s.studio(args, ".vela", "");
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("last switch wallpaper cannot be recovered"));
    }
    assert_eq!(s.read("log"), log);
    let restored = s.studio_ok(&["profile", "--restore"], ".vela");
    assert!(restored.contains("wallpaper unchanged"));
    assert_eq!(s.read("wallpaper"), old_wallpaper);
    assert!(!s.0.join(".vela/native.backup").exists());
}

#[test]
fn presets_choose_defaults_and_unsupported_drafts_fail_before_any_contact() {
    let s = Session::full("studio-presets");
    s.studio_setup();
    fs::write(s.0.join(POLLING), ZERO_LAYOUT.to_owned() + &s.read(POLLING)).unwrap();
    s.studio_ok(&["profile", "save", "desk", "core"], ".vela");
    let record = ".vela/profiles/desk.profile";
    let original = s.read(record);
    fs::write(s.0.join(record), original.replace("bar_edge=original", "bar_edge=top")).unwrap();
    for args in [&["profile", "desk"][..], &["profile", "desk", "--check"]] {
        assert!(!s.studio(args, ".vela", "").status.success());
    }
    assert!(!s.0.join("log").exists());
    assert!(!s.0.join(".vela/native.backup").exists());
    assert!(!s.0.join(".vela/vela.state").exists());

    // Extend bspc stub with monitor padding support and add fake eww for daily Zero/Pulse presets.
    for (key, value) in [
        ("top_padding", "32"),
        ("bottom_padding", "0"),
        ("left_padding", "0"),
        ("right_padding", "0"),
    ] {
        fs::write(s.0.join(key), format!("{value}\n")).unwrap();
    }
    let bspc = s.0.join("bspc");
    fs::write(
        &bspc,
        r#"#!/bin/sh
set -eu
echo "$*" >> "$HOME/log"
if [ "$1" = "query" ] && [ "${2:-}" = "-M" ] && [ "${3:-}" = "--names" ]; then
  echo "eDP-1"
  exit 0
fi
if [ "$1" = "config" ] && [ "${2:-}" = "-m" ]; then
  key="$4"
  val="${5:-}"
  case "$key" in
    top_padding|bottom_padding|left_padding|right_padding)
      if [ -n "$val" ]; then
        printf '%s\n' "$val" > "$HOME/$key"
      else
        read -r value < "$HOME/$key"
        echo "$value"
      fi
      exit 0
      ;;
  esac
fi
[ "$1" = config ]
case "$2" in
  focused_border_color|normal_border_color|border_width|window_gap) ;;
  *) exit 9 ;;
esac
if [ "$#" = 2 ]; then
  read -r value < "$HOME/$2"
  echo "$value"
  exit
fi
[ "$#" = 3 ]
echo "$3" > "$HOME/$2"
"#,
    )
    .unwrap();
    fs::set_permissions(&bspc, fs::Permissions::from_mode(0o700)).unwrap();

    let eww = s.0.join("eww");
    fs::write(
        &eww,
        r#"#!/bin/sh
set -eu
shift 2
case "${1:-}" in
  ping) [ -f "$HOME/eww.running" ] && { echo pong; exit 0; } || exit 1 ;;
  daemon) : > "$HOME/eww.running" ;;
  reload|open|close|update) [ -f "$HOME/eww.running" ] ;;
  kill) /bin/rm -f "$HOME/eww.running" ;;
  active-windows) [ -f "$HOME/eww.running" ] ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&eww, fs::Permissions::from_mode(0o700)).unwrap();

    for (mode, theme) in [("zero", "silence"), ("core", "abyss"), ("pulse", "predator")] {
        s.studio_ok(&["profile", mode, "--check"], ".vela");
        s.studio_ok(&["profile", mode], ".vela");
        assert!(s.read(".vela/vela.state").starts_with(&format!("VELA 1\n{mode} {theme}\n")));
        assert_eq!(s.read("wallpaper"), format!("{theme}.png\n"));
    }
}

const WORKSPACE: &str = ".config/polybar/workspace.ini";
const WORKSPACE_BACKUP: &str = ".vela/polybar-workspaces.backup";
const EDGE_BARS: &str = "[global/wm]\ninclude-file = ~/.config/polybar/colors.ini\n\
[bar/main]\nheight = 24\nbottom = true\n\
[bar/primary]\ninherit = bar/main\nbottom = false\noffset-y = 6\n\
[bar/secondary]\ninherit = bar/main\nbottom = false\noffset-y = 7\n\
[bar/log]\ninherit = bar/main\nbottom = false\noffset-y = 8\n\
[bar/top]\ninherit = bar/main\nbottom = false\noffset-y = 9\n\
modules-center = cpu ram brightness alsa battery network\n\
[bar/terciary]\ninherit = bar/main\nbottom = false\noffset-y = 10\nmodules-center = ip\n";
const EDGE_WORKSPACE: &str = "[global/wm]\ninclude-file = ~/.config/polybar/colors.ini\n\
[bar/main]\nbottom = true\nfont-0 = \"Iosevka Nerd Font:size=18;5\"\n\
[bar/primary]\ninherit = bar/main\nbottom = false\noffset-y = 6\nmodules-center = workspaces\n";

impl Session {
    fn studio_edge_layout(&self) {
        self.studio_setup();
        fs::write(self.0.join(POLLING), EDGE_BARS.to_owned() + &self.read(POLLING)).unwrap();
        fs::write(self.0.join(WORKSPACE), EDGE_WORKSPACE).unwrap();
    }

    fn recipe_controls(&self) -> String {
        self.studio_edge_layout();
        self.studio_ok(
            &["profile", "save", "controls", "pulse", "silence"],
            ".vela",
        );
        self.read(".vela/profiles/controls.profile")
            .replace("bar_edge=original", "bar_edge=bottom")
            .replace("opacity=original", "opacity=80")
            .replace("motion=off", "motion=on")
    }

    fn write_controls(&self, contents: &str) {
        fs::write(self.0.join(".vela/profiles/controls.profile"), contents).unwrap();
    }
}

#[test]
fn recipe_edge_and_opacity_apply_restore_and_preserve_prior_workspace_compact() {
    let s = Session::full("recipe-native-controls");
    let recipe = s.recipe_controls();
    fs::write(
        s.0.join(PICOM),
        s.read(PICOM)
            + "fade-exclude = [ \"class_g = 'Rofi'\" ];\nwintypes: { tooltip = { opacity = 0.75; }; };\n",
    )
    .unwrap();
    let original = (s.components(), s.read(WORKSPACE));
    let pulse_picom = original.0[0].replacen("shadow = false", "shadow = true", 1);
    // Motion adds timing keys and v12.5 animations absent from the original; existing exclusions stay intact.
    let fade_timing = "\
fade-delta = 5;
fade-in-step = 0.16;
fade-out-step = 0.16;
animations = (
  {
    triggers = [ \"open\", \"show\" ];
    preset = \"appear\";
    scale = 0.94;
    duration = 0.18;
  },
  {
    triggers = [ \"close\", \"hide\" ];
    preset = \"disappear\";
    scale = 0.94;
    duration = 0.15;
  },
  {
    triggers = [ \"geometry\" ];
    preset = \"geometry-change\";
    duration = 0.18;
  }
);
";
    s.studio_ok(&["bar", "workspaces", "compact"], ".vela");
    let compact = s.read(WORKSPACE);
    let compact_backup = s.read(WORKSPACE_BACKUP);
    s.write_controls(&recipe);
    s.studio_ok(&["profile", "controls", "--check"], ".vela");
    assert_eq!((s.components(), s.read(WORKSPACE)), (original.0.clone(), compact.clone()));
    assert!(!s.0.join(".vela/native.backup").exists());
    assert!(COMPONENTS.iter().all(|path| !s.0.join(path).exists()));

    s.studio_ok(&["profile", "controls"], ".vela");
    assert_eq!(s.read(POLLING), original.0[1].replacen("bottom = false", "bottom = true", 4));
    assert_eq!(s.read(WORKSPACE), compact.replace("bottom = false", "bottom = true"));
    assert_eq!(s.read(WORKSPACE_BACKUP), compact_backup);
    let clean_rules_80 = "opacity-rule = [\n  \"100:class_g = 'Rofi'\",\n  \"100:class_g = 'rofi'\",\n  \"100:class_g = 'eww'\",\n  \"100:class_g = 'Eww'\",\n  \"100:class_g = 'mpv'\",\n  \"100:class_g = 'vlc'\",\n  \"100:window_type = 'dock'\",\n  \"100:window_type = 'desktop'\",\n  \"80:focused && class_g != 'Rofi' && class_g != 'rofi' && class_g != 'eww' && class_g != 'Eww' && class_g != 'mpv' && class_g != 'vlc' && window_type != 'dock' && window_type != 'desktop'\"\n];";
    let clean_rules_90 = "opacity-rule = [\n  \"100:class_g = 'Rofi'\",\n  \"100:class_g = 'rofi'\",\n  \"100:class_g = 'eww'\",\n  \"100:class_g = 'Eww'\",\n  \"100:class_g = 'mpv'\",\n  \"100:class_g = 'vlc'\",\n  \"100:window_type = 'dock'\",\n  \"100:window_type = 'desktop'\",\n  \"90:focused && class_g != 'Rofi' && class_g != 'rofi' && class_g != 'eww' && class_g != 'Eww' && class_g != 'mpv' && class_g != 'vlc' && window_type != 'dock' && window_type != 'desktop'\"\n];";
    let clean_tail = "inactive-opacity-override = false;\nrounded-corners-exclude = [\n  \"window_type = 'dock'\",\n  \"window_type = 'desktop'\",\n  \"class_g = 'eww'\",\n  \"class_g = 'Eww'\",\n  \"class_g = 'rofi'\",\n  \"class_g = 'Rofi'\",\n  \"class_g = 'Polybar'\"\n];\nfocus-exclude = [\n  \"class_g = 'Cairo-clock'\",\n  \"class_g = 'Rofi'\",\n  \"class_g = 'rofi'\",\n  \"class_g = 'eww'\",\n  \"class_g = 'Eww'\",\n  \"class_g = 'mpv'\",\n  \"class_g = 'vlc'\",\n  \"window_type = 'dock'\",\n  \"window_type = 'desktop'\"\n];\n";
    let pulse_clean = pulse_picom
        .replace("inactive-opacity = 0.8;", "inactive-opacity = 0.7;")
        .replace("frame-opacity = 0.5;", "frame-opacity = 1.0;");
    assert_eq!(
        s.read(PICOM),
        pulse_clean.replacen("opacity-rule = [ \"90:class_g != 'Rofi'\" ];", clean_rules_80, 1)
            + clean_tail
            + fade_timing
    );

    let top = recipe.replace("bar_edge=bottom", "bar_edge=top").replace("opacity=80", "opacity=opaque");
    s.write_controls(&top);
    s.studio_ok(&["profile", "controls"], ".vela");
    assert_eq!(s.read(POLLING), original.0[1]);
    assert_eq!(s.read(WORKSPACE), compact);
    assert_eq!(
        s.read(PICOM),
        pulse_clean
            .replace("inactive-opacity = 0.7;", "inactive-opacity = 1.0;")
            .replacen("opacity-rule = [ \"90:class_g != 'Rofi'\" ];", "opacity-rule = [];", 1)
            + clean_tail
            + fade_timing
    );

    let ninety = recipe.replace("opacity=80", "opacity=90").replace("motion=on", "motion=off");
    s.write_controls(&ninety);
    s.studio_ok(&["profile", "controls"], ".vela");
    assert_eq!(
        s.read(PICOM),
        pulse_clean
            .replacen("fading = true", "fading = false", 1)
            .replacen("opacity-rule = [ \"90:class_g != 'Rofi'\" ];", clean_rules_90, 1)
            + clean_tail
    );
    s.write_controls(&recipe.replace("bar_edge=bottom", "bar_edge=original").replace("opacity=80", "opacity=original"));
    s.studio_ok(&["profile", "controls"], ".vela");
    assert_eq!(s.read(POLLING), original.0[1]);
    assert_eq!(s.read(WORKSPACE), compact);

    s.write_controls(&recipe);
    s.studio_ok(&["profile", "controls"], ".vela");
    s.studio_ok(&["profile", "--restore"], ".vela");
    assert_eq!(s.components(), original.0);
    assert_eq!(s.read(WORKSPACE), compact);
    s.studio_ok(&["bar", "workspaces", "restore"], ".vela");
    assert_eq!(s.read(WORKSPACE), original.1);
    assert!(!s.0.join(WORKSPACE_BACKUP).exists());
}

#[test]
fn recipe_native_controls_refuse_ambiguous_variants_before_reading_bspwm() {
    let s = Session::full("recipe-control-refusals");
    let recipe = s.recipe_controls();
    s.write_controls(&recipe);
    let original = (s.components(), s.read(WORKSPACE));
    let protects = |file, invalid: Option<&str>, original: &str| {
        match invalid {
            Some(invalid) => fs::write(s.0.join(file), invalid).unwrap(),
            None => fs::remove_file(s.0.join(file)).unwrap(),
        }
        for args in [&["profile", "controls"][..], &["profile", "controls", "--check"]] {
            let rejected = s.studio(args, ".vela", "");
            assert!(!rejected.status.success(), "{rejected:?}");
        }
        assert!(!s.0.join("log").exists());
        assert!(!s.0.join(".vela/native.backup").exists());
        assert!(!s.0.join(WORKSPACE_BACKUP).exists());
        assert!(!s.0.join(COMPONENTS[0]).exists());
        fs::write(s.0.join(file), original).unwrap();
    };
    protects(WORKSPACE, None, &original.1);
    protects(WORKSPACE, Some(&original.1.replace("bottom = false", "bottom = false\nbottom = true")), &original.1);
    protects(POLLING, Some(&original.0[1].replacen("inherit = bar/main", "inherit = bar/main bar/other", 1)), &original.0[1]);
    for bad in [
        original.0[1].replacen("bottom = true", "bottom = true\nbottom = false", 1),
        original.0[1].replacen("bottom = true", "bottom = ${layout.edge}", 1),
        original.0[1].replacen("bottom = false\n", "", 1),
        original.0[1].replacen("bottom = false", "bottom = true", 1),
    ] {
        protects(POLLING, Some(&bad), &original.0[1]);
    }
    protects(PICOM, Some(&original.0[0].replace("90:class_g", "75:class_g")), &original.0[0]);
}

#[test]
fn recipe_controls_roll_back_together_and_legacy_switch_clears_placement() {
    let s = Session::full("recipe-control-rollback");
    let recipe = s.recipe_controls();
    for path in [POLLING, WORKSPACE] {
        fs::write(
            s.0.join(path),
            s.read(path).replacen("bottom = true", "bottom = false", 1),
        )
        .unwrap();
    }
    let original_workspace = s.read(WORKSPACE);
    let original_polling = s.read(POLLING);
    s.write_controls(&recipe);
    s.studio_ok(&["profile", "controls"], ".vela");
    assert!(s.read(POLLING).contains("[bar/main]\nheight = 24\nbottom = false\n"));
    assert!(s.read(WORKSPACE).contains("[bar/main]\nbottom = false\n"));
    let before = (s.components(), s.read(WORKSPACE), s.colors(), s.values(), s.read(".vela/native.backup"));
    s.write_controls(&recipe.replace("bar_edge=bottom", "bar_edge=top").replace("opacity=80", "opacity=opaque"));
    let failed = s.studio(&["profile", "controls"], ".vela", "save");
    assert!(!failed.status.success(), "{failed:?}");
    assert_eq!((s.components(), s.read(WORKSPACE), s.colors(), s.values(), s.read(".vela/native.backup")), before);
    s.studio_ok(&["switch", "core", "abyss"], ".vela");
    assert_eq!(s.read(WORKSPACE), original_workspace);
    assert_eq!(s.read(POLLING), original_polling);
    assert!(s.read(PICOM).contains("100:class_g = 'eww'"));
    assert!(s.read(PICOM).contains("90:focused &&"));
    assert!(!s.read(PICOM).contains("90:class_g != 'Rofi'"));
}

#[test]
fn recipe_standalone_font_and_polling_resets_keep_edge_until_pending_restore() {
    let s = Session::full("recipe-edge-standalone");
    let recipe = s.recipe_controls();
    let original_polling = s.read(POLLING);
    s.write_controls(&recipe);
    s.studio_ok(&["profile", "controls"], ".vela");
    s.studio_ok(&["bar", "workspaces", "compact"], ".vela");
    assert!(s.read(WORKSPACE).contains("size=14;4"));
    s.studio_ok(&["bar", "workspaces", "restore"], ".vela");
    assert_eq!(s.read(WORKSPACE), EDGE_WORKSPACE.replace("bottom = false", "bottom = true"));
    assert!(s.0.join(WORKSPACE_BACKUP).exists());
    s.studio_ok(&["bar", "polling", "zero"], ".vela");
    assert!(s.read(POLLING).contains("interval = 5"));
    s.studio_ok(&["bar", "polling", "restore"], ".vela");
    assert_eq!(s.read(POLLING), original_polling.replacen("bottom = false", "bottom = true", 4));
    assert!(s.0.join(COMPONENTS[1]).exists());

    // The first named switch can be interrupted after installing files but
    // before publishing its recipe. Recovery sees the old empty selection.
    let backup = ".vela/native.backup";
    let committed = s.read(backup);
    let files = committed.splitn(4, '\0').nth(3).unwrap();
    fs::write(s.0.join(backup), format!("VELA NATIVE 3 pending\0\0\0{files}")).unwrap();
    s.studio_ok(&["switch", "--restore"], ".vela");
    assert_eq!(s.read(POLLING), original_polling);
    assert_eq!(s.read(WORKSPACE), EDGE_WORKSPACE);
    assert!(s.read(PICOM).contains("100:class_g = 'eww'"));
    assert!(s.read(PICOM).contains("90:focused &&"));
    assert!(!s.read(PICOM).contains("90:class_g != 'Rofi'"));
    assert!(!s.0.join(backup).exists());
}

impl Session {
    fn menu(&self, input: &str, fail: &str) -> String {
        let mut process = Command::new(env!("CARGO_BIN_EXE_vela"))
            .arg("menu")
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .env("TERM", "dumb")
            .env("FAIL", fail)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        process.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let output = process.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }
}

#[test]
fn menu_recipe_stays_a_draft_until_confirmed_and_restores_the_desktop() {
    let s = Session::full("menu-acceptance");
    s.studio_edge_layout();
    let mode = ".cache/bspwm-polybar-mode";
    fs::write(s.0.join(mode), "normal\n").unwrap();
    fs::write(s.0.join(PICOM), s.read(PICOM).replace("fading = true", "fading = false")).unwrap();
    fs::write(
        s.0.join("feh"),
        "#!/bin/sh\nset -eu\n[ \"$#\" = 3 ] && [ \"$1\" = --no-fehbg ] && [ \"$2\" = --bg-fill ]\n[ -f \"$3\" ]\nprintf '%s\\n' \"$@\" > \"$HOME/feh-arguments\"\n",
    )
    .unwrap();
    fs::create_dir_all(s.0.join(".local/bin")).unwrap();
    let controller = s.0.join(".local/bin/polybarctl");
    fs::write(&controller, "#!/bin/sh\n: > \"$HOME/controller-called\"\nexit 1\n").unwrap();
    fs::set_permissions(&controller, fs::Permissions::from_mode(0o700)).unwrap();

    let source = s.0.join("evening photo.png");
    let artwork = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/wallpapers/predator.png")).unwrap();
    fs::write(&source, &artwork).unwrap();
    let startup = s.0.join(STARTUP);
    fs::create_dir_all(startup.parent().unwrap()).unwrap();
    fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/wallpapers/silence.png"), &startup).unwrap();

    let desktop = || (s.colors(), s.components(), s.read(WORKSPACE), s.values());
    let baseline = desktop();
    let request = ".vela/profiles/evening.profile";
    let journal = ".vela/native.backup";
    let selection = ".vela/vela.state";
    let argv = |path: &Path| format!("--no-fehbg\n--bg-fill\n{}\n", path.display());

    let draft = s.menu(&format!(
        concat!(
            "3\n",                                   // Pulse
            "3\n2\n1\n3\n3\n4\n3\n6\n4\n7\n2\n8\n", // Abyss, Silence, Bottom, 80%, motion
            "4\n10\n{}\n1\n",                        // import, preview, use in draft
            "5\n3\n4\n7\n3\n1\n8\n1\n9\n6\n12\n",  // Time, RAM, CPU; compact; lower right
            "6\n\n7\nevening\n9\n6\n",        // compare, save without applying, exit
        ),
        source.display(),
    ), "");
    assert!(draft.contains("1672 x 941") && draft.contains("Saved without applying: evening"));
    assert_eq!(desktop(), baseline);
    for path in ["log", "feh-arguments", journal, selection, WORKSPACE_BACKUP] {
        assert!(!s.0.join(path).exists(), "draft touched {path}");
    }
    let saved = s.read(request);
    let token = saved.lines().find_map(|line| line.strip_prefix("wallpaper=")).unwrap();
    assert!(token.starts_with("local-"));
    let asset = s.0.join(format!(".vela/wallpapers/{token}.png"));
    assert_eq!(fs::read(&asset).unwrap(), artwork);
    assert_eq!(fs::read(&source).unwrap(), artwork);
    fs::remove_file(&source).unwrap();

    let check = s.menu("4\n1\n2\n\n9\n2\n6\n", "readiness");
    assert!(check.contains("Profile readiness checks passed") && check.contains("No settings changed"));
    assert!(s.read("log").lines().eq(KEYS.map(|key| format!("config {key}"))));
    assert_eq!(desktop(), baseline);
    for path in ["feh-arguments", journal, selection, WORKSPACE_BACKUP] {
        assert!(!s.0.join(path).exists(), "readiness touched {path}");
    }

    let apply = s.menu("4\n1\n1\napply\n\n9\n2\n6\n", "");
    // No DISPLAY in the isolated environment: verify the reported post-commit
    // failure without probing X11 or messaging real bar processes.
    assert!(apply.contains("Profile applied; bar refresh unavailable"));
    assert!(apply.contains("local DISPLAY"));
    assert_eq!(s.read(mode), "normal\n");
    assert_eq!(s.read("feh-arguments"), argv(&asset));
    assert_eq!(s.read(selection), "VELA 1\npulse abyss\n");
    let (colors, components, workspace, geometry) = desktop();
    assert!(colors[0].contains("background: #091624;"));
    assert!(colors[1].contains("background #0A131E") && colors[1].contains("repaint_delay 16"));
    assert!(colors[2].contains("bg = #E0261321"));
    assert_eq!(geometry, ["#86C9F5", "#365372", "2", "14"]);
    assert_eq!(
        components[0],
        baseline.1[0].replace("shadow = false", "shadow = true")
            .replace("fading = false", "fading = true")
            .replace("inactive-opacity = 0.8;", "inactive-opacity = 0.7;")
            .replace("frame-opacity = 0.5;", "frame-opacity = 1.0;")
            .replace(
                "opacity-rule = [ \"90:class_g != 'Rofi'\" ];",
                "opacity-rule = [\n  \"100:class_g = 'Rofi'\",\n  \"100:class_g = 'rofi'\",\n  \"100:class_g = 'eww'\",\n  \"100:class_g = 'Eww'\",\n  \"100:class_g = 'mpv'\",\n  \"100:class_g = 'vlc'\",\n  \"100:window_type = 'dock'\",\n  \"100:window_type = 'desktop'\",\n  \"80:focused && class_g != 'Rofi' && class_g != 'rofi' && class_g != 'eww' && class_g != 'Eww' && class_g != 'mpv' && class_g != 'vlc' && window_type != 'dock' && window_type != 'desktop'\"\n];",
            )
            + "inactive-opacity-override = false;\n"
            + "rounded-corners-exclude = [\n"
            + "  \"window_type = 'dock'\",\n"
            + "  \"window_type = 'desktop'\",\n"
            + "  \"class_g = 'eww'\",\n"
            + "  \"class_g = 'Eww'\",\n"
            + "  \"class_g = 'rofi'\",\n"
            + "  \"class_g = 'Rofi'\",\n"
            + "  \"class_g = 'Polybar'\"\n"
            + "];\n"
            + "focus-exclude = [\n"
            + "  \"class_g = 'Cairo-clock'\",\n"
            + "  \"class_g = 'Rofi'\",\n"
            + "  \"class_g = 'rofi'\",\n"
            + "  \"class_g = 'eww'\",\n"
            + "  \"class_g = 'Eww'\",\n"
            + "  \"class_g = 'mpv'\",\n"
            + "  \"class_g = 'vlc'\",\n"
            + "  \"window_type = 'dock'\",\n"
            + "  \"window_type = 'desktop'\"\n"
            + "];\n"
            + "fade-delta = 5;\nfade-in-step = 0.16;\nfade-out-step = 0.16;\n"
            + "animations = (\n"
            + "  {\n"
            + "    triggers = [ \"open\", \"show\" ];\n"
            + "    preset = \"appear\";\n"
            + "    scale = 0.94;\n"
            + "    duration = 0.18;\n"
            + "  },\n"
            + "  {\n"
            + "    triggers = [ \"close\", \"hide\" ];\n"
            + "    preset = \"disappear\";\n"
            + "    scale = 0.94;\n"
            + "    duration = 0.15;\n"
            + "  },\n"
            + "  {\n"
            + "    triggers = [ \"geometry\" ];\n"
            + "    preset = \"geometry-change\";\n"
            + "    duration = 0.18;\n"
            + "  }\n"
            + ");\n",
    );
    assert_eq!(components[1], baseline.1[1].replacen("bottom = false", "bottom = true", 4));
    assert_eq!(workspace, baseline.2.replace("bottom = false", "bottom = true"));
    let committed = s.read(journal);
    assert!(committed.starts_with(&format!("VELA NATIVE 3 committed\0{token}\0{saved}\0")));

    let edit = s.menu("4\n1\n5\n1\n12\n7\n9\n2\n6\n", "");
    assert!(edit.contains("Saved without applying: evening"));
    assert!(s.read(request).contains("panel_items=off"));
    assert_eq!(s.read(journal), committed);
    let panel = s.studio_ok(&["widgets"], ".vela");
    assert!(panel.contains("modules-center = time ram cpu"));
    assert!(panel.contains("pixelsize=11") && panel.contains("offset-x = 100%:-"));
    assert!(panel.contains("offset-y = 100%:-"));

    fs::write(s.0.join(mode), "expanded\n").unwrap();
    let restore = s.menu("5\nrestore\n\n6\n", "");
    assert!(restore.contains("bar refresh skipped: controller mode is expanded"));
    assert_eq!(s.read(mode), "expanded\n");
    assert_eq!(s.read("feh-arguments"), argv(&startup));
    assert_eq!(desktop(), baseline);
    assert!(!s.0.join(journal).exists());
    assert!(!s.0.join("controller-called").exists());
}
