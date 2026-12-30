use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{self, Command};

const FILE: &str = ".config/picom/picom.conf";
const BACKUP: &str = ".vela/picom.backup";
const ORIGINAL: &str = r#"# fading = false;
shadow = false;
shadow-radius = 7;
shadow-offset-x = -7;
shadow-offset-y = -7;
shadow-exclude = [
  "name = 'Notification'",
  "class_g = 'Conky'",
  "_GTK_FRAME_EXTENTS@:c"
];
fading = true  # no semicolon
fade-in-step = 0.03;
fade-out-step = 0.03;
fade-exclude = [ "class_g = 'Rofi'" ];
inactive-opacity = 0.8;
frame-opacity = 0.5;
inactive-opacity-override = true;
active-opacity = 1.0;
# opacity-rule = ["90:class_g != 'Rofi'"];
opacity-rule = [
  "90:class_g != 'Rofi'"
];
backend = "xrender";
vsync = true
wintypes:
{
  tooltip = { fade = true; shadow = true; opacity = 0.75; focus = true; full-shadow = false; };
  dock = { shadow = false; }
  popup_menu = { opacity = 0.8; }
};
corner-radius = 15.0;
rounded-corners-exclude = [
  #"class_g = 'XTerm'",
  "class_g = 'Rofi'",
  "class_g = 'Polybar'",
];"#;

const LEGACY_B65FC4D_OPACITY_RULE: &str = "\
opacity-rule = [
  \"100:class_g = 'firefox'\",
  \"100:class_g = 'firefox-esr'\",
  \"100:class_g = 'Firefox'\",
  \"100:class_g = 'Navigator'\",
  \"100:class_g = 'Chromium'\",
  \"100:class_g = 'Google-chrome'\",
  \"100:class_g = 'Brave-browser'\",
  \"100:class_g = 'mpv'\",
  \"100:class_g = 'vlc'\",
  \"100:class_g = 'eww'\",
  \"100:class_g = 'Eww'\",
  \"100:class_g = 'Rofi'\",
  \"100:window_type = 'dock'\",
  \"100:window_type = 'desktop'\"
];";

const LEGACY_E317F0B_OPACITY_RULE: &str = "\
opacity-rule = [
  \"100:class_g = 'Rofi'\",
  \"100:class_g = 'rofi'\",
  \"100:class_g = 'eww'\",
  \"100:class_g = 'Eww'\",
  \"100:class_g = 'mpv'\",
  \"100:class_g = 'vlc'\",
  \"100:window_type = 'dock'\",
  \"100:window_type = 'desktop'\",
  \"85:focused && class_g != 'Rofi' && class_g != 'rofi' && class_g != 'eww' && class_g != 'Eww' && class_g != 'mpv' && class_g != 'vlc' && window_type != 'dock' && window_type != 'desktop'\"
];";

const PROTECTED_OPACITY_RULE: &str = "\
opacity-rule = [
  \"100:class_g = 'Rofi'\",
  \"100:class_g = 'rofi'\",
  \"100:class_g = 'eww'\",
  \"100:class_g = 'Eww'\",
  \"100:class_g = 'mpv'\",
  \"100:class_g = 'vlc'\",
  \"100:window_type = 'dock'\",
  \"100:window_type = 'desktop'\",
  \"90:focused && class_g != 'Rofi' && class_g != 'rofi' && class_g != 'eww' && class_g != 'Eww' && class_g != 'mpv' && class_g != 'vlc' && window_type != 'dock' && window_type != 'desktop'\"
];";

const FOCUS_EXCLUDE_BLOCK: &str = "\
focus-exclude = [
  \"class_g = 'Cairo-clock'\",
  \"class_g = 'Rofi'\",
  \"class_g = 'rofi'\",
  \"class_g = 'eww'\",
  \"class_g = 'Eww'\",
  \"class_g = 'mpv'\",
  \"class_g = 'vlc'\",
  \"window_type = 'dock'\",
  \"window_type = 'desktop'\"
];";

const CLEAN_ROUNDED_CORNERS_EXCLUDE: &str = "\
rounded-corners-exclude = [
  \"window_type = 'dock'\",
  \"window_type = 'desktop'\",
  \"class_g = 'eww'\",
  \"class_g = 'Eww'\",
  \"class_g = 'rofi'\",
  \"class_g = 'Rofi'\",
  \"class_g = 'Polybar'\"
];";

