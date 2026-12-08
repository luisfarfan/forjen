//! Processes: who is alive, who they are, what they use, and stopping the ones this engine started.
//!
//! A process is identified by its number *and* the moment it started. A number alone is reused by the
//! system; with the start moment, "is that still my process?" has an answer, and nothing here signals a
//! process without asking it first.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;

use crate::sys::capture;

#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: i32,
    pub parent: i32,
    pub group: i32,
    /// When it started, as the system tells it: the other half of its identity.
    pub start: String,
    /// `Z` is a process that ended and was not collected yet.
    pub state: char,
    pub rss_kb: u64,
    pub cpu_seconds: f64,
}

/// True when a process (positive) exists. One we may not signal still exists.
pub fn alive(pid: i32) -> bool {
    pid > 0 && !matches!(kill(Pid::from_raw(pid), None), Err(nix::errno::Errno::ESRCH))
}

pub fn group_alive(group: i32) -> bool {
    group > 1 && !matches!(killpg(Pid::from_raw(group), None), Err(nix::errno::Errno::ESRCH))
}

/// Signals a whole process group. Only ever called with groups this engine created and verified.
pub fn signal_group(group: i32, signal: Signal) -> bool {
    group > 1 && killpg(Pid::from_raw(group), signal).is_ok()
}

pub fn signal_process(pid: i32, signal: Signal) -> bool {
    pid > 1 && kill(Pid::from_raw(pid), signal).is_ok()
}

/// Every process of the machine this user can see. Nothing when the platform cannot list them.
pub fn table() -> Option<Vec<Proc>> {
    if cfg!(target_os = "linux") { linux::table(Path::new("/proc")) } else { bsd::table() }
}

/// The supervisor of a run, of whichever FORJEN queue, as the process table shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Supervisor {
    pub pid: i32,
    pub user: String,
    /// The name of its queue ([`crate::authority::queue_id`]). Empty for a FORJEN that did not say.
    pub queue: String,
    pub isolated: bool,
}

/// Reads a supervisor out of a command line: `forjen __supervise --queue NAME [--isolated]`.
pub fn supervisor_of(pid: i32, user: &str, args: &[&str]) -> Option<Supervisor> {
    let at = args.iter().skip(1).position(|arg| *arg == "__supervise")? + 1;
    let rest = &args[at + 1..];
    let queue = rest.iter().position(|arg| *arg == "--queue").and_then(|flag| rest.get(flag + 1)).map_or(String::new(), |name| (*name).to_string());
    Some(Supervisor { pid, user: user.to_string(), queue, isolated: rest.contains(&"--isolated") })
}

/// Every supervisor on the machine, whoever started it.
pub fn supervisors() -> Vec<Supervisor> {
    if cfg!(target_os = "linux") { linux::supervisors(Path::new("/proc")) } else { bsd::supervisors() }
}

/// Supervisors of other queues whose command is running. One that is still waiting holds nothing, and
/// two queues that waited for each other's waiting would never move. A queue apart is not counted:
/// it said it would not be.
pub fn foreign_running(all: Vec<Supervisor>, table: &[Proc], mine: &str) -> Vec<Supervisor> {
    let started = |supervisor: &Supervisor| table.iter().any(|p| p.parent == supervisor.pid && p.state != 'Z');
    all.into_iter().filter(|supervisor| !supervisor.isolated && supervisor.queue != mine && started(supervisor)).collect()
}

/// The processes above `pid`, nearest first.
pub fn ancestors(procs: &[Proc], pid: i32) -> Vec<&Proc> {
    let mut chain: Vec<&Proc> = Vec::new();
    let mut at = pid;
    while let Some(parent) = procs.iter().find(|p| p.pid == at).and_then(|me| procs.iter().find(|p| p.pid == me.parent)) {
        if parent.pid == at || chain.len() >= 64 {
            break;
        }
        at = parent.pid;
        chain.push(parent);
    }
    chain
}

/// The start moment of one process, or nothing if it is gone or cannot be read.
pub fn identity(pid: i32) -> Option<String> {
    if cfg!(target_os = "linux") {
        return linux::stat(Path::new("/proc"), pid).map(|p| p.start);
    }
    let text = capture("/bin/ps", &["-p", &pid.to_string(), "-o", "lstart="], Duration::from_secs(2))?;
    let start = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!start.is_empty()).then_some(start)
}

