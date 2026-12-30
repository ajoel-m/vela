use crate::bar_fullscreen::{self, ExitOutcome, FullscreenStateStatus};
use crate::bar_reload;
use crate::eww::{self, EwwRecoverOutcome};
use crate::fullscreen::{self, RecoverOutcome as UnifiedFullscreenOutcome};
use crate::polybar_handoff::{self, HandoffOutcome};
use crate::space::{self, SpaceRecoverOutcome};

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) actions: Vec<String>,
    pub(crate) errors: Vec<String>,
}

pub(crate) trait RecoveryHost {
    fn recover_bar_fullscreen(&mut self) -> Result<ExitOutcome, String>;
    fn recover_unified_fullscreen(&mut self) -> Result<UnifiedFullscreenOutcome, String>;
    fn recover_space(&mut self) -> Result<SpaceRecoverOutcome, String>;
    fn recover_eww(&mut self) -> Result<EwwRecoverOutcome, String>;
    fn recover_polybar_handoff(&mut self, eww_daemon_running: bool) -> Result<HandoffOutcome, String>;
}

pub(crate) fn recover_all(host: &mut impl RecoveryHost) -> Report {
    let mut report = Report::default();

    // Recover legacy bar-fullscreen state first so it never blocks space recovery.
    match host.recover_bar_fullscreen() {
        Ok(ExitOutcome::NonePending) => {}
        Ok(ExitOutcome::ClearedStale) => report
            .actions
            .push("Cleared stale bar-fullscreen state from a previous session.".into()),
        Ok(ExitOutcome::Recovered) => report
            .actions
            .push("Recovered Polybar bar-fullscreen state.".into()),
        Err(error) => report.errors.push(format!("bar-fullscreen: {error}")),
    }

    match host.recover_unified_fullscreen() {
        Ok(UnifiedFullscreenOutcome::NonePending) => {}
        Ok(UnifiedFullscreenOutcome::Restored) => report
            .actions
            .push("Restored unified fullscreen bars and padding.".into()),
        Ok(UnifiedFullscreenOutcome::ClearedStale) => report
            .actions
            .push("Cleared stale unified fullscreen state.".into()),
        Ok(UnifiedFullscreenOutcome::StillActive) => report.actions.push(
            "Unified fullscreen is currently active; leave fullscreen and re-run `vela recover` to restore."
                .into(),
        ),
        Err(error) => report.errors.push(format!("fullscreen: {error}")),
    }

    match host.recover_space() {
        Ok(SpaceRecoverOutcome::NonePending) => {}
        Ok(SpaceRecoverOutcome::ClearedStale) => report
            .actions
            .push("Cleared stale full workspace state from a previous session.".into()),
        Ok(SpaceRecoverOutcome::Restored) => report
            .actions
            .push("Restored full workspace bars and monitor padding.".into()),
        Err(error) => report.errors.push(format!("space: {error}")),
    }

    let eww_running = match host.recover_eww() {
        Ok(EwwRecoverOutcome::NonePending) => false,
        Ok(EwwRecoverOutcome::DaemonRunning) => true,
        Ok(EwwRecoverOutcome::ClearedOrphaned) => {
            report
                .actions
                .push("Cleared orphaned Eww state (daemon not running).".into());
            false
        }
        Err(error) => {
            report.errors.push(format!("eww: {error}"));
            false
        }
    };

    match host.recover_polybar_handoff(eww_running) {
        Ok(
            HandoffOutcome::AlreadyClear
            | HandoffOutcome::NoneFound
            | HandoffOutcome::AlreadyHidden(_)
            | HandoffOutcome::Hidden(_),
        ) => {}
        Ok(HandoffOutcome::ClearedStale) => report
            .actions
            .push("Cleared stale Polybar handoff state from a previous session.".into()),
        Ok(HandoffOutcome::Restored { shown, skipped }) => report.actions.push(format!(
            "Restored {shown} hidden Polybar window(s) from handoff state ({skipped} skipped)."
        )),
        Err(error) => report.errors.push(format!("polybar-handoff: {error}")),
    }

    report
}

struct DesktopRecovery;

impl RecoveryHost for DesktopRecovery {
    fn recover_bar_fullscreen(&mut self) -> Result<ExitOutcome, String> {
        let home = bar_reload::home()?;
        if bar_fullscreen::state_status(&home)? == FullscreenStateStatus::Absent {
            return Ok(ExitOutcome::NonePending);
        }
        bar_fullscreen::exit_or_clear_stale_quiet()
    }

