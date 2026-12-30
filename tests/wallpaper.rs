use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

struct Session(PathBuf);

impl Session {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir_all(dir.join("assets/wallpapers")).unwrap();
        let fake = dir.join("feh");
        fs::write(
            &fake,
            r#"#!/bin/sh
printf '%s\n' "$@" > "$HOME/request"
exit "${RESULT:-0}""#,
        )
        .unwrap();
        fs::set_permissions(fake, fs::Permissions::from_mode(0o700)).unwrap();
        Self(dir)
    }

    fn run(&self, args: &[&str], result: u8) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .env("RESULT", result.to_string())
            .current_dir(&self.0)
            .arg("wallpaper")
            .args(args)
            .output()
            .unwrap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn lists_bundled_art_and_sets_only_the_requested_image() {
    let session = Session::new("wallpaper");
    let decoy = session.0.join("assets/wallpapers/predator.png");
    fs::write(&decoy, "untrusted data").unwrap();
    let list = session.run(&["list"], 0);
    assert!(list.status.success(), "{list:?}");
    assert_eq!(
        list.stdout,
        b"abyss\nforest\nglacier\nlunar\nnocturne\nnova\npredator\nsilence\ntrench\n"
    );
    assert!(!session.0.join("request").exists());
    let set_forest = session.run(&["set", "forest"], 0);
    assert!(set_forest.status.success(), "{set_forest:?}");
    assert_eq!(
        fs::read_to_string(session.0.join("request")).unwrap(),
        concat!(
            "--no-fehbg\n--bg-fill\n",
            env!("CARGO_MANIFEST_DIR"),
            "/assets/wallpapers/forest.png\n"
        )
    );
    assert_eq!(set_forest.stdout, b"Wallpaper set: forest\n");
    let set = session.run(&["set", "predator"], 0);
    assert!(set.status.success(), "{set:?}");
    let request = fs::read_to_string(session.0.join("request")).unwrap();
    assert_eq!(
        request,
        concat!(
            "--no-fehbg\n--bg-fill\n",
            env!("CARGO_MANIFEST_DIR"),
            "/assets/wallpapers/predator.png\n"
        )
    );
    assert_eq!(set.stdout, b"Wallpaper set: predator\n");
    for extra in ["nova", "trench", "nocturne", "lunar"] {
        let set_extra = session.run(&["set", extra], 0);
        assert!(set_extra.status.success(), "{extra}: {set_extra:?}");
        assert_eq!(
            fs::read_to_string(session.0.join("request")).unwrap(),
            format!(
                "--no-fehbg\n--bg-fill\n{}/assets/wallpapers/{extra}.png\n",
                env!("CARGO_MANIFEST_DIR")
            )
        );
    }
    assert!(!session.0.join(".fehbg").exists());
    let failed = session.run(&["set", "silence"], 3);
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
}

#[test]
fn refuses_unsafe_and_unknown_names_before_feh() {
    let session = Session::new("unsafe-wallpaper");
    for name in ["", "../abyss", "a;id", "-h", "unknown", "/tmp/abyss"] {
        assert!(!session.run(&["set", name], 0).status.success());
    }
    assert!(!session.0.join("request").exists());
}