/// "Is the process I recorded still running?" It ended only with proof: a different identity, no
/// process, or a process that already ended and waits to be collected. A failed reading counts as running.
pub fn still_running(pid: i32, recorded: &str) -> bool {
    if recorded.is_empty() || !alive(pid) {
        return false;
    }
    let Some(procs) = table() else {
        return true;
    };
    match procs.iter().find(|p| p.pid == pid) {
        Some(found) => found.start == recorded && found.state != 'Z',
        None => false,
    }
}

/// The processes of a run: its group, everything those started, and every process seen in it before
/// that is still the same process (one that left the group to hide is still counted).
///
/// `adopter` is the supervisor when the system hands it the orphans of its descendants (Linux): what
/// it adopted is a member whatever group or session it moved to.
pub fn members(procs: &[Proc], group: i32, adopter: Option<i32>, known: &mut BTreeMap<i32, String>) -> Vec<Proc> {
    let mut inside: BTreeSet<i32> = procs.iter().filter(|p| p.group == group || adopter == Some(p.parent)).map(|p| p.pid).collect();
    inside.extend(procs.iter().filter(|p| known.get(&p.pid) == Some(&p.start)).map(|p| p.pid));
    loop {
        let children: Vec<i32> = procs.iter().filter(|p| inside.contains(&p.parent) && !inside.contains(&p.pid)).map(|p| p.pid).collect();
        if children.is_empty() {
            break;
        }
        inside.extend(children);
    }
    let found: Vec<Proc> = procs.iter().filter(|p| inside.contains(&p.pid)).cloned().collect();
    *known = found.iter().map(|p| (p.pid, p.start.clone())).collect();
    found
}

/// What a set of processes uses right now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Use {
    pub rss_mb: u64,
    pub cpu_seconds: f64,
    pub processes: u32,
}

pub fn usage(members: &[Proc]) -> Use {
    let live: Vec<&Proc> = members.iter().filter(|p| p.state != 'Z').collect();
    Use {
        rss_mb: live.iter().map(|p| p.rss_kb).sum::<u64>() / 1024,
        cpu_seconds: members.iter().map(|p| p.cpu_seconds).sum(),
        processes: live.len() as u32,
    }
}

pub mod linux {
    use std::path::Path;

    use super::Proc;

    fn clock_ticks() -> f64 {
        nix::unistd::sysconf(nix::unistd::SysconfVar::CLK_TCK).ok().flatten().filter(|n| *n > 0).unwrap_or(100) as f64
    }

    /// Anonymous memory of a process: file pages are shared and already count as available.
    fn anonymous_kb(proc: &Path, pid: i32) -> Option<u64> {
        let text = std::fs::read_to_string(proc.join(pid.to_string()).join("status")).ok()?;
        text.lines().find_map(|line| line.strip_prefix("RssAnon:"))?.split_whitespace().next()?.parse().ok()
    }

    /// Parses `/proc/<pid>/stat`. The command name may hold spaces and parentheses, so the fields are
    /// counted from the last `)`.
    pub fn parse(pid: i32, text: &str, ticks: f64, rss_kb: Option<u64>) -> Option<Proc> {
        let rest = text.rsplit_once(')')?.1;
        let fields: Vec<&str> = rest.split_whitespace().collect();
        let number = |index: usize| fields.get(index)?.parse::<u64>().ok();
        // Its own user and system time. What its children used is theirs, and is counted with them.
        let cpu = (11..13).map(|index| number(index).unwrap_or(0)).sum::<u64>() as f64 / ticks;
        Some(Proc {
            pid,
            parent: fields.get(1)?.parse().ok()?,
            group: fields.get(2)?.parse().ok()?,
            start: fields.get(19)?.to_string(),
            state: fields.first()?.chars().next()?,
            rss_kb: rss_kb.or_else(|| number(21).map(|pages| pages * 4)).unwrap_or(0),
            cpu_seconds: cpu,
        })
    }

    pub fn stat(proc: &Path, pid: i32) -> Option<Proc> {
        let text = std::fs::read_to_string(proc.join(pid.to_string()).join("stat")).ok()?;
        parse(pid, &text, clock_ticks(), anonymous_kb(proc, pid))
    }

    pub fn table(proc: &Path) -> Option<Vec<Proc>> {
        let entries = std::fs::read_dir(proc).ok()?;
        let pids = entries.flatten().filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok());
        Some(pids.filter_map(|pid| stat(proc, pid)).collect())
    }

    pub fn supervisors(proc: &Path) -> Vec<super::Supervisor> {
        use std::os::unix::fs::MetadataExt;
        let Ok(entries) = std::fs::read_dir(proc) else {
            return Vec::new();
        };
        let seen = entries.flatten().filter_map(|entry| {
            let pid: i32 = entry.file_name().to_str()?.parse().ok()?;
            let line = std::fs::read(entry.path().join("cmdline")).ok()?;
            let text = String::from_utf8_lossy(&line);
            let args: Vec<&str> = text.split('\0').collect();
            let user = entry.metadata().map(|meta| format!("uid {}", meta.uid())).unwrap_or_default();
            super::supervisor_of(pid, &user, &args)
        });
        seen.collect()
    }
}

