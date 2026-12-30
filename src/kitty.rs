use crate::{
    apps::readable,
    theme::{KittyTheme, Palette},
};
use std::env;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const RELOAD_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) fn workload(mode: &str) -> &'static [(&'static str, &'static str)] {
    match mode {
        "zero" => &[
            ("background_opacity", "1.0"),
            ("cursor_blink_interval", "0"),
            ("repaint_delay", "25"),
        ],
        "pulse" => &[("repaint_delay", "16")],
        _ => &[],
    }
}

pub(crate) fn surface(mode: &str) -> [(&'static str, &'static str); 2] {
    let opacity = match mode {
        "zero" => "1.0",
        "pulse" => "0.88",
        _ => "0.94",
    };
    [
        ("dynamic_background_opacity", "yes"),
        ("background_opacity", opacity),
    ]
}

pub(crate) fn layout(mode: &str) -> [(&'static str, &'static str); 6] {
    let (padding, border, cursor, tabs, margin) = match mode {
        "zero" => ("4", "0px", "block", "separator", "0"),
        "pulse" => ("12", "2px", "underline", "slant", "6"),
        _ => ("8", "1px", "beam", "fade", "3"),
    };
    [
        ("window_padding_width", padding),
        ("single_window_padding_width", "-1"),
        ("window_border_width", border),
        ("cursor_shape", cursor),
        ("tab_bar_style", tabs),
        ("tab_bar_margin_width", margin),
    ]
}

pub(crate) fn layout_for_theme(mode: &str, theme: &KittyTheme) -> [(&'static str, &'static str); 6] {
    let (padding, border, margin) = match mode {
        "zero" => ("4", "0px", "0"),
        "pulse" => ("12", "2px", "6"),
        _ => ("8", "1px", "3"),
    };
    [
        ("window_padding_width", padding),
        ("single_window_padding_width", "-1"),
        ("window_border_width", border),
        ("cursor_shape", theme.cursor_shape),
        ("tab_bar_style", theme.tab_bar_style),
        ("tab_bar_margin_width", margin),
    ]
}

pub(crate) fn tabs<'a>(mode: &str, p: &'a Palette) -> [(&'static str, &'a str); 5] {
    let (background, accent) = (p.background.as_str(), p.accent.as_str());
    let foreground = readable(background, &p.foreground);
    let inactive = if mode == "pulse" { &p.border } else { background };
    [
        ("tab_bar_background", background),
        ("active_tab_background", accent),
        ("active_tab_foreground", readable(accent, background)),
        ("inactive_tab_background", inactive),
        ("inactive_tab_foreground", readable(inactive, foreground)),
    ]
}

pub(crate) fn tabs_for_theme(theme: &KittyTheme) -> [(&'static str, &'static str); 5] {
    [
        ("tab_bar_background", theme.tab_bar_background),
        ("active_tab_background", theme.active_tab_background),
        ("active_tab_foreground", theme.active_tab_foreground),
        ("inactive_tab_background", theme.inactive_tab_background),
        ("inactive_tab_foreground", theme.inactive_tab_foreground),
    ]
}

/// Returns true only when `display` names a local X11 display (`:N` or `:N.S`)
/// whose Unix socket `/tmp/.X11-unix/XN` actually exists.
pub(crate) fn has_live_local_x11_display(display: &str) -> bool {
    let Some(rest) = display.strip_prefix(':') else {
        return false;
    };
    let num = rest.split('.').next().unwrap_or("");
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    Path::new(&format!("/tmp/.X11-unix/X{num}")).exists()
}

pub(crate) trait KittyReloadHost {
    fn has_live_display(&self) -> bool;
    fn has_pkill(&self) -> bool;
    fn current_uid(&self) -> Option<u32>;
    fn send_sigusr1(&mut self, uid: u32) -> bool;
}

struct ProcessKittyReloadHost;

impl KittyReloadHost for ProcessKittyReloadHost {
    fn has_live_display(&self) -> bool {
        env::var("DISPLAY")
            .ok()
            .is_some_and(|d| has_live_local_x11_display(&d))
    }

