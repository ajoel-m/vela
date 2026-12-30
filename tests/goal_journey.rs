mod common;

use std::ffi::CStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const PICOM: &str = ".config/picom/picom.conf";
const POLLING: &str = ".config/polybar/current.ini";
const WORKSPACE: &str = ".config/polybar/workspace.ini";
const POLYBAR_COLORS: &str = ".config/polybar/colors.ini";
const KITTY_CONF: &str = ".config/kitty/kitty.conf";
const KITTY_BSPWM: &str = ".config/kitty/bspwm.conf";
const ROFI_CONFIG: &str = ".config/rofi/config.rasi";
const ROFI_THEME: &str = ".config/rofi/themes/nord.rasi";

const POLYBAR_IDS: [&str; 5] = [
    "0x500001", "0x500002", "0x500003", "0x500004", "0x500005",
];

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

const PICOM_ORIG: &str = "shadow = false;\n\
fading = false;\n\
corner-radius = 15.0;\n\
active-opacity = 1.0;\n\
inactive-opacity = 0.8;\n\
frame-opacity = 0.5;\n\
opacity-rule = [ \"90:class_g != 'Rofi'\" ];\n";

struct JourneySandbox {
    root: PathBuf,
    bin: PathBuf,
    state: PathBuf,
}

impl JourneySandbox {
    fn new(label: &str, initial_padding: [u32; 4]) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("goal-journey-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        common::native_files(&root);

        fs::create_dir_all(root.join(".config/picom")).unwrap();
        fs::create_dir_all(root.join(".cache")).unwrap();
        fs::write(root.join(".cache/bspwm-polybar-mode"), "hidden\n").unwrap();
        fs::write(root.join(PICOM), PICOM_ORIG).unwrap();
        fs::write(root.join(POLLING), EDGE_BARS).unwrap();
        fs::write(root.join(WORKSPACE), EDGE_WORKSPACE).unwrap();

        let bin = root.join("bin");
        fs::DirBuilder::new().mode(0o700).create(&bin).unwrap();
        let state = root.join("fake-state");
        fs::DirBuilder::new().mode(0o700).create(&state).unwrap();

        fs::write(state.join("focused_border_color"), "#123456\n").unwrap();
        fs::write(state.join("normal_border_color"), "#334455\n").unwrap();
        fs::write(state.join("border_width"), "1\n").unwrap();
        fs::write(state.join("window_gap"), "12\n").unwrap();
        fs::write(state.join("monitors"), "eDP-1\n").unwrap();
        fs::write(state.join("fullscreen"), "").unwrap();
        fs::write(state.join("top_padding"), format!("{}\n", initial_padding[0])).unwrap();
        fs::write(state.join("bottom_padding"), format!("{}\n", initial_padding[1])).unwrap();
        fs::write(state.join("left_padding"), format!("{}\n", initial_padding[2])).unwrap();
        fs::write(state.join("right_padding"), format!("{}\n", initial_padding[3])).unwrap();

        // Five mapped Polybar dock windows on the desktop.
        fs::write(state.join("polybar.ids"), format!("{}\n", POLYBAR_IDS.join("\n"))).unwrap();
        for id in POLYBAR_IDS {
            fs::write(state.join(format!("win_{id}")), "IsViewable\n").unwrap();
        }

        let sandbox = Self { root, bin, state };
        sandbox.install_stubs();
        sandbox
    }