fn clean_zero_base(input: &str) -> String {
    let crlf = input.contains("\r\n");
    let old_rule = if crlf {
        "opacity-rule = [\r\n  \"90:class_g != 'Rofi'\"\r\n];"
    } else {
        "opacity-rule = [\n  \"90:class_g != 'Rofi'\"\n];"
    };
    let old_exclude = if crlf {
        "rounded-corners-exclude = [\r\n  #\"class_g = 'XTerm'\",\r\n  \"class_g = 'Rofi'\",\r\n  \"class_g = 'Polybar'\",\r\n];"
    } else {
        "rounded-corners-exclude = [\n  #\"class_g = 'XTerm'\",\n  \"class_g = 'Rofi'\",\n  \"class_g = 'Polybar'\",\n];"
    };
    let new_exclude = if crlf {
        CLEAN_ROUNDED_CORNERS_EXCLUDE.replace('\n', "\r\n")
    } else {
        CLEAN_ROUNDED_CORNERS_EXCLUDE.to_owned()
    };
    input
        .replace("inactive-opacity = 0.8", "inactive-opacity = 1.0")
        .replace("frame-opacity = 0.5", "frame-opacity = 1.0")
        .replace("inactive-opacity-override = true", "inactive-opacity-override = false")
        .replace(old_rule, "opacity-rule = [];")
        .replace(old_exclude, &new_exclude)
}

fn clean_b65fc4d_base(input: &str) -> String {
    let crlf = input.contains("\r\n");
    let nl = if crlf { "\r\n" } else { "\n" };
    clean_zero_base(input).replace("opacity-rule = [];", &LEGACY_B65FC4D_OPACITY_RULE.replace('\n', nl))
}

fn clean_focus_base_with(input: &str, inactive: &str, rule: &str) -> String {
    let crlf = input.contains("\r\n");
    let nl = if crlf { "\r\n" } else { "\n" };
    let old_rule = if crlf {
        "opacity-rule = [\r\n  \"90:class_g != 'Rofi'\"\r\n];"
    } else {
        "opacity-rule = [\n  \"90:class_g != 'Rofi'\"\n];"
    };
    let old_exclude = if crlf {
        "rounded-corners-exclude = [\r\n  #\"class_g = 'XTerm'\",\r\n  \"class_g = 'Rofi'\",\r\n  \"class_g = 'Polybar'\",\r\n];"
    } else {
        "rounded-corners-exclude = [\n  #\"class_g = 'XTerm'\",\n  \"class_g = 'Rofi'\",\n  \"class_g = 'Polybar'\",\n];"
    };
    let new_rule = rule.replace('\n', nl);
    let new_exclude = CLEAN_ROUNDED_CORNERS_EXCLUDE.replace('\n', nl);
    let focus_exclude = FOCUS_EXCLUDE_BLOCK.replace('\n', nl);
    let mut out = input
        .replace("inactive-opacity = 0.8", &format!("inactive-opacity = {inactive}"))
        .replace("frame-opacity = 0.5", "frame-opacity = 1.0")
        .replace("inactive-opacity-override = true", "inactive-opacity-override = false")
        .replace(old_rule, &new_rule)
        .replace(old_exclude, &new_exclude);
    if !out.ends_with('\n') {
        out.push_str(nl);
    }
    out.push_str(&focus_exclude);
    out.push_str(nl);
    out
}

fn clean_focus_base(input: &str) -> String {
    clean_focus_base_with(input, "0.7", PROTECTED_OPACITY_RULE)
}

fn clean_focus85_base(input: &str) -> String {
    clean_focus_base_with(input, "0.65", LEGACY_E317F0B_OPACITY_RULE)
}

