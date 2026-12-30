use std::fs;
use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox {
    root: PathBuf,
    bin: PathBuf,
}

impl Sandbox {
    fn new(label: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("recovery-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let bin = root.join("bin");
        fs::DirBuilder::new().mode(0o700).create(&bin).unwrap();
        Self { root, bin }
    }

    fn ensure_vela_dir(&self) -> PathBuf {
        let vela = self.root.join(".vela");
        if !vela.exists() {
            fs::DirBuilder::new().mode(0o700).create(&vela).unwrap();
        }
        vela
    }

    fn write_private(&self, rel: &str, content: &str) -> PathBuf {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            if !parent.exists() {
                fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)
                    .unwrap();
            }
        }
        fs::write(&path, content).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        path
    }

    fn stub(&self, name: &str, body: &str) {
        let file = self.bin.join(name);
        fs::write(&file, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn install_canary_stubs(&self) {
        for app in [
            "bspc",
            "xdo",
            "xprop",
            "xwininfo",
            "timeout",
            "polybar",
            "polybar-msg",
            "polybarctl",
        ] {
            self.stub(app, "echo \"$0 $*\" >> \"$HOME/unexpected\"\nexit 1");
        }
    }

    fn run(&self, args: &[&str], display: Option<&str>, ok: bool) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vela"));
        cmd.env_clear()
            .env("HOME", &self.root)
            .env("PATH", &self.bin)
            .args(args);
        if let Some(d) = display {
            cmd.env("DISPLAY", d);
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.success(), ok, "{args:?}: {output:?}");
        assert!(!self.root.join(".vela/native.lock").exists());
        output
    }

    fn run_with_system_path(&self, args: &[&str], display: Option<&str>, ok: bool) -> Output {
        let path = format!("{}:/usr/bin:/bin", self.bin.display());
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vela"));
        cmd.env_clear()
            .env("HOME", &self.root)
            .env("PATH", path)
            .args(args);
        if let Some(d) = display {
            cmd.env("DISPLAY", d);
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.success(), ok, "{args:?}: {output:?}");
        assert!(!self.root.join(".vela/native.lock").exists());
        output
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn current_boot_id() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .unwrap()
        .trim()
        .to_owned()
}

#[test]
fn stale_previous_boot_bar_fullscreen_state_clears_without_ipc_and_unblocks_space() {
    let s = Sandbox::new("stale-boot");
    s.install_canary_stubs();
    let state = s.write_private(
        ".vela/bar-fullscreen.state",
        "VELA BAR FULLSCREEN 1\n00000000-0000-0000-0000-000000000000 :0 \n42\n101 111\n",
    );

    // Space status reports fullscreen recovery pending before clearing.
    let status = s.run(&["space", "status"], Some(":0"), true);
    let stdout = String::from_utf8_lossy(&status.stdout);
    assert!(
        stdout.to_ascii_lowercase().contains("fullscreen"),
        "{stdout}"
    );

    // `vela bar fullscreen exit` clears stale state without running any IPC stub.
    let out = s.run(&["bar", "fullscreen", "exit"], Some(":0"), true);
    let msg = String::from_utf8_lossy(&out.stdout);
    assert!(
        msg.contains("Cleared stale fullscreen bar state from a previous boot or X session"),
        "{msg}"
    );
    assert!(!state.exists());
    assert!(!s.root.join("unexpected").exists());

    // Subsequent `space status` is now unblocked.
    let after = s.run(&["space", "status"], Some(":0"), true);
    assert!(
        String::from_utf8_lossy(&after.stdout).contains("Full workspace is not active."),
        "{after:?}"
    );
}

#[test]
fn stale_same_boot_different_display_bar_fullscreen_clears_without_ipc() {
    let s = Sandbox::new("stale-display");
    s.install_canary_stubs();
    let boot = current_boot_id();
    let state = s.write_private(
        ".vela/bar-fullscreen.state",
        &format!("VELA BAR FULLSCREEN 1\n{boot} :0 \n42\n101 111\n"),
    );

    let out = s.run(&["bar", "fullscreen", "exit"], Some(":99"), true);
    let msg = String::from_utf8_lossy(&out.stdout);
    assert!(
        msg.contains("Cleared stale fullscreen bar state from a previous boot or X session"),
        "{msg}"
    );
    assert!(!state.exists());
    assert!(!s.root.join("unexpected").exists());
}

#[test]
fn same_session_active_bar_fullscreen_state_still_protects_recovery() {
    let s = Sandbox::new("active-session");
    s.install_canary_stubs();
    let boot = current_boot_id();
    let content = format!("VELA BAR FULLSCREEN 1\n{boot} :99 \n42\n101 111\n");
    let state = s.write_private(".vela/bar-fullscreen.state", &content);

    // Space enter MUST still block when state belongs to the current session.
    let enter = s.run(&["space", "enter"], Some(":99"), false);
    assert!(
        String::from_utf8_lossy(&enter.stderr).contains("fullscreen recovery is pending"),
        "{enter:?}"
    );
    assert_eq!(fs::read_to_string(&state).unwrap(), content);

    // Bar refresh --check MUST still defer when state belongs to the current session.
    let refresh = s.run(&["bar", "refresh", "--check"], Some(":99"), false);
    assert!(
        String::from_utf8_lossy(&refresh.stderr).contains("fullscreen recovery is pending"),
        "{refresh:?}"
    );
    assert_eq!(fs::read_to_string(&state).unwrap(), content);
    assert!(!s.root.join("unexpected").exists());
}

#[test]
fn bar_fullscreen_exit_force_discards_corrupt_file_but_refuses_symlinks() {
    let s = Sandbox::new("force-clear");
    s.install_canary_stubs();
    let state = s.write_private(".vela/bar-fullscreen.state", "corrupt garbage\n");

    // Plain exit fails closed on corrupt state and hints at --force.
    let plain = s.run(&["bar", "fullscreen", "exit"], Some(":0"), false);
    let stderr = String::from_utf8_lossy(&plain.stderr);
    assert!(stderr.contains("--force"), "{stderr}");
    assert!(state.exists());

    // `--force` removes the regular corrupt file cleanly without touching bars.
    let forced = s.run(&["bar", "fullscreen", "exit", "--force"], Some(":0"), true);
    let stdout = String::from_utf8_lossy(&forced.stdout);
    assert!(stdout.contains("Discarded fullscreen bar recovery state"), "{stdout}");
    assert!(!state.exists());
    assert!(!s.root.join("unexpected").exists());

    // `--force` refuses symlinks and leaves target untouched.
    let victim = s.root.join("victim.txt");
    fs::write(&victim, "keep me\n").unwrap();
    symlink(&victim, &state).unwrap();
    let sym = s.run(&["bar", "fullscreen", "exit", "--force"], Some(":0"), false);
    assert!(!sym.status.success());
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep me\n");
    assert!(state.symlink_metadata().is_ok());
}

#[test]
fn space_enter_auto_clears_stale_previous_boot_bar_fullscreen_state() {
    let s = Sandbox::new("space-autoclear");
    s.ensure_vela_dir();
    let state = s.write_private(
        ".vela/bar-fullscreen.state",
        "VELA BAR FULLSCREEN 1\n00000000-0000-0000-0000-000000000000 :0 \n42\n101 111\n",
    );

    // No DISPLAY: `space enter` will clear the stale fullscreen state first,
    // then fail on missing local DISPLAY instead of the stale fullscreen deadlock.
    let out = s.run(&["space", "enter"], None, false);
    assert!(!state.exists(), "stale bar-fullscreen.state should have been cleared");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("local DISPLAY"),
        "expected DISPLAY error after clearing stale state, got: {stderr}"
    );
}

