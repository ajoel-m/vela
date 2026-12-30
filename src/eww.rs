pub(crate) mod render;

use crate::padding::{
    ensure_private_vela_dir, home_vela_dir, read_private_file, remove_private_file,
    write_private_executable, write_private_file,
};
use crate::studio::indicators::{self, Reading};
use crate::studio::recipe::{Edge, Item, Mode, Motion, Recipe, ResolvedBackend};
use crate::theme::{self, Palette};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const STATE_HEADER: &str = "VELA EWW 1\n";
const STATE_FILE: &str = "state";
const MAX_STATE_BYTES: u64 = 512;
pub(crate) const BAR_EDGE_PREF_FILE: &str = "bar-edge.pref";
const MAX_PREF_BYTES: u64 = 64;
const CMD_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct EwwState {
    pub(crate) bar_window: Option<String>,
    pub(crate) widget_open: bool,
}

impl EwwState {
    pub(crate) fn encode(&self) -> Result<String, String> {
        let bar = match self.bar_window.as_deref() {
            None => "none",
            Some(win) if render::BAR_WINDOWS.contains(&win) => win,
            Some(_) => return Err("invalid managed Eww bar window in state".into()),
        };
        let widget = if self.widget_open { "open" } else { "closed" };
        Ok(format!("{STATE_HEADER}bar={bar}\nwidget={widget}\n"))
    }

    pub(crate) fn decode(text: &str) -> Result<Self, String> {
        let mut lines = text
            .strip_prefix(STATE_HEADER)
            .and_then(|body| body.strip_suffix('\n'))
            .ok_or("invalid Eww state header")?
            .split('\n');
        let mut field = |key| {
            lines
                .next()
                .and_then(|line| line.split_once('='))
                .filter(|(actual, _)| *actual == key)
                .map(|(_, value)| value)
                .ok_or_else(|| format!("expected Eww state field {key}"))
        };
        let bar_window = match field("bar")? {
            "none" => None,
            win if render::BAR_WINDOWS.contains(&win) => Some(win.to_owned()),
            _ => return Err("invalid managed Eww bar window in state".into()),
        };
        let widget_open = match field("widget")? {
            "open" => true,
            "closed" => false,
            _ => return Err("invalid Eww widget state".into()),
        };
        if lines.next().is_some() {
            return Err("unexpected trailing data in Eww state".into());
        }
        Ok(Self {
            bar_window,
            widget_open,
        })
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct TelemetrySnapshot {
    pub(crate) time: String,
    pub(crate) date: String,
    pub(crate) battery: String,
    pub(crate) cpu: String,
    pub(crate) ram: String,
    pub(crate) brightness: String,
    pub(crate) wifi: String,
    pub(crate) volume: String,
    pub(crate) media_status: String,
    pub(crate) media_track: String,
}

impl TelemetrySnapshot {
    pub(crate) fn as_updates(&self) -> Vec<(&'static str, String)> {
        vec![
            ("w_time", self.time.clone()),
            ("w_date", self.date.clone()),
            ("w_battery", self.battery.clone()),
            ("w_cpu", self.cpu.clone()),
            ("w_ram", self.ram.clone()),
            ("w_brightness", self.brightness.clone()),
            ("w_wifi", self.wifi.clone()),
            ("w_volume", self.volume.clone()),
            ("w_media_status", self.media_status.clone()),
            ("w_media_track", self.media_track.clone()),
        ]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BarOutcome {
    Started(&'static str),
    Stopped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WidgetOutcome {
    Opened,
    Closed,
}

pub(crate) trait EwwHost {
    fn config_dir(&self) -> &Path;
    fn write_config(
        &mut self,
        yuck: &str,
        scss: &str,
        scripts: &[render::RenderedScript],
    ) -> Result<(), String>;
    fn ping(&self) -> Result<bool, String>;
    fn start_daemon(&mut self) -> Result<(), String>;
    fn reload(&mut self) -> Result<(), String>;
    fn kill_daemon(&mut self) -> Result<(), String>;
    fn open_window(&mut self, window: &str) -> Result<(), String>;
    fn close_windows(&mut self, windows: &[&str]) -> Result<(), String>;
    fn close_all_windows(&mut self) -> Result<(), String>;
    fn update_vars(&mut self, vars: &[(&str, String)]) -> Result<(), String>;
    fn active_windows(&self) -> Result<Vec<String>, String>;
    fn read_state(&self) -> Result<Option<EwwState>, String>;
    fn write_state(&mut self, state: Option<&EwwState>) -> Result<(), String>;
    fn sample_telemetry(&self, recipe: &Recipe) -> TelemetrySnapshot;
    fn stop_pulse_wallpaper(&mut self);
    fn reset_monitor_paddings(&mut self);
    fn spawn_outside_watcher(&mut self, window: &str);
    fn sleep(&mut self, duration: Duration);
}

pub(crate) fn read_bar_edge_pref(vela_dir: &Path) -> Option<Edge> {
    let path = vela_dir.join(BAR_EDGE_PREF_FILE);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_PREF_BYTES {
        return None;
    }
    let text = fs::read_to_string(&path).ok()?;
    match text.trim() {
        "top" => Some(Edge::Top),
        "bottom" => Some(Edge::Bottom),
        "left" => Some(Edge::Left),
        "right" => Some(Edge::Right),
        "hidden" => Some(Edge::Hidden),
        _ => None,
    }
}

pub(crate) fn write_bar_edge_pref(vela_dir: &Path, edge: Edge) -> Result<(), String> {
    let token = match edge {
        Edge::Original | Edge::Top => "top",
        Edge::Bottom => "bottom",
        Edge::Left => "left",
        Edge::Right => "right",
        Edge::Hidden => "hidden",
    };
    write_private_file(vela_dir, BAR_EDGE_PREF_FILE, &format!("{token}\n"))
}

pub(crate) fn managed_dir(vela_dir: &Path) -> PathBuf {
    vela_dir.join("eww")
}

pub(crate) fn managed_dir_exists(vela_dir: &Path) -> bool {
    let dir = managed_dir(vela_dir);
    dir.join("eww.yuck").is_file() || dir.join(STATE_FILE).is_file()
}

pub(crate) fn state_exists(vela_dir: &Path) -> bool {
    fs::symlink_metadata(managed_dir(vela_dir).join(STATE_FILE)).is_ok()
}

#[allow(dead_code)]
pub(crate) fn bar_thickness(recipe: &Recipe) -> u32 {
    render::bar_thickness_px(recipe)
}

pub(crate) fn read_managed_state(vela_dir: &Path) -> Result<Option<EwwState>, String> {
    let dir = managed_dir(vela_dir);
    if !dir.is_dir() {
        return Ok(None);
    }
    read_private_file(&dir, STATE_FILE, MAX_STATE_BYTES)?
        .map(|text| EwwState::decode(&text))
        .transpose()
}

const ALL_MANAGED_WINDOWS: [&str; 7] = [
    render::BAR_WINDOWS[0],
    render::BAR_WINDOWS[1],
    render::BAR_WINDOWS[2],
    render::BAR_WINDOWS[3],
    render::WIDGET_WINDOW,
    render::POWER_WINDOW,
    render::SWITCHER_WINDOW,
];

fn is_managed_window(name: &str) -> bool {
    ALL_MANAGED_WINDOWS.contains(&name)
}

fn is_modal_window(name: &str) -> bool {
    name == render::WIDGET_WINDOW
        || name == render::POWER_WINDOW
        || name == render::SWITCHER_WINDOW
}

fn parse_managed_windows(output: &str) -> Vec<String> {
    let mut windows = Vec::new();
    for line in output.lines() {
        let name = match line.split_once(':') {
            Some((_, rhs)) => rhs.trim(),
            None => line.trim(),
        };
        if is_managed_window(name) && !windows.iter().any(|w| w == name) {
            windows.push(name.to_owned());
        }
    }
    windows
}

fn run_bounded_output(cmd: &mut Command, label: &str) -> Result<Output, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            "eww is not installed or not in PATH; install eww 0.6.0 with X11 support".into()
        } else {
            format!("cannot start {label}: {e}")
        }
    })?;
    let deadline = Instant::now() + CMD_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                return child
                    .wait_with_output()
                    .map_err(|e| format!("cannot collect output from {label}: {e}"));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("{label} timed out"));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(format!("cannot wait for {label}: {e}")),
        }
    }
}

