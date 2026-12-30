use super::{full::Plan, home, Home};
use crate::studio::recipe::Opacity;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::os::unix::fs::MetadataExt;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
extern "C" {
    fn setsid() -> i32;
}

const CONFIG: &str = ".config/picom/picom.conf";
const RELOAD_CMD_TIMEOUT: Duration = Duration::from_secs(3);
const STOP_POLL_ATTEMPTS: usize = 20;
const STOP_POLL_INTERVAL: Duration = Duration::from_millis(50);
const START_POLL_ATTEMPTS: usize = 10;
const START_POLL_INTERVAL: Duration = Duration::from_millis(100);
pub(super) const BACKUP: &str = ".vela/picom.backup";
pub(super) const HEADER: &str = "VELA PICOM 1\n";
const SYNTAX: &str = "unsupported or duplicate Picom setting; no changes made";
const RULE: &str = "90:class_g != 'Rofi'";
const LEGACY_V12_OPAQUE_PROTECTED_RULES: [&str; 14] = [
    "100:class_g = 'firefox'",
    "100:class_g = 'firefox-esr'",
    "100:class_g = 'Firefox'",
    "100:class_g = 'Navigator'",
    "100:class_g = 'Chromium'",
    "100:class_g = 'Google-chrome'",
    "100:class_g = 'Brave-browser'",
    "100:class_g = 'mpv'",
    "100:class_g = 'vlc'",
    "100:class_g = 'eww'",
    "100:class_g = 'Eww'",
    "100:class_g = 'Rofi'",
    "100:window_type = 'dock'",
    "100:window_type = 'desktop'",
];
const PROTECTED_OPACITY_RULES: [&str; 8] = [
    "100:class_g = 'Rofi'",
    "100:class_g = 'rofi'",
    "100:class_g = 'eww'",
    "100:class_g = 'Eww'",
    "100:class_g = 'mpv'",
    "100:class_g = 'vlc'",
    "100:window_type = 'dock'",
    "100:window_type = 'desktop'",
];
const FOCUSED_RULE_85: &str = "85:focused && class_g != 'Rofi' && class_g != 'rofi' && class_g != 'eww' && class_g != 'Eww' && class_g != 'mpv' && class_g != 'vlc' && window_type != 'dock' && window_type != 'desktop'";
const FOCUSED_RULE_90: &str = "90:focused && class_g != 'Rofi' && class_g != 'rofi' && class_g != 'eww' && class_g != 'Eww' && class_g != 'mpv' && class_g != 'vlc' && window_type != 'dock' && window_type != 'desktop'";
const FOCUSED_RULE_80: &str = "80:focused && class_g != 'Rofi' && class_g != 'rofi' && class_g != 'eww' && class_g != 'Eww' && class_g != 'mpv' && class_g != 'vlc' && window_type != 'dock' && window_type != 'desktop'";
const REQUIRED_FOCUS_EXCLUDE: [&str; 9] = [
    "class_g = 'Cairo-clock'",
    "class_g = 'Rofi'",
    "class_g = 'rofi'",
    "class_g = 'eww'",
    "class_g = 'Eww'",
    "class_g = 'mpv'",
    "class_g = 'vlc'",
    "window_type = 'dock'",
    "window_type = 'desktop'",
];
const REQUIRED_ROUNDED_CORNERS_EXCLUDE: [&str; 7] = [
    "window_type = 'dock'",
    "window_type = 'desktop'",
    "class_g = 'eww'",
    "class_g = 'Eww'",
    "class_g = 'rofi'",
    "class_g = 'Rofi'",
    "class_g = 'Polybar'",
];
const KEYS: [&str; 7] = [
    "shadow", "fading", "corner-radius", "active-opacity", "inactive-opacity",
    "frame-opacity", "opacity-rule",
];
const MAX_DEPTH: usize = 16;
const TIMING: [(&str, &str); 3] = [
    ("fade-delta", "5"),
    ("fade-in-step", "0.16"),
    ("fade-out-step", "0.16"),
];
const LEGACY_TIMING: [(&str, &str); 3] = [
    ("fade-delta", "10"),
    ("fade-in-step", "0.08"),
    ("fade-out-step", "0.08"),
];
const PULSE_ANIMATIONS_LINES: [&str; 19] = [
    "(",
    "  {",
    "    triggers = [ \"open\", \"show\" ];",
    "    preset = \"appear\";",
    "    scale = 0.94;",
    "    duration = 0.18;",
    "  },",
    "  {",
    "    triggers = [ \"close\", \"hide\" ];",
    "    preset = \"disappear\";",
    "    scale = 0.94;",
    "    duration = 0.15;",
    "  },",
    "  {",
    "    triggers = [ \"geometry\" ];",
    "    preset = \"geometry-change\";",
    "    duration = 0.18;",
    "  }",
    ")",
];
const LEGACY_V12_ANIMATIONS_LINES: [&str; 19] = [
    "(",
    "  {",
    "    triggers = [ \"open\", \"show\" ];",
    "    preset = \"appear\";",
    "    scale = 0.92;",
    "    duration = 0.18;",
    "  },",
    "  {",
    "    triggers = [ \"close\", \"hide\" ];",
    "    preset = \"disappear\";",
    "    scale = 0.92;",
    "    duration = 0.16;",
    "  },",
    "  {",
    "    triggers = [ \"geometry\" ];",
    "    preset = \"geometry-change\";",
    "    duration = 0.2;",
    "  }",
    ")",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Effect {
    // Byte-exact original user configuration (used for restore and initial baseline check).
    Original,
    // Modern VELA profiles with focus-follow transparency (0.90 focused / 0.70 unfocused
    // by default) and full opacity/focus protection for menus, docks, and media players.
    Core,
    Zero,
    PulseStatic,
    PulseMotion,
    // Legacy variants kept strictly for drift-check compatibility during in-place
    // upgrades and byte-exact restores from earlier releases.
    LegacyV12Focus85Zero,
    LegacyV12Focus85Core,
    LegacyV12Focus85PulseStatic,
    LegacyV12Focus85PulseMotion,
    LegacyV12FocusZero,
    LegacyV12FocusCore,
    LegacyV12FocusPulseMotion,
    LegacyV12OpaqueCore,
    LegacyV12OpaquePulseStatic,
    LegacyV12OpaquePulseMotion,
    LegacyZero,
    LegacyPulseStatic,
    LegacyPulseMotion,
    LegacyTimedMotion,
    LegacyV12Motion,
    LegacyV12TunedMotion,
}

impl Effect {
    fn uses_v12_modern_base(self) -> bool {
        matches!(
            self,
            Self::Core
                | Self::Zero
                | Self::PulseStatic
                | Self::PulseMotion
                | Self::LegacyV12Focus85Zero
                | Self::LegacyV12Focus85Core
                | Self::LegacyV12Focus85PulseStatic
                | Self::LegacyV12Focus85PulseMotion
                | Self::LegacyV12FocusZero
                | Self::LegacyV12FocusCore
                | Self::LegacyV12FocusPulseMotion
                | Self::LegacyV12OpaqueCore
                | Self::LegacyV12OpaquePulseStatic
                | Self::LegacyV12OpaquePulseMotion
        )
    }

    fn uses_focus_transparency(self) -> bool {
        matches!(
            self,
            Self::Core
                | Self::Zero
                | Self::PulseStatic
                | Self::PulseMotion
                | Self::LegacyV12Focus85Zero
                | Self::LegacyV12Focus85Core
                | Self::LegacyV12Focus85PulseStatic
                | Self::LegacyV12Focus85PulseMotion
                | Self::LegacyV12FocusCore
                | Self::LegacyV12FocusPulseMotion
        )
    }

    fn uses_legacy_focus85_opacity(self) -> bool {
        matches!(
            self,
            Self::LegacyV12Focus85Zero
                | Self::LegacyV12Focus85Core
                | Self::LegacyV12Focus85PulseStatic
                | Self::LegacyV12Focus85PulseMotion
                | Self::LegacyV12FocusCore
                | Self::LegacyV12FocusPulseMotion
        )
    }

    fn is_legacy_v12_opaque(self) -> bool {
        matches!(
            self,
            Self::LegacyV12OpaqueCore
                | Self::LegacyV12OpaquePulseStatic
                | Self::LegacyV12OpaquePulseMotion
        )
    }

    fn timing_values(self) -> Option<&'static [(&'static str, &'static str); 3]> {
        match self {
            Self::PulseMotion | Self::LegacyV12Focus85PulseMotion => Some(&TIMING),
            Self::LegacyV12FocusPulseMotion
            | Self::LegacyV12OpaquePulseMotion
            | Self::LegacyTimedMotion
            | Self::LegacyV12Motion
            | Self::LegacyV12TunedMotion => Some(&LEGACY_TIMING),
            _ => None,
        }
    }

    fn uses_timing(self) -> bool {
        self.timing_values().is_some()
    }

    fn upgrade_for_clear(self) -> Self {
        match self {
            Self::Original => Self::Original,
            Self::Core
            | Self::LegacyV12Focus85Core
            | Self::LegacyV12FocusCore
            | Self::LegacyV12OpaqueCore => Self::Core,
            Self::Zero
            | Self::LegacyV12Focus85Zero
            | Self::LegacyV12FocusZero
            | Self::LegacyZero => Self::Zero,
            Self::PulseStatic
            | Self::LegacyV12Focus85PulseStatic
            | Self::LegacyV12OpaquePulseStatic
            | Self::LegacyPulseStatic => Self::PulseStatic,
            Self::PulseMotion
            | Self::LegacyV12Focus85PulseMotion
            | Self::LegacyV12FocusPulseMotion
            | Self::LegacyV12OpaquePulseMotion
            | Self::LegacyPulseMotion
            | Self::LegacyTimedMotion
            | Self::LegacyV12Motion
            | Self::LegacyV12TunedMotion => Self::PulseMotion,
        }
    }
}

