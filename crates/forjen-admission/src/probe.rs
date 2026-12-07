//! What the machine has: cores, memory, and whether a process is still there. Read from the operating
//! system the plain way (`/proc`, `sysctl`, `vm_stat`); where a value cannot be read it is unknown, and
//! an unknown value never blocks a command.

use std::process::{Command, Stdio};

pub fn cores() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A `Name:   123 kB` line of `/proc/meminfo`, in megabytes.
fn meminfo(text: &str, name: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with(name))?;
    line.split_whitespace()
        .nth(1)?
        .parse::<u64>()
        .ok()
        .map(|kb| kb / 1024)
}

/// The free, inactive and speculative pages of `vm_stat`, in megabytes.
fn vm_stat(text: &str) -> Option<u64> {
    let page: u64 = text
        .lines()
        .next()?
        .split("page size of ")
        .nth(1)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let pages = |name: &str| -> u64 {
        text.lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.rsplit(':').next())
            .and_then(|v| v.trim().trim_end_matches('.').parse().ok())
            .unwrap_or(0)
    };
    Some(
        (pages("Pages free") + pages("Pages inactive") + pages("Pages speculative")) * page
            / (1024 * 1024),
    )
}

pub fn total_memory_mb() -> Option<u64> {
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        return meminfo(&text, "MemTotal:");
    }
    output("sysctl", &["-n", "hw.memsize"])?
        .trim()
        .parse::<u64>()
        .ok()
        .map(|bytes| bytes / (1024 * 1024))
}

/// Memory a new process could use without pushing others out.
pub fn free_memory_mb() -> Option<u64> {
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        return meminfo(&text, "MemAvailable:");
    }
    vm_stat(&output("vm_stat", &[])?)
}

/// One-minute load average.
pub fn load() -> Option<f64> {
    if let Ok(text) = std::fs::read_to_string("/proc/loadavg") {
        return text.split_whitespace().next()?.parse().ok();
    }
    output("sysctl", &["-n", "vm.loadavg"])?
        .split_whitespace()
        .find_map(|field| field.parse().ok())
}

/// The process exists. When that cannot be told, it is taken as alive: its silence will expire it.
pub fn alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    if std::path::Path::new("/proc/self").exists() {
        return std::path::Path::new(&format!("/proc/{pid}")).exists();
    }
    if cfg!(unix) {
        // `kill -0` sends nothing: it only asks whether the process can be signalled.
        return Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_or(true, |status| status.success());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_formats() {
        let meminfo_text = "MemTotal:       16384000 kB\nMemFree:         1024000 kB\nMemAvailable:    8192000 kB\n";
        assert_eq!(meminfo(meminfo_text, "MemTotal:"), Some(16000));
        assert_eq!(meminfo(meminfo_text, "MemAvailable:"), Some(8000));
        let vm = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                               100000.\nPages active:                             500000.\nPages inactive:                           200000.\nPages speculative:                         20000.\n";
        assert_eq!(vm_stat(vm), Some(320_000 * 16384 / (1024 * 1024)));
        assert_eq!(vm_stat("garbage"), None);
    }

    #[test]
    fn this_machine_answers() {
        assert!(cores() >= 1);
        assert!(alive(std::process::id()));
        assert!(
            !alive(4_194_000),
            "a pid above the usual range is not a live process"
        );
        if let Some(total) = total_memory_mb() {
            assert!(total > 256);
        }
    }
}