const PULSE_ANIMATIONS: &str = "\
animations = (
  {
    triggers = [ \"open\", \"show\" ];
    preset = \"appear\";
    scale = 0.94;
    duration = 0.18;
  },
  {
    triggers = [ \"close\", \"hide\" ];
    preset = \"disappear\";
    scale = 0.94;
    duration = 0.15;
  },
  {
    triggers = [ \"geometry\" ];
    preset = \"geometry-change\";
    duration = 0.18;
  }
);
";

const LEGACY_V12_PULSE_ANIMATIONS: &str = "\
animations = (
  {
    triggers = [ \"open\", \"show\" ];
    preset = \"appear\";
    scale = 0.92;
    duration = 0.18;
  },
  {
    triggers = [ \"close\", \"hide\" ];
    preset = \"disappear\";
    scale = 0.92;
    duration = 0.16;
  },
  {
    triggers = [ \"geometry\" ];
    preset = \"geometry-change\";
    duration = 0.2;
  }
);
";

struct Session(PathBuf);

impl Session {
    fn new(label: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("picom-{label}-{}", process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".vela")).unwrap();
        fs::set_permissions(root.join(".vela"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::create_dir_all(root.join(".config/picom")).unwrap();
        fs::write(root.join(FILE), ORIGINAL).unwrap();
        fs::set_permissions(root.join(FILE), fs::Permissions::from_mode(0o664)).unwrap();
        Self(root)
    }

    fn run(&self, args: &[&str], ok: bool) {
        let output = Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .arg("picom")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok, "{args:?}: {output:?}");
        if ok {
            assert!(String::from_utf8_lossy(&output.stdout).contains("reload"));
        }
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
fn profiles_preserve_nested_rules_timing_offsets_comments_and_first_snapshot() {
    let s = Session::new("profiles");
    let original = ORIGINAL.replace('\n', "\r\n");
    fs::write(s.0.join(FILE), &original).unwrap();
    s.run(&["zero"], true);
    let expected = clean_focus_base(&original)
        .replace("fading = true", "fading = false")
        .replace("corner-radius = 15.0", "corner-radius = 0");
    assert_eq!(s.read(FILE), expected);
    let saved = s.read(BACKUP);
    let mode = |file| fs::metadata(s.0.join(file)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(BACKUP), 0o600);
    assert_eq!(mode(FILE), 0o664);
    let focus = clean_focus_base(&original);
    let core = focus.replace("fading = true", "fading = false");
    let pulse = focus.replacen("shadow = false", "shadow = true", 1);
    s.run(&["pulse", "--motion"], true);
    let timed = pulse
        .replace("fade-in-step = 0.03", "fade-in-step = 0.16")
        .replace("fade-out-step = 0.03", "fade-out-step = 0.16");
    let animations = PULSE_ANIMATIONS.replace('\n', "\r\n");
    assert_eq!(s.read(FILE), format!("{timed}fade-delta = 5;\r\n{animations}"));
    s.run(&["pulse"], true);
    assert_eq!(s.read(FILE), pulse.replace("fading = true", "fading = false"));
    s.run(&["core"], true);
    assert_eq!(s.read(FILE), core);
    assert_eq!(s.read(BACKUP), saved);
    s.run(&["zero"], true);
    assert_eq!(s.read(FILE), expected);
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), original);
    assert_eq!(mode(FILE), 0o664);
    assert!(!s.0.join(BACKUP).exists());
}

#[test]
fn generated_output_must_fit_the_same_limit_as_the_original() {
    let s = Session::new("size");
    let mut input = format!("{ORIGINAL}\n#");
    input.push_str(&"x".repeat(1_000_000 - input.len()));
    fs::write(s.0.join(FILE), &input).unwrap();
    // Pulse without motion grows by one byte when shadow is already enabled.
    let same_size = input.replacen("shadow = false;", "shadow = true; ", 1);
    fs::write(s.0.join(FILE), &same_size).unwrap();
    s.run(&["pulse"], false);
    assert_eq!(s.read(FILE), same_size);
    assert!(!s.0.join(BACKUP).exists());
}

#[test]
fn atmosphere_motion_upgrades_legacy_timing_and_restores_exact_bytes() {
    let s = Session::new("atmosphere-legacy");
    let original = ORIGINAL.replace(
        "fade-in-step = 0.03;",
        "fade-delta : 24;\nfade-in-step = 0.07;\nno-fading-openclose = true;",
    );
    let old_motion = original.replacen("shadow = false", "shadow = true", 1);
    fs::write(s.0.join(FILE), &old_motion).unwrap();
    let backup = s.0.join(BACKUP);
    fs::write(&backup, format!("VELA PICOM 1\n{original}")).unwrap();
    fs::set_permissions(backup, fs::Permissions::from_mode(0o600)).unwrap();
    s.run(&["pulse", "--motion"], true);
    let clean_motion = clean_focus_base(&old_motion);
    let motion = clean_motion
        .replace("fade-delta : 24", "fade-delta : 5")
        .replace("fade-in-step = 0.07", "fade-in-step = 0.16")
        .replace("fade-out-step = 0.03", "fade-out-step = 0.16");
    assert_eq!(s.read(FILE), format!("{motion}{PULSE_ANIMATIONS}"));
    s.run(&["pulse"], true);
    assert_eq!(s.read(FILE), clean_motion.replace("fading = true", "fading = false"));
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), original);
}

#[test]
fn atmosphere_missing_timing_is_added_only_for_motion_and_invalid_settings_are_safe() {
    let s = Session::new("atmosphere-optional");
    let original = ORIGINAL.replace("fade-in-step = 0.03;\nfade-out-step = 0.03;\n", "")
        .replace('\n', "\r\n");
    fs::write(s.0.join(FILE), &original).unwrap();
    s.run(&["pulse"], true);
    assert!(!s.read(FILE).contains("fade-delta"));
    assert!(!s.read(FILE).contains("animations = ("));
    s.run(&["pulse", "--motion"], true);
    let timed = s.read(FILE);
    for line in [
        "fade-delta = 5;\r\n",
        "fade-in-step = 0.16;\r\n",
        "fade-out-step = 0.16;\r\n",
        "animations = (\r\n",
        "    preset = \"appear\";\r\n",
        "    preset = \"disappear\";\r\n",
        "    preset = \"geometry-change\";\r\n",
    ] {
        assert!(timed.contains(line), "{line:?}: {timed}");
    }
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), original);
    for tail in ["fade-delta = 0;", "fade-delta = 2.5;", "fade-in-step = true;", "fade-out-step = \"bad\";",
        "fade-delta = 10;\nfade-delta = 20;"] {
        let unsupported = format!("{original}\r\n{tail}\r\n");
        fs::write(s.0.join(FILE), &unsupported).unwrap();
        s.run(&["pulse", "--motion"], false);
        assert_eq!(s.read(FILE), unsupported);
        assert!(!s.0.join(BACKUP).exists());
    }
}

