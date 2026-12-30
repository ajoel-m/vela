mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const PICOM: &str = ".config/picom/picom.conf";
const POLLING: &str = ".config/polybar/current.ini";
const WORKSPACE: &str = ".config/polybar/workspace.ini";

const EDGE_BARS: &str = "[global/wm]\ninclude-file = ~/.config/polybar/colors.ini\n\
[bar/main]\nheight = 24\nbottom = true\n\
[bar/primary]\ninherit = bar/main\nbottom = false\noffset-y = 6\n\
[bar/secondary]\ninherit = bar/main\nbottom = false\noffset-y = 7\n\
[bar/log]\ninherit = bar/main\nbottom = false\noffset-y = 8\n\
[bar/top]\ninherit = bar/main\nbottom = false\noffset-y = 9\n\
modules-center = cpu ram brightness alsa battery network\n\
[bar/terciary]\ninherit = bar/main\nbottom = false\noffset-y = 10\nmodules-center = ip\n\
[module/cpu]\ntype = internal/cpu\ninterval = 1\n\
[module/ram]\ntype = internal/memory\ninterval = 2\n";

const EDGE_WORKSPACE: &str = "[global/wm]\ninclude-file = ~/.config/polybar/colors.ini\n\
[bar/main]\nbottom = true\nfont-0 = \"Iosevka Nerd Font:size=18;5\"\n\
[bar/primary]\ninherit = bar/main\nbottom = false\noffset-y = 6\nmodules-center = workspaces\n";

const PICOM_ORIG: &str = "shadow = false; fading = false; corner-radius = 15.0;\n\
active-opacity = 1.0; inactive-opacity = 0.8; frame-opacity = 0.5;\n\
opacity-rule = [ \"90:class_g != 'Rofi'\" ];\n";

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(label: &str, initial_padding: [u32; 4]) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("unified-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        common::native_files(&dir);

        fs::create_dir_all(dir.join(".config/picom")).unwrap();
        fs::write(dir.join(PICOM), PICOM_ORIG).unwrap();
        fs::write(dir.join(POLLING), EDGE_BARS).unwrap();
        fs::write(dir.join(WORKSPACE), EDGE_WORKSPACE).unwrap();

        let bin = dir.join("bin");
        fs::DirBuilder::new().mode(0o700).create(&bin).unwrap();
        let state = dir.join("fake-state");
        fs::DirBuilder::new().mode(0o700).create(&state).unwrap();

        fs::write(state.join("focused_border_color"), "#123456\n").unwrap();
        fs::write(state.join("normal_border_color"), "#334455\n").unwrap();
        fs::write(state.join("border_width"), "1\n").unwrap();
        fs::write(state.join("window_gap"), "12\n").unwrap();
        fs::write(state.join("monitors"), "eDP-1\n").unwrap();
        fs::write(state.join("top_padding"), format!("{}\n", initial_padding[0])).unwrap();
        fs::write(state.join("bottom_padding"), format!("{}\n", initial_padding[1])).unwrap();
        fs::write(state.join("left_padding"), format!("{}\n", initial_padding[2])).unwrap();
        fs::write(state.join("right_padding"), format!("{}\n", initial_padding[3])).unwrap();

        let bspc = bin.join("bspc");
        fs::write(
            &bspc,
            r#"#!/bin/sh
set -eu
STATE="$HOME/fake-state"
printf '%s\n' "$*" >> "$STATE/bspc.log"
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
            else
                cat "$STATE/$key"
            fi
            exit 0
            ;;
    esac
fi
if [ "$1" = "config" ]; then
    case "$2" in
        focused_border_color|normal_border_color|border_width|window_gap|ignore_ewmh_struts)
            if [ "$#" = 2 ]; then
                cat "$STATE/$2"
            else
                printf '%s\n' "$3" > "$STATE/$2"
            fi
            exit 0
            ;;
    esac
fi
echo "unexpected bspc call: $*" >&2
exit 9
"#,
        )
        .unwrap();
        fs::set_permissions(&bspc, fs::Permissions::from_mode(0o700)).unwrap();

        let feh = bin.join("feh");
        fs::write(
            &feh,
            r#"#!/bin/sh
set -eu
[ "$#" = 3 ] && [ "$1" = --no-fehbg ] && [ "$2" = --bg-fill ]
[ -f "$3" ]
printf '%s\n' "${3##*/}" > "$HOME/fake-state/wallpaper"
"#,
        )
        .unwrap();
        fs::set_permissions(&feh, fs::Permissions::from_mode(0o700)).unwrap();

        let eww = bin.join("eww");
        fs::write(
            &eww,
            r#"#!/bin/sh
set -eu
STATE="$HOME/fake-state"
[ "${1:-}" = "-c" ]
[ "${2:-}" = "$HOME/.vela/eww" ]
shift 2
printf '%s\n' "$*" >> "$STATE/eww.log"
CMD="${1:-}"
shift || true
case "$CMD" in
    ping)
        [ -f "$STATE/eww.running" ] && { echo "pong"; exit 0; }
        exit 1
        ;;
    daemon)
        : > "$STATE/eww.running"
        : > "$STATE/eww.windows"
        exit 0
        ;;
    reload)
        [ -f "$STATE/eww.running" ] || exit 1
        exit 0
        ;;
    kill)
        rm -f "$STATE/eww.running" "$STATE/eww.windows"
        exit 0
        ;;
    open)
        [ -f "$STATE/eww.running" ] || exit 1
        win="$1"
        if ! grep -qx "$win" "$STATE/eww.windows" 2>/dev/null; then
            printf '%s\n' "$win" >> "$STATE/eww.windows"
        fi
        exit 0
        ;;
    close)
        [ -f "$STATE/eww.running" ] || exit 0
        for win in "$@"; do
            if [ -f "$STATE/eww.windows" ]; then
                grep -vx "$win" "$STATE/eww.windows" > "$STATE/eww.windows.tmp" || true
                mv "$STATE/eww.windows.tmp" "$STATE/eww.windows"
            fi
        done
        exit 0
        ;;
    close-all)
        [ -f "$STATE/eww.running" ] || exit 0
        : > "$STATE/eww.windows"
        exit 0
        ;;
    update)
        [ -f "$STATE/eww.running" ] || exit 1
        for pair in "$@"; do
            printf '%s\n' "$pair" >> "$STATE/eww.updates"
        done
        exit 0
        ;;
    active-windows)
        [ -f "$STATE/eww.running" ] || exit 1
        if [ -f "$STATE/eww.windows" ]; then
            n=100
            while IFS= read -r w; do
                [ -z "$w" ] && continue
                n=$((n + 1))
                printf '%d: %s\n' "$n" "$w"
            done < "$STATE/eww.windows"
        fi
        exit 0
        ;;