enum EditKind<'a> {
    Static {
        zero: &'a str,
        core: &'a str,
        pulse_static: &'a str,
        pulse_motion: &'a str,
        legacy_focus_core: &'a str,
        legacy_opaque_core: &'a str,
        legacy_opaque_pulse_static: &'a str,
        legacy_opaque_pulse_motion: &'a str,
        legacy_pulse_static: &'a str,
        legacy_pulse_motion: &'a str,
    },
    InactiveOpacity,
    InactiveOpacityOverride,
    OpacityRule,
    RoundedCornersExclude(Vec<&'a str>),
    FocusExclude(Vec<&'a str>),
    Timing(usize),
    Animations,
}

struct Edit<'a> {
    tail: usize,
    old: &'a str,
    kind: EditKind<'a>,
}

// Parse a narrow libconfig subset including Picom v12.5 top-level lists.
// Only top-level managed keys, timing keys, and animations yield edits; every
// other byte, including whitespace and comments inside lists and nested groups,
// is copied verbatim.
struct Parser<'a> {
    rest: &'a str,
    edits: Vec<Edit<'a>>,
    timing_found: [bool; 3],
    animations_found: bool,
    inactive_opacity_override_found: bool,
    rounded_corners_exclude_found: bool,
    focus_exclude_found: bool,
    unsupported_timing: bool,
}

impl<'a> Parser<'a> {
    fn skip(&mut self) {
        loop {
            self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
            if !self.rest.starts_with('#') && !self.rest.starts_with("//") {
                break;
            }
            self.rest = self.rest.split_once('\n').map_or("", |(_, tail)| tail);
        }
    }

    fn take(&mut self, c: char) -> bool {
        self.skip();
        if let Some(tail) = self.rest.strip_prefix(c) {
            self.rest = tail;
            true
        } else {
            false
        }
    }