#[test]
fn zero_disables_active_shadows_and_changes_only_the_exact_inline_rule() {
    let s = Session::new("inline");
    let original = ORIGINAL
        .replacen("shadow = false;", "shadow = true;", 1)
        .replace("active-opacity = 1.0;", "active-opacity = 0.95;")
        .replace("opacity-rule = [\n  \"90:class_g != 'Rofi'\"\n];",
                 "opacity-rule = [ \"90:class_g != 'Rofi'\" ];");
    fs::write(s.0.join(FILE), &original).unwrap();
    s.run(&["zero"], true);
    let zero = s.read(FILE);
    assert!(zero.contains("\nshadow = false;"));
    assert!(zero.contains("\nactive-opacity = 1.0;"));
    assert!(zero.contains("\ninactive-opacity = 0.7;"));
    assert!(zero.contains("\nframe-opacity = 1.0;"));
    assert!(zero.contains("\ninactive-opacity-override = false;"));
    assert!(zero.contains("100:class_g = 'eww'"));
    assert!(zero.contains("90:focused &&"));
    assert!(zero.contains("focus-exclude = ["));
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), original);
}

#[test]
fn rejects_ambiguous_or_unsafe_input_before_creating_a_backup() {
    let s = Session::new("invalid");
    for args in [
        &["zero", "--motion"][..], &["core", "--motion"], &["restore", "--motion"],
        &["pulse", "--force"], &["restore"], &[],
    ] {
        s.run(args, false);
    }
    for invalid in [
        format!("{ORIGINAL}\nshadow = true;"),
        format!("{ORIGINAL}\n@include \"extra.conf\""),
        ORIGINAL.replace("15.0", "-3"),
        ORIGINAL.replace("fading = true", "fading = unknown"),
        ORIGINAL.replace("active-opacity = 1.0;", ""),
        ORIGINAL.replace("frame-opacity = 0.5", "frame-opacity = 1.5"),
        ORIGINAL.replace("90:class_g", "80:class_g"),
        ORIGINAL.replace("  \"90:class_g", "  \"75:other\", \"90:class_g"),
        ORIGINAL.replace("  \"90:class_g", "  \"90:class_g != 'Rofi'\", \"90:class_g"),
        ORIGINAL.replace("};\ncorner-radius", "\ncorner-radius"),
        ORIGINAL.replace("vsync = true", "vsync = \"unterminated"),
        format!("{ORIGINAL}\n#{}", "x".repeat(1_000_000)),
    ] {
        fs::write(s.0.join(FILE), &invalid).unwrap();
        s.run(&["zero"], false);
        assert_eq!(s.read(FILE), invalid);
        assert!(!s.0.join(BACKUP).exists());
    }
}

#[test]
fn interrupted_apply_and_restore_are_repeatable_but_manual_edits_are_never_installed() {
    let s = Session::new("recovery");
    let file = s.0.join(FILE);
    s.run(&["pulse"], true);
    let saved = s.read(BACKUP);
    let applied = s.read(FILE);
    fs::write(&file, ORIGINAL).unwrap();
    s.run(&["pulse"], true);
    assert_eq!(s.read(FILE), applied);
    for edit in [applied.replace("-7", "-9"), applied.replace("15.0", "7.0")] {
        fs::write(&file, &edit).unwrap();
        s.run(&["zero"], false);
        s.run(&["restore"], false);
        assert_eq!(s.read(FILE), edit);
        assert_eq!(s.read(BACKUP), saved);
    }
    fs::write(&file, ORIGINAL).unwrap();
    fs::write(s.0.join(BACKUP), saved.replace("xrender", "other")).unwrap();
    s.run(&["restore"], false);
    assert_eq!(s.read(FILE), ORIGINAL);
    fs::write(s.0.join(BACKUP), saved).unwrap();
    s.run(&["restore"], true);
    assert!(!s.0.join(BACKUP).exists());
}