#[test]
fn bar_refresh_auto_clears_stale_previous_boot_bar_fullscreen_state() {
    let s = Sandbox::new("refresh-autoclear");
    s.ensure_vela_dir();
    let state = s.write_private(
        ".vela/bar-fullscreen.state",
        "VELA BAR FULLSCREEN 1\n00000000-0000-0000-0000-000000000000 :0 \n42\n101 111\n",
    );

    // `bar refresh` clears stale state before failing on missing local DISPLAY.
    let out = s.run(&["bar", "refresh"], None, false);
    assert!(!state.exists(), "stale bar-fullscreen.state should have been cleared");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("local DISPLAY"),
        "expected DISPLAY error after clearing stale state, got: {stderr}"
    );
}

#[test]
fn vela_recover_clears_stale_states_and_is_idempotent_when_clean() {
    let s = Sandbox::new("recover-stale");
    // Dead eww daemon stub
    s.stub("eww", "exit 1");

    // 1. Stale previous-boot bar-fullscreen.state
    let bar_fs = s.write_private(
        ".vela/bar-fullscreen.state",
        "VELA BAR FULLSCREEN 1\n00000000-0000-0000-0000-000000000000 :0 \n42\n101 111\n",
    );
    // 2. Stale disconnected fullscreen.state (no bspc available / no DISPLAY)
    let unified_fs = s.write_private(
        ".vela/fullscreen.state",
        "VELA FULLSCREEN 1\nmonitor=eDP-1\npadding=36 0 0 0\npolybar=0x200001\neww=none\n",
    );
    // 3. Stale previous-boot bar-space.state
    let space_state = s.write_private(
        ".vela/bar-space.state",
        concat!(
            "VELA BAR SPACE 1\n",
            "00000000-0000-0000-0000-000000000000 0 1 2\n",
            "7 8 19 400 64 1024 768 false\n",
            "active top 51 5\n",
            "10 100 50 0 15 100 36 0 0 51 0\n",
            "11 101 50 100 15 100 36 0 0 51 0\n",
            "12 102 50 200 15 100 36 0 0 51 0\n",
            "13 103 50 300 15 100 36 0 0 51 0\n",
            "14 104 50 400 15 100 36 0 0 51 0\n",
        ),
    );
    // 4. Orphaned eww state (daemon dead)
    let eww_state = s.write_private(".vela/eww/state", "VELA EWW 1\nbar=vela_bar_top\nwidget=closed\n");

    let first = s.run(&["recover"], None, true);
    let stdout = String::from_utf8_lossy(&first.stdout);
    assert!(!bar_fs.exists(), "bar-fullscreen.state remained: {stdout}");
    assert!(!unified_fs.exists(), "fullscreen.state remained: {stdout}");
    assert!(!space_state.exists(), "bar-space.state remained: {stdout}");
    assert!(!eww_state.exists(), "eww/state remained: {stdout}");
    assert!(stdout.to_ascii_lowercase().contains("bar-fullscreen"), "{stdout}");
    assert!(stdout.to_ascii_lowercase().contains("fullscreen"), "{stdout}");
    assert!(stdout.to_ascii_lowercase().contains("workspace") || stdout.to_ascii_lowercase().contains("space"), "{stdout}");
    assert!(stdout.to_ascii_lowercase().contains("eww"), "{stdout}");

    // Second run is completely idempotent and prints clean message.
    let second = s.run(&["recover"], None, true);
    assert_eq!(
        String::from_utf8_lossy(&second.stdout).trim(),
        "No pending recovery state found."
    );
}