fn run_bounded_status(cmd: &mut Command, label: &str) -> Result<bool, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            "eww is not installed or not in PATH; install eww 0.6.0 with X11 support".into()
        } else {
            format!("cannot start {label}: {e}")
        }
    })?;
    let deadline = Instant::now() + CMD_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.success()),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("{label} timed out"));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(format!("cannot wait for {label}: {e}")),
        }
    }
}

pub(crate) fn managed_active_bar_windows(vela_dir: &Path) -> Vec<String> {
    let dir = managed_dir(vela_dir);
    let mut cmd = Command::new(resolve_eww_bin());
    cmd.arg("-c").arg(&dir).arg("active-windows");
    if let Ok(output) = run_bounded_output(&mut cmd, "eww active-windows") {
        if output.status.success() {
            let live: Vec<String> = parse_managed_windows(&String::from_utf8_lossy(&output.stdout))
                .into_iter()
                .filter(|w| render::BAR_WINDOWS.contains(&w.as_str()))
                .collect();
            if !live.is_empty() {
                return live;
            }
            return Vec::new();
        }
    }
    read_managed_state(vela_dir)
        .ok()
        .flatten()
        .and_then(|s| s.bar_window)
        .into_iter()
        .collect()
}

pub(crate) fn managed_close_windows(vela_dir: &Path, windows: &[String]) {
    let valid: Vec<&str> = windows
        .iter()
        .map(String::as_str)
        .filter(|w| is_managed_window(w))
        .collect();
    if valid.is_empty() {
        return;
    }
    let dir = managed_dir(vela_dir);
    let mut cmd = Command::new(resolve_eww_bin());
    cmd.arg("-c").arg(&dir).arg("close").args(&valid);
    let _ = run_bounded_status(&mut cmd, "eww close");
}

pub(crate) fn managed_open_windows(vela_dir: &Path, windows: &[String]) {
    let dir = managed_dir(vela_dir);
    let bin = resolve_eww_bin();
    for win in windows {
        if is_managed_window(win) {
            let mut cmd = Command::new(&bin);
            cmd.arg("-c").arg(&dir).args(["open", win]);
            let _ = run_bounded_status(&mut cmd, "eww open");
        }
    }
}

pub(crate) fn stop_pulse_wallpaper_in(vela_dir: &Path) {
    let dir = managed_dir(vela_dir);
    if !dir.join("pulse.pid").exists() && !dir.join("pulse.name").exists() {
        return;
    }
    let script = dir.join("scripts/pulse_wallpaper.py");
    if !is_executable_file(&script) {
        return;
    }
    let mut cmd = Command::new(&script);
    cmd.arg("stop");
    let _ = run_bounded_status(&mut cmd, "pulse_wallpaper.py stop");
}

pub(crate) fn start_pulse_wallpaper_in(vela_dir: &Path, name: &str) {
    if !env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) {
        return;
    }
    let path_env = env::var_os("PATH");
    if !command_in_path_with("mpv", path_env.as_deref())
        || !command_in_path_with("python3", path_env.as_deref())
    {
        return;
    }
    let video = crate::resources::bundled_wallpapers_dir().join(format!("{name}-pulse.mp4"));
    if !video.is_file() {
        return;
    }
    let script = managed_dir(vela_dir).join("scripts/pulse_wallpaper.py");
    if !is_executable_file(&script) {
        return;
    }
    let mut cmd = Command::new(&script);
    cmd.args(["start", name, "--keep-static"]);
    let _ = run_bounded_status(&mut cmd, "pulse_wallpaper.py start");
}

pub(crate) struct ProcessEwwHost {
    vela_dir: PathBuf,
    eww_dir: PathBuf,
    eww_bin: String,
}

impl ProcessEwwHost {
    pub(crate) fn open() -> Result<Self, String> {
        let vela_dir = home_vela_dir()?;
        let eww_dir = managed_dir(&vela_dir);
        let eww_bin = resolve_eww_bin();
        Ok(Self {
            vela_dir,
            eww_dir,
            eww_bin,
        })
    }

    fn ensure_dirs(&self) -> Result<(), String> {
        ensure_private_vela_dir(&self.vela_dir, true)?;
        ensure_private_vela_dir(&self.eww_dir, true)?;
        ensure_private_vela_dir(&self.eww_dir.join("scripts"), true)?;
        Ok(())
    }

    fn eww_cmd(&self) -> Command {
        let mut cmd = Command::new(&self.eww_bin);
        cmd.arg("-c").arg(&self.eww_dir);
        cmd
    }

    fn current_uid() -> Option<u32> {
        use std::os::unix::fs::MetadataExt;
        fs::metadata("/proc/self").ok().map(|m| m.uid())
    }

    fn stale_eww_daemon_pids(&self) -> Vec<u32> {
        use std::os::unix::fs::MetadataExt;
        let Some(my_uid) = Self::current_uid() else {
            return Vec::new();
        };
        let Some(dir_str) = self.eww_dir.to_str() else {
            return Vec::new();
        };
        let my_pid = std::process::id();
        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        let mut pids = Vec::new();
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(pid) = name.parse::<u32>() else {
                continue;
            };
            if pid == my_pid {
                continue;
            }
            let proc_dir = entry.path();
            let Ok(meta) = fs::metadata(&proc_dir) else {
                continue;
            };
            if meta.uid() != my_uid {
                continue;
            }
            let Ok(cmdline) = fs::read(proc_dir.join("cmdline")) else {
                continue;
            };
            let parts: Vec<&[u8]> = cmdline
                .split(|&b| b == 0)
                .filter(|p| !p.is_empty())
                .collect();
            let Some(argv0) = parts.first() else {
                continue;
            };
            let argv0_str = String::from_utf8_lossy(argv0);
            let base = Path::new(argv0_str.as_ref())
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if base != "eww" {
                continue;
            }
            let matches_dir = parts
                .iter()
                .any(|arg| String::from_utf8_lossy(arg) == dir_str);
            let is_daemon = parts.iter().any(|arg| *arg == b"daemon");
            if matches_dir && is_daemon {
                pids.push(pid);
            }
        }
        pids
    }

    fn reap_stale_eww_daemons(&self) {
        let pids = self.stale_eww_daemon_pids();
        if pids.is_empty() {
            return;
        }
        for pid in &pids {
            let mut cmd = Command::new("kill");
            cmd.args(["-TERM", &pid.to_string()]);
            let _ = run_bounded_status(&mut cmd, "kill -TERM eww");
        }
        for _ in 0..8 {
            if self.stale_eww_daemon_pids().is_empty() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        for pid in self.stale_eww_daemon_pids() {
            let mut cmd = Command::new("kill");
            cmd.args(["-KILL", &pid.to_string()]);
            let _ = run_bounded_status(&mut cmd, "kill -KILL eww");
        }
        thread::sleep(Duration::from_millis(40));
    }
}

impl EwwHost for ProcessEwwHost {
    fn config_dir(&self) -> &Path {
        &self.eww_dir
    }

    fn write_config(
        &mut self,
        yuck: &str,
        scss: &str,
        scripts: &[render::RenderedScript],
    ) -> Result<(), String> {
        self.ensure_dirs()?;
        write_private_file(&self.eww_dir, "eww.yuck", yuck)?;
        write_private_file(&self.eww_dir, "eww.scss", scss)?;
        let scripts_dir = self.eww_dir.join("scripts");
        for script in scripts {
            write_private_executable(&scripts_dir, script.name, &script.contents)?;
        }
        Ok(())
    }

    fn ping(&self) -> Result<bool, String> {
        let mut cmd = self.eww_cmd();
        cmd.arg("ping");
        run_bounded_status(&mut cmd, "eww ping")
    }

