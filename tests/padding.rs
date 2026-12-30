use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(label: &str, monitors: &str, initial: [u32; 4]) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("padding-{label}-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let bin = dir.join("bin");
        fs::DirBuilder::new().mode(0o700).create(&bin).unwrap();
        let state = dir.join("bspc-state");
        fs::DirBuilder::new().mode(0o700).create(&state).unwrap();

        fs::write(state.join("monitors"), monitors).unwrap();
        fs::write(state.join("top_padding"), format!("{}\n", initial[0])).unwrap();
        fs::write(state.join("bottom_padding"), format!("{}\n", initial[1])).unwrap();
        fs::write(state.join("left_padding"), format!("{}\n", initial[2])).unwrap();
        fs::write(state.join("right_padding"), format!("{}\n", initial[3])).unwrap();

        let bspc = bin.join("bspc");
        fs::write(
            &bspc,
            r#"#!/bin/sh
set -eu
STATE="$HOME/bspc-state"
if [ "$1" = "query" ] && [ "${2:-}" = "-M" ] && [ "${3:-}" = "--names" ]; then
    cat "$STATE/monitors"
    exit 0
fi
if [ "$1" = "config" ] && [ "${2:-}" = "-m" ]; then
    mon="$3"
    key="$4"
    val="${5:-}"
    case "$key" in
        top_padding|bottom_padding|left_padding|right_padding)
            if [ -n "$val" ]; then
                printf '%s\n' "$val" > "$STATE/$key"
                printf '%s %s %s\n' "$mon" "$key" "$val" >> "$STATE/log"
            else
                cat "$STATE/$key"
            fi
            exit 0
            ;;
    esac
fi
echo "unexpected bspc call: $*" >&2
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&bspc, fs::Permissions::from_mode(0o700)).unwrap();

        Self(dir)
    }

    fn run(&self, args: &[&str], ok: bool) -> Output {
        let path = format!("{}:/usr/bin:/bin", self.0.join("bin").display());
        let output = Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", path)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok, "{args:?}: {output:?}");
        output
    }

    fn padding(&self) -> [u32; 4] {
        let state = self.0.join("bspc-state");
        [
            "top_padding",
            "bottom_padding",
            "left_padding",
            "right_padding",
        ]
        .map(|k| {
            fs::read_to_string(state.join(k))
                .unwrap()
                .trim()
                .parse()
                .unwrap()
        })
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn cycles_all_four_edges_and_hidden_without_stale_padding_then_restores_exact_original() {
    let s = Sandbox::new("cycle", "eDP-1\n", [40, 0, 0, 0]);
    let backup = s.0.join(".vela/padding.backup");

    s.run(&["padding", "top"], true);
    assert_eq!(s.padding(), [40, 0, 0, 0]);
    assert_eq!(mode(&s.0.join(".vela")), 0o700);
    assert_eq!(mode(&backup), 0o600);
    let saved = fs::read_to_string(&backup).unwrap();
    assert!(saved.starts_with("VELA PADDING 1\n"));

    s.run(&["padding", "bottom"], true);
    assert_eq!(s.padding(), [0, 40, 0, 0]);
    assert_eq!(fs::read_to_string(&backup).unwrap(), saved);

    s.run(&["padding", "left"], true);
    assert_eq!(s.padding(), [0, 0, 40, 0]);
    assert_eq!(fs::read_to_string(&backup).unwrap(), saved);

    s.run(&["padding", "right"], true);
    assert_eq!(s.padding(), [0, 0, 0, 40]);
    assert_eq!(fs::read_to_string(&backup).unwrap(), saved);

    s.run(&["padding", "hidden"], true);
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(fs::read_to_string(&backup).unwrap(), saved);

    let status = String::from_utf8(s.run(&["padding", "status"], true).stdout).unwrap();
    assert!(status.contains("eDP-1"), "{status}");
    assert!(status.contains("40"), "{status}");

    s.run(&["padding", "restore"], true);
    assert_eq!(s.padding(), [40, 0, 0, 0]);
    assert!(!backup.exists());
}

#[test]
fn original_restores_asymmetric_padding_and_fallback_thickness_applies_when_zero() {
    let s = Sandbox::new("asym", "HDMI-1\n", [36, 4, 0, 8]);
    let backup = s.0.join(".vela/padding.backup");

    s.run(&["padding", "left"], true);
    assert_eq!(s.padding(), [0, 0, 36, 0]);
    assert!(backup.exists());

    s.run(&["padding", "original"], true);
    assert_eq!(s.padding(), [36, 4, 0, 8]);
    assert!(!backup.exists());

    // Calling original without a backup is a clean no-op.
    s.run(&["padding", "original"], true);
    assert_eq!(s.padding(), [36, 4, 0, 8]);
    assert!(!backup.exists());

    let zero = Sandbox::new("zero", "DP-1\n", [0, 0, 0, 0]);
    zero.run(&["padding", "right"], true);
    assert_eq!(zero.padding(), [0, 0, 0, 32]);
    zero.run(&["padding", "restore"], true);
    assert_eq!(zero.padding(), [0, 0, 0, 0]);
    assert!(!zero.0.join(".vela/padding.backup").exists());
}

#[test]
fn rejects_multi_monitor_and_documents_padding_in_full_help() {
    let s = Sandbox::new("multi", "eDP-1\nHDMI-1\n", [32, 0, 0, 0]);
    let err = String::from_utf8(s.run(&["padding", "left"], false).stderr).unwrap();
    assert!(err.contains("single"), "{err}");
    assert_eq!(s.padding(), [32, 0, 0, 0]);
    assert!(!s.0.join(".vela/padding.backup").exists());

    let help = String::from_utf8(s.run(&["--help", "all"], true).stdout).unwrap();
    assert!(help.contains("vela padding"), "{help}");
}
