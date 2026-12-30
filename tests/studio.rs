use std::fs;
use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(label: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("studio-{label}-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }

    fn state(&self) -> PathBuf {
        self.0.join("state")
    }

    fn run_at(&self, state: Option<&Path>, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vela"));
        command.env_clear().env("HOME", &self.0);
        if let Some(state) = state {
            command.env("VELA_STATE_DIR", state);
        }
        command.args(args).output().unwrap()
    }

    fn run(&self, args: &[&str], ok: bool) -> String {
        let output = self.run_at(Some(&self.state()), args);
        assert_eq!(output.status.success(), ok, "{args:?}: {output:?}");
        if ok {
            String::from_utf8(output.stdout).unwrap()
        } else {
            assert!(output.stdout.is_empty());
            String::from_utf8(output.stderr).unwrap()
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn saves_privately_without_applying_or_changing_legacy_history() {
    let home = Sandbox::new("save");
    assert_eq!(home.run(&["profile", "list"], true), "");
    home.run(&["profile", "show", "desk"], false);
    assert!(!home.state().exists());

    home.run(&["profile", "save", "z-late", "zero"], true);
    assert_eq!(mode(&home.state()), 0o700);
    let catalog = home.state().join("profiles");
    let path = catalog.join("desk.profile");
    assert_eq!(mode(&catalog), 0o700);

    let history = b"VELA 1\npulse silence\nzero abyss\n";
    fs::write(home.state().join("vela.state"), history).unwrap();
    let saved = home.run(&["profile", "save", "desk", "core", "predator"], true);
    assert!(saved.contains("not applied"));
    assert_eq!(mode(&path), 0o600);
    assert_eq!(home.run(&["profile", "list"], true), "desk\nz-late\n");
    let info = home.run(&["profile", "show", "desk"], true);
    assert!(info.contains("mode=core\ntheme=predator\nwallpaper=predator\nbar_palette=predator\n"));
    let before = fs::read(&path).unwrap();
    assert!(home
        .run(&["profile", "save", "desk", "pulse"], false)
        .contains("already exists"));
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::read(home.state().join("vela.state")).unwrap(), history);
    assert!(!home.0.join(".config").exists());
    assert!(!home.0.join(".vela").exists());
}

#[test]
fn defaults_to_home_only_when_environment_override_is_unset() {
    let home = Sandbox::new("default");
    let out = home.run_at(None, &["profile", "save", "visual", "pulse"]);
    assert!(out.status.success(), "{out:?}");
    assert!(home.0.join(".vela/profiles/visual.profile").exists());
    assert!(!home.state().exists());
    let out = home.run_at(Some(Path::new("")), &["profile", "list"]);
    assert!(!out.status.success(), "{out:?}");
}

#[test]
fn creates_exact_private_modes_even_with_a_restrictive_umask() {
    let home = Sandbox::new("umask");
    let result = Command::new("/bin/sh")
        .args(["-c", "umask 777; exec \"$1\" profile save desk core", "sh"])
        .arg(env!("CARGO_BIN_EXE_vela"))
        .env_clear()
        .env("HOME", &home.0)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(mode(&home.0.join(".vela")), 0o700);
    assert_eq!(mode(&home.0.join(".vela/profiles")), 0o700);
    assert_eq!(mode(&home.0.join(".vela/profiles/desk.profile")), 0o600);
}

#[test]
fn invalid_identifiers_and_values_do_not_create_state() {
    let home = Sandbox::new("invalid");
    let long = "a".repeat(49);
    for name in [
        "", "../escape", ".", "/tmp/file", "a/b", "a;id", "a\nb", "a.b", "A", "á", "list", &long,
    ] {
        assert!(home
            .run(&["profile", "save", name, "core"], false)
            .contains("profile name"));
        home.run(&["profile", "show", name], false);
    }
    home.run(&["profile", "save", "desk", "fast"], false);
    home.run(&["profile", "save", "desk", "core", "$(id)"], false);
    assert!(!home.state().exists());
}

#[test]
fn rejects_links_unsafe_permissions_and_invalid_records() {
    let home = Sandbox::new("unsafe");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(home.0.join("other"))
        .unwrap();
    let other = home.0.join("other");
    symlink(&other, home.state()).unwrap();
    home.run(&["profile", "list"], false);
    home.run(&["profile", "save", "desk", "core"], false);
    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
    fs::remove_file(home.state()).unwrap();

    home.run(&["profile", "save", "desk", "core"], true);
    let catalog = home.state().join("profiles");
    let profile = catalog.join("desk.profile");
    let outside = other.join("data");
    fs::rename(&profile, &outside).unwrap();
    let original = fs::read(&outside).unwrap();
    symlink(&outside, &profile).unwrap();
    home.run(&["profile", "show", "desk"], false);
    home.run(&["profile", "save", "desk", "core"], false);
    fs::remove_file(&profile).unwrap();
    fs::hard_link(&outside, &profile).unwrap();
    home.run(&["profile", "show", "desk"], false);
    home.run(&["profile", "save", "desk", "core"], false);
    fs::remove_file(&profile).unwrap();
    assert_eq!(fs::read(&outside).unwrap(), original);
    fs::copy(&outside, &profile).unwrap();
    fs::set_permissions(&profile, fs::Permissions::from_mode(0o644)).unwrap();
    home.run(&["profile", "show", "desk"], false);
    fs::set_permissions(&profile, fs::Permissions::from_mode(0o600)).unwrap();
    for bad in [vec![0xff], vec![b'A'; 65_537], b"VELA PROFILE 2\n".to_vec()] {
        fs::write(&profile, &bad).unwrap();
        home.run(&["profile", "show", "desk"], false);
        home.run(&["profile", "list"], false);
        assert_eq!(fs::read(&profile).unwrap(), bad);
    }

    fs::set_permissions(&catalog, fs::Permissions::from_mode(0o755)).unwrap();
    home.run(&["profile", "save", "new", "core"], false);
    assert_eq!(mode(&catalog), 0o755);
    assert!(!catalog.join("new.profile").exists());
    fs::rename(&catalog, other.join("catalog")).unwrap();
    symlink(other.join("catalog"), &catalog).unwrap();
    home.run(&["profile", "save", "new", "core"], false);
    assert!(!other.join("catalog/new.profile").exists());
}

#[test]
fn catalog_reads_both_v1_and_v2_profiles_and_rejects_polybar_vertical_edges() {
    let home = Sandbox::new("v1v2");
    home.run(&["profile", "save", "v2-desk", "core", "abyss"], true);
    let catalog = home.state().join("profiles");
    let v2_text = fs::read_to_string(catalog.join("v2-desk.profile")).unwrap();
    assert!(v2_text.starts_with("VELA PROFILE 2\n"));
    assert!(v2_text.contains("bar_backend=auto\n"));

    let v1_path = catalog.join("legacy.profile");
    let v1_text = concat!(
        "VELA PROFILE 1\n",
        "mode=zero\n",
        "theme=silence\n",
        "wallpaper=silence\n",
        "bar_palette=silence\n",
        "bar_edge=top\n",
        "opacity=original\n",
        "motion=off\n",
        "panel_items=time\n",
        "panel_size=compact\n",
        "panel_position=upper-center\n",
    );
    fs::write(&v1_path, v1_text).unwrap();
    fs::set_permissions(&v1_path, fs::Permissions::from_mode(0o600)).unwrap();

    let list = home.run(&["profile", "list"], true);
    assert_eq!(list, "legacy\nv2-desk\n");
    let shown = home.run(&["profile", "show", "legacy"], true);
    assert!(shown.contains("VELA PROFILE 2\n"));
    assert!(shown.contains("bar_edge=top\nbar_backend=auto\n"));

    let bad_path = catalog.join("bad-edge.profile");
    fs::write(
        &bad_path,
        v2_text
            .replace("bar_edge=original", "bar_edge=left")
            .replace("bar_backend=auto", "bar_backend=polybar"),
    )
    .unwrap();
    fs::set_permissions(&bad_path, fs::Permissions::from_mode(0o600)).unwrap();
    let err = home.run(&["profile", "show", "bad-edge"], false);
    assert!(err.contains("Polybar"), "{err}");
}