    fn start_daemon(&mut self) -> Result<(), String> {
        self.reap_stale_eww_daemons();
        let mut cmd = self.eww_cmd();
        cmd.arg("daemon");
        if !run_bounded_status(&mut cmd, "eww daemon")? {
            return Err("eww daemon failed to start".into());
        }
        // Wait briefly for the IPC socket to accept ping so subsequent commands never spawn a second daemon.
        for _ in 0..30 {
            if self.ping().unwrap_or(false) {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn reload(&mut self) -> Result<(), String> {
        let mut cmd = self.eww_cmd();
        cmd.arg("reload");
        if !run_bounded_status(&mut cmd, "eww reload")? {
            return Err("eww reload failed".into());
        }
        Ok(())
    }

    fn kill_daemon(&mut self) -> Result<(), String> {
        let mut cmd = self.eww_cmd();
        cmd.arg("kill");
        let _ = run_bounded_status(&mut cmd, "eww kill")?;
        thread::sleep(Duration::from_millis(80));
        self.reap_stale_eww_daemons();
        Ok(())
    }

    fn open_window(&mut self, window: &str) -> Result<(), String> {
        if !is_managed_window(window) {
            return Err(format!("refusing to open unmanaged Eww window: {window}"));
        }
        let mut cmd = self.eww_cmd();
        cmd.args(["open", window]);
        if !run_bounded_status(&mut cmd, "eww open")? {
            return Err(format!("eww open {window} failed"));
        }
        Ok(())
    }

    fn close_windows(&mut self, windows: &[&str]) -> Result<(), String> {
        let valid: Vec<&str> = windows
            .iter()
            .copied()
            .filter(|w| is_managed_window(w))
            .collect();
        if valid.is_empty() {
            return Ok(());
        }
        let mut cmd = self.eww_cmd();
        cmd.arg("close").args(&valid);
        let _ = run_bounded_status(&mut cmd, "eww close")?;
        Ok(())
    }

    fn close_all_windows(&mut self) -> Result<(), String> {
        let mut cmd = self.eww_cmd();
        cmd.arg("close-all");
        let _ = run_bounded_status(&mut cmd, "eww close-all")?;
        Ok(())
    }

    fn update_vars(&mut self, vars: &[(&str, String)]) -> Result<(), String> {
        if vars.is_empty() {
            return Ok(());
        }
        let mut cmd = self.eww_cmd();
        cmd.arg("update");
        for (key, value) in vars {
            cmd.arg(format!("{key}={value}"));
        }
        if !run_bounded_status(&mut cmd, "eww update")? {
            return Err("eww update failed".into());
        }
        Ok(())
    }

    fn active_windows(&self) -> Result<Vec<String>, String> {
        let mut cmd = self.eww_cmd();
        cmd.arg("active-windows");
        let output = run_bounded_output(&mut cmd, "eww active-windows")?;
        if !output.status.success() {
            return Ok(Vec::new());
        }
        Ok(parse_managed_windows(&String::from_utf8_lossy(
            &output.stdout,
        )))
    }

    fn read_state(&self) -> Result<Option<EwwState>, String> {
        read_managed_state(&self.vela_dir)
    }

    fn write_state(&mut self, state: Option<&EwwState>) -> Result<(), String> {
        match state {
            Some(record) => {
                self.ensure_dirs()?;
                let encoded = record.encode()?;
                write_private_file(&self.eww_dir, STATE_FILE, &encoded)
            }
            None => {
                if !self.eww_dir.join(STATE_FILE).exists() {
                    return Ok(());
                }
                remove_private_file(&self.eww_dir, STATE_FILE)
            }
        }
    }

    fn sample_telemetry(&self, recipe: &Recipe) -> TelemetrySnapshot {
        sample_system_telemetry(recipe)
    }

    fn stop_pulse_wallpaper(&mut self) {
        stop_pulse_wallpaper_in(&self.vela_dir);
    }

    fn reset_monitor_paddings(&mut self) {
        crate::padding::reset_all_edges_best_effort();
    }

    fn spawn_outside_watcher(&mut self, window: &str) {
        if !env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) {
            return;
        }
        let path_env = env::var_os("PATH");
        if !command_in_path_with("xinput", path_env.as_deref())
            || !command_in_path_with("python3", path_env.as_deref())
        {
            return;
        }
        let script = self.eww_dir.join("scripts/watch_outside.py");
        if !is_executable_file(&script) {
            return;
        }
        let _ = Command::new(&script)
            .arg(window)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    fn sleep(&mut self, duration: Duration) {
        thread::sleep(duration);
    }
}

fn format_reading(reading: Option<Reading>) -> String {
    match reading {
        Some(Reading::Percent(v)) => format!("{v}%"),
        Some(Reading::Link) => "Link".into(),
        Some(Reading::Down) => "Down".into(),
        Some(Reading::Mute) => "Mute".into(),
        None => "--".into(),
    }
}

fn sample_date_time(with_seconds: bool) -> (String, String) {
    let fmt = if with_seconds {
        "+%H:%M:%S\t%Y-%m-%d"
    } else {
        "+%H:%M\t%Y-%m-%d"
    };
    let output = Command::new("date")
        .arg(fmt)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    if let Ok(out) = output {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some((t, d)) = text.trim().split_once('\t') {
                if !t.is_empty() && !d.is_empty() {
                    return (t.to_owned(), d.to_owned());
                }
            }
        }
    }
    ("--".into(), "--".into())
}

fn sample_cpu_percent() -> String {
    let Ok(stat) = fs::read_to_string("/proc/stat") else {
        return "--".into();
    };
    let mut fields = stat.lines().next().unwrap_or_default().split_whitespace();
    if fields.next() != Some("cpu") {
        return "--".into();
    }
    let nums: Vec<u64> = fields
        .take(8)
        .filter_map(|part| part.parse().ok())
        .collect();
    if nums.len() < 5 {
        return "--".into();
    }
    let total: u64 = nums.iter().copied().sum();
    let idle = nums[3].saturating_add(nums[4]);
    if total == 0 {
        return "--".into();
    }
    let busy = total.saturating_sub(idle);
    format!("{}%", busy.saturating_mul(100) / total)
}

fn sample_ram_percent() -> String {
    let Ok(info) = fs::read_to_string("/proc/meminfo") else {
        return "--".into();
    };
    let mut total = None;
    let mut available = None;
    for line in info.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = rest.split_whitespace().next().and_then(|v| v.parse::<u64>().ok());
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available = rest.split_whitespace().next().and_then(|v| v.parse::<u64>().ok());
        }
    }
    match (total, available) {
        (Some(t), Some(a)) if t > 0 && a <= t => {
            format!("{}%", (t - a).saturating_mul(100) / t)
        }
        _ => "--".into(),
    }
}

fn sample_system_telemetry(recipe: &Recipe) -> TelemetrySnapshot {
    let with_seconds = recipe.mode == Mode::Pulse && recipe.motion == Motion::On;
    let (time, date) = sample_date_time(with_seconds);
    let media = indicators::sample_media();
    TelemetrySnapshot {
        time,
        date,
        battery: format_reading(indicators::sample(Item::Battery)),
        cpu: sample_cpu_percent(),
        ram: sample_ram_percent(),
        brightness: format_reading(indicators::sample(Item::Brightness)),
        wifi: format_reading(indicators::sample(Item::Wifi)),
        volume: format_reading(indicators::sample(Item::Volume)),
        media_status: media.status.as_str().to_owned(),
        media_track: media.track,
    }
}

fn is_executable_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| meta.is_file() && (meta.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

pub(crate) fn command_in_path_with(name: &str, path_env: Option<&OsStr>) -> bool {
    find_command_in_path_with(name, path_env).is_some()
}

fn find_command_in_path_with(name: &str, path_env: Option<&OsStr>) -> Option<PathBuf> {
    let path_env = path_env?;
    env::split_paths(path_env)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable_file(candidate))
}

pub(crate) fn resolve_eww_bin_with(path_env: Option<&OsStr>, home: Option<&Path>) -> String {
    if let Some(found) = find_command_in_path_with("eww", path_env) {
        if let Some(text) = found.to_str() {
            if render::is_safe_exec_path(text) {
                return text.to_owned();
            }
        }
        return "eww".to_owned();
    }
    if let Some(home) = home {
        let local = home.join(".local/bin/eww");
        if is_executable_file(&local) {
            if let Some(text) = local.to_str() {
                if render::is_safe_exec_path(text) {
                    return text.to_owned();
                }
            }
        }
    }
    "eww".to_owned()
}

