use super::{full::Plan, home, placement, Home};
use crate::studio::recipe::Edge;

const CONFIG: &str = ".config/polybar/workspace.ini";
pub(super) const BACKUP: &str = ".vela/polybar-workspaces.backup";
pub(super) const HEADER: &str = "VELA WORKSPACES 1\n";
const MAIN: &str = "bar/main";
const PRIMARY: &str = "bar/primary";
const ORIGINAL_FONT: &str = "\"Iosevka Nerd Font:size=18;5\"";
const COMPACT_FONT: &str = "\"Iosevka Nerd Font:size=14;4\"";

fn compact(input: &str) -> Result<String, String> {
    let mut section = "";
    let mut main = false;
    let mut primary = false;
    let mut font = false;
    let mut inherits_main = false;
    let mut centers_workspaces = false;
    let mut colors_include = false;
    let mut output = String::with_capacity(input.len());

    for line in input.split_inclusive('\n') {
        // Permit horizontal tabs and LF/CRLF, but not embedded control codes.
        let body = match line.strip_suffix('\n') {
            Some(body) => body.strip_suffix('\r').unwrap_or(body),
            None => line,
        };
        if body.chars().any(|c| c.is_control() && c != '\t') {
            return Err("unsupported control character in Polybar configuration".into());
        }
        let text = body.trim();
        if let Some(header) = text.strip_prefix('[') {
            section = header.strip_suffix(']').ok_or("invalid Polybar section")?;
            if section.is_empty() || section.trim() != section || section.contains(['[', ']']) {
                return Err("ambiguous Polybar section".into());
            }
            match section {
                MAIN if !main => main = true,
                PRIMARY if !primary => primary = true,
                MAIN | PRIMARY => return Err(format!("duplicate Polybar section: {section}")),
                _ => {}
            }
        } else if !text.is_empty() && !text.starts_with([';', '#']) {
            let (key, value) = text.split_once('=').ok_or("invalid Polybar setting")?;
            let value = value.trim();
            match (section, key.trim()) {
                ("" | "global/wm", "include-file")
                    if !colors_include && value == "~/.config/polybar/colors.ini" =>
                {
                    colors_include = true;
                }
                (_, "include-file" | "include-directory") => {
                    return Err("unsupported or duplicate Polybar include".into());
                }
                (MAIN, "font-0") if !font && value == ORIGINAL_FONT => {
                    font = true;
                    output.push_str(&line.replacen(ORIGINAL_FONT, COMPACT_FONT, 1));
                    continue;
                }
                (PRIMARY, "inherit") if !inherits_main && value == MAIN => inherits_main = true,
                (PRIMARY, "modules-center") if !centers_workspaces && value == "workspaces" => {
                    centers_workspaces = true;
                }
                (MAIN | PRIMARY, "font-0" | "inherit") | (PRIMARY, "modules-center") => {
                    return Err(format!("unsupported or duplicate setting in [{section}]: {key}"));
                }
                _ => {}
            }
        }
        output.push_str(line);
    }

    if !font || !inherits_main || !centers_workspaces {
        return Err("expected [bar/primary] with centered workspaces inheriting [bar/main]'s default font".into());
    }
    Ok(output)
}

// The font and edge share the same baseline. Match the complete bytes before
// changing either axis, so compact survives a named switch or its restore.
fn current_variant<'a>(
    original: &'a str,
    compact: Option<&'a str>,
    current: &str,
) -> Result<(&'a str, bool), String> {
    let choices = [Some(original), compact];
    if let Some(matches) = choices.into_iter().flatten().find(|candidate| *candidate == current) {
        return Ok((matches, false));
    }
    choices.into_iter().flatten().find(|candidate| {
        placement::render(candidate, placement::FileKind::Workspace, Edge::Bottom)
            .is_ok_and(|value| value == current)
    }).map(|matches| (matches, true))
      .ok_or_else(|| "manual Polybar workspace edit detected".into())
}

pub(super) fn plan_edge(home: &Home, edge: Edge, require_backup: bool) -> Result<Plan, String> {
    Plan::read(home, CONFIG, BACKUP, HEADER, require_backup, |original, current| {
        let compact = compact(original).ok();
        let (unplaced, _) = current_variant(original, compact.as_deref(), current)?;
        placement::render(unplaced, placement::FileKind::Workspace, edge)
    })
}

pub(crate) fn run(action: &str) -> Result<(), String> {
    let restore = match action {
        "compact" => false,
        "restore" => true,
        _ => return Err(crate::USAGE.into()),
    };
    let home = home()?;
    home.locked(|| {
        let mut bottom = false;
        let plan = Plan::read(&home, CONFIG, BACKUP, HEADER, restore, |original, current| {
            let compact = compact(original)?;
            (_, bottom) = current_variant(original, Some(&compact), current)?;
            let edge = if bottom { Edge::Bottom } else { Edge::Original };
            placement::render(if restore { original } else { &compact }, placement::FileKind::Workspace, edge)
        })?;
        plan.standalone(&home, restore && !bottom)
    })?;
    if restore {
        println!("Restored the original workspace bar font for the next normal launch.");
    } else {
        println!("Set the compact workspace bar font for the next normal launch.");
    }
    Ok(())
}
