//! The command itself: started behind a gate, its output pumped as it arrives, its whole tree of
//! processes measured while it runs and stopped when it must end.
//!
//! The command starts as the leader of a new process group, through a small shim that waits for one
//! line before it becomes the command. That line is sent only after the ledger knows the group: if the
//! supervisor dies first, the shim reads the end of its input and exits without having run anything.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use forjen_contract::run::Usage;
use nix::sys::signal::Signal;

use crate::procs::{self, Proc};

/// The shim written in shell, for a machine without the FORJEN binary at hand (and for this crate's
/// own tests). The binary's `__payload` does the same and, on Linux, also dies with its supervisor.
pub fn shell_shim() -> Vec<String> {
    ["/bin/sh", "-c", "IFS= read -r _ || exit 125; exec \"$@\"", "forjen-payload"].map(String::from).to_vec()
}

/// How a command ended, as the system reported it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

pub struct Payload {
    child: Child,
    gate: Option<ChildStdin>,
    output: Receiver<(usize, Vec<u8>)>,
    pub group: i32,
    pub identity: String,
    exit: Option<Exit>,
}

fn pump(stream: usize, mut source: impl Read + Send + 'static, sink: SyncSender<(usize, Vec<u8>)>) {
    std::thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        while let Ok(read) = source.read(&mut buffer) {
            if read == 0 || sink.send((stream, buffer[..read].to_vec())).is_err() {
                break;
            }
        }
    });
}

pub struct Launch<'a> {
    pub shim: &'a [String],
    pub argv: &'a [String],
    pub cwd: &'a std::path::Path,
    pub env: Vec<(String, String)>,
    /// 0 leaves the priority alone.
    pub nice: u8,
}

fn nice_prefix(nice: u8) -> Vec<String> {
    let tool = ["/usr/bin/nice", "/bin/nice"].into_iter().find(|path| std::path::Path::new(path).is_file());
    match tool {
        Some(tool) if nice > 0 => vec![tool.to_string(), "-n".into(), nice.to_string()],
        _ => Vec::new(),
    }
}

impl Payload {
    /// Starts the shim. The command itself does not run until `release`.
    pub fn spawn(launch: &Launch<'_>) -> Result<Payload, String> {
        let (program, shim_args) = launch.shim.split_first().ok_or("no payload shim is configured")?;
        if launch.argv.is_empty() {
            return Err("there is no command to run".into());
        }
        let mut command = Command::new(program);
        command.args(shim_args).args(nice_prefix(launch.nice)).args(launch.argv).current_dir(launch.cwd).envs(launch.env.iter().cloned());
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
        let mut child = command.spawn().map_err(|e| format!("cannot start `{}` in {}: {e}", launch.argv[0], launch.cwd.display()))?;
        let (sink, output) = sync_channel(64);
        if let Some(stdout) = child.stdout.take() {
            pump(0, stdout, sink.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            pump(1, stderr, sink);
        }
        let group = child.id() as i32;
        let identity = procs::identity(group).unwrap_or_default();
        Ok(Payload { gate: child.stdin.take(), child, output, group, identity, exit: None })
    }

    /// Lets the command start. Its standard input is at its end from here on.
    pub fn release(&mut self) {
        if let Some(mut gate) = self.gate.take() {
            let _ = gate.write_all(b"\n");
        }
    }

    /// The next piece of output, waiting at most `limit` for it. `Err(true)` when there will be no more.
    pub fn output(&self, limit: Duration) -> Result<(usize, Vec<u8>), bool> {
        self.output.recv_timeout(limit).map_err(|error| error == RecvTimeoutError::Disconnected)
    }

    /// How the leader ended, once it has. Collecting it frees its process number for reuse, so from
    /// then on nothing is signalled by group.
    pub fn exited(&mut self) -> Option<Exit> {
        if self.exit.is_none()
            && let Ok(Some(status)) = self.child.try_wait()
        {
            self.exit = Some(Exit { code: status.code(), signal: status.signal() });
        }
        self.exit
    }
}

/// The tree of one run, measured over time.
pub struct Meter {
    group: i32,
    adopter: Option<i32>,
    /// The members last seen, with their start moments.
    pub known: BTreeMap<i32, String>,
    /// Every process number that was ever a member.
    pub ever: BTreeSet<i32>,
    last_cpu: BTreeMap<i32, f64>,
    ended_cpu: f64,
    pub usage: Usage,
}

impl Meter {
    /// `adopter` is the supervisor's own process when the system gives it the run's orphans.
    pub fn new(group: i32, adopter: Option<i32>) -> Meter {
        Meter {
            group,
            adopter,
            known: BTreeMap::new(),
            ever: BTreeSet::from([group]),
            last_cpu: BTreeMap::new(),
            ended_cpu: 0.0,
            usage: Usage::default(),
        }
    }

