//! What a run ended as, and why, as far as the evidence goes.
//!
//! The rule of this module is that a diagnosis is never invented. A process killed by signal 9 was
//! killed by signal 9; it was killed *for memory* only when the kernel says so about one of its
//! processes. Without that, the class is "killed, cause unknown" and the reason lists what is known.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use forjen_contract::run::{FailureClass, RunState, RunView, exit};

use crate::host::linux;
use crate::payload::Exit;
use crate::sys::capture;

const SIGKILL: i32 = 9;
/// Signals a program raises against itself when it breaks: illegal instruction, abort, bus error,
/// arithmetic error, invalid memory access.
const CRASHES: &[i32] = &[4, 6, 7, 8, 10, 11];

/// Why the supervisor itself stopped a run.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    Cancel(String),
    Timeout(f64),
    Stalled(f64),
    /// Stopped to relieve critical memory pressure that had lasted this long.
    Pressure(f64),
}

/// What the kernel knows about kills for memory, read around one run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KernelEvidence {
    /// Kills for memory inside the memory limit this process lives under, during the run.
    pub group_kills: Option<u64>,
    /// Kills for memory on the whole machine, during the run.
    pub host_kills: Option<u64>,
    /// `Some(pid)`: the kernel log names that process of the run. `None`: it names none of them, or
    /// it could not be read (then `log_read` is false).
    pub named: Option<i32>,
    pub log_read: bool,
}

/// Reads the counters before a run and compares them after it.
pub struct OomWatch {
    group: Option<u64>,
    host: Option<u64>,
    /// Seconds since boot when the run started: older kernel lines are not about it.
    since: Option<f64>,
}

fn uptime() -> Option<f64> {
    std::fs::read_to_string("/proc/uptime").ok()?.split_whitespace().next()?.parse().ok()
}

/// The process a kernel line reports as killed for memory, when the line is one of those.
pub fn killed_pid(line: &str) -> Option<(f64, i32)> {
    let stamp: f64 = line.strip_prefix('[')?.split_once(']')?.0.trim().parse().ok()?;
    let rest = line.split_once(']')?.1;
    let after = if let Some((_, tail)) = rest.split_once("Killed process ") {
        tail
    } else if rest.contains("oom-kill:") || rest.contains("oom_reaper:") {
        rest.split_once("pid=").or_else(|| rest.split_once("reaped process "))?.1
    } else {
        return None;
    };
    let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
    Some((stamp, digits.parse().ok()?))
}

/// The kernel's own log, when this user may read it.
fn kernel_log() -> Option<String> {
    capture("dmesg", &[], Duration::from_secs(3))
        .or_else(|| capture("journalctl", &["-k", "-b", "--no-pager", "-o", "short-monotonic"], Duration::from_secs(5)))
}

impl OomWatch {
    pub fn start() -> OomWatch {
        if !cfg!(target_os = "linux") {
            return OomWatch { group: None, host: None, since: None };
        }
        let (proc, cgroup) = (Path::new("/proc"), Path::new("/sys/fs/cgroup"));
        OomWatch { group: linux::oom_kills(proc, cgroup), host: linux::host_oom_kills(proc), since: uptime() }
    }

    /// What changed since the start. The kernel log is read only when `look` says there is a reason to.
    pub fn evidence(&self, pids: &BTreeSet<i32>, look: bool) -> KernelEvidence {
        if !cfg!(target_os = "linux") {
            return KernelEvidence::default();
        }
        let (proc, cgroup) = (Path::new("/proc"), Path::new("/sys/fs/cgroup"));
        let grown = |before: Option<u64>, now: Option<u64>| Some(now?.saturating_sub(before?));
        let mut evidence = KernelEvidence {
            group_kills: grown(self.group, linux::oom_kills(proc, cgroup)),
            host_kills: grown(self.host, linux::host_oom_kills(proc)),
            ..KernelEvidence::default()
        };
        let counted = evidence.group_kills.unwrap_or(0) + evidence.host_kills.unwrap_or(0) > 0;
        let unknown = evidence.group_kills.is_none() && evidence.host_kills.is_none();
        if let (true, Some(since), Some(log)) = (look || counted || unknown, self.since, kernel_log()) {
            evidence.log_read = true;
            evidence.named = log.lines().filter_map(killed_pid).find(|(stamp, pid)| *stamp >= since - 1.0 && pids.contains(pid)).map(|(_, pid)| pid);
        }
        evidence
    }
}