    fn has_pkill(&self) -> bool {
        crate::eww::command_in_path_with("pkill", env::var_os("PATH").as_deref())
    }

    fn current_uid(&self) -> Option<u32> {
        fs::metadata("/proc/self").ok().map(|m| m.uid())
    }

    fn send_sigusr1(&mut self, uid: u32) -> bool {
        let uid_str = uid.to_string();
        let Ok(mut child) = Command::new("pkill")
            .args(["-USR1", "-u", &uid_str, "-x", "kitty"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        let deadline = Instant::now() + RELOAD_TIMEOUT;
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
}

pub(crate) fn reload_live_kitty_with(host: &mut impl KittyReloadHost) -> bool {
    if !host.has_live_display() || !host.has_pkill() {
        return false;
    }
    let Some(uid) = host.current_uid() else {
        return false;
    };
    host.send_sigusr1(uid)
}

/// Safely sends SIGUSR1 to user-owned Kitty instances so already-open windows
/// reload colors, padding, and transparency immediately. Gracefully skips in
/// headless sessions or when no Kitty process is running.
pub(crate) fn reload_live_kitty() {
    let mut host = ProcessKittyReloadHost;
    let _ = reload_live_kitty_with(&mut host);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeKittyReloadHost {
        live_display: bool,
        pkill: bool,
        uid: Option<u32>,
        signal_ok: bool,
        signaled_uids: Vec<u32>,
    }

    impl KittyReloadHost for FakeKittyReloadHost {
        fn has_live_display(&self) -> bool {
            self.live_display
        }

        fn has_pkill(&self) -> bool {
            self.pkill
        }

        fn current_uid(&self) -> Option<u32> {
            self.uid
        }

        fn send_sigusr1(&mut self, uid: u32) -> bool {
            self.signaled_uids.push(uid);
            self.signal_ok
        }
    }

    #[test]
    fn surface_configures_dynamic_opacity_per_mode() {
        assert_eq!(
            surface("zero"),
            [
                ("dynamic_background_opacity", "yes"),
                ("background_opacity", "1.0"),
            ]
        );
        assert_eq!(
            surface("core"),
            [
                ("dynamic_background_opacity", "yes"),
                ("background_opacity", "0.94"),
            ]
        );
        assert_eq!(
            surface("pulse"),
            [
                ("dynamic_background_opacity", "yes"),
                ("background_opacity", "0.88"),
            ]
        );
    }

    #[test]
    fn live_local_x11_display_rejects_empty_remote_and_missing_sockets() {
        assert!(!has_live_local_x11_display(""));
        assert!(!has_live_local_x11_display("localhost:0"));
        assert!(!has_live_local_x11_display(":abc"));
        assert!(!has_live_local_x11_display(":999999"));
        assert!(!has_live_local_x11_display(":999999.0"));
    }

    #[test]
    fn reload_live_kitty_respects_display_pkill_and_uid_guards() {
        let mut headless = FakeKittyReloadHost {
            live_display: false,
            pkill: true,
            uid: Some(1000),
            signal_ok: true,
            signaled_uids: Vec::new(),
        };
        assert!(!reload_live_kitty_with(&mut headless));
        assert!(headless.signaled_uids.is_empty());

        let mut no_pkill = FakeKittyReloadHost {
            live_display: true,
            pkill: false,
            uid: Some(1000),
            signal_ok: true,
            signaled_uids: Vec::new(),
        };
        assert!(!reload_live_kitty_with(&mut no_pkill));
        assert!(no_pkill.signaled_uids.is_empty());

        let mut no_kitty_running = FakeKittyReloadHost {
            live_display: true,
            pkill: true,
            uid: Some(1000),
            signal_ok: false,
            signaled_uids: Vec::new(),
        };
        assert!(!reload_live_kitty_with(&mut no_kitty_running));
        assert_eq!(no_kitty_running.signaled_uids, vec![1000]);

        let mut live = FakeKittyReloadHost {
            live_display: true,
            pkill: true,
            uid: Some(1000),
            signal_ok: true,
            signaled_uids: Vec::new(),
        };
        assert!(reload_live_kitty_with(&mut live));
        assert_eq!(live.signaled_uids, vec![1000]);
    }
}
