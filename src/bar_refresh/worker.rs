use super::COUNT;
use crate::bar_reload::Target;
use std::{fs, io::{BufRead, BufReader, Read, Write}, os::unix::fs::MetadataExt, path::{Path, PathBuf}, process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio}};

const SCRIPT: &str = include_str!("pidfd_worker.py");
const POLYBAR: &str = "/usr/bin/polybar";
const PYTHON: &str = "/usr/bin/python3";
const TIMEOUT: &str = "/usr/bin/timeout";
const BUILD_BUDGET: &str = "2s";
const WORKER_BUDGET: &str = "50s";

fn timed_helper(timeout: &Path, program: &Path, budget: &str) -> Command {
    let mut command = Command::new(timeout);
    // Supervise only our direct child; never signal a desktop process group.
    command.args(["--foreground", "--kill-after=1s", budget]).arg(program);
    command
}

fn deadline_error(status: ExitStatus, helper: &str) -> Option<String> {
    match status.code() {
        Some(124) => Some(format!("{helper} timed out")),
        Some(137) => Some(format!("{helper} was terminated or exceeded its deadline")),
        _ => None,
    }
}

fn package_tool(name: &str) -> Result<(PathBuf, fs::Metadata), String> {
    let checked = || -> std::io::Result<_> {
        let uid = fs::metadata("/proc/self")?.uid();
        let canonical = fs::canonicalize(name)?;
        let metadata = fs::metadata(&canonical)?;
        if uid == 0 || canonical.parent() != Some(Path::new("/usr/bin")) || !metadata.is_file()
            || metadata.uid() == uid || metadata.mode() & 0o6022 != 0 || metadata.mode() & 0o111 == 0
        {
            return Err(std::io::Error::other("not an approved system executable"));
        }
        for directory in ["/usr", "/usr/bin"] {
            let meta = fs::symlink_metadata(directory)?;
            if !meta.is_dir() || meta.uid() == uid || meta.mode() & 0o022 != 0 {
                return Err(std::io::Error::other("untrusted system executable directory"));
            }
        }
        Ok((canonical, metadata))
    };
    checked().map_err(|error| format!("cannot verify {name}: {error}"))
}

fn supported_version(output: &str) -> bool {
    matches!(output.lines().next(), Some("polybar 3.7.2" | "polybar 3.7.2-29-gf99e0b1c"))
}

fn verify_build(timeout: &Path, path: &Path, metadata: &fs::Metadata) -> Result<(), String> {
    let mut child = timed_helper(timeout, path, BUILD_BUDGET).arg("--version")
        .env_clear().env("LC_ALL", "C")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("cannot read the installed Polybar build: {e}"))?;
    let mut output = String::new();
    let read = child.stdout.take().expect("requested stdout pipe").take(4097).read_to_string(&mut output);
    let status = child.wait().map_err(|e| format!("cannot wait for the Polybar build probe: {e}"))?;
    if let Some(error) = deadline_error(status, "Polybar build probe") { return Err(error); }
    read.map_err(|e| format!("invalid Polybar build output: {e}"))?;
    let actual = fs::metadata(POLYBAR).map_err(|e| format!("cannot recheck Polybar executable: {e}"))?;
    if !status.success() || output.len() > 4096 || !supported_version(&output)
        || (actual.dev(), actual.ino()) != (metadata.dev(), metadata.ino())
    {
        return Err("refresh supports only the verified system Polybar 3.7.2 builds".into());
    }
    Ok(())
}

pub(super) struct Worker {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    reaped: bool,
}