    fn word(&mut self) -> Result<&'a str, String> {
        let tail = self.rest.trim_start_matches(|c: char| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
        });
        let value = &self.rest[..self.rest.len() - tail.len()];
        if value.is_empty() {
            return Err(SYNTAX.into());
        }
        self.rest = tail;
        Ok(value)
    }

    fn quoted(&mut self) -> Result<&'a str, String> {
        if !self.take('"') {
            return Err(SYNTAX.into());
        }
        let (value, tail) = self.rest.split_once('"').ok_or(SYNTAX)?;
        if value.contains(['\\', '\r', '\n']) {
            return Err(SYNTAX.into());
        }
        self.rest = tail;
        Ok(value)
    }

    fn list_quoted(&mut self) -> Result<(), String> {
        if !self.take('"') {
            return Err(SYNTAX.into());
        }
        let bytes = self.rest.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'"' => {
                    self.rest = &self.rest[i + 1..];
                    return Ok(());
                }
                b'\\' => {
                    if i + 1 >= bytes.len()
                        || !bytes[i + 1].is_ascii()
                        || matches!(bytes[i + 1], b'\r' | b'\n')
                    {
                        return Err(SYNTAX.into());
                    }
                    i += 2;
                }
                b'\r' | b'\n' => return Err(SYNTAX.into()),
                _ => i += 1,
            }
        }
        Err(SYNTAX.into())
    }

    fn list_scalar(&mut self) -> Result<(), String> {
        let literal = self.word()?;
        if matches!(literal, "true" | "false")
            || number(literal).is_some()
            || is_identifier(literal)
        {
            Ok(())
        } else {
            Err(SYNTAX.into())
        }
    }

    fn array(&mut self, allow_list_scalars: bool) -> Result<(), String> {
        if self.take(']') {
            return Ok(());
        }
        loop {
            self.skip();
            if self.rest.starts_with('"') {
                if allow_list_scalars {
                    self.list_quoted()?;
                } else {
                    self.quoted()?;
                }
            } else if allow_list_scalars {
                self.list_scalar()?;
            } else {
                return Err(SYNTAX.into());
            }
            if self.take(',') {
                if self.take(']') {
                    return Ok(());
                }
            } else if self.take(']') {
                return Ok(());
            } else {
                return Err(SYNTAX.into());
            }
        }
    }

    fn list(&mut self, depth: usize) -> Result<(), String> {
        if depth >= MAX_DEPTH {
            return Err(SYNTAX.into());
        }
        if self.take(')') {
            return Ok(());
        }
        loop {
            self.list_value(depth + 1)?;
            if self.take(',') {
                if self.take(')') {
                    return Ok(());
                }
            } else if self.take(')') {
                return Ok(());
            } else {
                return Err(SYNTAX.into());
            }
        }
    }

    fn list_value(&mut self, depth: usize) -> Result<(), String> {
        if depth >= MAX_DEPTH {
            return Err(SYNTAX.into());
        }
        self.skip();
        if self.take('{') {
            self.group(depth + 1)
        } else if self.take('(') {
            self.list(depth + 1)
        } else if self.take('[') {
            self.array(true)
        } else if self.rest.starts_with('"') {
            self.list_quoted()
        } else {
            self.list_scalar()
        }
    }

    fn group(&mut self, depth: usize) -> Result<(), String> {
        if depth >= MAX_DEPTH {
            return Err(SYNTAX.into());
        }
        let mut seen = HashMap::new();
        loop {
            self.skip();
            if self.take('}') {
                return Ok(());
            }
            let key = self.word()?;
            if !is_identifier(key)
                || key == "include"
                || seen.insert(key, ()).is_some()
                || !(self.take('=') || self.take(':'))
            {
                return Err(SYNTAX.into());
            }
            self.list_value(depth + 1)?;
            if !self.take(';') {
                self.take(',');
            }
        }
    }

    fn animations(&mut self) -> Result<(), String> {
        self.skip();
        let before = self.rest;
        if !self.take('(') {
            return Err(SYNTAX.into());
        }
        self.list(1)?;
        let span = &before[..before.len() - self.rest.len()];
        self.animations_found = true;
        self.edits.push(Edit {
            tail: self.rest.len(),
            old: span,
            kind: EditKind::Animations,
        });
        Ok(())
    }

    fn string_array_entries(&mut self) -> Result<(&'a str, Vec<&'a str>), String> {
        self.skip();
        let before = self.rest;
        if !self.take('[') {
            return Err(SYNTAX.into());
        }
        let mut entries = Vec::new();
        if !self.take(']') {
            loop {
                self.skip();
                let entry = self.quoted()?;
                entries.push(entry);
                if self.take(',') {
                    if self.take(']') {
                        break;
                    }
                } else if self.take(']') {
                    break;
                } else {
                    return Err(SYNTAX.into());
                }
            }
        }
        let span = &before[..before.len() - self.rest.len()];
        Ok((span, entries))
    }

    fn rounded_corners_exclude(&mut self) -> Result<(), String> {
        let (span, entries) = self.string_array_entries()?;
        self.rounded_corners_exclude_found = true;
        self.edits.push(Edit {
            tail: self.rest.len(),
            old: span,
            kind: EditKind::RoundedCornersExclude(entries),
        });
        Ok(())
    }

    fn focus_exclude(&mut self) -> Result<(), String> {
        let (span, entries) = self.string_array_entries()?;
        self.focus_exclude_found = true;
        self.edits.push(Edit {
            tail: self.rest.len(),
            old: span,
            kind: EditKind::FocusExclude(entries),
        });
        Ok(())
    }

    fn managed(&mut self, key: &str) -> Result<(), String> {
        if key == "opacity-rule" {
            self.skip();
            let before = self.rest;
            if !self.take('[') || self.quoted()? != RULE {
                return Err("expected the single 90% Picom rule excluding Rofi".into());
            }
            self.take(',');
            if !self.take(']') {
                return Err("multiple or invalid Picom opacity rules".into());
            }
            let span = &before[..before.len() - self.rest.len()];
            self.edits.push(Edit {
                tail: self.rest.len(),
                old: span,
                kind: EditKind::OpacityRule,
            });
            return Ok(());
        }
        let value = self.word()?;
        let kind = match key {
            "shadow" if matches!(value, "true" | "false") => EditKind::Static {
                zero: "false",
                core: value,
                pulse_static: "true",
                pulse_motion: "true",
                legacy_focus_core: value,
                legacy_opaque_core: value,
                legacy_opaque_pulse_static: "true",
                legacy_opaque_pulse_motion: "true",
                legacy_pulse_static: "true",
                legacy_pulse_motion: "true",
            },
            "fading" if matches!(value, "true" | "false") => EditKind::Static {
                zero: "false",
                core: "false",
                pulse_static: "false",
                pulse_motion: "true",
                legacy_focus_core: value,
                legacy_opaque_core: value,
                legacy_opaque_pulse_static: "false",
                legacy_opaque_pulse_motion: "true",
                legacy_pulse_static: "false",
                legacy_pulse_motion: "true",
            },
            "shadow" | "fading" => return Err(format!("expected a boolean for {key}")),
            _ => {
                let n = number(value).ok_or_else(|| format!("invalid Picom {key}"))?;
                if n < 0.0 || (key != "corner-radius" && n > 1.0) {
                    return Err(format!("out-of-range Picom {key}"));
                }
                if key == "inactive-opacity" {
                    EditKind::InactiveOpacity
                } else if key == "active-opacity" {
                    EditKind::Static {
                        zero: "1.0",
                        core: "1.0",
                        pulse_static: "1.0",
                        pulse_motion: "1.0",
                        legacy_focus_core: "1.0",
                        legacy_opaque_core: value,
                        legacy_opaque_pulse_static: value,
                        legacy_opaque_pulse_motion: value,
                        legacy_pulse_static: value,
                        legacy_pulse_motion: value,
                    }
                } else if key == "frame-opacity" {
                    EditKind::Static {
                        zero: "1.0",
                        core: "1.0",
                        pulse_static: "1.0",
                        pulse_motion: "1.0",
                        legacy_focus_core: "1.0",
                        legacy_opaque_core: "1.0",
                        legacy_opaque_pulse_static: "1.0",
                        legacy_opaque_pulse_motion: "1.0",
                        legacy_pulse_static: value,
                        legacy_pulse_motion: value,
                    }
                } else {
                    EditKind::Static {
                        zero: "0",
                        core: value,
                        pulse_static: value,
                        pulse_motion: value,
                        legacy_focus_core: value,
                        legacy_opaque_core: value,
                        legacy_opaque_pulse_static: value,
                        legacy_opaque_pulse_motion: value,
                        legacy_pulse_static: value,
                        legacy_pulse_motion: value,
                    }
                }
            }
        };
        self.edits.push(Edit { tail: self.rest.len(), old: value, kind });
        Ok(())
    }

    fn timing(&mut self, index: usize) -> Result<(), String> {
        self.timing_found[index] = true;
        if self.rest.starts_with('"') {
            self.quoted()?;
            self.unsupported_timing = true;
            return Ok(());
        }
        let literal = self.word()?;
        let parsed = number(literal);
        if parsed.is_none() && !matches!(literal, "true" | "false") {
            return Err(SYNTAX.into());
        }
        let supported = if index == 0 {
            literal.parse::<i32>().is_ok_and(|value| value > 0)
        } else {
            parsed.is_some_and(|value| (0.01..=1.0).contains(&value))
        };
        if supported {
            self.edits.push(Edit {
                tail: self.rest.len(),
                old: literal,
                kind: EditKind::Timing(index),
            });
        } else {
            self.unsupported_timing = true;
        }
        Ok(())
    }

    fn scope(&mut self, depth: usize) -> Result<(), String> {
        let mut seen = HashMap::new();
        loop {
            self.skip();
            if (depth == 0 && self.rest.is_empty()) || (depth > 0 && self.take('}')) {
                break;
            }
            let key = self.word()?;
            if !key.starts_with(|c: char| c.is_ascii_lowercase())
                || !key.bytes().all(|b| {
                    b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || b == b'-'
                        || (depth > 0 && b == b'_')
                })
                || key == "include"
                || seen.insert(key, ()).is_some()
                || !(self.take('=') || self.take(':'))
            {
                return Err(SYNTAX.into());
            }
            self.skip();
            if depth == 0 && KEYS.contains(&key) {
                self.managed(key)?;
            } else if depth == 0 && key == "inactive-opacity-override" {
                let value = self.word()?;
                if !matches!(value, "true" | "false") {
                    return Err("expected a boolean for inactive-opacity-override".into());
                }
                self.inactive_opacity_override_found = true;
                self.edits.push(Edit {
                    tail: self.rest.len(),
                    old: value,
                    kind: EditKind::InactiveOpacityOverride,
                });
            } else if depth == 0 && key == "rounded-corners-exclude" {
                self.rounded_corners_exclude()?;
            } else if depth == 0 && key == "focus-exclude" {
                self.focus_exclude()?;
            } else if let Some(index) = (depth == 0)
                .then(|| TIMING.iter().position(|(name, _)| *name == key))
                .flatten()
            {
                self.timing(index)?;
            } else if depth == 0 && key == "animations" {
                self.animations()?;
            } else if depth == 0 && key == "rules" {
                if !self.take('(') {
                    return Err(SYNTAX.into());
                }
                self.list(1)?;
            } else if depth == 0 && self.take('(') {
                self.list(1)?;
            } else if self.take('{') {
                if depth >= 2 || (depth == 0 && key != "wintypes") {
                    return Err(SYNTAX.into());
                }
                self.scope(depth + 1)?;
            } else if self.take('[') {
                self.array(false)?;
            } else if self.rest.starts_with('"') {
                self.quoted()?;
            } else {
                let literal = self.word()?;
                if !matches!(literal, "true" | "false") && number(literal).is_none() {
                    return Err(SYNTAX.into());
                }
            }
            self.take(';');
        }
        if depth == 0 && KEYS.iter().any(|key| !seen.contains_key(key)) {
            return Err("missing required global Picom settings".into());
        }
        Ok(())
    }
}

fn is_identifier(value: &str) -> bool {
    value.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn number(value: &str) -> Option<f64> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let abs = value.strip_prefix('-').unwrap_or(value);
    let valid = match abs.split_once('.') {
        Some((a, b)) => digits(a) && digits(b),
        None => digits(abs),
    };
    value.parse::<f64>().ok().filter(|n| valid && n.is_finite())
}

fn pulse_animations_list(effect: Effect, newline: &str) -> Option<String> {
    match effect {
        Effect::LegacyV12Motion => Some(LEGACY_V12_ANIMATIONS_LINES.join(newline)),
        Effect::PulseMotion
        | Effect::LegacyV12Focus85PulseMotion
        | Effect::LegacyV12FocusPulseMotion
        | Effect::LegacyV12OpaquePulseMotion
        | Effect::LegacyV12TunedMotion => Some(PULSE_ANIMATIONS_LINES.join(newline)),
        _ => None,
    }
}

fn format_string_array(items: &[&str], newline: &str) -> String {
    if items.is_empty() {
        return "[]".to_owned();
    }
    let mut out = String::from("[");
    out.push_str(newline);
    for (idx, item) in items.iter().enumerate() {
        out.push_str("  \"");
        out.push_str(item);
        out.push('"');
        if idx + 1 < items.len() {
            out.push(',');
        }
        out.push_str(newline);
    }
    out.push(']');
    out
}

