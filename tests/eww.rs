use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(label: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("eww-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let bin = dir.join("bin");
        fs::DirBuilder::new().mode(0o700).create(&bin).unwrap();
        let state = dir.join("state");
        fs::DirBuilder::new().mode(0o700).create(&state).unwrap();

        fs::write(state.join("monitors"), "eDP-1\n").unwrap();
        fs::write(state.join("fullscreen"), "").unwrap();
        fs::write(state.join("top_padding"), "0\n").unwrap();
        fs::write(state.join("bottom_padding"), "0\n").unwrap();
        fs::write(state.join("left_padding"), "44\n").unwrap();
        fs::write(state.join("right_padding"), "0\n").unwrap();

        let eww = bin.join("eww");
        fs::write(
            &eww,
            r#"#!/bin/sh
set -eu
STATE="$HOME/state"
if [ "${1:-}" != "-c" ]; then
    echo "eww MUST be invoked with -c <managed_dir>, got: $*" >&2
    exit 99
fi
CFG="$2"
shift 2
EXPECTED_CFG="$HOME/.vela/eww"
if [ "$CFG" != "$EXPECTED_CFG" ]; then
    echo "eww -c must target $EXPECTED_CFG, got $CFG" >&2
    exit 98
fi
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
echo "unexpected eww command: $CMD $*" >&2
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&eww, fs::Permissions::from_mode(0o700)).unwrap();

        let bspc = bin.join("bspc");
        fs::write(
            &bspc,
            r#"#!/bin/sh
set -eu
STATE="$HOME/state"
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
echo "unexpected bspc call: $*" >&2
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&bspc, fs::Permissions::from_mode(0o700)).unwrap();

        let polybar = bin.join("polybar");
        fs::write(
            &polybar,
            r#"#!/bin/sh
set -eu
STATE="$HOME/state"
if [ "${1:-}" = "--version" ]; then
    echo "polybar 3.7.2"
    exit 0
fi
printf '%s\n' "$*" >> "$STATE/polybar.log"
/bin/cat > "$STATE/polybar.ini"
exit 124
"#,
        )
        .unwrap();
        fs::set_permissions(&polybar, fs::Permissions::from_mode(0o700)).unwrap();

        let playerctl = bin.join("playerctl");
        fs::write(
            &playerctl,
            r#"#!/bin/sh
set -eu
case "${1:-}" in
    status)
        printf '%s\n' "${PLAYER_STATUS:-Playing}"
        exit 0
        ;;
    metadata)
        printf '%s\n' "${PLAYER_META:-Boards of Canada	Roygbiv}"
        exit 0
        ;;
esac
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&playerctl, fs::Permissions::from_mode(0o700)).unwrap();

        let xdo = bin.join("xdo");
        fs::write(&xdo, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&xdo, fs::Permissions::from_mode(0o700)).unwrap();

        let nmcli = bin.join("nmcli");
        fs::write(&nmcli, "#!/bin/sh\nprintf 'wifi:connected\\n'\n").unwrap();
        fs::set_permissions(&nmcli, fs::Permissions::from_mode(0o700)).unwrap();

        let wpctl = bin.join("wpctl");
        fs::write(&wpctl, "#!/bin/sh\nprintf 'Volume: 0.42\\n'\n").unwrap();
        fs::set_permissions(&wpctl, fs::Permissions::from_mode(0o700)).unwrap();

        Self(dir)
    }

    fn commit_recipe(&self, mode: &str, theme: &str, edge: &str, backend: &str) {
        let vela = self.0.join(".vela");
        let _ = fs::DirBuilder::new().mode(0o700).create(&vela);
        fs::set_permissions(&vela, fs::Permissions::from_mode(0o700)).unwrap();
        let recipe = format!(
            "VELA PROFILE 2\nmode={mode}\ntheme={theme}\nwallpaper={theme}\nbar_palette={theme}\nbar_edge={edge}\nbar_backend={backend}\nopacity=original\nmotion=off\npanel_items=time,date,battery\npanel_size=regular\npanel_position=upper-right\n"
        );
        let journal = vela.join("native.backup");
        fs::write(
            &journal,
            format!(
                "VELA NATIVE 3 committed\0{theme}\0{recipe}\0{}",
                ["base"; 9].join("\0")
            ),
        )
        .unwrap();
        fs::set_permissions(&journal, fs::Permissions::from_mode(0o600)).unwrap();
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

    fn log(&self, name: &str) -> String {
        fs::read_to_string(self.0.join("state").join(name)).unwrap_or_default()
    }

    fn active_windows(&self) -> Vec<String> {
        fs::read_to_string(self.0.join("state/eww.windows"))
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }

    fn daemon_running(&self) -> bool {
        self.0.join("state/eww.running").exists()
    }

    fn set_fullscreen(&self, id: &str) {
        fs::write(self.0.join("state/fullscreen"), id).unwrap();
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
fn eww_render_writes_private_managed_config_without_starting_daemon() {
    let s = Sandbox::new("render");
    s.commit_recipe("pulse", "predator", "left", "eww");

    s.run(&["eww", "render"], true);

    let eww_dir = s.0.join(".vela/eww");
    assert_eq!(mode(&eww_dir), 0o700);
    assert_eq!(mode(&eww_dir.join("eww.yuck")), 0o600);
    assert_eq!(mode(&eww_dir.join("eww.scss")), 0o600);
    assert_eq!(mode(&eww_dir.join("scripts")), 0o700);
    for script in ["workspaces.sh", "sysinfo.sh", "watch_outside.py", "pulse_wallpaper.py"] {
        let p = eww_dir.join("scripts").join(script);
        assert!(p.is_file(), "missing deployed script {script}");
        assert_eq!(mode(&p), 0o700, "script {script} must be 0o700");
    }
    assert!(!s.0.join(".config/eww").exists());
    assert!(!s.daemon_running());
    assert!(s.log("eww.log").is_empty());

    let yuck = fs::read_to_string(eww_dir.join("eww.yuck")).unwrap();
    let scss = fs::read_to_string(eww_dir.join("eww.scss")).unwrap();
    assert!(scss.is_ascii(), "eww.scss must be pure ASCII for GTK3");
    assert!(yuck.contains("(defwindow vela_bar_left"));
    assert!(yuck.contains(":stacking \"bg\""));
    assert!(yuck.contains("(defwindow vela_widget"));
    assert!(yuck.contains(":width \"348px\""));
    assert!(yuck.contains("(defwindow vela_power"));
    assert!(yuck.contains(":width \"520px\""));
    assert!(yuck.contains(":anchor \"top right\""));
}

#[test]
fn eww_start_across_edges_hidden_kills_daemon_and_stop_cleans_up() {
    let s = Sandbox::new("edges");

    for (edge, backend, expected_win) in [
        ("left", "auto", "vela_bar_left"),
        ("right", "auto", "vela_bar_right"),
        ("top", "eww", "vela_bar_top"),
        ("bottom", "eww", "vela_bar_bottom"),
    ] {
        s.commit_recipe("core", "abyss", edge, backend);
        s.run(&["eww", "start"], true);
        assert!(s.daemon_running(), "edge {edge}");
        assert_eq!(s.active_windows(), vec![expected_win], "edge {edge}");
        let state_text = fs::read_to_string(s.0.join(".vela/eww/state")).unwrap();
        assert!(state_text.starts_with("VELA EWW 1\n"));
        assert!(state_text.contains(&format!("bar={expected_win}\n")));
    }
    assert!(s.log("eww.log").lines().any(|l| l == "reload"));

    // Switching to hidden kills the managed daemon for 0 MB idle RAM.
    s.commit_recipe("core", "abyss", "hidden", "auto");
    s.run(&["eww", "start"], true);
    assert!(!s.daemon_running());
    assert!(!s.0.join(".vela/eww/state").exists());

    // Restart and test status + stop.
    s.commit_recipe("core", "abyss", "left", "auto");
    s.run(&["eww", "start"], true);
    let st = String::from_utf8(s.run(&["eww", "status"], true).stdout).unwrap();
    assert!(st.contains("vela_bar_left"), "{st}");

    s.run(&["eww", "stop"], true);
    assert!(!s.daemon_running());
    assert!(!s.0.join(".vela/eww/state").exists());
}

#[test]
fn widget_open_toggle_close_status_and_glance_push_media_telemetry() {
    let s = Sandbox::new("widget");
    s.commit_recipe("pulse", "abyss", "hidden", "auto");

    s.run(&["widget", "open"], true);
    assert!(s.daemon_running());
    assert_eq!(s.active_windows(), vec!["vela_widget"]);
    let updates = s.log("eww.updates");
    assert!(updates.contains("w_media_status=Playing"), "{updates}");
    assert!(updates.contains("w_media_track=Boards of Canada - Roygbiv"), "{updates}");
    assert!(updates.contains("w_wifi=Link"), "{updates}");
    assert!(updates.contains("w_volume=42%"), "{updates}");

    let st = String::from_utf8(s.run(&["widget", "status"], true).stdout).unwrap();
    assert!(st.contains("open"), "{st}");

    // Toggle closes widget and kills daemon since no bar is open.
    s.run(&["widget", "toggle"], true);
    assert!(!s.daemon_running());

    // Toggle opens again, then close explicitly.
    s.run(&["widget", "toggle"], true);
    assert_eq!(s.active_windows(), vec!["vela_widget"]);
    s.run(&["widget", "close"], true);
    assert!(!s.daemon_running());

    // Invalid glance bounds rejected without touching eww.
    s.run(&["widget", "glance", "0"], false);
    s.run(&["widget", "glance", "16"], false);

    // Valid 1-second glance opens then closes and kills daemon.
    s.run(&["widget", "glance", "1"], true);
    assert!(!s.daemon_running());
    assert!(!s.0.join(".vela/eww/state").exists());
}

#[test]
fn fullscreen_sync_hides_and_reopens_exact_managed_eww_bar_window() {
    let s = Sandbox::new("fullscreen");
    s.commit_recipe("core", "silence", "left", "auto");
    s.run(&["eww", "start"], true);
    assert_eq!(s.active_windows(), vec!["vela_bar_left"]);

    // Enter fullscreen: fullscreen sync closes managed ~/.vela/eww bar window.
    s.set_fullscreen("0x400001\n");
    s.run(&["fullscreen", "sync"], true);
    assert!(s.active_windows().is_empty());
    let fs_state = fs::read_to_string(s.0.join(".vela/fullscreen.state")).unwrap();
    assert!(fs_state.contains("eww=vela_bar_left\n"), "{fs_state}");

    // Exit fullscreen: fullscreen sync reopens exact managed bar window.
    s.set_fullscreen("");
    s.run(&["fullscreen", "sync"], true);
    assert_eq!(s.active_windows(), vec!["vela_bar_left"]);
    assert!(!s.0.join(".vela/fullscreen.state").exists());
}

#[test]
fn help_all_documents_widget_and_eww_commands() {
    let s = Sandbox::new("help");
    let help = String::from_utf8(s.run(&["--help", "all"], true).stdout).unwrap();
    assert!(
        help.contains("vela widget <open|close|toggle|refresh|status|glance [1..15]>"),
        "{help}"
    );
    assert!(help.contains("vela eww <render|start|stop|status>"), "{help}");
    assert!(help.contains("vela switcher"), "{help}");
    assert!(help.contains("vela power"), "{help}");
    assert!(help.contains("forest"), "{help}");
}

#[test]
fn switcher_and_power_commands_work_in_zero_mode_and_return_to_zero_ram_on_close() {
    let s = Sandbox::new("switcher-power");
    s.commit_recipe("zero", "forest", "hidden", "auto");

    // `vela switcher` starts daemon in Zero mode and opens `vela_switcher`.
    s.run(&["switcher"], true);
    assert!(s.daemon_running());
    assert_eq!(s.active_windows(), vec!["vela_switcher"]);
    let yuck = fs::read_to_string(s.0.join(".vela/eww/eww.yuck")).unwrap();
    assert!(yuck.contains("(defwindow vela_switcher"));
    assert!(yuck.contains(":width \"460px\""));
    assert!(yuck.contains("Desktop Profile"));

    // Closing switcher in Zero mode kills daemon cleanly (0 MB RAM).
    s.run(&["switcher", "close"], true);
    assert!(!s.daemon_running());
    assert!(!s.0.join(".vela/eww/state").exists());

    // `vela power` starts daemon in Zero mode and opens `vela_power`.
    s.run(&["power"], true);
    assert!(s.daemon_running());
    assert_eq!(s.active_windows(), vec!["vela_power"]);

    // Opening switcher while power is open closes power so modals do not stack.
    s.run(&["switcher"], true);
    assert_eq!(s.active_windows(), vec!["vela_switcher"]);

    // Closing returns to 0 MB RAM.
    s.run(&["switcher", "close"], true);
    assert!(!s.daemon_running());

    // With an active Core bar, closing switcher/power keeps the bar running.
    s.commit_recipe("core", "forest", "top", "eww");
    s.run(&["eww", "start"], true);
    assert_eq!(s.active_windows(), vec!["vela_bar_top"]);
    let scss = fs::read_to_string(s.0.join(".vela/eww/eww.scss")).unwrap();
    assert!(scss.is_ascii());
    assert!(scss.contains("background-color: transparent;"));
    assert!(scss.contains("border: 1px solid transparent;"));

    s.run(&["switcher"], true);
    assert_eq!(s.active_windows(), vec!["vela_bar_top", "vela_switcher"]);
    s.run(&["switcher", "close"], true);
    assert!(s.daemon_running());
    assert_eq!(s.active_windows(), vec!["vela_bar_top"]);

    s.run(&["power"], true);
    assert_eq!(s.active_windows(), vec!["vela_bar_top", "vela_power"]);
    s.run(&["power", "close"], true);
    assert!(s.daemon_running());
    assert_eq!(s.active_windows(), vec!["vela_bar_top"]);
}

#[test]
fn widget_refresh_updates_live_telemetry_only_when_daemon_running() {
    let s = Sandbox::new("refresh");
    s.commit_recipe("pulse", "abyss", "hidden", "auto");

    // 1. Daemon stopped -> silent no-op (exit 0, empty stdout, daemon stays stopped, no updates).
    let noop = s.run(&["widget", "refresh"], true);
    assert!(noop.stdout.is_empty(), "{noop:?}");
    assert!(!s.daemon_running());
    assert!(s.log("eww.updates").is_empty());

    // 2. Open widget -> daemon running with initial volume 42%.
    s.run(&["widget", "open"], true);
    assert!(s.daemon_running());
    assert!(s.log("eww.updates").contains("w_volume=42%"));

    // Simulate volume change + clear previous update log, then call `vela widget refresh`.
    fs::write(s.0.join("bin/wpctl"), "#!/bin/sh\nprintf 'Volume: 0.77\\n'\n").unwrap();
    fs::set_permissions(s.0.join("bin/wpctl"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::remove_file(s.0.join("state/eww.updates")).unwrap();

    let refreshed = s.run(&["widget", "refresh"], true);
    assert!(refreshed.stdout.is_empty(), "{refreshed:?}");
    let updates = s.log("eww.updates");
    assert!(updates.contains("w_volume=77%"), "{updates}");
    assert!(updates.contains("w_wifi=Link"), "{updates}");
    assert_eq!(s.active_windows(), vec!["vela_widget"]);
}

#[test]
fn eww_render_parameterizes_scripts_with_resolved_eww_and_bundled_wallpapers() {
    let s = Sandbox::new("script-paths");
    s.commit_recipe("pulse", "abyss", "top", "eww");

    s.run(&["eww", "render"], true);

    let eww_dir = s.0.join(".vela/eww");
    let expected_eww = s.0.join("bin/eww");
    let expected_assets = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/wallpapers");

    let yuck = fs::read_to_string(eww_dir.join("eww.yuck")).unwrap();
    let sysinfo = fs::read_to_string(eww_dir.join("scripts/sysinfo.sh")).unwrap();
    let watch = fs::read_to_string(eww_dir.join("scripts/watch_outside.py")).unwrap();
    let pulse = fs::read_to_string(eww_dir.join("scripts/pulse_wallpaper.py")).unwrap();

    assert!(yuck.contains(&format!("{}/scripts/sysinfo.sh", eww_dir.display())));
    assert!(yuck.contains(&format!("{}/scripts/workspaces.sh", eww_dir.display())));
    assert!(yuck.contains(&format!("{}/scripts/pulse_wallpaper.py", eww_dir.display())));
    assert!(sysinfo.contains(&format!("EWW_BIN='{}'", expected_eww.display())));
    assert!(sysinfo.contains(&format!("CFG='{}'", eww_dir.display())));
    assert!(watch.contains(&format!("EWW = \"{}\"", expected_eww.display())));
    assert!(watch.contains(&format!("CFG = \"{}\"", eww_dir.display())));
    assert!(pulse.contains(&format!("ASSETS_DIR = \"{expected_assets}\"")));

    // When `eww` is absent from PATH, fall back cleanly to $HOME/.local/bin/eww.
    let local_bin = s.0.join(".local/bin");
    fs::create_dir_all(&local_bin).unwrap();
    let local_eww = local_bin.join("eww");
    fs::rename(&expected_eww, &local_eww).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_vela"))
        .env_clear()
        .env("HOME", &s.0)
        .env("PATH", s.0.join("bin"))
        .args(["eww", "render"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let sysinfo_local = fs::read_to_string(eww_dir.join("scripts/sysinfo.sh")).unwrap();
    assert!(
        sysinfo_local.contains(&format!("EWW_BIN='{}'", local_eww.display())),
        "expected ~/.local/bin/eww in sysinfo.sh: {sysinfo_local}"
    );
}

#[test]
fn glance_routes_to_eww_for_eww_and_hidden_recipes_and_falls_back_to_polybar() {
    let s = Sandbox::new("glance-routing");

    // 1. Pulse + Eww backend with `eww` on PATH -> routes to Eww Control Center, not Polybar.
    s.commit_recipe("pulse", "predator", "top", "eww");
    s.run(&["glance"], true);
    let eww_log = s.log("eww.log");
    assert!(eww_log.contains("open vela_widget"), "{eww_log}");
    assert!(eww_log.contains("close vela_widget"), "{eww_log}");
    assert!(s.log("polybar.log").is_empty(), "Eww glance must not call polybar");

    // 2. Zero + Hidden edge with `eww` on PATH -> routes to Eww Control Center, not Polybar.
    fs::remove_file(s.0.join("state/eww.log")).unwrap();
    s.commit_recipe("zero", "silence", "hidden", "auto");
    s.run(&["glance"], true);
    let eww_log_hidden = s.log("eww.log");
    assert!(eww_log_hidden.contains("open vela_widget"), "{eww_log_hidden}");
    assert!(eww_log_hidden.contains("close vela_widget"), "{eww_log_hidden}");
    assert!(s.log("polybar.log").is_empty(), "Hidden glance with eww must not call polybar");

    // 3. Confirmed fullscreen skips Eww and Polybar cleanly.
    fs::remove_file(s.0.join("state/eww.log")).unwrap();
    s.set_fullscreen("0x400001\n");
    let out = String::from_utf8(s.run(&["glance"], true).stdout).unwrap();
    assert!(out.contains("fullscreen"), "{out}");
    assert!(s.log("eww.log").is_empty(), "fullscreen must skip eww");
    assert!(s.log("polybar.log").is_empty(), "fullscreen must skip polybar");
    s.set_fullscreen("");

    // 4. Core + Original (Polybar backend) even with `eww` on PATH -> uses Polybar panel.
    s.commit_recipe("core", "abyss", "original", "auto");
    s.run(&["glance"], true);
    assert!(s.log("eww.log").is_empty(), "Polybar recipe must not call eww");
    assert!(
        s.log("polybar.log").contains("widgets"),
        "Core recipe must use polybar glance"
    );

    // 5. Eww recipe when `eww` is absent from PATH -> falls back cleanly to Polybar panel.
    fs::remove_file(s.0.join("bin/eww")).unwrap();
    fs::remove_file(s.0.join("state/polybar.log")).unwrap();
    s.commit_recipe("pulse", "predator", "top", "eww");
    s.run(&["glance"], true);
    assert!(
        s.log("polybar.log").contains("widgets"),
        "missing eww binary must fall back to polybar glance"
    );
}