    fn stub(&self, name: &str, body: &str) {
        let file = self.bin.join(name);
        fs::write(&file, format!("#!/bin/sh\nset -eu\nPATH=\"$HOME/bin:/usr/bin:/bin\"\n{body}\n"))
            .unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn install_stubs(&self) {
        // Wrap system `timeout` and `date` inside sandbox/bin so PATH never needs /usr/bin
        // (proving `vela` is absent from PATH and must self-resolve its executable path).
        self.stub("timeout", "exec /usr/bin/timeout \"$@\"");
        self.stub("date", "exec /usr/bin/date \"$@\"");

        self.stub(
            "bspc",
            r#"STATE="$HOME/fake-state"
printf '%s\n' "$*" >> "$STATE/bspc.log"
if [ "$1" = "query" ] && [ "${2:-}" = "-M" ] && [ "${3:-}" = "--names" ]; then
    cat "$STATE/monitors"
    exit 0
fi
if [ "$1" = "query" ] && [ "${2:-}" = "-N" ] && [ "${3:-}" = "-d" ] && [ "${4:-}" = "focused" ] && [ "${5:-}" = "-n" ] && [ "${6:-}" = ".fullscreen" ]; then
    if [ -s "$STATE/fullscreen" ]; then
        cat "$STATE/fullscreen"
        exit 0
    fi
    exit 1
fi
if [ "$1" = "query" ] && [ "${2:-}" = "-N" ] && [ "${3:-}" = "-n" ] && [ "${4:-}" = "focused.fullscreen" ]; then
    if [ -s "$STATE/fullscreen" ]; then
        cat "$STATE/fullscreen"
        exit 0
    fi
    exit 1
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
exit 9"#,
        );

        self.stub(
            "feh",
            r#"[ "$#" = 3 ] && [ "$1" = --no-fehbg ] && [ "$2" = --bg-fill ]
[ -f "$3" ]
printf '%s\n' "${3##*/}" > "$HOME/fake-state/wallpaper""#,
        );

        self.stub(
            "eww",
            r#"STATE="$HOME/fake-state"
if [ "${1:-}" != "-c" ] || [ "${2:-}" != "$HOME/.vela/eww" ]; then
    echo "eww MUST use -c $HOME/.vela/eww, got: $*" >&2
    exit 98
fi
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
exit 1"#,
        );

        // Realistic xdo: `xdo id -N Polybar` walks all matching root children (mapped or unmapped).
        self.stub(
            "xdo",
            r#"STATE="$HOME/fake-state"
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
echo "unexpected xdo call: $*" >&2
exit 1"#,
        );

        self.stub(
            "xprop",
            r#"STATE="$HOME/fake-state"
if [ "$1" = "-id" ] && [ -f "$STATE/win_$2" ]; then
    printf 'WM_CLASS(STRING) = "polybar", "Polybar"\n'
    printf '_NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_DOCK\n'
    exit 0
fi
exit 1"#,
        );

        self.stub(
            "xwininfo",
            r#"STATE="$HOME/fake-state"
if [ "$1" = "-id" ] && [ -f "$STATE/win_$2" ]; then
    state=$(cat "$STATE/win_$2")
    printf 'xwininfo: Window id: %s "polybar"\n  Map State: %s\n' "$2" "$state"
    exit 0
fi
exit 1"#,
        );

        // Canary IPC stubs: stale recovery must never send IPC to unrelated Polybar PIDs.
        self.stub(
            "polybar-msg",
            r#"printf 'polybar-msg %s\n' "$*" >> "$HOME/fake-state/polybar-ipc.log"
exit 1"#,
        );
        self.stub(
            "polybarctl",
            r#"printf 'polybarctl %s\n' "$*" >> "$HOME/fake-state/polybar-ipc.log"
exit 1"#,
        );
        self.stub(
            "polybar",
            r#"if [ "${1:-}" = "--version" ]; then
    echo "polybar 3.7.2"
    exit 0
fi
printf '%s\n' "$*" >> "$HOME/fake-state/polybar.log"
exit 124"#,
        );

        // Live telemetry stubs for Control Center widget updates.
        self.stub(
            "playerctl",
            r#"case "${1:-}" in
    status) printf 'Playing\n' ;;
    metadata) printf 'Boards of Canada\tRoygbiv\n' ;;
    *) exit 1 ;;
esac"#,
        );
        self.stub("nmcli", "printf 'wifi:connected\\n'");
        self.stub("wpctl", "printf 'Volume: 0.65\\n'");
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

    fn run(&self, args: &[&str], ok: bool) -> Output {
        // Deliberately keep PATH restricted strictly to sandbox/bin so `vela` is NOT on PATH.
        let output = Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &self.root)
            .env("PATH", &self.bin)
            .env("DISPLAY", ":99")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok, "{args:?}: {output:?}");
        output
    }

    fn padding(&self) -> [u32; 4] {
        ["top_padding", "bottom_padding", "left_padding", "right_padding"].map(|k| {
            fs::read_to_string(self.state.join(k))
                .unwrap()
                .trim()
                .parse()
                .unwrap()
        })
    }

    fn polybar_map_states(&self) -> Vec<String> {
        POLYBAR_IDS
            .iter()
            .map(|id| {
                fs::read_to_string(self.state.join(format!("win_{id}")))
                    .unwrap()
                    .trim()
                    .to_owned()
            })
            .collect()
    }

    fn active_eww_windows(&self) -> Vec<String> {
        fs::read_to_string(self.state.join("eww.windows"))
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }

    fn eww_running(&self) -> bool {
        self.state.join("eww.running").exists()
    }

    fn read_state(&self, name: &str) -> String {
        fs::read_to_string(self.state.join(name)).unwrap_or_default()
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.root.join(rel)).unwrap()
    }

    fn set_fullscreen(&self, node: &str) {
        fs::write(self.state.join("fullscreen"), node).unwrap();
    }
}