#[test]
fn native_lock_links_and_non_private_backup_block_writes() {
    let s = Session::new("unsafe");
    let lock = s.0.join(".vela/native.lock");
    fs::write(&lock, "busy").unwrap();
    s.run(&["zero"], false);
    fs::remove_file(lock).unwrap();
    let file = s.0.join(FILE);
    let target = s.0.join("real");
    fs::rename(&file, &target).unwrap();
    symlink(&target, &file).unwrap();
    s.run(&["zero"], false);
    fs::remove_file(&file).unwrap();
    fs::rename(target, &file).unwrap();
    symlink(&file, s.0.join(BACKUP)).unwrap();
    s.run(&["zero"], false);
    fs::remove_file(s.0.join(BACKUP)).unwrap();
    s.run(&["zero"], true);
    fs::set_permissions(s.0.join(BACKUP), fs::Permissions::from_mode(0o644)).unwrap();
    let before = s.read(FILE);
    s.run(&["restore"], false);
    assert_eq!(s.read(FILE), before);
}

#[test]
fn v12_animations_and_rules_parse_and_restore_byte_exact() {
    let s = Session::new("v12-blocks");
    let custom_animations = "\
animations = (
  # User custom open animation
  {
    triggers = [ \"open\", \"show\" ];
    offset-y = {
      curve = \"cubic-bezier(0.1, 0.9, 0.2, 1.0)\";
      duration = 0.25;
      start = -20;
      end = 0;
    };
    mode = linear;
    enabled = true;
  },
);";
    let custom_rules = "\
rules = (
  {
    match = \"class_g = 'Rofi'\";
    corner-radius = 0;
    shadow = false;
    animations = (
      {
        triggers = [ \"open\" ];
        preset = \"fly-in\";
        direction = \"down\";
        duration = 0.15;
      }
    );
  },
  {
    match = \"window_type = 'tooltip'\";
    opacity = 0.75;
    full-shadow = false;
  }
);";
    let original = format!("{ORIGINAL}\n{custom_animations}\n{custom_rules}\n");
    fs::write(s.0.join(FILE), &original).unwrap();

    // Core sets focus-follow opacity protection, disables fading, and keeps corner exclusions while preserving animations and rules verbatim.
    s.run(&["core"], true);
    let focus_base = clean_focus_base(&original);
    let core_expected = focus_base.replace("fading = true", "fading = false");
    assert_eq!(s.read(FILE), core_expected);
    assert!(s.read(FILE).contains(custom_animations));
    assert!(s.read(FILE).contains(custom_rules));

    // Pulse without motion leaves original animations and rules intact.
    s.run(&["pulse"], true);
    let pulse_static = focus_base
        .replacen("shadow = false", "shadow = true", 1)
        .replace("fading = true", "fading = false");
    assert_eq!(s.read(FILE), pulse_static);
    assert!(s.read(FILE).contains(custom_animations));
    assert!(s.read(FILE).contains(custom_rules));

    // Pulse with motion replaces top-level animations with v12.5 presets and keeps rules verbatim.
    s.run(&["pulse", "--motion"], true);
    let pulse_motion = s.read(FILE);
    assert!(pulse_motion.contains(PULSE_ANIMATIONS.trim_end()));
    assert!(!pulse_motion.contains("cubic-bezier(0.1, 0.9, 0.2, 1.0)"));
    assert!(pulse_motion.contains(custom_rules));

    // Zero replaces existing top-level animations with animations = (); and disables effects.
    s.run(&["zero"], true);
    let zero = s.read(FILE);
    assert!(zero.contains("\nanimations = ();\n"));
    assert!(zero.contains("\nshadow = false;"));
    assert!(zero.contains("\nfading = false"));
    assert!(zero.contains("\ncorner-radius = 0;"));
    assert!(zero.contains(custom_rules));

    // Restore returns byte-exact original and removes backup.
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), original);
    assert!(!s.0.join(BACKUP).exists());
}

#[test]
fn zero_does_not_add_animations_when_absent_and_pulse_motion_restores_byte_exact() {
    let s = Session::new("v12-absent");
    s.run(&["zero"], true);
    assert!(!s.read(FILE).contains("animations"));
    s.run(&["pulse", "--motion"], true);
    let motion = s.read(FILE);
    assert!(motion.contains(PULSE_ANIMATIONS));
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), ORIGINAL);
    assert!(!s.0.join(BACKUP).exists());
}

