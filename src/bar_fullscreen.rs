use crate::{
    bar_reload::{self, RegularBars, Target},
    bspwm,
    native::{self, BarState},
};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::{env, fs};

const RECOVER: &str = "leave fullscreen, then run `vela bar fullscreen exit` to recover";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FullscreenStateStatus {
    Absent,
    Active,
    StaleSession,
    Unreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitOutcome {
    NonePending,
    ClearedStale,
    Recovered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Journal {
    session: String,
    node: u32,
    attempted: Vec<Target>,
}

trait Session {
    fn normal(&self) -> Result<(), String>;
    fn focus(&self, fullscreen: bool) -> Result<u32, String>;
    fn key(&self) -> Result<String, String>;
    fn targets(&self) -> Result<[Target; 5], String>;
    fn read(&self) -> Result<Option<Journal>, String>;
    fn write(&mut self, journal: Option<&Journal>) -> Result<(), String>;
    fn send(&mut self, index: usize, target: Target, hide: bool) -> Result<bool, String>;
}

fn change(session: &mut impl Session, enter: bool) -> Result<ExitOutcome, String> {
    if enter {
        session.normal()?;
        if session.read()?.is_some() {
            return Err(format!("fullscreen recovery is pending; {RECOVER}"));
        }
        let node = session.focus(true)?;
        let targets = session.targets()?;
        let mut journal = Journal {
            session: session.key()?,
            node,
            attempted: Vec::new(),
        };
        for (index, target) in targets.into_iter().enumerate() {
            // Write intent before IPC; command failure can mean delivery is unknown.
            let result = (|| -> Result<(), String> {
                session.normal()?;
                if session.focus(true)? != node {
                    return Err("the focused fullscreen window changed".into());
                }
                journal.attempted.push(target);
                session.write(Some(&journal))?;
                if !session.send(index, target, true)? {
                    return Err("a regular Polybar process changed".into());
                }
                Ok(())
            })();
            result.map_err(|e| {
                format!("fullscreen bar hide stopped: {e}; {RECOVER} if recovery is pending")
            })?;
        }
        println!("Sent hide requests to the five regular bars; use your existing fullscreen shortcut to leave fullscreen.");
        Ok(ExitOutcome::NonePending)
    } else {
        let Some(mut journal) = session.read()? else {
            println!("No fullscreen bar recovery is pending.");
            return Ok(ExitOutcome::NonePending);
        };
        if journal.session != session.key()? {
            session.write(None)?;
            println!(
                "Cleared stale fullscreen bar state from a previous boot or X session; no current bars were changed."
            );
            return Ok(ExitOutcome::ClearedStale);
        }
        session.normal()?;
        let mut skipped = 0;
        while let Some(&target) = journal.attempted.last() {
            session.normal()?;
            session.focus(false)?;
            let index = journal.attempted.len() - 1;
            if !session
                .send(index, target, false)
                .map_err(|e| format!("fullscreen bar recovery stopped: {e}; {RECOVER}"))?
            {
                skipped += 1;
            }
            journal.attempted.pop();
            session.write((!journal.attempted.is_empty()).then_some(&journal))?;
        }
        println!(
            "Fullscreen bar recovery finished; {skipped} original bars no longer matched and were not shown."
        );
        Ok(ExitOutcome::Recovered)
    }
}

impl Journal {
    fn encode(&self) -> String {
        let mut text = format!("VELA BAR FULLSCREEN 1\n{}\n{}\n", self.session, self.node);
        for target in &self.attempted {
            text.push_str(&format!("{} {}\n", target.pid, target.start));
        }
        text
    }

    fn decode(input: &str) -> Option<Self> {
        let mut lines = input.strip_suffix('\n')?.split('\n');
        if lines.next()? != "VELA BAR FULLSCREEN 1" {
            return None;
        }
        let session = lines.next()?.to_owned();
        let node = lines.next()?.parse::<u32>().ok().filter(|id| *id > 0)?;
        let mut attempted: Vec<Target> = Vec::new();
        for line in lines {
            let (pid, start) = line.split_once(' ')?;
            let pid = pid.parse::<u32>().ok().filter(|pid| *pid > 1)?;
            let start = start.parse::<u64>().ok();
            if attempted.len() == 5 || attempted.iter().any(|t| t.pid == pid) {
                return None;
            }
            attempted.push(Target {
                pid,
                start: start?,
            });
        }
        (!session.is_empty() && !attempted.is_empty()).then_some(Self {
            session,
            node,
            attempted,
        })
    }
}

pub(crate) fn current_boot_id() -> Result<String, String> {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map_err(|e| format!("cannot read boot identity: {e}"))?;
    let trimmed = boot.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| !b.is_ascii_graphic()) {
        return Err("invalid boot identity".into());
    }
    Ok(trimmed.to_owned())
}

fn current_session_key() -> Result<String, String> {
    let boot = current_boot_id()?;
    let display = env::var("DISPLAY").map_err(|_| "fullscreen bar control needs a local DISPLAY")?;
    let socket = match env::var("BSPWM_SOCKET") {
        Ok(socket) => socket,
        Err(env::VarError::NotPresent) => String::new(),
        Err(_) => return Err("unsupported BSPWM_SOCKET for fullscreen bar control".into()),
    };
    if !display.starts_with(':')
        || display.len() > 32
        || socket.len() > 128
        || display
            .bytes()
            .chain(socket.bytes())
            .any(|b| !b.is_ascii_graphic())
    {
        return Err("unsupported DISPLAY or BSPWM_SOCKET for fullscreen bar control".into());
    }
    Ok(format!("{boot} {display} {socket}"))
}

fn session_is_stale(recorded: &str) -> bool {
    match current_session_key() {
        Ok(current) => recorded != current,
        Err(_) => match current_boot_id() {
            Ok(boot) => recorded
                .split(' ')
                .next()
                .is_some_and(|recorded_boot| !recorded_boot.is_empty() && recorded_boot != boot),
            Err(_) => false,
        },
    }
}

/// Read-only inspection of `~/.vela/bar-fullscreen.state`.
/// Fails closed as `Unreadable` on symlinks, directories, bad permissions, or corrupt contents.
pub(crate) fn state_status(root: &Path) -> Result<FullscreenStateStatus, String> {
    match fs::symlink_metadata(root.join(native::FULLSCREEN_STATE)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(FullscreenStateStatus::Absent),
        Err(e) => return Err(format!("cannot inspect fullscreen recovery state: {e}")),
        Ok(_) => {}
    }
    let mut text = None;
    let read_result = native::with_bar_state_at(root, |state| {
        text = state.read_fullscreen()?;
        Ok(())
    });
    let Ok(()) = read_result else {
        return Ok(FullscreenStateStatus::Unreadable);
    };
    let Some(text) = text else {
        return Ok(FullscreenStateStatus::Absent);
    };
    let Some(journal) = Journal::decode(&text) else {
        return Ok(FullscreenStateStatus::Unreadable);
    };
    if session_is_stale(&journal.session) {
        Ok(FullscreenStateStatus::StaleSession)
    } else {
        Ok(FullscreenStateStatus::Active)
    }
}

/// Remove `bar-fullscreen.state` ONLY when it is a verified valid record from a
/// previous boot or X11 session. Caller must hold the native bar lock.
pub(crate) fn clear_stale_locked(state: &BarState<'_>) -> Result<bool, String> {
    if state_status(state.root())? != FullscreenStateStatus::StaleSession {
        return Ok(false);
    }
    state.write_fullscreen(None)?;
    Ok(true)
}

/// Remove stale `bar-fullscreen.state` when the caller already holds the native bar lock.
pub(crate) fn clear_stale_already_locked(root: &Path) -> Result<bool, String> {
    if state_status(root)? != FullscreenStateStatus::StaleSession {
        return Ok(false);
    }
    let mut cleared = false;
    native::with_bar_state_at(root, |state| {
        cleared = clear_stale_locked(&state)?;
        Ok(())
    })?;
    Ok(cleared)
}

struct Desktop<'a, 'b> {
    state: &'a BarState<'b>,
    bars: RegularBars<'a>,
}

impl Session for Desktop<'_, '_> {
    fn normal(&self) -> Result<(), String> {
        self.bars.normal()
    }
    fn focus(&self, fullscreen: bool) -> Result<u32, String> {
        bspwm::focus_window(fullscreen)
    }
    fn key(&self) -> Result<String, String> {
        current_session_key()
    }
    fn targets(&self) -> Result<[Target; 5], String> {
        self.bars.targets()
    }
    fn read(&self) -> Result<Option<Journal>, String> {
        self.state
            .read_fullscreen()?
            .map(|text| Journal::decode(&text).ok_or("invalid fullscreen bar recovery state".into()))
            .transpose()
    }
    fn write(&mut self, journal: Option<&Journal>) -> Result<(), String> {
        self.state
            .write_fullscreen(journal.map(Journal::encode).as_deref())
    }
    fn send(&mut self, index: usize, target: Target, hide: bool) -> Result<bool, String> {
        self.bars.send(index, target, hide)
    }
}

pub(crate) fn exit_or_clear_stale() -> Result<ExitOutcome, String> {
    exit_or_clear_stale_with_output(true)
}

pub(crate) fn exit_or_clear_stale_quiet() -> Result<ExitOutcome, String> {
    exit_or_clear_stale_with_output(false)
}

fn exit_or_clear_stale_with_output(announce: bool) -> Result<ExitOutcome, String> {
    let home = bar_reload::home()?;
    if state_status(&home)? == FullscreenStateStatus::Absent {
        if announce {
            println!("No fullscreen bar recovery is pending.");
        }
        return Ok(ExitOutcome::NonePending);
    }
    let mut outcome = ExitOutcome::NonePending;
    native::with_bar_state(|state| {
        state.locked(|| match state_status(state.root())? {
            FullscreenStateStatus::Absent => {
                if announce {
                    println!("No fullscreen bar recovery is pending.");
                }
                outcome = ExitOutcome::NonePending;
                Ok(())
            }
            FullscreenStateStatus::StaleSession => {
                state.write_fullscreen(None)?;
                if announce {
                    println!(
                        "Cleared stale fullscreen bar state from a previous boot or X session; no current bars were changed."
                    );
                }
                outcome = ExitOutcome::ClearedStale;
                Ok(())
            }
            FullscreenStateStatus::Unreadable => Err(
                "invalid fullscreen bar recovery state; inspect ~/.vela/bar-fullscreen.state or run `vela bar fullscreen exit --force` to discard it"
                    .into(),
            ),
            FullscreenStateStatus::Active => {
                if native::space_pending(state.root())? {
                    return Err(
                        "full workspace recovery is pending; leave fullscreen and run `vela space exit` first"
                            .into(),
                    );
                }
                let mut desktop = Desktop {
                    bars: RegularBars::new(state.root())?,
                    state: &state,
                };
                outcome = change(&mut desktop, false)?;
                Ok(())
            }
        })
    })?;
    Ok(outcome)
}

fn force_clear() -> Result<(), String> {
    let home = bar_reload::home()?;
    let path = home.join(native::FULLSCREEN_STATE);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            println!("No fullscreen bar recovery state to discard.");
            return Ok(());
        }
        Err(e) => return Err(format!("cannot inspect fullscreen recovery state: {e}")),
        Ok(_) => {}
    }
    native::with_bar_state(|state| {
        state.locked(|| {
            let path = state.root().join(native::FULLSCREEN_STATE);
            let meta = match fs::symlink_metadata(&path) {
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    println!("No fullscreen bar recovery state to discard.");
                    return Ok(());
                }
                Err(e) => return Err(format!("cannot inspect fullscreen recovery state: {e}")),
                Ok(meta) => meta,
            };
            let uid = fs::metadata("/proc/self")
                .map_err(|e| format!("cannot verify current process owner: {e}"))?
                .uid();
            if !meta.is_file() || meta.nlink() != 1 || meta.uid() != uid {
                return Err(
                    "refusing to discard non-regular or unowned fullscreen recovery state file"
                        .into(),
                );
            }
            state.write_fullscreen(None)?;
            println!("Discarded fullscreen bar recovery state; no current bars were changed.");
            Ok(())
        })
    })
}