impl Drop for JourneySandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn full_user_journey_from_stale_deadlock_through_pulse_vertical_widget_fullscreen_zero_and_restore()
{
    let s = JourneySandbox::new("full-lifecycle", [28, 0, 0, 0]);

    // Capture byte-exact original desktop files before any action.
    let orig_picom = s.read(PICOM);
    let orig_colors = s.read(POLYBAR_COLORS);
    let orig_kitty = s.read(KITTY_CONF);
    let orig_kitty_bspwm = s.read(KITTY_BSPWM);
    let orig_rofi_config = s.read(ROFI_CONFIG);
    let orig_rofi_theme = s.read(ROFI_THEME);
    let orig_polling = s.read(POLLING);
    let orig_workspace = s.read(WORKSPACE);

    // 1. Seed a stale previous-boot bar-fullscreen.state left behind from a prior boot.
    let stale_bar_fs = s.write_private(
        ".vela/bar-fullscreen.state",
        "VELA BAR FULLSCREEN 1\n00000000-0000-0000-0000-000000000000 :99 \n42\n101 111\n",
    );
    assert!(stale_bar_fs.is_file());

    // 2. Run `vela recover` -> clears stale bar-fullscreen.state cleanly WITHOUT polybar-msg IPC.
    let rec = s.run(&["recover"], true);
    let rec_out = String::from_utf8_lossy(&rec.stdout);
    assert!(
        rec_out.to_ascii_lowercase().contains("bar-fullscreen"),
        "{rec_out}"
    );
    assert!(!stale_bar_fs.exists(), "stale bar-fullscreen.state must be cleared");
    assert!(
        s.read_state("polybar-ipc.log").is_empty(),
        "stale recovery must never invoke polybar-msg or polybarctl"
    );
    assert_eq!(s.polybar_map_states(), vec!["IsViewable"; 5]);

    // 3. Apply `vela profile pulse` (out-of-the-box daily Pulse preset).
    s.run(&["profile", "pulse"], true);

    // All 5 Polybar windows hidden and recorded in polybar-handoff.state.
    assert_eq!(s.polybar_map_states(), vec!["IsUnMapped"; 5]);
    let handoff = s.read(".vela/polybar-handoff.state");
    assert!(handoff.starts_with("VELA POLYBAR HANDOFF 1\n"), "{handoff}");
    for id in POLYBAR_IDS {
        assert!(handoff.contains(&format!("{id}\n")), "missing {id} in {handoff}");
    }

    // Managed ~/.vela/eww/{eww.yuck,eww.scss} and executable scripts rendered cleanly.
    let yuck = s.read(".vela/eww/eww.yuck");
    let scss = s.read(".vela/eww/eww.scss");
    assert!(!scss.is_empty() && scss.is_ascii(), "eww.scss must be pure ASCII");
    assert!(yuck.contains(":stacking \"bg\""));
    assert!(yuck.contains("(defwindow vela_power"));
    for script in ["workspaces.sh", "sysinfo.sh", "watch_outside.py", "pulse_wallpaper.py"] {
        assert!(
            s.root.join(".vela/eww/scripts").join(script).is_file(),
            "missing deployed script {script}"
        );
    }
    assert!(!s.root.join(".config/eww").exists());

