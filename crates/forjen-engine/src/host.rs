//! What the machine has to give: cores, load, memory, swap, disk and memory pressure, read the way the
//! process itself is limited (a container or VM reports its own ceiling, not the host's).
//!
//! Every measurement is optional. What cannot be read is listed in `unknown`, and admission decides what
//! an unknown means; nothing here turns "could not measure" into a number.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::sys::{capture, mb, now};

const TOOL_LIMIT: Duration = Duration::from_secs(3);

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct HostSample {
    pub at: f64,
    /// Changes when the machine restarts: a sample or a process identity from another boot means nothing.
    pub boot: String,
    pub cores: u32,
    pub load1: Option<f64>,
    pub total_mb: Option<u64>,
    pub available_mb: Option<u64>,
    pub swap_used_mb: Option<u64>,
    pub disk_free_mb: Option<u64>,
    /// Total and idle CPU time since some origin, with the name of the counter they come from.
    pub cpu_ticks: Option<CpuTicks>,
    /// Share of the CPU in use between this sample and the one before it.
    pub cpu_busy: Option<f64>,
    /// Memory pressure from 0 to 1, where 1 is critical. Linux: every task stalled on memory for a
    /// tenth of the last ten seconds reads 1, and less in proportion. macOS: 0, 0.5 or 1 for the normal,
    /// warning and critical levels the system reports.
    pub pressure: Option<f64>,
    /// Memory held by tmpfs and shared segments: it cannot be reclaimed until someone deletes it.
    pub shared_mb: Option<u64>,
    /// Kills for memory the kernel has counted, in the memory limit this process lives under or on
    /// the whole machine.
    pub oom_kills: Option<u64>,
    /// When that count was last seen to rise.
    pub oom_seen_at: Option<f64>,
    pub limited_by: String,
    pub unknown: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CpuTicks {
    pub total: u64,
    pub idle: u64,
    pub source: String,
}

impl HostSample {
    /// What a run's record keeps of the machine at one of its moments.
    pub fn reading(&self, other_runs: Option<u32>) -> forjen_contract::run::HostReading {
        forjen_contract::run::HostReading {
            available_mb: self.available_mb,
            swap_used_mb: self.swap_used_mb,
            load1: self.load1,
            cpu_busy: self.cpu_busy,
            pressure: self.pressure,
            shared_mb: self.shared_mb,
            oom_kills: self.oom_kills,
            other_runs,
        }
    }
}

/// Share of CPU used between two readings of the same counter. Nothing when they do not compare.
pub fn cpu_busy(previous: &CpuTicks, current: &CpuTicks) -> Option<f64> {
    if previous.source != current.source || current.total <= previous.total {
        return None;
    }
    let total = (current.total - previous.total) as f64;
    // A container that bursts over its quota shows less idle time than before: it is saturated.
    if current.idle < previous.idle {
        return Some(1.0);
    }
    let idle = (current.idle - previous.idle) as f64;
    (idle <= total).then(|| (total - idle) / total)
}

/// Megabytes free for the current user on the file system that holds `path`.
pub fn disk_free_mb(path: &Path) -> Option<u64> {
    let stat = nix::sys::statvfs::statvfs(path).ok()?;
    Some(mb(stat.blocks_available() as u64 * stat.fragment_size() as u64))
}

/// What changes when the machine restarts, or nothing when it cannot be read.
/// What names this machine across restarts, or nothing where it has no such name (many containers).
pub fn machine_id() -> String {
    if cfg!(target_os = "linux") {
        let read = |file: &str| std::fs::read_to_string(file).ok().map(|id| id.trim().to_string()).filter(|id| !id.is_empty());
        return read("/etc/machine-id").or_else(|| read("/var/lib/dbus/machine-id")).unwrap_or_default();
    }
    macos::machine_id()
}

pub fn boot_id() -> String {
    if cfg!(target_os = "linux") {
        return std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|id| id.trim().to_string()).unwrap_or_default();
    }
    macos::boot_id()
}

