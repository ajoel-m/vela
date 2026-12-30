#[path = "../src/resources.rs"]
mod resources;

use resources::measure;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::Duration;

struct Proc(PathBuf);

impl Proc {
    fn new(label: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("proc-{label}-{}", process::id()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("stat"), "cpu 100 10 30 400 10 0 0 0 60 1\n").unwrap();
        fs::write(root.join("meminfo"), "MemTotal: 8192 kB\nMemAvailable: 6144 kB\n").unwrap();
        Self(root)
    }

    fn task(&self, pid: u32, name: &str, start: u64, user: u64, system: u64) {
        let dir = self.0.join(pid.to_string());
        fs::create_dir_all(&dir).unwrap();
        let stat = format!(
            "{pid} ({name}) S 1 1 1 0 0 0 0 0 0 0 {user} {system} 0 0 20 0 1 0 {start} 0 0\n"
        );
        fs::write(dir.join("stat"), stat).unwrap();
        fs::write(dir.join("status"), format!("Name:\t{name}\nVmRSS:\t1536 kB\n")).unwrap();
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn reports_cpu_deltas_and_final_ram_without_guessing_a_profile() {
    let tree = Proc::new("delta");
    tree.task(10, "polybar", 123, 14, 3);
    tree.task(20, "private) title", 42, 1, 1);
    let report = measure(&[], &tree.0, |interval| {
        assert_eq!(interval, Duration::from_secs(3));
        // +25 busy, +70 idle, +5 iowait; guest ticks already count in user/nice.
        fs::write(tree.0.join("stat"), "cpu 110 12 34 470 15 3 5 1 65 2\ncpu0 0 0\n").unwrap();
        fs::write(tree.0.join("meminfo"), "MemTotal: 8192 kB\nMemAvailable: 2048 kB\n").unwrap();
        tree.task(10, "polybar", 123, 16, 4);
    })
    .unwrap();
    assert!(report.contains("CPU: 25.00%"));
    assert!(report.contains("RAM (MiB): total 8.0, available 2.0, used 6.0"));
    assert!(report.contains("RSS (MiB)"));
    assert!(report
        .split_whitespace()
        .collect::<Vec<_>>()
        .windows(4)
        .any(|row| row == ["polybar", "10", "3.00%", "1.5"]));
    for hidden in ["private", "title", "zero", "core", "pulse"] {
        assert!(!report.contains(hidden));
    }
}

#[test]
fn ignores_vanished_tasks_and_never_charges_cpu_to_reused_pids() {
    let tree = Proc::new("pid");
    tree.task(1, "bspwm", 20, 5, 1);
    tree.task(2, "kitty", 55, 10, 1);
    let report = measure(&["15"], &tree.0, |interval| {
        assert_eq!(interval, Duration::from_secs(15));
        fs::write(tree.0.join("stat"), "cpu 200 10 30 400 10 0 0 0\n").unwrap();
        fs::remove_dir_all(tree.0.join("1")).unwrap();
        tree.task(2, "kitty", 66, 12, 1);
        tree.task(3, "picom", 76, 10, 0);
        fs::create_dir(tree.0.join("4")).unwrap();
    })
    .unwrap();
    assert!(!report.contains("bspwm"));
    for name in ["kitty", "picom"] {
        assert!(report
            .lines()
            .any(|line| line.contains(name) && line.contains("n/a")));
    }
}

#[test]
fn aggregate_still_works_when_desktop_processes_are_not_visible() {
    let tree = Proc::new("empty");
    tree.task(7, "unknown", 32, 0, 0);
    let report = measure(&["1"], &tree.0, |_| {
        fs::write(tree.0.join("stat"), "cpu 100 10 30 500 10 0 0 0").unwrap();
    })
    .unwrap();
    assert!(report.contains("CPU: 0.00%"));
    assert!(report.contains("No matching desktop processes visible"));
}

#[test]
fn invalid_or_reset_counters_never_produce_misleading_percentages() {
    let tree = Proc::new("invalid");
    for stat in [
        "cpu 100 10 30 400 10 0 0 0",
        "cpu 99 10 30 600 10 0 0 0",
        "cpu0 100 10 30 600 10 0 0 0",
        "cpu 100 bad 30 600 10 0 0 0",
    ] {
        fs::write(tree.0.join("stat"), "cpu 100 10 30 400 10 0 0 0").unwrap();
        let error = measure(&["1"], &tree.0, |_| fs::write(tree.0.join("stat"), stat).unwrap());
        assert!(error.is_err());
    }
    for memory in ["MemTotal: 2 kB", "MemTotal: 2 kB\nMemAvailable: 3 kB", ""] {
        fs::write(tree.0.join("stat"), "cpu 100 10 30 400 10 0 0 0").unwrap();
        fs::write(tree.0.join("meminfo"), memory).unwrap();
        let error = measure(&[], &tree.0, |_| {
            fs::write(tree.0.join("stat"), "cpu 110 10 30 400 10 0 0 0").unwrap();
        });
        assert!(error.is_err());
    }
}

#[test]
fn measure_rejects_invalid_windows_before_sampling() {
    for args in [
        ["0"].as_slice(),
        &["16"],
        &["1.5"],
        &["1", "2"],
        &["--themes", "."],
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_vela"))
            .env_clear()
            .arg("measure")
            .args(args)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("measure requires 1 to 15 seconds"));
    }
}
