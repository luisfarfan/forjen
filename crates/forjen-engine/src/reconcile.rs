//! Runs whose supervisor is gone: found, closed with what is actually known, and cleaned up as far as
//! ownership can be proven.
//!
//! A supervisor can die without closing its run: killed, out of memory, the machine restarted. Its row
//! stays open, and an open row holds room in the queue. Anyone may reconcile: every supervisor does it
//! while it waits, and so does `forjen engine reconcile`. It is safe to do twice and by two at once.
//!
//! A process is stopped here only when it is the very process the dead supervisor recorded as part of
//! its run: same number, same start moment. What merely looks related is listed and left alone.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use forjen_contract::run::{FailureClass, RunKind, RunState};
use nix::sys::signal::Signal;
use serde::Serialize;

use crate::config::Config;
use crate::procs::{self, Proc};
use crate::resources::{self, Released};
use crate::store::{self, Ending, RunRow, Store};
use crate::{host, logs};

const GRACE: Duration = Duration::from_secs(3);

/// Processes that may be what a dead run left, without proof that they are.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Unproven {
    pub run: String,
    pub pids: Vec<i32>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Runs closed as abandoned.
    pub abandoned: Vec<String>,
    /// Runs left open because their processes are alive and this machine only reports orphans.
    pub orphaned: Vec<String>,
    pub processes_stopped: u32,
    pub unproven: Vec<Unproven>,
    pub resources_released: u32,
    pub resources_pending: u32,
    /// What exists on the machine, of a kind an adapter lists, that no run registered. Never removed.
    pub unowned: Vec<resources::Unowned>,
}

/// The recorded processes of a run that are still the same processes.
fn owned(row: &RunRow, table: &[Proc]) -> BTreeMap<i32, String> {
    let mut recorded = row.members.clone();
    if row.group > 0 && !row.leader_identity.is_empty() {
        recorded.insert(row.group, row.leader_identity.clone());
    }
    recorded.into_iter().filter(|(pid, start)| table.iter().any(|p| p.pid == *pid && p.start == *start && p.state != 'Z')).collect()
}

/// Processes in the run's group that nobody recorded. They are the run's only if the group's number
/// was not given to a new leader since; even then they are reported, not stopped.
fn unrecorded(row: &RunRow, table: &[Proc], owned: &BTreeMap<i32, String>) -> Vec<i32> {
    if row.group <= 1 || table.iter().any(|p| p.pid == row.group && p.start != row.leader_identity) {
        return Vec::new();
    }
    table.iter().filter(|p| p.group == row.group && p.state != 'Z' && !owned.contains_key(&p.pid)).map(|p| p.pid).collect()
}

fn still(owned: &BTreeMap<i32, String>) -> BTreeMap<i32, String> {
    let table = procs::table().unwrap_or_default();
    owned
        .iter()
        .filter(|(pid, start)| table.iter().any(|p| p.pid == **pid && p.start == **start && p.state != 'Z'))
        .map(|(pid, start)| (*pid, start.clone()))
        .collect()
}

/// Ends processes proven to belong to a dead run: asks, waits, kills. Each is checked again, by
/// identity, right before every signal. Returns how many ended.
fn stop(owned: &BTreeMap<i32, String>) -> u32 {
    let mut left = still(owned);
    for pid in left.keys() {
        procs::signal_process(*pid, Signal::SIGTERM);
        procs::signal_process(*pid, Signal::SIGCONT);
    }
    let deadline = Instant::now() + GRACE;
    while !left.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        left = still(&left);
    }
    for pid in left.keys() {
        procs::signal_process(*pid, Signal::SIGKILL);
    }
    std::thread::sleep(Duration::from_millis(if left.is_empty() { 0 } else { 200 }));
    (owned.len() - still(&left).len()) as u32
}

struct Closing<'a> {
    store: &'a Store,
    config: &'a Config,
    home: &'a Path,
    report: &'a mut Report,
}