/// Measures the machine now. `disk` is the directory whose file system must have room.
pub fn sample(disk: &Path) -> HostSample {
    let mut host = HostSample { at: now(), cores: std::thread::available_parallelism().map_or(1, |n| n.get() as u32), ..HostSample::default() };
    if cfg!(target_os = "linux") {
        linux::fill(&mut host, Path::new("/proc"), Path::new("/sys/fs/cgroup"));
    } else if cfg!(target_os = "macos") {
        macos::fill(&mut host);
    } else {
        host.unknown.push(format!("everything: {} is not a supported platform", std::env::consts::OS));
    }
    host.disk_free_mb = disk_free_mb(disk);
    let missing = [
        ("boot identity", host.boot.is_empty()),
        ("load average", host.load1.is_none()),
        ("total memory", host.total_mb.is_none()),
        ("available memory", host.available_mb.is_none()),
        ("swap in use", host.swap_used_mb.is_none()),
        ("free disk space", host.disk_free_mb.is_none()),
    ];
    host.unknown.extend(missing.iter().filter(|(_, absent)| *absent).map(|(name, _)| (*name).to_string()));
    host
}

pub mod linux {
    //! `/proc` and the cgroup tree. The roots are parameters so the parsing is tested on fixed files.

    use std::path::{Path, PathBuf};

    use super::{CpuTicks, HostSample};
    use crate::sys::mb;

    fn read(path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn number(path: &Path) -> Option<u64> {
        read(path)?.trim().parse().ok()
    }

    /// A `Key: value kB` field of `/proc/meminfo`, in megabytes.
    fn meminfo(text: &str, key: &str) -> Option<u64> {
        let line = text.lines().find(|line| line.strip_prefix(key).is_some_and(|rest| rest.starts_with(':')))?;
        let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kb / 1024)
    }

    /// The directories of the cgroup this process is in, innermost first, for cgroup v2.
    fn own_groups(proc: &Path, cgroup: &Path) -> Vec<PathBuf> {
        let Some(text) = read(&proc.join("self/cgroup")) else {
            return vec![cgroup.to_path_buf()];
        };
        let Some(own) = text.lines().find_map(|line| line.strip_prefix("0::")) else {
            return vec![cgroup.to_path_buf()];
        };
        let mut dir = cgroup.join(own.trim_start_matches('/'));
        let mut out = Vec::new();
        while dir.starts_with(cgroup) {
            out.push(dir.clone());
            if dir == cgroup || !dir.pop() {
                break;
            }
        }
        out
    }

    #[derive(Debug, Default, PartialEq)]
    pub struct Limits {
        pub cores: Option<u32>,
        /// Limit and what is used of it, both in megabytes, of the tightest memory limit above us.
        pub memory: Option<(u64, u64)>,
        /// The directory whose memory limit applies, where memory events are also counted.
        pub memory_dir: Option<PathBuf>,
        pub cpu_dir: Option<PathBuf>,
    }

