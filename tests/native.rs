mod common;

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{self, Command};

#[test]
fn native_check_is_read_only_and_requires_an_active_theme_reference() {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("native-{}", process::id()));
    fs::create_dir(&home).unwrap();
    common::native_files(&home);
    let state = home.join(".vela");
    let theme = home.join(".config/rofi/themes/nord.rasi");
    let original = fs::read_to_string(&theme).unwrap();
    let loader = home.join(".config/rofi/config.rasi");
    let reference = format!(r#"@theme "{}""#, theme.display());
    let run = |action| {
        Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &home)
            .env("PATH", &home)
            .args(["native", action])
            .output()
            .unwrap()
    };
    let checked = run("check");
    assert!(checked.status.success(), "{checked:?}");
    assert_eq!(fs::read_dir(&state).unwrap().count(), 0);
    assert!(!run("restore").status.success());
    fs::write(&loader, format!("//{reference}\n@theme \"other\"\n")).unwrap();
    assert!(!run("check").status.success());
    assert_eq!(fs::read_to_string(theme).unwrap(), original);
    assert_eq!(fs::read_dir(&state).unwrap().count(), 0);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn atmosphere_restores_exact_workload_only_snapshots_from_an_older_release() {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("legacy-atmosphere-{}", process::id()));
    fs::create_dir(&home).unwrap();
    common::native_files(&home);
    let target = ["rofi/themes/nord.rasi", "kitty/bspwm.conf", "polybar/colors.ini"]
        .map(|name| home.join(".config").join(name));
    let original = target.each_ref().map(|file| fs::read_to_string(file).unwrap());
    let journal = home.join(".vela/native.backup");
    let run = |action| {
        Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear().env("HOME", &home).env("PATH", &home)
            .args(["native", action]).output().unwrap()
    };
    for suffix in [
        "background_opacity 1.0\ncursor_blink_interval 0\nrepaint_delay 25\n",
        "repaint_delay 16\n",
        "",
    ] {
        let mut old = original.clone();
        old[1].push_str(suffix);
        fs::write(&target[1], &old[1]).unwrap();
        fs::write(&journal, format!("VELA NATIVE 2 abyss\0{}\0{}\0{}",
            original.join("\0"), old.join("\0"), old.join("\0"))).unwrap();
        fs::set_permissions(&journal, fs::Permissions::from_mode(0o600)).unwrap();
        for action in ["check", "restore"] {
            let result = run(action);
            assert!(result.status.success(), "{action}: {result:?}");
        }
        assert_eq!(target.each_ref().map(|file| fs::read_to_string(file).unwrap()), original);
        assert!(!journal.exists());
    }
    fs::remove_dir_all(home).unwrap();
}

const FILE: &str = ".config/polybar/current.ini";
const BACKUP: &str = ".vela/polybar-polling.backup";
const INPUT: &str = "[module/cpu]\r\ntype = internal/cpu\r\n; interval = 20\r\n\r\n\
    interval = 1  \r\nclick-left = run --arg=1\r\n\
    [module/net]\ninterval = 1\nexec = unchanged\n\
    [module/ram]\n# comment\ninterval=2\ntype = internal/memory";

struct Polling(PathBuf);

