use super::*;
use std::cell::Cell;

struct Fake {
    screen: Screen,
    targets: [Dock; COUNT],
    shown: [bool; COUNT],
    foreign: [bool; 4],
    padding: u32,
    record: Option<Journal>,
    calls: Vec<(u32, bool)>,
    padding_calls: Vec<(u32, Edge, u32)>,
    mode: Option<&'static str>,
    focus: bool,
    fail_at: Option<u32>,
    undo_failure: bool,
    auto_pad: bool,
    old_exited: bool,
    survey_count: Cell<u32>,
}

impl Fake {
    fn new(edge: Edge) -> Self {
        let screen = Screen {
            server: Server { boot: "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".into(), display: 0, device: 1, inode: 2 },
            root: 7, check: 8, wm: Target { pid: 19, start: 400 }, monitor: 64, width: 1024, height: 768, ignore_struts: false,
        };
        Self {
            targets: std::array::from_fn(|i| {
                let mut strut = [0; 4];
                strut[edge.index()] = 51;
                Dock { xid: i as u32 + 10, process: Target { pid: i as u32 + 100, start: 50 },
                    geometry: [i as u32 * 100, if edge == Edge::Top { 15 } else { 717 }, 100, 36], strut }
            }),
            screen, shown: [true; COUNT], foreign: [false; 4], padding: 51, record: None,
            calls: vec![], padding_calls: vec![], mode: None, focus: true, fail_at: None,
            undo_failure: false, auto_pad: false, old_exited: true, survey_count: Cell::new(0),
        }
    }
}

impl Session for Fake {
    fn mode(&self) -> Result<Option<&'static str>, String> { Ok(self.mode) }
    fn server(&self) -> Result<Server, String> { Ok(self.screen.server.clone()) }
    fn old_processes_exited(&self, _: &Journal) -> Result<bool, String> { Ok(self.old_exited) }
    fn screen(&self) -> Result<Screen, String> { Ok(self.screen.clone()) }
    fn focus(&self) -> Result<(), String> { self.focus.then_some(()).ok_or("fullscreen".into()) }
    fn survey(&self, _: &Screen) -> Result<Survey, String> {
        self.survey_count.set(self.survey_count.get() + 1);
        Ok(Survey { docks: self.targets, shown: self.shown, foreign: self.foreign })
    }
    fn padding(&self, _: &Screen, _: Edge) -> Result<u32, String> { Ok(self.padding) }
    fn set_padding(&mut self, screen: &Screen, edge: Edge, before: u32, after: u32) -> Result<(), String> {
        assert_eq!(self.padding, before);
        assert!(self.record.is_some());
        self.padding_calls.push((screen.monitor, edge, after));
        self.padding = after;
        Ok(())
    }
    fn map(&mut self, _: &Screen, i: usize, target: Dock, shown: bool) -> Result<(), String> {
        assert_eq!(self.targets[i], target);
        assert!(self.record.as_ref().unwrap().attempted > i);
        self.calls.push((target.xid, shown));
        if shown && self.undo_failure { return Err("blocked show".into()); }
        self.shown[i] = shown;
        if shown && self.auto_pad { self.padding = 51; }
        if !shown && self.fail_at == Some(target.xid) { return Err("uncertain hide".into()); }
        Ok(())
    }
    fn read(&self) -> Result<Option<Journal>, String> { Ok(self.record.clone()) }
    fn write(&mut self, record: Option<&Journal>) -> Result<(), String> { self.record = record.cloned(); Ok(()) }
}

#[test]
fn reclaims_and_restores_either_edge_before_allowing_a_refresh() {
    for edge in [Edge::Top, Edge::Bottom] {
        let mut f = Fake::new(edge);
        f.foreign[if edge == Edge::Top { 3 } else { 2 }] = true;
        enter(&mut f).unwrap();
        assert_eq!(f.shown, [false; COUNT]);
        assert_eq!(f.record.as_ref().unwrap().phase, Phase::Active);
        assert_eq!(f.padding_calls, [(64, edge, 0)]);
        assert!(exit(&mut f).unwrap());
        assert_eq!(f.shown, [true; COUNT]);
        assert_eq!(f.padding_calls, [(64, edge, 0), (64, edge, 51)]);
        assert!(f.record.is_none());
    }
}

#[test]
fn rollback_owns_only_attempted_windows_and_remains_recoverable_on_failure() {
    let mut f = Fake::new(Edge::Top);
    f.fail_at = Some(12);
    f.undo_failure = true;
    assert!(enter(&mut f).is_err());
    assert_eq!(f.record.as_ref().unwrap().attempted, 3);
    assert_eq!(f.shown, [false, false, false, true, true]);
    assert!(f.padding_calls.is_empty());
    f.undo_failure = false;
    exit(&mut f).unwrap();
    assert_eq!(&f.calls[4..], [(12, true), (11, true), (10, true)]);
    assert!(f.record.is_none());
}

#[test]
fn reports_manual_state_and_never_offers_refresh_after_stale_cleanup() {
    let mut f = Fake::new(Edge::Top);
    for mode in ["hidden", "expanded"] {
        f.mode = Some(mode);
        enter(&mut f).unwrap();
        assert_eq!(f.survey_count.get(), 0);
    }
    f.mode = None;
    f.foreign[2] = true;
    assert!(enter(&mut f).is_err());
    f.foreign[2] = false;
    f.focus = false;
    assert!(enter(&mut f).is_err());
    assert!(f.calls.is_empty());
    f.focus = true;
    enter(&mut f).unwrap();
    f.targets[0].process.start += 1;
    assert!(exit(&mut f).is_err());
    assert_eq!(f.calls.len(), 5);
    assert!(f.record.is_some());
    f.screen.server.inode += 1;
    f.old_exited = false;
    assert!(exit(&mut f).is_err());
    assert!(f.record.is_some());
    f.old_exited = true;
    assert!(!exit(&mut f).unwrap());
    assert_eq!(f.calls.len(), 5);
    assert!(f.record.is_none());
}

#[test]
fn an_already_zero_edge_stays_exactly_zero_even_if_remapping_restores_struts() {
    let mut f = Fake::new(Edge::Bottom);
    f.padding = 0;
    f.auto_pad = true;
    enter(&mut f).unwrap();
    assert!(f.padding_calls.is_empty());
    exit(&mut f).unwrap();
    assert_eq!(f.padding_calls, [(64, Edge::Bottom, 0)]);
    assert_eq!(f.padding, 0);
}

#[test]
fn journal_is_strict_and_manual_padding_conflicts_do_not_mutate() {
    let mut f = Fake::new(Edge::Top);
    f.padding = 60;
    assert!(enter(&mut f).is_err());
    assert!(f.record.is_none());
    f.padding = 51;
    enter(&mut f).unwrap();
    let encoded = f.record.as_ref().unwrap().encode();
    assert_eq!(Journal::decode(&encoded), f.record);
    assert!(Journal::decode(&encoded.replace("active top 51 5", "active top 51 4")).is_none());
    assert!(Journal::decode(&encoded.replace("active top 51 5", "active top 60 5")).is_none());
    f.padding = 60;
    assert!(exit(&mut f).is_err());
    assert_eq!(f.calls.len(), 5);
    assert_eq!(f.padding, 60);
    assert!(f.record.is_some());
}