    fn memory_v2(dir: &Path) -> Option<(u64, u64)> {
        let limit = number(&dir.join("memory.max"))?;
        let current = number(&dir.join("memory.current"))?;
        let stat = read(&dir.join("memory.stat")).unwrap_or_default();
        let cache: u64 = stat.lines().find_map(|line| line.strip_prefix("inactive_file ")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        Some((mb(limit), mb(current.saturating_sub(cache))))
    }

    fn cores_v2(dir: &Path) -> Option<u32> {
        let text = read(&dir.join("cpu.max"))?;
        let mut parts = text.split_whitespace();
        let (quota, period): (u64, u64) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        (period > 0).then(|| (quota / period).max(1) as u32)
    }

    /// The limits of cgroup v1, where each controller has its own tree and "no limit" is a huge number.
    fn limits_v1(cgroup: &Path) -> Limits {
        let memory_dir = cgroup.join("memory");
        let memory = number(&memory_dir.join("memory.limit_in_bytes")).filter(|limit| *limit < (1 << 60)).and_then(|limit| {
            let used = number(&memory_dir.join("memory.usage_in_bytes"))?;
            Some((mb(limit), mb(used)))
        });
        let quota = read(&cgroup.join("cpu/cpu.cfs_quota_us")).and_then(|text| text.trim().parse::<i64>().ok()).filter(|quota| *quota > 0);
        let period = number(&cgroup.join("cpu/cpu.cfs_period_us")).filter(|period| *period > 0);
        let cores = quota.zip(period).map(|(quota, period)| (quota as u64 / period).max(1) as u32);
        Limits { cores, memory_dir: memory.is_some().then_some(memory_dir), memory, cpu_dir: None }
    }

    /// The tightest limits that apply to this process, from its own cgroup up to the root.
    pub fn limits(proc: &Path, cgroup: &Path) -> Limits {
        if !cgroup.join("cgroup.controllers").exists() && cgroup.join("memory").is_dir() {
            return limits_v1(cgroup);
        }
        let mut out = Limits::default();
        for dir in own_groups(proc, cgroup) {
            if let Some((limit, used)) = memory_v2(&dir)
                && out.memory.is_none_or(|(best, _)| limit < best)
            {
                out.memory = Some((limit, used));
                out.memory_dir = Some(dir.clone());
            }
            if let Some(cores) = cores_v2(&dir)
                && out.cores.is_none_or(|best| cores < best)
            {
                out.cores = Some(cores);
                out.cpu_dir = Some(dir.clone());
            }
        }
        out
    }

    /// Times a process of the tightest memory cgroup above us was killed for memory.
    pub fn oom_kills(proc: &Path, cgroup: &Path) -> Option<u64> {
        let dir = limits(proc, cgroup).memory_dir.or_else(|| own_groups(proc, cgroup).into_iter().next())?;
        let text = read(&dir.join("memory.events")).or_else(|| read(&dir.join("memory.oom_control")))?;
        text.lines().find_map(|line| line.strip_prefix("oom_kill ")).and_then(|v| v.trim().parse().ok())
    }

    /// Kills for memory the whole kernel has done since boot.
    pub fn host_oom_kills(proc: &Path) -> Option<u64> {
        read(&proc.join("vmstat"))?.lines().find_map(|line| line.strip_prefix("oom_kill ")).and_then(|v| v.trim().parse().ok())
    }

    fn host_ticks(proc: &Path) -> Option<CpuTicks> {
        let text = read(&proc.join("stat"))?;
        let fields: Vec<u64> = text.lines().next()?.split_whitespace().skip(1).take(8).filter_map(|v| v.parse().ok()).collect();
        (fields.len() == 8).then(|| CpuTicks { total: fields.iter().sum(), idle: fields[3], source: "proc".into() })
    }

    /// CPU time of a capped machine: what its cgroup used, against the time its cores offered.
    fn group_ticks(dir: &Path, cores: u32, at: f64) -> Option<CpuTicks> {
        let text = read(&dir.join("cpu.stat"))?;
        let used: u64 = text.lines().find_map(|line| line.strip_prefix("usage_usec ")).and_then(|v| v.trim().parse().ok())?;
        let total = (at * 1e6) as u64 * u64::from(cores);
        Some(CpuTicks { total, idle: total.saturating_sub(used), source: format!("cgroup/{cores}") })
    }

    /// Percent of the last ten seconds in which every task was stalled on memory that counts as critical.
    const CRITICAL_STALL: f64 = 10.0;

    fn pressure(file: &Path) -> Option<f64> {
        let text = read(file)?;
        let full = text.lines().find(|line| line.starts_with("full "))?;
        let avg10: f64 = full.split_whitespace().find_map(|part| part.strip_prefix("avg10="))?.parse().ok()?;
        Some((avg10 / CRITICAL_STALL).min(1.0))
    }

    pub fn fill(host: &mut HostSample, proc: &Path, cgroup: &Path) {
        host.boot = read(&proc.join("sys/kernel/random/boot_id")).map(|id| id.trim().to_string()).unwrap_or_default();
        host.load1 = read(&proc.join("loadavg")).and_then(|text| text.split_whitespace().next()?.parse().ok());
        if let Some(text) = read(&proc.join("meminfo")) {
            host.total_mb = meminfo(&text, "MemTotal");
            host.available_mb = meminfo(&text, "MemAvailable");
            host.swap_used_mb = meminfo(&text, "SwapTotal").zip(meminfo(&text, "SwapFree")).map(|(total, free)| total.saturating_sub(free));
            host.shared_mb = meminfo(&text, "Shmem");
        }
        // Where a memory limit applies, tasks stall against that limit long before the whole machine
        // notices: the pressure that counts is the worse of the two.
        let limits = limits(proc, cgroup);
        let inside = limits.memory_dir.as_ref().and_then(|dir| pressure(&dir.join("memory.pressure")));
        host.pressure = [pressure(&proc.join("pressure/memory")), inside].into_iter().flatten().reduce(f64::max);
        host.oom_kills = oom_kills(proc, cgroup).or_else(|| host_oom_kills(proc));
        let optional = [("memory pressure", host.pressure.is_none()), ("kills for memory", host.oom_kills.is_none())];
        host.unknown
            .extend(optional.iter().filter(|(_, absent)| *absent).map(|(name, _)| format!("{name} (not reported here: not part of admission)")));
        host.cpu_ticks = host_ticks(proc);
        apply(host, &limits);
    }

    /// A capped machine answers for its own ceiling: its cores, its memory, its own CPU counter.
    fn apply(host: &mut HostSample, limits: &Limits) {
        let mut by = Vec::new();
        if let Some(cores) = limits.cores.filter(|cores| *cores < host.cores) {
            host.cores = cores;
            by.push(format!("{cores} cores"));
            // The host's load and counters are not this machine's: only its own CPU counter decides.
            host.cpu_ticks = limits.cpu_dir.as_deref().and_then(|dir| group_ticks(dir, cores, host.at));
            if host.cpu_ticks.is_some() {
                host.load1 = Some(0.0);
            }
        }
        if let Some((limit, used)) = limits.memory.filter(|(limit, _)| host.total_mb.is_none_or(|total| *limit < total)) {
            host.available_mb = Some(host.available_mb.map_or(limit.saturating_sub(used), |free| free.min(limit.saturating_sub(used))));
            host.total_mb = Some(limit);
            host.swap_used_mb = Some(0);
            by.push(format!("{limit} MiB"));
        }
        if !by.is_empty() {
            host.limited_by = format!("cgroup: {}", by.join(", "));
        }
    }
}

pub mod macos {
    use super::{HostSample, TOOL_LIMIT, capture};

