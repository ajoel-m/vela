use crate::state;
use crate::studio::recipe::Edge;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const DEFAULT_THICKNESS: u32 = 32;
const HEADER: &str = "VELA PADDING 1\n";
const BACKUP_FILE: &str = "padding.backup";
const MAX_PADDING: u32 = 4096;
const MAX_BACKUP_BYTES: u64 = 512;

const EDGE_KEYS: [&str; 4] = [
    "top_padding",
    "bottom_padding",
    "left_padding",
    "right_padding",
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct MonitorPadding {
    pub(crate) top: u32,
    pub(crate) bottom: u32,
    pub(crate) left: u32,
    pub(crate) right: u32,
}

impl MonitorPadding {
    pub(crate) const fn zero() -> Self {
        Self {
            top: 0,
            bottom: 0,
            left: 0,
            right: 0,
        }
    }

    pub(crate) fn primary_thickness(self, fallback: u32) -> u32 {
        [self.top, self.bottom, self.left, self.right]
            .into_iter()
            .find(|&value| value > 0)
            .unwrap_or(fallback)
    }

    pub(crate) const fn for_edge(edge: Edge, thickness: u32) -> Self {
        match edge {
            Edge::Top => Self {
                top: thickness,
                ..Self::zero()
            },
            Edge::Bottom => Self {
                bottom: thickness,
                ..Self::zero()
            },
            Edge::Left => Self {
                left: thickness,
                ..Self::zero()
            },
            Edge::Right => Self {
                right: thickness,
                ..Self::zero()
            },
            Edge::Original | Edge::Hidden => Self::zero(),
        }
    }

    pub(crate) const fn as_array(self) -> [u32; 4] {
        [self.top, self.bottom, self.left, self.right]
    }

    pub(crate) const fn from_array(values: [u32; 4]) -> Self {
        Self {
            top: values[0],
            bottom: values[1],
            left: values[2],
            right: values[3],
        }
    }

    pub(crate) fn validate(self) -> Result<(), String> {
        if self.as_array().iter().any(|&v| v > MAX_PADDING) {
            return Err(format!("monitor padding exceeds maximum ({MAX_PADDING})"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PaddingSnapshot {
    pub(crate) monitor: String,
    pub(crate) padding: MonitorPadding,
}

impl PaddingSnapshot {
    pub(crate) fn encode(&self) -> Result<String, String> {
        validate_monitor_name(&self.monitor)?;
        self.padding.validate()?;
        Ok(format!(
            "{HEADER}monitor={}\ntop={}\nbottom={}\nleft={}\nright={}\n",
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
            .ok_or("invalid padding backup header")?
            .split('\n');
        let mut field = |key| {
            lines
                .next()
                .and_then(|line| line.split_once('='))
                .filter(|(actual, _)| *actual == key)
                .map(|(_, value)| value)
                .ok_or_else(|| format!("expected padding backup field {key}"))
        };
        let monitor = field("monitor")?.to_owned();
        validate_monitor_name(&monitor)?;
        let parse_edge = |raw: &str| {
            raw.parse::<u32>()
                .map_err(|_| "invalid padding value in backup".to_owned())
        };
        let padding = MonitorPadding {
            top: parse_edge(field("top")?)?,
            bottom: parse_edge(field("bottom")?)?,
            left: parse_edge(field("left")?)?,
            right: parse_edge(field("right")?)?,
        };
        if lines.next().is_some() {
            return Err("unexpected data in padding backup".into());
        }
        padding.validate()?;
        Ok(Self { monitor, padding })
    }
}

pub(crate) fn validate_monitor_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 64
        || name.bytes().any(|b| !b.is_ascii_graphic())
    {
        return Err("invalid bspwm monitor name".into());
    }
    Ok(())
}

pub(crate) trait PaddingHost {
    fn active_monitor(&self) -> Result<String, String>;
    fn read_padding(&self, monitor: &str) -> Result<MonitorPadding, String>;
    fn write_padding(&mut self, monitor: &str, padding: MonitorPadding) -> Result<(), String>;
    fn read_backup(&self) -> Result<Option<PaddingSnapshot>, String>;
    fn write_backup(&mut self, snapshot: &PaddingSnapshot) -> Result<(), String>;
    fn remove_backup(&mut self) -> Result<(), String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum SyncOutcome {
    Synced(MonitorPadding),
    Restored(MonitorPadding),
    Unchanged,
    Skipped(String),
}

pub(crate) fn backup_exists(vela_dir: &Path) -> bool {
    fs::symlink_metadata(vela_dir.join(BACKUP_FILE)).is_ok()
}

pub(crate) fn apply_edge(
    host: &mut impl PaddingHost,
    edge: Edge,
    fallback_thickness: u32,
) -> Result<MonitorPadding, String> {
    apply_edge_with(host, edge, fallback_thickness, false)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn apply_edge_exact(
    host: &mut impl PaddingHost,
    edge: Edge,
    thickness: u32,
) -> Result<MonitorPadding, String> {
    apply_edge_with(host, edge, thickness, true)
}

fn apply_edge_with(
    host: &mut impl PaddingHost,
    edge: Edge,
    thickness: u32,
    exact: bool,
) -> Result<MonitorPadding, String> {
    if thickness > MAX_PADDING {
        return Err(format!("padding exceeds maximum ({MAX_PADDING})"));
    }
    let monitor = host.active_monitor()?;
    validate_monitor_name(&monitor)?;

    if edge == Edge::Original {
        if let Some(saved) = host.read_backup()? {
            if saved.monitor != monitor {
                return Err(format!(
                    "padding backup belongs to monitor {}, active monitor is {monitor}",
                    saved.monitor
                ));
            }
            host.write_padding(&saved.monitor, saved.padding)?;
            host.remove_backup()?;
            return Ok(saved.padding);
        }
        return host.read_padding(&monitor);
    }

    let original = match host.read_backup()? {
        Some(saved) => {
            if saved.monitor != monitor {
                return Err(format!(
                    "padding backup belongs to monitor {}, active monitor is {monitor}",
                    saved.monitor
                ));
            }
            saved.padding
        }
        None => {
            let current = host.read_padding(&monitor)?;
            current.validate()?;
            let snapshot = PaddingSnapshot {
                monitor: monitor.clone(),
                padding: current,
            };
            host.write_backup(&snapshot)?;
            current
        }
    };

    let target = match edge {
        Edge::Hidden => MonitorPadding::zero(),
        Edge::Top | Edge::Bottom | Edge::Left | Edge::Right => {
            let value = if exact {
                thickness
            } else {
                original.primary_thickness(thickness)
            };
            MonitorPadding::for_edge(edge, value)
        }
        Edge::Original => unreachable!(),
    };
    host.write_padding(&monitor, target)?;
    Ok(target)
}

pub(crate) fn sync_polybar_edge(
    host: &mut impl PaddingHost,
    edge: Edge,
) -> Result<SyncOutcome, String> {
    if edge == Edge::Original {
        if host.read_backup()?.is_some() {
            return restore(host).map(|saved| SyncOutcome::Restored(saved.padding));
        }
        return Ok(SyncOutcome::Unchanged);
    }
    if let Err(reason) = host.active_monitor() {
        return Ok(SyncOutcome::Skipped(reason));
    }
    apply_edge(host, edge, DEFAULT_THICKNESS).map(SyncOutcome::Synced)
}

pub(crate) fn restore(host: &mut impl PaddingHost) -> Result<PaddingSnapshot, String> {
    let Some(saved) = host.read_backup()? else {
        return Err("no padding backup to restore".into());
    };
    let monitor = host.active_monitor()?;
    validate_monitor_name(&monitor)?;
    if saved.monitor != monitor {
        return Err(format!(
            "padding backup belongs to monitor {}, active monitor is {monitor}",
            saved.monitor
        ));
    }
    host.write_padding(&saved.monitor, saved.padding)?;
    host.remove_backup()?;
    Ok(saved)
}

pub(crate) fn status(host: &impl PaddingHost) -> Result<String, String> {
    let monitor = host.active_monitor()?;
    let current = host.read_padding(&monitor)?;
    let backup = host.read_backup()?;
    let backup_line = match backup {
        Some(saved) => format!(
            "saved ({}: top={} bottom={} left={} right={})",
            saved.monitor,
            saved.padding.top,
            saved.padding.bottom,
            saved.padding.left,
            saved.padding.right,
        ),
        None => "none".into(),
    };
    Ok(format!(
        "Monitor: {monitor}\nPadding: top={} bottom={} left={} right={}\nBackup: {backup_line}",
        current.top, current.bottom, current.left, current.right
    ))
}

pub(crate) fn query_active_monitor() -> Result<String, String> {
    let output = Command::new("bspc")
        .args(["query", "-M", "--names"])
        .output()
        .map_err(|e| format!("cannot run bspc: {e}"))?;
    if !output.status.success() {
        return Err(format!("bspc query -M --names failed: {}", output.status));
    }
    let text = String::from_utf8(output.stdout).map_err(|_| "invalid bspc monitor output")?;
    let mut monitors = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = monitors
        .next()
        .ok_or("no active bspwm monitor found")?;
    if monitors.next().is_some() {
        return Err("padding requires a single bspwm monitor".into());
    }
    validate_monitor_name(first)?;
    Ok(first.to_owned())
}

pub(crate) fn read_monitor_padding(monitor: &str) -> Result<MonitorPadding, String> {
    validate_monitor_name(monitor)?;
    let mut values = [0u32; 4];
    for (slot, key) in values.iter_mut().zip(EDGE_KEYS) {
        let output = Command::new("bspc")
            .args(["config", "-m", monitor, key])
            .output()
            .map_err(|e| format!("cannot run bspc: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "bspc config -m {monitor} {key} failed: {}",
                output.status
            ));
        }
        let raw = String::from_utf8(output.stdout).map_err(|_| "invalid bspc padding output")?;
        *slot = raw
            .trim()
            .parse::<u32>()
            .map_err(|_| format!("invalid bspwm {key} value"))?;
    }
    let padding = MonitorPadding::from_array(values);
    padding.validate()?;
    Ok(padding)
}

pub(crate) fn write_monitor_padding(
    monitor: &str,
    padding: MonitorPadding,
) -> Result<(), String> {
    validate_monitor_name(monitor)?;
    padding.validate()?;
    let values = padding.as_array();
    // Zero any edges moving to 0 first so there is never stale multi-edge padding.
    for (key, value) in EDGE_KEYS.into_iter().zip(values) {
        if value == 0 {
            set_edge_padding(monitor, key, 0)?;
        }
    }
    for (key, value) in EDGE_KEYS.into_iter().zip(values) {
        if value > 0 {
            set_edge_padding(monitor, key, value)?;
        }
    }
    let actual = read_monitor_padding(monitor)?;
    if actual != padding {
        return Err("bspwm monitor padding readback mismatch".into());
    }
    Ok(())
}

fn set_edge_padding(monitor: &str, key: &str, value: u32) -> Result<(), String> {
    let text = value.to_string();
    let output = Command::new("bspc")
        .args(["config", "-m", monitor, key, &text])
        .output()
        .map_err(|e| format!("cannot run bspc: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "bspc config -m {monitor} {key} {text} failed: {}",
            output.status
        ));
    }
    Ok(())
}

pub(crate) fn set_ignore_ewmh_struts(ignore: bool) {
    let val = if ignore { "true" } else { "false" };
    let _ = Command::new("bspc")
        .args(["config", "ignore_ewmh_struts", val])
        .output();
}

pub(crate) fn reset_all_edges_best_effort() {
    if let Ok(monitor) = query_active_monitor() {
        let _ = write_monitor_padding(&monitor, MonitorPadding::zero());
    }
}

pub(crate) fn home_vela_dir() -> Result<PathBuf, String> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or("missing absolute HOME")?;
    state::validate_dir(&home)?;
    Ok(home.join(".vela"))
}

fn process_uid() -> Result<u32, String> {
    fs::metadata("/proc/self")
        .map(|meta| meta.uid())
        .map_err(|e| format!("cannot verify current process owner: {e}"))
}

pub(crate) fn ensure_private_vela_dir(dir: &Path, create: bool) -> Result<bool, String> {
    let uid = process_uid()?;
    let mut created = false;
    match fs::symlink_metadata(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound && !create => return Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if let Some(parent) = dir.parent() {
                state::validate_dir(parent)?;
            }
            match fs::DirBuilder::new().mode(0o700).create(dir) {
                Ok(()) => created = true,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("cannot create {dir:?}: {e}")),
            }
        }
        Err(e) => return Err(format!("cannot inspect {dir:?}: {e}")),
        Ok(_) => {}
    }
    state::validate_dir(dir)?;
    let meta = fs::symlink_metadata(dir).map_err(|e| format!("cannot inspect {dir:?}: {e}"))?;
    if created && meta.mode() & 0o777 != 0o700 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("cannot set private permissions on {dir:?}: {e}"))?;
        if let Some(parent) = dir.parent() {
            File::open(parent)
                .and_then(|d| d.sync_all())
                .map_err(|e| format!("cannot sync parent of {dir:?}: {e}"))?;
        }
    }
    let meta = fs::symlink_metadata(dir).map_err(|e| format!("cannot inspect {dir:?}: {e}"))?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o777 != 0o700 {
        return Err("expected a private ~/.vela directory (mode 700)".into());
    }
    Ok(true)
}

pub(crate) fn read_private_file(
    dir: &Path,
    filename: &str,
    limit: u64,
) -> Result<Option<String>, String> {
    if !ensure_private_vela_dir(dir, false)? {
        return Ok(None);
    }
    let uid = process_uid()?;
    let path = dir.join(filename);
    let meta = match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot inspect {filename}: {e}")),
        Ok(meta) => meta,
    };
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != uid
        || meta.mode() & 0o7777 != 0o600
        || meta.len() > limit
    {
        return Err(format!("unsafe or unsupported private file: {filename}"));
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {filename}: {e}"))?;
    Ok(Some(text))
}

pub(crate) fn write_private_file(
    dir: &Path,
    filename: &str,
    contents: &str,
) -> Result<(), String> {
    write_private_file_with_mode(dir, filename, contents, 0o600)
}

pub(crate) fn write_private_executable(
    dir: &Path,
    filename: &str,
    contents: &str,
) -> Result<(), String> {
    write_private_file_with_mode(dir, filename, contents, 0o700)
}

fn write_private_file_with_mode(
    dir: &Path,
    filename: &str,
    contents: &str,
    mode: u32,
) -> Result<(), String> {
    ensure_private_vela_dir(dir, true)?;
    let path = dir.join(filename);
    let tmp = dir.join(format!(".{filename}.vela-{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(mode)
        .open(&tmp)
        .map_err(|e| format!("cannot stage {filename}: {e}"))?;
    let result = file
        .set_permissions(fs::Permissions::from_mode(mode))
        .and_then(|_| file.write_all(contents.as_bytes()))
        .and_then(|_| file.sync_all())
        .and_then(|_| fs::rename(&tmp, &path))
        .and_then(|_| File::open(dir)?.sync_all());
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(format!("cannot write {filename}: {e}"));
    }
    Ok(())
}

pub(crate) fn remove_private_file(dir: &Path, filename: &str) -> Result<(), String> {
    ensure_private_vela_dir(dir, false)?;
    let path = dir.join(filename);
    fs::remove_file(&path)
        .and_then(|_| File::open(dir)?.sync_all())
        .map_err(|e| format!("cannot remove {filename}: {e}"))
}

pub(crate) struct BspcPaddingHost {
    vela_dir: PathBuf,
}

impl BspcPaddingHost {
    pub(crate) fn open() -> Result<Self, String> {
        Ok(Self {
            vela_dir: home_vela_dir()?,
        })
    }
}

impl PaddingHost for BspcPaddingHost {
    fn active_monitor(&self) -> Result<String, String> {
        query_active_monitor()
    }

    fn read_padding(&self, monitor: &str) -> Result<MonitorPadding, String> {
        read_monitor_padding(monitor)
    }

    fn write_padding(&mut self, monitor: &str, padding: MonitorPadding) -> Result<(), String> {
        write_monitor_padding(monitor, padding)
    }

    fn read_backup(&self) -> Result<Option<PaddingSnapshot>, String> {
        read_private_file(&self.vela_dir, BACKUP_FILE, MAX_BACKUP_BYTES)?
            .map(|text| PaddingSnapshot::decode(&text))
            .transpose()
    }

    fn write_backup(&mut self, snapshot: &PaddingSnapshot) -> Result<(), String> {
        let encoded = snapshot.encode()?;
        write_private_file(&self.vela_dir, BACKUP_FILE, &encoded)
    }

    fn remove_backup(&mut self) -> Result<(), String> {
        remove_private_file(&self.vela_dir, BACKUP_FILE)
    }
}

pub(crate) fn run(args: &[&str]) -> Result<(), String> {
    let mut host = BspcPaddingHost::open()?;
    match args {
        ["status"] => {
            println!("{}", status(&host)?);
            Ok(())
        }
        ["restore"] => {
            let saved = restore(&mut host)?;
            println!(
                "Restored original padding on {} (top={} bottom={} left={} right={}).",
                saved.monitor,
                saved.padding.top,
                saved.padding.bottom,
                saved.padding.left,
                saved.padding.right,
            );
            Ok(())
        }
        [edge] => {
            let edge: Edge = edge
                .parse()
                .map_err(|_| "Usage: vela padding <original|top|bottom|left|right|hidden|restore|status>")?;
            let applied = apply_edge(&mut host, edge, DEFAULT_THICKNESS)?;
            println!(
                "Padding ({}): top={} bottom={} left={} right={}",
                edge.as_str(),
                applied.top,
                applied.bottom,
                applied.left,
                applied.right,
            );
            Ok(())
        }
        _ => Err("Usage: vela padding <original|top|bottom|left|right|hidden|restore|status>".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeHost {
        monitor: String,
        padding: MonitorPadding,
        backup: Option<PaddingSnapshot>,
        backup_writes: usize,
        padding_writes: Vec<MonitorPadding>,
    }

    impl FakeHost {
        fn new(monitor: &str, padding: MonitorPadding) -> Self {
            Self {
                monitor: monitor.into(),
                padding,
                backup: None,
                backup_writes: 0,
                padding_writes: Vec::new(),
            }
        }
    }

    impl PaddingHost for FakeHost {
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
            self.padding_writes.push(padding);
            Ok(())
        }

        fn read_backup(&self) -> Result<Option<PaddingSnapshot>, String> {
            Ok(self.backup.clone())
        }

        fn write_backup(&mut self, snapshot: &PaddingSnapshot) -> Result<(), String> {
            self.backup = Some(snapshot.clone());
            self.backup_writes += 1;
            Ok(())
        }

        fn remove_backup(&mut self) -> Result<(), String> {
            self.backup = None;
            Ok(())
        }
    }

    #[test]
    fn edge_transitions_preserve_first_backup_and_prevent_stale_padding() {
        let initial = MonitorPadding {
            top: 44,
            bottom: 0,
            left: 0,
            right: 0,
        };
        let mut host = FakeHost::new("eDP-1", initial);

        assert_eq!(
            apply_edge(&mut host, Edge::Top, 32).unwrap(),
            MonitorPadding::for_edge(Edge::Top, 44)
        );
        assert_eq!(host.backup_writes, 1);

        assert_eq!(
            apply_edge(&mut host, Edge::Bottom, 32).unwrap(),
            MonitorPadding::for_edge(Edge::Bottom, 44)
        );
        assert_eq!(
            apply_edge(&mut host, Edge::Left, 32).unwrap(),
            MonitorPadding::for_edge(Edge::Left, 44)
        );
        assert_eq!(
            apply_edge(&mut host, Edge::Right, 32).unwrap(),
            MonitorPadding::for_edge(Edge::Right, 44)
        );
        assert_eq!(
            apply_edge(&mut host, Edge::Hidden, 32).unwrap(),
            MonitorPadding::zero()
        );
        // Original backup was recorded exactly once and never overwritten.
        assert_eq!(host.backup_writes, 1);
        assert_eq!(host.backup.as_ref().unwrap().padding, initial);

        let restored = restore(&mut host).unwrap();
        assert_eq!(restored.padding, initial);
        assert_eq!(host.padding, initial);
        assert!(host.backup.is_none());
        assert!(restore(&mut host).is_err());
    }

    #[test]
    fn uses_fallback_thickness_when_original_is_zero_and_original_edge_is_idempotent() {
        let mut host = FakeHost::new("DP-1", MonitorPadding::zero());

        assert_eq!(
            apply_edge(&mut host, Edge::Original, 32).unwrap(),
            MonitorPadding::zero()
        );
        assert_eq!(host.backup_writes, 0);
        assert!(host.padding_writes.is_empty());

        assert_eq!(
            apply_edge(&mut host, Edge::Left, 32).unwrap(),
            MonitorPadding {
                top: 0,
                bottom: 0,
                left: 32,
                right: 0,
            }
        );
        assert_eq!(host.backup_writes, 1);

        assert_eq!(
            apply_edge(&mut host, Edge::Original, 32).unwrap(),
            MonitorPadding::zero()
        );
        assert!(host.backup.is_none());
    }

    #[test]
    fn exact_thickness_overrides_original_while_preserving_backup_for_restore() {
        let initial = MonitorPadding {
            top: 32,
            bottom: 0,
            left: 0,
            right: 0,
        };
        let mut host = FakeHost::new("eDP-1", initial);

        assert_eq!(
            apply_edge_exact(&mut host, Edge::Left, 44).unwrap(),
            MonitorPadding::for_edge(Edge::Left, 44)
        );
        assert_eq!(host.backup.as_ref().unwrap().padding, initial);
        assert_eq!(
            sync_polybar_edge(&mut host, Edge::Original).unwrap(),
            SyncOutcome::Restored(initial)
        );
        assert!(host.backup.is_none());
        assert_eq!(
            sync_polybar_edge(&mut host, Edge::Original).unwrap(),
            SyncOutcome::Unchanged
        );
    }

    #[test]
    fn snapshot_encoding_roundtrips_and_rejects_malformed_data() {
        let snap = PaddingSnapshot {
            monitor: "HDMI-A-1".into(),
            padding: MonitorPadding {
                top: 32,
                bottom: 8,
                left: 0,
                right: 4,
            },
        };
        let encoded = snap.encode().unwrap();
        assert!(encoded.starts_with(HEADER));
        assert_eq!(PaddingSnapshot::decode(&encoded).unwrap(), snap);

        for bad in [
            encoded.replace("VELA PADDING 1", "VELA PADDING 2"),
            encoded.replace("top=32", "top=-1"),
            encoded.replace("monitor=HDMI-A-1", "monitor=bad name"),
            format!("{encoded}extra=1\n"),
            encoded.trim_end().to_owned(),
        ] {
            assert!(PaddingSnapshot::decode(&bad).is_err(), "{bad:?}");
        }
    }
}
