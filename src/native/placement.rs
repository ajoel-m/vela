use crate::studio::recipe::Edge;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

const REGULAR: [&str; 4] = ["bar/primary", "bar/secondary", "bar/log", "bar/top"];
const WORKSPACE: [&str; 1] = ["bar/primary"];

#[derive(Clone, Copy)]
pub(super) enum FileKind {
    Regular,
    Workspace,
}

#[derive(Default)]
struct Bar<'a> {
    inherit: bool,
    bottom: Option<Range<usize>>,
    offset: bool,
    center: Option<&'a str>,
    side: bool,
}

pub(super) fn render(input: &str, kind: FileKind, edge: Edge) -> Result<String, String> {
    if matches!(edge, Edge::Original | Edge::Left | Edge::Right | Edge::Hidden) {
        return Ok(input.to_owned());
    }
    let names: &[&str] = match kind {
        FileKind::Regular => &REGULAR,
        FileKind::Workspace => &WORKSPACE,
    };
    let mut bars = BTreeMap::<&str, Bar<'_>>::new();
    let mut seen = BTreeSet::new();
    let mut section = "";
    let mut offset = 0;
    let mut colors = false;
    for line in input.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let body = line.strip_suffix('\n').unwrap_or(line);
        let body = body.strip_suffix('\r').unwrap_or(body);
        if body.chars().any(|c| c.is_control() && c != '\t') {
            return Err("unsupported control character in Polybar placement".into());
        }
        let text = body.trim();
        if text.is_empty() || text.starts_with([';', '#']) {
            continue;
        }
        if let Some(header) = text.strip_prefix('[') {
            section = header.strip_suffix(']').ok_or("invalid Polybar placement section")?;
            if section.is_empty() || section.trim() != section || section.contains(['[', ']'])
                || !seen.insert(section)
            {
                return Err(format!("ambiguous Polybar placement section [{section}]"));
            }
            continue;
        }
        let (raw_key, rhs) = body.split_once('=').ok_or("invalid Polybar placement setting")?;
        let (key, value) = (raw_key.trim(), rhs.trim());
        match key {
            "include-file"
                if matches!(section, "" | "global/wm")
                    && !colors && value == "~/.config/polybar/colors.ini" =>
            {
                colors = true;
            }
            "include-file" | "include-directory" => {
                return Err("unsupported or duplicate Polybar placement include".into());
            }
            _ => {}
        }
        if section == "bar/main" && key == "inherit" {
            return Err("unsupported inheritance for Polybar [bar/main]".into());
        }
        if section != "bar/main" && !names.contains(&section) {
            continue;
        }
        let base = section == "bar/main";
        let bar = bars.entry(section).or_default();
        match key {
            "inherit" if !bar.inherit && value == "bar/main" => bar.inherit = true,
            // Explicit child settings take precedence. The base literal is
            // tracked for duplicate detection but never included in edits.
            "bottom" if bar.bottom.is_none() && (value == "false" || (base && value == "true")) => {
                let begin = start + raw_key.len() + 1 + rhs.len() - rhs.trim_start().len();
                bar.bottom = Some(begin..begin + value.len());
            }
            "offset-y" if !bar.offset && literal_offset(value) => bar.offset = true,
            "inherit" | "bottom" | "offset-y" => {
                return Err(format!("unsupported or duplicate {key} in Polybar [{section}]"));
            }
            "modules-center" if matches!(kind, FileKind::Workspace) => {
                if bar.center.replace(value).is_some() {
                    return Err(format!("duplicate workspace module list in [{section}]"));
                }
            }
            "modules-left" | "modules-right" if matches!(kind, FileKind::Workspace) => {
                bar.side |= !value.is_empty();
            }
            _ => {}
        }
    }
    if !seen.contains("bar/main") {
        return Err("missing Polybar [bar/main] placement section".into());
    }
    if matches!(kind, FileKind::Workspace)
        && (bars.get("bar/main").is_some_and(|bar| bar.side || bar.center.is_some_and(|v| !v.is_empty()))
            || !bars.get("bar/primary").is_some_and(|bar| !bar.side && bar.center == Some("workspaces")))
    {
        return Err("expected a centered Polybar workspace strip".into());
    }
    let mut edits = Vec::new();
    for name in names {
        let range = bars.get(name).filter(|bar| bar.inherit).and_then(|bar| bar.bottom.clone());
        edits.push(range.ok_or_else(|| format!(
            "expected Polybar [{name}] inheriting bar/main with explicit bottom = false"
        ))?);
    }
    let mut output = input.to_owned();
    if edge == Edge::Bottom {
        edits.sort_unstable_by_key(|range| std::cmp::Reverse(range.start));
        for range in edits {
            output.replace_range(range, "true");
        }
    }
    Ok(output)
}

fn literal_offset(value: &str) -> bool {
    let value = value.strip_suffix("px").unwrap_or(value);
    value.bytes().all(|byte| byte.is_ascii_digit()) && value.parse::<u16>().is_ok()
}

// The only supported include for placement must itself be palette data, not
// another source of bar sections, geometry or includes.
pub(super) fn check_colors(input: &str) -> Result<(), String> {
    let mut seen = false;
    for line in input.lines().map(str::trim) {
        if line.is_empty() || line.starts_with([';', '#']) {
            continue;
        }
        if line == "[color]" && !seen {
            seen = true;
        } else if !seen || line.starts_with('[') || !line.split_once('=').is_some_and(|(key, _)| {
            !key.trim().is_empty() && !matches!(key.trim(), "include-file" | "include-directory")
        }) {
            return Err("Polybar placement requires a palette-only colors.ini".into());
        }
    }
    if !seen {
        return Err("Polybar placement requires a palette-only colors.ini".into());
    }
    Ok(())
}