    /// `Pages free: 123.` lines of `vm_stat`, by name.
    fn pages(text: &str, name: &str) -> Option<u64> {
        let line = text.lines().find(|line| line.split(':').next() == Some(name))?;
        line.split(':').nth(1)?.trim().trim_end_matches('.').parse().ok()
    }

    pub fn available_mb(vm_stat: &str) -> Option<u64> {
        let size: u64 = vm_stat.split("page size of ").nth(1)?.split_whitespace().next()?.parse().ok()?;
        let free = pages(vm_stat, "Pages free")? + pages(vm_stat, "Pages inactive")? + pages(vm_stat, "Pages speculative").unwrap_or(0);
        Some(free * size / (1024 * 1024))
    }

    /// The megabytes after `used = ` in `vm.swapusage`.
    pub fn swap_used_mb(usage: &str) -> Option<u64> {
        let used = usage.split("used = ").nth(1)?.split_whitespace().next()?;
        let (number, unit) = used.split_at(used.len().checked_sub(1)?);
        let value: f64 = number.parse().ok()?;
        let scale = match unit {
            "K" => 1.0 / 1024.0,
            "M" => 1.0,
            "G" => 1024.0,
            _ => return None,
        };
        Some((value * scale) as u64)
    }

    fn sysctl(name: &str) -> Option<String> {
        capture("/usr/sbin/sysctl", &["-n", name], TOOL_LIMIT).map(|text| text.trim().to_string())
    }

    pub fn machine_id() -> String {
        sysctl("kern.uuid").unwrap_or_default()
    }

    pub fn boot_id() -> String {
        sysctl("kern.boottime").and_then(|text| Some(text.split("sec = ").nth(1)?.split(',').next()?.trim().to_string())).unwrap_or_default()
    }

