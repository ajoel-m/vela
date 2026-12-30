use crate::{bar_reload, native::{self, BarState}, space::{self, MappedBars}, studio::recipe::Edge};

mod worker;

const COUNT: usize = 5;

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Deferred(String),
    Ready,
    Requested,
}

enum Inventory<T> {
    Deferred(String),
    Verified(T),
}

trait Refresh {
    type Snapshot;

    fn inventory(&mut self) -> Result<Inventory<Self::Snapshot>, String>;
    fn prepare(&mut self, snapshot: &Self::Snapshot, check: bool) -> Result<(), String>;
    fn recheck(&mut self, snapshot: &Self::Snapshot, index: usize) -> Result<(), String>;
    fn request(&mut self, index: usize) -> Result<(), String>;
    fn finish(&mut self) -> Result<(), String>;
}

fn refresh(session: &mut impl Refresh, check: bool) -> Result<Outcome, String> {
    let snapshot = match session.inventory()? {
        Inventory::Deferred(reason) => return Ok(Outcome::Deferred(reason)),
        Inventory::Verified(snapshot) => snapshot,
    };
    session.prepare(&snapshot, check)?;
    if check {
        session.finish()?;
        return Ok(Outcome::Ready);
    }
    for index in 0..COUNT {
        session.recheck(&snapshot, index).map_err(|error| {
            format!("regular bar refresh stopped after {index}/{COUNT} requests: {error}")
        })?;
        session.request(index).map_err(|error| {
            format!("regular bar refresh stopped; {index}/{COUNT} requests confirmed, current delivery not confirmed: {error}")
        })?;
    }
    session.finish().map_err(|error| format!("all {COUNT} requests acknowledged, but cleanup failed: {error}"))?;
    Ok(Outcome::Requested)
}

struct Local<'a, 'b> {
    state: &'a BarState<'b>,
    broker: Option<worker::Worker>,
    previous_edge: Option<Edge>,
}

impl Refresh for Local<'_, '_> {
    type Snapshot = MappedBars;

    fn inventory(&mut self) -> Result<Inventory<MappedBars>, String> {
        if let Some(reason) = bar_reload::refresh_block(self.state.root())? {
            return Ok(Inventory::Deferred(reason.into()));
        }
        let Some(bars) = space::verified_mapped_bars(self.state)? else {
            return Ok(Inventory::Deferred("could not verify a focused, non-fullscreen window".into()));
        };
        self.previous_edge = bars.edge();
        Ok(Inventory::Verified(bars))
    }

    fn prepare(&mut self, snapshot: &MappedBars, check: bool) -> Result<(), String> {
        self.broker = Some(worker::Worker::prepare(self.state.root(), snapshot.targets(), check)?);
        Ok(())
    }

    fn recheck(&mut self, snapshot: &MappedBars, index: usize) -> Result<(), String> {
        if let Some(reason) = bar_reload::refresh_block(self.state.root())? { return Err(reason.into()); }
        snapshot.recheck(self.state, index)
    }

    fn request(&mut self, index: usize) -> Result<(), String> {
        self.broker.as_mut().ok_or("pidfd worker is not ready")?.request(index)
    }

    fn finish(&mut self) -> Result<(), String> {
        self.broker.as_mut().ok_or("pidfd worker is not ready")?.finish()
    }
}

fn perform(check: bool, automatic: bool, selected_edge: Option<Edge>) -> Result<(), String> {
    native::with_bar_state(|state| {
        let action = || {
            if check && state.lock_present()? {
                return Err("readiness unavailable while a native desktop operation is in progress".into());
            }
            if !check && crate::bar_fullscreen::clear_stale_locked(&state)? {
                println!("Cleared stale fullscreen bar state from a previous boot or X session.");
            }
            let mut local = Local { state: &state, broker: None, previous_edge: None };
            let result = refresh(&mut local, check);
            let configured_edge = selected_edge.or_else(|| {
                if !check && local.previous_edge.is_some() { state.committed_bar_edge() } else { None }
            });
            if !check && matches!((local.previous_edge, configured_edge),
                (Some(Edge::Top), Some(Edge::Bottom)) | (Some(Edge::Bottom), Some(Edge::Top)))
            {
                println!("The profile changes bar edges. Run `vela padding status` if a stale monitor gap remains.");
            }
            match result? {
                Outcome::Deferred(reason) if automatic => {
                    println!("Regular bar refresh skipped: {reason}. Run `vela bar refresh` when the bars are visible and the session is ready.");
                }
                Outcome::Deferred(reason) => return Err(format!("regular bar refresh deferred: {reason}")),
                Outcome::Ready => println!("Five regular bars passed the read-only identity, signal-handler and pidfd checks. No reload signal was sent. This does not test kernel delivery permission or guarantee that a later reload will succeed."),
                Outcome::Requested => println!("Sent reload requests to all five regular bars. Their new appearance was not verified."),
            }
            Ok(())
        };
        if check { action() } else { state.locked(action) }
    })
}