fn merged_rounded_corners_exclude<'a>(existing: &[&'a str]) -> Vec<&'a str> {
    let mut out: Vec<&'a str> = REQUIRED_ROUNDED_CORNERS_EXCLUDE.to_vec();
    for &item in existing {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

fn merged_focus_exclude<'a>(existing: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    for &item in existing {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    for &item in REQUIRED_FOCUS_EXCLUDE.iter() {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

const EFFECTS: [Effect; 21] = [
    Effect::Original,
    Effect::Core,
    Effect::Zero,
    Effect::PulseStatic,
    Effect::PulseMotion,
    Effect::LegacyV12Focus85Zero,
    Effect::LegacyV12Focus85Core,
    Effect::LegacyV12Focus85PulseStatic,
    Effect::LegacyV12Focus85PulseMotion,
    Effect::LegacyV12FocusZero,
    Effect::LegacyV12FocusCore,
    Effect::LegacyV12FocusPulseMotion,
    Effect::LegacyV12OpaqueCore,
    Effect::LegacyV12OpaquePulseStatic,
    Effect::LegacyV12OpaquePulseMotion,
    Effect::LegacyZero,
    Effect::LegacyPulseStatic,
    Effect::LegacyPulseMotion,
    Effect::LegacyTimedMotion,
    Effect::LegacyV12Motion,
    Effect::LegacyV12TunedMotion,
];
const OPACITIES: [Opacity; 4] = [
    Opacity::Original, Opacity::Opaque, Opacity::Percent90, Opacity::Percent80,
];

fn render(
    original: &str,
    parsed: &Parser<'_>,
    effect: Effect,
    opacity: Opacity,
) -> String {
    if effect == Effect::Original {
        return original.to_owned();
    }
    let newline = if original.contains("\r\n") { "\r\n" } else { "\n" };
    let pulse_animations = pulse_animations_list(effect, newline);
    let mut output = original.to_owned();
    for edit in parsed.edits.iter().rev() {
        let replacement: String = match &edit.kind {
            EditKind::Static {
                zero,
                core,
                pulse_static,
                pulse_motion,
                legacy_focus_core,
                legacy_opaque_core,
                legacy_opaque_pulse_static,
                legacy_opaque_pulse_motion,
                legacy_pulse_static,
                legacy_pulse_motion,
            } => match effect {
                Effect::Original => edit.old,
                Effect::Core | Effect::LegacyV12Focus85Core => core,
                Effect::Zero
                | Effect::LegacyV12Focus85Zero
                | Effect::LegacyV12FocusZero
                | Effect::LegacyZero => zero,
                Effect::PulseStatic | Effect::LegacyV12Focus85PulseStatic => pulse_static,
                Effect::PulseMotion
                | Effect::LegacyV12Focus85PulseMotion
                | Effect::LegacyV12FocusPulseMotion => pulse_motion,
                Effect::LegacyV12FocusCore => legacy_focus_core,
                Effect::LegacyV12OpaqueCore => legacy_opaque_core,
                Effect::LegacyV12OpaquePulseStatic => legacy_opaque_pulse_static,
                Effect::LegacyV12OpaquePulseMotion => legacy_opaque_pulse_motion,
                Effect::LegacyPulseStatic => legacy_pulse_static,
                Effect::LegacyPulseMotion
                | Effect::LegacyTimedMotion
                | Effect::LegacyV12Motion
                | Effect::LegacyV12TunedMotion => legacy_pulse_motion,
            }
            .to_owned(),
            EditKind::InactiveOpacity => match effect {
                Effect::Original => edit.old,
                Effect::LegacyV12FocusZero | Effect::LegacyZero => "1.0",
                Effect::Zero | Effect::Core | Effect::PulseStatic | Effect::PulseMotion => {
                    if opacity == Opacity::Opaque {
                        "1.0"
                    } else {
                        "0.7"
                    }
                }
                Effect::LegacyV12Focus85Zero
                | Effect::LegacyV12Focus85Core
                | Effect::LegacyV12Focus85PulseStatic
                | Effect::LegacyV12Focus85PulseMotion
                | Effect::LegacyV12FocusCore
                | Effect::LegacyV12FocusPulseMotion => {
                    if opacity == Opacity::Opaque {
                        "1.0"
                    } else {
                        "0.65"
                    }
                }
                Effect::LegacyV12OpaqueCore
                | Effect::LegacyV12OpaquePulseStatic
                | Effect::LegacyV12OpaquePulseMotion => "1.0",
                Effect::LegacyPulseStatic
                | Effect::LegacyPulseMotion
                | Effect::LegacyTimedMotion
                | Effect::LegacyV12Motion
                | Effect::LegacyV12TunedMotion => edit.old,
            }
            .to_owned(),
            EditKind::InactiveOpacityOverride => {
                if effect.uses_v12_modern_base() {
                    "false".to_owned()
                } else {
                    edit.old.to_owned()
                }
            }
            EditKind::OpacityRule => {
                if effect == Effect::LegacyV12FocusZero {
                    "[]".to_owned()
                } else if effect.uses_focus_transparency() {
                    if opacity == Opacity::Opaque {
                        "[]".to_owned()
                    } else {
                        let default_rule = if effect.uses_legacy_focus85_opacity() {
                            FOCUSED_RULE_85
                        } else {
                            FOCUSED_RULE_90
                        };
                        let focused = match opacity {
                            Opacity::Original => default_rule,
                            Opacity::Percent90 => FOCUSED_RULE_90,
                            Opacity::Percent80 => FOCUSED_RULE_80,
                            Opacity::Opaque => unreachable!(),
                        };
                        let mut rules = Vec::with_capacity(PROTECTED_OPACITY_RULES.len() + 1);
                        rules.extend_from_slice(&PROTECTED_OPACITY_RULES);
                        rules.push(focused);
                        format_string_array(&rules, newline)
                    }
                } else if effect.is_legacy_v12_opaque() {
                    if opacity == Opacity::Opaque {
                        "[]".to_owned()
                    } else {
                        format_string_array(&LEGACY_V12_OPAQUE_PROTECTED_RULES, newline)
                    }
                } else {
                    let mode_default = if effect == Effect::LegacyZero {
                        "100:class_g != 'Rofi'"
                    } else {
                        RULE
                    };
                    let target_rule = match opacity {
                        Opacity::Original => mode_default,
                        Opacity::Opaque => "100:class_g != 'Rofi'",
                        Opacity::Percent90 => RULE,
                        Opacity::Percent80 => "80:class_g != 'Rofi'",
                    };
                    edit.old.replacen(RULE, target_rule, 1)
                }
            }
            EditKind::RoundedCornersExclude(existing) => {
                if effect.uses_v12_modern_base() {
                    let merged = merged_rounded_corners_exclude(existing);
                    format_string_array(&merged, newline)
                } else {
                    edit.old.to_owned()
                }
            }
            EditKind::FocusExclude(existing) => {
                if effect.uses_focus_transparency() {
                    let merged = merged_focus_exclude(existing);
                    format_string_array(&merged, newline)
                } else {
                    edit.old.to_owned()
                }
            }
            EditKind::Timing(index) => match effect.timing_values() {
                Some(timing) => timing[*index].1.to_owned(),
                None => edit.old.to_owned(),
            },
            EditKind::Animations => match effect {
                Effect::Zero
                | Effect::LegacyV12Focus85Zero
                | Effect::LegacyV12FocusZero
                | Effect::LegacyZero => "()".to_owned(),
                Effect::PulseMotion
                | Effect::LegacyV12Focus85PulseMotion
                | Effect::LegacyV12FocusPulseMotion
                | Effect::LegacyV12OpaquePulseMotion
                | Effect::LegacyV12Motion
                | Effect::LegacyV12TunedMotion => pulse_animations.clone().unwrap(),
                _ => edit.old.to_owned(),
            },
        };
        let end = original.len() - edit.tail;
        output.replace_range(end - edit.old.len()..end, &replacement);
    }
    if effect.uses_v12_modern_base() && !parsed.inactive_opacity_override_found {
        if !output.ends_with('\n') {
            output.push_str(newline);
        }
        output.push_str(&format!("inactive-opacity-override = false;{newline}"));
    }
    if effect.uses_v12_modern_base() && !parsed.rounded_corners_exclude_found {
        if !output.ends_with('\n') {
            output.push_str(newline);
        }
        let exclude = format_string_array(&REQUIRED_ROUNDED_CORNERS_EXCLUDE, newline);
        output.push_str(&format!("rounded-corners-exclude = {exclude};{newline}"));
    }
    if effect.uses_focus_transparency() && !parsed.focus_exclude_found {
        if !output.ends_with('\n') {
            output.push_str(newline);
        }
        let exclude = format_string_array(&REQUIRED_FOCUS_EXCLUDE, newline);
        output.push_str(&format!("focus-exclude = {exclude};{newline}"));
    }
    if let Some(timing) = effect.timing_values().filter(|_| parsed.timing_found.contains(&false)) {
        if !output.ends_with('\n') {
            output.push_str(newline);
        }
        for ((key, value), present) in timing.iter().zip(parsed.timing_found) {
            if !present {
                output.push_str(&format!("{key} = {value};{newline}"));
            }
        }
    }
    if let Some(list) = pulse_animations.filter(|_| !parsed.animations_found) {
        if !output.ends_with('\n') {
            output.push_str(newline);
        }
        output.push_str(&format!("animations = {list};{newline}"));
    }
    output
}

fn parse(original: &str) -> Result<Parser<'_>, String> {
    let mut parser = Parser {
        rest: original,
        edits: Vec::new(),
        timing_found: [false; 3],
        animations_found: false,
        inactive_opacity_override_found: false,
        rounded_corners_exclude_found: false,
        focus_exclude_found: false,
        unsupported_timing: false,
    };
    parser.scope(0)?;
    Ok(parser)
}