    // Managed vela_bar_top opened; manual paddings zeroed with EWMH struts enabled, backup kept.
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_top"]);
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(s.read_state("ignore_ewmh_struts").trim(), "false");
    assert!(s.root.join(".vela/padding.backup").is_file());

    // picom.conf updated with Picom v12.5 animations (scale = 0.94, duration = 0.18 / 0.15).
    let picom_pulse = s.read(PICOM);
    assert!(picom_pulse.contains("animations = ("), "{picom_pulse}");
    assert!(picom_pulse.contains("scale = 0.94;"), "{picom_pulse}");
    assert!(picom_pulse.contains("duration = 0.18;"), "{picom_pulse}");
    assert!(picom_pulse.contains("duration = 0.15;"), "{picom_pulse}");

    // 4. Save and apply a custom Pulse vertical-left recipe (Edge::Left, BarBackend::Eww, Motion::On).
    s.write_private(
        ".vela/profiles/pulse-left.profile",
        "VELA PROFILE 2\n\
         mode=pulse\n\
         theme=predator\n\
         wallpaper=predator\n\
         bar_palette=predator\n\
         bar_edge=left\n\
         bar_backend=eww\n\
         opacity=90\n\
         motion=on\n\
         panel_items=time,battery,cpu,ram,brightness,wifi,volume\n\
         panel_size=regular\n\
         panel_position=upper-right\n",
    );
    let shown = String::from_utf8(s.run(&["profile", "show", "pulse-left"], true).stdout).unwrap();
    assert!(shown.contains("bar_edge=left\n"), "{shown}");
    assert!(shown.contains("bar_backend=eww\n"), "{shown}");
    assert!(shown.contains("motion=on\n"), "{shown}");

    let _ = fs::remove_file(s.state.join("eww.log"));
    s.run(&["profile", "pulse-left"], true);

    let eww_log_left = s.read_state("eww.log");
    assert!(eww_log_left.lines().any(|l| l == "reload"), "expected reload: {eww_log_left}");
    assert!(
        eww_log_left
            .lines()
            .any(|l| l == "close vela_bar_top vela_bar_bottom vela_bar_left vela_bar_right vela_widget vela_power vela_switcher"),
        "expected unconditional close of all 7 managed windows before reload: {eww_log_left}"
    );
    assert!(
        eww_log_left.lines().any(|l| l == "open vela_bar_left"),
        "expected open vela_bar_left: {eww_log_left}"
    );
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_left"]);

    // Manual paddings remain 0 with EWMH struts enabled (zero residual top gap).
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert_eq!(s.read_state("ignore_ewmh_struts").trim(), "false");
    // Polybar handoff stayed idempotent with all 5 original window IDs preserved.
    assert_eq!(s.read(".vela/polybar-handoff.state"), handoff);
    assert_eq!(s.polybar_map_states(), vec!["IsUnMapped"; 5]);

    // 5. Toggle floating Control Center widget open then closed while vela_bar_left stays alive.
    let _ = fs::remove_file(s.state.join("eww.updates"));
    s.run(&["widget", "toggle"], true);
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_left", "vela_widget"]);
    let updates = s.read_state("eww.updates");
    assert!(updates.contains("w_media_status=Playing"), "{updates}");
    assert!(
        updates.contains("w_media_track=Boards of Canada - Roygbiv"),
        "{updates}"
    );
    assert!(updates.contains("w_wifi=Link"), "{updates}");
    assert!(updates.contains("w_volume=65%"), "{updates}");

    s.run(&["widget", "toggle"], true);
    assert!(s.eww_running());
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_left"]);

    // 6. Fullscreen sync: enter fullscreen -> hides vela_bar_left;
    //    exit fullscreen -> reopens vela_bar_left (without unhiding Polybar!).
    s.set_fullscreen("0x900001\n");
    s.run(&["fullscreen", "sync"], true);
    assert!(s.active_eww_windows().is_empty());
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    let fs_state = s.read(".vela/fullscreen.state");
    assert!(fs_state.contains("eww=vela_bar_left\n"), "{fs_state}");
    assert!(fs_state.contains("padding=0 0 0 0\n"), "{fs_state}");

