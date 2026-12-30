use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(label: &str, initial_padding: [u32; 4], with_eww: bool) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("fullscreen-{label}-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let bin = dir.join("bin");
        fs::DirBuilder::new().mode(0o700).create(&bin).unwrap();
        let state = dir.join("state");
        fs::DirBuilder::new().mode(0o700).create(&state).unwrap();

        fs::write(state.join("monitors"), "eDP-1\n").unwrap();
        fs::write(state.join("fullscreen"), "").unwrap();
        fs::write(state.join("top_padding"), format!("{}\n", initial_padding[0])).unwrap();
        fs::write(state.join("bottom_padding"), format!("{}\n", initial_padding[1])).unwrap();
        fs::write(state.join("left_padding"), format!("{}\n", initial_padding[2])).unwrap();
        fs::write(state.join("right_padding"), format!("{}\n", initial_padding[3])).unwrap();

        let bspc = bin.join("bspc");
        fs::write(
            &bspc,
            r#"#!/bin/sh
set -eu
STATE="$HOME/state"
if [ "$1" = "node" ] && [ "${2:-}" = "-t" ] && [ "${3:-}" = "~fullscreen" ]; then
    if [ -s "$STATE/fullscreen" ]; then
        : > "$STATE/fullscreen"
    else
        printf '0x400001\n' > "$STATE/fullscreen"
    fi
    printf 'toggle\n' >> "$STATE/bspc.log"
    exit 0
fi
if [ "$1" = "query" ] && [ "${2:-}" = "-N" ] && [ "${3:-}" = "-d" ] && [ "${4:-}" = "focused" ] && [ "${5:-}" = "-n" ] && [ "${6:-}" = ".fullscreen" ]; then
    if [ -s "$STATE/fullscreen" ]; then
        cat "$STATE/fullscreen"
        exit 0
    fi
    exit 1
fi
if [ "$1" = "query" ] && [ "${2:-}" = "-M" ] && [ "${3:-}" = "--names" ]; then
    cat "$STATE/monitors"
    exit 0
fi
if [ "$1" = "config" ] && [ "${2:-}" = "-m" ]; then
    key="$4"
    val="${5:-}"
    case "$key" in
        top_padding|bottom_padding|left_padding|right_padding)
            if [ -n "$val" ]; then
                printf '%s\n' "$val" > "$STATE/$key"
                printf 'set %s %s\n' "$key" "$val" >> "$STATE/bspc.log"
            else
                cat "$STATE/$key"
            fi
            exit 0
            ;;
    esac
fi
if [ "$1" = "subscribe" ]; then
    printf 'subscribe %s\n' "$*" >> "$STATE/bspc.log"
    # Irrelevant event (floating, not fullscreen) must be ignored.
    printf 'node_state 0x1 0x2 0x400001 floating on\n'
    # Enter fullscreen and emit fullscreen event.
    printf '0x400001\n' > "$STATE/fullscreen"
    printf 'node_state 0x1 0x2 0x400001 fullscreen on\n'
    i=0
    while [ ! -f "$HOME/.vela/fullscreen.state" ] && [ "$i" -lt 100 ]; do
        sleep 0.02
        i=$((i + 1))
    done
    # Switch to an empty desktop (no fullscreen node) and emit desktop_focus.
    : > "$STATE/fullscreen"
    printf 'desktop_focus 0x1 0x3\n'
    i=0
    while [ -f "$HOME/.vela/fullscreen.state" ] && [ "$i" -lt 100 ]; do
        sleep 0.02
        i=$((i + 1))
    done
    exit 0
fi
echo "unexpected bspc call: $*" >&2
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&bspc, fs::Permissions::from_mode(0o700)).unwrap();

        let xdo = bin.join("xdo");
        fs::write(
            &xdo,
            r#"#!/bin/sh
set -eu
STATE="$HOME/state"
if [ "$1" = "id" ] && [ "${2:-}" = "-N" ] && [ "${3:-}" = "Polybar" ]; then
    printf '0x200001\n0x200002\n0x200099\n'
    exit 0
fi
if [ "$1" = "hide" ] || [ "$1" = "show" ]; then
    printf '%s %s\n' "$1" "$2" >> "$STATE/xdo.log"
    exit 0
fi
echo "unexpected xdo call: $*" >&2
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&xdo, fs::Permissions::from_mode(0o700)).unwrap();

        let xprop = bin.join("xprop");
        fs::write(
            &xprop,
            r#"#!/bin/sh
set -eu
if [ "$1" = "-id" ]; then
    case "$2" in
        0x200001|0x200002)
            printf 'WM_CLASS(STRING) = "polybar", "Polybar"\n'
            printf '_NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_DOCK\n'
            exit 0
            ;;
        0x200099)
            printf 'WM_CLASS(STRING) = "polybar", "Polybar"\n'
            printf '_NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_NORMAL\n'
            exit 0
            ;;
    esac
