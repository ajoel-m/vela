use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::time::Duration;

#[allow(dead_code)]
pub(crate) fn bundled_wallpapers_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/wallpapers"))
}

const DESKTOP: &[&str] = &[
    "bspwm", "sxhkd", "polybar", "picom", "kitty", "rofi", "feh", "dunst", "conky", "Xorg",
    "Xwayland",
];

fn cpu(root: &Path) -> Result<[u64; 8], String> {
    let stat = fs::read_to_string(root.join("stat")).map_err(|e| format!("proc/stat: {e}"))?;
    let mut fields = stat.lines().next().unwrap_or_default().split_whitespace();
    if fields.next() != Some("cpu") {
        return Err("missing aggregate CPU counters".into());
    }
    // User through steal. Guest times are already included in user and nice.
    let mut counters = [0; 8];
    for counter in &mut counters {
        *counter = fields
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or("invalid CPU counters")?;
    }
    Ok(counters)
}

fn cpu_delta(before: [u64; 8], after: [u64; 8]) -> Result<(u64, u64), String> {
    let mut total = 0u64;
    let mut idle = 0;
    for (index, (start, end)) in before.into_iter().zip(after).enumerate() {
        let ticks = end.checked_sub(start).ok_or("CPU counter decreased; retry")?;
        total = total.checked_add(ticks).ok_or("CPU counter overflow")?;
        if matches!(index, 3 | 4) {
            idle += ticks; // Idle and I/O wait.
        }
    }
    if total == 0 {
        return Err("CPU counters did not advance".into());
    }
    Ok((total - idle, total))
}

fn kib(text: &str, key: &str) -> Option<u64> {
    let value = text.lines().find_map(|line| line.strip_prefix(key))?;
    let mut fields = value.split_whitespace();
    let number = fields.next()?.parse().ok()?;
    (fields.next() == Some("kB") && fields.next().is_none()).then_some(number)
}

fn memory(root: &Path) -> Result<(u64, u64), String> {
    let info =
        fs::read_to_string(root.join("meminfo")).map_err(|e| format!("proc/meminfo: {e}"))?;
    let total = kib(&info, "MemTotal:").ok_or("missing or invalid MemTotal")?;
    let available = kib(&info, "MemAvailable:").ok_or("missing or invalid MemAvailable")?;
    if total == 0 || available > total {
        return Err("inconsistent RAM counters".into());
    }
    Ok((total, available))
}

struct Task {
    name: &'static str,
    start: u64,
    ticks: u64,
}

fn task(dir: &Path) -> Option<Task> {
    let stat = fs::read_to_string(dir.join("stat")).ok()?;
    // The parenthesized name may itself contain spaces and parentheses.
    let (name, rest) = stat.split_once(" (")?.1.rsplit_once(") ")?;
    let name = DESKTOP.iter().copied().find(|&known| known == name)?;
    let mut fields = rest.split_whitespace(); // Starts at field 3 (state).
    let user: u64 = fields.nth(11)?.parse().ok()?; // 14: utime
    let system = fields.next()?.parse().ok()?; // 15: stime
    let start = fields.nth(6)?.parse().ok()?; // 22: starttime
    Some(Task {
        name,
        start,
        ticks: user.checked_add(system)?,
    })
}

fn desktop(root: &Path) -> Result<BTreeMap<u32, Task>, String> {
    let mut tasks = BTreeMap::new();
    let entries = fs::read_dir(root).map_err(|e| format!("cannot list processes: {e}"))?;
    for entry in entries.flatten() {
        if let Ok(pid) = entry.file_name().to_string_lossy().parse() {
            if let Some(process) = task(&entry.path()) {
                tasks.insert(pid, process);
            }
        }
    }
    Ok(tasks)
}

fn mib(kib: u64) -> f64 {
    kib as f64 / 1024.0
}

fn percent(ticks: u64, total: u64) -> String {
    format!("{:.2}%", ticks as f64 * 100.0 / total as f64)
}

fn process_table(
    root: &Path,
    before: &BTreeMap<u32, Task>,
    after: BTreeMap<u32, Task>,
    total: u64,
) -> String {
    let mut rows = String::new();
    for (pid, process) in after {
        let dir = root.join(pid.to_string());
        let Ok(status) = fs::read_to_string(dir.join("status")) else {
            continue;
        };
        // A PID can be reused between reading its counters and its RSS.
        let Some(current) = task(&dir) else {
            continue;
        };
        if current.start != process.start || current.name != process.name {
            continue;
        }
        let share = before
            .get(&pid)
            .filter(|old| old.start == process.start && old.name == process.name)
            .and_then(|old| process.ticks.checked_sub(old.ticks))
            .filter(|&ticks| ticks <= total)
            .map(|ticks| percent(ticks, total))
            .unwrap_or_else(|| "n/a".into());
        let rss = kib(&status, "VmRSS:")
            .map(|value| format!("{:.1}", mib(value)))
            .unwrap_or_else(|| "n/a".into());
        writeln!(rows, "{:<11} {pid:>8} {share:>10} {rss:>12}", process.name).unwrap();
    }
    if rows.is_empty() {
        "No matching desktop processes visible.\n".into()
    } else {
        format!("NAME             PID        CPU    RSS (MiB)\n{rows}")
    }
}

pub fn measure(
    args: &[&str],
    root: &Path,
    pause: impl FnOnce(Duration),
) -> Result<String, String> {
    let seconds = match args {
        [] => Some(3),
        [duration] => duration.parse::<u64>().ok(),
        _ => None,
    }
    .filter(|seconds| (1..=15).contains(seconds))
    .ok_or("measure requires 1 to 15 seconds")?;

    let first = cpu(root)?;
    let before = desktop(root)?;
    pause(Duration::from_secs(seconds));
    let after = desktop(root)?;
    let (busy, total) = cpu_delta(first, cpu(root)?)?;
    let (ram, available) = memory(root)?;
    let table = process_table(root, &before, after, total);
    Ok(format!(
        "System ({seconds}s) CPU: {}\n\
         RAM (MiB): total {:.1}, available {:.1}, used {:.1}\n\n\
         Visible desktop processes (CPU share of system)\n{table}",
        percent(busy, total),
        mib(ram),
        mib(available),
        mib(ram - available),
    ))
}