#[test]
fn legacy_pre_v12_motion_config_passes_drift_check_and_restores_cleanly() {
    let s = Session::new("v12-legacy-compat");
    let legacy_motion = format!(
        "{}\nfade-delta = 10;\n",
        ORIGINAL
            .replacen("shadow = false", "shadow = true", 1)
            .replace("fade-in-step = 0.03", "fade-in-step = 0.08")
            .replace("fade-out-step = 0.03", "fade-out-step = 0.08")
    );
    fs::write(s.0.join(FILE), &legacy_motion).unwrap();
    let backup = s.0.join(BACKUP);
    fs::write(&backup, format!("VELA PICOM 1\n{ORIGINAL}")).unwrap();
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();

    // Restoring directly from a pre-v12.5 motion-rendered file succeeds byte-exact.
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), ORIGINAL);
    assert!(!backup.exists());

    // Upgrading in-place from a pre-v12.5 motion-rendered file to v12.5 motion also succeeds.
    fs::write(s.0.join(FILE), &legacy_motion).unwrap();
    fs::write(&backup, format!("VELA PICOM 1\n{ORIGINAL}")).unwrap();
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
    s.run(&["pulse", "--motion"], true);
    let expected_modern = format!(
        "{}fade-delta = 5;\n{PULSE_ANIMATIONS}",
        clean_focus_base(ORIGINAL)
            .replacen("shadow = false", "shadow = true", 1)
            .replace("fade-in-step = 0.03", "fade-in-step = 0.16")
            .replace("fade-out-step = 0.03", "fade-out-step = 0.16")
    );
    assert_eq!(s.read(FILE), expected_modern);
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), ORIGINAL);
}

#[test]
fn legacy_v12_092_motion_config_passes_drift_check_upgrades_and_restores_byte_exact() {
    let s = Session::new("v12-092-compat");
    let timed = format!(
        "{}\nfade-delta = 10;\n",
        ORIGINAL
            .replacen("shadow = false", "shadow = true", 1)
            .replace("fade-in-step = 0.03", "fade-in-step = 0.08")
            .replace("fade-out-step = 0.03", "fade-out-step = 0.08")
    );
    let old_v12 = format!("{timed}{LEGACY_V12_PULSE_ANIMATIONS}");
    let backup = s.0.join(BACKUP);

    // Restoring directly from the previous 0.92/0.16/0.2 v12.5 output succeeds byte-exact.
    fs::write(s.0.join(FILE), &old_v12).unwrap();
    fs::write(&backup, format!("VELA PICOM 1\n{ORIGINAL}")).unwrap();
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), ORIGINAL);
    assert!(!backup.exists());

    // Upgrading in-place from the previous 0.92/0.16/0.2 output writes the tuned 0.94/0.15/0.18 block
    // with focus-follow opacity rules and clean corner exclusions.
    fs::write(s.0.join(FILE), &old_v12).unwrap();
    fs::write(&backup, format!("VELA PICOM 1\n{ORIGINAL}")).unwrap();
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
    s.run(&["pulse", "--motion"], true);
    let expected_modern = format!(
        "{}fade-delta = 5;\n{PULSE_ANIMATIONS}",
        clean_focus_base(ORIGINAL)
            .replacen("shadow = false", "shadow = true", 1)
            .replace("fade-in-step = 0.03", "fade-in-step = 0.16")
            .replace("fade-out-step = 0.03", "fade-out-step = 0.16")
    );
    assert_eq!(s.read(FILE), expected_modern);
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), ORIGINAL);
    assert!(!backup.exists());

    // Also verify in-place replacement when the original file already had a custom animations block.
    let custom = "animations = (\n  { triggers = [ \"open\" ]; preset = \"fly-in\"; duration = 0.25; }\n);\n";
    let with_custom = format!("{ORIGINAL}\n{custom}");
    let replaced_old = format!(
        "{}fade-delta = 10;\n",
        with_custom
            .replacen("shadow = false", "shadow = true", 1)
            .replace("fade-in-step = 0.03", "fade-in-step = 0.08")
            .replace("fade-out-step = 0.03", "fade-out-step = 0.08")
            .replace(custom, LEGACY_V12_PULSE_ANIMATIONS)
    );
    fs::write(s.0.join(FILE), &replaced_old).unwrap();
    fs::write(&backup, format!("VELA PICOM 1\n{with_custom}")).unwrap();
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), with_custom);
    assert!(!backup.exists());
}

