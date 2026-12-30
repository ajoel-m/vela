use super::recipe::Item;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Reading {
    Percent(u16),
    Link,
    Down,
    Mute,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MediaStatus {
    Playing,
    Paused,
    Stopped,
    Unavailable,
}

impl MediaStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Playing => "Playing",
            Self::Paused => "Paused",
            Self::Stopped => "Stopped",
            Self::Unavailable => "Unavailable",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MediaReading {
    pub(crate) status: MediaStatus,
    pub(crate) track: String,
}

pub(crate) const MAX_MEDIA_CHARS: usize = 36;

pub(crate) fn sample_media() -> MediaReading {
    sample_media_with(probe)
}

pub(crate) fn sample_media_with(run: impl Fn(&[&str]) -> Option<String>) -> MediaReading {
    let status_out = run(&["playerctl", "status"]);
    let status = status_out
        .as_deref()
        .map(parse_media_status)
        .unwrap_or(MediaStatus::Unavailable);
    let meta_out = if matches!(status, MediaStatus::Playing | MediaStatus::Paused) {
        run(&["playerctl", "metadata", "--format", "{{artist}}\t{{title}}"])
    } else {
        None
    };
    parse_media_output(status_out.as_deref(), meta_out.as_deref())
}

pub(crate) fn parse_media_status(raw: &str) -> MediaStatus {
    match raw.trim() {
        "Playing" => MediaStatus::Playing,
        "Paused" => MediaStatus::Paused,
        "Stopped" => MediaStatus::Stopped,
        _ => MediaStatus::Unavailable,
    }
}

fn clean_media_fragment(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    let mut pending_space = false;

    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // Strip ANSI CSI sequences (ESC [ ... final byte 0x40..=0x7E).
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        if matches!(c, '\n' | '\r' | '\t' | ' ') {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if c.is_control() {
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(c);
    }
    out
}

pub(crate) fn sanitize_media_label(raw: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return "--".into();
    }
    let combined = match raw.split_once('\t') {
        Some((artist, title)) => {
            let artist = clean_media_fragment(artist);
            let title = clean_media_fragment(title);
            match (artist.is_empty(), title.is_empty()) {
                (false, false) => format!("{artist} - {title}"),
                (true, false) => title,
                (false, true) => artist,
                (true, true) => String::new(),
            }
        }
        None => clean_media_fragment(raw),
    };
    if combined.is_empty() {
        return "--".into();
    }
    if combined.chars().count() <= max_chars {
        return combined;
    }
    if max_chars <= 3 {
        return combined.chars().take(max_chars).collect();
    }
    let mut truncated: String = combined.chars().take(max_chars - 3).collect();
    while truncated.ends_with(' ') {
        truncated.pop();
    }
    truncated.push_str("...");
    truncated
}

pub(crate) fn parse_media_output(status_out: Option<&str>, meta_out: Option<&str>) -> MediaReading {
    let status = status_out
        .map(parse_media_status)
        .unwrap_or(MediaStatus::Unavailable);
    let track = if matches!(status, MediaStatus::Playing | MediaStatus::Paused) {
        meta_out
            .map(|raw| sanitize_media_label(raw, MAX_MEDIA_CHARS))
            .unwrap_or_else(|| "--".into())
    } else {
        "--".into()
    };
    MediaReading { status, track }
}

pub(crate) fn sample(item: Item) -> Option<Reading> {
    match item {
        Item::Battery => battery(Path::new("/sys/class/power_supply")),
        Item::Brightness => brightness(Path::new("/sys/class/backlight")),
        Item::Wifi => wifi(&probe(&[
            "nmcli", "-c", "no", "-t", "-f", "TYPE,STATE", "device", "status",
        ])?),
        Item::Volume => {
            let output = probe(&["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"])?;
            volume(&output)
        }
        _ => None,
    }
}

fn bounded_text(reader: impl Read, limit: u64) -> Option<String> {
    let mut output = String::new();
    reader.take(limit + 1).read_to_string(&mut output).ok()?;
    (output.len() as u64 <= limit).then_some(output)
}

fn sysfs(path: &Path) -> Option<String> {
    bounded_text(File::open(path).ok()?, 32)
}

fn number(path: &Path) -> Option<u32> {
    let value = sysfs(path)?;
    let value = value.strip_suffix('\n').unwrap_or(&value);
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn battery(root: &Path) -> Option<Reading> {
    ["BAT0", "BAT1"].into_iter().find_map(|name| {
        let value = number(&root.join(name).join("capacity"))?;
        (value <= 100).then_some(Reading::Percent(value as u16))
    })
}

fn brightness(root: &Path) -> Option<Reading> {
    let mut devices = Vec::new();
    for entry in fs::read_dir(root).ok()?.take(32).flatten() {
        let path = entry.path();
        let priority = match sysfs(&path.join("type")).as_deref() {
            Some("raw\n") => 0,
            Some("platform\n") => 1,
            _ => 2,
        };
        devices.push((priority, path));
    }
    devices.sort_unstable();
    devices.into_iter().find_map(|(_, path)| {
        let max = u64::from(number(&path.join("max_brightness"))?);
        let level = u64::from(number(&path.join("brightness"))?);
        if max == 0 || level > max {
            return None;
        }
        Some(Reading::Percent(((level * 100 + max / 2) / max) as u16))
    })
}

fn probe(args: &[&str]) -> Option<String> {
    // The same GNU supervisor used by the temporary panel also reaps slow probes.
    let mut child = Command::new("timeout")
        .args(["--kill-after=0.2s", "0.5s"])
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let output = child
        .stdout
        .take()
        .and_then(|pipe| bounded_text(pipe, 4096));
    if !child.wait().ok()?.success() {
        return None;
    }
    output
}

fn wifi(output: &str) -> Option<Reading> {
    let (mut linked, mut disconnected) = (false, false);
    for line in output.lines() {
        let (kind, state) = line.split_once(':')?;
        if kind.is_empty()
            || !kind.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || state.is_empty()
            || !state.bytes().all(|b| b.is_ascii_alphanumeric() || b" -()".contains(&b))
        {
            return None;
        }
        if kind == "wifi" {
            linked |= matches!(state, "connected" | "connected (externally)");
            disconnected |= matches!(state, "disconnected" | "unavailable");
        }
    }
    if linked {
        Some(Reading::Link)
    } else {
        disconnected.then_some(Reading::Down)
    }
}

fn volume(output: &str) -> Option<Reading> {
    let line = output
        .strip_suffix('\n')
        .unwrap_or(output)
        .strip_prefix("Volume: ")?;
    let (number, muted) = line
        .strip_suffix(" [MUTED]")
        .map_or((line, false), |value| (value, true));
    if !number.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.') {
        return None;
    }
    let ratio: f64 = number.parse().ok()?;
    if !(0.0..=9.99).contains(&ratio) {
        return None;
    }
    Some(if muted {
        Reading::Mute
    } else {
        Reading::Percent((ratio * 100.0).round() as u16)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{
        panel::{Layout, Panel},
        recipe::{Mode, Motion, Position, Recipe, Theme},
    };
    use std::os::unix::fs::DirBuilderExt;

    #[test]
    fn audio_uses_a_percentage_ratio_and_an_explicit_mute_marker() {
        assert_eq!(volume("Volume: 0.42\n"), Some(Reading::Percent(42)));
        assert_eq!(volume("Volume: 1.36\n"), Some(Reading::Percent(136)));
        assert_eq!(volume("Volume: 0.00\n"), Some(Reading::Percent(0)));
        assert_eq!(volume("Volume: 0.42 [MUTED]\n"), Some(Reading::Mute));
        for bad in [
            "Volume: NaN",
            "Volume: -0.1",
            "Volume: 1e0",
            "Volume: 10.0",
            "Volume: 0.41\nexec = bad",
            "0.41",
            "Volume: 0.41 [MUTED] extra",
        ] {
            assert_eq!(volume(bad), None, "{bad}");
        }
    }

    #[test]
    fn wifi_reports_wifi_link_only_not_other_connected_devices_or_unmanaged_devices() {
        assert_eq!(
            wifi("ethernet:connected\nloopback:connected (externally)\nwifi:disconnected\n"),
            Some(Reading::Down)
        );
        assert_eq!(wifi("wifi:disconnected\nwifi:connected\n"), Some(Reading::Link));
        assert_eq!(wifi("wifi:connected (externally)\n"), Some(Reading::Link));
        for bad in [
            "ethernet:connected\n",
            "wifi:unmanaged\n",
            "wifi:enabled\n",
            "wifi:connected:private-ssid\n",
            "wifi:connected\ninjected = value\n",
        ] {
            assert_eq!(wifi(bad), None, "{bad}");
        }
        assert!(bounded_text(&[b'a'; 4097][..], 4096).is_none());
        assert!(bounded_text(&[0xff][..], 32).is_none());
    }

    #[test]
    fn synthetic_sysfs_handles_missing_bad_and_valid_devices() {
        let root = std::path::PathBuf::from(format!("/tmp/vela-indicators-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        struct Remove(std::path::PathBuf);
        impl Drop for Remove {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _fixture = Remove(root.clone());
        assert_eq!(brightness(&root), None);
        assert_eq!(battery(&root), None);
        for (device, files) in [
            ("a_firmware", [("type", "firmware\n"), ("max_brightness", "1\n"), ("brightness", "0\n")]),
            ("z_native", [("type", "raw\n"), ("max_brightness", "200\n"), ("brightness", "113\n")]),
        ] {
            fs::create_dir(root.join(device)).unwrap();
            for (name, value) in files { fs::write(root.join(device).join(name), value).unwrap(); }
        }
        assert_eq!(brightness(&root), Some(Reading::Percent(57)));
        fs::write(root.join("z_native/brightness"), "201\n").unwrap();
        assert_eq!(brightness(&root), Some(Reading::Percent(0)));
        fs::write(root.join("a_firmware/max_brightness"), "0\n").unwrap();
        assert_eq!(brightness(&root), None);
        fs::create_dir(root.join("BAT0")).unwrap();
        fs::write(root.join("BAT0/capacity"), "100\nexec = bad").unwrap();
        assert_eq!(battery(&root), None);
        fs::write(root.join("BAT0/capacity"), "86\n").unwrap();
        assert_eq!(battery(&root), Some(Reading::Percent(86)));
    }

    #[test]
    fn daily_panel_and_largest_dated_variant_fit_a_1024_pixel_screen() {
        for mode in [Mode::Zero, Mode::Core, Mode::Pulse] {
            let recipe = Recipe::daily(mode, Some(Theme::Silence));
            assert_eq!(recipe.bar_palette, Theme::Silence);
            assert_eq!(recipe.motion == Motion::On, mode == Mode::Pulse);
            assert_eq!(Recipe::decode(&recipe.encode()).unwrap(), recipe);
            let layout = Layout::measure(&recipe).unwrap();
            assert!(layout.width + 24 < 1024);
            let ini = Panel::new(&recipe).unwrap().unwrap().render(|_| None);
            assert!(ini.contains("modules-center = time battery cpu ram brightness wifi volume\n"));
        }
        let mut recipe = Recipe::daily(Mode::Pulse, None);
        recipe.panel_size = crate::studio::recipe::Size::Large;
        recipe.panel_items = "time,date,battery,cpu,ram,brightness,wifi,volume".parse().unwrap();
        recipe.panel_position = Position::LowerRight;
        let layout = Layout::measure(&recipe).unwrap();
        assert!(layout.width >= 71 * 11 + 2 * 8 + 8 * 8 + 4);
        assert!(layout.width + 24 < 1024);
        let ini = Panel::new(&recipe).unwrap().unwrap().render(|item| match item {
            Item::Wifi => Some(Reading::Down),
            _ => Some(Reading::Percent(100)),
        });
        assert!(ini.contains(&format!("width = {}\n", layout.width)));
        assert!(ini.contains(&format!("offset-x = 100%:-{}\n", layout.width + 12)));
        assert!(ini.contains("offset-y = 100%:-"));
        assert!(ini.contains("label = Down") && ini.contains("date = %Y-%m-%d"));
    }

    #[test]
    fn media_parser_handles_playing_paused_stopped_missing_and_control_chars() {
        assert_eq!(parse_media_status("Playing\n"), MediaStatus::Playing);
        assert_eq!(parse_media_status("Paused\n"), MediaStatus::Paused);
        assert_eq!(parse_media_status("Stopped\n"), MediaStatus::Stopped);
        assert_eq!(parse_media_status("Unknown\n"), MediaStatus::Unavailable);
        assert_eq!(parse_media_status(""), MediaStatus::Unavailable);

        let playing = parse_media_output(
            Some("Playing\n"),
            Some("Boards of Canada\tRoygbiv\n"),
        );
        assert_eq!(playing.status, MediaStatus::Playing);
        assert_eq!(playing.track, "Boards of Canada - Roygbiv");

        let paused = parse_media_output(
            Some("Paused\n"),
            Some("\tNightcall\n"),
        );
        assert_eq!(paused.status, MediaStatus::Paused);
        assert_eq!(paused.track, "Nightcall");

        let stopped = parse_media_output(Some("Stopped\n"), Some("Old Artist\tOld Track\n"));
        assert_eq!(stopped.status, MediaStatus::Stopped);
        assert_eq!(stopped.track, "--");

        let missing = parse_media_output(None, None);
        assert_eq!(missing.status, MediaStatus::Unavailable);
        assert_eq!(missing.track, "--");

        // Control chars, ANSI escapes, and excessive length must be stripped/truncated safely.
        let dirty = "Artist\x00\x07\x1b[31m\n\tTitle\x1f with a very long track name that exceeds thirty six chars";
        let sanitized = sanitize_media_label(dirty, 36);
        assert!(!sanitized.chars().any(char::is_control), "{sanitized:?}");
        assert!(sanitized.chars().count() <= 36, "{sanitized:?}");
        assert!(sanitized.ends_with("..."), "{sanitized:?}");

        // Multibyte UTF-8 truncation must never panic.
        let utf8 = "音楽テスト\t日本語のとても長い曲名タイトルがここに続きます終わり";
        let trunc = sanitize_media_label(utf8, 16);
        assert!(!trunc.chars().any(char::is_control));
        assert!(trunc.chars().count() <= 16, "{trunc:?}");
        assert!(trunc.ends_with("..."), "{trunc:?}");

        assert_eq!(sanitize_media_label("\x00\x07\n\r\t   ", 36), "--");
    }

    #[test]
    fn sample_media_returns_unavailable_gracefully_when_binary_missing() {
        // Test helper with explicit missing command path behavior via parse fallback
        let reading = sample_media_with(|_| None);
        assert_eq!(reading.status, MediaStatus::Unavailable);
        assert_eq!(reading.track, "--");

        let reading = sample_media_with(|args| match args {
            ["playerctl", "status"] => Some("Playing\n".into()),
            ["playerctl", "metadata", "--format", "{{artist}}\t{{title}}"] => {
                Some("Daft Punk\tVeridis Quo\n".into())
            }
            _ => None,
        });
        assert_eq!(reading.status, MediaStatus::Playing);
        assert_eq!(reading.track, "Daft Punk - Veridis Quo");
    }
}