pub mod bsd {
    use std::time::Duration;

    use super::Proc;
    use crate::sys::capture;

    /// `[[dd-]hh:]mm:ss[.cc]`, the way `ps` prints CPU time.
    pub fn clock_seconds(text: &str) -> Option<f64> {
        let (days, rest) = match text.split_once('-') {
            Some((days, rest)) => (days.parse::<f64>().ok()?, rest),
            None => (0.0, text),
        };
        let mut total = 0.0;
        for part in rest.split(':') {
            total = total * 60.0 + part.parse::<f64>().ok()?;
        }
        Some(days * 86_400.0 + total)
    }

    /// One line of `ps -o pid=,ppid=,pgid=,stat=,rss=,time=,lstart=`.
    pub fn parse(line: &str) -> Option<Proc> {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 11 {
            return None;
        }
        Some(Proc {
            pid: fields[0].parse().ok()?,
            parent: fields[1].parse().ok()?,
            group: fields[2].parse().ok()?,
            state: fields[3].chars().next()?,
            rss_kb: fields[4].parse().ok()?,
            cpu_seconds: clock_seconds(fields[5])?,
            start: fields[6..11].join(" "),
        })
    }

    pub fn table() -> Option<Vec<Proc>> {
        let text = capture("/bin/ps", &["-A", "-o", "pid=,ppid=,pgid=,stat=,rss=,time=,lstart="], Duration::from_secs(5))?;
        Some(text.lines().filter_map(parse).collect())
    }

