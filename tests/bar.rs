use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

struct Session(PathBuf);

impl Session {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir_all(dir.join(".local/bin")).unwrap();
        let session = Self(dir);
        session.script(
            ".local/bin/polybarctl",
            r#"echo "$# $*" >> "$HOME/controller"
echo "controller: $1"
exit "${RESULT:-0}""#,
        );
        session.script(
            "timeout",
            r#"echo "$*" >> "$HOME/timer"
shift 2
exec "$@""#,
        );
        session.script(
            "polybar",
            r#"if [ "$1" = --version ]; then
  echo "polybar ${VERSION:-3.7.2}"
  exit 0
fi
echo "$*" >> "$HOME/overlay"
/bin/cat > "$HOME/config"
exit "${RESULT:-124}""#,
        );
        session
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.0.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vela"));
        cmd.env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .current_dir(&self.0)
            .arg("bar")
            .args(args);
        cmd
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn forwards_only_one_allowed_argument_and_preserves_status() {
    let session = Session::new("controls");
    let mut expected = String::new();
    for action in ["on", "off", "reserve", "expand", "ip-on", "ip-off", "status"] {
        let output = session.command(&[action]).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, format!("controller: {action}\n").as_bytes());
        expected.push_str(&format!("1 {action}\n"));
    }
    assert_eq!(session.read("controller"), expected);
    let failure = session.command(&["on"]).env("RESULT", "7").output().unwrap();
    assert_eq!(failure.status.code(), Some(7));
    assert!(!session.0.join("timer").exists());
}

#[test]
fn rejects_unexpected_arguments_without_starting_processes() {
    let session = Session::new("invalid-bar");
    for args in [
        &["init"][..],
        &["on;id"],
        &["on", "--themes", "dir"],
        &["status", "extra"],
        &["peek", "0"],
        &["peek", "16"],
        &["peek", "1.5"],
        &["peek", "5", "extra"],
    ] {
        assert!(!session.command(args).output().unwrap().status.success());
    }
    let relative = session.command(&["on"]).env("HOME", ".").output().unwrap();
    assert!(!relative.status.success());
    assert!(!session.0.join("controller").exists());
    assert!(!session.0.join("timer").exists());
}

#[test]
fn peek_supplies_a_private_bounded_overlay() {
    let session = Session::new("peek");
    for (args, seconds) in [(&["peek"][..], 3), (&["peek", "1"], 1), (&["peek", "15"], 15)] {
        let output = session.command(args).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let timer = session.read("timer");
        let expected = format!("--kill-after=1s {seconds}s polybar -c /dev/stdin peek\n");
        assert!(timer.ends_with(&expected));
    }
    let config = session.read("config");
    for required in [
        "[bar/peek]",
        "override-redirect = true",
        "enable-struts = false",
        "internal/date",
    ] {
        assert!(config.contains(required));
    }
    for forbidden in ["script", "network", "include", "exec", "click-", "bspc"] {
        assert!(!config.contains(forbidden));
    }
    assert!(!session.0.join("controller").exists());
    let failure = session
        .command(&["peek"])
        .env("RESULT", "1")
        .output()
        .unwrap();
    assert!(!failure.status.success());
}

