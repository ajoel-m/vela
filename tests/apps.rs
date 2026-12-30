use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

struct Session(PathBuf);

impl Session {
    fn new(label: &str) -> Self {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{label} {}", process::id()));
        fs::create_dir(&dir).unwrap();
        for app in ["rofi", "kitty"] {
            let path = dir.join(app);
            fs::write(
                &path,
                r#"#!/bin/sh
printf '%s\0' "$@"
echo "from $0" >&2
exit "${RESULT:-0}""#,
            )
            .unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self(dir)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vela"));
        cmd.env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .args(args);
        cmd
    }

    fn args(&self, args: &[&str]) -> Vec<String> {
        let result = self.command(args).output().unwrap();
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stdout)
            .unwrap()
            .split_terminator('\0')
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn each_application_combines_mode_geometry_and_palette_without_writes() {
    let s = Session::new("apps");
    let config = s.0.join(".config/kitty/bspwm.conf");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&config, "include kitty.conf\n").unwrap();
    let modes = [("zero", 10, 4, 0), ("core", 11, 8, 1), ("pulse", 12, 12, 2)];
    for (mode, size, inset, border) in modes {
        for (name, bg, accent) in [
            ("abyss", "#091624", "#86C9F5"),
            ("silence", "#040405", "#EE3E4D"),
            ("predator", "#100B0F", "#F53948"),
        ] {
            let kitty = s.args(&["terminal", mode, name]);
            assert_eq!(kitty[0], "--config");
            assert_eq!(Path::new(&kitty[1]), config);
            for pair in kitty[2..].chunks(2) {
                assert_eq!(pair[0], "--override");
                assert!(pair[1].contains('='));
            }
            for value in [
                format!("font_size={size}"),
                format!("window_padding_width={inset}"),
                format!("window_border_width={border}px"),
                format!("background={bg}"),
                format!("selection_background={accent}"),
                format!("selection_foreground={bg}"),
            ] {
                assert!(kitty.contains(&value), "{value}");
            }
            let rofi = s.args(&["launcher", mode, name]);
            assert!(rofi.windows(2).any(|pair| pair == ["-show", "drun"]));
            assert!(rofi.windows(2).any(|pair| pair == ["-display-drun", "Applications"]));
            assert!(!rofi.join(" ").to_ascii_lowercase().contains("vela"));
            assert_eq!(rofi[rofi.len() - 2], "-theme-str");
            let theme = rofi.last().unwrap();
            assert!(theme.contains(&format!("border: {border}px;")));
            assert!(theme.contains(&format!("background-color: {accent};")));
            assert!(theme.contains(&format!("text-color: {bg};")));
            assert!(theme.contains("element selected.normal"));
            assert!(!theme.contains("{{"));
        }
    }
    assert_eq!(fs::read_to_string(config).unwrap(), "include kitty.conf\n");
    assert!(!s.0.join(".config/rofi").exists());
}

#[test]
fn kitty_workload_is_scoped_to_the_selected_mode_not_the_palette() {
    let s = Session::new("workload");
    let config = s.0.join(".config/kitty/bspwm.conf");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let original = "cursor_blink_interval 0\nbackground_opacity 0.9\nrepaint_delay 20\nmap ctrl+f new_tab\n";
    fs::write(&config, original).unwrap();
    for name in ["abyss", "silence", "predator"] {
        for (mode, expected) in [
            (
                "zero",
                &[
                    "background_opacity=1.0",
                    "cursor_blink_interval=0",
                    "repaint_delay=25",
                ][..],
            ),
            ("core", &[]),
            ("pulse", &["repaint_delay=16"]),
        ] {
            let args = s.args(&["terminal", mode, name]);
            let overrides: Vec<_> = args[2..]
                .chunks(2)
                .map(|pair| pair[1].as_str())
                .filter(|value| {
                    value.starts_with("background_opacity=")
                        || value.starts_with("cursor_blink_interval=")
                        || value.starts_with("repaint_delay=")
                })
                .collect();
            assert_eq!(overrides, expected, "{mode} {name}");
            for forbidden in ["cursor_trail=", "map=", "input_delay=", "sync_to_monitor="] {
                assert!(!args.iter().any(|arg| arg.starts_with(forbidden)));
            }
        }
    }
    assert_eq!(fs::read_to_string(config).unwrap(), original);
}

#[test]
fn atmosphere_uses_distinct_cursor_defaults_and_tabs_without_extra_side_effects() {
    let s = Session::new("kitty-atmosphere");
    for (mode, cursor, tabs, margin) in [
        ("zero", "block", "separator", "0"),
        ("core", "beam", "fade", "3"),
        ("pulse", "underline", "slant", "6"),
    ] {
        let args = s.args(&["terminal", mode, "abyss"]);
        for expected in [
            format!("cursor_shape={cursor}"), format!("tab_bar_style={tabs}"),
            format!("tab_bar_margin_width={margin}"), "active_tab_background=#86C9F5".into(),
            "active_tab_foreground=#091624".into(), "tab_bar_background=#091624".into(),
        ] {
            assert!(args.contains(&expected), "{expected}: {args:?}");
        }
        for key in ["font_family=", "map=", "shell_integration=", "tab_bar_min_tabs=", "cursor_trail="] {
            assert!(!args.iter().any(|arg| arg.starts_with(key)), "{key}: {args:?}");
        }
    }
    assert!(!s.0.join(".config").exists());
}

#[test]
fn supports_custom_colors_and_kitty_without_a_dedicated_config() {
    let s = Session::new("custom");
    let dir = s.0.to_str().unwrap();
    fs::write(
        s.0.join("ink.theme"),
        "background=#050505\nforeground=#ffffff\naccent=#090909\nborder=#bbbbbb\n",
    )
    .unwrap();
    let kitty = s.args(&["terminal", "core", "ink", "--themes", dir]);
    assert!(!kitty.contains(&"--config".to_string()));
    assert!(kitty.contains(&"selection_foreground=#FFFFFF".to_string()));
    let rofi = s.args(&["launcher", "pulse", "ink", "--themes", dir]);
    assert!(rofi.last().unwrap().contains("text-color: #FFFFFF;"));
}

#[test]
fn rejects_invalid_input_before_exec_and_preserves_child_failures() {
    let s = Session::new("rejected");
    for app in ["launcher", "terminal"] {
        for args in [[app, "bad", "abyss"], [app, "core", "../abyss"]] {
            let output = s.command(&args).output().unwrap();
            assert!(!output.status.success());
            assert!(output.stdout.is_empty());
        }
        let output = s
            .command(&[app, "core", "abyss"])
            .env("RESULT", "7")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(7));
        assert!(String::from_utf8_lossy(&output.stderr).starts_with("from "));
    }
    let output = s
        .command(&["terminal", "zero", "silence"])
        .env("HOME", ".")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}