impl Worker {
    pub(super) fn prepare(home: &Path, targets: [Target; COUNT], check: bool) -> Result<Self, String> {
        let (timeout, _) = package_tool(TIMEOUT)?;
        let (polybar, metadata) = package_tool(POLYBAR)?;
        verify_build(&timeout, &polybar, &metadata)?;
        let (python, _) = package_tool(PYTHON)?;
        let mut command = timed_helper(&timeout, &python, WORKER_BUDGET);
        command.args(["-I", "-B", "-u", "-c", SCRIPT, if check { "check" } else { "refresh" }])
            .arg(home).arg(metadata.dev().to_string()).arg(metadata.ino().to_string());
        for target in targets {
            command.arg(target.pid.to_string()).arg(target.start.to_string());
        }
        let mut child = command.env_clear().env("LC_ALL", "C")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn().map_err(|e| format!("cannot start the isolated pidfd worker: {e}"))?;
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().expect("requested stdout pipe"));
        let mut worker = Self { child, input, output, reaped: false };
        worker.expect(b"READY\n")?;
        Ok(worker)
    }

    fn expect(&mut self, expected: &[u8]) -> Result<(), String> {
        let mut reply = Vec::new();
        self.output.by_ref().take(32).read_until(b'\n', &mut reply)
            .map_err(|_| "pidfd worker readback unavailable")?;
        if reply == expected { return Ok(()); }
        if reply.len() < 32 && !reply.ends_with(b"\n") {
            return Err(self.incomplete("pidfd worker did not confirm the operation"));
        }
        let error = match reply.as_slice() {
            b"UNAVAILABLE\n" => "Python/Linux pidfd signal support is unavailable",
            b"IDENTITY\n" => "a regular bar process identity no longer matches",
            b"HANDLER\n" => "a regular bar is not ready to receive a reload signal",
            b"REFUSED\n" => "Linux did not authorize the reload request",
            _ => "pidfd worker did not confirm the operation",
        };
        Err(error.into())
    }

    pub(super) fn request(&mut self, index: usize) -> Result<(), String> {
        let write = self.input.as_mut().ok_or("pidfd worker input closed")?
            .write_all(format!("GO {index}\n").as_bytes());
        if write.is_err() {
            return Err(self.incomplete("could not confirm authorization delivery to the pidfd worker"));
        }
        self.expect(b"SENT\n")
    }

    fn wait(&mut self) -> Result<ExitStatus, String> {
        self.input.take();
        let status = self.child.wait().map_err(|e| format!("cannot finish the pidfd worker: {e}"))?;
        self.reaped = true;
        Ok(status)
    }

    fn incomplete(&mut self, fallback: &str) -> String {
        match self.wait() {
            Ok(status) => deadline_error(status, "pidfd worker").unwrap_or_else(|| fallback.into()),
            Err(error) => format!("{fallback}: {error}"),
        }
    }

    pub(super) fn finish(&mut self) -> Result<(), String> {
        let status = self.wait()?;
        status.success().then_some(()).ok_or_else(|| {
            deadline_error(status, "pidfd worker").unwrap_or_else(|| "the pidfd worker exited unsuccessfully".into())
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.input.take();
        if !self.reaped { let _ = self.child.wait(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn refresh_helpers_have_foreground_deadlines_for_the_direct_child_only() {
        for (program, budget, expected) in [(POLYBAR, BUILD_BUDGET, "2s"), (PYTHON, WORKER_BUDGET, "50s")] {
            let child = timed_helper(Path::new(TIMEOUT), Path::new(program), budget);
            assert_eq!(child.get_program(), "/usr/bin/timeout");
            assert!(child.get_args().eq(["--foreground", "--kill-after=1s", expected, program]));
        }
        let timed_out = ExitStatus::from_raw(124 << 8);
        let terminated = ExitStatus::from_raw(137 << 8);
        assert_eq!(deadline_error(timed_out, "pidfd worker").as_deref(), Some("pidfd worker timed out"));
        assert_eq!(deadline_error(terminated, "pidfd worker").as_deref(), Some("pidfd worker was terminated or exceeded its deadline"));
        assert_eq!(deadline_error(ExitStatus::from_raw(1 << 8), "pidfd worker"), None);
    }

    #[test]
    fn refresh_version_is_scoped_to_verified_builds() {
        assert!(supported_version("polybar 3.7.2-29-gf99e0b1c\nFeatures: test\n"));
        assert!(supported_version("polybar 3.7.2\n"));
        for other in ["polybar 3.7.3", "polybar 3.7.2-29-gbad", "polybar 3.7.2-rc1", "unrelated\npolybar 3.7.2"] {
            assert!(!supported_version(other), "{other}");
        }
    }

    #[test]
    fn refresh_worker_validates_synthetic_process_evidence_without_any_proc_io_or_signals() {
        let code = r#"
import sys
fixture = {'__name__': 'fixture'}
exec(compile(sys.argv[1], '<worker>', 'exec'), fixture)
check = fixture['status_ready']
argv = fixture['regular_argv']
start = fixture['start_time']
failure = fixture['Failure']
sig = 1 << (fixture['signal'].SIGUSR1 - 1)
mask = f'{sig:016x}'.encode()
zero = b'0000000000000000'
status = b'Pid: 321\nTgid: 321\nUid: 1000 1000 1000 1000\nSigCgt: ' + mask + b'\nSigBlk: ' + zero + b'\nSigPnd: ' + zero + b'\nShdPnd: ' + zero + b'\n'
check(status, 1000, 321)
assert start(b'321 (name with ) chars) S ' + b'0 ' * 18 + b'39 0', 321) == 39
argv(b'polybar\x00log\x00-c\x00/fixture/.config/polybar/current.ini\x00', 0, b'/fixture')
argv(b'/usr/bin/polybar\x00primary\x00-c\x00/fixture/.config/polybar/workspace.ini\x00', 4, b'/fixture')
for bad in [status.replace(b'SigCgt: ' + mask, b'SigCgt: ' + zero),
            status.replace(b'SigBlk: ' + zero, b'SigBlk: ' + mask),
            status.replace(b'ShdPnd: ' + zero, b'ShdPnd: ' + mask),
            status.replace(b'1000 1000 1000 1000', b'1000 1001 1000 1000'),
            status + b'Pid: 322\n']:
    try:
        check(bad, 1000, 321)
    except failure:
        pass
    else:
        raise AssertionError('accepted invalid signal readiness')
for bad in [b'polybar\x00terciary\x00-c\x00/fixture/.config/polybar/current.ini\x00',
            b'polybar\x00log\x00-c\x00/fixture/.config/polybar/current.ini\x00--reload\x00']:
    try:
        argv(bad, 0, b'/fixture')
    except failure:
        pass
    else:
        raise AssertionError('accepted an out-of-scope process')
"#;
        let output = Command::new(PYTHON)
            .args(["-I", "-B", "-c", code, SCRIPT])
            .env_clear().output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
}
