use crate::bar_fullscreen::current_boot_id;
use crate::padding::{
    home_vela_dir, read_private_file, remove_private_file, write_private_file,
};
use std::env;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const HEADER: &str = "VELA POLYBAR HANDOFF 1\n";
const STATE_FILE: &str = "polybar-handoff.state";
const POLYBARCTL_HEADER: &str = "VELA POLYBARCTL HANDOFF 1\n";
const POLYBARCTL_STATE_FILE: &str = "polybarctl-handoff.state";
const MAX_STATE_BYTES: u64 = 2048;
const MAX_WINDOWS: usize = 32;
const MAX_CMD_BYTES: usize = 131_072;
const CMD_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HandoffState {
    pub(crate) session: String,
    pub(crate) windows: Vec<u32>,
}

impl HandoffState {
    pub(crate) fn encode(&self) -> Result<String, String> {
        validate_session_key(&self.session)?;
        if self.windows.is_empty() || self.windows.len() > MAX_WINDOWS {
            return Err("invalid Polybar handoff window count".into());
        }
        let mut seen = Vec::with_capacity(self.windows.len());
        let mut out = format!("{HEADER}{}\n", self.session);
        for &xid in &self.windows {
            if xid == 0 || seen.contains(&xid) {
                return Err("invalid or duplicate Polybar window ID".into());
            }
            seen.push(xid);
            out.push_str(&format!("0x{xid:x}\n"));
        }
        Ok(out)
    }