    pub fn fill(host: &mut HostSample) {
        host.boot = boot_id();
        host.load1 = sysctl("vm.loadavg").and_then(|text| text.trim_matches(['{', '}', ' ']).split_whitespace().next()?.parse().ok());
        host.total_mb = sysctl("hw.memsize").and_then(|text| text.parse::<u64>().ok()).map(|bytes| bytes / (1024 * 1024));
        host.available_mb = capture("/usr/bin/vm_stat", &[], TOOL_LIMIT).as_deref().and_then(available_mb);
        host.swap_used_mb = sysctl("vm.swapusage").as_deref().and_then(swap_used_mb);
        host.pressure = sysctl("kern.memorystatus_vm_pressure_level").and_then(|level| match level.as_str() {
            "1" => Some(0.0),
            "2" => Some(0.5),
            "4" => Some(1.0),
            _ => None,
        });
        host.unknown.push("CPU use (the load average is used instead)".into());
        host.unknown.push("kills for memory and shared memory (macOS does not count them: not part of admission)".into());
    }
}

#[cfg(test)]
mod tests {
    use super::linux::{Limits, limits, oom_kills};
    use super::*;

    fn write(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn machine(root: &Path) {
        write(root, "proc/sys/kernel/random/boot_id", "boot-1\n");
        write(root, "proc/loadavg", "3.50 2.00 1.00 2/900 12345\n");
        write(
            root,
            "proc/meminfo",
            "MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\nSwapTotal:       2048000 kB\nSwapFree:        1024000 kB\n",
        );
        write(root, "proc/stat", "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 1 1 1\n");
        write(root, "proc/pressure/memory", "some avg10=12.50 avg60=1.00 avg300=0.10 total=1\nfull avg10=2.50 avg60=0.00 avg300=0.00 total=0\n");
    }

    #[test]
    fn an_uncapped_linux_machine_reports_the_host() {
        let dir = tempfile::tempdir().unwrap();
        machine(dir.path());
        write(dir.path(), "cg/cgroup.controllers", "cpu memory\n");
        write(dir.path(), "cg/memory.max", "max\n");
        write(dir.path(), "cg/cpu.max", "max 100000\n");
        let mut host = HostSample { cores: 8, at: 100.0, ..HostSample::default() };
        linux::fill(&mut host, &dir.path().join("proc"), &dir.path().join("cg"));
        assert_eq!((host.boot.as_str(), host.load1, host.total_mb, host.available_mb), ("boot-1", Some(3.5), Some(16000), Some(8000)));
        assert_eq!((host.swap_used_mb, host.pressure, host.cores), (Some(1000), Some(0.25), 8), "a quarter of the way to critical");
        assert_eq!(host.cpu_ticks, Some(CpuTicks { total: 1000, idle: 800, source: "proc".into() }));
        assert_eq!(host.limited_by, "");
    }

    #[test]
    fn pressure_is_the_worse_of_the_machine_and_the_memory_limit_this_process_lives_under() {
        let dir = tempfile::tempdir().unwrap();
        machine(dir.path());
        write(dir.path(), "proc/self/cgroup", "0::/ci/job\n");
        write(dir.path(), "cg/cgroup.controllers", "cpu memory\n");
        write(dir.path(), "cg/ci/memory.max", "7516192768\n");
        write(dir.path(), "cg/ci/memory.current", "3221225472\n");
        let (proc, cg) = (dir.path().join("proc"), dir.path().join("cg"));
        let pressure = || {
            let mut host = HostSample { cores: 8, at: 100.0, ..HostSample::default() };
            linux::fill(&mut host, &proc, &cg);
            host.pressure
        };
        assert_eq!(pressure(), Some(0.25), "no figure for the limit: the machine's");
        // Tasks inside the limit stall while the machine as a whole has memory to spare.
        write(dir.path(), "cg/ci/memory.pressure", "some avg10=80.00 avg60=0 avg300=0 total=1\nfull avg10=30.00 avg60=0 avg300=0 total=1\n");
        assert_eq!(pressure(), Some(1.0));
        write(dir.path(), "cg/ci/memory.pressure", "some avg10=0.00 avg60=0 avg300=0 total=1\nfull avg10=0.00 avg60=0 avg300=0 total=1\n");
        assert_eq!(pressure(), Some(0.25), "calm inside does not hide the machine's own");
    }

    #[test]
    fn a_capped_machine_reports_its_own_ceiling() {
        let dir = tempfile::tempdir().unwrap();
        machine(dir.path());
        write(dir.path(), "proc/self/cgroup", "0::/ci/job\n");
        write(dir.path(), "cg/cgroup.controllers", "cpu memory\n");
        write(dir.path(), "cg/ci/memory.max", "7516192768\n");
        write(dir.path(), "cg/ci/memory.current", "3221225472\n");
        write(dir.path(), "cg/ci/memory.stat", "anon 1\ninactive_file 1073741824\n");
        write(dir.path(), "cg/ci/memory.events", "low 0\noom 2\noom_kill 3\n");
        write(dir.path(), "cg/ci/job/cpu.max", "600000 100000\n");
        write(dir.path(), "cg/ci/job/cpu.stat", "usage_usec 400000000\n");
        write(dir.path(), "cg/ci/job/memory.max", "max\n");
        let (proc, cg) = (dir.path().join("proc"), dir.path().join("cg"));
        let found = limits(&proc, &cg);
        assert_eq!((found.cores, found.memory), (Some(6), Some((7168, 2048))));
        assert_eq!(oom_kills(&proc, &cg), Some(3), "kills are counted where the memory limit is");
        let mut host = HostSample { cores: 16, at: 100.0, ..HostSample::default() };
        linux::fill(&mut host, &proc, &cg);
        assert_eq!((host.cores, host.total_mb, host.available_mb, host.swap_used_mb), (6, Some(7168), Some(5120), Some(0)));
        assert_eq!(host.load1, Some(0.0), "the host's load is not this machine's");
        assert_eq!(host.cpu_ticks, Some(CpuTicks { total: 600_000_000, idle: 200_000_000, source: "cgroup/6".into() }));
        assert_eq!(host.limited_by, "cgroup: 6 cores, 7168 MiB");
    }

    #[test]
    fn cgroup_v1_limits_are_read_and_no_limit_is_not_a_limit() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "cg/memory/memory.limit_in_bytes", "2147483648\n");
        write(dir.path(), "cg/memory/memory.usage_in_bytes", "1073741824\n");
        write(dir.path(), "cg/cpu/cpu.cfs_quota_us", "200000\n");
        write(dir.path(), "cg/cpu/cpu.cfs_period_us", "100000\n");
        let found = limits(&dir.path().join("proc"), &dir.path().join("cg"));
        assert_eq!((found.cores, found.memory), (Some(2), Some((2048, 1024))));
        write(dir.path(), "cg/memory/memory.limit_in_bytes", "9223372036854771712\n");
        write(dir.path(), "cg/cpu/cpu.cfs_quota_us", "-1\n");
        assert_eq!(limits(&dir.path().join("proc"), &dir.path().join("cg")), Limits::default());
    }