impl Polling {
    fn new(label: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("polling-{label}-{}", process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".vela")).unwrap();
        fs::set_permissions(root.join(".vela"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::create_dir_all(root.join(".config/polybar")).unwrap();
        fs::write(root.join(FILE), INPUT).unwrap();
        fs::set_permissions(root.join(FILE), fs::Permissions::from_mode(0o664)).unwrap();
        Self(root)
    }

    fn run(&self, action: &str, ok: bool) {
        self.run_bar("polling", action, ok);
    }

    fn run_bar(&self, command: &str, action: &str, ok: bool) {
        let result = Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .args(["bar", command, action])
            .output()
            .unwrap();
        assert_eq!(result.status.success(), ok, "{command} {action}: {result:?}");
        if ok {
            assert!(String::from_utf8_lossy(&result.stdout).contains("next normal launch"));
        }
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }
}

const WORKSPACE: &str = ".config/polybar/workspace.ini";
const WORKSPACE_BACKUP: &str = ".vela/polybar-workspaces.backup";
const WORKSPACE_FONT: &str = "\"Iosevka Nerd Font:size=18;5\"";
const WORKSPACE_INPUT: &str = "[global/wm]\r\ninclude-file = ~/.config/polybar/colors.ini\r\n\
    [bar/main]\r\nwidth = 18%\r\nheight = 36\r\n; font-0 stays in this comment\r\n\
    font-0\t =  \"Iosevka Nerd Font:size=18;5\" \t\r\nfont-1 = Iosevka Nerd Font:size=12;2\r\n\
    [bar/primary]\ninherit = bar/main\noffset-x = 41%\noffset-y = 15\npadding = 1\n\
    modules-center = workspaces\n[module/workspaces]\ntype = internal/xworkspaces\n\
    font-0 = Material Icons:style=Regular\nenable-click = true\nenable-scroll = true\n\
    label-active = \"∙ \"\nlabel-occupied = \"%icon% \"";

#[test]
fn workspace_compact_changes_only_the_default_font_and_restores_exactly() {
    let s = Polling::new("workspace-exact");
    fs::write(s.0.join(WORKSPACE), WORKSPACE_INPUT).unwrap();
    fs::set_permissions(s.0.join(WORKSPACE), fs::Permissions::from_mode(0o664)).unwrap();
    fs::write(s.0.join(".vela/native.backup"), "independent").unwrap();
    s.run("zero", true);
    let polling = s.read(FILE);
    let polling_backup = s.read(BACKUP);

    s.run_bar("workspaces", "restore", false);
    s.run_bar("workspaces", "compact", true);
    let expected = WORKSPACE_INPUT.replace(WORKSPACE_FONT, "\"Iosevka Nerd Font:size=14;4\"");
    let saved = format!("VELA WORKSPACES 1\n{WORKSPACE_INPUT}");
    let mode = |file| fs::metadata(s.0.join(file)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(WORKSPACE_BACKUP), 0o600);
    for _ in 0..2 {
        assert_eq!(s.read(WORKSPACE), expected);
        assert_eq!(s.read(WORKSPACE_BACKUP), saved);
        assert_eq!(mode(WORKSPACE), 0o664);
        s.run_bar("workspaces", "compact", true);
    }

    s.run_bar("workspaces", "restore", true);
    assert_eq!(s.read(WORKSPACE), WORKSPACE_INPUT);
    assert_eq!(mode(WORKSPACE), 0o664);
    assert!(!s.0.join(WORKSPACE_BACKUP).exists());
    assert_eq!(s.read(FILE), polling);
    assert_eq!(s.read(BACKUP), polling_backup);
    assert_eq!(s.read(".vela/native.backup"), "independent");
}

#[test]
fn workspace_refuses_ambiguous_settings_without_creating_a_backup() {
    let s = Polling::new("workspace-invalid");
    for bad in [
        WORKSPACE_INPUT.replace("[bar/main]", "[bar/other]"),
        WORKSPACE_INPUT.replace("[bar/primary]", "[bar/other]"),
        format!("{WORKSPACE_INPUT}\n[bar/main]"),
        format!("{WORKSPACE_INPUT}\n[bar/primary]"),
        WORKSPACE_INPUT.replace("[bar/main]", "[bar/main]\nfont-0 = Other:size=18;5"),
        WORKSPACE_INPUT.replace("[bar/primary]", "[bar/primary]\nfont-0 = Other:size=18;5"),
        WORKSPACE_INPUT.replace("[bar/main]", "[bar/main]\ninherit = bar/custom"),
        WORKSPACE_INPUT.replace("inherit = bar/main", "inherit = ${bar.parent}"),
        WORKSPACE_INPUT.replace("inherit = bar/main", "inherit = bar/main\ninherit=bar/main"),
        WORKSPACE_INPUT.replace("modules-center = workspaces", "modules-center = other"),
        WORKSPACE_INPUT.replace("colors.ini", "other.ini"),
        WORKSPACE_INPUT.replace("[bar/main]", "include-directory = conf.d\n[bar/main]"),
        WORKSPACE_INPUT.replace("font-0\t =  ", "; font-0 = "),
        WORKSPACE_INPUT.replace(WORKSPACE_FONT, "${fonts.normal}"),
        WORKSPACE_INPUT.replace(WORKSPACE_FONT, "\"Iosevka Nerd Font:size=18;5\" ; inline"),
        WORKSPACE_INPUT.replace(WORKSPACE_FONT, "\"Iosevka Nerd Font:size=18;5\u{1b}\""),
    ] {
        fs::write(s.0.join(WORKSPACE), &bad).unwrap();
        s.run_bar("workspaces", "compact", false);
        assert_eq!(s.read(WORKSPACE), bad);
        assert!(!s.0.join(WORKSPACE_BACKUP).exists());
    }
}

#[test]
fn workspace_refuses_conflicts_and_recovers_from_the_exact_original() {
    let s = Polling::new("workspace-recovery");
    let path = s.0.join(WORKSPACE);
    let backup = s.0.join(WORKSPACE_BACKUP);
    let lock = s.0.join(".vela/native.lock");
    fs::write(&path, WORKSPACE_INPUT).unwrap();
    fs::write(&lock, "busy").unwrap();
    s.run_bar("workspaces", "compact", false);
    assert!(!backup.exists());
    fs::remove_file(lock).unwrap();

    s.run_bar("workspaces", "compact", true);
    let compact = s.read(WORKSPACE);
    let saved = s.read(WORKSPACE_BACKUP);
    let manual = compact.replace("offset-y = 15", "offset-y = 18");
    fs::write(&path, &manual).unwrap();
    for action in ["compact", "restore"] {
        s.run_bar("workspaces", action, false);
        assert_eq!(s.read(WORKSPACE), manual);
        assert_eq!(s.read(WORKSPACE_BACKUP), saved);
    }
    // A crash after saving the backup but before installing the candidate.
    fs::write(&path, WORKSPACE_INPUT).unwrap();
    s.run_bar("workspaces", "compact", true);
    assert_eq!(s.read(WORKSPACE), compact);
    assert_eq!(s.read(WORKSPACE_BACKUP), saved);

    fs::set_permissions(&backup, fs::Permissions::from_mode(0o644)).unwrap();
    s.run_bar("workspaces", "restore", false);
    assert_eq!(s.read(WORKSPACE), compact);
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
    for invalid in [
        saved.replacen("WORKSPACES 1", "WORKSPACES 2", 1),
        format!("VELA WORKSPACES 1\n{}", " ".repeat(1_000_001)),
    ] {
        fs::write(&backup, &invalid).unwrap();
        s.run_bar("workspaces", "restore", false);
        assert_eq!(s.read(WORKSPACE), compact);
        assert_eq!(s.read(WORKSPACE_BACKUP), invalid);
    }
    fs::write(&backup, saved).unwrap();
    // A crash after restore but before removing the backup is also recoverable.
    fs::write(&path, WORKSPACE_INPUT).unwrap();
    s.run_bar("workspaces", "restore", true);
    assert_eq!(s.read(WORKSPACE), WORKSPACE_INPUT);
    assert!(!backup.exists());
}

impl Drop for Polling {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn polling_changes_only_two_intervals_and_restores_exact_bytes_and_permissions() {
    let s = Polling::new("exact");
    fs::write(s.0.join(".vela/native.backup"), "independent").unwrap();
    s.run("restore", false);
    s.run("zero", true);
    let saved = s.read(BACKUP);
    assert!(saved.ends_with(INPUT));
    let mode = |file| fs::metadata(s.0.join(file)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(BACKUP), 0o600);
    let expected = INPUT
        .replacen("interval = 1", "interval = 5", 1)
        .replace("interval=2", "interval=5");
    for _ in 0..2 {
        assert_eq!(s.read(FILE), expected);
        assert_eq!(mode(FILE), 0o664);
        s.run("zero", true);
        assert_eq!(s.read(BACKUP), saved);
    }
    s.run("restore", true);
    assert_eq!(s.read(FILE), INPUT);
    assert_eq!(mode(FILE), 0o664);
    assert!(!s.0.join(BACKUP).exists());
    assert_eq!(s.read(".vela/native.backup"), "independent");
}

#[test]
fn polling_retains_slower_values_and_recovers_interrupted_writes() {
    let s = Polling::new("recovery");
    let original = INPUT
        .replace("interval = 1  ", "interval = 5.75  ")
        .replace("interval=2", "interval=0.5");
    fs::write(s.0.join(FILE), &original).unwrap();
    s.run("zero", true);
    assert_eq!(s.read(FILE), original.replace("interval=0.5", "interval=5"));
    let saved = s.read(BACKUP);
    // Interrupted between saving the original and replacing the live file.
    fs::write(s.0.join(FILE), &original).unwrap();
    s.run("zero", true);
    assert_eq!(s.read(BACKUP), saved);
    assert_eq!(s.read(FILE), original.replace("interval=0.5", "interval=5"));
    // Interrupted after restoring the live file but before removing its backup.
    fs::write(s.0.join(FILE), &original).unwrap();
    s.run("restore", true);
    assert_eq!(s.read(FILE), original);
    assert!(!s.0.join(BACKUP).exists());
}

#[test]
fn polling_refuses_ambiguous_modules_and_non_literal_values_before_backup() {
    let s = Polling::new("ambiguous");
    for bad in [
        INPUT.replace("[module/cpu]", "[module/other]"),
        format!("{INPUT}\n[module/ram]"),
        format!("{INPUT}\ninterval = 3"),
        format!("{INPUT}\ntype = internal/memory"),
        INPUT.replace("internal/cpu", "custom/script"),
        INPUT.replace("interval=2", "interval=${foo.interval}"),
        INPUT.replace("interval=2", "interval=NaN"),
        INPUT.replace("interval=2", "interval=-1"),
        INPUT.replace("interval=2", "interval=0"),
        INPUT.replace("interval=2", "interval=2ms"),
        INPUT.replace("interval=2", "interval=1.2.3"),
        format!("{INPUT}\ninherit=module/other"),
    ] {
        fs::write(s.0.join(FILE), &bad).unwrap();
        s.run("zero", false);
        assert_eq!(s.read(FILE), bad);
        assert!(!s.0.join(BACKUP).exists());
    }
}

#[test]
fn polling_rejects_lock_links_and_conflicting_live_or_backup_edits() {
    let s = Polling::new("conflict");
    let file = s.0.join(FILE);
    let backup = s.0.join(BACKUP);
    let lock = s.0.join(".vela/native.lock");
    fs::write(&lock, "busy").unwrap();
    s.run("zero", false);
    fs::remove_file(lock).unwrap();
    fs::rename(&file, s.0.join("real")).unwrap();
    symlink(s.0.join("real"), &file).unwrap();
    s.run("zero", false);
    fs::remove_file(&file).unwrap();
    fs::rename(s.0.join("real"), &file).unwrap();
    symlink(&file, &backup).unwrap();
    s.run("zero", false);
    fs::remove_file(&backup).unwrap();
    s.run("zero", true);
    let candidate = s.read(FILE);
    let saved = s.read(BACKUP);
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o644)).unwrap();
    s.run("restore", false);
    assert_eq!(s.read(FILE), candidate);
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
    let manual = candidate.replace("unchanged", "manual");
    fs::write(&file, &manual).unwrap();
    for action in ["zero", "restore"] {
        s.run(action, false);
        assert_eq!(s.read(FILE), manual);
        assert_eq!(s.read(BACKUP), saved);
    }
    fs::write(&file, &candidate).unwrap();
    fs::write(&backup, saved.replace("run --arg=1", "unexpected")).unwrap();
    s.run("restore", false);
    assert_eq!(s.read(FILE), candidate);
}