/// Everything known about how a run ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub exit: Exit,
    pub stop: Option<Stop>,
    /// The command is a test runner: a plain failure is a failing test, not a defect of the build.
    pub test: bool,
    pub kernel: KernelEvidence,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub state: RunState,
    pub class: Option<FailureClass>,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub reason: String,
}

fn signal_name(signal: i32) -> String {
    nix::sys::signal::Signal::try_from(signal).map_or_else(|_| format!("signal {signal}"), |named| named.as_str().to_string())
}

/// What the kernel's counters and log say, in words, for a kill nobody here sent.
fn kernel_words(kernel: &KernelEvidence) -> String {
    if !cfg!(target_os = "linux") {
        return "this platform gives no evidence of who killed a process".into();
    }
    let counted = match (kernel.group_kills, kernel.host_kills) {
        (Some(group), _) if group > 0 => format!("the memory limit this run lives under counted {group} kill(s) for memory during the run"),
        (_, Some(host)) if host > 0 => format!("the machine counted {host} kill(s) for memory during the run"),
        (None, None) => "the kernel's counters of kills for memory could not be read".into(),
        _ => "the kernel counted no kill for memory during the run".into(),
    };
    let log = if kernel.log_read { "its log names no process of this run" } else { "its log could not be read to tell which process" };
    format!("{counted}; {log}")
}

/// A death by a signal this engine did not send.
fn by_signal(signal: i32, reported_by_shell: bool, kernel: &KernelEvidence) -> (RunState, FailureClass, String) {
    let how = if reported_by_shell { "its shell reported that the command was ended by" } else { "ended by" };
    let name = signal_name(signal);
    if CRASHES.contains(&signal) {
        return (RunState::Failed, FailureClass::Code, format!("{how} {name}: the program crashed"));
    }
    if signal == SIGKILL
        && let Some(pid) = kernel.named
    {
        return (
            RunState::Interrupted,
            FailureClass::OomConfirmed,
            format!("{how} {name}: the kernel log reports killing process {pid} of this run for memory"),
        );
    }
    let known = if signal == SIGKILL { kernel_words(kernel) } else { "nothing here records who sent it".into() };
    (RunState::Interrupted, FailureClass::KilledUnknown, format!("{how} {name}, which this engine did not send; {known}"))
}

fn stopped(stop: &Stop) -> Verdict {
    let (state, class, code, reason) = match stop {
        Stop::Cancel(why) => (RunState::Cancelled, FailureClass::Cancellation, exit::CANCELLED, why.clone()),
        Stop::Timeout(limit) => (RunState::Interrupted, FailureClass::Timeout, exit::TIMEOUT, format!("stopped after its time limit of {limit:.0}s")),
        Stop::Stalled(limit) => {
            (RunState::Interrupted, FailureClass::Stalled, exit::TIMEOUT, format!("stopped after {limit:.0}s without using the CPU"))
        }
        // The machine could not hold it, as when it finds no room: the same code, and the same retry.
        Stop::Pressure(lasted) => (
            RunState::Interrupted,
            FailureClass::Infrastructure,
            exit::EXPIRED,
            format!("stopped after {lasted:.0}s of critical memory pressure: it was the last run to start, and the machine could not hold them all"),
        ),
    };
    Verdict { state, class: Some(class), exit_code: Some(code), signal: None, reason }
}

