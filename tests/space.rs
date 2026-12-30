use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Home(PathBuf);

impl Home {
    fn new(label: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("space-{label}-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        for app in ["bspc", "xdo", "xprop", "xwininfo", "timeout", "polybar", "polybar-msg", "polybarctl"] {
            let file = dir.join(app);
            fs::write(&file, "#!/bin/sh\n: > \"$HOME/unexpected\"\nexit 1\n").unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self(dir)
    }

    fn run(&self, args: &[&str], ok: bool) -> Output {
        let result = Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear().env("HOME", &self.0).env("PATH", &self.0).args(args).output().unwrap();
        assert_eq!(result.status.success(), ok, "{result:?}");
        assert!(!self.0.join("unexpected").exists());
        assert!(!self.0.join(".vela/native.lock").exists());
        result
    }
}

impl Drop for Home {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

#[test]
fn status_and_manual_mode_are_read_only_without_a_display_or_state_folder() {
    let home = Home::new("manual");
    let status = home.run(&["space", "status"], true);
    assert!(String::from_utf8_lossy(&status.stdout).contains("Full workspace is not active."));
    home.run(&["space", "exit"], true);
    home.run(&["space", "typo"], false);
    let mode = home.0.join(".cache/bspwm-polybar-mode");
    fs::create_dir(mode.parent().unwrap()).unwrap();
    for value in ["hidden\n", "expanded\n"] {
        fs::write(&mode, value).unwrap();
        for action in ["enter", "status"] {
            assert!(String::from_utf8_lossy(&home.run(&["space", action], true).stdout).contains(value.trim()));
        }
        assert_eq!(fs::read_to_string(&mode).unwrap(), value);
    }
    assert!(!home.0.join(".vela").exists());
}

#[test]
fn a_workspace_record_blocks_reload_fullscreen_and_native_restore_regardless_of_its_contents() {
    let home = Home::new("interlock");
    let dir = home.0.join(".vela");
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let record = dir.join("bar-space.state");
    fs::write(&record, "unreadable progress\n").unwrap();
    fs::set_permissions(&record, fs::Permissions::from_mode(0o600)).unwrap();
    for args in [&["bar", "reload"][..], &["bar", "fullscreen", "enter"], &["native", "restore"]] {
        let error = home.run(args, false).stderr;
        assert!(String::from_utf8_lossy(&error).contains("vela space exit"));
    }
    let error = home.run(&["space", "status"], false).stderr;
    assert!(String::from_utf8_lossy(&error).contains("invalid full workspace recovery"));
    assert_eq!(fs::read_to_string(record).unwrap(), "unreadable progress\n");
}