fn effect(action: &str, motion: bool) -> Effect {
    match action {
        "restore" => Effect::Original,
        "zero" => Effect::Zero,
        "pulse" if motion => Effect::PulseMotion,
        "pulse" => Effect::PulseStatic,
        _ => Effect::Core,
    }
}

pub(super) fn plan(home: &Home, action: &str, motion: bool, opacity: Opacity) -> Result<Plan, String> {
    // A plain switch only clears explicit recipe opacity. Retain the current
    // exact effects variant, including a subsequent standalone Picom choice.
    let clear_only = action == "clear-opacity";
    Plan::read(home, CONFIG, BACKUP, HEADER, action == "restore" || clear_only, |original, current| {
        let parsed = parse(original)?;
        let current_effect = OPACITIES.into_iter().find_map(|opacity| {
            EFFECTS.into_iter().find(|effect| {
                (!effect.uses_timing() || !parsed.unsupported_timing)
                    && render(original, &parsed, *effect, opacity) == current
            })
        });
        let current_effect = current_effect.ok_or(
            "manual Picom edit detected; preserve both files before retrying"
        )?;
        let next = if clear_only {
            current_effect.upgrade_for_clear()
        } else {
            effect(action, motion)
        };
        if next.uses_timing() && parsed.unsupported_timing {
            return Err("unsupported Picom fade timing; no changes made".into());
        }
        Ok(render(original, &parsed, next, opacity))
    })
}

pub(super) fn clear_override(home: &Home) -> Result<Option<Plan>, String> {
    match std::fs::symlink_metadata(home.root.join(BACKUP)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A normal standalone restore may have cleared its own backup.
            // Without a baseline, only accept the supported original syntax.
            parse(&home.read(CONFIG)?)?;
            Ok(None)
        }
        _ => plan(home, "clear-opacity", false, Opacity::Original).map(Some),
    }
}

pub(crate) fn config_path(home: &Path) -> PathBuf {
    home.join(CONFIG)
}

fn run_bounded_status(cmd: &mut Command, timeout: Duration) -> bool {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return false,
        }
    }
}

pub(crate) trait PicomReloadHost {
    fn config_exists(&self, path: &Path) -> bool;
    fn has_live_display(&self) -> bool;
    fn has_tools(&self) -> bool;
    fn current_uid(&self) -> Option<u32>;
    fn is_picom_running(&self, uid: u32) -> bool;
    fn signal_reload(&mut self, uid: u32) -> bool;
    fn stop_picom(&mut self, uid: u32) -> bool;
    fn start_picom(&mut self, config: &Path) -> bool;
    fn sleep(&mut self, duration: Duration);
}

struct ProcessPicomReloadHost;