pub fn classify(facts: &Facts) -> Verdict {
    if let Some(stop) = &facts.stop {
        return stopped(stop);
    }
    let kernel = &facts.kernel;
    if let Some(signal) = facts.exit.signal {
        let (state, class, reason) = by_signal(signal, false, kernel);
        return Verdict { state, class: Some(class), exit_code: Some(128 + signal), signal: Some(signal), reason };
    }
    let code = facts.exit.code.unwrap_or(-1);
    let (state, class, reason) = match code {
        0 => return Verdict { state: RunState::Passed, class: None, exit_code: Some(0), signal: None, reason: String::new() },
        126 | 127 => (
            RunState::Failed,
            FailureClass::Infrastructure,
            format!("the command could not start (exit {code}): the environment is missing it or may not execute it"),
        ),
        // A shell that waits for a command ended by a signal exits with 128 plus that signal.
        129..=159 => by_signal(code - 128, true, kernel),
        _ => match kernel.named {
            Some(pid) => (
                RunState::Failed,
                FailureClass::OomConfirmed,
                format!("exit {code}; the kernel log reports killing process {pid} of this run for memory"),
            ),
            None if facts.test => (RunState::Failed, FailureClass::Test, String::new()),
            None => (RunState::Failed, FailureClass::Code, String::new()),
        },
    };
    Verdict { state, class: Some(class), exit_code: Some(code), signal: None, reason }
}

