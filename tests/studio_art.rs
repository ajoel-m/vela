use std::fs;
use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const DEMO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/wallpapers/abyss.png");

struct Home(PathBuf);

impl Home {
    fn new(label: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("studio-art-{label}-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let feh = path.join("feh");
        fs::write(&feh, "#!/bin/sh\n: > \"$HOME/feh-called\"\n").unwrap();
        fs::set_permissions(feh, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .env("HOME", &self.0)
            .env("VELA_STATE_DIR", self.0.join("other-state"))
            .env("PATH", &self.0)
            .env("TERM", "xterm-kitty")
            .env("COLORTERM", "truecolor")
            .args(args)
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let result = self.run(args);
        assert!(result.status.success(), "{args:?}: {result:?}");
        assert!(!self.0.join("feh-called").exists());
        String::from_utf8(result.stdout).unwrap()
    }

    fn reject(&self, args: &[&str]) {
        let result = self.run(args);
        assert!(!result.status.success(), "{args:?}: {result:?}");
        assert!(!self.0.join("feh-called").exists());
        assert!(result.stdout.is_empty());
        assert!(!result.stderr.contains(&0x1b));
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn previews_without_creation_or_terminal_escapes_when_piped() {
    let home = Home::new("preview");
    let source = home.0.join("input-\x1b[31m-not-a-command.png");
    fs::copy(DEMO, &source).unwrap();
    for input in ["abyss", source.to_str().unwrap()] {
        let preview = home.ok(&["wallpaper", "preview", input]);
        assert!(preview.contains("1920 x 1080"));
        assert!(!preview.contains('\x1b'));
        assert!(!preview.contains("not-a-command"));
    }
    assert!(!home.0.join(".vela").exists());
    assert!(!home.0.join("other-state").exists());
}

#[test]
fn imports_an_exact_private_copy_and_saves_an_independent_reference() {
    let home = Home::new("store");
    let source = home.0.join("local.png");
    fs::copy(DEMO, &source).unwrap();
    let before = fs::read(&source).unwrap();
    let out = home.ok(&["wallpaper", "import", source.to_str().unwrap()]);
    let token = out.split_whitespace().find(|part| part.starts_with("local-")).unwrap();
    let other = home.ok(&["wallpaper", "import", source.to_str().unwrap()]);
    assert!(other.contains(token));
    assert!(!home.0.join("other-state").exists());
    assert_eq!(fs::read(&source).unwrap(), before);
    let assets = home.0.join(".vela/wallpapers");
    assert_eq!(fs::metadata(&assets).unwrap().permissions().mode() & 0o777, 0o700);
    let entries: Vec<_> = fs::read_dir(assets).unwrap().map(|entry| entry.unwrap()).collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].metadata().unwrap().permissions().mode() & 0o777, 0o400);
    assert_eq!(fs::read(entries[0].path()).unwrap(), before);
    fs::remove_file(&source).unwrap();
    assert!(home.ok(&["wallpaper", "preview", token]).contains("1920 x 1080"));
    home.ok(&["profile", "save", "desk", "zero", "silence", "--wallpaper", token]);
    let show = home.ok(&["profile", "show", "desk"]);
    assert!(show.contains(&format!("theme=silence\nwallpaper={token}\nbar_palette=silence\n")));
    assert!(!home.0.join("other-state/vela.state").exists());

    fs::set_permissions(entries[0].path(), fs::Permissions::from_mode(0o600)).unwrap();
    fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/wallpapers/silence.png"), entries[0].path()).unwrap();
    fs::set_permissions(entries[0].path(), fs::Permissions::from_mode(0o400)).unwrap();
    home.reject(&["wallpaper", "preview", token]);
}

#[test]
fn refuses_corrupt_oversized_linked_or_non_image_inputs() {
    let home = Home::new("invalid");
    let good = home.0.join("good.png");
    fs::copy(DEMO, &good).unwrap();
    let short = home.0.join("short.png");
    fs::write(&short, &fs::read(DEMO).unwrap()[..1000]).unwrap();
    let link = home.0.join("link.png");
    symlink(&good, &link).unwrap();
    let linked = home.0.join("hard-linked.png");
    fs::hard_link(&good, &linked).unwrap();
    let oversized = home.0.join("large.png");
    fs::File::create(&oversized).unwrap().set_len(17 * 1024 * 1024).unwrap();
    let text = home.0.join("payload.jpg");
    fs::write(&text, "not an image").unwrap();
    let trailing = home.0.join("trailing.png");
    let mut bytes = fs::read(DEMO).unwrap();
    let end = bytes[bytes.len() - 12..].to_vec();
    bytes.extend_from_slice(&end);
    fs::write(&trailing, bytes).unwrap();
    let alias = home.0.join("alias");
    symlink(&home.0, &alias).unwrap();
    for path in [
        &short, &link, &linked, &oversized, &text, &trailing, &home.0, &alias.join("good.png"),
    ] {
        home.reject(&["wallpaper", "import", path.to_str().unwrap()]);
    }
    for input in ["file:///tmp/photo.png", "https://example.invalid/photo.png", "../photo.png", "local-foo-../../photo.png"] {
        home.reject(&["wallpaper", "preview", input]);
    }
    assert!(!home.0.join(".vela").exists());
    assert!(!home.0.join("other-state").exists());
}

#[test]
fn accepts_static_jpeg_but_not_truncated_or_animated_images() {
    let home = Home::new("formats");
    let generated = Command::new("/usr/bin/python3")
        .args(["-I", "-B", "-c", concat!(
            "from PIL import Image\n",
            "a = Image.new('RGB', (20, 12), 'red')\n",
            "b = Image.new('RGB', (20, 12), 'blue')\n",
            "a.save('still.jpg')\n",
            "a.save('animated.png', save_all=True, append_images=[b])\n",
        )])
        .env_clear()
        .current_dir(&home.0)
        .output()
        .unwrap();
    assert!(generated.status.success(), "{generated:?}");
    let still = home.0.join("still.jpg");
    let animated = home.0.join("animated.png");
    let truncated = home.0.join("truncated.jpg");
    let early_end = home.0.join("early-end.jpg");
    let concatenated = home.0.join("concatenated.jpg");
    let bytes = fs::read(&still).unwrap();
    fs::write(&truncated, &bytes[..bytes.len() - 5]).unwrap();
    let mut forged = bytes[..bytes.len() - 8].to_vec();
    forged.extend_from_slice(&[0xff, 0xd9]);
    fs::write(&early_end, forged).unwrap();
    fs::write(&concatenated, [&bytes[..], &bytes[..]].concat()).unwrap();
    assert!(home.ok(&["wallpaper", "preview", still.to_str().unwrap()]).contains("20 x 12"));
    home.reject(&["wallpaper", "import", animated.to_str().unwrap()]);
    home.reject(&["wallpaper", "import", truncated.to_str().unwrap()]);
    home.reject(&["wallpaper", "import", early_end.to_str().unwrap()]);
    home.reject(&["wallpaper", "import", concatenated.to_str().unwrap()]);
    assert!(!home.0.join(".vela").exists());
    assert!(home.ok(&["wallpaper", "import", still.to_str().unwrap()]).contains("-jpg"));
}