pub(crate) fn resolve_eww_bin() -> String {
    let path_env = env::var_os("PATH");
    let home = env::var_os("HOME").map(PathBuf::from);
    resolve_eww_bin_with(path_env.as_deref(), home.as_deref())
}

pub(crate) fn resolve_vela_bin() -> String {
    if let Ok(exe) = env::current_exe() {
        if let Some(text) = exe.to_str() {
            if render::is_safe_exec_path(text) {
                return text.to_owned();
            }
        }
    }
    let path_env = env::var_os("PATH");
    if let Some(found) = find_command_in_path_with("vela", path_env.as_deref()) {
        if let Some(text) = found.to_str() {
            if render::is_safe_exec_path(text) {
                return text.to_owned();
            }
        }
    }
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        let local = home.join(".local/bin/vela");
        if is_executable_file(&local) {
            if let Some(text) = local.to_str() {
                if render::is_safe_exec_path(text) {
                    return text.to_owned();
                }
            }
        }
    }
    "vela".to_owned()
}

pub(crate) fn eww_in_path() -> bool {
    if command_in_path_with("eww", env::var_os("PATH").as_deref()) {
        return true;
    }
    env::var_os("HOME")
        .map(PathBuf::from)
        .is_some_and(|home| is_executable_file(&home.join(".local/bin/eww")))
}

pub(crate) fn render_config(
    host: &mut impl EwwHost,
    recipe: &Recipe,
    palette: &Palette,
) -> Result<render::RenderedConfig, String> {
    let eww_bin = resolve_eww_bin();
    let vela_bin = resolve_vela_bin();
    let assets_dir = crate::resources::bundled_wallpapers_dir();
    let rendered = render::render_with_paths(
        recipe,
        palette,
        render::RenderPaths {
            config_dir: host.config_dir(),
            eww_bin: &eww_bin,
            vela_bin: &vela_bin,
            assets_dir,
        },
    )?;
    host.write_config(&rendered.yuck, &rendered.scss, &rendered.scripts)?;
    Ok(rendered)
}

pub(crate) fn glance_for_recipe(recipe: &Recipe, seconds: u8) -> Result<(), String> {
    recipe.validate()?;
    let palette = theme::load(theme::bundled_dir(), recipe.bar_palette.as_str())?;
    let mut host = ProcessEwwHost::open()?;
    widget_glance(&mut host, recipe, &palette, seconds)
}

pub(crate) fn apply_bar(
    host: &mut impl EwwHost,
    recipe: &Recipe,
    palette: &Palette,
) -> Result<BarOutcome, String> {
    recipe.validate()?;
    let target = if recipe.edge == Edge::Hidden || recipe.resolved_backend() != ResolvedBackend::Eww
    {
        None
    } else {
        render::bar_window_for_edge(recipe.edge)
    };

    let saved = host.read_state()?.unwrap_or_default();
    let Some(win) = target else {
        host.stop_pulse_wallpaper();
        let running = host.ping().unwrap_or(false);
        if running {
            if recipe.mode == Mode::Zero {
                host.close_windows(&ALL_MANAGED_WINDOWS)?;
            } else {
                host.close_windows(&render::BAR_WINDOWS)?;
            }
            let active = host.active_windows().unwrap_or_default();
            let widget_still_open = recipe.mode != Mode::Zero
                && (saved.widget_open || active.iter().any(|w| w == render::WIDGET_WINDOW));
            if widget_still_open {
                host.write_state(Some(&EwwState {
                    bar_window: None,
                    widget_open: true,
                }))?;
            } else {
                host.sleep(Duration::from_millis(100));
                host.kill_daemon()?;
                host.write_state(None)?;
            }
        } else if saved.bar_window.is_some() || saved.widget_open {
            host.write_state(None)?;
        }
        return Ok(BarOutcome::Stopped);
    };

    if host.ping()? {
        // Close all managed bar and modal windows BEFORE rewriting
        // eww.yuck/eww.scss so Eww 0.6.0's built-in file watcher or `reload`
        // cannot duplicate a bar or orphan an open modal GTK window.
        host.close_windows(&ALL_MANAGED_WINDOWS)?;
        host.sleep(Duration::from_millis(40));
        render_config(host, recipe, palette)?;
        if host.reload().is_err() {
            host.kill_daemon()?;
            host.start_daemon()?;
        }
        host.sleep(Duration::from_millis(80));
    } else {
        render_config(host, recipe, palette)?;
        host.start_daemon()?;
    }
    host.reset_monitor_paddings();
    host.open_window(win)?;
    let _ = host.update_vars(&[
        ("active_edge", render::edge_token(recipe.edge).to_owned()),
        ("active_mode", recipe.mode.as_str().to_owned()),
        ("active_theme", recipe.theme.as_str().to_owned()),
    ]);

    host.write_state(Some(&EwwState {
        bar_window: Some(win.to_owned()),
        widget_open: false,
    }))?;
    Ok(BarOutcome::Started(win))
}

pub(crate) fn widget_open(
    host: &mut impl EwwHost,
    recipe: &Recipe,
    palette: &Palette,
) -> Result<(), String> {
    let dir = host.config_dir();
    let config_ready = dir.join("eww.yuck").is_file() && dir.join("eww.scss").is_file();
    if host.ping()? {
        if !config_ready {
            render_config(host, recipe, palette)?;
            if host.reload().is_err() {
                host.kill_daemon()?;
                host.start_daemon()?;
            }
        }
    } else {
        render_config(host, recipe, palette)?;
        host.start_daemon()?;
    }
    let snapshot = host.sample_telemetry(recipe);
    host.update_vars(&snapshot.as_updates())?;
    host.open_window(render::WIDGET_WINDOW)?;
    host.spawn_outside_watcher(render::WIDGET_WINDOW);

    let saved = host.read_state()?.unwrap_or_default();
    host.write_state(Some(&EwwState {
        bar_window: saved.bar_window,
        widget_open: true,
    }))?;
    Ok(())
}

pub(crate) fn widget_close(host: &mut impl EwwHost) -> Result<(), String> {
    let saved = host.read_state()?.unwrap_or_default();
    if host.ping().unwrap_or(false) {
        host.close_windows(&[render::WIDGET_WINDOW])?;
        let active = host.active_windows().unwrap_or_default();
        let active_bar = active
            .iter()
            .find(|w| render::BAR_WINDOWS.contains(&w.as_str()))
            .cloned()
            .or(saved.bar_window);
        let other_modal = active.iter().any(|w| is_modal_window(w));
        if let Some(bar_window) = active_bar {
            host.write_state(Some(&EwwState {
                bar_window: Some(bar_window),
                widget_open: false,
            }))?;
        } else if other_modal {
            host.write_state(Some(&EwwState {
                bar_window: None,
                widget_open: false,
            }))?;
        } else {
            host.kill_daemon()?;
            host.write_state(None)?;
        }
    } else if let Some(bar_window) = saved.bar_window {
        host.write_state(Some(&EwwState {
            bar_window: Some(bar_window),
            widget_open: false,
        }))?;
    } else {
        host.write_state(None)?;
    }
    Ok(())
}

pub(crate) fn modal_open(
    host: &mut impl EwwHost,
    recipe: &Recipe,
    palette: &Palette,
    window: &'static str,
) -> Result<(), String> {
    let dir = host.config_dir();
    let config_ready = dir.join("eww.yuck").is_file() && dir.join("eww.scss").is_file();
    if host.ping()? {
        if !config_ready {
            render_config(host, recipe, palette)?;
            if host.reload().is_err() {
                host.kill_daemon()?;
                host.start_daemon()?;
            }
            host.sleep(Duration::from_millis(80));
        }
    } else {
        render_config(host, recipe, palette)?;
        host.start_daemon()?;
    }
    let active = host.active_windows().unwrap_or_default();
    let competing: Vec<&str> = [
        render::WIDGET_WINDOW,
        render::POWER_WINDOW,
        render::SWITCHER_WINDOW,
    ]
    .into_iter()
    .filter(|&w| w != window && active.iter().any(|a| a == w))
    .collect();
    if !competing.is_empty() {
        host.close_windows(&competing)?;
    }
    let _ = host.update_vars(&[
        ("active_edge", render::edge_token(recipe.edge).to_owned()),
        ("active_mode", recipe.mode.as_str().to_owned()),
        ("active_theme", recipe.theme.as_str().to_owned()),
    ]);
    host.open_window(window)?;
    host.spawn_outside_watcher(window);

    let saved = host.read_state()?.unwrap_or_default();
    let bar_window = active
        .iter()
        .find(|w| render::BAR_WINDOWS.contains(&w.as_str()))
        .cloned()
        .or(saved.bar_window);
    host.write_state(Some(&EwwState {
        bar_window,
        widget_open: false,
    }))?;
    Ok(())
}