impl PicomReloadHost for ProcessPicomReloadHost {
    fn config_exists(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn has_live_display(&self) -> bool {
        env::var("DISPLAY")
            .ok()
            .is_some_and(|d| crate::kitty::has_live_local_x11_display(&d))
    }

    fn has_tools(&self) -> bool {
        let path = env::var_os("PATH");
        crate::eww::command_in_path_with("picom", path.as_deref())
            && crate::eww::command_in_path_with("pgrep", path.as_deref())
            && crate::eww::command_in_path_with("pkill", path.as_deref())
    }

    fn current_uid(&self) -> Option<u32> {
        fs::metadata("/proc/self").ok().map(|m| m.uid())
    }

    fn is_picom_running(&self, uid: u32) -> bool {
        let uid_str = uid.to_string();
        let mut cmd = Command::new("pgrep");
        cmd.args(["-u", &uid_str, "-x", "picom"]);
        run_bounded_status(&mut cmd, RELOAD_CMD_TIMEOUT)
    }

    fn signal_reload(&mut self, uid: u32) -> bool {
        let uid_str = uid.to_string();
        let mut cmd = Command::new("pkill");
        cmd.args(["-USR1", "-u", &uid_str, "-x", "picom"]);
        run_bounded_status(&mut cmd, RELOAD_CMD_TIMEOUT)
    }

    fn stop_picom(&mut self, uid: u32) -> bool {
        let uid_str = uid.to_string();
        let mut cmd = Command::new("pkill");
        cmd.args(["-u", &uid_str, "-x", "picom"]);
        run_bounded_status(&mut cmd, RELOAD_CMD_TIMEOUT)
    }

    fn start_picom(&mut self, config: &Path) -> bool {
        let Some(uid) = self.current_uid() else {
            return false;
        };
        let mut cmd = Command::new("picom");
        cmd.arg("--config")
            .arg(config)
            .arg("-b")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        unsafe {
            cmd.pre_exec(|| {
                setsid();
                Ok(())
            });
        }
        if !run_bounded_status(&mut cmd, RELOAD_CMD_TIMEOUT) {
            return false;
        }
        for _ in 0..START_POLL_ATTEMPTS {
            self.sleep(START_POLL_INTERVAL);
            if self.is_picom_running(uid) {
                return true;
            }
        }
        false
    }

    fn sleep(&mut self, duration: Duration) {
        thread::sleep(duration);
    }
}

pub(crate) fn reload_live_picom_if_changed_with(
    host: &mut impl PicomReloadHost,
    picom_conf_path: &Path,
    config_changed: bool,
) -> bool {
    if !host.config_exists(picom_conf_path)
        || !host.has_live_display()
        || !host.has_tools()
    {
        return false;
    }
    let Some(uid) = host.current_uid() else {
        return false;
    };
    if host.is_picom_running(uid) {
        if !config_changed {
            return true;
        }
        // Prefer in-place SIGUSR1 reinit so Picom v12.5 reloads config without
        // tearing down X11 Composite redirections (which can leave unmapped
        // background ARGB windows like Firefox transparent until repainted).
        if host.signal_reload(uid) {
            host.sleep(Duration::from_millis(80));
            if host.is_picom_running(uid) {
                return true;
            }
        }
        if host.is_picom_running(uid) {
            let _ = host.stop_picom(uid);
            let mut stopped = false;
            for _ in 0..STOP_POLL_ATTEMPTS {
                if !host.is_picom_running(uid) {
                    stopped = true;
                    break;
                }
                host.sleep(STOP_POLL_INTERVAL);
            }
            if !stopped {
                return false;
            }
        }
    }
    host.start_picom(picom_conf_path)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn reload_live_picom_with(
    host: &mut impl PicomReloadHost,
    picom_conf_path: &Path,
) -> bool {
    reload_live_picom_if_changed_with(host, picom_conf_path, true)
}

/// Safely reloads via SIGUSR1 (or starts if stopped on a live X11 display) the
/// user-owned `picom` v12.5 compositor when `config_changed` is true. When
/// `config_changed` is false and `picom` is already running, leaves it untouched.
pub(crate) fn reload_live_picom_if_changed(picom_conf_path: &Path, config_changed: bool) {
    let mut host = ProcessPicomReloadHost;
    let _ = reload_live_picom_if_changed_with(&mut host, picom_conf_path, config_changed);
}

/// Safely reloads (or starts if stopped on a live X11 display) the user-owned
/// `picom` v12.5 compositor with the updated configuration file. Skips cleanly
/// in headless sessions (no real `/tmp/.X11-unix/X<N>` socket).
pub(crate) fn reload_live_picom(picom_conf_path: &Path) {
    reload_live_picom_if_changed(picom_conf_path, true);
}

pub(crate) fn run(args: &[&str]) -> Result<(), String> {
    let (action, motion) = match args {
        [action @ ("zero" | "core" | "pulse" | "restore")] => (*action, false),
        ["pulse", "--motion"] => ("pulse", true),
        _ => return Err(crate::USAGE.into()),
    };
    let home = home()?;
    home.locked(|| plan(&home, action, motion, Opacity::Original)?.standalone(&home, action == "restore"))?;
    reload_live_picom(&config_path(&home.root));
    let label = if motion { "pulse with motion" } else { action };
    println!("Picom: {label}. A running compositor may reload the file automatically.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "\
shadow = false;
fading = true;
corner-radius = 12;
active-opacity = 1.0;
inactive-opacity = 0.85;
frame-opacity = 0.7;
opacity-rule = [ \"90:class_g != 'Rofi'\" ];
";

    #[test]
    fn rendered_v12_modes_and_protected_opacity_rules_render_cleanly_and_restore_original() {
        let with_v12 = format!(
            "{BASE}inactive-opacity-override = true;\nfocus-exclude = [ \"class_g = 'CustomWidget'\" ];\nrounded-corners-exclude = [ \"class_g = 'Rofi'\", \"class_g = 'Polybar'\" ];\nanimations = (\n  {{ triggers = [ \"open\" ]; preset = \"fly-in\"; direction = \"up\"; duration = 0.2; }}\n);\nrules = (\n  {{ match = \"class_g = 'Rofi'\"; shadow = false; }}\n);\n"
        );
        for input in [BASE, with_v12.as_str()] {
            let parsed = parse(input).expect("baseline config parses");
            assert_eq!(render(input, &parsed, Effect::Original, Opacity::Original), input);

            for effect in [Effect::Zero, Effect::Core, Effect::PulseStatic, Effect::PulseMotion] {
                let rendered = render(input, &parsed, effect, Opacity::Original);
                assert!(rendered.contains("active-opacity = 1.0;"), "{rendered}");
                assert!(rendered.contains("frame-opacity = 1.0;"), "{rendered}");
                assert!(rendered.contains("inactive-opacity-override = false;"), "{rendered}");
                assert!(!rendered.contains("90:class_g != 'Rofi'"), "{rendered}");
                for entry in REQUIRED_ROUNDED_CORNERS_EXCLUDE {
                    assert!(
                        rendered.contains(&format!("\"{entry}\"")),
                        "missing rounded-corners-exclude {entry} in:\n{rendered}"
                    );
                }
                assert!(rendered.contains("inactive-opacity = 0.7;"), "{rendered}");
                for rule in PROTECTED_OPACITY_RULES {
                    assert!(
                        rendered.contains(&format!("\"{rule}\"")),
                        "missing protected opacity rule {rule} in:\n{rendered}"
                    );
                }
                assert!(
                    rendered.contains(&format!("\"{FOCUSED_RULE_90}\"")),
                    "missing 90:focused rule in:\n{rendered}"
                );
                assert!(
                    !rendered.contains("firefox"),
                    "Firefox must participate in 0.90/0.70 focus transparency:\n{rendered}"
                );
                assert!(
                    !rendered.contains("Navigator"),
                    "Firefox Navigator must participate in 0.90/0.70 focus transparency:\n{rendered}"
                );
                for excl in REQUIRED_FOCUS_EXCLUDE {
                    assert!(
                        rendered.contains(&format!("\"{excl}\"")),
                        "missing focus-exclude {excl} in:\n{rendered}"
                    );
                }
                if input.contains("CustomWidget") {
                    assert!(
                        rendered.contains("\"class_g = 'CustomWidget'\""),
                        "must preserve existing focus-exclude entry:\n{rendered}"
                    );
                }

                match effect {
                    Effect::Zero => {
                        assert!(rendered.contains("shadow = false;"), "{rendered}");
                        assert!(rendered.contains("fading = false;"), "{rendered}");
                        assert!(rendered.contains("corner-radius = 0;"), "{rendered}");
                    }
                    Effect::Core => {
                        assert!(rendered.contains("fading = false;"), "{rendered}");
                    }
                    Effect::PulseStatic => {
                        assert!(rendered.contains("shadow = true;"), "{rendered}");
                        assert!(rendered.contains("fading = false;"), "{rendered}");
                    }
                    Effect::PulseMotion => {
                        assert!(rendered.contains("shadow = true;"), "{rendered}");
                        assert!(rendered.contains("fading = true;"), "{rendered}");
                        assert!(rendered.contains("fade-delta = 5;"), "{rendered}");
                        assert!(rendered.contains("fade-in-step = 0.16;"), "{rendered}");
                        assert!(rendered.contains("fade-out-step = 0.16;"), "{rendered}");
                    }
                    _ => unreachable!(),
                }

                // Opacity::Percent90 keeps focused rule at 90:.
                let p90 = render(input, &parsed, effect, Opacity::Percent90);
                assert!(p90.contains("inactive-opacity = 0.7;"), "{p90}");
                assert!(p90.contains(&format!("\"{FOCUSED_RULE_90}\"")), "{p90}");

                // Opacity::Percent80 swaps focused rule to 80:.
                let p80 = render(input, &parsed, effect, Opacity::Percent80);
                assert!(p80.contains("inactive-opacity = 0.7;"), "{p80}");
                assert!(p80.contains(&format!("\"{FOCUSED_RULE_80}\"")), "{p80}");

                // Opacity::Opaque forces 1.0 inactive + empty opacity-rule.
                let opaque = render(input, &parsed, effect, Opacity::Opaque);
                assert!(opaque.contains("inactive-opacity = 1.0;"), "{opaque}");
                assert!(opaque.contains("opacity-rule = [];"), "{opaque}");
            }

            // Legacy e317f0b variants still render 0.65 / 85:focused identically for drift check.
            for legacy_e317 in [
                Effect::LegacyV12Focus85Zero,
                Effect::LegacyV12Focus85Core,
                Effect::LegacyV12Focus85PulseStatic,
                Effect::LegacyV12Focus85PulseMotion,
            ] {
                let rendered = render(input, &parsed, legacy_e317, Opacity::Original);
                assert!(rendered.contains("inactive-opacity = 0.65;"), "{rendered}");
                assert!(rendered.contains(&format!("\"{FOCUSED_RULE_85}\"")), "{rendered}");
                assert!(rendered.contains("100:class_g = 'eww'"), "{rendered}");
                assert!(rendered.contains("focus-exclude = ["), "{rendered}");
                match legacy_e317 {
                    Effect::LegacyV12Focus85Zero => {
                        assert!(rendered.contains("shadow = false;"), "{rendered}");
                        assert!(rendered.contains("fading = false;"), "{rendered}");
                        assert!(rendered.contains("corner-radius = 0;"), "{rendered}");
                    }
                    Effect::LegacyV12Focus85Core => {
                        assert!(rendered.contains("fading = false;"), "{rendered}");
                    }
                    Effect::LegacyV12Focus85PulseStatic => {
                        assert!(rendered.contains("shadow = true;"), "{rendered}");
                        assert!(rendered.contains("fading = false;"), "{rendered}");
                    }
                    Effect::LegacyV12Focus85PulseMotion => {
                        assert!(rendered.contains("shadow = true;"), "{rendered}");
                        assert!(rendered.contains("fading = true;"), "{rendered}");
                        assert!(rendered.contains("fade-delta = 5;"), "{rendered}");
                        assert!(rendered.contains("fade-in-step = 0.16;"), "{rendered}");
                        assert!(rendered.contains("fade-out-step = 0.16;"), "{rendered}");
                    }
                    _ => unreachable!(),
                }
            }

            // Legacy 212e64e variants still render identically for drift check.
            let legacy_212_zero = render(input, &parsed, Effect::LegacyV12FocusZero, Opacity::Original);
            assert!(legacy_212_zero.contains("inactive-opacity = 1.0;"), "{legacy_212_zero}");
            assert!(legacy_212_zero.contains("opacity-rule = [];"), "{legacy_212_zero}");
            assert!(legacy_212_zero.contains("fading = false;"), "{legacy_212_zero}");
            assert!(legacy_212_zero.contains("corner-radius = 0;"), "{legacy_212_zero}");
            if !input.contains("focus-exclude") {
                assert!(!legacy_212_zero.contains("focus-exclude"), "{legacy_212_zero}");
            }

            let legacy_212_core = render(input, &parsed, Effect::LegacyV12FocusCore, Opacity::Original);
            assert!(legacy_212_core.contains("fading = true;"), "{legacy_212_core}");
            assert!(legacy_212_core.contains("inactive-opacity = 0.65;"), "{legacy_212_core}");
            assert!(legacy_212_core.contains(&format!("\"{FOCUSED_RULE_85}\"")), "{legacy_212_core}");

            let legacy_212_motion =
                render(input, &parsed, Effect::LegacyV12FocusPulseMotion, Opacity::Original);
            assert!(legacy_212_motion.contains("fading = true;"), "{legacy_212_motion}");
            assert!(legacy_212_motion.contains("fade-delta = 10;"), "{legacy_212_motion}");
            assert!(legacy_212_motion.contains("fade-in-step = 0.08;"), "{legacy_212_motion}");
            assert!(legacy_212_motion.contains("fade-out-step = 0.08;"), "{legacy_212_motion}");
            assert!(legacy_212_motion.contains("inactive-opacity = 0.65;"), "{legacy_212_motion}");

            // Legacy b65fc4d opaque-everywhere variants still render identically for drift check.
            for legacy_opaque in [
                Effect::LegacyV12OpaqueCore,
                Effect::LegacyV12OpaquePulseStatic,
                Effect::LegacyV12OpaquePulseMotion,
            ] {
                let rendered = render(input, &parsed, legacy_opaque, Opacity::Original);
                assert!(rendered.contains("inactive-opacity = 1.0;"), "{rendered}");
                assert!(rendered.contains("\"100:class_g = 'firefox'\""), "{rendered}");
                assert!(!rendered.contains("90:focused"), "{rendered}");
                assert!(!rendered.contains("100:class_g = 'rofi'"), "{rendered}");
            }

            // Earlier legacy effects still round-trip through the strict original parser.
            for legacy in [
                Effect::Original,
                Effect::LegacyZero,
                Effect::LegacyPulseStatic,
                Effect::LegacyPulseMotion,
                Effect::LegacyTimedMotion,
                Effect::LegacyV12Motion,
                Effect::LegacyV12TunedMotion,
            ] {
                let rendered = render(input, &parsed, legacy, Opacity::Original);
                let normalized = if legacy == Effect::LegacyZero {
                    rendered.replace("100:class_g != 'Rofi'", RULE)
                } else {
                    rendered.clone()
                };
                assert!(
                    parse(&normalized).is_ok(),
                    "legacy rendered output failed to re-parse:\n{rendered}"
                );
            }
        }
    }

    #[test]
    fn parser_handles_top_level_lists_with_mixed_libconfig_values() {
        let input = format!(
            "{BASE}custom-list = ( {{ label = \"demo\"; ratio = -0.5; active = true; easing = cubic-out; items = [ 1, 2, \"a\", linear ]; }}, ( 10, false ), );\n"
        );
        let parsed = parse(&input).expect("top-level list parses");
        assert!(!parsed.animations_found);
        assert_eq!(render(&input, &parsed, Effect::Original, Opacity::Original), input);
        let core = render(&input, &parsed, Effect::Core, Opacity::Original);
        assert!(core.contains("custom-list = ("));
        assert!(core.contains("inactive-opacity = 0.7;"));
        assert!(core.contains("100:class_g = 'eww'"));
        assert!(core.contains("90:focused &&"));
        assert!(!core.contains("firefox"));
    }

    #[test]
    fn animations_with_colon_and_no_semicolon_replaces_in_place_and_restores() {
        let input = format!(
            "{BASE}animations : ( {{ triggers = [ \"open\" ]; preset = \"appear\"; duration = 0.1; }} )"
        );
        let parsed = parse(&input).expect("colon animations parses");
        assert!(parsed.animations_found);

        let zero = render(&input, &parsed, Effect::Zero, Opacity::Original);
        assert!(zero.contains("animations : ()"));
        assert!(zero.contains("inactive-opacity = 0.7;"));
        assert!(zero.contains("90:focused &&"));
        let zero_opaque = render(&input, &parsed, Effect::Zero, Opacity::Opaque);
        assert!(zero_opaque.contains("animations : ()"));
        assert!(zero_opaque.contains("opacity-rule = [];"));
        assert!(zero_opaque.contains("inactive-opacity = 1.0;"));

        let pulse_motion = render(&input, &parsed, Effect::PulseMotion, Opacity::Original);
        assert!(pulse_motion.contains("animations : (\n"));
        assert!(pulse_motion.contains("preset = \"geometry-change\";"));
        assert!(pulse_motion.contains("100:class_g = 'eww'"));
        assert!(pulse_motion.contains("90:focused &&"));
        assert!(!pulse_motion.contains("firefox"));

        let restored = render(&input, &parsed, Effect::Original, Opacity::Original);
        assert_eq!(restored, input);
    }

    #[test]
    fn parser_rejects_excessive_list_nesting_and_malformed_groups() {
        let deep = format!("{BASE}animations = {}{};\n", "(".repeat(20), ")".repeat(20));
        assert!(parse(&deep).is_err());

        for bad in [
            format!("{BASE}animations = ( {{ bad.key = 1; }} );\n"),
            format!("{BASE}animations = ( {{ ok = 1.2.3; }} );\n"),
            format!("{BASE}animations = ( {{ ok = \"bad\\"),
            format!("{BASE}@include \"extra.conf\"\n"),
            format!("{BASE}include = ( \"extra.conf\" );\n"),
        ] {
            assert!(parse(&bad).is_err(), "expected error for:\n{bad}");
        }
    }

    struct FakePicomReloadHost {
        config_present: bool,
        live_display: bool,
        tools: bool,
        uid: Option<u32>,
        running_polls: std::collections::VecDeque<bool>,
        signal_ok: bool,
        signaled_uids: Vec<u32>,
        stopped_uids: Vec<u32>,
        started_configs: Vec<PathBuf>,
        sleeps: Vec<Duration>,
    }

    impl PicomReloadHost for FakePicomReloadHost {
        fn config_exists(&self, _path: &Path) -> bool {
            self.config_present
        }

        fn has_live_display(&self) -> bool {
            self.live_display
        }

        fn has_tools(&self) -> bool {
            self.tools
        }

        fn current_uid(&self) -> Option<u32> {
            self.uid
        }

        fn is_picom_running(&self, _uid: u32) -> bool {
            self.running_polls.front().copied().unwrap_or(false)
        }

        fn signal_reload(&mut self, uid: u32) -> bool {
            self.signaled_uids.push(uid);
            self.signal_ok
        }

        fn stop_picom(&mut self, uid: u32) -> bool {
            self.stopped_uids.push(uid);
            if self.running_polls.len() > 1 {
                self.running_polls.pop_front();
            }
            true
        }

        fn start_picom(&mut self, config: &Path) -> bool {
            self.started_configs.push(config.to_path_buf());
            true
        }

        fn sleep(&mut self, duration: Duration) {
            self.sleeps.push(duration);
            if self.running_polls.len() > 1 {
                self.running_polls.pop_front();
            }
        }
    }

    #[test]
    fn reload_live_picom_prefers_sigusr1_skips_unchanged_and_starts_when_stopped() {
        let conf = Path::new("/home/alice/.config/picom/picom.conf");

        // Headless -> no-op.
        let mut headless = FakePicomReloadHost {
            config_present: true,
            live_display: false,
            tools: true,
            uid: Some(1000),
            running_polls: std::collections::VecDeque::from([true, false]),
            signal_ok: true,
            signaled_uids: Vec::new(),
            stopped_uids: Vec::new(),
            started_configs: Vec::new(),
            sleeps: Vec::new(),
        };
        assert!(!reload_live_picom_with(&mut headless, conf));
        assert!(headless.signaled_uids.is_empty());
        assert!(headless.stopped_uids.is_empty());
        assert!(headless.started_configs.is_empty());

        // Live display and picom not running -> starts picom directly even when unchanged.
        let mut stopped = FakePicomReloadHost {
            config_present: true,
            live_display: true,
            tools: true,
            uid: Some(1000),
            running_polls: std::collections::VecDeque::from([false]),
            signal_ok: true,
            signaled_uids: Vec::new(),
            stopped_uids: Vec::new(),
            started_configs: Vec::new(),
            sleeps: Vec::new(),
        };
        assert!(reload_live_picom_if_changed_with(&mut stopped, conf, false));
        assert!(stopped.signaled_uids.is_empty());
        assert!(stopped.stopped_uids.is_empty());
        assert_eq!(stopped.started_configs, vec![conf.to_path_buf()]);

        // Running + unchanged picom.conf -> zero signals, zero restarts.
        let mut unchanged = FakePicomReloadHost {
            config_present: true,
            live_display: true,
            tools: true,
            uid: Some(1000),
            running_polls: std::collections::VecDeque::from([true]),
            signal_ok: true,
            signaled_uids: Vec::new(),
            stopped_uids: Vec::new(),
            started_configs: Vec::new(),
            sleeps: Vec::new(),
        };
        assert!(reload_live_picom_if_changed_with(&mut unchanged, conf, false));
        assert!(unchanged.signaled_uids.is_empty());
        assert!(unchanged.stopped_uids.is_empty());
        assert!(unchanged.started_configs.is_empty());

        // Running + changed picom.conf -> SIGUSR1 in-place reload without killing picom.
        let mut sigusr1 = FakePicomReloadHost {
            config_present: true,
            live_display: true,
            tools: true,
            uid: Some(1000),
            running_polls: std::collections::VecDeque::from([true, true]),
            signal_ok: true,
            signaled_uids: Vec::new(),
            stopped_uids: Vec::new(),
            started_configs: Vec::new(),
            sleeps: Vec::new(),
        };
        assert!(reload_live_picom_with(&mut sigusr1, conf));
        assert_eq!(sigusr1.signaled_uids, vec![1000]);
        assert!(sigusr1.stopped_uids.is_empty());
        assert!(sigusr1.started_configs.is_empty());

        // Running + SIGUSR1 failed -> falls back to stop -> wait -> start.
        let mut fallback = FakePicomReloadHost {
            config_present: true,
            live_display: true,
            tools: true,
            uid: Some(1000),
            running_polls: std::collections::VecDeque::from([true, true, true, false]),
            signal_ok: false,
            signaled_uids: Vec::new(),
            stopped_uids: Vec::new(),
            started_configs: Vec::new(),
            sleeps: Vec::new(),
        };
        assert!(reload_live_picom_with(&mut fallback, conf));
        assert_eq!(fallback.signaled_uids, vec![1000]);
        assert_eq!(fallback.stopped_uids, vec![1000]);
        assert_eq!(fallback.started_configs, vec![conf.to_path_buf()]);

        // Stuck picom when SIGUSR1 fails and stop never exits -> aborts without duplicate.
        let mut stuck = FakePicomReloadHost {
            config_present: true,
            live_display: true,
            tools: true,
            uid: Some(1000),
            running_polls: std::collections::VecDeque::from([true]),
            signal_ok: false,
            signaled_uids: Vec::new(),
            stopped_uids: Vec::new(),
            started_configs: Vec::new(),
            sleeps: Vec::new(),
        };
        assert!(!reload_live_picom_with(&mut stuck, conf));
        assert_eq!(stuck.sleeps.len(), STOP_POLL_ATTEMPTS);
        assert!(stuck.started_configs.is_empty());
    }

    #[test]
    fn upgrade_from_212e64e_core_zero_and_motion_to_new_modes_and_restore_passes_cleanly() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!(
            "vela-picom-212e64e-unit-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".config/picom")).unwrap();
        fs::create_dir_all(dir.join(".vela")).unwrap();
        fs::set_permissions(dir.join(".vela"), fs::Permissions::from_mode(0o700)).unwrap();

        let home = Home {
            uid: fs::metadata(&dir).unwrap().uid(),
            root: dir.clone(),
        };
        let parsed = parse(BASE).expect("BASE parses");
        let legacy_core = render(BASE, &parsed, Effect::LegacyV12FocusCore, Opacity::Original);
        let legacy_zero = render(BASE, &parsed, Effect::LegacyV12FocusZero, Opacity::Original);
        let legacy_motion =
            render(BASE, &parsed, Effect::LegacyV12FocusPulseMotion, Opacity::Original);

        assert!(legacy_core.contains("fading = true;"), "{legacy_core}");
        assert!(legacy_core.contains("inactive-opacity = 0.65;"), "{legacy_core}");
        assert!(legacy_core.contains("85:focused &&"), "{legacy_core}");

        let seed = |current: &str| {
            fs::write(dir.join(CONFIG), current).unwrap();
            let backup = dir.join(BACKUP);
            fs::write(&backup, format!("{HEADER}{BASE}")).unwrap();
            fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
        };

        // 1. Upgrade from 212e64e Core (fading = true, 0.65/85:) -> new Core (fading = false, 0.7/90:).
        seed(&legacy_core);
        plan(&home, "core", false, Opacity::Original)
            .expect("upgrade 212e64e Core -> new Core must pass drift check")
            .standalone(&home, false)
            .unwrap();
        let new_core = fs::read_to_string(dir.join(CONFIG)).unwrap();
        assert!(new_core.contains("fading = false;"), "{new_core}");
        assert!(new_core.contains("inactive-opacity = 0.7;"), "{new_core}");
        assert!(new_core.contains("90:focused &&"), "{new_core}");

        // 2. Upgrade from 212e64e Core -> new Zero (fading = false, 0.7/90:, shadow = false, corner-radius = 0).
        seed(&legacy_core);
        plan(&home, "zero", false, Opacity::Original)
            .expect("upgrade 212e64e Core -> new Zero must pass drift check")
            .standalone(&home, false)
            .unwrap();
        let new_zero = fs::read_to_string(dir.join(CONFIG)).unwrap();
        assert!(new_zero.contains("fading = false;"), "{new_zero}");
        assert!(new_zero.contains("shadow = false;"), "{new_zero}");
        assert!(new_zero.contains("corner-radius = 0;"), "{new_zero}");
        assert!(new_zero.contains("inactive-opacity = 0.7;"), "{new_zero}");
        assert!(new_zero.contains("90:focused &&"), "{new_zero}");

        // 3. Upgrade from 212e64e PulseMotion (10/0.08/0.08, 0.65/85:) -> new PulseMotion (5/0.16/0.16, 0.7/90:).
        seed(&legacy_motion);
        plan(&home, "pulse", true, Opacity::Original)
            .expect("upgrade 212e64e PulseMotion -> new PulseMotion must pass drift check")
            .standalone(&home, false)
            .unwrap();
        let new_motion = fs::read_to_string(dir.join(CONFIG)).unwrap();
        assert!(new_motion.contains("fading = true;"), "{new_motion}");
        assert!(new_motion.contains("fade-delta = 5;"), "{new_motion}");
        assert!(new_motion.contains("fade-in-step = 0.16;"), "{new_motion}");
        assert!(new_motion.contains("fade-out-step = 0.16;"), "{new_motion}");
        assert!(new_motion.contains("inactive-opacity = 0.7;"), "{new_motion}");
        assert!(new_motion.contains("90:focused &&"), "{new_motion}");

        // 4. Byte-exact --restore from all 212e64e outputs (Core, Zero, PulseMotion).
        for legacy in [&legacy_core, &legacy_zero, &legacy_motion] {
            seed(legacy);
            plan(&home, "restore", false, Opacity::Original)
                .expect("restore from 212e64e config must pass drift check")
                .standalone(&home, true)
                .unwrap();
            assert_eq!(fs::read_to_string(dir.join(CONFIG)).unwrap(), BASE);
            assert!(!dir.join(BACKUP).exists());
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn upgrade_from_e317f0b_all_modes_to_focus90_and_restore_passes_cleanly() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!(
            "vela-picom-e317f0b-unit-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".config/picom")).unwrap();
        fs::create_dir_all(dir.join(".vela")).unwrap();
        fs::set_permissions(dir.join(".vela"), fs::Permissions::from_mode(0o700)).unwrap();

        let home = Home {
            uid: fs::metadata(&dir).unwrap().uid(),
            root: dir.clone(),
        };
        let parsed = parse(BASE).expect("BASE parses");
        let e317_zero = render(BASE, &parsed, Effect::LegacyV12Focus85Zero, Opacity::Original);
        let e317_core = render(BASE, &parsed, Effect::LegacyV12Focus85Core, Opacity::Original);
        let e317_static = render(BASE, &parsed, Effect::LegacyV12Focus85PulseStatic, Opacity::Original);
        let e317_motion = render(BASE, &parsed, Effect::LegacyV12Focus85PulseMotion, Opacity::Original);

        let seed = |current: &str| {
            fs::write(dir.join(CONFIG), current).unwrap();
            let backup = dir.join(BACKUP);
            fs::write(&backup, format!("{HEADER}{BASE}")).unwrap();
            fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
        };

        // 1. In-place upgrade from each e317f0b mode -> 0.7 / 90:focused.
        for (legacy, action, motion) in [
            (&e317_zero, "zero", false),
            (&e317_core, "core", false),
            (&e317_static, "pulse", false),
            (&e317_motion, "pulse", true),
        ] {
            seed(legacy);
            plan(&home, action, motion, Opacity::Original)
                .expect("upgrade from e317f0b must pass drift check")
                .standalone(&home, false)
                .unwrap();
            let upgraded = fs::read_to_string(dir.join(CONFIG)).unwrap();
            assert!(upgraded.contains("inactive-opacity = 0.7;"), "{action}: {upgraded}");
            assert!(upgraded.contains("90:focused &&"), "{action}: {upgraded}");
            assert!(!upgraded.contains("85:focused &&"), "{action}: {upgraded}");
        }

        // 2. clear-opacity upgrades each e317f0b mode cleanly to its modern 0.7 / 90:focused counterpart.
        for legacy in [&e317_zero, &e317_core, &e317_static, &e317_motion] {
            seed(legacy);
            plan(&home, "clear-opacity", false, Opacity::Original)
                .expect("clear-opacity from e317f0b must pass drift check")
                .standalone(&home, false)
                .unwrap();
            let cleared = fs::read_to_string(dir.join(CONFIG)).unwrap();
            assert!(cleared.contains("inactive-opacity = 0.7;"), "{cleared}");
            assert!(cleared.contains("90:focused &&"), "{cleared}");
        }

        // 3. Byte-exact --restore from all four e317f0b outputs.
        for legacy in [&e317_zero, &e317_core, &e317_static, &e317_motion] {
            seed(legacy);
            plan(&home, "restore", false, Opacity::Original)
                .expect("restore from e317f0b must pass drift check")
                .standalone(&home, true)
                .unwrap();
            assert_eq!(fs::read_to_string(dir.join(CONFIG)).unwrap(), BASE);
            assert!(!dir.join(BACKUP).exists());
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
