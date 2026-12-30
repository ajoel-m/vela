use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

const BARS: [(&str, &str); 5] = [
    ("log", "current.ini"),
    ("secondary", "current.ini"),
    ("top", "current.ini"),
    ("primary", "current.ini"),
    ("primary", "workspace.ini"),
];
const MODE: &str = ".cache/bspwm-polybar-mode";

fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file exceeds read limit"));
    }
    Ok(data)
}

enum Mode {
    Normal,
    Hidden,
    Expanded,
}

fn controller_mode(home: &Path, uid: u32) -> Result<Mode, String> {
    let path = home.join(MODE);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Mode::Normal),
        Ok(meta) if meta.is_file() && meta.uid() == uid => {}
        _ => return Err("unsafe or unreadable Polybar controller mode file".into()),
    }
    match read(&path, b"expanded\n".len() as u64).as_deref() {
        Ok(b"normal" | b"normal\n") => Ok(Mode::Normal),
        Ok(b"hidden" | b"hidden\n") => Ok(Mode::Hidden),
        Ok(b"expanded" | b"expanded\n") => Ok(Mode::Expanded),
        _ => Err("invalid Polybar controller mode".into()),
    }
}

fn require_normal(home: &Path, uid: u32) -> Result<(), String> {
    match controller_mode(home, uid)? {
        Mode::Normal => Ok(()),
        _ => Err("Polybar operations require normal controller mode".into()),
    }
}

fn profile_skip(home: &Path, uid: u32) -> Result<Option<&'static str>, String> {
    // This is an interlock, not journal recovery; unreadable or malformed
    // entries fail closed and prevent profile refresh.
    match crate::bar_fullscreen::state_status(home)? {
        crate::bar_fullscreen::FullscreenStateStatus::Absent => {}
        crate::bar_fullscreen::FullscreenStateStatus::StaleSession => {
            return Ok(Some(
                "stale fullscreen recovery from a previous session; run `vela recover` or `vela bar fullscreen exit`",
            ));
        }
        crate::bar_fullscreen::FullscreenStateStatus::Active
        | crate::bar_fullscreen::FullscreenStateStatus::Unreadable => {
            return Ok(Some("fullscreen recovery is pending"));
        }
    }
    if crate::native::space_pending(home)? {
        return Ok(Some("full workspace recovery is pending; run `vela space exit` first"));
    }
    match controller_mode(home, uid)? {
        Mode::Normal => Ok(None),
        Mode::Hidden => Ok(Some("controller mode is hidden")),
        Mode::Expanded => Ok(Some("controller mode is expanded")),
    }
}

fn slot(home: &Path, argv: &[u8]) -> Option<usize> {
    let mut args = argv.strip_suffix(b"\0")?.split(|&b| b == 0);
    let executable = args.next()?;
    let bar = args.next()?;
    if (executable != b"polybar"
        && !(executable.starts_with(b"/") && executable.ends_with(b"/polybar")))
        || args.next()? != b"-c"
    {
        return None;
    }
    let config = args.next()?;
    if args.next().is_some() {
        return None;
    }
    BARS.iter().position(|(name, file)| {
        bar == name.as_bytes()
            && config == home.join(".config/polybar").join(file).as_os_str().as_bytes()
    })
}

fn start_time(dir: &Path) -> io::Result<u64> {
    let bytes = read(&dir.join("stat"), 4096)?;
    // The comm field is parenthesized and may contain spaces or ')'.
    std::str::from_utf8(&bytes).ok()
        .and_then(|line| line.rsplit_once(") "))
        .and_then(|(_, fields)| fields.split_whitespace().nth(19))
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid process start time"))
}

#[derive(PartialEq)]
struct Identity {
    slot: usize,
    start: u64,
    argv: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) pid: u32,
    pub(crate) start: u64,
}

type Targets = [Option<(u32, Identity)>; BARS.len()];

struct Scan<'a> {
    home: &'a Path,
    proc: &'a Path,
    binary: fs::Metadata,
    uid: u32,
}

