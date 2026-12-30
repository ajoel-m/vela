use super::{full::Plan, home, placement, Home};
use crate::studio::recipe::Edge;
use std::collections::BTreeMap;
use std::ops::Range;

const CONFIG: &str = ".config/polybar/current.ini";
pub(super) const BACKUP: &str = ".vela/polybar-polling.backup";
pub(super) const HEADER: &str = "VELA POLLING 1\n";
const MODULES: [(&str, &str); 2] = [
    ("module/cpu", "internal/cpu"),
    ("module/ram", "internal/memory"),
];

#[derive(Default)]
struct Module {
    section: bool,
    kind: bool,
    interval: bool,
}

fn interval(value: &str) -> Result<f64, String> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let valid = match value.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(value),
    };
    value
        .parse::<f64>()
        .ok()
        .filter(|n| valid && n.is_finite() && *n > 0.0)
        .ok_or_else(|| "expected a positive numeric Polybar interval".into())
}

fn adjust(module: &mut Module, index: usize, line: &str) -> Result<Option<String>, String> {
    let text = line.trim();
    if text.is_empty() || text.starts_with([';', '#']) {
        return Ok(None);
    }
    let (key, value) = text.split_once('=').ok_or("invalid Polybar module line")?;
    let value = value.trim();
    let (name, expected) = MODULES[index];
    match key.trim() {
        "type" if !module.kind && value == expected => module.kind = true,
        "interval" if !module.interval => {
            module.interval = true;
            if interval(value)? < 5.0 {
                return Ok(Some(line.replacen(value, "5", 1)));
            }
        }
        "type" | "interval" | "inherit" | "include-file" | "include-directory" => {
            return Err(format!("unsupported or duplicate setting in {name}"));
        }
        _ => {}
    }
    Ok(None)
}

fn render(input: &str) -> Result<String, String> {
    let mut seen = [Module::default(), Module::default()];
    let mut active = None;
    let mut output = String::with_capacity(input.len());
    for line in input.split_inclusive('\n') {
        let text = line.trim();
        if let Some(header) = text.strip_prefix('[') {
            let section = header.strip_suffix(']').ok_or("invalid Polybar section")?;
            if section.is_empty() || section.trim() != section || section.contains(['[', ']']) {
                return Err("ambiguous Polybar section".into());
            }
            active = MODULES.iter().position(|(name, _)| *name == section);
            if let Some(i) = active {
                if seen[i].section {
                    return Err(format!("duplicate Polybar section: {section}"));
                }
                seen[i].section = true;
            }
        } else if let Some(i) = active {
            if let Some(adjusted) = adjust(&mut seen[i], i, line)? {
                output.push_str(&adjusted);
                continue;
            }
        }
        output.push_str(line);
    }
    for (module, (name, _)) in seen.iter().zip(MODULES) {
        if !module.kind || !module.interval {
            return Err(format!("missing {name} or its type or interval"));
        }
    }
    Ok(output)
}

type Settings<'a> = BTreeMap<&'a str, (&'a str, Range<usize>)>;

fn literal_minute_format(value: &str) -> bool {
    let mut bytes = value.bytes();
    let mut directive = false;
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            // No seconds, locale expansions, references or composite times.
            if !bytes.next().is_some_and(|code| b"HIklMpPaAbBdemYyjuw".contains(&code)) {
                return false;
            }
            directive = true;
        } else if !(byte.is_ascii_alphanumeric() || b" -:.,/_()".contains(&byte)) {
            return false;
        }
    }
    directive
}

fn clock_interval(clock: &Settings<'_>) -> Option<Range<usize>> {
    let value = |key| clock.get(key).map(|(value, _)| *value);
    let label = value("label")?;
    if value("type") != Some("internal/date")
        || value("format") != Some("<label>")
        || !label.contains("%time%")
        || label.replace("%date%", "").replace("%time%", "")
            .bytes().any(|byte| !b" |:/-".contains(&byte))
        || !["time", "date"].into_iter().all(|key| value(key).is_some_and(literal_minute_format))
        || !["time-alt", "date-alt"].into_iter().filter_map(value).all(literal_minute_format)
    {
        return None;
    }
    let (old, range) = clock.get("interval")?;
    (interval(old).ok()? < 5.0).then(|| range.clone())
}