    s.set_fullscreen("");
    s.run(&["fullscreen", "sync"], true);
    assert_eq!(s.active_eww_windows(), vec!["vela_bar_left"]);
    assert_eq!(s.padding(), [0, 0, 0, 0]);
    assert!(!s.root.join(".vela/fullscreen.state").exists());
    // Handed-off Polybar windows MUST remain hidden after fullscreen exit.
    assert_eq!(s.polybar_map_states(), vec!["IsUnMapped"; 5]);

    // 7. Apply `vela profile zero`: kills managed Eww daemon (0 MB RAM), keeps Polybar hidden,
    //    zeroes all 4 paddings, disables shadows/fading/radius/animations in picom.conf.
    s.run(&["profile", "zero"], true);
    assert!(!s.eww_running(), "Zero must kill Eww daemon for 0 MB RAM");
    assert!(!s.root.join(".vela/eww/state").exists());
    assert_eq!(s.polybar_map_states(), vec!["IsUnMapped"; 5]);
    assert_eq!(s.read(".vela/polybar-handoff.state"), handoff);
    assert_eq!(s.padding(), [0, 0, 0, 0]);

    let picom_zero = s.read(PICOM);
    assert!(picom_zero.contains("shadow = false;"), "{picom_zero}");
    assert!(picom_zero.contains("fading = false;"), "{picom_zero}");
    assert!(picom_zero.contains("corner-radius = 0;"), "{picom_zero}");
    assert!(picom_zero.contains("inactive-opacity = 0.7;"), "{picom_zero}");
    assert!(picom_zero.contains("90:focused &&"), "{picom_zero}");
    assert!(!picom_zero.contains("animations = ("), "{picom_zero}");

    // 8. Run `vela glance` while in Zero with `eww` on PATH -> opens Control Center glance
    //    and stops Eww daemon afterward (back to 0 MB RAM), never calling Polybar.
    let _ = fs::remove_file(s.state.join("eww.log"));
    let _ = fs::remove_file(s.state.join("polybar.log"));
    s.run(&["glance"], true);
    let glance_log = s.read_state("eww.log");
    assert!(glance_log.contains("open vela_widget"), "{glance_log}");
    assert!(glance_log.contains("close vela_widget"), "{glance_log}");
    assert!(glance_log.contains("kill"), "{glance_log}");
    assert!(!s.eww_running(), "Eww daemon must stop after Zero glance");
    assert!(
        s.read_state("polybar.log").is_empty(),
        "Zero glance with eww on PATH must not call polybar"
    );

    // 9. Run `vela profile --restore`: restores all 5 original Polybar windows via `xdo show`,
    //    removes handoff & padding backups, restores exact padding [28, 0, 0, 0],
    //    and restores byte-exact original desktop configs.
    let _ = fs::remove_file(s.state.join("xdo.log"));
    s.run(&["profile", "--restore"], true);

    assert!(!s.eww_running());
    assert!(!s.root.join(".vela/eww/state").exists());
    assert!(!s.root.join(".vela/polybar-handoff.state").exists());
    assert!(!s.root.join(".vela/padding.backup").exists());
    assert_eq!(s.polybar_map_states(), vec!["IsViewable"; 5]);
    let xdo_restore_log = s.read_state("xdo.log");
    for id in POLYBAR_IDS {
        assert!(
            xdo_restore_log.lines().any(|l| l == format!("show {id}")),
            "expected `xdo show {id}` in restore log:\n{xdo_restore_log}"
        );
    }
    assert_eq!(s.padding(), [28, 0, 0, 0]);
    assert_eq!(s.read(PICOM), orig_picom);
    assert_eq!(s.read(POLYBAR_COLORS), orig_colors);
    assert_eq!(s.read(KITTY_CONF), orig_kitty);
    assert_eq!(s.read(KITTY_BSPWM), orig_kitty_bspwm);
    assert_eq!(s.read(ROFI_CONFIG), orig_rofi_config);
    assert_eq!(s.read(ROFI_THEME), orig_rofi_theme);
    assert_eq!(s.read(POLLING), orig_polling);
    assert_eq!(s.read(WORKSPACE), orig_workspace);
}