impl Scan<'_> {
    fn inspect(&self, pid: u32) -> Result<Option<Identity>, String> {
        let dir = self.proc.join(pid.to_string());
        let probe = || -> io::Result<Option<Identity>> {
            if fs::metadata(&dir)?.uid() != self.uid || read(&dir.join("comm"), 64)? != b"polybar\n" {
                return Ok(None);
            }
            let start = start_time(&dir)?;
            let argv = read(&dir.join("cmdline"), 8192)?;
            let Some(slot) = slot(self.home, &argv) else {
                return Ok(None);
            };
            let exe = fs::metadata(dir.join("exe"))?;
            if (exe.dev(), exe.ino()) != (self.binary.dev(), self.binary.ino())
                || start_time(&dir)? != start
            {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "unverified Polybar process identity"));
            }
            Ok(Some(Identity { slot, start, argv }))
        };
        match probe() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            result => result.map_err(|e| format!("cannot verify Polybar PID {pid}: {e}")),
        }
    }
    fn complete(&self) -> Result<Targets, String> {
        let mut targets: Targets = std::array::from_fn(|_| None);
        for entry in fs::read_dir(self.proc).map_err(|e| format!("cannot enumerate processes: {e}"))? {
            let entry = entry.map_err(|e| format!("cannot enumerate processes: {e}"))?;
            let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()).filter(|pid| *pid > 1) else {
                continue;
            };
            if let Some(identity) = self.inspect(pid)? {
                let target = &mut targets[identity.slot];
                if target.is_some() {
                    return Err(format!("duplicate regular Polybar instance: {:?}", BARS[identity.slot]));
                }
                *target = Some((pid, identity));
            }
        }
        for (target, (bar, config)) in targets.iter().zip(BARS) {
            if target.is_none() {
                return Err(format!("missing verified Polybar instance: {bar} ({config})"));
            }
        }
        Ok(targets)
    }

    fn matches(&self, slot: usize, target: Target) -> Result<bool, String> {
        Ok(self.inspect(target.pid)?.is_some_and(|id| id.slot == slot && id.start == target.start))
    }
}

fn reload(
    home: &Path,
    proc: &Path,
    binary: &Path,
    uid: u32,
    mut before_ipc: impl FnMut() -> Result<(), String>,
    mut send: impl FnMut(u32) -> Result<(), String>,
) -> Result<(), String> {
    require_normal(home, uid)?;
    let binary = fs::metadata(binary).map_err(|e| format!("cannot verify Polybar executable: {e}"))?;
    let scan = Scan { home, proc, binary, uid };
    let targets = scan.complete()?;

    for (completed, (pid, expected)) in targets.into_iter().flatten().enumerate() {
        let mut attempt = || -> Result<(), String> {
            require_normal(home, uid)?;
            before_ipc()?;
            if scan.inspect(pid)?.as_ref() != Some(&expected) {
                return Err("Polybar process identity changed".into());
            }
            send(pid)
        };
        attempt().map_err(|e| format!(
            "Polybar reload stopped at PID {pid}: {completed}/5 IPC requests succeeded; current result may be unknown: {e}"
        ))?;
    }
    Ok(())
}

fn executable(name: &str) -> Result<PathBuf, String> {
    let paths = env::var_os("PATH").ok_or("missing PATH")?;
    env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|file| fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
        .ok_or_else(|| format!("cannot find executable {name} on PATH"))
}

fn ipc_command(timeout: &Path, ipc: &Path, pid: u32, action: &str) -> Command {
    let mut command = Command::new(timeout);
    command.args(["--kill-after=1s", "2s"]).arg(ipc)
        .args(["-p", &pid.to_string(), "cmd", action]);
    command
}

fn uid() -> Result<u32, String> {
    Ok(fs::metadata("/proc/self").map_err(|e| format!("cannot verify current process owner: {e}"))?.uid())
}

pub(crate) fn controller_block(home: &Path) -> Result<Option<&'static str>, String> {
    match controller_mode(home, uid()?)? {
        Mode::Normal => Ok(None),
        Mode::Hidden => Ok(Some("hidden")),
        Mode::Expanded => Ok(Some("expanded")),
    }
}

pub(crate) struct RegularIdentity<'a>(Scan<'a>);