    /// The members alive now and what they use, or nothing when the processes cannot be listed.
    pub fn measure(&mut self) -> Option<(Vec<Proc>, procs::Use)> {
        let Some(table) = procs::table() else {
            if !self.usage.unmeasured.iter().any(|what| what.starts_with("processes")) {
                self.usage.unmeasured.push("processes: the process table could not be read".into());
            }
            return None;
        };
        let members = procs::members(&table, self.group, self.adopter, &mut self.known);
        self.ever.extend(members.iter().map(|p| p.pid));
        // CPU time of a process that ended stays counted: the total only grows.
        let now: BTreeMap<i32, f64> = members.iter().map(|p| (p.pid, p.cpu_seconds)).collect();
        self.ended_cpu += self.last_cpu.iter().filter(|(pid, _)| !now.contains_key(pid)).map(|(_, cpu)| cpu).sum::<f64>();
        self.last_cpu = now;
        let mut used = procs::usage(&members);
        used.cpu_seconds = self.ended_cpu + self.last_cpu.values().sum::<f64>();
        self.usage.peak_rss_mb = Some(self.usage.peak_rss_mb.unwrap_or(0).max(used.rss_mb));
        self.usage.peak_processes = Some(self.usage.peak_processes.unwrap_or(0).max(used.processes));
        self.usage.cpu_seconds = Some(used.cpu_seconds);
        let live = members.into_iter().filter(|p| p.state != 'Z').collect();
        Some((live, used))
    }
}

/// Collects a process the supervisor adopted and that ended, so it does not linger as a zombie.
fn collect(pid: i32) {
    use nix::sys::wait::{WaitPidFlag, waitpid};
    let _ = waitpid(nix::unistd::Pid::from_raw(pid), Some(WaitPidFlag::WNOHANG));
}

/// Sends a signal to every live member. By group while the leader holds the group's number; one by
/// one, each just seen with its identity, for those outside the group and once the leader is collected.
fn signal_tree(payload: &mut Payload, live: &[Proc], signal: Signal) {
    let by_group = payload.exited().is_none();
    if by_group {
        procs::signal_group(payload.group, signal);
    }
    for process in live.iter().filter(|p| !by_group || p.group != payload.group) {
        procs::signal_process(process.pid, signal);
    }
}

/// Stops the run's processes in place, or lets them go on.
pub fn hold(payload: &mut Payload, meter: &mut Meter, stopped: bool) {
    let live = meter.measure().map(|(live, _)| live).unwrap_or_default();
    signal_tree(payload, &live, if stopped { Signal::SIGSTOP } else { Signal::SIGCONT });
}

/// The members alive now, after collecting the ones the supervisor adopted that already ended.
fn live_members(payload: &Payload, meter: &mut Meter) -> Option<Vec<Proc>> {
    let (live, _) = meter.measure()?;
    if meter.adopter.is_some() {
        for pid in meter.known.keys().filter(|pid| **pid != payload.group) {
            collect(*pid);
        }
    }
    Some(live)
}

/// Ends every process of the run: asks first, waits up to `grace`, then kills. `idle` runs while it
/// waits (to keep the output flowing). Returns the processes that outlived even the kill.
pub fn stop_tree(payload: &mut Payload, meter: &mut Meter, grace: Duration, mut idle: impl FnMut(&mut Payload)) -> Vec<Proc> {
    let mut steps = [(Signal::SIGTERM, grace), (Signal::SIGKILL, Duration::from_secs(3))].into_iter();
    let (mut signal, mut patience) = steps.next().expect("two steps");
    let mut sent: Option<Instant> = None;
    loop {
        let Some(live) = live_members(payload, meter) else {
            // Without a process table only the group can be addressed, and only while the leader holds it.
            if payload.exited().is_none() {
                procs::signal_group(payload.group, Signal::SIGKILL);
            }
            return Vec::new();
        };
        if live.is_empty() {
            return Vec::new();
        }
        match sent {
            Some(at) if at.elapsed() >= patience => match steps.next() {
                Some(next) => {
                    (signal, patience) = next;
                    sent = None;
                    continue;
                }
                None => return live,
            },
            // A kill is repeated, to reach what was started since the last one.
            Some(_) if signal != Signal::SIGKILL => {}
            _ => {
                signal_tree(payload, &live, signal);
                // A process stopped in place does not act on a request to end until it continues.
                signal_tree(payload, &live, Signal::SIGCONT);
                sent = sent.or(Some(Instant::now()));
            }
        }
        let until = Instant::now() + Duration::from_millis(100);
        while Instant::now() < until {
            idle(payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(script: &str) -> Payload {
        let shim = shell_shim();
        let argv = ["/bin/sh".to_string(), "-c".to_string(), script.to_string()];
        Payload::spawn(&Launch { shim: &shim, argv: &argv, cwd: &std::env::temp_dir(), env: vec![("FORJEN_T".into(), "v".into())], nice: 0 }).unwrap()
    }

    fn finish(payload: &mut Payload) -> (Exit, String) {
        let mut text = Vec::new();
        let exit = loop {
            match payload.output(Duration::from_millis(50)) {
                Ok((_, bytes)) => text.extend(bytes),
                Err(true) => break payload.exited(),
                Err(false) => {}
            }
        };
        let exit = exit.or_else(|| {
            std::thread::sleep(Duration::from_millis(200));
            payload.exited()
        });
        (exit.expect("the command ended"), String::from_utf8_lossy(&text).into_owned())
    }

    #[test]
    fn nothing_runs_until_the_gate_opens_and_then_the_command_is_the_group_leader() {
        let marker = tempfile::NamedTempFile::new().unwrap();
        let mut payload =
            launch(&format!("echo ran > {}; echo $FORJEN_T; echo pgid=$(ps -o pgid= -p $$ | tr -d ' ') pid=$$", marker.path().display()));
        assert!(!payload.identity.is_empty());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(std::fs::read_to_string(marker.path()).unwrap(), "", "held behind the gate");
        assert!(payload.exited().is_none());
        payload.release();
        let (exit, text) = finish(&mut payload);
        assert_eq!(exit, Exit { code: Some(0), signal: None });
        assert!(text.starts_with("v\n"), "{text}");
        assert!(text.contains(&format!("pgid={0} pid={0}", payload.group)), "{text}");
    }

    #[test]
    fn a_supervisor_that_goes_away_before_the_gate_opens_leaves_nothing_running() {
        let marker = tempfile::NamedTempFile::new().unwrap();
        let mut payload = launch(&format!("echo ran > {}", marker.path().display()));
        payload.gate.take();
        let (exit, _) = finish(&mut payload);
        assert_eq!(exit.code, Some(125));
        assert_eq!(std::fs::read_to_string(marker.path()).unwrap(), "");
    }

    #[test]
    fn a_command_that_does_not_exist_is_told_apart_from_one_that_fails() {
        let shim = shell_shim();
        let argv = ["/nonexistent/forjen-no-such-program".to_string()];
        let mut payload = Payload::spawn(&Launch { shim: &shim, argv: &argv, cwd: &std::env::temp_dir(), env: Vec::new(), nice: 5 }).unwrap();
        payload.release();
        let (exit, _) = finish(&mut payload);
        assert!(matches!(exit.code, Some(126 | 127)), "{exit:?}");
        let bad = Launch { shim: &shim, argv: &argv, cwd: std::path::Path::new("/nonexistent/dir"), env: Vec::new(), nice: 0 };
        assert!(Payload::spawn(&bad).is_err_and(|e| e.contains("cannot start")));
    }

    #[test]
    fn stopping_ends_the_whole_tree_including_what_left_the_group_and_what_ignores_requests() {
        let dir = tempfile::tempdir().unwrap();
        let pids = dir.path().join("pids");
        // A child that ignores requests to end, another that moved to a session of its own, and the leader.
        let script = format!(
            "(trap '' TERM; echo stubborn=$$ >> {0}; sleep 300) & \
             perl -e 'use POSIX; POSIX::setsid(); exec \"sleep\", \"300\"' & echo escaped=$! >> {0}; \
             echo ready; sleep 300",
            pids.display()
        );
        let mut payload = launch(&script);
        payload.release();
        let mut meter = Meter::new(payload.group, None);
        let began = Instant::now();
        while payload.output(Duration::from_millis(100)).is_err() && began.elapsed() < Duration::from_secs(10) {}
        std::thread::sleep(Duration::from_millis(300));
        let (live, used) = meter.measure().unwrap();
        assert!(live.len() >= 3 && used.processes >= 3, "{live:?}");
        let escaped: i32 = std::fs::read_to_string(&pids).unwrap().lines().find_map(|l| l.strip_prefix("escaped=")).unwrap().parse().unwrap();
        assert!(meter.known.contains_key(&escaped), "seen while its parent was still in the group");
        let survivors = stop_tree(&mut payload, &mut meter, Duration::from_millis(600), |p| {
            let _ = p.output(Duration::from_millis(20));
        });
        assert!(survivors.is_empty(), "{survivors:?}");
        assert!(payload.exited().is_some());
        assert!(!procs::alive(escaped) || procs::table().unwrap().iter().all(|p| p.pid != escaped || p.state == 'Z'));
        assert!(began.elapsed() < Duration::from_secs(20));
        assert!(meter.usage.peak_processes.unwrap() >= 3 && meter.ever.len() >= 3);
    }

    #[test]
    fn a_run_is_held_in_place_and_goes_on() {
        // Held means no progress. The leader's state alone does not say it: on Linux a shell that is
        // waiting in vfork for a child stopped before its exec shows `D`, not `T`.
        let dir = tempfile::tempdir().unwrap();
        let ticks = dir.path().join("ticks");
        let script = format!("i=0; while [ $i -lt 400 ]; do i=$((i+1)); echo $i >> {}; sleep 0.01; done; echo done", ticks.display());
        let mut payload = launch(&script);
        payload.release();
        let mut meter = Meter::new(payload.group, None);
        let progress = || std::fs::read_to_string(&ticks).map(|t| t.lines().count()).unwrap_or(0);
        std::thread::sleep(Duration::from_millis(200));
        assert!(progress() > 0, "it was running before it was held");
        hold(&mut payload, &mut meter, true);
        std::thread::sleep(Duration::from_millis(100));
        let held = progress();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(progress(), held, "stopped in place");
        hold(&mut payload, &mut meter, false);
        let (exit, text) = finish(&mut payload);
        assert_eq!((exit.code, text.trim()), (Some(0), "done"));
    }
}