esac
echo "unexpected eww call: $CMD $*" >&2
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&eww, fs::Permissions::from_mode(0o700)).unwrap();

        let playerctl = bin.join("playerctl");
        fs::write(
            &playerctl,
            "#!/bin/sh\ncase \"${1:-}\" in\n  status) printf 'Playing\\n' ;;\n  metadata) printf 'Artist\\tTrack\\n' ;;\nesac\n",
        )
        .unwrap();
        fs::set_permissions(&playerctl, fs::Permissions::from_mode(0o700)).unwrap();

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

    fn menu(&self, input: &str) -> String {
        let path = format!("{}:/usr/bin:/bin", self.0.join("bin").display());
        let mut child = Command::new(env!("CARGO_BIN_EXE_vela"))
            .arg("menu")
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", path)
            .env("TERM", "dumb")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn write_profile(&self, name: &str, mode: &str, theme: &str, edge: &str, backend: &str, motion: &str, size: &str) {
        let dir = self.0.join(".vela/profiles");
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(self.0.join(".vela"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let body = format!(
            "VELA PROFILE 2\nmode={mode}\ntheme={theme}\nwallpaper={theme}\nbar_palette={theme}\nbar_edge={edge}\nbar_backend={backend}\nopacity=original\nmotion={motion}\npanel_items=time,battery,cpu\npanel_size={size}\npanel_position=upper-right\n"
        );
        let path = dir.join(format!("{name}.profile"));
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn padding(&self) -> [u32; 4] {
        let state = self.0.join("fake-state");
        ["top_padding", "bottom_padding", "left_padding", "right_padding"].map(|k| {
            fs::read_to_string(state.join(k))
                .unwrap()
                .trim()
                .parse()
                .unwrap()
        })
    }

    fn active_eww_windows(&self) -> Vec<String> {
        fs::read_to_string(self.0.join("fake-state/eww.windows"))
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }

    fn eww_running(&self) -> bool {
        self.0.join("fake-state/eww.running").exists()
    }

    fn eww_log(&self) -> String {
        fs::read_to_string(self.0.join("fake-state/eww.log")).unwrap_or_default()
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.0.join(rel)).unwrap()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn pulse_left_eww_motion_orchestrates_picom_eww_padding_and_restores_byte_exact() {
    let s = Sandbox::new("pulse-left-eww", [32, 0, 0, 0]);
    let original_picom = s.read(PICOM);
    let original_polling = s.read(POLLING);
    let original_workspace = s.read(WORKSPACE);

    s.write_profile("dock", "pulse", "predator", "left", "eww", "on", "regular");

    // Apply without DISPLAY or Polybar controller: Eww backend must not trigger Polybar refresh.
    s.run(&["profile", "dock"], true);

    // Picom v12.5 native animations active.
    let picom = s.read(PICOM);
    assert!(picom.contains("animations = ("), "{picom}");
    assert!(picom.contains("preset = \"appear\""), "{picom}");
    assert!(picom.contains("fade-in-step = 0.16;"), "{picom}");

    // Eww rendered and opened vela_bar_left with pure ASCII stylesheet and deployed scripts.
    assert!(s.0.join(".vela/eww/eww.yuck").is_file());
    assert!(s.0.join(".vela/eww/eww.scss").is_file());
    assert!(s.read(".vela/eww/eww.scss").is_ascii());
    assert!(s.read(".vela/eww/eww.yuck").contains(":distance \"36px\" :side \"left\""));
    assert!(s.0.join(".vela/eww/scripts/sysinfo.sh").is_file());
    assert!(s.0.join(".vela/eww/scripts/pulse_wallpaper.py").is_file());
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_left"]);

    // Manual 4-edge paddings are reset to 0 with EWMH struts enabled (zero residual gaps),
    // while original padding is backed up for --restore.
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(s.read("fake-state/ignore_ewmh_struts").trim(), "false");
    assert!(s.0.join(".vela/padding.backup").is_file());

    // Restore stops Eww, restores exact 4-edge padding, and restores byte-exact picom.conf.
    s.run(&["profile", "--restore"], true);
    assert!(!s.eww_running());
    assert!(!s.0.join(".vela/eww/state").exists());
    assert_eq!(s.padding(), [32, 0, 0, 0]);
    assert!(!s.0.join(".vela/padding.backup").exists());
    assert_eq!(s.read(PICOM), original_picom);
    assert_eq!(s.read(POLLING), original_polling);
    assert_eq!(s.read(WORKSPACE), original_workspace);
}

#[test]
fn hidden_edge_stops_eww_zeros_padding_allows_floating_widget_and_restores() {
    let s = Sandbox::new("hidden-widget", [36, 4, 0, 0]);
    s.write_profile("dock", "core", "abyss", "left", "auto", "off", "compact");
    s.write_profile("zen", "zero", "silence", "hidden", "auto", "off", "compact");

    // Start with an active Eww left bar (compact = 48px EWMH strut, 0 manual padding).
    s.run(&["profile", "dock"], true);
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_left"]);
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(s.read("fake-state/ignore_ewmh_struts").trim(), "false");

    // Switch to Hidden: stops Eww (0 MB idle RAM) and disables EWMH struts.
    s.run(&["profile", "zen"], true);
    assert!(!s.eww_running());
    assert!(!s.0.join(".vela/eww/state").exists());
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(s.read("fake-state/ignore_ewmh_struts").trim(), "true");

    // Floating widget still opens on demand while bar stays hidden.
    s.run(&["widget", "toggle"], true);
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_widget"]);

    // Restore closes floating widget, stops Eww, and restores exact asymmetric padding.
    s.run(&["profile", "--restore"], true);
    assert!(!s.eww_running());
    assert!(!s.0.join(".vela/eww/state").exists());
    assert_eq!(s.padding(), [36, 4, 0, 0]);
    assert!(!s.0.join(".vela/padding.backup").exists());
}

#[test]
fn polybar_top_to_bottom_syncs_padding_without_stale_top_and_never_spawns_eww() {
    let s = Sandbox::new("polybar-edges", [36, 0, 0, 0]);
    fs::create_dir_all(s.0.join(".cache")).unwrap();
    fs::write(s.0.join(".cache/bspwm-polybar-mode"), "hidden\n").unwrap();

    s.write_profile("top-bar", "core", "abyss", "top", "auto", "off", "regular");
    s.write_profile("bot-bar", "core", "abyss", "bottom", "polybar", "off", "regular");

    s.run(&["profile", "top-bar"], true);
    assert_eq!(s.padding(), [36, 0, 0, 0]);
    assert!(s.eww_log().is_empty(), "Polybar profile must not spawn eww");

    s.run(&["profile", "bot-bar"], true);
    assert_eq!(s.padding(), [0, 36, 0, 0]);
    assert!(s.eww_log().is_empty(), "Polybar profile must not spawn eww");

    s.run(&["profile", "--restore"], true);
    assert_eq!(s.padding(), [36, 0, 0, 0]);
    assert!(!s.0.join(".vela/padding.backup").exists());
    assert!(s.eww_log().is_empty());
}

#[test]
fn editor_configures_vertical_eww_auto_corrects_polybar_and_saves_v2_profile() {
    let s = Sandbox::new("editor-v2", [32, 0, 0, 0]);
    // Home: 3 (Pulse)
    // Draft: 3 (Appearance)
    //   5 (Bar backend) -> 2 (Polybar)
    //   4 (Regular bar edge) -> 4 (Left) -> should auto-switch backend to Auto!
    //   5 (Bar backend) -> 3 (Eww)
    //   8 (Back to Draft)
    // Draft: 7 (Save without applying) -> "left-eww"
    // Draft: 9 (Back to Home)
    // Home: 6 (Exit)
    let out = s.menu("3\n3\n5\n2\n4\n4\n5\n3\n8\n7\nleft-eww\n9\n6\n");
    assert!(out.contains("Auto"), "expected auto-switch notice: {out}");
    assert!(out.contains("Saved without applying: left-eww"), "{out}");

    let saved = s.read(".vela/profiles/left-eww.profile");
    assert!(saved.starts_with("VELA PROFILE 2\n"), "{saved}");
    assert!(saved.contains("bar_edge=left\n"), "{saved}");
    assert!(saved.contains("bar_backend=eww\n"), "{saved}");

    // Also configure Hidden edge and save.
    let out_hidden = s.menu("1\n3\n4\n6\n8\n7\nzen-bar\n9\n6\n");
    assert!(out_hidden.contains("Saved without applying: zen-bar"), "{out_hidden}");
    let hidden = s.read(".vela/profiles/zen-bar.profile");
    assert!(hidden.starts_with("VELA PROFILE 2\n"), "{hidden}");
    assert!(hidden.contains("bar_edge=hidden\n"), "{hidden}");
}

#[test]
fn horizontal_eww_bottom_uses_exact_height_and_transition_to_polybar_original_stops_eww() {
    let s = Sandbox::new("horiz-eww-to-polybar", [32, 0, 0, 0]);
    fs::create_dir_all(s.0.join(".cache")).unwrap();
    fs::write(s.0.join(".cache/bspwm-polybar-mode"), "hidden\n").unwrap();
    // Remove workspace.ini to prove Eww bottom bar never requires Polybar placement files.
    fs::remove_file(s.0.join(WORKSPACE)).unwrap();

    s.write_profile("eww-bot", "pulse", "abyss", "bottom", "eww", "off", "large");
    s.write_profile("poly-orig", "core", "abyss", "original", "auto", "off", "regular");

    s.run(&["profile", "eww-bot"], true);
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_bottom"]);
    // Horizontal Large Eww bar reserves 36px via EWMH struts and zeros manual paddings.
    assert!(s.read(".vela/eww/eww.yuck").contains(":distance \"36px\" :side \"bottom\""));
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(s.read("fake-state/ignore_ewmh_struts").trim(), "false");

    // Transition back to Polybar Original: stops Eww cleanly and restores original padding.
    s.run(&["profile", "poly-orig"], true);
    assert!(!s.eww_running());
    assert!(!s.0.join(".vela/eww/state").exists());
    assert_eq!(s.padding(), [32, 0, 0, 0]);
    assert!(!s.0.join(".vela/padding.backup").exists());
}

#[test]
fn daily_presets_pulse_zero_core_and_restore_handoff_polybar_reversibly() {
    let s = Sandbox::new("daily-polybar-handoff", [36, 4, 0, 0]);
    fs::create_dir_all(s.0.join(".cache")).unwrap();
    fs::write(s.0.join(".cache/bspwm-polybar-mode"), "hidden\n").unwrap();

    let original_picom = s.read(PICOM);
    let original_polling = s.read(POLLING);
    let original_workspace = s.read(WORKSPACE);

    // Simulate 3 Polybar windows: 2 mapped (0x400001, 0x400002) and 1 already unmapped (0x400003).
    let state = s.0.join("fake-state");
    fs::write(state.join("polybar.ids"), "0x400001\n0x400002\n0x400003\n").unwrap();
    fs::write(state.join("win_0x400001"), "IsViewable\n").unwrap();
    fs::write(state.join("win_0x400002"), "IsViewable\n").unwrap();
    fs::write(state.join("win_0x400003"), "IsUnMapped\n").unwrap();

    let bin = s.0.join("bin");
    let xdo = bin.join("xdo");
    fs::write(
        &xdo,
        r#"#!/bin/sh
set -eu
STATE="$HOME/fake-state"
printf '%s\n' "$*" >> "$STATE/xdo.log"
if [ "$1" = "id" ] && [ "${2:-}" = "-N" ] && [ "${3:-}" = "Polybar" ]; then
    cat "$STATE/polybar.ids"
    exit 0
fi
if [ "$1" = "hide" ]; then
    printf 'IsUnMapped\n' > "$STATE/win_$2"
    exit 0
fi
if [ "$1" = "show" ]; then
    printf 'IsViewable\n' > "$STATE/win_$2"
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
STATE="$HOME/fake-state"
if [ "$1" = "-id" ] && [ -f "$STATE/win_$2" ]; then
    printf 'WM_CLASS(STRING) = "polybar", "Polybar"\n'
    exit 0
fi
exit 1
"#,
    )
    .unwrap();
    fs::set_permissions(&xprop, fs::Permissions::from_mode(0o700)).unwrap();

    let xwininfo = bin.join("xwininfo");
    fs::write(
        &xwininfo,
        r#"#!/bin/sh
set -eu
STATE="$HOME/fake-state"
if [ "$1" = "-id" ] && [ -f "$STATE/win_$2" ]; then
    state=$(cat "$STATE/win_$2")
    printf 'xwininfo: Window id: %s "polybar"\n  Map State: %s\n' "$2" "$state"
    exit 0
fi
exit 1
"#,
    )
    .unwrap();
    fs::set_permissions(&xwininfo, fs::Permissions::from_mode(0o700)).unwrap();

    let run_display = |args: &[&str]| {
        let path = format!("{}:/usr/bin:/bin", s.0.join("bin").display());
        let out = Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &s.0)
            .env("PATH", path)
            .env("DISPLAY", ":99")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        out
    };

    // 1. Pulse: hides mapped Polybar windows (ignoring already-unmapped 0x400003),
    // starts Eww top bar (48px EWMH strut, 0 manual padding), writes Picom v12.5 animations.
    run_display(&["profile", "pulse"]);
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_top"]);
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(s.read("fake-state/ignore_ewmh_struts").trim(), "false");
    assert!(s.read(PICOM).contains("animations = ("));
    assert_eq!(s.read("fake-state/win_0x400001").trim(), "IsUnMapped");
    assert_eq!(s.read("fake-state/win_0x400002").trim(), "IsUnMapped");
    assert_eq!(s.read("fake-state/win_0x400003").trim(), "IsUnMapped");
    let handoff_state = s.read(".vela/polybar-handoff.state");
    assert!(handoff_state.starts_with("VELA POLYBAR HANDOFF 1\n"));
    assert!(handoff_state.contains("0x400001\n"));
    assert!(handoff_state.contains("0x400002\n"));
    assert!(!handoff_state.contains("0x400003"));

    // 2. Zero: stops Eww (0 MB idle RAM), keeps Polybar hidden (idempotent, preserves original window list!),
    // zeroes all padding, disables Picom animations/shadows/fading/radius, keeps 0.90/0.70 focus opacity.
    run_display(&["profile", "zero"]);
    assert!(!s.eww_running());
    assert!(!s.0.join(".vela/eww/state").exists());
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(s.read("fake-state/ignore_ewmh_struts").trim(), "true");
    let zero_picom = s.read(PICOM);
    assert!(!zero_picom.contains("animations = ("));
    assert!(zero_picom.contains("shadow = false;"), "{zero_picom}");
    assert!(zero_picom.contains("fading = false;"), "{zero_picom}");
    assert!(zero_picom.contains("corner-radius = 0;"), "{zero_picom}");
    assert!(zero_picom.contains("inactive-opacity = 0.7;"), "{zero_picom}");
    assert!(zero_picom.contains("frame-opacity = 1.0;"), "{zero_picom}");
    assert!(zero_picom.contains("inactive-opacity-override = false;"), "{zero_picom}");
    assert!(zero_picom.contains("100:class_g = 'eww'"), "{zero_picom}");
    assert!(zero_picom.contains("90:focused &&"), "{zero_picom}");
    assert!(zero_picom.contains("focus-exclude = ["), "{zero_picom}");
    assert!(!zero_picom.contains("firefox"), "{zero_picom}");
    assert_eq!(s.read(".vela/polybar-handoff.state"), handoff_state);

    // 3. Core: uses static Eww top bar (Abyss palette, 0 animated wallpaper), keeps Polybar hidden cleanly.
    run_display(&["profile", "core"]);
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_top"]);
    assert_eq!(s.read(".vela/polybar-handoff.state"), handoff_state);
    assert_eq!(s.read("fake-state/win_0x400001").trim(), "IsUnMapped");
    assert_eq!(s.read("fake-state/win_0x400002").trim(), "IsUnMapped");
    assert_eq!(s.read("fake-state/win_0x400003").trim(), "IsUnMapped");
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(s.read("fake-state/ignore_ewmh_struts").trim(), "false");
    let core_picom = s.read(PICOM);
    assert!(core_picom.contains("inactive-opacity = 0.7;"), "{core_picom}");
    assert!(core_picom.contains("frame-opacity = 1.0;"), "{core_picom}");
    assert!(core_picom.contains("inactive-opacity-override = false;"), "{core_picom}");
    assert!(core_picom.contains("100:class_g = 'eww'"), "{core_picom}");
    assert!(core_picom.contains("90:focused &&"), "{core_picom}");
    assert!(!core_picom.contains("firefox"), "{core_picom}");
    assert!(!core_picom.contains("90:class_g != 'Rofi'"), "{core_picom}");

    // 4. Switch to Pulse again, then run `vela profile --restore`:
    // stops Eww, restores hidden Polybar windows, restores exact 4-edge padding & byte-exact configs.
    run_display(&["profile", "pulse"]);
    assert!(s.eww_running());
    assert!(s.0.join(".vela/polybar-handoff.state").is_file());
    assert_eq!(s.read("fake-state/win_0x400001").trim(), "IsUnMapped");
    assert_eq!(s.read("fake-state/win_0x400002").trim(), "IsUnMapped");

    run_display(&["profile", "--restore"]);
    assert!(!s.eww_running());
    assert!(!s.0.join(".vela/eww/state").exists());
    assert!(!s.0.join(".vela/polybar-handoff.state").exists());
    assert_eq!(s.read("fake-state/win_0x400001").trim(), "IsViewable");
    assert_eq!(s.read("fake-state/win_0x400002").trim(), "IsViewable");
    assert_eq!(s.read("fake-state/win_0x400003").trim(), "IsUnMapped");
    assert_eq!(s.padding(), [36, 4, 0, 0]);
    assert!(!s.0.join(".vela/padding.backup").exists());
    assert_eq!(s.read(PICOM), original_picom);
    assert_eq!(s.read(POLLING), original_polling);
    assert_eq!(s.read(WORKSPACE), original_workspace);
}

#[test]
fn polybar_handoff_handles_zero_windows_gone_windows_and_stale_sessions() {
    let s = Sandbox::new("polybar-handoff-edges", [32, 0, 0, 0]);
    fs::create_dir_all(s.0.join(".cache")).unwrap();
    fs::write(s.0.join(".cache/bspwm-polybar-mode"), "hidden\n").unwrap();

    let state = s.0.join("fake-state");
    fs::write(state.join("polybar.ids"), "").unwrap();

    let bin = s.0.join("bin");
    let xdo = bin.join("xdo");
    fs::write(
        &xdo,
        r#"#!/bin/sh
set -eu
STATE="$HOME/fake-state"
printf '%s\n' "$*" >> "$STATE/xdo.log"
if [ "$1" = "id" ] && [ "${2:-}" = "-N" ] && [ "${3:-}" = "Polybar" ]; then
    if [ -s "$STATE/polybar.ids" ]; then
        cat "$STATE/polybar.ids"
        exit 0
    fi
    exit 1
fi
if [ "$1" = "hide" ]; then
    printf 'IsUnMapped\n' > "$STATE/win_$2"
    exit 0
fi
if [ "$1" = "show" ]; then
    printf 'IsViewable\n' > "$STATE/win_$2"
    exit 0
fi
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
STATE="$HOME/fake-state"
if [ "$1" = "-id" ] && [ -f "$STATE/win_$2" ]; then
    printf 'WM_CLASS(STRING) = "polybar", "Polybar"\n'
    exit 0
fi
exit 1
"#,
    )
    .unwrap();
    fs::set_permissions(&xprop, fs::Permissions::from_mode(0o700)).unwrap();

    let xwininfo = bin.join("xwininfo");
    fs::write(
        &xwininfo,
        r#"#!/bin/sh
set -eu
STATE="$HOME/fake-state"
if [ "$1" = "-id" ] && [ -f "$STATE/win_$2" ]; then
    printf 'xwininfo: Window id: %s "polybar"\n  Map State: %s\n' "$2" "$(cat "$STATE/win_$2")"
    exit 0
fi
exit 1
"#,
    )
    .unwrap();
    fs::set_permissions(&xwininfo, fs::Permissions::from_mode(0o700)).unwrap();

    let run_display = |args: &[&str]| {
        let path = format!("{}:/usr/bin:/bin", s.0.join("bin").display());
        let out = Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &s.0)
            .env("PATH", path)
            .env("DISPLAY", ":99")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        out
    };

    s.write_profile("poly-orig", "core", "abyss", "original", "polybar", "off", "regular");

    // 1. Zero Polybar windows: Pulse succeeds cleanly and creates no handoff state.
    run_display(&["profile", "pulse"]);
    assert!(s.eww_running());
    assert!(!s.0.join(".vela/polybar-handoff.state").exists());

    // 2. Stale previous-boot handoff state is deleted cleanly on Polybar profile without calling `xdo show`.
    let handoff = s.0.join(".vela/polybar-handoff.state");
    fs::write(
        &handoff,
        "VELA POLYBAR HANDOFF 1\n00000000-0000-0000-0000-000000000000 :99 \n0x999001\n",
    )
    .unwrap();
    fs::set_permissions(&handoff, fs::Permissions::from_mode(0o600)).unwrap();
    let _ = fs::remove_file(state.join("xdo.log"));
    run_display(&["profile", "poly-orig"]);
    assert!(!handoff.exists());
    let log = fs::read_to_string(state.join("xdo.log")).unwrap_or_default();
    assert!(!log.contains("show"), "stale state must not call xdo show: {log}");

    // 3. Hide 2 Polybar windows on Pulse, remove 1 window while hidden, restore cleanly on Polybar profile.
    fs::write(state.join("polybar.ids"), "0x500001\n0x500002\n").unwrap();
    fs::write(state.join("win_0x500001"), "IsViewable\n").unwrap();
    fs::write(state.join("win_0x500002"), "IsViewable\n").unwrap();
    run_display(&["profile", "pulse"]);
    assert!(handoff.is_file());

    // Simulate 0x500002 closing while hidden.
    fs::remove_file(state.join("win_0x500002")).unwrap();
    run_display(&["profile", "poly-orig"]);
    assert!(!handoff.exists());
    assert_eq!(s.read("fake-state/win_0x500001").trim(), "IsViewable");
    assert!(!state.join("win_0x500002").exists());
}

#[test]
fn polybarctl_handoff_expands_for_eww_presets_and_restores_on_profile_restore() {
    let s = Sandbox::new("polybarctl-live", [51, 0, 0, 0]);
    let original_picom = s.read(PICOM);
    let original_polling = s.read(POLLING);
    let original_workspace = s.read(WORKSPACE);

    let local_bin = s.0.join(".local/bin");
    fs::create_dir_all(&local_bin).unwrap();
    let ctl = local_bin.join("polybarctl");
    fs::write(
        &ctl,
        r#"#!/bin/sh
set -eu
printf '%s\n' "$1" >> "$HOME/fake-state/polybarctl.log"
"#,
    )
    .unwrap();
    fs::set_permissions(&ctl, fs::Permissions::from_mode(0o700)).unwrap();

    // 1. Core (Eww static) calls polybarctl expand, starts vela_bar_top, resets padding to 0.
    s.run(&["profile", "core"], true);
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_top"]);
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(s.read("fake-state/ignore_ewmh_struts").trim(), "false");
    assert_eq!(s.read("fake-state/polybarctl.log"), "expand\n");
    assert!(s.0.join(".vela/polybarctl-handoff.state").is_file());

    // 2. Pulse and Zero stay idempotent on polybarctl expand.
    s.run(&["profile", "pulse"], true);
    assert!(s.eww_running());
    assert_eq!(s.read("fake-state/polybarctl.log"), "expand\n");

    s.run(&["profile", "zero"], true);
    assert!(!s.eww_running());
    assert_eq!(s.read("fake-state/polybarctl.log"), "expand\n");
    assert_eq!(s.read("fake-state/ignore_ewmh_struts").trim(), "true");

    // 3. Restore stops Eww, clears handoff state, resets padding, invokes polybarctl on, and restores configs.
    s.run(&["profile", "--restore"], true);
    assert!(!s.eww_running());
    assert!(!s.0.join(".vela/polybarctl-handoff.state").exists());
    assert_eq!(s.read("fake-state/polybarctl.log"), "expand\non\n");
    assert_eq!(s.read("fake-state/ignore_ewmh_struts").trim(), "false");
    assert_eq!(s.read(PICOM), original_picom);
    assert_eq!(s.read(POLLING), original_polling);
    assert_eq!(s.read(WORKSPACE), original_workspace);
}

#[test]
fn profile_mode_theme_applies_daily_eww_recipe_with_forest_and_per_mode_kitty_opacity() {
    let s = Sandbox::new("pro-live-forest", [32, 0, 0, 0]);
    let original_picom = s.read(PICOM);
    let original_kitty = s.read(".config/kitty/bspwm.conf");

    // Core + Forest -> transparent Eww top bar, Forest palette, Core Kitty opacity 0.94.
    s.run(&["profile", "core", "forest"], true);
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_top"]);
    assert_eq!(s.read("fake-state/wallpaper").trim(), "forest.png");
    let core_scss = s.read(".vela/eww/eww.scss");
    assert!(core_scss.is_ascii());
    assert!(core_scss.contains("border: 1px solid transparent;"), "{core_scss}");
    assert!(core_scss.contains("rgba(240, 242, 245, 0.10)"), "{core_scss}");
    let core_kitty = s.read(".config/kitty/bspwm.conf");
    assert!(core_kitty.contains("dynamic_background_opacity yes"), "{core_kitty}");
    assert!(core_kitty.contains("background_opacity 0.94"), "{core_kitty}");
    assert!(core_kitty.contains("window_padding_width 8"), "{core_kitty}");
    assert!(core_kitty.contains("background #091624"), "{core_kitty}");
    assert!(core_kitty.contains("cursor #86C9F5"), "{core_kitty}");
    assert_eq!(s.read("fake-state/border_width").trim(), "0");

    // Pulse + Forest -> pill island Eww bar (0.92), Pulse Kitty opacity 0.88, padding 12, gap 14, Picom motion.
    s.run(&["profile", "pulse", "forest"], true);
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_top"]);
    let pulse_scss = s.read(".vela/eww/eww.scss");
    assert!(pulse_scss.is_ascii());
    assert!(pulse_scss.contains("rgba(13, 16, 23, 0.92)"), "{pulse_scss}");
    let pulse_kitty = s.read(".config/kitty/bspwm.conf");
    assert!(pulse_kitty.contains("dynamic_background_opacity yes"), "{pulse_kitty}");
    assert!(pulse_kitty.contains("background_opacity 0.88"), "{pulse_kitty}");
    assert!(pulse_kitty.contains("window_padding_width 12"), "{pulse_kitty}");
    assert_eq!(s.read("fake-state/window_gap").trim(), "14");
    assert_eq!(s.read("fake-state/border_width").trim(), "2");
    assert!(s.read(PICOM).contains("animations = ("));

    // Zero + Forest -> stops Eww (0 MB RAM), Kitty opacity 1.0, padding 4, gap 4, border 0, crisp zero-animation Picom with focus opacity.
    s.run(&["profile", "zero", "forest"], true);
    assert!(!s.eww_running());
    assert!(!s.0.join(".vela/eww/state").exists());
    let zero_kitty = s.read(".config/kitty/bspwm.conf");
    assert!(zero_kitty.contains("dynamic_background_opacity yes"), "{zero_kitty}");
    assert!(zero_kitty.contains("background_opacity 1.0"), "{zero_kitty}");
    assert!(zero_kitty.contains("window_padding_width 4"), "{zero_kitty}");
    assert_eq!(s.read("fake-state/window_gap").trim(), "4");
    assert_eq!(s.read("fake-state/border_width").trim(), "0");
    assert!(s.read(PICOM).contains("corner-radius = 0;"));
    assert!(!s.read(PICOM).contains("animations = ("));

    // Restore returns exact original files and padding.
    s.run(&["profile", "--restore"], true);
    assert!(!s.eww_running());
    assert_eq!(s.padding(), [32, 0, 0, 0]);
    assert_eq!(s.read(PICOM), original_picom);
    assert_eq!(s.read(".config/kitty/bspwm.conf"), original_kitty);
}

#[test]
fn bar_edge_pref_persists_across_themes_and_modes_and_zero_never_overwrites_it() {
    let s = Sandbox::new("edge-pref-and-ansi", [32, 0, 0, 0]);
    // Seed full 16-color ANSI Kitty config to verify end-to-end ANSI palette switching + restore.
    let mut kitty_orig = s.read(".config/kitty/bspwm.conf");
    for i in 0..16 {
        kitty_orig.push_str(&format!("color{i} #{i:02x}{i:02x}{i:02x}\n"));
    }
    fs::write(s.0.join(".config/kitty/bspwm.conf"), &kitty_orig).unwrap();
    let original_picom = s.read(PICOM);

    // 1. Start in Core Forest (defaults to top since no bar-edge.pref exists).
    s.run(&["profile", "core", "forest"], true);
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_top"]);
    assert_eq!(s.read("fake-state/border_width").trim(), "0");
    assert_eq!(s.read("fake-state/window_gap").trim(), "12");
    assert!(s.read(".config/kitty/bspwm.conf").contains("color1 #C73550\n"));
    assert!(s.read(".config/kitty/bspwm.conf").contains("color6 #72B8B8\n"));

    // 2. Simulate Control Center clicking "Left" via deployed sysinfo.sh switch_bar left.
    let sysinfo = s.0.join(".vela/eww/scripts/sysinfo.sh");
    let path = format!("{}:/usr/bin:/bin", s.0.join("bin").display());
    let out = Command::new(&sysinfo)
        .env_clear()
        .env("HOME", &s.0)
        .env("PATH", path)
        .args(["switch_bar", "left"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(s.read(".vela/bar-edge.pref").trim(), "left");
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_left"]);

    // 3. Switch theme (Core Abyss) without --edge: stays on left (no duplicate top bar!),
    //    keeps Core borderless windows/original gap, shifts Kitty 16-color ANSI palette to Abyss v2.
    s.run(&["profile", "core", "abyss"], true);
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_left"]);
    assert_eq!(s.read("fake-state/border_width").trim(), "0");
    assert_eq!(s.read("fake-state/window_gap").trim(), "12");
    assert!(s.read(".config/kitty/bspwm.conf").contains("color1 #E8747C\n"));
    assert!(s.read(".config/kitty/bspwm.conf").contains("color6 #66D4DF\n"));

    // 4. Switch mode (Pulse Predator) without --edge: stays on left, updates borders/gaps to 2/14
    //    with glacier silver-white unfocused border (#D8DCE3), applies 0.90/0.70 focus-follow
    //    transparency while protecting Eww/Rofi/mpv/vlc/dock/desktop, and shifts Kitty to Predator v3.
    s.run(&["profile", "pulse", "predator"], true);
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_left"]);
    assert_eq!(s.read("fake-state/border_width").trim(), "2");
    assert_eq!(s.read("fake-state/window_gap").trim(), "14");
    assert_eq!(s.read("fake-state/focused_border_color").trim(), "#F53948");
    assert_eq!(s.read("fake-state/normal_border_color").trim(), "#D8DCE3");
    assert!(s.read(".config/kitty/bspwm.conf").contains("color1 #E61E3C\n"));
    assert!(s.read(PICOM).contains("100:class_g = 'eww'"));
    assert!(s.read(PICOM).contains("90:focused &&"));
    assert!(!s.read(PICOM).contains("firefox"));
    assert!(!s.read(PICOM).contains("90:class_g != 'Rofi'"));

    // 5. Switch to Zero Silence: ALWAYS hides bar and kills daemon, WITHOUT overwriting bar-edge.pref!
    s.run(&["profile", "zero", "silence"], true);
    assert!(!s.eww_running());
    assert_eq!(s.read(".vela/bar-edge.pref").trim(), "left");
    assert_eq!(s.read("fake-state/border_width").trim(), "0");
    assert_eq!(s.read("fake-state/window_gap").trim(), "4");
    assert!(s.read(".config/kitty/bspwm.conf").contains("color1 #D96B6B\n"));
    assert!(s.read(PICOM).contains("inactive-opacity = 0.7;"));
    assert!(s.read(PICOM).contains("90:focused &&"));
    assert!(s.read(PICOM).contains("100:class_g = 'eww'"));

    // 6. Switch back to Core Forest: restores preferred left bar AND Core borderless windows/original gap!
    s.run(&["profile", "core", "forest"], true);
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_left"]);
    assert_eq!(s.read("fake-state/border_width").trim(), "0");
    assert_eq!(s.read("fake-state/window_gap").trim(), "12");

    // 7. Explicit --edge right updates bar-edge.pref and moves bar to right with zero duplicates.
    s.run(&["profile", "pulse", "abyss", "--edge", "right"], true);
    assert_eq!(s.read(".vela/bar-edge.pref").trim(), "right");
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_right"]);

    // 7b. All 4 new bundled themes (nova, trench, nocturne, lunar) apply cleanly across modes,
    //     preserving bar-edge.pref and switching Kitty 16-color ANSI + wallpaper.
    for (mode, theme_name, expected_color1) in [
        ("pulse", "nova", "#F04A5B"),
        ("core", "trench", "#EB7B82"),
        ("core", "nocturne", "#E55A65"),
        ("pulse", "lunar", "#E87488"),
    ] {
        s.run(&["profile", mode, theme_name], true);
        assert_eq!(s.active_eww_windows(), vec!["vela_bar_right"]);
        assert_eq!(
            s.read("fake-state/wallpaper").trim(),
            format!("{theme_name}.png")
        );
        assert!(
            s.read(".config/kitty/bspwm.conf")
                .contains(&format!("color1 {expected_color1}\n")),
            "{theme_name} missing expected color1 {expected_color1}"
        );
    }

    // 8. Restore returns byte-exact original picom.conf and kitty/bspwm.conf.
    s.run(&["profile", "--restore"], true);
    assert!(!s.eww_running());
    assert_eq!(s.read(PICOM), original_picom);
    assert_eq!(s.read(".config/kitty/bspwm.conf"), kitty_orig);
}

