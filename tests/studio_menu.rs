use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Home(PathBuf);

impl Home {
    fn new(label: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("studio-menu-{label}-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        for command in ["bspc", "feh", "polybar", "timeout"] {
            let file = root.join(command);
            fs::write(&file, "#!/bin/sh\n: > \"$HOME/unexpected-call\"\nexit 1\n").unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self(root)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vela"));
        cmd.env_clear()
            .env("HOME", &self.0)
            .env("PATH", &self.0)
            .env("TERM", "dumb")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn run(&self, args: &[&str], input: &[u8]) -> Output {
        let mut child = self.command(args).spawn().unwrap();
        if !input.is_empty() {
            child.stdin.take().unwrap().write_all(input).unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert!(!self.0.join("unexpected-call").exists());
        output
    }

    fn menu(&self, input: &str) -> String {
        let result = self.run(&["menu"], input.as_bytes());
        assert!(result.status.success(), "{result:?}");
        let stdout = String::from_utf8(result.stdout).unwrap();
        assert!(!stdout.contains('\x1b'));
        stdout
    }

    fn image(&self) -> PathBuf {
        let path = self.0.join("my photo.png");
        fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/wallpapers/abyss.png"), &path).unwrap();
        path
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn menu_previews_and_saves_wallpaper_and_ordered_widgets_without_applying() {
    let home = Home::new("draft");
    let image = home.image();
    let transcript = home.menu(&format!(
        "2\n3\n2\n3\n8\n4\n10\n{}\n1\n5\n3\n5\n7\n3\n1\n8\n1\n9\n6\n12\n6\n\n7\nwork\n9\n6\n",
        image.display()
    ));
    assert!(transcript.contains("1920 x 1080"), "{transcript}");
    assert!(transcript.contains("Previous values: desktop Abyss"), "{transcript}");
    assert!(transcript.contains("Saved without applying"), "{transcript}");
    let store = home.0.join(".vela");
    let record = fs::read_to_string(store.join("profiles/work.profile")).unwrap();
    assert!(record.contains("mode=core\ntheme=silence\nwallpaper=local-"));
    assert!(record.contains("bar_palette=abyss"));
    assert!(record.contains("panel_items=time,cpu,battery\npanel_size=compact\npanel_position=lower-right"));
    assert_eq!(fs::read_dir(store.join("wallpapers")).unwrap().count(), 1);
    assert!(!store.join("vela.state").exists());
    assert!(!home.0.join(".config").exists());
}

#[test]
fn menu_essentials_supports_customizing_and_reordering_new_indicators() {
    let home = Home::new("indicators");
    let transcript = home.menu(concat!(
        "2\n5\n11\n4\n1\n1\n5\n", // Essentials, remove and re-add brightness.
        "7\n5\n1\n",              // Move Wi-Fi one position earlier.
        "12\n7\neveryday\n9\n6\n",
    ));
    let record = fs::read_to_string(home.0.join(".vela/profiles/everyday.profile")).unwrap();
    assert!(record.contains("panel_items=time,battery,cpu,wifi,ram,volume,brightness\n"));
    assert!(transcript.contains("Wi-Fi") && transcript.contains("Brightness") && transcript.contains("Volume"));
    assert!(!home.0.join(".vela/vela.state").exists());
}

#[test]
fn invalid_input_and_dropped_import_do_not_write_or_confirm_actions() {
    let home = Home::new("cancel");
    let image = home.image();
    let huge = "x".repeat(4500);
    let transcript = home.menu(&format!(
        "{huge}\n2\n4\n10\n{}\n1\n1\napp\x1bly\n9\n1\n9\n2\n5\nrestore",
        image.display(),
    ));
    assert!(transcript.contains("1920 x 1080"), "{transcript}");
    assert!(transcript.contains("Discard changes"), "{transcript}");
    assert!(!home.0.join(".vela").exists());
    assert!(!home.0.join(".config").exists());
}

#[test]
fn noninteractive_bare_invocation_keeps_the_legacy_usage_error() {
    let home = Home::new("bare");
    let output = home.run(&[], b"2\n1\napply\n");
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Usage:"));
    let empty = home.menu("");
    assert!(empty.contains("Desktop profiles"), "{empty}");
    assert!(!home.0.join(".vela").exists());
}

#[test]
fn duplicate_save_cannot_publish_a_pending_asset_and_copy_is_explicit() {
    let home = Home::new("copy");
    let saved = home.run(&["profile", "save", "work", "zero"], b"");
    assert!(saved.status.success(), "{saved:?}");
    let profile = home.0.join(".vela/profiles/work.profile");
    let original = fs::read(&profile).unwrap();
    let image = home.image();
    let text = home.menu(&format!(
        "2\n4\n6\n{}\n1\n7\nwork\n9\n2\n6\n",
        image.display(),
    ));
    assert!(text.contains("profile already exists: work"), "{text}");
    assert!(!home.0.join(".vela/wallpapers").exists());
    assert_eq!(fs::read(&profile).unwrap(), original);

    let copied = home.menu("4\n1\n8\ncopy\n9\n2\n6\n");
    assert!(copied.contains("Saved without applying: copy"), "{copied}");
    assert_eq!(fs::read(home.0.join(".vela/profiles/copy.profile")).unwrap(), original);
    assert!(!home.0.join(".vela/vela.state").exists());
}

#[test]
fn reopened_catalog_entries_do_not_replace_a_reviewed_stale_draft() {
    let home = Home::new("stale");
    let saved = home.run(&["profile", "save", "work", "core"], b"");
    assert!(saved.status.success(), "{saved:?}");
    let mut child = home.command(&["menu"]).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    input.write_all(b"4\n1\n").unwrap();
    loop {
        let mut line = String::new();
        assert!(output.read_line(&mut line).unwrap() != 0, "menu closed unexpectedly");
        if line.contains("Profile / work") {
            break;
        }
    }
    let path = home.0.join(".vela/profiles/work.profile");
    let edited = fs::read_to_string(&path).unwrap().replace("theme=abyss", "theme=predator");
    fs::write(&path, &edited).unwrap();
    input.write_all(b"7\n9\n0\n6\n").unwrap();
    drop(input);
    let mut rest = String::new();
    output.read_to_string(&mut rest).unwrap();
    assert!(child.wait().unwrap().success(), "{rest}");
    assert!(rest.contains("saved profile changed"), "{rest}");
    assert_eq!(fs::read_to_string(path).unwrap(), edited);
    assert!(!home.0.join(".vela/vela.state").exists());
    assert!(!home.0.join("unexpected-call").exists());
}

#[test]
fn explicit_confirmations_use_native_apply_and_legacy_restore_without_writes_on_error() {
    let home = Home::new("confirm");
    let output = home.menu("2\n2\n\n1\napply\n\n9\n5\nrestore\n\n6\n");
    assert!(output.contains("Readiness check"), "{output}");
    assert!(output.contains("Applying recipe"), "{output}");
    assert!(output.contains("Restoring desktop"), "{output}");
    assert!(output.contains(".vela"), "{output}");
    assert!(!home.0.join(".vela").exists());
    assert!(!home.0.join(".config").exists());
}