    fn recover_unified_fullscreen(&mut self) -> Result<UnifiedFullscreenOutcome, String> {
        fullscreen::recover_desktop()
    }

    fn recover_space(&mut self) -> Result<SpaceRecoverOutcome, String> {
        space::recover_space()
    }

    fn recover_eww(&mut self) -> Result<EwwRecoverOutcome, String> {
        eww::recover_desktop_orphaned()
    }

    fn recover_polybar_handoff(&mut self, eww_daemon_running: bool) -> Result<HandoffOutcome, String> {
        polybar_handoff::recover_desktop(eww_daemon_running)
    }
}

pub(crate) fn run(args: &[&str]) -> Result<(), String> {
    if !args.is_empty() {
        return Err("Usage: vela recover".into());
    }
    let mut desktop = DesktopRecovery;
    let report = recover_all(&mut desktop);
    if report.actions.is_empty() && report.errors.is_empty() {
        println!("No pending recovery state found.");
        return Ok(());
    }
    for action in &report.actions {
        println!("{action}");
    }
    if !report.errors.is_empty() {
        return Err(report.errors.join("; "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeRecovery {
        bar_fs: Result<ExitOutcome, String>,
        unified_fs: Result<UnifiedFullscreenOutcome, String>,
        space: Result<SpaceRecoverOutcome, String>,
        eww: Result<EwwRecoverOutcome, String>,
        polybar_handoff: Result<HandoffOutcome, String>,
        saw_eww_running: Option<bool>,
    }

    impl Default for FakeRecovery {
        fn default() -> Self {
            Self {
                bar_fs: Ok(ExitOutcome::NonePending),
                unified_fs: Ok(UnifiedFullscreenOutcome::NonePending),
                space: Ok(SpaceRecoverOutcome::NonePending),
                eww: Ok(EwwRecoverOutcome::NonePending),
                polybar_handoff: Ok(HandoffOutcome::AlreadyClear),
                saw_eww_running: None,
            }
        }
    }

    impl RecoveryHost for FakeRecovery {
        fn recover_bar_fullscreen(&mut self) -> Result<ExitOutcome, String> {
            self.bar_fs.clone()
        }
        fn recover_unified_fullscreen(&mut self) -> Result<UnifiedFullscreenOutcome, String> {
            self.unified_fs.clone()
        }
        fn recover_space(&mut self) -> Result<SpaceRecoverOutcome, String> {
            self.space.clone()
        }
        fn recover_eww(&mut self) -> Result<EwwRecoverOutcome, String> {
            self.eww.clone()
        }
        fn recover_polybar_handoff(&mut self, eww_daemon_running: bool) -> Result<HandoffOutcome, String> {
            self.saw_eww_running = Some(eww_daemon_running);
            self.polybar_handoff.clone()
        }
    }

    #[test]
    fn clean_recovery_reports_no_actions_or_errors() {
        let mut host = FakeRecovery::default();
        let report = recover_all(&mut host);
        assert!(report.actions.is_empty());
        assert!(report.errors.is_empty());
        assert_eq!(host.saw_eww_running, Some(false));
    }

    #[test]
    fn recovery_aggregates_all_stale_actions_and_preserves_running_eww() {
        let mut host = FakeRecovery {
            bar_fs: Ok(ExitOutcome::ClearedStale),
            unified_fs: Ok(UnifiedFullscreenOutcome::ClearedStale),
            space: Ok(SpaceRecoverOutcome::ClearedStale),
            eww: Ok(EwwRecoverOutcome::DaemonRunning),
            polybar_handoff: Ok(HandoffOutcome::ClearedStale),
            saw_eww_running: None,
        };
        let report = recover_all(&mut host);
        assert_eq!(report.actions.len(), 4);
        assert!(report.errors.is_empty());
        assert_eq!(host.saw_eww_running, Some(true));
    }

    #[test]
    fn recovery_continues_other_checks_when_one_state_is_corrupt() {
        let mut host = FakeRecovery {
            bar_fs: Err("corrupt bar-fullscreen.state".into()),
            unified_fs: Ok(UnifiedFullscreenOutcome::Restored),
            space: Ok(SpaceRecoverOutcome::NonePending),
            eww: Ok(EwwRecoverOutcome::ClearedOrphaned),
            polybar_handoff: Ok(HandoffOutcome::Restored { shown: 2, skipped: 1 }),
            saw_eww_running: None,
        };
        let report = recover_all(&mut host);
        assert_eq!(report.actions.len(), 3);
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].contains("corrupt bar-fullscreen.state"));
        assert!(report.actions.iter().any(|a| a.contains("Restored 2 hidden Polybar")));
    }
}