#[test]
fn vela_recover_is_clean_without_vela_directory_and_preserves_live_eww() {
    let s = Sandbox::new("recover-clean-and-live-eww");
    // Fresh HOME without .vela directory.
    let clean = s.run(&["recover"], None, true);
    assert_eq!(
        String::from_utf8_lossy(&clean.stdout).trim(),
        "No pending recovery state found."
    );
    assert!(!s.root.join(".vela").exists());

    // Live eww daemon: ping succeeds -> eww/state MUST be preserved.
    s.stub(
        "eww",
        r#"if [ "${3:-}" = "ping" ]; then exit 0; fi
exit 1"#,
    );
    let eww_state = s.write_private(".vela/eww/state", "VELA EWW 1\nbar=vela_bar_top\nwidget=closed\n");
    let out = s.run(&["recover"], None, true);
    assert!(eww_state.exists(), "live eww state must not be cleared");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "No pending recovery state found."
    );
}

#[test]
fn vela_recover_restores_live_unified_fullscreen_and_respects_active_fullscreen() {
    let s = Sandbox::new("recover-live-fullscreen");
    let state_dir = s.root.join("state");
    fs::DirBuilder::new().mode(0o700).create(&state_dir).unwrap();
    fs::write(state_dir.join("fullscreen"), "").unwrap();
    fs::write(state_dir.join("top_padding"), "0\n").unwrap();
    fs::write(state_dir.join("bottom_padding"), "0\n").unwrap();
    fs::write(state_dir.join("left_padding"), "0\n").unwrap();
    fs::write(state_dir.join("right_padding"), "0\n").unwrap();

    s.stub(
        "bspc",
        r#"STATE="$HOME/state"
if [ "$1" = "query" ] && [ "${2:-}" = "-N" ]; then
    if [ -s "$STATE/fullscreen" ]; then
        cat "$STATE/fullscreen"
        exit 0
    fi
    exit 1
fi
if [ "$1" = "config" ] && [ "${2:-}" = "-m" ]; then
    key="$4"
    val="${5:-}"
    if [ -n "$val" ]; then
        printf '%s\n' "$val" > "$STATE/$key"
    else
        cat "$STATE/$key"
    fi
    exit 0
fi
exit 1"#,
    );
    s.stub(
        "xdo",
        r#"printf '%s %s\n' "$1" "$2" >> "$HOME/state/xdo.log"
exit 0"#,
    );

    let fs_file = s.write_private(
        ".vela/fullscreen.state",
        "VELA FULLSCREEN 1\nmonitor=eDP-1\npadding=36 0 0 0\npolybar=0x200001\neww=none\n",
    );

    // While a window is genuinely fullscreen, `vela recover` does NOT discard active state.
    fs::write(state_dir.join("fullscreen"), "0x400001\n").unwrap();
    let active = s.run_with_system_path(&["recover"], Some(":0"), true);
    assert!(fs_file.exists(), "active fullscreen state should remain");
    assert!(
        String::from_utf8_lossy(&active.stdout)
            .to_ascii_lowercase()
            .contains("active"),
        "{active:?}"
    );

    // Once fullscreen ends, `vela recover` restores bars and padding and clears state.
    fs::write(state_dir.join("fullscreen"), "").unwrap();
    let exited = s.run_with_system_path(&["recover"], Some(":0"), true);
    assert!(!fs_file.exists(), "fullscreen state should be cleared after exit");
    assert_eq!(fs::read_to_string(state_dir.join("top_padding")).unwrap().trim(), "36");
    assert_eq!(
        fs::read_to_string(state_dir.join("xdo.log")).unwrap(),
        "show 0x200001\n"
    );
    assert!(
        String::from_utf8_lossy(&exited.stdout)
            .to_ascii_lowercase()
            .contains("restored"),
        "{exited:?}"
    );
}

