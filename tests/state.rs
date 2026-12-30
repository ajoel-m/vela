use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let path =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str], ok: bool) -> String {
        self.with_options(args, &[], ok)
    }

    fn with_options(&self, args: &[&str], options: &[&str], ok: bool) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_vela"))
            .args(args)
            .arg("--state-dir")
            .arg(&self.0)
            .args(options)
            .env_remove("DISPLAY")
            .env("HOME", &self.0)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok, "{args:?} {output:?}");
        if ok {
            String::from_utf8(output.stdout).unwrap()
        } else {
            assert!(output.stdout.is_empty());
            String::from_utf8(output.stderr).unwrap()
        }
    }
}

#[test]
fn missing_current_theme_can_be_diagnosed_and_undone() {
    let dir = Sandbox::new("missing");
    let themes = Sandbox::new("themes");
    let options = ["--themes", themes.0.to_str().unwrap()];
    fs::copy("themes/abyss.theme", themes.0.join("abyss.theme")).unwrap();
    dir.run(&["select", "zero", "abyss"], true);
    dir.run(&["select", "core", "predator"], true);
    assert!(dir
        .with_options(&["doctor"], &options, false)
        .contains("predator.theme"));
    dir.with_options(&["undo"], &options, true);
    assert!(dir.run(&["status"], true).contains("Current: zero abyss"));

    dir.run(&["select", "core", "predator"], true);
    dir.with_options(&["select", "pulse", "abyss"], &options, true);
    dir.with_options(&["undo"], &options, true);
    assert!(dir.run(&["status"], true).contains("Current: zero abyss"));
}

#[test]
fn replaces_missing_sole_theme_without_an_invalid_undo_target() {
    let dir = Sandbox::new("sole");
    let themes = Sandbox::new("replacements");
    let options = ["--themes", themes.0.to_str().unwrap()];
    fs::copy("themes/abyss.theme", themes.0.join("abyss.theme")).unwrap();
    dir.run(&["select", "core", "predator"], true);
    dir.with_options(&["select", "pulse", "abyss"], &options, true);
    dir.with_options(&["doctor"], &options, true);
    dir.run(&["undo"], false);
    assert!(dir.run(&["status"], true).contains("Current: pulse abyss"));
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn status_and_doctor_are_read_only_and_undo_restores_once() {
    let dir = Sandbox::new("history");
    assert!(dir.run(&["status"], true).contains("none"));
    dir.run(&["doctor"], true);
    dir.run(&["undo"], false);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);

    dir.run(&["select", "zero", "abyss"], true);
    dir.run(&["select", "core", "predator"], true);
    dir.run(&["select", "core", "predator"], true);
    dir.run(&["select", "invalid", "abyss"], false);
    dir.run(&["select", "pulse", "missing"], false);
    let status = dir.run(&["status"], true);
    assert!(status.contains("Current: core predator"));
    assert!(status.contains("Previous: zero abyss"));
    dir.run(&["undo"], true);
    dir.run(&["undo"], false);
    assert!(dir.run(&["status"], true).contains("Current: zero abyss"));
}

#[test]
fn refuses_corrupt_or_unrelated_state() {
    let dir = Sandbox::new("corrupt");
    let path = dir.0.join("vela.state");
    for data in ["unrelated", "VELA 1\nzero ../abyss\n", "VELA 1\ncore abyss\nbad"] {
        fs::write(&path, data).unwrap();
        dir.run(&["status"], false);
        dir.run(&["select", "zero", "silence"], false);
        assert_eq!(fs::read_to_string(&path).unwrap(), data);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }
}

#[test]
fn refuses_competing_or_interrupted_writes_but_keeps_status() {
    let dir = Sandbox::new("busy");
    dir.run(&["select", "core", "abyss"], true);
    let tmp = dir.0.join("vela.state.tmp");
    fs::write(&tmp, "incomplete").unwrap();
    dir.run(&["select", "pulse", "silence"], false);
    dir.run(&["undo"], false);
    assert!(dir.run(&["doctor"], false).contains("vela.state.tmp"));
    assert!(dir.run(&["status"], true).contains("Current: core abyss"));
    assert_eq!(fs::read_to_string(tmp).unwrap(), "incomplete");
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_without_touching_their_targets() {
    use std::os::unix::fs::symlink;

    let dir = Sandbox::new("links");
    let target = Sandbox::new("target");
    let linked = dir.0.join("alias");
    symlink(&target.0, &linked).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_vela"))
        .args(["select", "zero", "abyss", "--state-dir"])
        .arg(linked)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(fs::read_dir(&target.0).unwrap().count(), 0);

    let file = target.0.join("original");
    fs::write(&file, "VELA 1\nzero abyss\n").unwrap();
    for name in ["vela.state", "vela.state.tmp"] {
        let link = dir.0.join(name);
        symlink(&file, &link).unwrap();
        dir.run(&["select", "pulse", "predator"], false);
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&file).unwrap(), "VELA 1\nzero abyss\n");
        fs::remove_file(link).unwrap();
    }
}