pub(crate) fn modal_close(host: &mut impl EwwHost, window: &'static str) -> Result<(), String> {
    let saved = host.read_state()?.unwrap_or_default();
    if host.ping().unwrap_or(false) {
        host.close_windows(&[window])?;
        let active = host.active_windows().unwrap_or_default();
        let active_bar = active
            .iter()
            .find(|w| render::BAR_WINDOWS.contains(&w.as_str()))
            .cloned()
            .or(saved.bar_window);
        let widget_open = active.iter().any(|w| w == render::WIDGET_WINDOW);
        let other_modal = active.iter().any(|w| is_modal_window(w));
        if let Some(bar_window) = active_bar {
            host.write_state(Some(&EwwState {
                bar_window: Some(bar_window),
                widget_open,
            }))?;
        } else if other_modal {
            host.write_state(Some(&EwwState {
                bar_window: None,
                widget_open,
            }))?;
        } else {
            host.kill_daemon()?;
            host.write_state(None)?;
        }
    } else if let Some(bar_window) = saved.bar_window {
        host.write_state(Some(&EwwState {
            bar_window: Some(bar_window),
            widget_open: false,
        }))?;
    } else {
        host.write_state(None)?;
    }
    Ok(())
}

pub(crate) fn modal_toggle(
    host: &mut impl EwwHost,
    recipe: &Recipe,
    palette: &Palette,
    window: &'static str,
) -> Result<WidgetOutcome, String> {
    let is_open = host.ping().unwrap_or(false)
        && host
            .active_windows()
            .map(|wins| wins.iter().any(|w| w == window))
            .unwrap_or(false);
    if is_open {
        modal_close(host, window)?;
        Ok(WidgetOutcome::Closed)
    } else {
        modal_open(host, recipe, palette, window)?;
        Ok(WidgetOutcome::Opened)
    }
}

pub(crate) fn widget_toggle(
    host: &mut impl EwwHost,
    recipe: &Recipe,
    palette: &Palette,
) -> Result<WidgetOutcome, String> {
    let is_open = if host.ping().unwrap_or(false) {
        host.active_windows()
            .map(|wins| wins.iter().any(|w| w == render::WIDGET_WINDOW))
            .unwrap_or(false)
    } else {
        host.read_state()?.is_some_and(|s| s.widget_open)
    };
    if is_open {
        widget_close(host)?;
        Ok(WidgetOutcome::Closed)
    } else {
        widget_open(host, recipe, palette)?;
        Ok(WidgetOutcome::Opened)
    }
}

pub(crate) fn widget_refresh(host: &mut impl EwwHost, recipe: &Recipe) -> Result<(), String> {
    if !host.ping().unwrap_or(false) {
        return Ok(());
    }
    let snapshot = host.sample_telemetry(recipe);
    host.update_vars(&snapshot.as_updates())?;
    Ok(())
}

pub(crate) fn widget_glance(
    host: &mut impl EwwHost,
    recipe: &Recipe,
    palette: &Palette,
    seconds: u8,
) -> Result<(), String> {
    if !(1..=15).contains(&seconds) {
        return Err("widget glance duration must be 1..=15 seconds".into());
    }
    widget_open(host, recipe, palette)?;
    host.sleep(Duration::from_secs(u64::from(seconds)));
    widget_close(host)?;
    Ok(())
}

pub(crate) fn stop_all(host: &mut impl EwwHost) -> Result<(), String> {
    host.stop_pulse_wallpaper();
    if host.ping().unwrap_or(false) {
        host.close_all_windows()?;
        host.sleep(Duration::from_millis(100));
        host.kill_daemon()?;
    }
    host.write_state(None)?;
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EwwRecoverOutcome {
    NonePending,
    DaemonRunning,
    ClearedOrphaned,
}

pub(crate) fn recover_orphaned_state(host: &mut impl EwwHost) -> Result<EwwRecoverOutcome, String> {
    if host.read_state()?.is_none() {
        return Ok(EwwRecoverOutcome::NonePending);
    }
    if host.ping().unwrap_or(false) {
        return Ok(EwwRecoverOutcome::DaemonRunning);
    }
    host.write_state(None)?;
    Ok(EwwRecoverOutcome::ClearedOrphaned)
}

pub(crate) fn recover_desktop_orphaned() -> Result<EwwRecoverOutcome, String> {
    let vela_dir = home_vela_dir()?;
    if !state_exists(&vela_dir) {
        return Ok(EwwRecoverOutcome::NonePending);
    }
    let mut host = ProcessEwwHost::open()?;
    recover_orphaned_state(&mut host)
}

pub(crate) fn status(host: &impl EwwHost) -> Result<String, String> {
    let dir = host.config_dir();
    let yuck = if dir.join("eww.yuck").is_file() {
        "present"
    } else {
        "missing"
    };
    let scss = if dir.join("eww.scss").is_file() {
        "present"
    } else {
        "missing"
    };
    let saved = host.read_state()?;
    let (daemon, live_bar, live_widget) = match host.ping() {
        Ok(true) => {
            let wins = host.active_windows().unwrap_or_default();
            let bar = wins
                .iter()
                .find(|w| render::BAR_WINDOWS.contains(&w.as_str()))
                .cloned();
            let widget = wins.iter().any(|w| w == render::WIDGET_WINDOW);
            ("running", bar, widget)
        }
        Ok(false) => ("stopped", None, false),
        Err(_) => ("unavailable", None, false),
    };
    let bar = live_bar
        .or_else(|| saved.as_ref().and_then(|s| s.bar_window.clone()))
        .unwrap_or_else(|| "none".into());
    let widget = if live_widget || saved.as_ref().is_some_and(|s| s.widget_open) {
        "open"
    } else {
        "closed"
    };
    Ok(format!(
        "Config: {}\nFiles: eww.yuck={yuck} eww.scss={scss}\nDaemon: {daemon}\nBar: {bar}\nWidget: {widget}",
        dir.display()
    ))
}

fn active_recipe_and_palette() -> Result<(Recipe, Palette), String> {
    let recipe = if let Some(committed) = crate::native::last_committed_recipe()? {
        committed
    } else {
        let dir = crate::default_state_dir()?;
        let (mode, theme_choice) = match crate::state::current_if_saved(Path::new(&dir))? {
            Some((mode, theme_name)) => (mode.parse()?, Some(theme_name.parse()?)),
            None => (Mode::Core, None),
        };
        Recipe::daily(mode, theme_choice)
    };
    recipe.validate()?;
    let palette = theme::load(theme::bundled_dir(), recipe.bar_palette.as_str())?;
    Ok((recipe, palette))
}

fn parse_glance_seconds(raw: &str) -> Result<u8, String> {
    let secs: u8 = raw
        .parse()
        .map_err(|_| "widget glance duration must be an integer in 1..=15".to_owned())?;
    if !(1..=15).contains(&secs) {
        return Err("widget glance duration must be 1..=15 seconds".into());
    }
    Ok(secs)
}

pub(crate) fn run_eww(args: &[&str]) -> Result<(), String> {
    let mut host = ProcessEwwHost::open()?;
    match args {
        ["render"] => {
            let (recipe, palette) = active_recipe_and_palette()?;
            render_config(&mut host, &recipe, &palette)?;
            println!(
                "Rendered Eww 0.6.0 config ({}, {}, {}) to {}",
                recipe.mode.as_str(),
                recipe.bar_palette.as_str(),
                recipe.edge.as_str(),
                host.config_dir().display()
            );
            Ok(())
        }
        ["start"] => {
            let (recipe, palette) = active_recipe_and_palette()?;
            match apply_bar(&mut host, &recipe, &palette)? {
                BarOutcome::Started(win) => {
                    println!("Started managed Eww bar window: {win}");
                }
                BarOutcome::Stopped => {
                    println!("Managed Eww bar inactive for current recipe; daemon stopped.");
                }
            }
            Ok(())
        }
        ["stop"] => {
            stop_all(&mut host)?;
            println!("Stopped managed Eww daemon and cleared state.");
            Ok(())
        }
        ["status"] => {
            println!("{}", status(&host)?);
            Ok(())
        }
        _ => Err("Usage: vela eww <render|start|stop|status>".into()),
    }
}

struct ModalLock {
    _file: fs::File,
}

impl ModalLock {
    fn try_acquire(eww_dir: &Path) -> Option<Self> {
        const LOCK_EX: i32 = 2;
        const LOCK_NB: i32 = 4;
        extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
        }
        use std::os::unix::io::AsRawFd;
        if let Some(parent) = eww_dir.parent() {
            let _ = ensure_private_vela_dir(parent, true);
        }
        let _ = ensure_private_vela_dir(eww_dir, true);
        let file = fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(eww_dir.join("modal.lock"))
            .ok()?;
        let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
        if rc == 0 {
            Some(Self { _file: file })
        } else {
            None
        }
    }
}