    pub(crate) fn decode(text: &str) -> Result<Self, String> {
        let mut lines = text
            .strip_prefix(HEADER)
            .and_then(|body| body.strip_suffix('\n'))
            .ok_or("invalid Polybar handoff state header")?
            .split('\n');
        let session = lines
            .next()
            .ok_or("missing session key in Polybar handoff state")?
            .to_owned();
        validate_session_key(&session)?;

        let mut windows = Vec::new();
        for line in lines {
            let xid = parse_xid(line).ok_or("invalid window ID in Polybar handoff state")?;
            if windows.contains(&xid) || windows.len() >= MAX_WINDOWS {
                return Err("duplicate or excessive window IDs in Polybar handoff state".into());
            }
            windows.push(xid);
        }
        if windows.is_empty() {
            return Err("Polybar handoff state contains no windows".into());
        }
        Ok(Self { session, windows })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SessionIdentity {
    Active(String),
    Headless { boot_id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SessionMatch {
    SameSession,
    StaleSession,
    HeadlessSameBoot,
}

impl SessionIdentity {
    fn compare(&self, recorded: &str) -> SessionMatch {
        match self {
            Self::Active(current) => {
                if recorded == current {
                    SessionMatch::SameSession
                } else {
                    SessionMatch::StaleSession
                }
            }
            Self::Headless { boot_id } => {
                let recorded_boot = recorded.split(' ').next().unwrap_or_default();
                if !recorded_boot.is_empty() && recorded_boot != boot_id {
                    SessionMatch::StaleSession
                } else {
                    SessionMatch::HeadlessSameBoot
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HandoffOutcome {
    Hidden(usize),
    AlreadyHidden(usize),
    NoneFound,
    Restored { shown: usize, skipped: usize },
    AlreadyClear,
    ClearedStale,
}

pub(crate) trait HandoffHost {
    fn session_identity(&self) -> Result<SessionIdentity, String>;
    fn discover_mapped_polybar_windows(&self) -> Result<Vec<u32>, String>;
    fn hide_window(&mut self, xid: u32) -> Result<(), String>;
    /// Show a previously hidden Polybar window.
    /// Returns `Ok(true)` if shown, `Ok(false)` if the window no longer exists or is no longer Polybar.
    fn show_window(&mut self, xid: u32) -> Result<bool, String>;
    fn read_state(&self) -> Result<Option<HandoffState>, String>;
    fn write_state(&mut self, state: &HandoffState) -> Result<(), String>;
    fn remove_state(&mut self) -> Result<(), String>;
}

pub(crate) fn hide_polybar(host: &mut impl HandoffHost) -> Result<HandoffOutcome, String> {
    let identity = host.session_identity()?;
    let existing = host.read_state()?;

    let session = match identity {
        SessionIdentity::Headless { ref boot_id } => {
            if let Some(saved) = existing {
                if matches!(
                    SessionIdentity::Headless {
                        boot_id: boot_id.clone()
                    }
                    .compare(&saved.session),
                    SessionMatch::StaleSession
                ) {
                    host.remove_state()?;
                }
            }
            return Ok(HandoffOutcome::NoneFound);
        }
        SessionIdentity::Active(current) => {
            if let Some(saved) = existing {
                if saved.session == current {
                    return Ok(HandoffOutcome::AlreadyHidden(saved.windows.len()));
                }
                // Stale state from a previous boot or X session: clear before fresh discovery.
                host.remove_state()?;
            }
            current
        }
    };

    let discovered = deduplicate_windows(host.discover_mapped_polybar_windows()?);
    if discovered.is_empty() {
        return Ok(HandoffOutcome::NoneFound);
    }

    let state = HandoffState {
        session,
        windows: discovered.clone(),
    };
    host.write_state(&state)?;

    for (index, &xid) in discovered.iter().enumerate() {
        if let Err(error) = host.hide_window(xid) {
            if index == 0 {
                let _ = host.remove_state();
            }
            return Err(error);
        }
    }

    Ok(HandoffOutcome::Hidden(discovered.len()))
}

pub(crate) fn restore_polybar(host: &mut impl HandoffHost) -> Result<HandoffOutcome, String> {
    let Some(saved) = host.read_state()? else {
        return Ok(HandoffOutcome::AlreadyClear);
    };
    let identity = host.session_identity()?;
    match identity.compare(&saved.session) {
        SessionMatch::StaleSession => {
            host.remove_state()?;
            Ok(HandoffOutcome::ClearedStale)
        }
        SessionMatch::HeadlessSameBoot => Err(
            "cannot restore hidden Polybar windows from the current boot without a local DISPLAY"
                .into(),
        ),
        SessionMatch::SameSession => {
            let mut shown = 0usize;
            let mut skipped = 0usize;
            for &xid in &saved.windows {
                if host.show_window(xid)? {
                    shown += 1;
                } else {
                    skipped += 1;
                }
            }
            host.remove_state()?;
            Ok(HandoffOutcome::Restored { shown, skipped })
        }
    }
}

pub(crate) fn recover_polybar(
    host: &mut impl HandoffHost,
    eww_daemon_running: bool,
) -> Result<HandoffOutcome, String> {
    let Some(saved) = host.read_state()? else {
        return Ok(HandoffOutcome::AlreadyClear);
    };
    let identity = host.session_identity()?;
    match identity.compare(&saved.session) {
        SessionMatch::StaleSession => {
            host.remove_state()?;
            Ok(HandoffOutcome::ClearedStale)
        }
        SessionMatch::SameSession if eww_daemon_running => {
            Ok(HandoffOutcome::AlreadyHidden(saved.windows.len()))
        }
        SessionMatch::HeadlessSameBoot if eww_daemon_running => {
            Ok(HandoffOutcome::AlreadyHidden(saved.windows.len()))
        }
        SessionMatch::SameSession | SessionMatch::HeadlessSameBoot => restore_polybar(host),
    }
}

pub(crate) fn state_exists(vela_dir: &Path) -> bool {
    std::fs::symlink_metadata(vela_dir.join(STATE_FILE)).is_ok()
}

pub(crate) fn polybarctl_state_exists(vela_dir: &Path) -> bool {
    std::fs::symlink_metadata(vela_dir.join(POLYBARCTL_STATE_FILE)).is_ok()
}

pub(crate) fn polybarctl_path(home: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = home.join(".local/bin/polybarctl");
    let meta = std::fs::metadata(&path).ok()?;
    if meta.is_file() && (meta.permissions().mode() & 0o111 != 0) {
        Some(path)
    } else {
        None
    }
}

fn current_uid_string() -> Option<String> {
    let out = run_bounded("id", &["-u"]).ok()??;
    if !out.status.success() {
        return None;
    }
    let uid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if uid.is_empty() || !uid.bytes().all(|b| b.is_ascii_digit()) {
        None
    } else {
        Some(uid)
    }
}

fn is_real_user_live_session(home: &Path) -> bool {
    let Some(env_home) = env::var_os("HOME").map(PathBuf::from) else {
        return false;
    };
    if env_home != home {
        return false;
    }
    let Some(display) = env::var("DISPLAY").ok() else {
        return false;
    };
    let Some(rest) = display.strip_prefix(':') else {
        return false;
    };
    let num = rest.split('.').next().unwrap_or("");
    !num.is_empty()
        && num.bytes().all(|b| b.is_ascii_digit())
        && Path::new("/tmp/.X11-unix").join(format!("X{num}")).exists()
}

fn polybar_running_for_uid(uid: &str) -> bool {
    run_bounded("pgrep", &["-u", uid, "-x", "polybar"])
        .ok()
        .flatten()
        .is_some_and(|out| out.status.success())
}

fn sync_polybarctl_mode_expanded(home: &Path) {
    let cache = home.join(".cache");
    if cache.is_dir() {
        let _ = std::fs::write(cache.join("bspwm-polybar-mode"), "expanded\n");
    }
}

fn ensure_live_polybar_stopped(home: &Path, ctl_str: &str, already_ran_expand: bool) {
    if !is_real_user_live_session(home) {
        return;
    }
    let Some(uid) = current_uid_string() else {
        return;
    };
    if !polybar_running_for_uid(&uid) {
        return;
    }
    if !already_ran_expand {
        let _ = run_bounded(ctl_str, &["expand"]);
    }
    if polybar_running_for_uid(&uid) {
        let _ = run_bounded("pkill", &["-u", &uid, "-x", "polybar"]);
        for _ in 0..10 {
            if !polybar_running_for_uid(&uid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        sync_polybarctl_mode_expanded(home);
    }
}

pub(crate) fn hide_via_polybarctl(home: &Path, vela_dir: &Path) -> Result<bool, String> {
    let Some(ctl) = polybarctl_path(home) else {
        return Ok(false);
    };
    let ctl_str = ctl
        .to_str()
        .ok_or("polybarctl path must be valid UTF-8")?;
    if polybarctl_state_exists(vela_dir) {
        ensure_live_polybar_stopped(home, ctl_str, false);
        return Ok(true);
    }
    let Some(out) = run_bounded(ctl_str, &["expand"])? else {
        return Ok(false);
    };
    if !out.status.success() {
        return Err(format!("polybarctl expand failed: {}", out.status));
    }
    ensure_live_polybar_stopped(home, ctl_str, true);
    write_private_file(
        vela_dir,
        POLYBARCTL_STATE_FILE,
        &format!("{POLYBARCTL_HEADER}expanded\n"),
    )?;
    Ok(true)
}

pub(crate) fn restore_via_polybarctl(home: &Path, vela_dir: &Path) -> Result<bool, String> {
    if !polybarctl_state_exists(vela_dir) {
        return Ok(false);
    }
    let _ = read_private_file(vela_dir, POLYBARCTL_STATE_FILE, 256)?;
    let mut restored = false;
    if let Some(ctl) = polybarctl_path(home) {
        if let Some(ctl_str) = ctl.to_str() {
            if let Some(out) = run_bounded(ctl_str, &["on"])? {
                if !out.status.success() {
                    return Err(format!("polybarctl on failed: {}", out.status));
                }
                restored = true;
            }
        }
    }
    remove_private_file(vela_dir, POLYBARCTL_STATE_FILE)?;
    Ok(restored)
}

pub(crate) fn hidden_windows_for_current_session(vela_dir: &Path) -> Vec<u32> {
    let host = DesktopHandoff {
        vela_dir: vela_dir.to_path_buf(),
    };
    let Ok(Some(saved)) = host.read_state() else {
        return Vec::new();
    };
    let Ok(identity) = host.session_identity() else {
        return Vec::new();
    };
    match identity.compare(&saved.session) {
        SessionMatch::SameSession | SessionMatch::HeadlessSameBoot => saved.windows,
        SessionMatch::StaleSession => Vec::new(),
    }
}

pub(crate) fn hide_desktop() -> Result<HandoffOutcome, String> {
    let mut host = DesktopHandoff::open()?;
    hide_polybar(&mut host)
}

pub(crate) fn restore_desktop() -> Result<HandoffOutcome, String> {
    let mut host = DesktopHandoff::open()?;
    restore_polybar(&mut host)
}

pub(crate) fn recover_desktop(eww_daemon_running: bool) -> Result<HandoffOutcome, String> {
    let mut host = DesktopHandoff::open()?;
    if !state_exists(&host.vela_dir) {
        return Ok(HandoffOutcome::AlreadyClear);
    }
    recover_polybar(&mut host, eww_daemon_running)
}

fn validate_session_key(session: &str) -> Result<(), String> {
    let parts: Vec<&str> = session.split(' ').collect();
    if parts.len() != 3 {
        return Err("invalid session key in Polybar handoff state".into());
    }
    let (boot, display, socket) = (parts[0], parts[1], parts[2]);
    if boot.is_empty()
        || !display.starts_with(':')
        || display.len() > 32
        || socket.len() > 128
        || boot
            .bytes()
            .chain(display.bytes())
            .chain(socket.bytes())
            .any(|b| !b.is_ascii_graphic())
    {
        return Err("invalid session key in Polybar handoff state".into());
    }
    Ok(())
}

fn deduplicate_windows(input: Vec<u32>) -> Vec<u32> {
    let mut out = Vec::new();
    for xid in input {
        if xid == 0 || out.contains(&xid) {
            continue;
        }
        if out.len() >= MAX_WINDOWS {
            break;
        }
        out.push(xid);
    }
    out
}

fn parse_xid(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))?;
    u32::from_str_radix(hex, 16).ok().filter(|&id| id > 0)
}

fn is_polybar_wm_class(props: &str) -> bool {
    for line in props.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("WM_CLASS(STRING)") {
            if rest.trim_start().strip_prefix('=').map(str::trim)
                == Some("\"polybar\", \"Polybar\"")
            {
                return true;
            }
        }
    }
    false
}

pub(crate) fn is_xwininfo_mapped(info: &str) -> Option<bool> {
    for line in info.lines() {
        if let Some(value) = line.trim_start().strip_prefix("Map State:") {
            return match value.trim() {
                "IsViewable" => Some(true),
                "IsUnMapped" | "IsUnviewable" => Some(false),
                _ => None,
            };
        }
    }
    None
}

pub(crate) fn is_wm_state_unmapped(props: &str) -> bool {
    props.lines().any(|line| {
        let trimmed = line.trim();
        trimmed == "window state: Withdrawn" || trimmed == "window state: Iconic"
    })
}

struct CommandOutput {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn run_bounded(tool: &str, args: &[&str]) -> Result<Option<CommandOutput>, String> {
    let mut child = match Command::new(tool)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot run {tool}: {e}")),
    };

    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout
            .by_ref()
            .take(MAX_CMD_BYTES as u64 + 1)
            .read_to_end(&mut buf);
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.by_ref().take(4096).read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + CMD_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(format!("{tool} timed out"));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(format!("cannot wait for {tool}: {e}"));
            }
        }
    };

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    if stdout.len() > MAX_CMD_BYTES {
        return Err(format!("{tool} output exceeded bounded limit"));
    }
    Ok(Some(CommandOutput {
        status,
        stdout,
        stderr,
    }))
}

pub(crate) struct DesktopHandoff {
    vela_dir: PathBuf,
}

impl DesktopHandoff {
    pub(crate) fn open() -> Result<Self, String> {
        Ok(Self {
            vela_dir: home_vela_dir()?,
        })
    }

    #[cfg(test)]
    fn with_dir(vela_dir: PathBuf) -> Self {
        Self { vela_dir }
    }

    fn verify_window_is_polybar(&self, xid: u32) -> Result<bool, String> {
        let hex = format!("0x{xid:x}");
        let Some(output) = run_bounded("xprop", &["-id", &hex, "WM_CLASS"])? else {
            return Ok(false);
        };
        if !output.status.success() {
            return Ok(false);
        }
        Ok(is_polybar_wm_class(&String::from_utf8_lossy(&output.stdout)))
    }

    fn verify_window_is_mapped(&self, xid: u32) -> Result<bool, String> {
        let hex = format!("0x{xid:x}");
        if let Some(info) = run_bounded("xwininfo", &["-id", &hex, "-stats"])? {
            if !info.status.success() {
                return Ok(false);
            }
            return Ok(is_xwininfo_mapped(&String::from_utf8_lossy(&info.stdout)).unwrap_or(false));
        }
        // Fallback when xwininfo is absent: consult WM_STATE via xprop.
        if let Some(props) = run_bounded("xprop", &["-id", &hex, "WM_STATE"])? {
            if !props.status.success() {
                return Ok(false);
            }
            return Ok(!is_wm_state_unmapped(&String::from_utf8_lossy(&props.stdout)));
        }
        Ok(true)
    }
}

impl HandoffHost for DesktopHandoff {
    fn session_identity(&self) -> Result<SessionIdentity, String> {
        let boot = current_boot_id()?;
        let display = match env::var("DISPLAY") {
            Ok(val) if !val.is_empty() => val,
            _ => return Ok(SessionIdentity::Headless { boot_id: boot }),
        };
        let socket = match env::var("BSPWM_SOCKET") {
            Ok(socket) => socket,
            Err(env::VarError::NotPresent) => String::new(),
            Err(_) => return Err("unsupported BSPWM_SOCKET for Polybar handoff".into()),
        };
        let key = format!("{boot} {display} {socket}");
        validate_session_key(&key)?;
        Ok(SessionIdentity::Active(key))
    }

    fn discover_mapped_polybar_windows(&self) -> Result<Vec<u32>, String> {
        let Some(output) = run_bounded("xdo", &["id", "-N", "Polybar"])? else {
            return Ok(Vec::new());
        };
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            if stdout.trim().is_empty()
                && (stderr.trim().is_empty()
                    || stderr.contains("Can't open display")
                    || stderr.contains("Cannot open display"))
            {
                return Ok(Vec::new());
            }
            return Err(format!("xdo id -N Polybar failed: {}", output.status));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut verified = Vec::new();
        for line in stdout.lines() {
            let Some(xid) = parse_xid(line) else {
                continue;
            };
            if verified.contains(&xid) || verified.len() >= MAX_WINDOWS {
                continue;
            }
            if !self.verify_window_is_polybar(xid)? {
                continue;
            }
            if !self.verify_window_is_mapped(xid)? {
                continue;
            }
            verified.push(xid);
        }
        Ok(verified)
    }

    fn hide_window(&mut self, xid: u32) -> Result<(), String> {
        let hex = format!("0x{xid:x}");
        let Some(output) = run_bounded("xdo", &["hide", &hex])? else {
            return Err("xdo is unavailable".into());
        };
        if !output.status.success() {
            return Err(format!("xdo hide {hex} failed: {}", output.status));
        }
        Ok(())
    }

    fn show_window(&mut self, xid: u32) -> Result<bool, String> {
        if !self.verify_window_is_polybar(xid)? {
            return Ok(false);
        }
        let hex = format!("0x{xid:x}");
        let Some(output) = run_bounded("xdo", &["show", &hex])? else {
            return Err("xdo is unavailable".into());
        };
        if !output.status.success() {
            // Window may have vanished between xprop verification and xdo show.
            return Ok(false);
        }
        Ok(true)
    }

    fn read_state(&self) -> Result<Option<HandoffState>, String> {
        read_private_file(&self.vela_dir, STATE_FILE, MAX_STATE_BYTES)?
            .map(|text| HandoffState::decode(&text))
            .transpose()
    }

    fn write_state(&mut self, state: &HandoffState) -> Result<(), String> {
        let encoded = state.encode()?;
        write_private_file(&self.vela_dir, STATE_FILE, &encoded)
    }

    fn remove_state(&mut self) -> Result<(), String> {
        remove_private_file(&self.vela_dir, STATE_FILE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::fs;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    struct FakeHandoff {
        identity: SessionIdentity,
        discovered: Vec<u32>,
        existing_on_show: BTreeSet<u32>,
        saved: Option<HandoffState>,
        hidden_calls: Vec<u32>,
        shown_calls: Vec<u32>,
        writes: usize,
        removals: usize,
    }

    impl FakeHandoff {
        fn active(session: &str, windows: &[u32]) -> Self {
            Self {
                identity: SessionIdentity::Active(session.into()),
                discovered: windows.to_vec(),
                existing_on_show: windows.iter().copied().collect(),
                saved: None,
                hidden_calls: Vec::new(),
                shown_calls: Vec::new(),
                writes: 0,
                removals: 0,
            }
        }
    }

    impl HandoffHost for FakeHandoff {
        fn session_identity(&self) -> Result<SessionIdentity, String> {
            Ok(self.identity.clone())
        }

        fn discover_mapped_polybar_windows(&self) -> Result<Vec<u32>, String> {
            Ok(self.discovered.clone())
        }

        fn hide_window(&mut self, xid: u32) -> Result<(), String> {
            self.hidden_calls.push(xid);
            Ok(())
        }

        fn show_window(&mut self, xid: u32) -> Result<bool, String> {
            self.shown_calls.push(xid);
            Ok(self.existing_on_show.contains(&xid))
        }

        fn read_state(&self) -> Result<Option<HandoffState>, String> {
            Ok(self.saved.clone())
        }

        fn write_state(&mut self, state: &HandoffState) -> Result<(), String> {
            self.saved = Some(state.clone());
            self.writes += 1;
            Ok(())
        }

        fn remove_state(&mut self) -> Result<(), String> {
            self.saved = None;
            self.removals += 1;
            Ok(())
        }
    }

    #[test]
    fn state_encoding_roundtrips_arbitrary_counts_and_rejects_malformed_records() {
        let single = HandoffState {
            session: "boot-1 :0 ".into(),
            windows: vec![0x200001],
        };
        let encoded = single.encode().unwrap();
        assert_eq!(encoded, "VELA POLYBAR HANDOFF 1\nboot-1 :0 \n0x200001\n");
        assert_eq!(HandoffState::decode(&encoded).unwrap(), single);

        let seven = HandoffState {
            session: "boot-1 :0 /tmp/bspwm_0_0-socket".into(),
            windows: (1..=7).map(|i| 0x400000 + i).collect(),
        };
        assert_eq!(HandoffState::decode(&seven.encode().unwrap()).unwrap(), seven);

        for bad in [
            "VELA POLYBAR HANDOFF 2\nboot-1 :0 \n0x200001\n".to_owned(),
            "VELA POLYBAR HANDOFF 1\nboot-1 :0 \n".to_owned(),
            "VELA POLYBAR HANDOFF 1\nboot-1 :0 \n0x200001\n0x200001\n".to_owned(),
            "VELA POLYBAR HANDOFF 1\nboot-1 :0 \n0x0\n".to_owned(),
            "VELA POLYBAR HANDOFF 1\nboot-1 display \n0x200001\n".to_owned(),
            "VELA POLYBAR HANDOFF 1\nboot-1 :0 \n0x200001".to_owned(),
        ] {
            assert!(HandoffState::decode(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn hide_is_idempotent_for_current_session_and_preserves_original_window_list() {
        let mut host = FakeHandoff::active("boot-a :0 ", &[0x1001, 0x1002, 0x1003, 0x1002]);
        assert_eq!(hide_polybar(&mut host).unwrap(), HandoffOutcome::Hidden(3));
        assert_eq!(host.hidden_calls, vec![0x1001, 0x1002, 0x1003]);
        assert_eq!(host.writes, 1);
        assert_eq!(
            host.saved.as_ref().unwrap().windows,
            vec![0x1001, 0x1002, 0x1003]
        );

        // Even if discovery now returns 0 windows (because they are hidden),
        // repeated hide is an idempotent no-op preserving the original window list.
        host.discovered.clear();
        assert_eq!(
            hide_polybar(&mut host).unwrap(),
            HandoffOutcome::AlreadyHidden(3)
        );
        assert_eq!(host.hidden_calls, vec![0x1001, 0x1002, 0x1003]);
        assert_eq!(host.writes, 1);
        assert_eq!(
            host.saved.as_ref().unwrap().windows,
            vec![0x1001, 0x1002, 0x1003]
        );
    }

    #[test]
    fn hide_overwrites_stale_previous_session_and_handles_zero_windows_or_headless() {
        let mut host = FakeHandoff::active("boot-new :0 ", &[0x5001]);
        host.saved = Some(HandoffState {
            session: "boot-old :0 ".into(),
            windows: vec![0x1111, 0x2222],
        });
        assert_eq!(hide_polybar(&mut host).unwrap(), HandoffOutcome::Hidden(1));
        assert_eq!(host.removals, 1);
        assert_eq!(host.saved.as_ref().unwrap().session, "boot-new :0 ");
        assert_eq!(host.saved.as_ref().unwrap().windows, vec![0x5001]);

        let mut empty = FakeHandoff::active("boot-new :0 ", &[]);
        assert_eq!(hide_polybar(&mut empty).unwrap(), HandoffOutcome::NoneFound);
        assert!(empty.saved.is_none());

        let mut headless = FakeHandoff::active("boot-new :0 ", &[0x5001]);
        headless.identity = SessionIdentity::Headless {
            boot_id: "boot-new".into(),
        };
        assert_eq!(
            hide_polybar(&mut headless).unwrap(),
            HandoffOutcome::NoneFound
        );
        assert!(headless.hidden_calls.is_empty());
        assert!(headless.saved.is_none());
    }

    #[test]
    fn restore_skips_gone_windows_and_clears_stale_without_touching_x11() {
        let mut host = FakeHandoff::active("boot-a :0 ", &[0x2001, 0x2002, 0x2003]);
        assert_eq!(restore_polybar(&mut host).unwrap(), HandoffOutcome::AlreadyClear);

        assert_eq!(hide_polybar(&mut host).unwrap(), HandoffOutcome::Hidden(3));
        // Simulate 0x2002 exiting while hidden.
        host.existing_on_show.remove(&0x2002);
        assert_eq!(
            restore_polybar(&mut host).unwrap(),
            HandoffOutcome::Restored {
                shown: 2,
                skipped: 1
            }
        );
        assert!(host.saved.is_none());
        assert_eq!(host.shown_calls, vec![0x2001, 0x2002, 0x2003]);

        // Stale state from previous boot/session is deleted without calling show_window.
        let mut stale = FakeHandoff::active("boot-b :0 ", &[]);
        stale.saved = Some(HandoffState {
            session: "boot-a :0 ".into(),
            windows: vec![0x2001, 0x2002],
        });
        assert_eq!(
            restore_polybar(&mut stale).unwrap(),
            HandoffOutcome::ClearedStale
        );
        assert!(stale.saved.is_none());
        assert!(stale.shown_calls.is_empty());

        // Headless recovery with different boot_id also clears stale state safely.
        let mut headless_stale = FakeHandoff::active("boot-b :0 ", &[]);
        headless_stale.identity = SessionIdentity::Headless {
            boot_id: "boot-b".into(),
        };
        headless_stale.saved = Some(HandoffState {
            session: "boot-a :0 ".into(),
            windows: vec![0x2001],
        });
        assert_eq!(
            restore_polybar(&mut headless_stale).unwrap(),
            HandoffOutcome::ClearedStale
        );
        assert!(headless_stale.saved.is_none());
        assert!(headless_stale.shown_calls.is_empty());
    }

    #[test]
    fn recover_preserves_active_handoff_while_eww_is_live_and_restores_orphaned() {
        let mut host = FakeHandoff::active("boot-a :0 ", &[0x3001, 0x3002]);
        hide_polybar(&mut host).unwrap();

        // Live Eww daemon running: preserve current-session handoff.
        assert_eq!(
            recover_polybar(&mut host, true).unwrap(),
            HandoffOutcome::AlreadyHidden(2)
        );
        assert!(host.saved.is_some());
        assert!(host.shown_calls.is_empty());

        // Eww not running (orphaned): restore hidden Polybar windows.
        assert_eq!(
            recover_polybar(&mut host, false).unwrap(),
            HandoffOutcome::Restored {
                shown: 2,
                skipped: 0
            }
        );
        assert!(host.saved.is_none());
    }

    #[test]
    fn desktop_handoff_writes_private_atomic_state_with_strict_modes() {
        let root = env::temp_dir().join(format!(
            "vela-polybar-handoff-mode-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let vela_dir = root.join(".vela");
        let mut desktop = DesktopHandoff::with_dir(vela_dir.clone());

        let state = HandoffState {
            session: "boot-1 :0 ".into(),
            windows: vec![0x100001, 0x100002],
        };
        desktop.write_state(&state).unwrap();
        assert_eq!(
            fs::symlink_metadata(&vela_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let file = vela_dir.join(STATE_FILE);
        assert_eq!(
            fs::symlink_metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(desktop.read_state().unwrap(), Some(state));
        desktop.remove_state().unwrap();
        assert!(!file.exists());
        assert_eq!(desktop.read_state().unwrap(), None);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parsers_validate_wm_class_and_map_state_strictly() {
        assert!(is_polybar_wm_class(
            "WM_CLASS(STRING) = \"polybar\", \"Polybar\"\n"
        ));
        assert!(!is_polybar_wm_class(
            "WM_CLASS(STRING) = \"kitty\", \"kitty\"\n"
        ));
        assert_eq!(
            is_xwininfo_mapped("  Map State: IsViewable\n"),
            Some(true)
        );
        assert_eq!(
            is_xwininfo_mapped("  Map State: IsUnMapped\n"),
            Some(false)
        );
        assert_eq!(
            is_xwininfo_mapped("  Map State: IsUnviewable\n"),
            Some(false)
        );
        assert_eq!(is_xwininfo_mapped("unrelated output\n"), None);
        assert!(is_wm_state_unmapped("WM_STATE(WM_STATE):\n\t\twindow state: Withdrawn\n"));
        assert!(!is_wm_state_unmapped("WM_STATE(WM_STATE):\n\t\twindow state: Normal\n"));
    }

    #[test]
    fn polybarctl_handoff_runs_expand_idempotently_and_restores_on() {
        let root = env::temp_dir().join(format!(
            "vela-polybarctl-handoff-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let vela_dir = root.join(".vela");

        // Absent polybarctl returns Ok(false) cleanly.
        assert!(!hide_via_polybarctl(&root, &vela_dir).unwrap());
        assert!(!polybarctl_state_exists(&vela_dir));

        let local_bin = root.join(".local/bin");
        fs::create_dir_all(&local_bin).unwrap();
        let log = root.join("ctl.log");
        let ctl = local_bin.join("polybarctl");
        fs::write(
            &ctl,
            format!("#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\n", log.display()),
        )
        .unwrap();
        fs::set_permissions(&ctl, fs::Permissions::from_mode(0o700)).unwrap();

        // First hide runs expand and writes private state.
        assert!(hide_via_polybarctl(&root, &vela_dir).unwrap());
        assert!(polybarctl_state_exists(&vela_dir));
        assert_eq!(fs::read_to_string(&log).unwrap(), "expand\n");

        // Second hide is idempotent (no duplicate expand call).
        assert!(hide_via_polybarctl(&root, &vela_dir).unwrap());
        assert_eq!(fs::read_to_string(&log).unwrap(), "expand\n");

        // Restore runs `on` and removes state.
        assert!(restore_via_polybarctl(&root, &vela_dir).unwrap());
        assert!(!polybarctl_state_exists(&vela_dir));
        assert_eq!(fs::read_to_string(&log).unwrap(), "expand\non\n");

        // Second restore is a no-op.
        assert!(!restore_via_polybarctl(&root, &vela_dir).unwrap());
        let _ = fs::remove_dir_all(&root);
    }
}