    #[test]
    fn cpu_use_compares_only_readings_of_one_counter() {
        let ticks = |total, idle, source: &str| CpuTicks { total, idle, source: source.into() };
        assert_eq!(cpu_busy(&ticks(1000, 800, "proc"), &ticks(2000, 1300, "proc")), Some(0.5));
        assert_eq!(cpu_busy(&ticks(1000, 800, "proc"), &ticks(2000, 1300, "cgroup/6")), None);
        assert_eq!(cpu_busy(&ticks(2000, 800, "proc"), &ticks(1000, 900, "proc")), None, "a counter that restarted");
        assert_eq!(cpu_busy(&ticks(1000, 800, "cgroup/6"), &ticks(2000, 700, "cgroup/6")), Some(1.0), "a burst over the quota");
    }

    #[test]
    fn macos_tools_are_parsed() {
        let vm = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                               65536.\nPages active:                            100000.\nPages inactive:                           32768.\nPages speculative:                        32768.\n";
        assert_eq!(macos::available_mb(vm), Some(2048));
        assert_eq!(macos::swap_used_mb("total = 3072.00M  used = 1536.50M  free = 1535.50M  (encrypted)"), Some(1536));
        assert_eq!(macos::swap_used_mb("total = 2.00G  used = 1.50G  free = 0.50G"), Some(1536));
        assert_eq!(macos::swap_used_mb("nonsense"), None);
    }

    #[test]
    fn this_machine_can_be_measured() {
        let host = sample(Path::new("."));
        assert!(host.cores >= 1 && host.at > 0.0);
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            assert!(host.total_mb.is_some_and(|mb| mb > 0), "{host:?}");
            assert!(host.available_mb.is_some() && host.disk_free_mb.is_some() && !host.boot.is_empty(), "{host:?}");
        }
    }
}