pub(crate) fn run_switcher(args: &[&str]) -> Result<(), String> {
    let mut host = ProcessEwwHost::open()?;
    let Some(_guard) = ModalLock::try_acquire(host.config_dir()) else {
        return Ok(());
    };
    match args {
        [] | ["toggle"] => {
            let (recipe, palette) = active_recipe_and_palette()?;
            match modal_toggle(&mut host, &recipe, &palette, render::SWITCHER_WINDOW)? {
                WidgetOutcome::Opened => println!("Opened profile switcher modal."),
                WidgetOutcome::Closed => println!("Closed profile switcher modal."),
            }
            Ok(())
        }
        ["open"] => {
            let (recipe, palette) = active_recipe_and_palette()?;
            modal_open(&mut host, &recipe, &palette, render::SWITCHER_WINDOW)?;
            println!("Opened profile switcher modal.");
            Ok(())
        }
        ["close"] => {
            modal_close(&mut host, render::SWITCHER_WINDOW)?;
            println!("Closed profile switcher modal.");
            Ok(())
        }
        _ => Err("Usage: vela switcher [open|close|toggle]".into()),
    }
}

pub(crate) fn run_power(args: &[&str]) -> Result<(), String> {
    let mut host = ProcessEwwHost::open()?;
    let Some(_guard) = ModalLock::try_acquire(host.config_dir()) else {
        return Ok(());
    };
    match args {
        [] | ["toggle"] => {
            let (recipe, palette) = active_recipe_and_palette()?;
            match modal_toggle(&mut host, &recipe, &palette, render::POWER_WINDOW)? {
                WidgetOutcome::Opened => println!("Opened power modal."),
                WidgetOutcome::Closed => println!("Closed power modal."),
            }
            Ok(())
        }
        ["open"] => {
            let (recipe, palette) = active_recipe_and_palette()?;
            modal_open(&mut host, &recipe, &palette, render::POWER_WINDOW)?;
            println!("Opened power modal.");
            Ok(())
        }
        ["close"] => {
            modal_close(&mut host, render::POWER_WINDOW)?;
            println!("Closed power modal.");
            Ok(())
        }
        _ => Err("Usage: vela power [open|close|toggle]".into()),
    }
}