impl Closing<'_> {
    /// Closes a run as abandoned, releases what it registered and records what was found.
    fn abandon(&mut self, row: &RunRow, reason: &str, pending: bool) -> Result<(), String> {
        let conn = self.store.conn();
        let id = row.view.id.as_str();
        let ending = Ending { state: RunState::Abandoned, class: Some(FailureClass::Infrastructure), exit_code: None, signal: None, reason };
        if !store::finish(conn, id, &ending)? {
            return Ok(());
        }
        let released = resources::release_for_run(self.store, self.config, self.home, id);
        self.report.resources_released += released.released;
        self.report.resources_pending += released.pending;
        // The supervisor never closed the log: what it had written is what there is.
        let bytes = logs::disk_bytes(self.home, id);
        let log = if bytes > 0 { "kept" } else { "none" };
        let cleanup = if pending || released.pending > 0 { "pending" } else { "cleaned" };
        store::update(conn, id, "", &[("cleanup", &cleanup), ("log", &log), ("log_bytes", &(bytes as i64)), ("members", &"{}")])?;
        store::incident(conn, Some(id), "supervisor-lost", serde_json::json!({ "was": row.view.state.as_str(), "reason": reason }))?;
        self.report.abandoned.push(id.to_string());
        Ok(())
    }

    fn examine(&mut self, row: &RunRow, table: &[Proc], rebooted: bool) -> Result<(), String> {
        let was = row.view.state.as_str();
        if rebooted {
            return self.abandon(row, &format!("the machine restarted while it was {was}"), false);
        }
        let mut mine = owned(row, table);
        let loose = unrecorded(row, table, &mine);
        // A ledger somebody else may write says what they wrote: what it records about a process is
        // a claim. The process's own environment is not. One that does not name the run there, or
        // that cannot be asked, is never signalled: it keeps the run open and is named. Only a ledger
        // in a directory this user alone writes is taken at its word.
        let own_ledger = store::ledger_file(self.home).parent().is_some_and(crate::sys::only_mine);
        let claimed: Vec<i32> =
            if own_ledger { Vec::new() } else { mine.keys().copied().filter(|pid| procs::names_run(*pid, &row.view.id) != Some(true)).collect() };
        mine.retain(|pid, _| !claimed.contains(pid));
        for (pids, why) in [
            (&loose, "in the run's process group, but not recorded by its supervisor: left running"),
            (
                &claimed,
                "recorded as part of the run in a ledger several users write, and not confirmed by the process itself (its environment does not name the run, or is not this user's to read): left running",
            ),
        ] {
            if !pids.is_empty() {
                store::incident(self.store.conn(), Some(&row.view.id), "unproven-processes", serde_json::json!({ "pids": pids, "why": why }))?;
                self.report.unproven.push(Unproven { run: row.view.id.clone(), pids: pids.clone() });
            }
        }
        if mine.is_empty() && claimed.is_empty() {
            return self.abandon(row, &format!("its supervisor ended while it was {was}, without closing it"), !loose.is_empty());
        }
        if self.config.orphans != "terminate" || mine.is_empty() {
            if store::update(self.store.conn(), &row.view.id, "ended IS NULL AND state != 'orphaned'", &[("state", &"orphaned")])? {
                let pids: Vec<&i32> = mine.keys().chain(&claimed).collect();
                store::event(self.store.conn(), &row.view.id, "orphaned", serde_json::json!({ "pids": pids }))?;
            }
            self.report.orphaned.push(row.view.id.clone());
            return Ok(());
        }
        let stopped = stop(&mine);
        self.report.processes_stopped += stopped;
        let survived = mine.len() as u32 - stopped;
        let reason = format!("its supervisor ended while it was {was}; {stopped} process(es) proven to be its own were stopped");
        self.abandon(row, &reason, survived > 0 || !loose.is_empty() || !claimed.is_empty())
    }
}

/// True while the process that registered a run is still that process, on this boot.
pub fn supervised(row: &RunRow, boot: &str) -> bool {
    let rebooted = !boot.is_empty() && !row.boot.is_empty() && row.boot != boot;
    !rebooted && procs::still_running(row.supervisor, &row.supervisor_identity)
}

/// Closes every open run whose supervisor is gone (or only `only`). `me` is never examined.
pub fn dead_runs(store: &Store, config: &Config, home: &Path, only: Option<&str>, me: i32) -> Result<Report, String> {
    let mut report = Report::default();
    let boot = host::boot_id();
    let Some(table) = procs::table() else {
        return Ok(report);
    };
    for row in store::open_runs(store.conn())? {
        let skip = row.view.kind != RunKind::Supervised || row.supervisor == me || only.is_some_and(|id| id != row.view.id);
        if skip || row.supervisor <= 0 {
            continue;
        }
        let rebooted = !boot.is_empty() && !row.boot.is_empty() && row.boot != boot;
        let alive = !rebooted && table.iter().any(|p| p.pid == row.supervisor && p.start == row.supervisor_identity && p.state != 'Z');
        if !alive {
            Closing { store, config, home, report: &mut report }.examine(&row, &table, rebooted)?;
        }
    }
    Ok(report)
}

