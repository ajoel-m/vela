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
        let fake = dir.join("rofi");
        fs::write(
            &fake,
            r#"#!/bin/sh
set -eu
printf '%s\n' "$@" > "$HOME/args"
/bin/cat > "$HOME/menu"
if [ -n "${OTHER:-}" ]; then
    "$OTHER" select core silence --state-dir "$HOME" > "$HOME/other"
fi
printf '%s' "${CHOICE:-}"
printf '%s' "${DIAGNOSTIC:-}" >&2
exit "${RESULT:-0}""#,
        )
        .unwrap();
        fs::set_permissions(fake, fs::Permissions::from_mode(0o700)).unwrap();
        Self(dir)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vela"));
        cmd.env_clear()
            .env("HOME", &self.0)
            .env("VELA_STATE_DIR", &self.0)
            .env("PATH", &self.0)
            .args(args);
        cmd
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn pick(&self, choice: &str, code: &str, ok: bool) {
        let output = self
            .command(&["pick"])
            .env("CHOICE", choice)
            .env("RESULT", code)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok, "{output:?}");
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn fresh_picker_uses_the_existing_private_home_directory() {
    let s = Session::new("pick-home");
    fs::create_dir(s.0.join(".vela")).unwrap();
    let result = s
        .command(&["pick"])
        .env_remove("VELA_STATE_DIR")
        .current_dir(&s.0)
        .env("CHOICE", "0")
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(s.read(".vela/vela.state"), "VELA 1\nzero abyss\n");
    assert!(!s.0.join("vela.state").exists());
}

#[test]
fn picker_highlights_current_and_preserves_undo_without_applying() {
    let s = Session::new("picker");
    s.pick("24\n", "0", true);
    assert_eq!(s.read("vela.state"), "VELA 1\npulse predator\n");
    s.pick("0\n", "0", true);
    let args = s.read("args");
    for option in ["-dmenu", "-no-custom", "-format\ni", "-selected-row\n24", "-theme-str"] {
        assert!(args.contains(option), "{args}");
    }
    assert!(!args.contains("Search applications"));
    let menu = s.read("menu");
    assert!(args.contains("-p\nProfiles\n"));
    assert!(!args.to_ascii_lowercase().contains("vela"));
    assert!(!menu.to_ascii_lowercase().contains("vela"));
    let rows = menu.lines().collect::<Vec<_>>();
    assert_eq!(rows.len(), 27);
    assert!(rows[24].contains("predator") && rows[24].contains("Current"));
    assert_eq!(s.read("vela.state"), "VELA 1\nzero abyss\npulse predator\n");
    assert!(!s.0.join("vela.bspwm.backup").exists());
    let undo = s.command(&["undo", "--state-dir"]).arg(&s.0).output().unwrap();
    assert!(undo.status.success());
    assert_eq!(s.read("vela.state"), "VELA 1\npulse predator\n");
}

#[test]
fn cancellation_invalid_outputs_and_errors_never_change_state() {
    let s = Session::new("cancel");
    s.pick("", "1", false);
    assert!(!s.0.join("vela.state").exists());
    s.pick("2", "0", true);
    let before = s.read("vela.state");
    for diagnostic in ["", "cannot open display\n"] {
        let output = s
            .command(&["pick"])
            .env("RESULT", "1")
            .env("DIAGNOSTIC", diagnostic)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, diagnostic.as_bytes());
        assert_eq!(s.read("vela.state"), before);
    }
    for invalid in ["", " ", "+2", "-1", "27", "01", "1\n2\n", "2\n\n", "5 ", "core abyss"] {
        s.pick(invalid, "0", false);
    }
    s.pick("1\n", "10", false);
    assert_eq!(s.read("vela.state"), before);
    assert!(!s.0.join("vela.state.tmp").exists());
}

#[test]
fn selection_changed_during_picker_is_not_overwritten() {
    let s = Session::new("concurrent");
    s.pick("6", "0", true);
    let output = s
        .command(&["pick"])
        .env("OTHER", env!("CARGO_BIN_EXE_vela"))
        .env("CHOICE", "26")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("changed"));
    assert_eq!(s.read("vela.state"), "VELA 1\ncore silence\nzero predator\n");
    assert!(!s.0.join("vela.state.tmp").exists());
}

#[test]
fn explicit_paths_validate_inventory_before_opening_menu() {
    let s = Session::new("custom-picker");
    let custom = s.0.join("custom");
    fs::create_dir(&custom).unwrap();
    let pick = || {
        s.command(&["pick", "--state-dir"])
            .arg(&custom)
            .arg("--themes")
            .arg(&custom)
            .env("CHOICE", "1")
            .output()
            .unwrap()
    };
    assert!(!pick().status.success());
    let file = custom.join("ink.theme");
    fs::write(&file, "exec=anything").unwrap();
    assert!(!pick().status.success());
    assert!(!s.0.join("menu").exists());
    fs::copy("themes/silence.theme", &file).unwrap();
    assert!(pick().status.success());
    assert_eq!(s.read("menu").lines().count(), 3);
    assert_eq!(s.read("custom/vela.state"), "VELA 1\ncore ink\n");
    assert!(!s.0.join("vela.state").exists());
}