impl<'a> RegularIdentity<'a> {
    pub(crate) fn new(home: &'a Path) -> Result<Self, String> {
        let binary = fs::metadata(executable("polybar")?).map_err(|e| format!("cannot verify Polybar executable: {e}"))?;
        Ok(Self(Scan { home, proc: Path::new("/proc"), binary, uid: uid()? }))
    }

    pub(crate) fn identify(&self, pid: u32) -> Result<Option<(usize, Target)>, String> {
        Ok(self.0.inspect(pid)?.map(|id| (id.slot, Target { pid, start: id.start })))
    }
}

pub(crate) fn wm_identity(pid: u32) -> Result<Target, String> {
    let dir = Path::new("/proc").join(pid.to_string());
    let owner = uid()?;
    let binary = executable("bspwm")?;
    let checked = || -> io::Result<Option<Target>> {
        let start = start_time(&dir)?;
        let exe = fs::metadata(dir.join("exe"))?;
        let binary = fs::metadata(&binary)?;
        if fs::metadata(&dir)?.uid() != owner || read(&dir.join("comm"), 64)? != b"bspwm\n"
            || (exe.dev(), exe.ino()) != (binary.dev(), binary.ino()) || start_time(&dir)? != start
        {
            return Ok(None);
        }
        Ok(Some(Target { pid, start }))
    };
    checked().ok().flatten().ok_or_else(|| "cannot verify the current bspwm process".into())
}

pub(crate) fn same_process(target: Target) -> Result<bool, String> {
    let dir = Path::new("/proc").join(target.pid.to_string());
    match start_time(&dir) {
        Ok(start) => Ok(start == target.start),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot check whether an original process exited: {e}")),
    }
}

pub(crate) struct RegularBars<'a> {
    scan: Scan<'a>,
    timeout: PathBuf,
    ipc: PathBuf,
}

impl<'a> RegularBars<'a> {
    pub(crate) fn new(home: &'a Path) -> Result<Self, String> {
        let uid = uid()?;
        let binary = fs::metadata(executable("polybar")?).map_err(|e| format!("cannot verify Polybar executable: {e}"))?;
        Ok(Self {
            scan: Scan { home, proc: Path::new("/proc"), binary, uid },
            timeout: executable("timeout")?,
            ipc: executable("polybar-msg")?,
        })
    }

    pub(crate) fn normal(&self) -> Result<(), String> {
        require_normal(self.scan.home, self.scan.uid)
    }

    pub(crate) fn targets(&self) -> Result<[Target; BARS.len()], String> {
        self.scan.complete()?.into_iter().flatten().map(|(pid, id)| Target { pid, start: id.start })
            .collect::<Vec<_>>().try_into().map_err(|_| "unexpected regular bar count".into())
    }

    pub(crate) fn send(&self, slot: usize, target: Target, hide: bool) -> Result<bool, String> {
        self.normal()?;
        if !self.scan.matches(slot, target)? {
            return Ok(false);
        }
        send(&self.timeout, &self.ipc, target.pid, if hide { "hide" } else { "show" })?;
        Ok(true)
    }
}

