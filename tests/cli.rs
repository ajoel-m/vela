use std::fs;
use std::path::Path;
use std::process::{self, Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vela"))
        .args(args)
        .env_remove("DISPLAY")
        .output()
        .unwrap()
}

fn success(args: &[&str]) -> String {
    let output = run(args);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn rejected(args: &[&str], reason: &str) {
    let output = run(args);
    assert!(!output.status.success(), "{args:?}");
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(reason),
        "{output:?}"
    );
}

#[test]
fn help_is_compact_by_default_and_keeps_an_opt_in_full_reference() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("help-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_vela"))
            .args(args)
            .current_dir(&dir)
            .env_clear()
            .env("PATH", &dir)
            .output()
            .unwrap()
    };
    let help = |args: &[&str]| {
        let output = run(args);
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let short = help(&["--help"]);
    assert_eq!(short, help(&["-h"]));
    assert!(short.lines().count() < 20);
    assert!(short.lines().all(|line| line.chars().count() <= 80));
    for hint in ["dashboard", "fullscreen", "vela glance", "vela system --preview", "vela --help all"] {
        assert!(short.contains(hint), "{short}");
    }
    assert!(!short.contains("--state-dir"));

    let full = help(&["--help", "all"]);
    for command in [
        "vela profile <name|zero|core|pulse> [--check]",
        "vela space enter|exit|status",
        "vela padding <original|top|bottom|left|right|hidden|restore|status>",
        "vela fullscreen <toggle|sync|watch>",
        "vela widget <open|close|toggle|refresh|status|glance [1..15]>",
        "vela eww <render|start|stop|status>",
        "vela bar refresh [--check]",
        "vela wallpaper import <absolute-path>",
    ] {
        assert!(full.contains(command), "{full}");
    }
    for args in [&[][..], &["--help", "unknown"], &["--help", "all", "extra"]] {
        let output = run(args);
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("Usage:"));
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_dir(&dir).unwrap();
}

#[test]
fn lists_themes_in_order() {
    let output = success(&["list"]);
    let names: Vec<_> = output.lines().collect();
    assert!(names.is_sorted());
    for shipped in ["abyss", "forest", "predator", "silence"] {
        assert!(names.contains(&shipped));
    }
}

#[test]
fn pairs_each_mode_with_each_theme_without_applying_it() {
    for (mode, description) in [
        ("zero", "minimal"),
        ("core", "baseline"),
        ("pulse", "visual"),
    ] {
        for (name, accent) in [
            ("abyss", "#86C9F5"),
            ("forest", "#C73550"),
            ("predator", "#F53948"),
            ("silence", "#EE3E4D"),
        ] {
            let plan = success(&["plan", mode, name]);
            assert!(plan.contains(&format!("Mode: {mode} ({description}")));
            assert!(plan.contains(&format!("Theme: {name}")));
            assert!(plan.contains(&format!("bspwm.focused_border_color = {accent}")));
            assert!(plan.contains("Preserve bar visibility, reserved space and IP visibility"));
        }
    }
}

#[test]
fn rejects_invalid_requests() {
    rejected(&["plan", "fast", "abyss"], "mode");
    rejected(&["plan", "core", "missing"], "missing.theme");
    for name in ["", "..", "../themes/abyss", "/tmp/x", "a b", "a;id", "-x"] {
        rejected(&["plan", "core", name], "theme name");
    }
    rejected(&["list", "--themes"], "Usage");
    rejected(&["plan", "zero", "abyss", "extra"], "Usage");
    rejected(&["apply", "pulse", "silence"], "Usage");
}

#[test]
fn loads_only_data_from_the_selected_directory() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("themes-{}", process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.to_str().unwrap();
    let file = dir.join("frost-2.theme");
    let plan = ["plan", "core", "frost-2", "--themes", path];
    let list = ["list", "--themes", path];
    let valid = "background=#001122\nforeground=#ccddee\naccent=#aBc123\nborder=#223344\n";
    fs::write(&file, valid).unwrap();
    assert_eq!(success(&list), "frost-2\n");
    assert!(success(&plan).contains("bspwm.focused_border_color = #aBc123"));
    rejected(&["plan", "core", "abyss", "--themes", path], "abyss.theme");

    for (bad, reason) in [
        (valid.replace("#aBc123", "#abcdef00"), "color"),
        (valid.replace("#aBc123", "#12345Z"), "color"),
        (valid.replace("#aBc123", "$(id)"), "color"),
        (valid.replace("accent=#aBc123", ""), "missing"),
        (format!("{valid}accent=#aaaaaa"), "duplicate"),
        (format!("{valid}command=id"), "unknown"),
        (format!("{valid}not-a-pair"), "key=value"),
    ] {
        fs::write(&file, bad).unwrap();
        rejected(&plan, reason);
        rejected(&list, reason);
    }
    fs::remove_file(&file).unwrap();
    fs::remove_dir(&dir).unwrap();
}