fn render_essential(input: &str) -> Result<String, String> {
    if !input.lines().any(|line| line.trim() == "[bar/top]") {
        // Older/minimal supported layouts retain the interval-only policy.
        return Ok(input.to_owned());
    }
    let mut settings = [Settings::new(), Settings::new(), Settings::new()];
    let mut seen = [false; 3];
    let mut active = None;
    let mut colors_include = false;
    let mut section = "";
    let mut offset = 0;
    for line in input.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let text = line.trim();
        if text.is_empty() || text.starts_with([';', '#']) {
            continue;
        }
        // The interval renderer already validated section header syntax.
        if text.starts_with('[') {
            section = text;
            active = ["[bar/top]", "[bar/main]", "[module/date]"].iter().position(|name| *name == section);
            if let Some(i) = active {
                if std::mem::replace(&mut seen[i], true) {
                    return Err(format!("duplicate Polybar section: {section}"));
                }
            }
            continue;
        }
        let Some((raw_key, rhs)) = line.split_once('=') else {
            if active.is_some() {
                return Err(format!("invalid Polybar setting in {section}"));
            }
            continue;
        };
        let key = raw_key.trim();
        let value = rhs.trim();
        match key {
            "include-file"
                if matches!(section, "" | "[global/wm]")
                    && !colors_include && value == "~/.config/polybar/colors.ini" =>
            {
                colors_include = true;
            }
            "include-file" | "include-directory" => return Err("unsupported or duplicate Polybar include for Zero layout".into()),
            _ => {}
        }
        let Some(i) = active else { continue };
        let watched = match i {
            0 | 1 => matches!(key, "inherit" | "modules-left" | "modules-right" | "modules-center"),
            _ => matches!(key, "inherit" | "type" | "interval" | "time" | "date" | "time-alt" | "date-alt" | "format" | "label"),
        };
        if watched {
            let value_start = start + raw_key.len() + 1 + rhs.len() - rhs.trim_start().len();
            if settings[i].insert(key, (value, value_start..value_start + value.len())).is_some() {
                return Err(format!("duplicate Polybar setting in {section}: {key}"));
            }
        }
    }

    let [top, main, clock] = &settings;
    let modules = |map: &Settings<'_>, side| map.get(side).is_some_and(|(value, _)| !value.is_empty());
    let inherits = match top.get("inherit").map(|(value, _)| *value) {
        None => false,
        Some("bar/main") if seen[1] && !main.contains_key("inherit") => true,
        _ => return Err("unsupported Polybar inheritance for [bar/top]".into()),
    };
    if ["modules-left", "modules-right"].into_iter().any(|key| modules(top, key) || (inherits && modules(main, key))) {
        return Err("unsupported additional module lists for [bar/top]".into());
    }
    let (value, list) = top.get("modules-center").ok_or("missing [bar/top] modules-center")?;
    if !value.bytes().all(|byte| byte.is_ascii_lowercase() || matches!(byte, b' ' | b'\t'))
        || !value.split_ascii_whitespace().eq(["cpu", "ram", "brightness", "alsa", "battery", "network"])
    {
        return Err("unsupported [bar/top] modules-center for Zero layout".into());
    }
    let mut edits = vec![(list.clone(), "brightness alsa battery")];
    if !clock.contains_key("inherit") {
        if let Some(range) = clock_interval(clock) {
            edits.push((range, "5"));
        }
    }
    edits.sort_unstable_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut output = input.to_owned();
    for (range, value) in edits {
        output.replace_range(range, value);
    }
    Ok(output)
}

#[derive(Clone, Copy)]
pub(super) enum Request<'a> {
    Full(&'a str, Edge),
    Standalone(&'a str),
    ClearEdge,
}

pub(super) fn plan(home: &Home, request: Request<'_>) -> Result<(Plan, bool), String> {
    let require_backup = matches!(request, Request::ClearEdge | Request::Full("restore", _) | Request::Standalone("restore"));
    let mut was_bottom = false;
    let plan = Plan::read(home, CONFIG, BACKUP, HEADER, require_backup, |original, current| {
        // This file can contain commands. Accept only exact known versions
        // of the polling policy, optionally composed with managed placement.
        let legacy = render(original)?;
        let essential = if matches!(request, Request::Full("zero", _)) {
            Some(render_essential(&legacy)?)
        } else if current != original && current != legacy {
            render_essential(&legacy).ok()
        } else {
            None
        };
        let choices = [Some(original), Some(&legacy), essential.as_deref()];
        let known = choices.into_iter().flatten().find(|candidate| *candidate == current);
        let (unplaced, essential_in_use) = if let Some(known) = known {
            (known, current != original && current != legacy)
        } else {
            let unplaced = choices.into_iter().flatten().find(|candidate| {
                placement::render(candidate, placement::FileKind::Regular, Edge::Bottom)
                    .is_ok_and(|placed| placed == current)
            }).ok_or("manual Polybar polling or placement edit detected")?;
            was_bottom = true;
            (unplaced, unplaced != original && unplaced != legacy)
        };
        let (target, edge) = match request {
            Request::Full("zero", edge) => (essential.as_deref().unwrap_or(&legacy), edge),
            Request::Full(_, edge) => (original, edge),
            Request::ClearEdge => (unplaced, Edge::Original),
            Request::Standalone(action) => {
                let target = match action {
                    "restore" => original,
                    "zero" if essential_in_use => unplaced,
                    _ => &legacy,
                };
                (target, if was_bottom { Edge::Bottom } else { Edge::Original })
            }
        };
        placement::render(target, placement::FileKind::Regular, edge)
    })?;
    Ok((plan, was_bottom))
}

pub(crate) fn run(action: &str) -> Result<(), String> {
    let restore = match action {
        "zero" => false,
        "restore" => true,
        _ => return Err(crate::USAGE.into()),
    };
    let home = home()?;
    home.locked(|| {
        let (plan, bottom) = plan(&home, Request::Standalone(action))?;
        plan.standalone(&home, restore && !bottom)
    })?;
    if restore {
        println!("Restored Polybar layout and polling settings for the next normal launch.");
    } else {
        println!("Polybar CPU and RAM intervals: at least 5 seconds on the next normal launch.");
    }
    Ok(())
}