#[test]
fn never_starts_an_overlay_without_strut_suppression() {
    let session = Session::new("old");
    let output = session
        .command(&["peek"])
        .env("VERSION", "3.6.3")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("3.7"));
    assert!(!session.0.join("overlay").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn timer_still_reaps_fake_overlay_if_vela_is_killed() {
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    let session = Session::new("interrupted");
    session.script("timeout", r#"exec /usr/bin/timeout "$@""#);
    session.script(
        "polybar",
        r#"if [ "$1" = --version ]; then echo "polybar 3.7.2"; exit; fi
/bin/cat > "$HOME/config"
echo $$ > "$HOME/ready"
/bin/mv "$HOME/ready" "$HOME/pid"
exec /bin/sleep 8"#,
    );
    let mut vela = session.command(&["peek", "1"]).spawn().unwrap();
    let start = Instant::now();
    while !session.0.join("pid").exists() && start.elapsed() < Duration::from_secs(3) {
        sleep(Duration::from_millis(10));
    }
    vela.kill().unwrap();
    vela.wait().unwrap();
    let pid: u32 = session.read("pid").trim().parse().unwrap();
    let overlay = PathBuf::from(format!("/proc/{pid}"));
    assert!(overlay.exists());
    while overlay.exists() && start.elapsed() < Duration::from_secs(4) {
        sleep(Duration::from_millis(20));
    }
    assert!(!overlay.exists(), "fake overlay survived the timeout");
}

#[test]
fn peek_uses_only_validated_palette_colors_with_the_same_timer() {
    let session = Session::new("themed-peek");
    let custom = session.0.join("custom.theme");
    fs::write(
        &custom,
        "background=#123456\nforeground=#AABBCC\naccent=#336699\nborder=#445566\n",
    )
    .unwrap();
    let args = ["peek", "4", "--theme", "custom", "--themes", "."];
    let output = session.command(&args).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let config = session.read("config");
    assert!(config.contains("background = #123456"));
    assert!(config.contains("foreground = #AABBCC"));
    assert!(config.contains("border-color = #445566"));
    assert!(config.contains("format-suffix-foreground = #FFFFFF"));
    assert!(config.contains("enable-struts = false"));
    assert!(session.read("timer").contains("4s polybar"));
    fs::remove_file(session.0.join("timer")).unwrap();
    fs::write(custom, "background=#123456\nexec=bad").unwrap();
    assert!(!session.command(&args).output().unwrap().status.success());
    assert!(!session.0.join("timer").exists());
    assert!(!session.0.join("controller").exists());
}

#[test]
fn themed_peek_accepts_default_duration_and_theme_directory() {
    let session = Session::new("default-duration");
    fs::create_dir(session.0.join("themes")).unwrap();
    fs::copy("themes/abyss.theme", session.0.join("themes/predator.theme")).unwrap();
    let output = session.command(&["peek", "--theme", "predator"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(session.read("timer").contains("3s polybar"));
    assert!(session.read("config").contains("background = #100B0F"));
}

#[test]
fn widgets_distinguish_each_mode_in_all_nine_combinations() {
    let s = Session::new("widget-styles");
    for (name, bg, fg, accent, border) in [
        ("abyss", "#091624", "#DAEBF9", "#86C9F5", "#365372"),
        ("predator", "#100B0F", "#FBEBDB", "#F53948", "#542430"),
        ("silence", "#040405", "#E7E7E9", "#EE3E4D", "#29292F"),
    ] {
        for (mode, width, radius, clock) in [
            ("zero", 96, 0, 16),
            ("core", 288, 12, 19),
            ("pulse", 512, 8, 21),
        ] {
            let config = widget_config(&s, mode, name);
            for expected in [
                format!("background = {bg}"),
                format!("foreground = {fg}"),
                format!("width = {width}\n"),
                format!("offset-x = 50%:-{}\n", width / 2),
                format!("radius = {radius}\n"),
                format!("font-1 = DejaVu Sans Mono:weight=bold:pixelsize={clock};1"),
                format!("format-suffix-foreground = {accent}"),
            ] {
                assert!(config.contains(&expected), "{mode}/{name}: {expected}");
            }
            assert!(config.contains("%{T2}%time%%{T-}"));
            assert_eq!(config.contains("%date%"), mode != "zero");
            match mode {
                "zero" => assert!(config.contains(&format!("border-left-color = {accent}"))),
                "core" => assert!(config.contains(&format!("border-color = {border}"))),
                _ => {
                    assert!(config.contains(&format!("border-color = {accent}")));
                    assert_eq!(config.matches("format-prefix-font = 3").count(), 2);
                    let prefix = format!("format-prefix-foreground = {accent}");
                    assert_eq!(config.matches(&prefix).count(), 2);
                }
            }
        }
    }
}

fn widget_config(s: &Session, mode: &str, theme: &str) -> String {
    fs::write(s.0.join("vela.state"), format!("VELA 1\n{mode} {theme}\n")).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vela"));
    cmd.env_clear()
        .env("HOME", &s.0)
        .env("PATH", &s.0)
        .env("VELA_STATE_DIR", &s.0)
        .args(["widgets", "--force"]);
    if theme == "custom" {
        cmd.arg("--themes").arg(&s.0);
    }
    let result = cmd.output().unwrap();
    assert!(result.status.success(), "{result:?}");
    s.read("config")
}

#[test]
fn custom_widget_text_falls_back_without_recoloring_decorative_borders() {
    let s = Session::new("widget-contrast");
    for (background, ink) in [("#111111", "#FFFFFF"), ("#F0F0F0", "#000000")] {
        fs::write(
            s.0.join("custom.theme"),
            format!(
                "background={background}\nforeground={background}\naccent={background}\nborder=#123456\n"
            ),
        )
        .unwrap();
        let config = widget_config(&s, "pulse", "custom");
        assert!(config.contains(&format!("border-color = {background}")));
        assert!(config.contains(&format!("\nforeground = {ink}\n")));
        assert!(config.contains(&format!("format-suffix-foreground = {ink}")));
        assert!(config.contains(&format!("format-prefix-foreground = {ink}")));
        assert!(!config.contains(&format!("%{{F{background}}}")));
    }
}

fn luminance(hex: &str) -> f64 {
    let channel = |start| {
        let c = u8::from_str_radix(&hex[start..start + 2], 16).unwrap() as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
}

#[test]
fn preview_is_a_private_sample_of_each_regular_bar_palette() {
    let s = Session::new("preview");
    let mut surfaces = std::collections::HashSet::new();
    for (mode, width, height, positions) in [
        ("zero", 200, 24, ["workspaces", "clock", "status"]),
        ("core", 340, 26, ["clock", "workspaces", "status"]),
        ("pulse", 420, 28, ["workspaces", "status", "clock"]),
    ] {
        for theme in ["abyss", "predator", "silence"] {
            let out = s.command(&["preview", mode, theme]).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            let ini = s.read("config");
            for required in [
                "[bar/preview]", "offset-y = 68", "override-redirect = true",
                "enable-struts = false", "enable-ipc = false", "18:42",
                "pixelsize=10;", "pixelsize=11;",
            ] {
                assert!(ini.contains(required), "{mode}/{theme}: {required}");
            }
            assert_eq!(ini.matches("type = custom/text").count(), 3);
            let lower = ini.to_ascii_lowercase();
            for key in [
                "@", "script", "internal/", "network", "exec", "click-", "include",
                "vela", "logo", "power", "bold", "#000000",
            ] {
                assert!(!lower.contains(key), "{key}");
            }
            assert!(ini.contains(&format!("width = {width}\n")));
            assert!(ini.contains(&format!("height = {height}\n")));
            assert!(ini.contains(&format!("offset-x = 50%:-{}\n", width / 2)));
            for (side, module) in ["left", "center", "right"].into_iter().zip(positions) {
                assert!(ini.contains(&format!("modules-{side} = {module}\n")));
            }
            for metric in ["CPU", "RAM", "12%", "38%"] {
                assert_eq!(ini.contains(metric), mode != "zero");
            }
            assert_eq!(ini.contains("84%"), mode != "core");
            assert_eq!(ini.contains("Wed 23"), mode == "core");
            assert_eq!(ini.contains('●'), mode == "zero");
            assert_eq!(ini.contains('◉'), mode == "pulse");
            assert_eq!(ini.contains("▁▂▄▂▁"), mode == "pulse");
            assert_eq!(ini.contains("▃▃▄▄▃"), mode == "pulse");
            let bg = ini.lines().find_map(|l| l.strip_prefix("background = ")).unwrap();
            if (mode, theme) == ("pulse", "predator") {
                assert_eq!(bg, "#0D0D10");
            }
            assert!(surfaces.insert(bg.to_owned()));
            let workspaces = ini.split("[module/workspaces]").nth(1).unwrap()
                .split("[module/").next().unwrap();
            let roles: Vec<_> = workspaces.split("%{F#").skip(1).map(|s| &s[..6]).collect();
            assert_eq!(roles.len(), 4);
            for (i, role) in roles.iter().enumerate() {
                assert!(!roles[..i].contains(role));
                let ink = luminance(&format!("#{role}"));
                assert!((ink + 0.05) / (luminance(bg) + 0.05) >= 4.5, "{ini}");
            }
        }
    }
    assert_eq!(s.read("timer").matches(" 6s polybar -c /dev/stdin preview").count(), 9);
    let out = s.command(&["preview", "core", "abyss", "15"]).output().unwrap();
    assert!(out.status.success());
    assert!(s.read("timer").ends_with(" 15s polybar -c /dev/stdin preview\n"));
    for path in ["controller", ".vela", ".config"] {
        assert!(!s.0.join(path).exists());
    }
}

#[test]
fn offline_preview_has_no_product_label() {
    let page = include_str!("../design/overlay-preview.html");
    assert!(!page.to_ascii_lowercase().contains("vela"));
    assert_eq!(page.matches("class=\"widget ").count(), 9);
}

#[test]
fn preview_rejects_invalid_arguments_before_spawning() {
    let s = Session::new("preview-invalid");
    for args in [
        &["preview"][..], &["preview", "other", "abyss"], &["preview", "core", "../bad"],
        &["preview", "zero", "unknown"], &["preview", "zero", "silence", "0"],
        &["preview", "pulse", "abyss", "16"], &["preview", "core", "abyss", "1", "extra"],
    ] {
        assert!(!s.command(args).output().unwrap().status.success());
    }
    assert!(!s.0.join("timer").exists());
    assert!(!s.0.join("controller").exists());
}

#[test]
fn bundled_clock_and_battery_colors_have_readable_contrast() {
    for name in ["abyss", "predator", "silence"] {
        let text = fs::read_to_string(format!("themes/{name}.theme")).unwrap();
        let color = |key| {
            let value = text.lines().find_map(|line| line.strip_prefix(key)).unwrap();
            luminance(value)
        };
        let bg = color("background=");
        for key in ["foreground=", "accent="] {
            let fg = color(key);
            let ratio = (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05);
            assert!(ratio >= 4.5, "{name} {key} contrast {ratio:.2}:1");
        }
    }
}
