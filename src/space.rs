use crate::bar_reload::Target;
use crate::{bar_reload, native};

mod desktop;
mod journal;

const COUNT: usize = 5;
const CONFLICT: &str = "full workspace recovery no longer matches the desktop; no new targets will be used";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Edge { Top, Bottom }

impl Edge {
    fn key(self) -> &'static str {
        match self { Self::Top => "top_padding", Self::Bottom => "bottom_padding" }
    }

    fn index(self) -> usize {
        match self { Self::Top => 2, Self::Bottom => 3 }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Server { boot: String, display: u16, device: u64, inode: u64 }

#[derive(Clone, Debug, Eq, PartialEq)]
struct Screen { server: Server, root: u32, check: u32, wm: Target, monitor: u32, width: u32, height: u32, ignore_struts: bool }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Dock { xid: u32, process: Target, geometry: [u32; 4], strut: [u32; 4] }

#[derive(Debug)]
struct Survey { docks: [Dock; COUNT], shown: [bool; COUNT], foreign: [bool; 4] }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase { Entering, Active, Exiting }

#[derive(Clone, Debug, Eq, PartialEq)]
struct Journal {
    screen: Screen,
    edge: Edge,
    padding: u32,
    targets: [Dock; COUNT],
    attempted: usize,
    phase: Phase,
}

trait Session {
    fn mode(&self) -> Result<Option<&'static str>, String>;
    fn server(&self) -> Result<Server, String>;
    fn old_processes_exited(&self, record: &Journal) -> Result<bool, String>;
    fn screen(&self) -> Result<Screen, String>;
    fn focus(&self) -> Result<(), String>;
    fn survey(&self, screen: &Screen) -> Result<Survey, String>;
    fn padding(&self, screen: &Screen, edge: Edge) -> Result<u32, String>;
    fn set_padding(&mut self, screen: &Screen, edge: Edge, before: u32, after: u32) -> Result<(), String>;
    fn map(&mut self, screen: &Screen, index: usize, target: Dock, shown: bool) -> Result<(), String>;
    fn read(&self) -> Result<Option<Journal>, String>;
    fn write(&mut self, journal: Option<&Journal>) -> Result<(), String>;
}

impl Survey {
    fn edge(&self, screen: &Screen) -> Result<Edge, String> {
        let mut edge = None;
        for dock in &self.docks {
            let [x, y, width, height] = dock.geometry;
            if width == 0 || height == 0 || width > screen.width || height >= screen.height / 2
                || x > screen.width - width || y > screen.height - height
            {
                return Err("unsupported regular bar geometry".into());
            }
            let here = if y + height / 2 < screen.height / 2 { Edge::Top } else { Edge::Bottom };
            if edge.is_some_and(|prior| prior != here)
                || dock.strut.iter().enumerate().any(|(index, &amount)| index != here.index() && amount != 0)
                || dock.strut[here.index()] >= screen.height / 2
            {
                return Err("regular bars must share one top or bottom edge".into());
            }
            edge = Some(here);
        }
        edge.ok_or_else(|| "no regular bars found".into())
    }

    fn reservation(&self, edge: Edge) -> Result<u32, String> {
        let index = edge.index();
        if self.foreign[index] {
            return Err("another visible window reserves the same edge; no foreign dock will be moved".into());
        }
        Ok(self.docks.iter().zip(self.shown)
            .filter(|(_, shown)| *shown)
            .map(|(dock, _)| dock.strut[index]).max().unwrap_or(0))
    }
}

fn ready(session: &impl Session, screen: &Screen) -> Result<(), String> {
    if let Some(mode) = session.mode()? {
        return Err(format!("controller mode is {mode}; return to normal before resuming full workspace recovery"));
    }
    if session.screen()? != *screen {
        return Err(CONFLICT.into());
    }
    session.focus()
}

fn verified(session: &impl Session, record: &Journal) -> Result<Survey, String> {
    ready(session, &record.screen)?;
    let survey = session.survey(&record.screen)?;
    if survey.docks != record.targets || survey.edge(&record.screen)? != record.edge {
        return Err(CONFLICT.into());
    }
    survey.reservation(record.edge)?;
    Ok(survey)
}

fn enter(session: &mut impl Session) -> Result<(), String> {
    if session.read()?.is_some() {
        return Err("full workspace is already active or recovery is pending; run `vela space exit` first".into());
    }
    if let Some(mode) = session.mode()? {
        println!("Full workspace unchanged: the bar controller is {mode}.");
        return Ok(());
    }
    let screen = session.screen()?;
    session.focus()?;
    let survey = session.survey(&screen)?;
    let edge = survey.edge(&screen)?;
    let reservation = survey.reservation(edge)?;
    let padding = session.padding(&screen, edge)?;
    if survey.shown.contains(&false) || (padding != 0 && (padding != reservation || screen.ignore_struts)) {
        return Err("cannot prove ownership of all bars and their monitor reservation".into());
    }
    let mut record = Journal { screen, edge, padding, targets: survey.docks, attempted: 0, phase: Phase::Entering };
    session.write(Some(&record))?;
    let result = (|| {
        for (index, target) in record.targets.into_iter().enumerate() {
            ready(session, &record.screen)?;
            record.attempted = index + 1;
            session.write(Some(&record))?;
            session.map(&record.screen, index, target, false)?;
        }
        if verified(session, &record)?.shown.contains(&true) {
            return Err("a regular bar became visible during space entry".into());
        }
        if record.padding != 0 {
            session.set_padding(&record.screen, record.edge, record.padding, 0)?;
        } else if session.padding(&record.screen, record.edge)? != 0 {
            return Err("monitor padding changed during space entry".into());
        }
        if verified(session, &record)?.shown.contains(&true) || session.padding(&record.screen, record.edge)? != 0 {
            return Err("space entry no longer matches its readback".into());
        }
        record.phase = Phase::Active;
        session.write(Some(&record))
    })();
    if let Err(error) = result {
        return Err(match exit(session) {
            Ok(_) => format!("space entry stopped: {error}; no pending space recovery remains"),
            Err(undo) => format!("space entry stopped: {error}; recovery pending: {undo}; run `vela space exit` after resolving it"),
        });
    }
    println!("Full workspace is active. Run `vela space exit` to restore the regular bars.");
    Ok(())
}

fn recovery_padding(session: &impl Session, record: &Journal, survey: &Survey) -> Result<u32, String> {
    let value = session.padding(&record.screen, record.edge)?;
    // Mapping normal docks can reapply EWMH struts asynchronously. Only the
    // original value, zero, and a visible original bar's reservation are ours.
    if value != 0 && (record.screen.ignore_struts || (value != record.padding && value != survey.reservation(record.edge)?)) {
        return Err("monitor padding changed outside the recorded regular bars; recovery retained".into());
    }
    Ok(value)
}

fn exit(session: &mut impl Session) -> Result<bool, String> {
    let Some(mut record) = session.read()? else {
        println!("Full workspace is not active.");
        return Ok(false);
    };
    let server = session.server()?;
    let previous = &record.screen.server;
    if server.boot != previous.boot || (server.display == previous.display && server != *previous) {
        if server.boot == previous.boot && !session.old_processes_exited(&record)? {
            return Err("the old display socket changed but original bar processes still exist; recovery retained".into());
        }
        session.write(None)?;
        println!("Discarded a record from a previous X server; no windows or padding were changed.");
        return Ok(false);
    }
    if server != *previous {
        return Err("full workspace recovery belongs to another display; return to it before running `vela space exit`".into());
    }
    let closed_active = record.phase == Phase::Active;
    let survey = verified(session, &record)?;
    if survey.shown[record.attempted..].contains(&false) {
        return Err("a bar outside the pending recovery is no longer visible; recovery retained".into());
    }
    recovery_padding(session, &record, &survey)?;
    record.phase = Phase::Exiting;
    session.write(Some(&record))?;
    while record.attempted > 0 {
        let index = record.attempted - 1;
        ready(session, &record.screen)?;
        session.map(&record.screen, index, record.targets[index], true)?;
        record.attempted = index;
        session.write(Some(&record))?;
    }
    let survey = verified(session, &record)?;
    if survey.shown.contains(&false) {
        return Err("not all regular bars were remapped; recovery retained".into());
    }
    let current = recovery_padding(session, &record, &survey)?;
    if current != record.padding {
        session.set_padding(&record.screen, record.edge, current, record.padding)?;
    }
    session.write(None)?;
    println!("Restored the regular bars and their original monitor padding.");
    Ok(closed_active)
}

pub(crate) fn enter_space() -> Result<(), String> {
    let home = bar_reload::home()?;
    if !native::space_pending(&home)? {
        if let Some(mode) = bar_reload::controller_block(&home)? {
            println!("Full workspace unchanged: the bar controller is {mode}.");
            return Ok(());
        }
    }
    native::with_bar_state(|state| state.locked(|| {
        if crate::bar_fullscreen::clear_stale_locked(&state)? {
            println!("Cleared stale fullscreen bar state from a previous boot or X session.");
        }
        let mut desktop = desktop::Desktop { state: &state };
        desktop.interlock()?;
        enter(&mut desktop)
    }))
}

pub(crate) fn exit_space() -> Result<bool, String> {
    if !native::space_pending(&bar_reload::home()?)? {
        println!("Full workspace is not active.");
        return Ok(false);
    }
    let mut closed_active = false;
    native::with_bar_state(|state| state.locked(|| {
        if crate::bar_fullscreen::clear_stale_locked(&state)? {
            println!("Cleared stale fullscreen bar state from a previous boot or X session.");
        }
        let mut desktop = desktop::Desktop { state: &state };
        desktop.interlock()?;
        closed_active = exit(&mut desktop)?;
        Ok(())
    }))?;
    Ok(closed_active)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpaceRecoverOutcome {
    NonePending,
    ClearedStale,
    Restored,
}

pub(crate) fn recover_space() -> Result<SpaceRecoverOutcome, String> {
    let home = bar_reload::home()?;
    if !native::space_pending(&home)? {
        return Ok(SpaceRecoverOutcome::NonePending);
    }
    let mut outcome = SpaceRecoverOutcome::NonePending;
    native::with_bar_state(|state| state.locked(|| {
        let mut desktop = desktop::Desktop { state: &state };
        let Some(record) = desktop.read()? else {
            outcome = SpaceRecoverOutcome::NonePending;
            return Ok(());
        };
        if crate::bar_fullscreen::current_boot_id()
            .is_ok_and(|boot| record.screen.server.boot != boot)
        {
            state.write_space(None)?;
            outcome = SpaceRecoverOutcome::ClearedStale;
            return Ok(());
        }
        desktop.interlock()?;
        let previous = record.screen.server.clone();
        let current = desktop.server()?;
        let stale_server = current.boot != previous.boot
            || (current.display == previous.display && current != previous);
        let _ = exit(&mut desktop)?;
        outcome = if stale_server {
            SpaceRecoverOutcome::ClearedStale
        } else {
            SpaceRecoverOutcome::Restored
        };
        Ok(())
    }))?;
    Ok(outcome)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceStatus {
    Off,
    Manual(&'static str),
    SavedActive,
    Recovering,
    FullscreenRecovering,
}

/// Read controller and recovery state without inspecting or changing X windows.
pub(crate) fn workspace_status() -> Result<WorkspaceStatus, String> {
    let home = bar_reload::home()?;
    if crate::bar_fullscreen::state_status(&home)?
        != crate::bar_fullscreen::FullscreenStateStatus::Absent
    {
        return Ok(WorkspaceStatus::FullscreenRecovering);
    }
    let mut status = WorkspaceStatus::Off;
    if native::space_pending(&home)? {
        native::with_bar_state(|state| {
            status = match (desktop::Desktop { state: &state }).read()?.map(|record| record.phase) {
                Some(Phase::Active) => WorkspaceStatus::SavedActive,
                Some(_) => WorkspaceStatus::Recovering,
                None => WorkspaceStatus::Off,
            };
            Ok(())
        })?;
    } else if let Some(mode) = bar_reload::controller_block(&home)? {
        status = WorkspaceStatus::Manual(mode);
    }
    Ok(status)
}

pub(crate) fn status_space() -> Result<(), String> {
    match workspace_status()? {
        WorkspaceStatus::Off => println!("Full workspace is not active."),
        WorkspaceStatus::Manual(mode) => println!("Full workspace is not active; the bar controller is {mode}."),
        WorkspaceStatus::SavedActive => println!("Full workspace is active in the saved session."),
        WorkspaceStatus::Recovering => println!("Full workspace recovery is pending. Run `vela space exit` to recover."),
        WorkspaceStatus::FullscreenRecovering => println!("Fullscreen bar recovery is pending. Run `vela recover` or `vela bar fullscreen exit` to recover."),
    }
    Ok(())
}

pub(crate) fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["enter"] => enter_space(),
        ["exit"] => {
            if exit_space()? {
                println!("Run `vela bar refresh` to load any profile changes deferred while the bars were hidden.");
            }
            Ok(())
        }
        ["status"] => status_space(),
        _ => Err("Usage: vela space enter|exit|status".into()),
    }
}

pub(crate) struct MappedBars {
    screen: Screen,
    docks: [Dock; COUNT],
    edge: Option<Edge>,
}

impl MappedBars {
    pub(crate) fn targets(&self) -> [Target; COUNT] { self.docks.map(|dock| dock.process) }

    pub(crate) fn edge(&self) -> Option<crate::studio::recipe::Edge> {
        Some(match self.edge? {
            Edge::Top => crate::studio::recipe::Edge::Top,
            Edge::Bottom => crate::studio::recipe::Edge::Bottom,
        })
    }

    pub(crate) fn recheck(&self, state: &native::BarState<'_>, index: usize) -> Result<(), String> {
        let desktop = desktop::Desktop { state };
        desktop.focus()?;
        desktop.same_refresh_screen(&self.screen)?;
        if !desktop.current_dock(&self.screen, index, self.docks[index])? {
            return Err("the original regular bar is no longer viewable".into());
        }
        Ok(())
    }
}

/// Read-only snapshot for regular-bar refresh, with all windows in slot order.
pub(crate) fn verified_mapped_bars(state: &native::BarState<'_>) -> Result<Option<MappedBars>, String> {
    if native::space_pending(state.root())? {
        return Err("full workspace recovery is pending; run `vela space exit` first".into());
    }
    let desktop = desktop::Desktop { state };
    let screen = desktop.screen()?;
    desktop.interlock()?;
    if crate::bspwm::focus_window(false).is_err() { return Ok(None); }
    let survey = desktop.survey(&screen)?;
    if survey.shown.contains(&false) || desktop.screen()? != screen {
        return Err("the five regular bars are not all viewable on the same X screen".into());
    }
    Ok(Some(MappedBars { edge: survey.edge(&screen).ok(), screen, docks: survey.docks }))
}

#[cfg(test)]
mod tests;