#[test]
fn legacy_b65fc4d_opaque_v12_config_passes_drift_check_upgrades_and_restores_byte_exact() {
    let s = Session::new("v12-b65fc4d-compat");
    let backup = s.0.join(BACKUP);
    let b65_core = clean_b65fc4d_base(ORIGINAL);
    let b65_pulse_static = b65_core
        .replacen("shadow = false", "shadow = true", 1)
        .replace("fading = true", "fading = false");
    let b65_pulse_motion = format!(
        "{}\nfade-delta = 10;\n{PULSE_ANIMATIONS}",
        b65_core
            .replacen("shadow = false", "shadow = true", 1)
            .replace("fade-in-step = 0.03", "fade-in-step = 0.08")
            .replace("fade-out-step = 0.03", "fade-out-step = 0.08")
    );

    // Every previous b65fc4d mode (Core, PulseStatic, PulseMotion) restores byte-exact.
    for applied in [&b65_core, &b65_pulse_static, &b65_pulse_motion] {
        fs::write(s.0.join(FILE), applied).unwrap();
        fs::write(&backup, format!("VELA PICOM 1\n{ORIGINAL}")).unwrap();
        fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
        s.run(&["restore"], true);
        assert_eq!(s.read(FILE), ORIGINAL);
        assert!(!backup.exists());
    }

    // Upgrading in-place from b65fc4d PulseMotion switches cleanly to 0.70/0.90 focus-follow transparency.
    fs::write(s.0.join(FILE), &b65_pulse_motion).unwrap();
    fs::write(&backup, format!("VELA PICOM 1\n{ORIGINAL}")).unwrap();
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
    s.run(&["pulse", "--motion"], true);
    let upgraded = s.read(FILE);
    assert!(upgraded.contains("inactive-opacity = 0.7;"), "{upgraded}");
    assert!(upgraded.contains("90:focused &&"), "{upgraded}");
    assert!(upgraded.contains("100:class_g = 'eww'"), "{upgraded}");
    assert!(upgraded.contains("focus-exclude = ["), "{upgraded}");
    assert!(upgraded.contains("fade-delta = 5;"), "{upgraded}");
    assert!(upgraded.contains("fade-in-step = 0.16;"), "{upgraded}");
    assert!(upgraded.contains("fade-out-step = 0.16;"), "{upgraded}");
    assert!(!upgraded.contains("firefox"), "{upgraded}");
    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), ORIGINAL);
    assert!(!backup.exists());
}

#[test]
fn legacy_212e64e_focus_v12_config_passes_drift_check_upgrades_and_restores_byte_exact() {
    let s = Session::new("v12-212e64e-compat");
    let backup = s.0.join(BACKUP);
    let legacy_core = clean_focus85_base(ORIGINAL);
    let legacy_zero = clean_zero_base(ORIGINAL)
        .replace("fading = true", "fading = false")
        .replace("corner-radius = 15.0", "corner-radius = 0");
    let legacy_pulse_motion = format!(
        "{}fade-delta = 10;\n{PULSE_ANIMATIONS}",
        legacy_core
            .replacen("shadow = false", "shadow = true", 1)
            .replace("fade-in-step = 0.03", "fade-in-step = 0.08")
            .replace("fade-out-step = 0.03", "fade-out-step = 0.08")
    );

    // Every 212e64e rendered output restores byte-exact.
    for applied in [&legacy_core, &legacy_zero, &legacy_pulse_motion] {
        fs::write(s.0.join(FILE), applied).unwrap();
        fs::write(&backup, format!("VELA PICOM 1\n{ORIGINAL}")).unwrap();
        fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
        s.run(&["restore"], true);
        assert_eq!(s.read(FILE), ORIGINAL);
        assert!(!backup.exists());
    }

    // Upgrading in-place from 212e64e Core (fading = true, 0.65/85:) -> new Core (fading = false, 0.7/90:) & new Zero.
    fs::write(s.0.join(FILE), &legacy_core).unwrap();
    fs::write(&backup, format!("VELA PICOM 1\n{ORIGINAL}")).unwrap();
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
    s.run(&["core"], true);
    let new_core = s.read(FILE);
    assert!(new_core.contains("fading = false"), "{new_core}");
    assert!(new_core.contains("inactive-opacity = 0.7;"), "{new_core}");
    assert!(new_core.contains("90:focused &&"), "{new_core}");

    s.run(&["zero"], true);
    let new_zero = s.read(FILE);
    assert!(new_zero.contains("fading = false"), "{new_zero}");
    assert!(new_zero.contains("shadow = false;"), "{new_zero}");
    assert!(new_zero.contains("corner-radius = 0;"), "{new_zero}");
    assert!(new_zero.contains("inactive-opacity = 0.7;"), "{new_zero}");
    assert!(new_zero.contains("90:focused &&"), "{new_zero}");

    // Upgrading in-place from 212e64e PulseMotion (10/0.08/0.08, 0.65/85:) -> new PulseMotion (5/0.16/0.16, 0.7/90:).
    fs::write(s.0.join(FILE), &legacy_pulse_motion).unwrap();
    s.run(&["pulse", "--motion"], true);
    let new_motion = s.read(FILE);
    assert!(new_motion.contains("fading = true"), "{new_motion}");
    assert!(new_motion.contains("fade-delta = 5;"), "{new_motion}");
    assert!(new_motion.contains("fade-in-step = 0.16;"), "{new_motion}");
    assert!(new_motion.contains("fade-out-step = 0.16;"), "{new_motion}");
    assert!(new_motion.contains("inactive-opacity = 0.7;"), "{new_motion}");
    assert!(new_motion.contains("90:focused &&"), "{new_motion}");

    s.run(&["restore"], true);
    assert_eq!(s.read(FILE), ORIGINAL);
    assert!(!backup.exists());
}