pub(crate) fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["enter"] => native::with_bar_state(|state| {
            state.locked(|| {
                if native::space_pending(state.root())? {
                    return Err(
                        "full workspace recovery is pending; leave fullscreen and run `vela space exit` first"
                            .into(),
                    );
                }
                let mut desktop = Desktop {
                    bars: RegularBars::new(state.root())?,
                    state: &state,
                };
                change(&mut desktop, true).map(|_| ())
            })
        }),
        ["exit"] => exit_or_clear_stale().map(|_| ()),
        ["exit", "--force"] => force_clear(),
        _ => Err(crate::USAGE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        fullscreen: bool,
        normal: bool,
        session_key: String,
        saved: Option<Journal>,
        calls: Vec<(usize, bool)>,
        fail: Option<usize>,
        replaced: Option<usize>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                fullscreen: true,
                normal: true,
                session_key: "session".into(),
                saved: None,
                calls: Vec::new(),
                fail: None,
                replaced: None,
            }
        }
    }

    impl Session for Fake {
        fn normal(&self) -> Result<(), String> {
            self.normal
                .then_some(())
                .ok_or("controller not normal".into())
        }
        fn focus(&self, fullscreen: bool) -> Result<u32, String> {
            (self.fullscreen == fullscreen)
                .then_some(42)
                .ok_or("focus state mismatch".into())
        }
        fn key(&self) -> Result<String, String> {
            Ok(self.session_key.clone())
        }
        fn targets(&self) -> Result<[Target; 5], String> {
            Ok(std::array::from_fn(|i| Target {
                pid: i as u32 + 101,
                start: 1234,
            }))
        }
        fn read(&self) -> Result<Option<Journal>, String> {
            Ok(self.saved.clone())
        }
        fn write(&mut self, journal: Option<&Journal>) -> Result<(), String> {
            self.saved = journal.cloned();
            Ok(())
        }
        fn send(&mut self, index: usize, target: Target, hide: bool) -> Result<bool, String> {
            assert_eq!(self.saved.as_ref().unwrap().attempted[index], target);
            if self.replaced == Some(index) {
                return Ok(false);
            }
            self.calls.push((index, hide));
            if self.fail == Some(index) {
                Err("unknown IPC result".into())
            } else {
                Ok(true)
            }
        }
    }

    #[test]
    fn fullscreen_recovers_partial_hides_without_touching_replacement_pids() {
        let mut f = Fake::new();
        f.fail = Some(2);
        assert!(change(&mut f, true).unwrap_err().contains("unknown IPC result"));
        assert_eq!(f.calls, [(0, true), (1, true), (2, true)]);
        assert_eq!(f.saved.as_ref().unwrap().attempted.len(), 3);
        assert!(change(&mut f, false).is_err());
        assert_eq!(f.calls.len(), 3);
        f.fullscreen = false;
        f.fail = None;
        f.replaced = Some(1);
        assert_eq!(change(&mut f, false).unwrap(), ExitOutcome::Recovered);
        assert_eq!(f.calls[3..], [(2, false), (0, false)]);
        assert!(f.saved.is_none());
    }

    #[test]
    fn fullscreen_checks_focus_and_mode_and_retains_failed_show_intent() {
        let mut f = Fake::new();
        f.normal = false;
        assert!(change(&mut f, true).is_err());
        f.normal = true;
        f.fullscreen = false;
        assert!(change(&mut f, true).is_err());
        assert!(f.saved.is_none() && f.calls.is_empty());
        f.fullscreen = true;
        change(&mut f, true).unwrap();
        assert!(change(&mut f, true).is_err());
        f.fullscreen = false;
        f.fail = Some(3);
        assert!(change(&mut f, false).unwrap_err().contains("unknown IPC result"));
        assert_eq!(f.saved.as_ref().unwrap().attempted.len(), 4);
        f.fail = None;
        assert_eq!(change(&mut f, false).unwrap(), ExitOutcome::Recovered);
        assert!(f.saved.is_none());
    }

    #[test]
    fn fullscreen_exit_clears_stale_session_without_touching_bars_or_requiring_normal_mode() {
        let mut f = Fake::new();
        f.normal = false;
        f.fullscreen = true;
        f.session_key = "boot-new :0 ".into();
        f.saved = Some(Journal {
            session: "boot-old :0 ".into(),
            node: 42,
            attempted: vec![Target { pid: 101, start: 1234 }],
        });
        assert_eq!(change(&mut f, false).unwrap(), ExitOutcome::ClearedStale);
        assert!(f.saved.is_none());
        assert!(f.calls.is_empty());
    }

    #[test]
    fn fullscreen_journal_rejects_duplicate_or_invalid_recovery_targets() {
        let good = "VELA BAR FULLSCREEN 1\nboot :0 \n42\n101 111\n102 222\n";
        assert_eq!(Journal::decode(good).unwrap().encode(), good);
        for bad in [
            good.replace("102 222", "101 222"),
            good.replace("102 222", "1 222"),
            good.replace("VELA BAR FULLSCREEN 1", "VELA BAR FULLSCREEN 2"),
            good.trim_end().to_owned(),
        ] {
            assert!(Journal::decode(&bad).is_none());
        }
    }
}