#[test]
fn help_all_documents_vela_recover_and_bar_fullscreen_force() {
    let s = Sandbox::new("help-recover");
    let help = String::from_utf8(s.run(&["--help", "all"], None, true).stdout).unwrap();
    assert!(help.contains("vela recover"), "{help}");
    assert!(help.contains("vela bar fullscreen <enter|exit>"), "{help}");
    assert!(help.contains("vela bar fullscreen exit --force"), "{help}");
}

#[test]
fn vela_recover_clears_stale_polybar_handoff_and_restores_orphaned_same_session_handoff() {
    // 1. Stale previous-boot polybar-handoff.state is cleared without touching X11.
    let s = Sandbox::new("recover-handoff-stale");
    s.install_canary_stubs();
    let stale = s.write_private(
        ".vela/polybar-handoff.state",
        "VELA POLYBAR HANDOFF 1\n00000000-0000-0000-0000-000000000000 :0 \n0x200001\n0x200002\n",
    );
    let out = s.run(&["recover"], Some(":0"), true);
    assert!(!stale.exists(), "stale polybar-handoff.state should be removed");
    assert!(!s.root.join("unexpected").exists(), "stale handoff must not invoke X11 tools");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.to_ascii_lowercase().contains("polybar"), "{stdout}");

    // 2. Orphaned same-session polybar-handoff.state (no live Eww) restores existing
    // Polybar windows, skips gone windows, and removes state.
    let live = Sandbox::new("recover-handoff-live");
    let boot = current_boot_id();
    let state_dir = live.root.join("state");
    fs::DirBuilder::new().mode(0o700).create(&state_dir).unwrap();
    live.stub(
        "xprop",
        r#"if [ "${1:-}" = "-id" ] && [ "${2:-}" = "0x300001" ]; then
    printf 'WM_CLASS(STRING) = "polybar", "Polybar"\n'
    exit 0
fi
exit 1"#,
    );
    live.stub(
        "xdo",
        r#"printf '%s %s\n' "$1" "$2" >> "$HOME/state/xdo.log"
exit 0"#,
    );
    let handoff = live.write_private(
        ".vela/polybar-handoff.state",
        &format!("VELA POLYBAR HANDOFF 1\n{boot} :99 \n0x300001\n0x300002\n"),
    );
    let out = live.run(&["recover"], Some(":99"), true);
    assert!(!handoff.exists(), "handoff state should be removed after recovery");
    assert_eq!(
        fs::read_to_string(state_dir.join("xdo.log")).unwrap(),
        "show 0x300001\n"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.to_ascii_lowercase().contains("polybar"), "{stdout}");
}