/// Explicit refresh, also used by the daily UI after leaving Full workspace.
pub(crate) fn refresh_now() -> Result<(), String> { perform(false, false, None) }

pub(crate) fn after_profile(edge: Option<Edge>) -> Result<(), String> { perform(false, true, edge) }

pub(crate) fn run(options: &[&str]) -> Result<(), String> {
    match options {
        [] => refresh_now(),
        ["--check"] => perform(true, false, None),
        _ => Err("Usage: vela bar refresh [--check]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        calls: Vec<String>,
        blocked: bool,
        invalid: bool,
        drift: Option<usize>,
        unknown: Option<usize>,
    }

    impl Refresh for Fake {
        type Snapshot = ();
        fn inventory(&mut self) -> Result<Inventory<()>, String> {
            self.calls.push("inventory".into());
            Ok(if self.blocked { Inventory::Deferred("not viewable".into()) } else { Inventory::Verified(()) })
        }
        fn prepare(&mut self, _: &(), check: bool) -> Result<(), String> {
            self.calls.push(format!("prepare {check}"));
            if self.invalid { Err("missing signal handler".into()) } else { Ok(()) }
        }
        fn recheck(&mut self, _: &(), index: usize) -> Result<(), String> {
            self.calls.push(format!("recheck {index}"));
            if self.drift == Some(index) { Err("target replaced".into()) } else { Ok(()) }
        }
        fn request(&mut self, index: usize) -> Result<(), String> {
            self.calls.push(format!("request {index}"));
            if self.unknown == Some(index) { Err("unknown delivery".into()) } else { Ok(()) }
        }
        fn finish(&mut self) -> Result<(), String> { self.calls.push("finish".into()); Ok(()) }
    }

    #[test]
    fn refresh_check_prepares_without_sending_and_deferred_mode_never_prepares() {
        let mut fake = Fake::default();
        assert_eq!(refresh(&mut fake, true), Ok(Outcome::Ready));
        assert_eq!(fake.calls, ["inventory", "prepare true", "finish"]);
        let mut fake = Fake { blocked: true, ..Fake::default() };
        assert_eq!(refresh(&mut fake, false), Ok(Outcome::Deferred("not viewable".into())));
        assert_eq!(fake.calls, ["inventory"]);
    }

    #[test]
    fn refresh_preflights_all_then_revalidates_each_target_without_retrying() {
        let mut fake = Fake::default();
        assert_eq!(refresh(&mut fake, false), Ok(Outcome::Requested));
        assert_eq!(fake.calls, ["inventory", "prepare false", "recheck 0", "request 0", "recheck 1", "request 1",
            "recheck 2", "request 2", "recheck 3", "request 3", "recheck 4", "request 4", "finish"]);

        let mut fake = Fake { invalid: true, ..Fake::default() };
        assert!(refresh(&mut fake, false).unwrap_err().contains("missing signal handler"));
        assert_eq!(fake.calls, ["inventory", "prepare false"]);

        let mut fake = Fake { drift: Some(2), ..Fake::default() };
        assert!(refresh(&mut fake, false).unwrap_err().contains("2/5"));
        assert_eq!(fake.calls.last().unwrap(), "recheck 2");

        let mut fake = Fake { unknown: Some(1), ..Fake::default() };
        assert!(refresh(&mut fake, false).unwrap_err().contains("unknown delivery"));
        assert_eq!(fake.calls.last().unwrap(), "request 1");
    }
}