fi
echo "unexpected xprop call: $*" >&2
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&xprop, fs::Permissions::from_mode(0o700)).unwrap();

        if with_eww {
            let eww = bin.join("eww");
            fs::write(
                &eww,
                r#"#!/bin/sh
set -eu
STATE="$HOME/state"
case "${1:-}" in
    active-windows)
        printf '101: vela-dock\n'
        exit 0
        ;;
    close-all)
        printf 'close-all\n' >> "$STATE/eww.log"
        exit 0
        ;;
    open)
        printf 'open %s\n' "$2" >> "$STATE/eww.log"
        exit 0
        ;;
esac
exit 1
"#,
            )
            .unwrap();
            fs::set_permissions(&eww, fs::Permissions::from_mode(0o700)).unwrap();
        }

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

    fn set_fullscreen(&self, id: &str) {
        fs::write(self.0.join("state/fullscreen"), id).unwrap();
    }

    fn padding(&self) -> [u32; 4] {
        let state = self.0.join("state");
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

    fn log(&self, name: &str) -> String {
        fs::read_to_string(self.0.join("state").join(name)).unwrap_or_default()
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
fn toggle_hides_and_restores_verified_bars_and_four_edge_padding() {
    let s = Sandbox::new("toggle", [38, 0, 12, 0], true);
    let state_file = s.0.join(".vela/fullscreen.state");

    s.run(&["fullscreen", "toggle"], true);
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(mode(&state_file), 0o600);
    let saved = fs::read_to_string(&state_file).unwrap();
    assert!(saved.starts_with("VELA FULLSCREEN 1\n"), "{saved}");
    assert_eq!(s.log("xdo.log"), "hide 0x200001\nhide 0x200002\n");
    assert_eq!(s.log("eww.log"), "close-all\n");

    s.run(&["fullscreen", "toggle"], true);
    assert_eq!(s.padding(), [38, 0, 12, 0]);
    assert!(!state_file.exists());
    assert_eq!(
        s.log("xdo.log"),
        "hide 0x200001\nhide 0x200002\nshow 0x200001\nshow 0x200002\n"
    );
    assert_eq!(s.log("eww.log"), "close-all\nopen vela-dock\n");
}

#[test]
fn sync_is_idempotent_and_recovers_on_empty_desktop() {
    let s = Sandbox::new("sync", [0, 32, 0, 0], false);
    let state_file = s.0.join(".vela/fullscreen.state");

    // Empty desktop with no active state is a no-op.
    s.run(&["fullscreen", "sync"], true);
    assert_eq!(s.padding(), [0, 32, 0, 0]);
    assert!(!state_file.exists());
    assert!(s.log("xdo.log").is_empty());

    // Enter fullscreen and sync.
    s.set_fullscreen("0x400001\n");
    s.run(&["fullscreen", "sync"], true);
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert!(state_file.exists());
    let xdo_after_enter = s.log("xdo.log");
    let bspc_after_enter = s.log("bspc.log");

    // Repeat sync while still fullscreen -> completely idempotent.
    s.run(&["fullscreen", "sync"], true);
    assert_eq!(s.log("xdo.log"), xdo_after_enter);
    assert_eq!(s.log("bspc.log"), bspc_after_enter);

    // Switch to empty desktop (no fullscreen node) -> restores bars & padding.
    s.set_fullscreen("");
    s.run(&["fullscreen", "sync"], true);
    assert_eq!(s.padding(), [0, 32, 0, 0]);
    assert!(!state_file.exists());
    assert_eq!(
        s.log("xdo.log"),
        "hide 0x200001\nhide 0x200002\nshow 0x200001\nshow 0x200002\n"
    );

    // Repeat sync on empty desktop -> completely idempotent.
    let xdo_after_exit = s.log("xdo.log");
    let bspc_after_exit = s.log("bspc.log");
    s.run(&["fullscreen", "sync"], true);
    assert_eq!(s.log("xdo.log"), xdo_after_exit);
    assert_eq!(s.log("bspc.log"), bspc_after_exit);
}

#[test]
fn watch_processes_synthetic_bspc_subscribe_events_and_exits_cleanly_on_eof() {
    let s = Sandbox::new("watch", [34, 0, 0, 0], false);
    let state_file = s.0.join(".vela/fullscreen.state");

    s.run(&["fullscreen", "watch"], true);

    assert!(!state_file.exists());
    assert_eq!(s.padding(), [34, 0, 0, 0]);
    assert!(
        s.log("bspc.log")
            .contains("subscribe subscribe node_state desktop_focus monitor_focus"),
        "{}",
        s.log("bspc.log")
    );
    assert_eq!(
        s.log("xdo.log"),
        "hide 0x200001\nhide 0x200002\nshow 0x200001\nshow 0x200002\n"
    );
}

#[test]
fn help_documents_unified_fullscreen_and_keeps_legacy_bar_fullscreen() {
    let s = Sandbox::new("help", [32, 0, 0, 0], false);
    let help = String::from_utf8(s.run(&["--help", "all"], true).stdout).unwrap();
    assert!(help.contains("vela fullscreen <toggle|sync|watch>"), "{help}");
    assert!(help.contains("vela bar fullscreen <enter|exit>"), "{help}");
}
