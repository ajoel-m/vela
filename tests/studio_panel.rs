use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Home(PathBuf);

impl Home {
    fn new(label: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("studio-panel-{label}-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        for app in ["timeout", "bspc", "polybar", "nmcli", "wpctl"] {
            let file = path.join(app);
            fs::write(
                &file,
                r#"#!/bin/sh
set -eu
app=${0##*/}
printf '%s %s\n' "$app" "$*" >> "$HOME/calls"
case "$app" in
    timeout)
        shift 2
        if [ "$1" = "${TIMED_OUT:-}" ]; then exit 124; fi
        exec "$@" ;;
    bspc) printf '%s\n' "${NODE:-}" ;;
    polybar)
        if [ "$1" = --version ]; then echo "polybar 3.7.2"; exit; fi
        /bin/cat
        exit 124 ;;
    nmcli) [ "$LC_ALL" = C ]; printf '%s' "${NM:-}" ;;
    wpctl) [ "$LC_ALL" = C ]; printf '%s' "${WP:-}" ;;
esac
"#,
            )
            .unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self(path)
    }

    fn command(&self, args: &[&str], node: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vela"));
        command.env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .env("VELA_STATE_DIR", self.0.join("state"))
            .env("NODE", node)
            .args(args);
        command
    }

    fn run(&self, args: &[&str], node: &str) -> Output {
        self.command(args, node).output().unwrap()
    }

    fn ok(&self, args: &[&str], node: &str) -> String {
        let output = self.run(args, node);
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn custom(&self, substitutions: &[(&str, &str)]) -> PathBuf {
        self.ok(&["profile", "save", "desk", "pulse", "abyss"], "");
        let file = self.0.join("state/profiles/desk.profile");
        let mut text = fs::read_to_string(&file).unwrap();
        for (old, new) in substitutions {
            assert!(text.contains(old), "{old}: {text}");
            text = text.replace(old, new);
        }
        fs::write(&file, text).unwrap();
        file
    }

    fn commit_fixture(&self, record: &Path) {
        let dir = self.0.join(".vela");
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let recipe = fs::read_to_string(record).unwrap();
        let journal = dir.join("native.backup");
        fs::write(
            &journal,
            format!("VELA NATIVE 3 committed\0abyss\0{recipe}\0{}", ["base"; 9].join("\0")),
        )
        .unwrap();
        fs::set_permissions(journal, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn renders_only_the_selected_items_in_order_using_the_bar_palette() {
    let home = Home::new("order");
    let record = home.custom(&[
        ("bar_palette=abyss", "bar_palette=predator"),
        ("panel_items=date,time,battery,cpu,ram", "panel_items=ram,time,date"),
        ("panel_size=large", "panel_size=compact"),
        ("panel_position=upper-center", "panel_position=lower-right"),
    ]);
    let old = fs::read(&record).unwrap();
    let ini = home.ok(&["widgets", "15", "--force", "--profile", "desk"], "0x1234");
    assert_eq!(fs::read(record).unwrap(), old);
    assert!(!home.0.join("state/vela.state").exists());
    for line in [
        "[bar/widgets]",
        "modules-center = ram time date",
        "bottom = false",
        "offset-y = 100%:-",
        "background = #100B0F",
        "enable-ipc = false",
        "enable-struts = false",
        "override-redirect = true",
    ] {
        assert!(ini.contains(line), "{line}: {ini}");
    }
    assert!(ini.contains("offset-x = 100%:-"));
    for disallowed in [
        "[module/battery]", "[module/cpu]", "%H:%M:%S", "ramp-load", "include", "exec",
        "click-", "network", "tray-", "vela", "desk", "@",
    ] {
        assert!(!ini.contains(disallowed), "{disallowed}: {ini}");
    }
    let calls = fs::read_to_string(home.0.join("calls")).unwrap();
    assert!(!calls.contains("bspc"));
    assert!(calls.contains("timeout --kill-after=1s 15s polybar -c /dev/stdin widgets"));
}

#[test]
fn default_zero_panel_renders_from_explicit_catalog_without_legacy_state() {
    let home = Home::new("default");
    home.ok(&["profile", "save", "minimal", "zero"], "");
    let root = home.0.join("state");
    let output = home.ok(
        &["widgets", "--profile", "minimal", "--state-dir", root.to_str().unwrap()],
        "",
    );
    assert!(output.contains("modules-center = time\n"));
    assert!(output.contains("offset-x = 50%:-"));
    assert!(output.contains("offset-y = 68\n"));
    assert!(output.contains("pixelsize=11"));
    assert!(!output.contains("BAT"));
    assert!(!root.join("vela.state").exists());
}

#[test]
fn off_skips_both_the_fullscreen_probe_and_polybar() {
    let home = Home::new("off");
    home.custom(&[("panel_items=date,time,battery,cpu,ram", "panel_items=off")]);
    let message = home.ok(&["widgets", "--profile", "desk"], "0x1234");
    assert!(message.contains("off"), "{message:?}");
    assert!(!home.0.join("calls").exists());
}

#[test]
fn invalid_arguments_and_invalid_recipes_never_spawn_commands() {
    let home = Home::new("invalid");
    home.custom(&[("panel_items=date,time,battery,cpu,ram", "panel_items=time,time")]);
    for args in [
        &["widgets", "0", "--profile", "desk"][..],
        &["widgets", "16", "--profile", "desk"],
        &["widgets", "--profile"],
        &["widgets", "--profile", "../desk"],
        &["widgets", "--motion", "--profile", "desk"],
        &["widgets", "--force", "--force", "--profile", "desk"],
        &["widgets", "--profile", "desk", "--themes", "/tmp"],
        &["widgets", "--profile", "desk", "--state-dir", ""],
        &["widgets", "--profile", "missing"],
        &["widgets", "--profile", "desk"],
    ] {
        let output = home.run(args, "0x1234");
        assert!(!output.status.success(), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty());
    }
    assert!(!home.0.join("calls").exists());
}

#[test]
fn fullscreen_does_not_start_polybar_and_pulse_motion_is_recipe_opt_in() {
    let home = Home::new("fullscreen");
    home.custom(&[
        ("motion=off", "motion=on"),
        ("panel_items=date,time,battery,cpu,ram", "panel_items=cpu,time"),
    ]);
    let notice = home.ok(&["widgets", "--profile", "desk"], "0x1234");
    assert!(
        notice.contains("fullscreen") && notice.contains("--force"),
        "{notice}"
    );
    let calls = fs::read_to_string(home.0.join("calls")).unwrap();
    assert_eq!(
        calls,
        "timeout --kill-after=1s 1s bspc query -N -n focused.fullscreen\nbspc query -N -n focused.fullscreen\n"
    );
    let config = home.ok(&["widgets", "--profile", "desk"], "");
    assert!(config.contains("modules-center = cpu time"));
    assert!(config.contains("%H:%M:%S"));
    assert!(config.contains("format = <label> <ramp-load>"));
    let calls = fs::read_to_string(home.0.join("calls")).unwrap();
    assert!(calls.contains("timeout --kill-after=1s 3s polybar -c /dev/stdin widgets"));
}

#[test]
fn glance_first_run_is_guarded_before_device_reads_and_accepts_no_flags() {
    let home = Home::new("glance-first");
    let invalid = home.run(&["glance", "--force"], "");
    assert!(!invalid.status.success());
    assert!(!home.0.join("calls").exists());
    assert!(home.ok(&["glance"], "0x1234").contains("fullscreen"));
    assert_eq!(fs::read_to_string(home.0.join("calls")).unwrap().lines().count(), 2);
    assert!(!home.0.join("state").exists() && !home.0.join(".vela").exists());
}

#[test]
fn glance_honors_committed_order_without_reading_identifiers_or_unused_sources() {
    let home = Home::new("glance-recipe");
    let file = home.custom(&[
        ("panel_items=date,time,battery,cpu,ram", "panel_items=volume,wifi,date"),
        ("panel_position=upper-center", "panel_position=lower-right"),
        ("bar_palette=abyss", "bar_palette=predator"),
    ]);
    home.commit_fixture(&file);
    let mutated = fs::read_to_string(&file).unwrap().replace("volume,wifi,date", "off");
    fs::write(&file, mutated).unwrap();
    let result = home.command(&["glance"], "")
        .env("NM", "ethernet:connected\nwifi:connected\n")
        .env("WP", "Volume: 0.37 [MUTED]\n")
        .output().unwrap();
    assert!(result.status.success(), "{result:?}");
    let config = String::from_utf8(result.stdout).unwrap();
    for key in ["modules-center = volume wifi date", "offset-x = 100%:-", "offset-y = 100%:-",
        "background = #100B0F", "label = Mute", "label = Link", "enable-struts = false"] {
        assert!(config.contains(key), "{key}: {config}");
    }
    for key in ["[module/brightness]", "[module/battery]", "ethernet", "click-", "exec =", "desk"] {
        assert!(!config.contains(key), "{key}: {config}");
    }
    let calls = fs::read_to_string(home.0.join("calls")).unwrap();
    assert!(calls.contains("nmcli -c no -t -f TYPE,STATE device status"), "{calls}");
    assert!(calls.contains("wpctl get-volume @DEFAULT_AUDIO_SINK@"), "{calls}");
    assert!(calls.contains("3s polybar -c /dev/stdin widgets"), "{calls}");
}

#[test]
fn glance_off_starts_nothing_and_failed_optional_commands_do_not_hide_other_data() {
    let off = Home::new("glance-off");
    let file = off.custom(&[("panel_items=date,time,battery,cpu,ram", "panel_items=off")]);
    off.commit_fixture(&file);
    assert!(off.ok(&["glance"], "0x1234").contains("panel is off"));
    assert!(!off.0.join("calls").exists());

    let home = Home::new("glance-degraded");
    let file = home.custom(&[("panel_items=date,time,battery,cpu,ram", "panel_items=wifi,volume,time")]);
    home.commit_fixture(&file);
    let result = home.command(&["glance"], "")
        .env("TIMED_OUT", "wpctl")
        .env("NM", "ethernet:connected\nwifi:disconnected\nexec = NEVER\n")
        .output().unwrap();
    assert!(result.status.success(), "{result:?}");
    let config = String::from_utf8(result.stdout).unwrap();
    assert!(!config.contains("NEVER"));
    assert_eq!(config.matches("label = --\n").count(), 2, "{config}");
    assert!(config.contains("[module/time]"));
    let calls = fs::read_to_string(home.0.join("calls")).unwrap();
    assert!(calls.contains("timeout --kill-after=0.2s 0.5s wpctl"), "{calls}");
}
