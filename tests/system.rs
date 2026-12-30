use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Session(PathBuf);

impl Session {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "system-{}-{}",
            process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let session = Self(dir);
        session.fake(
            "rofi",
            r#"#!/bin/sh
set -eu
if [ -e "$HOME/args1" ]; then
    phase=2 choice=${CHOICE2-} code=${CODE2-1} diagnostic=${DIAG2-}
else
    phase=1 choice=${CHOICE1-} code=${CODE1-0} diagnostic=${DIAG1-}
fi
printf '%s\n' "$@" > "$HOME/args$phase"
while IFS= read -r line; do printf '%s\n' "$line"; done > "$HOME/menu$phase"
printf '%s' "$choice"
printf '%s' "$diagnostic" >&2
exit "$code"
"#,
        );
        for name in ["slimlock", "bspc", "systemctl"] {
            session.fake(
                name,
                r#"#!/bin/sh
set -eu
printf '%s\n' "${0##*/} $*" >> "$HOME/actions"
exit "${ACTION_CODE-0}"
"#,
            );
        }
        session
    }

    fn fake(&self, name: &str, script: &str) {
        let path = self.0.join(name);
        fs::write(&path, script).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vela"));
        cmd.env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .current_dir(&self.0)
            .args(args);
        cmd
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn no_action(&self) {
        assert!(!self.0.join("actions").exists());
    }

    fn choose(&self, first: &str, second: &str) -> Command {
        let mut cmd = self.cmd(&["system"]);
        cmd.env("CHOICE1", first)
            .env("CHOICE2", second)
            .env("CODE2", "0");
        cmd
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn run(cmd: &mut Command, ok: bool) -> Output {
    let output = cmd.output().unwrap();
    assert_eq!(output.status.success(), ok, "{output:?}");
    output
}

fn assert_safe_args(args: &str) {
    for option in [
        "-no-config\n",
        "-no-plugins\n",
        "-no-auto-select\n",
        "-no-custom\n",
        "-format\ni\n",
        "-selected-row\n0\n",
    ] {
        assert!(args.contains(option), "missing {option:?}: {args}");
    }
    assert!(!args.to_ascii_lowercase().contains("vela"));
    assert!(!args.contains("{{"), "unrendered theme token: {args}");
}

#[test]
fn first_run_shows_all_actions_and_defaults_to_cancel_without_writes() {
    let s = Session::new();
    run(&mut s.choose("0\n", "1\n"), true);
    assert_eq!(
        s.read("menu1"),
        "Cancel\nLock\nSleep\nLog out\nRestart\nShut down\n"
    );
    let args = s.read("args1");
    assert_safe_args(&args);
    assert!(args.contains("-p\nSystem\n") && args.contains("#86C9F5"), "{args}");
    assert!(!s.0.join(".vela").exists());
    assert!(!s.0.join("args2").exists());
    s.no_action();
}

#[test]
fn confirmed_actions_map_to_one_fixed_command_each() {
    for (index, label, expected) in [
        ("1\n", "Lock", "slimlock \n"),
        ("2\n", "Sleep", "systemctl --no-ask-password suspend\n"),
        ("3\n", "Log out", "bspc quit\n"),
        ("4\n", "Restart", "systemctl --no-ask-password reboot\n"),
        ("5\n", "Shut down", "systemctl --no-ask-password poweroff\n"),
    ] {
        let s = Session::new();
        run(&mut s.choose(index, "1\n"), true);
        assert_eq!(s.read("actions"), expected);
        if label == "Lock" {
            assert!(!s.0.join("args2").exists());
        } else {
            assert_eq!(s.read("menu2"), format!("Cancel\n{label}\n"));
            assert_safe_args(&s.read("args2"));
        }
    }
}

#[test]
fn cancel_and_escape_never_run_an_action() {
    for first in [true, false] {
        let s = Session::new();
        if first {
            run(s.cmd(&["system"]).env("CODE1", "1"), true);
        } else {
            run(s.cmd(&["system"]).env("CHOICE1", "5\n"), true);
        }
        assert_eq!(s.0.join("args2").exists(), !first);
        s.no_action();
    }
    let s = Session::new();
    run(&mut s.choose("4\n", "0\n"), true);
    s.no_action();
}

#[test]
fn invalid_responses_and_rofi_failures_never_run_an_action() {
    for (choice, code, diagnostic) in [
        (&b"1"[..], "0", ""),
        (b"1 \n", "0", ""),
        (b"\xff\n", "0", ""),
        (b"+1\n", "0", ""),
        (b"01\n", "0", ""),
        (b"1\n0\n", "0", ""),
        (b"9\n", "0", ""),
        (b"Shut down\n", "0", ""),
        (b"1\n", "10", ""),
        (b"1\n", "1", ""),
        (b"", "1", "Cannot open display"),
        (b"1\n", "0", "Invalid theme"),
    ] {
        for (first, choice_var, code_var, diag_var) in [
            (true, "CHOICE1", "CODE1", "DIAG1"),
            (false, "CHOICE2", "CODE2", "DIAG2"),
        ] {
            let s = Session::new();
            run(
                s.choose("5\n", "1\n")
                    .env(choice_var, OsStr::from_bytes(choice))
                    .env(code_var, code)
                    .env(diag_var, diagnostic),
                false,
            );
            assert_eq!(s.0.join("args2").exists(), !first);
            s.no_action();
        }
    }
}

#[test]
fn preview_never_runs_an_action_and_has_no_action_cli_bypass() {
    for first in ["1\n", "5\n"] {
        let s = Session::new();
        run(
            s.cmd(&["system", "--preview"])
                .env("CHOICE1", first)
                .env("CHOICE2", "1\n")
                .env("CODE2", "0"),
            true,
        );
        assert!(s.read("args1").contains("Preview: no actions will run"));
        if first == "5\n" {
            assert!(s.read("args2").contains("Preview: no actions will run"));
        }
        s.no_action();
    }
    let s = Session::new();
    run(&mut s.cmd(&["system", "shutdown"]), false);
    assert!(!s.0.join("args1").exists());
    s.no_action();
}

#[test]
fn saved_mode_and_theme_are_read_from_the_selected_state_directory() {
    let s = Session::new();
    let state = s.0.join("state");
    fs::create_dir(&state).unwrap();
    let selection = state.join("vela.state");
    let saved = "VELA 1\npulse silence\ncore abyss\n";
    fs::write(&selection, saved).unwrap();
    run(s.choose("0\n", "").env("VELA_STATE_DIR", &state), true);
    assert!(s.read("args1").contains("#EE3E4D"));
    assert!(s.read("args1").contains("font: \"Sans 12\""));
    assert_eq!(fs::read_to_string(&selection).unwrap(), saved);
    assert!(fs::read_dir(&state).unwrap().count() == 1);
    assert!(!s.0.join(".vela").exists());
    s.no_action();
}

#[test]
fn failed_command_reports_the_error_without_trying_another_action() {
    let s = Session::new();
    let output = run(s.choose("3\n", "1\n").env("ACTION_CODE", "7"), false);
    assert_eq!(s.read("actions"), "bspc quit\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("bspc"));
}

#[test]
fn invalid_state_and_missing_rofi_are_reported_without_executing() {
    let s = Session::new();
    let dir = s.0.join(".vela");
    fs::create_dir(&dir).unwrap();
    let state = dir.join("vela.state");
    fs::write(&state, "bad state\n").unwrap();
    let result = run(&mut s.choose("5\n", "1\n"), false);
    assert!(String::from_utf8_lossy(&result.stderr).contains("invalid vela.state"));
    assert!(!s.0.join("args1").exists());
    s.no_action();

    fs::remove_file(state).unwrap();
    fs::remove_file(s.0.join("rofi")).unwrap();
    let result = run(&mut s.cmd(&["system"]), false);
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("cannot open system menu with Rofi")
    );
    s.no_action();
}
