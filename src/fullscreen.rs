use crate::padding::{
    home_vela_dir, query_active_monitor, read_monitor_padding, read_private_file,
    remove_private_file, validate_monitor_name, write_monitor_padding, write_private_file,
    MonitorPadding,
};
use std::io::{BufRead, BufReader, ErrorKind};
use std::path::PathBuf;
use std::process::{Command, Stdio};

const HEADER: &str = "VELA FULLSCREEN 1\n";
const STATE_FILE: &str = "fullscreen.state";
const MAX_STATE_BYTES: u64 = 2048;
const MAX_DOCKS: usize = 32;
const MAX_EWW_WINDOWS: usize = 16;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FullscreenState {
    pub(crate) monitor: String,
    pub(crate) padding: MonitorPadding,
    pub(crate) polybar_xids: Vec<u32>,
    pub(crate) eww_windows: Vec<String>,
}

impl FullscreenState {
    pub(crate) fn encode(&self) -> Result<String, String> {
        validate_monitor_name(&self.monitor)?;
        self.padding.validate()?;
        if self.polybar_xids.len() > MAX_DOCKS || self.eww_windows.len() > MAX_EWW_WINDOWS {
            return Err("fullscreen state exceeds window bounds".into());
        }
        let polybar = if self.polybar_xids.is_empty() {
            "none".into()
        } else {
            self.polybar_xids
                .iter()
                .map(|id| format!("0x{id:x}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        let eww = if self.eww_windows.is_empty() {
            "none".into()
        } else {
            for name in &self.eww_windows {
                if !valid_eww_name(name) {
                    return Err("invalid eww window name in fullscreen state".into());
                }
            }
            self.eww_windows.join(",")
        };
        Ok(format!(
            "{HEADER}monitor={}\npadding={} {} {} {}\npolybar={polybar}\neww={eww}\n",
            self.monitor,
            self.padding.top,
            self.padding.bottom,
            self.padding.left,
            self.padding.right,
        ))
    }

    pub(crate) fn decode(text: &str) -> Result<Self, String> {
        let mut lines = text
            .strip_prefix(HEADER)
            .and_then(|body| body.strip_suffix('\n'))
            .ok_or("invalid fullscreen state header")?
            .split('\n');
        let mut field = |key| {
            lines
                .next()
                .and_then(|line| line.split_once('='))
                .filter(|(actual, _)| *actual == key)
                .map(|(_, value)| value)
                .ok_or_else(|| format!("expected fullscreen state field {key}"))
        };
        let monitor = field("monitor")?.to_owned();
        validate_monitor_name(&monitor)?;

        let pad_parts: Vec<u32> = field("padding")?
            .split(' ')
            .map(|part| part.parse::<u32>().map_err(|_| "invalid padding value".to_owned()))
            .collect::<Result<_, _>>()?;
        let pad_array: [u32; 4] = pad_parts
            .try_into()
            .map_err(|_| "expected four padding values in fullscreen state")?;
        let padding = MonitorPadding::from_array(pad_array);
        padding.validate()?;

        let polybar_raw = field("polybar")?;
        let mut polybar_xids = Vec::new();
        if polybar_raw != "none" {
            for token in polybar_raw.split(',') {
                let id = parse_xid(token).ok_or("invalid Polybar XID in fullscreen state")?;
                if polybar_xids.contains(&id) || polybar_xids.len() >= MAX_DOCKS {
                    return Err("duplicate or excessive Polybar XIDs in fullscreen state".into());
                }
                polybar_xids.push(id);
            }
        }

        let eww_raw = field("eww")?;
        let mut eww_windows = Vec::new();
        if eww_raw != "none" {
            for token in eww_raw.split(',') {
                if !valid_eww_name(token)
                    || eww_windows.iter().any(|existing| existing == token)
                    || eww_windows.len() >= MAX_EWW_WINDOWS
                {
                    return Err("invalid or duplicate Eww window in fullscreen state".into());
                }
                eww_windows.push(token.to_owned());
            }
        }

        if lines.next().is_some() {
            return Err("unexpected trailing data in fullscreen state".into());
        }
        Ok(Self {
            monitor,
            padding,
            polybar_xids,
            eww_windows,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SyncOutcome {
    Entered,
    Exited,
    Unchanged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RecoverOutcome {
    NonePending,
    Restored,
    StillActive,
    ClearedStale,
}

pub(crate) trait FullscreenSession {
    fn toggle_focused_fullscreen(&mut self) -> Result<(), String>;
    fn focused_desktop_has_fullscreen(&self) -> Result<bool, String>;
    fn active_monitor(&self) -> Result<String, String>;
    fn read_padding(&self, monitor: &str) -> Result<MonitorPadding, String>;
    fn write_padding(&mut self, monitor: &str, padding: MonitorPadding) -> Result<(), String>;
    fn discover_visible_polybar_docks(&self) -> Result<Vec<u32>, String>;
    fn hide_polybar_docks(&mut self, xids: &[u32]) -> Result<(), String>;
    fn show_polybar_docks(&mut self, xids: &[u32]) -> Result<(), String>;
    fn discover_eww_windows(&self) -> Vec<String>;
    fn close_eww_windows(&mut self, windows: &[String]);
    fn open_eww_windows(&mut self, windows: &[String]);
    fn read_state(&self) -> Result<Option<FullscreenState>, String>;
    fn write_state(&mut self, state: Option<&FullscreenState>) -> Result<(), String>;
}

pub(crate) fn sync(session: &mut impl FullscreenSession) -> Result<SyncOutcome, String> {
    let has_fullscreen = session.focused_desktop_has_fullscreen()?;
    let saved = session.read_state()?;

    match (has_fullscreen, saved) {
        (true, None) => {
            let monitor = session.active_monitor()?;
            validate_monitor_name(&monitor)?;
            let padding = session.read_padding(&monitor)?;
            let polybar_xids = session.discover_visible_polybar_docks()?;
            let eww_windows = session.discover_eww_windows();
            let state = FullscreenState {
                monitor: monitor.clone(),
                padding,
                polybar_xids: polybar_xids.clone(),
                eww_windows: eww_windows.clone(),
            };
            session.write_state(Some(&state))?;
            if !eww_windows.is_empty() {
                session.close_eww_windows(&eww_windows);
            }
            if !polybar_xids.is_empty() {
                session.hide_polybar_docks(&polybar_xids)?;
            }
            if padding != MonitorPadding::zero() {
                session.write_padding(&monitor, MonitorPadding::zero())?;
            }
            Ok(SyncOutcome::Entered)
        }
        (false, Some(state)) => {
            if !state.polybar_xids.is_empty() {
                session.show_polybar_docks(&state.polybar_xids)?;
            }
            if !state.eww_windows.is_empty() {
                session.open_eww_windows(&state.eww_windows);
            }
            session.write_padding(&state.monitor, state.padding)?;
            session.write_state(None)?;
            Ok(SyncOutcome::Exited)
        }
        (true, Some(_)) | (false, None) => Ok(SyncOutcome::Unchanged),
    }
}

pub(crate) fn toggle(session: &mut impl FullscreenSession) -> Result<SyncOutcome, String> {
    session.toggle_focused_fullscreen()?;
    sync(session)
}

pub(crate) fn recover(session: &mut impl FullscreenSession) -> Result<RecoverOutcome, String> {
    let Some(saved) = session.read_state()? else {
        return Ok(RecoverOutcome::NonePending);
    };
    match session.focused_desktop_has_fullscreen() {
        Ok(true) => Ok(RecoverOutcome::StillActive),
        Ok(false) => match sync(session) {
            Ok(SyncOutcome::Exited) => Ok(RecoverOutcome::Restored),
            Ok(_) => Ok(RecoverOutcome::StillActive),
            Err(_) => {
                if !saved.eww_windows.is_empty() {
                    session.open_eww_windows(&saved.eww_windows);
                }
                if session.active_monitor().ok().as_deref() == Some(saved.monitor.as_str()) {
                    let _ = session.write_padding(&saved.monitor, saved.padding);
                }
                session.write_state(None)?;
                Ok(RecoverOutcome::ClearedStale)
            }
        },
        Err(_) => {
            session.write_state(None)?;
            Ok(RecoverOutcome::ClearedStale)
        }
    }
}

pub(crate) fn state_exists(vela_dir: &std::path::Path) -> bool {
    std::fs::symlink_metadata(vela_dir.join(STATE_FILE)).is_ok()
}

pub(crate) fn recover_desktop() -> Result<RecoverOutcome, String> {
    let mut desktop = DesktopFullscreen::open()?;
    if !state_exists(&desktop.vela_dir) {
        return Ok(RecoverOutcome::NonePending);
    }
    recover(&mut desktop)
}

pub(crate) fn is_relevant_event(line: &str) -> bool {
    let mut parts = line.split_ascii_whitespace();
    match parts.next() {
        Some("desktop_focus" | "monitor_focus") => true,
        Some("node_state") => parts.nth(3) == Some("fullscreen"),
        _ => false,
    }
}

pub(crate) fn watch_stream(
    reader: impl BufRead,
    session: &mut impl FullscreenSession,
) -> Result<usize, String> {
    let mut synced = 0usize;
    for line in reader.lines() {
        let line = line.map_err(|e| format!("cannot read bspc subscribe stream: {e}"))?;
        if is_relevant_event(&line) {
            match sync(session) {
                Ok(_) => synced += 1,
                Err(error) => eprintln!("vela fullscreen watch: {error}"),
            }
        }
    }
    Ok(synced)
}

fn parse_xid(raw: &str) -> Option<u32> {
    let hex = raw.trim().strip_prefix("0x").or_else(|| raw.trim().strip_prefix("0X"))?;
    u32::from_str_radix(hex, 16).ok().filter(|&id| id > 0)
}

fn valid_eww_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn verify_polybar_dock_props(props: &str) -> bool {
    let mut is_polybar = false;
    let mut is_dock = false;
    for line in props.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("WM_CLASS(STRING)") {
            if rest.trim_start().strip_prefix('=').map(str::trim) == Some("\"polybar\", \"Polybar\"")
            {
                is_polybar = true;
            }
        } else if let Some(rest) = trimmed.strip_prefix("_NET_WM_WINDOW_TYPE(ATOM)") {
            if rest.trim_start().strip_prefix('=').map(str::trim)
                == Some("_NET_WM_WINDOW_TYPE_DOCK")
            {
                is_dock = true;
            }
        }
    }
    is_polybar && is_dock
}

fn is_xwininfo_display_unavailable(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("unable to open display")
        || lower.contains("unable to parse display")
        || lower.contains("can't open display")
        || lower.contains("cannot open display")
}

fn is_polybar_dock_visible(props: &str, xwininfo_mapped: Option<bool>) -> bool {
    if !verify_polybar_dock_props(props) {
        return false;
    }
    match xwininfo_mapped {
        Some(mapped) => mapped,
        None => !crate::polybar_handoff::is_wm_state_unmapped(props),
    }
}

fn filter_visible_polybar_docks(
    candidates: &[u32],
    handed_off: &[u32],
    mut is_visible: impl FnMut(u32) -> Result<bool, String>,
) -> Result<Vec<u32>, String> {
    let mut verified = Vec::new();
    for &xid in candidates {
        if xid == 0
            || handed_off.contains(&xid)
            || verified.contains(&xid)
            || verified.len() >= MAX_DOCKS
        {
            continue;
        }
        if is_visible(xid)? {
            verified.push(xid);
        }
    }
    Ok(verified)
}

fn query_xwininfo_mapped(xid: u32) -> Result<Option<bool>, String> {
    let hex = format!("0x{xid:x}");
    let output = match Command::new("xwininfo")
        .args(["-id", &hex, "-stats"])
        .env("LC_ALL", "C")
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot run xwininfo: {e}")),
    };
    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Ok(Some(
            crate::polybar_handoff::is_xwininfo_mapped(&stdout).unwrap_or(false),
        ));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if is_xwininfo_display_unavailable(&stderr) {
        return Ok(None);
    }
    Ok(Some(false))
}

fn parse_eww_active_windows(output: &str) -> Vec<String> {
    let mut windows = Vec::new();
    for line in output.lines() {
        let candidate = match line.split_once(':') {
            Some((_, name)) => name.trim(),
            None => line.trim(),
        };
        if valid_eww_name(candidate)
            && !windows.iter().any(|existing| existing == candidate)
            && windows.len() < MAX_EWW_WINDOWS
        {
            windows.push(candidate.to_owned());
        }
    }
    windows
}

pub(crate) struct DesktopFullscreen {
    vela_dir: PathBuf,
}

impl DesktopFullscreen {
    pub(crate) fn open() -> Result<Self, String> {
        Ok(Self {
            vela_dir: home_vela_dir()?,
        })
    }
}

impl FullscreenSession for DesktopFullscreen {
    fn toggle_focused_fullscreen(&mut self) -> Result<(), String> {
        let output = Command::new("bspc")
            .args(["node", "-t", "~fullscreen"])
            .output()
            .map_err(|e| format!("cannot run bspc: {e}"))?;
        if !output.status.success() {
            return Err(format!("bspc node -t ~fullscreen failed: {}", output.status));
        }
        Ok(())
    }

    fn focused_desktop_has_fullscreen(&self) -> Result<bool, String> {
        let output = Command::new("bspc")
            .args(["query", "-N", "-d", "focused", "-n", ".fullscreen"])
            .output()
            .map_err(|e| format!("cannot run bspc: {e}"))?;
        let stdout = String::from_utf8(output.stdout).map_err(|_| "invalid bspc output")?;
        if output.status.success() {
            return Ok(stdout.lines().any(|line| parse_xid(line).is_some()));
        }
        if output.status.code() == Some(1)
            && stdout.trim().is_empty()
            && output.stderr.is_empty()
        {
            return Ok(false);
        }
        Err(format!(
            "bspc query -N -d focused -n .fullscreen failed: {}",
            output.status
        ))
    }

    fn active_monitor(&self) -> Result<String, String> {
        query_active_monitor()
    }

    fn read_padding(&self, monitor: &str) -> Result<MonitorPadding, String> {
        read_monitor_padding(monitor)
    }

    fn write_padding(&mut self, monitor: &str, padding: MonitorPadding) -> Result<(), String> {
        write_monitor_padding(monitor, padding)
    }

    fn discover_visible_polybar_docks(&self) -> Result<Vec<u32>, String> {
        let output = match Command::new("xdo").args(["id", "-N", "Polybar"]).output() {
            Ok(out) => out,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("cannot run xdo: {e}")),
        };
        let stdout = String::from_utf8(output.stdout).map_err(|_| "invalid xdo output")?;
        if !output.status.success() {
            if stdout.trim().is_empty() && output.stderr.is_empty() {
                return Ok(Vec::new());
            }
            return Err(format!("xdo id -N Polybar failed: {}", output.status));
        }
        let candidates: Vec<u32> = stdout.lines().filter_map(parse_xid).collect();
        let handed_off = crate::polybar_handoff::hidden_windows_for_current_session(&self.vela_dir);
        filter_visible_polybar_docks(&candidates, &handed_off, |xid| {
            let props = Command::new("xprop")
                .args([
                    "-id",
                    &format!("0x{xid:x}"),
                    "WM_CLASS",
                    "_NET_WM_WINDOW_TYPE",
                    "WM_STATE",
                ])
                .env("LC_ALL", "C")
                .output()
                .map_err(|e| format!("cannot run xprop: {e}"))?;
            if !props.status.success() {
                return Ok(false);
            }
            let text = String::from_utf8_lossy(&props.stdout);
            if !verify_polybar_dock_props(&text) {
                return Ok(false);
            }
            let xwininfo_mapped = query_xwininfo_mapped(xid)?;
            Ok(is_polybar_dock_visible(&text, xwininfo_mapped))
        })
    }

    fn hide_polybar_docks(&mut self, xids: &[u32]) -> Result<(), String> {
        for &xid in xids {
            let id = format!("0x{xid:x}");
            let status = Command::new("xdo")
                .args(["hide", &id])
                .status()
                .map_err(|e| format!("cannot run xdo hide {id}: {e}"))?;
            if !status.success() {
                return Err(format!("xdo hide {id} failed: {status}"));
            }
        }
        Ok(())
    }

    fn show_polybar_docks(&mut self, xids: &[u32]) -> Result<(), String> {
        for &xid in xids {
            let id = format!("0x{xid:x}");
            let status = Command::new("xdo")
                .args(["show", &id])
                .status()
                .map_err(|e| format!("cannot run xdo show {id}: {e}"))?;
            if !status.success() {
                return Err(format!("xdo show {id} failed: {status}"));
            }
        }
        Ok(())
    }

    fn discover_eww_windows(&self) -> Vec<String> {
        if crate::eww::managed_dir_exists(&self.vela_dir) {
            return crate::eww::managed_active_bar_windows(&self.vela_dir);
        }
        let Ok(output) = Command::new("eww").arg("active-windows").output() else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        parse_eww_active_windows(&String::from_utf8_lossy(&output.stdout))
    }

    fn close_eww_windows(&mut self, windows: &[String]) {
        if windows.is_empty() {
            return;
        }
        if crate::eww::managed_dir_exists(&self.vela_dir) {
            crate::eww::managed_close_windows(&self.vela_dir, windows);
            return;
        }
        let _ = Command::new("eww").arg("close-all").status();
    }

    fn open_eww_windows(&mut self, windows: &[String]) {
        if crate::eww::managed_dir_exists(&self.vela_dir) {
            crate::eww::managed_open_windows(&self.vela_dir, windows);
            return;
        }
        for window in windows {
            if valid_eww_name(window) {
                let _ = Command::new("eww").args(["open", window]).status();
            }
        }
    }

    fn read_state(&self) -> Result<Option<FullscreenState>, String> {
        read_private_file(&self.vela_dir, STATE_FILE, MAX_STATE_BYTES)?
            .map(|text| FullscreenState::decode(&text))
            .transpose()
    }

    fn write_state(&mut self, state: Option<&FullscreenState>) -> Result<(), String> {
        match state {
            Some(record) => {
                let encoded = record.encode()?;
                write_private_file(&self.vela_dir, STATE_FILE, &encoded)
            }
            None => remove_private_file(&self.vela_dir, STATE_FILE),
        }
    }
}

fn watch(session: &mut impl FullscreenSession) -> Result<(), String> {
    let mut child = Command::new("bspc")
        .args(["subscribe", "node_state", "desktop_focus", "monitor_focus"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start bspc subscribe: {e}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or("cannot capture bspc subscribe stdout")?;
    let stream_result = watch_stream(BufReader::new(stdout), session);
    let status = child
        .wait()
        .map_err(|e| format!("cannot wait for bspc subscribe: {e}"))?;
    stream_result?;
    if !status.success() {
        return Err(format!("bspc subscribe exited with {status}"));
    }
    Ok(())
}

pub(crate) fn run(args: &[&str]) -> Result<(), String> {
    let mut desktop = DesktopFullscreen::open()?;
    match args {
        ["toggle"] => {
            match toggle(&mut desktop)? {
                SyncOutcome::Entered => println!("Fullscreen active: bars hidden and padding cleared."),
                SyncOutcome::Exited => println!("Fullscreen exited: bars and padding restored."),
                SyncOutcome::Unchanged => println!("Fullscreen toggled; bar visibility unchanged."),
            }
            Ok(())
        }
        ["sync"] => {
            match sync(&mut desktop)? {
                SyncOutcome::Entered => println!("Fullscreen sync: hid bars and cleared padding."),
                SyncOutcome::Exited => println!("Fullscreen sync: restored bars and padding."),
                SyncOutcome::Unchanged => println!("Fullscreen sync: already up to date."),
            }
            Ok(())
        }
        ["watch"] => watch(&mut desktop),
        _ => Err("Usage: vela fullscreen <toggle|sync|watch>".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct FakeSession {
        fullscreen: bool,
        monitor: String,
        padding: MonitorPadding,
        polybar_docks: Vec<u32>,
        eww_windows: Vec<String>,
        saved: Option<FullscreenState>,
        actions: Vec<String>,
    }

    impl FakeSession {
        fn new() -> Self {
            Self {
                fullscreen: false,
                monitor: "eDP-1".into(),
                padding: MonitorPadding {
                    top: 36,
                    bottom: 0,
                    left: 8,
                    right: 0,
                },
                polybar_docks: vec![0x1001, 0x1002],
                eww_windows: vec!["vela-dock".into()],
                saved: None,
                actions: Vec::new(),
            }
        }
    }

    impl FullscreenSession for FakeSession {
        fn toggle_focused_fullscreen(&mut self) -> Result<(), String> {
            self.fullscreen = !self.fullscreen;
            self.actions.push(format!("toggle:{}", self.fullscreen));
            Ok(())
        }

        fn focused_desktop_has_fullscreen(&self) -> Result<bool, String> {
            Ok(self.fullscreen)
        }

        fn active_monitor(&self) -> Result<String, String> {
            Ok(self.monitor.clone())
        }

        fn read_padding(&self, monitor: &str) -> Result<MonitorPadding, String> {
            assert_eq!(monitor, self.monitor);
            Ok(self.padding)
        }

        fn write_padding(&mut self, monitor: &str, padding: MonitorPadding) -> Result<(), String> {
            assert_eq!(monitor, self.monitor);
            self.padding = padding;
            self.actions.push(format!(
                "pad:{}:{}:{}:{}",
                padding.top, padding.bottom, padding.left, padding.right
            ));
            Ok(())
        }

        fn discover_visible_polybar_docks(&self) -> Result<Vec<u32>, String> {
            Ok(self.polybar_docks.clone())
        }

        fn hide_polybar_docks(&mut self, xids: &[u32]) -> Result<(), String> {
            self.actions.push(format!("hide:{xids:x?}"));
            Ok(())
        }

        fn show_polybar_docks(&mut self, xids: &[u32]) -> Result<(), String> {
            self.actions.push(format!("show:{xids:x?}"));
            Ok(())
        }

        fn discover_eww_windows(&self) -> Vec<String> {
            self.eww_windows.clone()
        }

        fn close_eww_windows(&mut self, windows: &[String]) {
            self.actions.push(format!("eww-close:{}", windows.join(",")));
        }

        fn open_eww_windows(&mut self, windows: &[String]) {
            self.actions.push(format!("eww-open:{}", windows.join(",")));
        }

        fn read_state(&self) -> Result<Option<FullscreenState>, String> {
            Ok(self.saved.clone())
        }

        fn write_state(&mut self, state: Option<&FullscreenState>) -> Result<(), String> {
            self.saved = state.cloned();
            Ok(())
        }
    }

    #[test]
    fn toggle_and_idempotent_sync_enter_and_exit_cleanly() {
        let mut s = FakeSession::new();
        assert_eq!(sync(&mut s).unwrap(), SyncOutcome::Unchanged);
        assert!(s.actions.is_empty());

        assert_eq!(toggle(&mut s).unwrap(), SyncOutcome::Entered);
        assert_eq!(s.padding, MonitorPadding::zero());
        assert!(s.saved.is_some());

        let count_after_enter = s.actions.len();
        assert_eq!(sync(&mut s).unwrap(), SyncOutcome::Unchanged);
        assert_eq!(s.actions.len(), count_after_enter);

        assert_eq!(toggle(&mut s).unwrap(), SyncOutcome::Exited);
        assert_eq!(
            s.padding,
            MonitorPadding {
                top: 36,
                bottom: 0,
                left: 8,
                right: 0,
            }
        );
        assert!(s.saved.is_none());

        let count_after_exit = s.actions.len();
        assert_eq!(sync(&mut s).unwrap(), SyncOutcome::Unchanged);
        assert_eq!(s.actions.len(), count_after_exit);
    }

    #[test]
    fn watch_stream_filters_events_and_exits_on_eof() {
        assert!(!is_relevant_event("node_state 0x1 0x2 0x3 floating on"));
        assert!(!is_relevant_event("node_state 0x1 0x2 0x3 tiled on"));
        assert!(is_relevant_event("node_state 0x1 0x2 0x3 fullscreen on"));
        assert!(is_relevant_event("node_state 0x1 0x2 0x3 fullscreen off"));
        assert!(is_relevant_event("desktop_focus 0x1 0x2"));
        assert!(is_relevant_event("monitor_focus 0x1"));
        assert!(!is_relevant_event(""));

        let mut s = FakeSession::new();
        s.fullscreen = true;
        let events = concat!(
            "node_state 0x1 0x2 0x3 floating on\n",
            "node_state 0x1 0x2 0x3 fullscreen on\n",
            "desktop_focus 0x1 0x4\n",
            "monitor_focus 0x1\n",
        );
        let synced = watch_stream(Cursor::new(events), &mut s).unwrap();
        assert_eq!(synced, 3);
        assert_eq!(s.padding, MonitorPadding::zero());
        assert!(s.saved.is_some());
    }

    #[test]
    fn state_encoding_roundtrips_and_rejects_invalid_records() {
        let state = FullscreenState {
            monitor: "eDP-1".into(),
            padding: MonitorPadding {
                top: 32,
                bottom: 0,
                left: 16,
                right: 0,
            },
            polybar_xids: vec![0x200001, 0x200002],
            eww_windows: vec!["vela-dock".into(), "vela-bar".into()],
        };
        let encoded = state.encode().unwrap();
        assert!(encoded.starts_with(HEADER));
        assert_eq!(FullscreenState::decode(&encoded).unwrap(), state);

        let empty = FullscreenState {
            monitor: "DP-1".into(),
            padding: MonitorPadding::zero(),
            polybar_xids: vec![],
            eww_windows: vec![],
        };
        assert_eq!(
            FullscreenState::decode(&empty.encode().unwrap()).unwrap(),
            empty
        );

        for bad in [
            encoded.replace("VELA FULLSCREEN 1", "VELA FULLSCREEN 2"),
            encoded.replace("0x200002", "0x200001"),
            encoded.replace("vela-bar", "bad;cmd"),
            encoded.replace("32 0 16 0", "32 0 16"),
            format!("{encoded}extra=1\n"),
        ] {
            assert!(FullscreenState::decode(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn dock_property_and_eww_window_parsers_are_strict() {
        assert!(verify_polybar_dock_props(
            "WM_CLASS(STRING) = \"polybar\", \"Polybar\"\n_NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_DOCK\n"
        ));
        assert!(!verify_polybar_dock_props(
            "WM_CLASS(STRING) = \"polybar\", \"Polybar\"\n_NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_NORMAL\n"
        ));
        assert_eq!(
            parse_eww_active_windows("123: vela-dock\n456: bad name\n789: vela-dock\n101: bar_left\n"),
            vec!["vela-dock".to_owned(), "bar_left".to_owned()]
        );
    }

    #[test]
    fn recover_handles_clean_active_restored_and_stale_xids() {
        let mut s = FakeSession::new();
        assert_eq!(recover(&mut s).unwrap(), RecoverOutcome::NonePending);

        assert_eq!(toggle(&mut s).unwrap(), SyncOutcome::Entered);
        assert_eq!(recover(&mut s).unwrap(), RecoverOutcome::StillActive);
        assert!(s.saved.is_some());

        s.fullscreen = false;
        assert_eq!(recover(&mut s).unwrap(), RecoverOutcome::Restored);
        assert!(s.saved.is_none());
        assert_eq!(s.padding.top, 36);
    }

    #[test]
    fn handed_off_and_unmapped_polybar_docks_are_never_captured_or_resurrected() {
        let dock_normal = "WM_CLASS(STRING) = \"polybar\", \"Polybar\"\n\
            _NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_DOCK\n\
            WM_STATE(WM_STATE):\n\t\twindow state: Normal\n";
        let dock_withdrawn = "WM_CLASS(STRING) = \"polybar\", \"Polybar\"\n\
            _NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_DOCK\n\
            WM_STATE(WM_STATE):\n\t\twindow state: Withdrawn\n";
        let dock_iconic = "WM_CLASS(STRING) = \"polybar\", \"Polybar\"\n\
            _NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_DOCK\n\
            WM_STATE(WM_STATE):\n\t\twindow state: Iconic\n";
        let dock_no_wm_state = "WM_CLASS(STRING) = \"polybar\", \"Polybar\"\n\
            _NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_DOCK\n";

        // When xwininfo reports IsViewable -> visible; IsUnMapped/IsUnviewable -> hidden.
        assert!(is_polybar_dock_visible(dock_normal, Some(true)));
        assert!(!is_polybar_dock_visible(dock_normal, Some(false)));
        assert!(!is_polybar_dock_visible(dock_no_wm_state, Some(false)));

        // When xwininfo is absent -> fall back to xprop WM_STATE (keeping absent WM_STATE compatible).
        assert!(is_polybar_dock_visible(dock_normal, None));
        assert!(is_polybar_dock_visible(dock_no_wm_state, None));
        assert!(!is_polybar_dock_visible(dock_withdrawn, None));
        assert!(!is_polybar_dock_visible(dock_iconic, None));

        assert!(is_xwininfo_display_unavailable(
            "/usr/bin/xwininfo: error: unable to parse display name \"\"\n"
        ));
        assert!(is_xwininfo_display_unavailable(
            "xwininfo: error: unable to open display \":99\"\n"
        ));
        assert!(!is_xwininfo_display_unavailable(
            "X Error of failed request:  BadWindow\n"
        ));

        // Current-session polybar-handoff.state excludes its windows, while stale-boot state does not.
        use std::os::unix::fs::DirBuilderExt;
        let tmp = std::env::temp_dir().join(format!("vela-fs-handoff-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::DirBuilder::new().mode(0o700).create(&tmp).unwrap();
        let vela_dir = tmp.join(".vela");
        let boot = crate::bar_fullscreen::current_boot_id().unwrap();
        let display = std::env::var("DISPLAY")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| ":0".into());
        let socket = std::env::var("BSPWM_SOCKET").unwrap_or_default();
        let current_body =
            format!("VELA POLYBAR HANDOFF 1\n{boot} {display} {socket}\n0x500001\n0x500002\n");
        write_private_file(&vela_dir, "polybar-handoff.state", &current_body).unwrap();
        assert_eq!(
            crate::polybar_handoff::hidden_windows_for_current_session(&vela_dir),
            vec![0x500001, 0x500002]
        );
        let stale_body =
            "VELA POLYBAR HANDOFF 1\n00000000-0000-0000-0000-000000000000 :99 \n0x500001\n";
        write_private_file(&vela_dir, "polybar-handoff.state", stale_body).unwrap();
        assert!(crate::polybar_handoff::hidden_windows_for_current_session(&vela_dir).is_empty());
        let _ = std::fs::remove_dir_all(&tmp);

        // Handed-off XIDs are excluded before probing, and unmapped XIDs are filtered out.
        let mut probed = Vec::new();
        let visible = filter_visible_polybar_docks(
            &[0x500001, 0x500002, 0x500003, 0x500004],
            &[0x500001, 0x500002],
            |xid| {
                probed.push(xid);
                match xid {
                    0x500003 => Ok(is_polybar_dock_visible(dock_normal, Some(false))),
                    0x500004 => Ok(is_polybar_dock_visible(dock_withdrawn, None)),
                    _ => unreachable!("handed-off XID must be skipped before probing"),
                }
            },
        )
        .unwrap();
        assert_eq!(probed, vec![0x500003, 0x500004]);
        assert!(visible.is_empty());

        // Enter and exit fullscreen while only Eww is visible and Polybar is handed off:
        // Polybar must neither be recorded in fullscreen state nor resurrected via show_polybar_docks.
        let mut session = FakeSession::new();
        session.polybar_docks = visible;
        session.eww_windows = vec!["vela_bar_left".into()];
        session.padding = MonitorPadding {
            top: 0,
            bottom: 0,
            left: 50,
            right: 0,
        };

        assert_eq!(toggle(&mut session).unwrap(), SyncOutcome::Entered);
        assert!(session.saved.as_ref().unwrap().polybar_xids.is_empty());
        assert_eq!(session.saved.as_ref().unwrap().eww_windows, vec!["vela_bar_left"]);

        assert_eq!(toggle(&mut session).unwrap(), SyncOutcome::Exited);
        assert!(session.saved.is_none());
        assert!(
            !session.actions.iter().any(|a| a.starts_with("hide:") || a.starts_with("show:")),
            "unexpected Polybar hide/show calls: {:?}",
            session.actions
        );
        assert!(session.actions.iter().any(|a| a == "eww-close:vela_bar_left"));
        assert!(session.actions.iter().any(|a| a == "eww-open:vela_bar_left"));
    }
}