#[test]
fn legacy_e317f0b_focus85_v12_config_passes_drift_check_upgrades_and_restores_byte_exact() {
    let s = Session::new("v12-e317f0b-compat");
    let backup = s.0.join(BACKUP);
    let base85 = clean_focus85_base(ORIGINAL);
    let e317_zero = base85
        .replace("fading = true", "fading = false")
        .replace("corner-radius = 15.0", "corner-radius = 0");
    let e317_core = base85.replace("fading = true", "fading = false");
    let e317_pulse_static = base85
        .replacen("shadow = false", "shadow = true", 1)
        .replace("fading = true", "fading = false");
    let e317_pulse_motion = format!(
        "{}fade-delta = 5;\n{PULSE_ANIMATIONS}",
        base85
            .replacen("shadow = false", "shadow = true", 1)
            .replace("fade-in-step = 0.03", "fade-in-step = 0.16")
            .replace("fade-out-step = 0.03", "fade-out-step = 0.16")
    );

    // Every e317f0b rendered output (Zero, Core, PulseStatic, PulseMotion) restores byte-exact.
    for applied in [&e317_zero, &e317_core, &e317_pulse_static, &e317_pulse_motion] {
        fs::write(s.0.join(FILE), applied).unwrap();
        fs::write(&backup, format!("VELA PICOM 1\n{ORIGINAL}")).unwrap();
        fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
        s.run(&["restore"], true);
        assert_eq!(s.read(FILE), ORIGINAL);
        assert!(!backup.exists());
    }

    // Upgrading in-place from every e317f0b mode passes drift-check and applies 0.7 / 90:focused.
    for (legacy, args) in [
        (&e317_zero, &["zero"][..]),
        (&e317_core, &["core"][..]),
        (&e317_pulse_static, &["pulse"][..]),
        (&e317_pulse_motion, &["pulse", "--motion"][..]),
    ] {
        fs::write(s.0.join(FILE), legacy).unwrap();
        fs::write(&backup, format!("VELA PICOM 1\n{ORIGINAL}")).unwrap();
        fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
        s.run(args, true);
        let upgraded = s.read(FILE);
        assert!(upgraded.contains("inactive-opacity = 0.7;"), "{args:?}: {upgraded}");
        assert!(upgraded.contains("90:focused &&"), "{args:?}: {upgraded}");
        assert!(!upgraded.contains("85:focused &&"), "{args:?}: {upgraded}");
        s.run(&["restore"], true);
        assert_eq!(s.read(FILE), ORIGINAL);
        assert!(!backup.exists());
    }
}

#[test]
fn rejects_malformed_or_unterminated_v12_lists_without_mutating_files() {
    let s = Session::new("v12-invalid");
    for tail in [
        "animations = (",
        "animations = ( { triggers = [ \"open\" ]; );",
        "animations = ( { triggers = [ \"open\" ; }; );",
        "animations = ( { preset = \"appear; }; );",
        "animations = ( { preset = \"appear\"; } { preset = \"disappear\"; } );",
        "animations = ( , { preset = \"appear\"; } );",
        "animations = true;",
        "rules = \"invalid\";",
        "animations = ( { include = \"extra.conf\"; } );",
        "animations = ( { preset = \"appear\"; preset = \"disappear\"; } );",
        "rules = ( { match = \"focused\"; }",
    ] {
        let invalid = format!("{ORIGINAL}\n{tail}\n");
        fs::write(s.0.join(FILE), &invalid).unwrap();
        s.run(&["zero"], false);
        assert_eq!(s.read(FILE), invalid);
        assert!(!s.0.join(BACKUP).exists());
        s.run(&["pulse", "--motion"], false);
        assert_eq!(s.read(FILE), invalid);
        assert!(!s.0.join(BACKUP).exists());
    }
}