/// The exit code `forjen run` returns for a run that ended this way.
pub fn exit_code(view: &RunView) -> i32 {
    match view.state {
        RunState::Passed | RunState::Reused => 0,
        RunState::Failed | RunState::Interrupted => view.exit_code.filter(|code| *code != 0).unwrap_or(1),
        RunState::Cancelled | RunState::Withdrawn => exit::CANCELLED,
        RunState::Expired => exit::EXPIRED,
        RunState::NotStarted => exit::NOT_STARTED,
        _ => exit::REJECTED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(code: Option<i32>, signal: Option<i32>) -> Facts {
        Facts { exit: Exit { code, signal }, stop: None, test: false, kernel: KernelEvidence::default() }
    }

    fn class(facts: &Facts) -> (RunState, Option<FailureClass>, Option<i32>) {
        let verdict = classify(facts);
        (verdict.state, verdict.class, verdict.exit_code)
    }

    #[test]
    fn a_plain_exit_is_judged_by_what_the_command_is() {
        assert_eq!(class(&facts(Some(0), None)), (RunState::Passed, None, Some(0)));
        assert_eq!(class(&facts(Some(2), None)), (RunState::Failed, Some(FailureClass::Code), Some(2)));
        assert_eq!(class(&Facts { test: true, ..facts(Some(1), None) }), (RunState::Failed, Some(FailureClass::Test), Some(1)));
        assert_eq!(class(&facts(Some(127), None)), (RunState::Failed, Some(FailureClass::Infrastructure), Some(127)));
    }

    #[test]
    fn what_the_supervisor_stopped_is_named_for_why_it_stopped_it() {
        let stop = |stop| class(&Facts { stop: Some(stop), ..facts(None, Some(SIGKILL)) });
        assert_eq!(stop(Stop::Cancel("x".into())), (RunState::Cancelled, Some(FailureClass::Cancellation), Some(143)));
        assert_eq!(stop(Stop::Timeout(5.0)), (RunState::Interrupted, Some(FailureClass::Timeout), Some(124)));
        assert_eq!(stop(Stop::Stalled(60.0)), (RunState::Interrupted, Some(FailureClass::Stalled), Some(124)));
        assert_eq!(stop(Stop::Pressure(25.0)), (RunState::Interrupted, Some(FailureClass::Infrastructure), Some(75)));
    }

    #[test]
    fn a_kill_is_for_memory_only_when_the_kernel_names_a_process_of_the_run() {
        let killed = facts(None, Some(SIGKILL));
        let plain = classify(&killed);
        assert_eq!((plain.state, plain.class, plain.exit_code), (RunState::Interrupted, Some(FailureClass::KilledUnknown), Some(137)));
        let counted = Facts { kernel: KernelEvidence { group_kills: Some(1), host_kills: Some(1), named: None, log_read: false }, ..killed.clone() };
        let verdict = classify(&counted);
        assert_eq!(verdict.class, Some(FailureClass::KilledUnknown), "a counter that rose does not say whose process it was");
        if cfg!(target_os = "linux") {
            assert!(verdict.reason.contains("counted 1 kill(s) for memory") && verdict.reason.contains("could not be read"), "{}", verdict.reason);
        }
        let named = Facts { kernel: KernelEvidence { group_kills: Some(1), host_kills: Some(1), named: Some(4242), log_read: true }, ..killed };
        let verdict = classify(&named);
        assert_eq!(verdict.class, Some(FailureClass::OomConfirmed));
        assert!(verdict.reason.contains("process 4242"));
    }

    #[test]
    fn exit_137_is_a_kill_reported_by_a_shell_and_not_by_itself_a_memory_kill() {
        let verdict = classify(&facts(Some(137), None));
        assert_eq!(
            (verdict.state, verdict.class, verdict.exit_code, verdict.signal),
            (RunState::Interrupted, Some(FailureClass::KilledUnknown), Some(137), None)
        );
        assert!(verdict.reason.starts_with("its shell reported"), "{}", verdict.reason);
        assert_eq!(class(&facts(Some(139), None)).1, Some(FailureClass::Code), "a crash is the program's");
        assert_eq!(class(&facts(None, Some(15))).1, Some(FailureClass::KilledUnknown));
    }

    #[test]
    fn a_test_that_fails_because_the_kernel_killed_a_worker_is_not_a_failing_test() {
        let worker_killed =
            Facts { test: true, kernel: KernelEvidence { named: Some(77), log_read: true, ..KernelEvidence::default() }, ..facts(Some(1), None) };
        assert_eq!(class(&worker_killed), (RunState::Failed, Some(FailureClass::OomConfirmed), Some(1)));
    }

    #[test]
    fn kernel_lines_are_read_for_the_process_they_name() {
        assert_eq!(killed_pid("[ 1234.5] Out of memory: Killed process 4242 (python) total-vm:1kB"), Some((1234.5, 4242)));
        assert_eq!(killed_pid("[88.000001] Memory cgroup out of memory: Killed process 17 (node), UID 0"), Some((88.000001, 17)));
        assert_eq!(killed_pid("[  90.1] oom-kill:constraint=CONSTRAINT_MEMCG,nodemask=(null),task=stress,pid=991,uid=0"), Some((90.1, 991)));
        assert_eq!(killed_pid("[  91.0] usb 1-1: new high-speed USB device pid=5"), None);
        assert_eq!(killed_pid("no stamp: Killed process 5"), None);
    }

    #[test]
    fn every_final_state_has_an_exit_code() {
        let mut view = crate::store::RunRow::new("id", "h", "l", "heavy").view;
        let mut code = |state, exit_code| {
            view.state = state;
            view.exit_code = exit_code;
            exit_code_for(&view)
        };
        fn exit_code_for(view: &RunView) -> i32 {
            exit_code(view)
        }
        assert_eq!(code(RunState::Passed, Some(0)), 0);
        assert_eq!(code(RunState::Failed, Some(3)), 3);
        assert_eq!(code(RunState::Failed, None), 1);
        assert_eq!(code(RunState::Interrupted, Some(124)), 124);
        assert_eq!(code(RunState::Cancelled, None), 143);
        assert_eq!(code(RunState::Withdrawn, None), 143);
        assert_eq!(code(RunState::Expired, None), 75);
        assert_eq!(code(RunState::Rejected, None), 125);
        assert_eq!(code(RunState::Abandoned, None), 125);
        assert_eq!(code(RunState::NotStarted, None), 126);
        assert_eq!(code(RunState::Reused, None), 0);
    }
}