fn send(timeout: &Path, ipc: &Path, pid: u32, action: &str) -> Result<(), String> {
    let status = ipc_command(timeout, ipc, pid, action).status().map_err(|e| format!("cannot run timeout: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("polybar-msg or timeout exited with {status}"))
    }
}

pub(crate) fn home() -> Result<PathBuf, String> {
    let home = env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .ok_or("bar reload requires an absolute HOME")?;
    crate::state::validate_dir(&home)?;
    Ok(home)
}

fn reload_regular(home: &Path, uid: u32, before_ipc: impl FnMut() -> Result<(), String>) -> Result<(), String> {
    let polybar = executable("polybar")?;
    let timeout = executable("timeout")?;
    let ipc = executable("polybar-msg")?;
    reload(home, Path::new("/proc"), &polybar, uid, before_ipc, |pid| send(&timeout, &ipc, pid, "restart"))?;
    println!("Sent targeted restart requests to the five regular Polybar instances.");
    Ok(())
}

pub fn run() -> Result<(), String> {
    let home = home()?;
    let owner = uid()?;
    crate::native::with_bar_lock_if_present(&home, || {
        if crate::bar_fullscreen::clear_stale_already_locked(&home)? {
            println!("Cleared stale fullscreen bar state from a previous boot or X session.");
        }
        if let Some(reason) = profile_skip(&home, owner)? {
            return Err(format!("bar reload blocked: {reason}"));
        }
        reload_regular(&home, owner, || match profile_skip(&home, owner)? {
            None => Ok(()),
            Some(reason) => Err(format!("bar reload no longer safe: {reason}")),
        })
    })
}

pub(crate) fn refresh_block(home: &Path) -> Result<Option<&'static str>, String> {
    profile_skip(home, uid()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::path::PathBuf;
    use std::process;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("bar-reload-{label}-{}", process::id()));
            fs::create_dir(&root).unwrap();
            fs::create_dir(root.join("proc")).unwrap();
            fs::create_dir(root.join(".cache")).unwrap();
            fs::write(root.join("polybar"), "known executable identity").unwrap();
            let fixture = Self(root);
            for (i, (bar, config)) in BARS.into_iter().enumerate() {
                fixture.add(101 + i as u32, bar, config, "");
            }
            fixture
        }

        fn add(&self, pid: u32, bar: &str, config: &str, suffix: &str) {
            let dir = self.0.join("proc").join(pid.to_string());
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("comm"), "polybar\n").unwrap();
            let argv0 = if pid == 102 { "/usr/bin/polybar" } else { "polybar" };
            let config = self.0.join(".config/polybar").join(config);
            fs::write(dir.join("cmdline"), format!("{argv0}\0{bar}\0-c\0{}\0{suffix}", config.display())).unwrap();
            self.start(pid, 1000);
            fs::hard_link(self.0.join("polybar"), dir.join("exe")).unwrap();
        }

        fn start(&self, pid: u32, tick: u32) {
            fs::write(self.0.join(format!("proc/{pid}/stat")),
                format!("{pid} (polybar) S {}{tick} 0\n", "0 ".repeat(18))).unwrap();
        }

        fn run(&self, send: impl FnMut(u32) -> Result<(), String>) -> Result<(), String> {
            reload(&self.0, &self.0.join("proc"), &self.0.join("polybar"),
                fs::metadata(&self.0).unwrap().uid(), || Ok(()), send)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn targets_only_the_five_regular_instances() {
        let f = Fixture::new("targets");
        f.add(106, "terciary", "current.ini", "");
        f.add(107, "primary", "other.ini", "");
        f.add(108, "primary", "current.ini", "--reload\0");
        f.add(109, "preview", "current.ini", "");
        let mut calls = Vec::new();
        f.run(|pid| { calls.push(pid); Ok(()) }).unwrap();
        assert_eq!(calls, [101, 102, 103, 104, 105]);
        assert_eq!(fs::read_dir(f.0.join(".cache")).unwrap().count(), 0);
        fs::write(f.0.join(MODE), "normal").unwrap();
        calls.clear();
        f.run(|pid| { calls.push(pid); Ok(()) }).unwrap();
        assert_eq!(calls, [101, 102, 103, 104, 105]);
        assert_eq!(fs::read(f.0.join(MODE)).unwrap(), b"normal");
        let command = ipc_command(Path::new("/fake/timeout"), Path::new("/fake/polybar-msg"), 104, "restart");
        assert_eq!(command.get_program(), "/fake/timeout");
        assert!(command.get_args().eq(
            ["--kill-after=1s", "2s", "/fake/polybar-msg", "-p", "104", "cmd", "restart"]
        ));
        let scan = Scan {
            home: &f.0, proc: &f.0.join("proc"), binary: fs::metadata(f.0.join("polybar")).unwrap(),
            uid: fs::metadata(&f.0).unwrap().uid(),
        };
        let target = Target { pid: 104, start: 1000 };
        assert!(scan.matches(3, target).unwrap());
        assert!(!scan.matches(4, target).unwrap());
        f.start(104, 1001);
        assert!(!scan.matches(3, target).unwrap());
    }

    #[test]
    fn profile_rechecks_for_pending_fullscreen_recovery_before_every_ipc() {
        let f = Fixture::new("profile-guard");
        let uid = fs::metadata(&f.0).unwrap().uid();
        let path = f.0.join(crate::native::FULLSCREEN_STATE);
        fs::create_dir(path.parent().unwrap()).unwrap();
        assert_eq!(profile_skip(&f.0, uid).unwrap(), None);
        let mut calls = Vec::new();
        let error = reload(
            &f.0, &f.0.join("proc"), &f.0.join("polybar"), uid,
            || match profile_skip(&f.0, uid)? {
                None => Ok(()),
                Some(reason) => Err(reason.into()),
            },
            |pid| {
                calls.push(pid);
                fs::create_dir(&path).unwrap();
                Ok(())
            },
        ).unwrap_err();
        assert_eq!(calls, [101]);
        assert!(error.contains("1/5") && error.contains("fullscreen recovery is pending"), "{error}");
        assert!(path.is_dir());
    }

    #[test]
    fn profile_rechecks_for_workspace_space_recovery() {
        let f = Fixture::new("space-guard");
        let uid = fs::metadata(&f.0).unwrap().uid();
        let state = f.0.join(".vela/bar-space.state");
        fs::create_dir(state.parent().unwrap()).unwrap();
        let mut calls = Vec::new();
        let result = reload(
            &f.0, &f.0.join("proc"), &f.0.join("polybar"), uid,
            || profile_skip(&f.0, uid)?.map_or(Ok(()), |reason| Err(reason.into())),
            |pid| { calls.push(pid); fs::write(&state, "pending\n").unwrap(); Ok(()) },
        );
        assert!(result.unwrap_err().contains("vela space exit"));
        assert_eq!(calls, [101]);
        assert_eq!(fs::read_to_string(state).unwrap(), "pending\n");
    }

    #[test]
    fn rejects_controller_mode_and_ambiguous_or_unverified_instances_before_sending() {
        let f = Fixture::new("invalid");
        let mode = f.0.join(".cache/bspwm-polybar-mode");
        for value in ["hidden\n", "expanded\n", "bogus\n", "normal\nother\n"] {
            fs::write(&mode, value).unwrap();
            assert!(f.run(|_| panic!("unsound IPC target")).is_err());
        }
        fs::write(&mode, "normal\n").unwrap();
        f.add(106, "primary", "workspace.ini", "");
        assert!(f.run(|_| panic!("duplicate target")).is_err());
        fs::remove_dir_all(f.0.join("proc/106")).unwrap();
        let exe = f.0.join("proc/105/exe");
        fs::remove_file(&exe).unwrap();
        fs::write(&exe, "different executable").unwrap();
        assert!(f.run(|_| panic!("wrong executable")).is_err());
        fs::remove_dir_all(f.0.join("proc/105")).unwrap();
        assert!(f.run(|_| panic!("missing target")).is_err());
    }

    #[test]
    fn stops_on_changed_identity_or_ipc_failure_and_reports_progress() {
        let f = Fixture::new("partial");
        let mut calls = Vec::new();
        let error = f.run(|pid| {
            calls.push(pid);
            f.start(102, 1001);
            Ok(())
        }).unwrap_err();
        assert_eq!(calls, [101]);
        assert!(error.contains("1/5") && error.contains("identity"), "{error}");

        let args = f.0.join("proc/102/cmdline");
        let original_args = fs::read(&args).unwrap();
        calls.clear();
        let error = f.run(|pid| {
            calls.push(pid);
            fs::write(&args, original_args.strip_prefix(b"/usr/bin/").unwrap()).unwrap();
            Ok(())
        }).unwrap_err();
        assert_eq!(calls, [101]);
        assert!(error.contains("1/5") && error.contains("identity"), "{error}");
        fs::write(&args, original_args).unwrap();

        calls.clear();
        let error = f.run(|pid| {
            calls.push(pid);
            if pid == 102 { Err("fake IPC failure".into()) } else { Ok(()) }
        }).unwrap_err();
        assert_eq!(calls, [101, 102]);
        assert!(error.contains("1/5") && error.contains("fake IPC failure"), "{error}");
    }
}