/// Everything a person asks for with `forjen engine reconcile`: dead runs, then what they left registered.
pub fn everything(store: &Store, config: &Config, home: &Path) -> Result<Report, String> {
    let mut report = dead_runs(store, config, home, None, 0)?;
    let Released { released, pending } = resources::reconcile(store, config, home, 0.0);
    report.resources_released += released;
    report.resources_pending += pending;
    report.unowned = resources::unowned(store.conn(), config);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};

    fn setup() -> (tempfile::TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        let store = Store::open(home.path()).unwrap();
        (home, store)
    }

    /// A process in a group of its own, like a payload.
    fn sleeper() -> Child {
        Command::new("/bin/sleep").arg("300").stdin(Stdio::null()).process_group(0).spawn().unwrap()
    }

    /// A row as a supervisor that no longer exists would have left it.
    fn dead_supervisor_row(id: &str, state: &str, child: Option<&Child>) -> RunRow {
        let mut row = RunRow::new(id, "h", "suite", "heavy");
        row.supervisor = 2_000_000_000;
        row.supervisor_identity = "a moment that never was".into();
        row.boot = host::boot_id();
        row.view.state = RunState::parse(state).unwrap();
        if let Some(child) = child {
            row.group = child.id() as i32;
            row.leader_identity = procs::identity(row.group).unwrap();
        }
        row
    }

    fn insert(store: &Store, row: &RunRow) {
        store::insert(store.conn(), row).unwrap();
        let members = serde_json::to_string(&row.members).unwrap();
        let fields: [(&str, &dyn rusqlite::types::ToSql); 4] =
            [("pgid", &row.group), ("leader_identity", &row.leader_identity), ("members", &members), ("memory_mb", &4096)];
        store::update(store.conn(), &row.view.id, "", &fields).unwrap();
    }

    fn view(store: &Store, id: &str) -> forjen_contract::run::RunView {
        store::get(store.conn(), id).unwrap().unwrap().view
    }

    #[test]
    fn a_run_that_never_started_is_closed_and_stops_holding_the_queue() {
        let (home, store) = setup();
        insert(&store, &dead_supervisor_row("waiting1", "queued", None));
        let mut mine = RunRow::new("alive1", "h", "t", "heavy");
        mine.supervisor = std::process::id() as i32;
        mine.supervisor_identity = procs::identity(mine.supervisor).unwrap();
        mine.boot = host::boot_id();
        insert(&store, &mine);
        let report = dead_runs(&store, &Config::default(), home.path(), None, 0).unwrap();
        assert_eq!(report.abandoned, ["waiting1"]);
        let closed = view(&store, "waiting1");
        assert_eq!((closed.state, closed.class), (RunState::Abandoned, Some(FailureClass::Infrastructure)));
        assert!(closed.reason.contains("while it was queued"), "{}", closed.reason);
        assert_eq!(view(&store, "alive1").state, RunState::Requested, "a run whose supervisor lives is not touched");
        assert_eq!(dead_runs(&store, &Config::default(), home.path(), None, 0).unwrap(), Report::default(), "doing it again changes nothing");
    }

    #[test]
    fn processes_proven_to_be_the_runs_own_are_stopped_and_the_run_closed() {
        let (home, store) = setup();
        let mut child = sleeper();
        insert(&store, &dead_supervisor_row("running1", "running", Some(&child)));
        let report = dead_runs(&store, &Config::default(), home.path(), None, 0).unwrap();
        assert_eq!((report.abandoned.as_slice(), report.processes_stopped), (["running1".to_string()].as_slice(), 1));
        let status = child.wait().unwrap();
        assert!(!status.success());
        let closed = view(&store, "running1");
        assert_eq!((closed.state, closed.cleanup.as_str()), (RunState::Abandoned, "cleaned"));
        assert!(closed.reason.contains("1 process(es) proven to be its own were stopped"));
    }

    #[test]
    fn a_ledger_somebody_else_may_write_is_not_taken_at_its_word() {
        use std::os::unix::fs::PermissionsExt;
        let (home, store) = setup();
        // Whoever else writes in the directory could have written the row. The process it names says
        // nothing of the run (its environment does not name it, or cannot be asked): it is left alone.
        std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o770)).unwrap();
        let mut claimed = sleeper();
        insert(&store, &dead_supervisor_row("claimed1", "running", Some(&claimed)));
        let report = dead_runs(&store, &Config::default(), home.path(), None, 0).unwrap();
        assert_eq!((report.processes_stopped, report.unproven.len()), (0, 1));
        assert_eq!(report.orphaned, ["claimed1"]);
        assert_eq!(view(&store, "claimed1").state, RunState::Orphaned);
        assert!(claimed.try_wait().unwrap().is_none(), "the process is still running");
        claimed.kill().unwrap();
        claimed.wait().unwrap();
    }

    #[test]
    fn a_reused_process_number_is_never_signalled() {
        let (home, store) = setup();
        let mut stranger = sleeper();
        let mut row = dead_supervisor_row("reused1", "running", Some(&stranger));
        // The ledger remembers another process that had this number: the one alive now is a stranger.
        row.leader_identity = "Thu Jan  1 00:00:00 1970".into();
        row.members.insert(stranger.id() as i32, "Thu Jan  1 00:00:00 1970".into());
        insert(&store, &row);
        let report = dead_runs(&store, &Config::default(), home.path(), None, 0).unwrap();
        assert_eq!((report.processes_stopped, report.unproven.len()), (0, 0));
        assert_eq!(view(&store, "reused1").state, RunState::Abandoned);
        assert!(stranger.try_wait().unwrap().is_none(), "the stranger is still running");
        stranger.kill().unwrap();
        stranger.wait().unwrap();
    }

    #[test]
    fn unrecorded_processes_of_the_group_are_reported_and_left_alone() {
        let (home, store) = setup();
        // The leader started a child and ended; the supervisor died before it ever recorded the child.
        let mut leader = Command::new("/bin/sh")
            .args(["-c", "sleep 300 & echo $!; wait"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let mut text = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(leader.stdout.take().unwrap()), &mut text).unwrap();
        let orphan: i32 = text.trim().parse().unwrap();
        let row = dead_supervisor_row("loose1", "running", Some(&leader));
        insert(&store, &row);
        leader.kill().unwrap();
        leader.wait().unwrap();
        let report = dead_runs(&store, &Config::default(), home.path(), None, 0).unwrap();
        assert_eq!(report.unproven, [Unproven { run: "loose1".into(), pids: vec![orphan] }]);
        assert_eq!(report.processes_stopped, 0);
        assert!(procs::alive(orphan), "not proven to be the run's: left running");
        assert_eq!(view(&store, "loose1").cleanup.as_str(), "pending");
        procs::signal_process(orphan, Signal::SIGKILL);
    }

    #[test]
    fn a_machine_that_only_reports_orphans_leaves_them_running_and_holding_their_room() {
        let (home, store) = setup();
        let mut child = sleeper();
        insert(&store, &dead_supervisor_row("orphan1", "running", Some(&child)));
        let config = Config { orphans: "report".into(), ..Config::default() };
        let report = dead_runs(&store, &config, home.path(), None, 0).unwrap();
        assert_eq!(report.orphaned, ["orphan1"]);
        assert_eq!(view(&store, "orphan1").state, RunState::Orphaned);
        assert!(child.try_wait().unwrap().is_none());
        assert_eq!(crate::queue::reservations(store.conn(), &config).unwrap().reserved_mb, 4096, "what still runs still holds its memory");
        child.kill().unwrap();
        child.wait().unwrap();
        let report = dead_runs(&store, &config, home.path(), None, 0).unwrap();
        assert_eq!(report.abandoned, ["orphan1"], "once its processes are gone it is closed");
    }

    #[test]
    fn a_restart_of_the_machine_abandons_everything_that_was_open_and_releases_what_it_registered() {
        let (home, store) = setup();
        let mut row = dead_supervisor_row("before1", "running", None);
        row.boot = "another-boot".into();
        // Even a live process with the supervisor's number means nothing across a restart.
        row.supervisor = std::process::id() as i32;
        row.supervisor_identity = procs::identity(row.supervisor).unwrap();
        insert(&store, &row);
        let (dir, _) = resources::tempdir(store.conn(), home.path(), "before1").unwrap();
        let report = everything(&store, &Config::default(), home.path()).unwrap();
        assert_eq!((report.abandoned.as_slice(), report.resources_released), (["before1".to_string()].as_slice(), 1));
        assert!(view(&store, "before1").reason.contains("the machine restarted"));
        assert!(!dir.exists());
    }
}
