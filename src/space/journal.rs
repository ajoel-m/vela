use super::*;
use std::fmt::Write;

const HEADER: &str = "VELA BAR SPACE 1";

pub(super) fn boot_id(value: &str) -> bool {
    value.len() == 36 && value.bytes().enumerate().all(|(i, b)| {
        if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() }
    })
}

fn fields<const N: usize>(line: &str) -> Option<[&str; N]> {
    line.split(' ').collect::<Vec<_>>().try_into().ok()
}

fn positive(value: &str) -> Option<u32> { value.parse::<u32>().ok().filter(|&n| n > 0) }

fn process(pid: &str, start: &str) -> Option<Target> {
    let pid = positive(pid).filter(|n| (2..=i32::MAX as u32).contains(n))?;
    let start = start.parse().ok().filter(|&n| n > 0)?;
    Some(Target { pid, start })
}

impl Journal {
    pub(super) fn encode(&self) -> String {
        let s = &self.screen;
        let phase = match self.phase { Phase::Entering => "enter", Phase::Active => "active", Phase::Exiting => "exit" };
        let edge = match self.edge { Edge::Top => "top", Edge::Bottom => "bottom" };
        let mut value = format!(
            "{HEADER}\n{} {} {} {}\n{} {} {} {} {} {} {} {}\n{phase} {edge} {} {}\n",
            s.server.boot, s.server.display, s.server.device, s.server.inode,
            s.root, s.check, s.wm.pid, s.wm.start, s.monitor, s.width, s.height, s.ignore_struts,
            self.padding, self.attempted,
        );
        for d in &self.targets {
            let [x, y, w, h] = d.geometry;
            let [left, right, top, bottom] = d.strut;
            let _ = writeln!(value, "{} {} {} {x} {y} {w} {h} {left} {right} {top} {bottom}", d.xid, d.process.pid, d.process.start);
        }
        value
    }

    pub(super) fn decode(value: &str) -> Option<Self> {
        let mut lines = value.strip_suffix('\n')?.split('\n');
        if lines.next()? != HEADER { return None; }
        let [boot, display, device, inode] = fields(lines.next()?)?;
        if !boot_id(boot) { return None; }
        let server = Server { boot: boot.into(), display: display.parse().ok()?, device: device.parse().ok()?, inode: inode.parse().ok()? };
        let [root, check, pid, start, monitor, width, height, ignore_struts] = fields(lines.next()?)?;
        let screen = Screen {
            server, root: positive(root)?, check: positive(check)?, wm: process(pid, start)?,
            monitor: positive(monitor)?, width: positive(width)?, height: positive(height)?, ignore_struts: ignore_struts.parse().ok()?,
        };
        if screen.root == screen.check || screen.width > 32767 || screen.height > 32767 { return None; }
        let [phase, edge, padding, attempted] = fields(lines.next()?)?;
        let phase = match phase { "enter" => Phase::Entering, "active" => Phase::Active, "exit" => Phase::Exiting, _ => return None };
        let edge = match edge { "top" => Edge::Top, "bottom" => Edge::Bottom, _ => return None };
        let (padding, attempted) = (padding.parse().ok()?, attempted.parse().ok()?);
        if attempted > COUNT || (phase == Phase::Active && attempted != COUNT) { return None; }
        let mut targets: Vec<Dock> = Vec::new();
        for _ in 0..COUNT {
            let [xid, pid, start, x, y, w, h, l, r, t, b] = fields(lines.next()?)?;
            let dock = Dock {
                xid: positive(xid)?, process: process(pid, start)?,
                geometry: [x.parse().ok()?, y.parse().ok()?, positive(w)?, positive(h)?],
                strut: [l.parse().ok()?, r.parse().ok()?, t.parse().ok()?, b.parse().ok()?],
            };
            if dock.xid == screen.root || dock.xid == screen.check || dock.process.pid == screen.wm.pid
                || targets.iter().any(|d| d.xid == dock.xid || d.process.pid == dock.process.pid)
            {
                return None;
            }
            targets.push(dock);
        }
        let targets = targets.try_into().ok()?;
        let record = Self { screen, phase, edge, padding, attempted, targets };
        let survey = Survey { docks: targets, shown: [true; COUNT], foreign: [false; 4] };
        if lines.next().is_some() || record.encode() != value || survey.edge(&record.screen).ok()? != edge
            || (padding != 0 && (record.screen.ignore_struts || padding != survey.reservation(edge).ok()?))
        {
            return None;
        }
        Some(record)
    }
}