// ---------------------------------------------------------------------------
// Minimal pure-std Linux PTY harness for interactive TUI verification
// ---------------------------------------------------------------------------

#[repr(C)]
struct Winsize {
    ws_row: u16,
    ws_col: u16,
    ws_xpixel: u16,
    ws_ypixel: u16,
}

const O_RDWR: i32 = 2;
const O_NOCTTY: i32 = 0x100;
const TIOCSWINSZ: u64 = 0x5414;
const TIOCSCTTY: u64 = 0x540E;

extern "C" {
    fn posix_openpt(flags: i32) -> i32;
    fn grantpt(fd: i32) -> i32;
    fn unlockpt(fd: i32) -> i32;
    fn ptsname(fd: i32) -> *const std::ffi::c_char;
    fn ioctl(fd: i32, request: u64, ...) -> i32;
    fn setsid() -> i32;
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for esc in chars.by_ref() {
                if esc.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

fn run_tui_in_pty(home: &Path, cols: u16, rows: u16, steps: &[(&str, &[u8])]) -> String {
    let master_fd = unsafe { posix_openpt(O_RDWR | O_NOCTTY) };
    assert!(master_fd >= 0, "posix_openpt failed: {}", io::Error::last_os_error());
    let master = unsafe { File::from_raw_fd(master_fd) };

    assert_eq!(unsafe { grantpt(master.as_raw_fd()) }, 0, "grantpt failed");
    assert_eq!(unsafe { unlockpt(master.as_raw_fd()) }, 0, "unlockpt failed");

    let slave_path = unsafe {
        let ptr = ptsname(master.as_raw_fd());
        assert!(!ptr.is_null(), "ptsname returned null");
        CStr::from_ptr(ptr).to_str().unwrap().to_owned()
    };

    let slave = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&slave_path)
        .unwrap();

    let ws = Winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    assert_eq!(
        unsafe { ioctl(slave.as_raw_fd(), TIOCSWINSZ, &ws) },
        0,
        "TIOCSWINSZ failed"
    );

    let stdin_slave = slave.try_clone().unwrap();
    let stdout_slave = slave.try_clone().unwrap();
    let stderr_slave = slave.try_clone().unwrap();

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vela"));
    cmd.env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .stdin(Stdio::from(stdin_slave))
        .stdout(Stdio::from(stdout_slave))
        .stderr(Stdio::from(stderr_slave));

    unsafe {
        cmd.pre_exec(|| {
            if setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            if ioctl(0, TIOCSCTTY, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = cmd.spawn().unwrap();
    // Drop `cmd` along with `slave` so the parent releases all slave PTY descriptors;
    // otherwise the master reader thread can never observe EOF/EIO when the child exits.
    drop(cmd);
    drop(slave);

    let mut reader = master.try_clone().unwrap();
    let mut writer = master;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();

    let reader_handle = thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    let mut captured = String::new();
    let mut seen_pos = 0usize;
    let deadline = Instant::now() + Duration::from_secs(10);

    for (wait_for, send_bytes) in steps {
        while !strip_ansi(&captured[seen_pos..]).contains(wait_for) {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .expect("timed out waiting for TUI output");
            match rx.recv_timeout(remaining) {
                Ok(chunk) => captured.push_str(&String::from_utf8_lossy(&chunk)),
                Err(_) => panic!(
                    "timed out waiting for {wait_for:?}; captured:\n{}",
                    strip_ansi(&captured)
                ),
            }
        }
        seen_pos = captured.len();
        if !send_bytes.is_empty() {
            // Brief pause so the child finishes entering its next read after flushing the screen.
            thread::sleep(Duration::from_millis(25));
            writer.write_all(send_bytes).unwrap();
            writer.flush().unwrap();
        }
    }

    // Drain remaining output until child exits cleanly.
    let exit_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(chunk) => captured.push_str(&String::from_utf8_lossy(&chunk)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if Instant::now() >= exit_deadline {
                    let _ = child.kill();
                    panic!(
                        "TUI did not exit cleanly within 5s; captured:\n{}",
                        strip_ansi(&captured)
                    );
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let status = child.wait().unwrap();
    drop(writer);
    let _ = reader_handle.join();
    assert!(
        status.success(),
        "TUI exited unsuccessfully ({status:?}); output:\n{}",
        strip_ansi(&captured)
    );
    strip_ansi(&captured)
}

#[test]
fn zero_install_tui_home_and_recovery_smoke() {
    // Part A: Fresh zero-install HOME at 48x24 and 80x24 -> preset identities,
    // review cancel via Esc, clean exit via q, and ZERO writes to $HOME.
    for (cols, rows) in [(48u16, 24u16), (80u16, 24u16)] {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("goal-tui-clean-{cols}x{rows}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::DirBuilder::new().mode(0o700).create(&home).unwrap();

        let screen = run_tui_in_pty(
            &home,
            cols,
            rows,
            &[
                ("Esc closes", b"\r"),
                ("Type apply to switch", b"\x1b"),
                ("Esc closes", b"q"),
            ],
        );

        assert!(screen.contains("Zero") && screen.contains("Void"), "{cols}x{rows}:\n{screen}");
        assert!(screen.contains("Core") && screen.contains("Baseline"), "{cols}x{rows}:\n{screen}");
        assert!(screen.contains("Pulse") && screen.contains("Fluid"), "{cols}x{rows}:\n{screen}");
        assert!(screen.contains("Hidden bar"), "{cols}x{rows}:\n{screen}");
        assert!(screen.contains("Eww static bar"), "{cols}x{rows}:\n{screen}");
        assert!(screen.contains("Eww + Pulse glow"), "{cols}x{rows}:\n{screen}");

        // Zero writes to $HOME when opening dashboard, opening review, cancelling, and exiting.
        assert!(!home.join(".vela").exists(), "{cols}x{rows} must not create .vela on cancel");
        assert!(
            !home.join(".config").exists(),
            "{cols}x{rows} must not create .config on cancel"
        );
        let entries: Vec<_> = fs::read_dir(&home).unwrap().collect();
        assert!(
            entries.is_empty(),
            "{cols}x{rows} left unexpected files in HOME: {entries:?}"
        );

        let _ = fs::remove_dir_all(&home);
    }

    // Part B: Stale bar-fullscreen.state shows the recovery banner and `W  Recover bars`,
    // and exiting cleanly leaves the state untouched on cancel.
    for (cols, rows) in [(48u16, 24u16), (80u16, 24u16)] {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("goal-tui-recover-{cols}x{rows}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
        let vela = home.join(".vela");
        fs::DirBuilder::new().mode(0o700).create(&vela).unwrap();
        let stale_body =
            "VELA BAR FULLSCREEN 1\n00000000-0000-0000-0000-000000000000 :99 \n42\n101 111\n";
        let stale_path = vela.join("bar-fullscreen.state");
        fs::write(&stale_path, stale_body).unwrap();
        fs::set_permissions(&stale_path, fs::Permissions::from_mode(0o600)).unwrap();

        let screen = run_tui_in_pty(
            &home,
            cols,
            rows,
            &[
                ("Esc closes", b"w"),
                ("Type recover to confirm", b"\x1b"),
                ("Esc closes", b"q"),
            ],
        );

        assert!(
            screen.contains("Fullscreen bar recovery pending"),
            "{cols}x{rows} missing recovery banner:\n{screen}"
        );
        assert!(
            screen.contains("W  Recover bars"),
            "{cols}x{rows} missing recovery shortcut:\n{screen}"
        );
        assert!(screen.contains("Void") && screen.contains("Baseline") && screen.contains("Fluid"));
        // Cancelling recovery leaves state untouched and writes nothing else.
        assert_eq!(fs::read_to_string(&stale_path).unwrap(), stale_body);
        assert!(!home.join(".config").exists());

        let _ = fs::remove_dir_all(&home);
    }
}