pub(crate) fn run_widget(args: &[&str]) -> Result<(), String> {
    let mut host = ProcessEwwHost::open()?;
    if matches!(args, ["status"]) {
        println!("{}", status(&host)?);
        return Ok(());
    }
    let Some(_guard) = ModalLock::try_acquire(host.config_dir()) else {
        return Ok(());
    };
    match args {
        ["open"] => {
            let (recipe, palette) = active_recipe_and_palette()?;
            widget_open(&mut host, &recipe, &palette)?;
            println!("Opened floating status widget.");
            Ok(())
        }
        ["close"] => {
            widget_close(&mut host)?;
            println!("Closed floating status widget.");
            Ok(())
        }
        ["toggle"] => {
            let (recipe, palette) = active_recipe_and_palette()?;
            match widget_toggle(&mut host, &recipe, &palette)? {
                WidgetOutcome::Opened => println!("Opened floating status widget."),
                WidgetOutcome::Closed => println!("Closed floating status widget."),
            }
            Ok(())
        }
        ["refresh"] => {
            let (recipe, _) = active_recipe_and_palette()?;
            widget_refresh(&mut host, &recipe)?;
            Ok(())
        }
        ["status"] => {
            println!("{}", status(&host)?);
            Ok(())
        }
        ["glance"] => {
            let (recipe, palette) = active_recipe_and_palette()?;
            widget_glance(&mut host, &recipe, &palette, 3)?;
            Ok(())
        }
        ["glance", raw] => {
            let secs = parse_glance_seconds(raw)?;
            let (recipe, palette) = active_recipe_and_palette()?;
            widget_glance(&mut host, &recipe, &palette, secs)?;
            Ok(())
        }
        _ => Err("Usage: vela widget <open|close|toggle|refresh|status|glance [1..15]>".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::recipe::{BarBackend, Edge, Mode, Theme};
    use crate::theme;

    struct FakeEwwHost {
        dir: PathBuf,
        running: bool,
        windows: Vec<String>,
        state: Option<EwwState>,
        yuck: Option<String>,
        scss: Option<String>,
        scripts: Vec<render::RenderedScript>,
        updates: Vec<(String, String)>,
        sleeps: Vec<Duration>,
        log: Vec<String>,
    }

    impl FakeEwwHost {
        fn new() -> Self {
            Self {
                dir: PathBuf::from("/tmp/fake-home/.vela/eww"),
                running: false,
                windows: Vec::new(),
                state: None,
                yuck: None,
                scss: None,
                scripts: Vec::new(),
                updates: Vec::new(),
                sleeps: Vec::new(),
                log: Vec::new(),
            }
        }
    }

    impl EwwHost for FakeEwwHost {
        fn config_dir(&self) -> &Path {
            &self.dir
        }

        fn write_config(
            &mut self,
            yuck: &str,
            scss: &str,
            scripts: &[render::RenderedScript],
        ) -> Result<(), String> {
            self.yuck = Some(yuck.to_owned());
            self.scss = Some(scss.to_owned());
            self.scripts = scripts.to_vec();
            self.log.push("write_config".into());
            Ok(())
        }

        fn ping(&self) -> Result<bool, String> {
            Ok(self.running)
        }

        fn start_daemon(&mut self) -> Result<(), String> {
            self.running = true;
            self.log.push("daemon".into());
            Ok(())
        }

        fn reload(&mut self) -> Result<(), String> {
            if !self.running {
                return Err("eww reload called while daemon stopped".into());
            }
            self.log.push("reload".into());
            Ok(())
        }

        fn kill_daemon(&mut self) -> Result<(), String> {
            self.running = false;
            self.windows.clear();
            self.log.push("kill".into());
            Ok(())
        }

        fn open_window(&mut self, window: &str) -> Result<(), String> {
            if !self.windows.iter().any(|w| w == window) {
                self.windows.push(window.to_owned());
            }
            self.log.push(format!("open:{window}"));
            Ok(())
        }

        fn close_windows(&mut self, windows: &[&str]) -> Result<(), String> {
            self.windows.retain(|w| !windows.contains(&w.as_str()));
            self.log.push(format!("close:{}", windows.join(",")));
            Ok(())
        }

        fn close_all_windows(&mut self) -> Result<(), String> {
            self.windows.clear();
            self.log.push("close-all".into());
            Ok(())
        }

        fn update_vars(&mut self, vars: &[(&str, String)]) -> Result<(), String> {
            for (k, v) in vars {
                self.updates.push(((*k).to_owned(), v.clone()));
            }
            self.log.push("update".into());
            Ok(())
        }

        fn active_windows(&self) -> Result<Vec<String>, String> {
            Ok(self.windows.clone())
        }

        fn read_state(&self) -> Result<Option<EwwState>, String> {
            Ok(self.state.clone())
        }

        fn write_state(&mut self, state: Option<&EwwState>) -> Result<(), String> {
            self.state = state.cloned();
            Ok(())
        }

        fn sample_telemetry(&self, _recipe: &Recipe) -> TelemetrySnapshot {
            TelemetrySnapshot {
                time: "12:34".into(),
                date: "2026-12-25".into(),
                battery: "85%".into(),
                cpu: "12%".into(),
                ram: "41%".into(),
                brightness: "70%".into(),
                wifi: "Link".into(),
                volume: "50%".into(),
                media_status: "Playing".into(),
                media_track: "Artist - Song".into(),
            }
        }

        fn stop_pulse_wallpaper(&mut self) {
            self.log.push("stop_pulse".into());
        }

        fn reset_monitor_paddings(&mut self) {
            self.log.push("reset_padding".into());
        }

        fn spawn_outside_watcher(&mut self, window: &str) {
            self.log.push(format!("watch:{window}"));
        }

        fn sleep(&mut self, duration: Duration) {
            self.sleeps.push(duration);
        }
    }

    fn palette() -> Palette {
        theme::load(theme::bundled_dir(), "abyss").unwrap()
    }

    #[test]
    fn state_encoding_roundtrips_and_rejects_malformed_input() {
        let s = EwwState {
            bar_window: Some("vela_bar_left".into()),
            widget_open: true,
        };
        let encoded = s.encode().unwrap();
        assert!(encoded.starts_with(STATE_HEADER));
        assert_eq!(EwwState::decode(&encoded).unwrap(), s);

        let empty = EwwState::default();
        assert_eq!(EwwState::decode(&empty.encode().unwrap()).unwrap(), empty);

        for bad in [
            encoded.replace("VELA EWW 1", "VELA EWW 2"),
            encoded.replace("vela_bar_left", "evil_win"),
            encoded.replace("widget=open", "widget=maybe"),
            format!("{encoded}extra=1\n"),
        ] {
            assert!(EwwState::decode(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn apply_bar_switches_edges_and_hidden_kills_daemon_for_zero_ram() {
        let mut host = FakeEwwHost::new();
        let p = palette();

        let mut recipe = Recipe::preset(Mode::Core, Some(Theme::Abyss));
        recipe.edge = Edge::Left;
        assert_eq!(
            apply_bar(&mut host, &recipe, &p).unwrap(),
            BarOutcome::Started("vela_bar_left")
        );
        assert!(host.running);
        assert_eq!(host.windows, vec!["vela_bar_left"]);
        assert_eq!(
            host.state.as_ref().unwrap().bar_window.as_deref(),
            Some("vela_bar_left")
        );

        recipe.edge = Edge::Right;
        assert_eq!(
            apply_bar(&mut host, &recipe, &p).unwrap(),
            BarOutcome::Started("vela_bar_right")
        );
        assert_eq!(host.windows, vec!["vela_bar_right"]);

        recipe.edge = Edge::Hidden;
        assert_eq!(
            apply_bar(&mut host, &recipe, &p).unwrap(),
            BarOutcome::Stopped
        );
        assert!(!host.running);
        assert!(host.windows.is_empty());
        assert!(host.state.is_none());

        recipe.edge = Edge::Top;
        recipe.bar_backend = BarBackend::Eww;
        assert_eq!(
            apply_bar(&mut host, &recipe, &p).unwrap(),
            BarOutcome::Started("vela_bar_top")
        );
        assert!(host.running);
        recipe.bar_backend = BarBackend::Polybar;
        assert_eq!(
            apply_bar(&mut host, &recipe, &p).unwrap(),
            BarOutcome::Stopped
        );
        assert!(!host.running);
    }

    #[test]
    fn widget_lifecycle_pushes_telemetry_and_glance_returns_to_zero_ram() {
        let mut host = FakeEwwHost::new();
        let p = palette();
        let recipe = Recipe::preset(Mode::Pulse, Some(Theme::Abyss));

        assert_eq!(
            widget_toggle(&mut host, &recipe, &p).unwrap(),
            WidgetOutcome::Opened
        );
        assert!(host.running);
        assert_eq!(host.windows, vec!["vela_widget"]);
        assert!(host
            .updates
            .iter()
            .any(|(k, v)| k == "w_media_track" && v == "Artist - Song"));

        assert_eq!(
            widget_toggle(&mut host, &recipe, &p).unwrap(),
            WidgetOutcome::Closed
        );
        assert!(!host.running);
        assert!(host.state.is_none());

        assert!(widget_glance(&mut host, &recipe, &p, 0).is_err());
        assert!(widget_glance(&mut host, &recipe, &p, 16).is_err());
        widget_glance(&mut host, &recipe, &p, 3).unwrap();
        assert_eq!(host.sleeps, vec![Duration::from_secs(3)]);
        assert!(!host.running);

        let mut bar_recipe = recipe.clone();
        bar_recipe.edge = Edge::Left;
        apply_bar(&mut host, &bar_recipe, &p).unwrap();
        widget_glance(&mut host, &bar_recipe, &p, 2).unwrap();
        assert!(host.running);
        assert_eq!(host.windows, vec!["vela_bar_left"]);
        assert!(!host.state.as_ref().unwrap().widget_open);

        stop_all(&mut host).unwrap();
        assert!(!host.running);
        assert!(host.state.is_none());
    }

    #[test]
    fn status_reports_state_without_mutating_host() {
        let mut host = FakeEwwHost::new();
        let p = palette();
        let mut recipe = Recipe::preset(Mode::Core, Some(Theme::Abyss));
        recipe.edge = Edge::Right;
        apply_bar(&mut host, &recipe, &p).unwrap();
        let log_len = host.log.len();
        let report = status(&host).unwrap();
        assert!(report.contains("Daemon: running"), "{report}");
        assert!(report.contains("Bar: vela_bar_right"), "{report}");
        assert!(report.contains("Widget: closed"), "{report}");
        assert_eq!(host.log.len(), log_len);
    }

    #[test]
    fn live_config_update_reloads_running_daemon_before_updates_and_open() {
        let mut host = FakeEwwHost::new();
        let p = palette();

        // Cold start: writes config, starts daemon, resets paddings, opens target.
        let mut recipe = Recipe::preset(Mode::Core, Some(Theme::Abyss));
        recipe.edge = Edge::Left;
        apply_bar(&mut host, &recipe, &p).unwrap();
        assert_eq!(host.scripts.len(), 4);
        assert_eq!(
            host.log,
            vec![
                "write_config",
                "daemon",
                "reset_padding",
                "open:vela_bar_left",
                "update"
            ]
        );

        // Live bar update while daemon is already running: must close all 7 managed
        // windows (bars + modals) BEFORE rewriting config + reload so Eww's file watcher
        // cannot duplicate a bar or orphan an open modal, then reset paddings and open target.
        host.log.clear();
        host.sleeps.clear();
        recipe.edge = Edge::Right;
        apply_bar(&mut host, &recipe, &p).unwrap();
        assert_eq!(
            host.log,
            vec![
                "close:vela_bar_top,vela_bar_bottom,vela_bar_left,vela_bar_right,vela_widget,vela_power,vela_switcher",
                "write_config",
                "reload",
                "reset_padding",
                "open:vela_bar_right",
                "update"
            ]
        );
        assert_eq!(
            host.sleeps,
            vec![Duration::from_millis(40), Duration::from_millis(80)]
        );

        // widget_open while daemon is already running: must reload before update and open.
        host.log.clear();
        widget_open(&mut host, &recipe, &p).unwrap();
        assert_eq!(
            host.log,
            vec![
                "write_config",
                "reload",
                "update",
                "open:vela_widget",
                "watch:vela_widget"
            ]
        );

        // widget_glance while daemon is already running: must reload before update and open.
        host.log.clear();
        widget_glance(&mut host, &recipe, &p, 1).unwrap();
        assert_eq!(
            host.log,
            vec![
                "write_config",
                "reload",
                "update",
                "open:vela_widget",
                "watch:vela_widget",
                "close:vela_widget"
            ]
        );

        // stop_all stops Pulse wallpaper first, calls close-all, sleeps 100ms, then kills daemon.
        host.log.clear();
        host.sleeps.clear();
        stop_all(&mut host).unwrap();
        assert_eq!(host.log, vec!["stop_pulse", "close-all", "kill"]);
        assert_eq!(host.sleeps, vec![Duration::from_millis(100)]);

        // Cold widget_open when daemon is stopped: starts daemon, must not reload.
        host.log.clear();
        widget_open(&mut host, &recipe, &p).unwrap();
        assert_eq!(
            host.log,
            vec![
                "write_config",
                "daemon",
                "update",
                "open:vela_widget",
                "watch:vela_widget"
            ]
        );
    }

    #[test]
    fn widget_refresh_updates_telemetry_only_when_daemon_alive() {
        let mut host = FakeEwwHost::new();
        let p = palette();
        let recipe = Recipe::preset(Mode::Pulse, Some(Theme::Abyss));

        // Daemon stopped -> silent no-op.
        widget_refresh(&mut host, &recipe).unwrap();
        assert!(!host.running);
        assert!(host.updates.is_empty());
        assert!(host.log.is_empty());

        // Daemon alive -> pushes fresh telemetry without reloading or toggling windows.
        widget_open(&mut host, &recipe, &p).unwrap();
        host.updates.clear();
        host.log.clear();

        widget_refresh(&mut host, &recipe).unwrap();
        assert_eq!(host.log, vec!["update"]);
        assert!(host
            .updates
            .iter()
            .any(|(k, v)| k == "w_volume" && v == "50%"));
        assert!(host
            .updates
            .iter()
            .any(|(k, v)| k == "w_brightness" && v == "70%"));
        assert!(host
            .updates
            .iter()
            .any(|(k, v)| k == "w_media_track" && v == "Artist - Song"));
    }

    #[test]
    fn resolve_eww_bin_prefers_path_then_home_local_bin_then_fallback() {
        use std::ffi::OsStr;
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

        let root = std::path::PathBuf::from(format!(
            "/tmp/vela-resolve-eww-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Cleanup(root.clone());

        let bin_with_eww = root.join("with_eww");
        let bin_empty = root.join("empty");
        let home_with_local = root.join("home_local");
        let local_bin = home_with_local.join(".local/bin");
        for d in [&bin_with_eww, &bin_empty, &local_bin] {
            fs::create_dir_all(d).unwrap();
        }
        let path_eww = bin_with_eww.join("eww");
        fs::write(&path_eww, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&path_eww, fs::Permissions::from_mode(0o700)).unwrap();

        let local_eww = local_bin.join("eww");
        fs::write(&local_eww, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&local_eww, fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(
            resolve_eww_bin_with(Some(bin_with_eww.as_os_str()), Some(&home_with_local)),
            path_eww.to_str().unwrap()
        );
        assert_eq!(
            resolve_eww_bin_with(Some(bin_empty.as_os_str()), Some(&home_with_local)),
            local_eww.to_str().unwrap()
        );
        assert_eq!(
            resolve_eww_bin_with(Some(OsStr::new("")), Some(&bin_empty)),
            "eww"
        );
    }

    #[test]
    fn switcher_and_power_modals_start_in_zero_mode_and_return_to_zero_ram() {
        let mut host = FakeEwwHost::new();
        let p = theme::load(theme::bundled_dir(), "forest").unwrap();
        let zero = Recipe::daily(Mode::Zero, Some(Theme::Forest));

        // Opening switcher in Zero starts daemon, opens vela_switcher, watches outside clicks.
        modal_open(&mut host, &zero, &p, render::SWITCHER_WINDOW).unwrap();
        assert!(host.running);
        assert_eq!(host.windows, vec!["vela_switcher"]);
        assert!(host.log.iter().any(|l| l == "watch:vela_switcher"));

        // Opening power closes switcher cleanly so modals never overlap.
        modal_open(&mut host, &zero, &p, render::POWER_WINDOW).unwrap();
        assert_eq!(host.windows, vec!["vela_power"]);
        assert!(host.log.iter().any(|l| l == "watch:vela_power"));

        // Closing power in Zero stops daemon and removes state (0 MB RAM).
        modal_close(&mut host, render::POWER_WINDOW).unwrap();
        assert!(!host.running);
        assert!(host.state.is_none());

        // With an active Core bar, closing switcher leaves bar and daemon running.
        let core = Recipe::daily(Mode::Core, Some(Theme::Forest));
        apply_bar(&mut host, &core, &p).unwrap();
        assert_eq!(host.windows, vec!["vela_bar_top"]);
        assert_eq!(
            modal_toggle(&mut host, &core, &p, render::SWITCHER_WINDOW).unwrap(),
            WidgetOutcome::Opened
        );
        assert_eq!(host.windows, vec!["vela_bar_top", "vela_switcher"]);
        assert_eq!(
            modal_toggle(&mut host, &core, &p, render::SWITCHER_WINDOW).unwrap(),
            WidgetOutcome::Closed
        );
        assert!(host.running);
        assert_eq!(host.windows, vec!["vela_bar_top"]);
    }

    #[test]
    fn apply_bar_unconditionally_closes_other_bars_even_when_active_windows_is_empty() {
        let mut host = FakeEwwHost::new();
        host.running = true;
        // Simulate Eww returning an empty active-windows list mid-reload.
        host.windows.clear();
        let p = palette();

        let mut recipe = Recipe::daily(Mode::Pulse, Some(Theme::Forest));
        recipe.edge = Edge::Bottom;
        apply_bar(&mut host, &recipe, &p).unwrap();
        assert!(host.log.iter().any(|l| {
            l == "close:vela_bar_top,vela_bar_bottom,vela_bar_left,vela_bar_right,vela_widget,vela_power,vela_switcher"
        }));
        assert!(host.log.iter().any(|l| l == "reset_padding"));
        assert_eq!(host.windows, vec!["vela_bar_bottom"]);

        // Hidden in Zero unconditionally closes all 7 managed windows and stops daemon.
        host.log.clear();
        host.windows.clear();
        let zero = Recipe::daily(Mode::Zero, Some(Theme::Forest));
        apply_bar(&mut host, &zero, &p).unwrap();
        assert!(host.log.iter().any(|l| {
            l == "close:vela_bar_top,vela_bar_bottom,vela_bar_left,vela_bar_right,vela_widget,vela_power,vela_switcher"
        }));
        assert!(!host.running);
    }

    #[test]
    fn apply_bar_closes_open_modals_before_reload_and_resets_widget_state() {
        let mut host = FakeEwwHost::new();
        let p = palette();

        let core = Recipe::daily(Mode::Core, Some(Theme::Abyss));
        apply_bar(&mut host, &core, &p).unwrap();
        widget_open(&mut host, &core, &p).unwrap();
        assert_eq!(host.windows, vec!["vela_bar_top", "vela_widget"]);
        assert!(host.state.as_ref().unwrap().widget_open);

        // Switching theme while Control Center is open must close all 7 managed windows
        // before rewriting config & reloading, and write widget_open = false.
        host.log.clear();
        let forest_palette = theme::load(theme::bundled_dir(), "forest").unwrap();
        let next = Recipe::daily(Mode::Core, Some(Theme::Forest));
        apply_bar(&mut host, &next, &forest_palette).unwrap();

        let close_pos = host
            .log
            .iter()
            .position(|l| {
                l == "close:vela_bar_top,vela_bar_bottom,vela_bar_left,vela_bar_right,vela_widget,vela_power,vela_switcher"
            })
            .expect("expected 7-window close");
        let write_pos = host
            .log
            .iter()
            .position(|l| l == "write_config")
            .expect("expected write_config");
        assert!(close_pos < write_pos, "must close modals before rewriting config");
        assert_eq!(host.windows, vec!["vela_bar_top"]);
        assert_eq!(
            host.state,
            Some(EwwState {
                bar_window: Some("vela_bar_top".into()),
                widget_open: false,
            })
        );
    }

    #[test]
    fn bar_edge_pref_roundtrips_and_ignores_invalid_values() {
        use std::os::unix::fs::DirBuilderExt;
        let root = std::path::PathBuf::from(format!(
            "/tmp/vela-edge-pref-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Cleanup(root.clone());

        assert_eq!(read_bar_edge_pref(&root), None);
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right, Edge::Hidden] {
            write_bar_edge_pref(&root, edge).unwrap();
            assert_eq!(read_bar_edge_pref(&root), Some(edge));
        }
        fs::write(root.join(BAR_EDGE_PREF_FILE), "bogus\n").unwrap();
        assert_eq!(read_bar_edge_pref(&root), None);
    }
}