    pub fn supervisors() -> Vec<super::Supervisor> {
        let Some(text) = capture("/bin/ps", &["-A", "-o", "pid=,user=,args="], Duration::from_secs(5)) else {
            return Vec::new();
        };
        let seen = text.lines().filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            super::supervisor_of(fields.first()?.parse().ok()?, fields.get(1)?, fields.get(2..)?)
        });
        seen.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: i32, parent: i32, group: i32, start: &str) -> Proc {
        Proc { pid, parent, group, start: start.into(), state: 'S', rss_kb: 1024, cpu_seconds: 1.0 }
    }

    #[test]
    fn a_linux_stat_line_is_read_past_a_hostile_name() {
        let line = "4242 (a b) c) S 1 4200 4200 0 -1 4194304 100 0 0 0 150 50 20 30 20 0 1 0 987654 1000000 256 18446744073709551615 0 0";
        let p = linux::parse(4242, line, 100.0, Some(2048)).unwrap();
        assert_eq!((p.parent, p.group, p.start.as_str(), p.state, p.rss_kb), (1, 4200, "987654", 'S', 2048));
        assert_eq!(p.cpu_seconds, 2.0, "its own user and system time");
        assert_eq!(linux::parse(1, "garbage", 100.0, None), None);
    }

    #[test]
    fn a_ps_line_is_read() {
        let p = bsd::parse("  812   1   812 Ss    20480   1:02.50 Mon Dec  7 10:11:12 2026").unwrap();
        assert_eq!((p.pid, p.parent, p.group, p.state, p.rss_kb, p.cpu_seconds), (812, 1, 812, 'S', 20480, 62.5));
        assert_eq!(p.start, "Mon Dec 7 10:11:12 2026");
        assert_eq!(bsd::clock_seconds("1-02:03:04"), Some(93_784.0));
        assert_eq!(bsd::clock_seconds("0:00.41"), Some(0.41));
        assert_eq!(bsd::parse("short line"), None);
    }

    #[test]
    fn a_process_that_leaves_the_group_is_still_a_member() {
        let mut known = BTreeMap::new();
        let before = vec![proc(10, 1, 10, "a"), proc(11, 10, 10, "b"), proc(12, 11, 10, "c"), proc(99, 1, 99, "x")];
        let pids = |found: Vec<Proc>| found.iter().map(|p| p.pid).collect::<Vec<_>>();
        assert_eq!(pids(members(&before, 10, None, &mut known)), [10, 11, 12]);
        // 12 starts its own session and its parent exits: it now belongs to init and to another group.
        let after = vec![proc(10, 1, 10, "a"), proc(12, 1, 12, "c"), proc(13, 12, 12, "d"), proc(99, 1, 99, "x")];
        assert_eq!(pids(members(&after, 10, None, &mut known)), [10, 12, 13]);
        // The number 12 is reused by a stranger: a different start moment, not a member.
        let reused = vec![proc(10, 1, 10, "a"), proc(12, 1, 12, "other"), proc(13, 1, 12, "d")];
        assert_eq!(pids(members(&reused, 10, None, &mut known)), [10, 13]);
    }

    #[test]
    fn what_the_supervisor_adopted_is_a_member_wherever_it_went() {
        // 31 was started by a process of the run that already ended: the system gave it to the
        // supervisor (7), and it sits in a session of its own.
        let procs = vec![proc(7, 1, 7, "s"), proc(10, 7, 10, "a"), proc(31, 7, 31, "d"), proc(32, 31, 31, "e"), proc(99, 1, 99, "x")];
        let pids = |found: Vec<Proc>| found.iter().map(|p| p.pid).collect::<Vec<_>>();
        assert_eq!(pids(members(&procs, 10, Some(7), &mut BTreeMap::new())), [10, 31, 32]);
        assert_eq!(pids(members(&procs, 10, None, &mut BTreeMap::new())), [10]);
    }

    #[test]
    fn usage_adds_live_processes() {
        let mut ended = proc(3, 1, 1, "z");
        ended.state = 'Z';
        let used = usage(&[proc(1, 0, 1, "a"), proc(2, 1, 1, "b"), ended]);
        assert_eq!((used.rss_mb, used.processes, used.cpu_seconds), (2, 2, 3.0));
    }

    #[test]
    fn this_process_is_found_and_identified() {
        let me = std::process::id() as i32;
        assert!(alive(me) && !alive(0) && !alive(-5));
        let found = table().unwrap().into_iter().find(|p| p.pid == me).expect("this process is in the table");
        assert_eq!(identity(me).as_deref(), Some(found.start.as_str()));
        assert!(still_running(me, &found.start));
        assert!(!still_running(me, "another moment"), "a reused number is not the recorded process");
        assert!(!still_running(me, ""), "no recorded identity proves nothing");
    }

    #[test]
    fn a_supervisor_is_read_from_its_command_line_whatever_the_binary_is_called() {
        let seen = supervisor_of(7, "ana", &["/opt/forjen/0.2.0/forjen", "__supervise", "--queue", "0123456789abcdef"]).unwrap();
        assert_eq!(seen, Supervisor { pid: 7, user: "ana".into(), queue: "0123456789abcdef".into(), isolated: false });
        assert!(supervisor_of(8, "ana", &["forjen", "__supervise", "--queue", "aa", "--isolated"]).unwrap().isolated);
        // A path with spaces, as `ps` prints it; and a FORJEN from before queues had names.
        assert_eq!(supervisor_of(9, "ana", &["/Users/ana/my", "tools/forjen", "__supervise", "--queue", "bb"]).unwrap().queue, "bb");
        assert_eq!(supervisor_of(10, "ana", &["forjen", "__supervise"]).unwrap().queue, "");
        for other in [&["forjen", "run", "--", "make"][..], &["__supervise"], &["sh", "-c", "sleep 1"], &[]] {
            assert_eq!(supervisor_of(11, "ana", other), None, "{other:?}");
        }
    }

    #[test]
    fn only_the_running_work_of_another_queue_counts_as_foreign() {
        let supervisor = |pid: i32, queue: &str, isolated: bool| Supervisor { pid, user: "ana".into(), queue: queue.into(), isolated };
        let child = |pid: i32, parent: i32, state: char| Proc { pid, parent, group: pid, start: "t".into(), state, rss_kb: 0, cpu_seconds: 0.0 };
        let all = vec![
            supervisor(10, "mine", false),
            supervisor(20, "theirs", false),
            supervisor(30, "theirs", false),
            supervisor(40, "apart", true),
            supervisor(50, "", false),
        ];
        // 10 is of this queue; 20 runs its command; 30 only waits; 40 asked to be apart; 50 did not say, and runs.
        let table = [child(11, 10, 'S'), child(21, 20, 'R'), child(41, 40, 'S'), child(51, 50, 'S'), child(31, 30, 'Z')];
        let foreign: Vec<i32> = foreign_running(all.clone(), &table, "mine").into_iter().map(|seen| seen.pid).collect();
        assert_eq!(foreign, [20, 50]);
        assert!(foreign_running(all, &[], "mine").is_empty(), "nobody started anything");
    }
}
