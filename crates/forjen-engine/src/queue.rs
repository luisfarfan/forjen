//! The queue as admission sees it: built from the ledger, decided once, written atomically.
//!
//! Every supervisor runs the same decision over the same rows, so they agree on whose turn it is
//! without talking to each other. The write that admits a run happens inside one transaction with the
//! decision it follows from: two supervisors can never both take the last room.

use std::path::Path;
use std::time::Duration;

use forjen_contract::run::{ForeignRun, Reservations, RunKind, RunState};
use rusqlite::Connection;
use rusqlite::types::ToSql;
use serde::{Deserialize, Serialize};

use crate::admit::{Decision, Held, Outside, Turn, Waiting};
use crate::authority::{Authority, Scope};
use crate::config::{Config, Profile};
use crate::host::{self, HostSample};
use crate::procs;
use crate::store::{self, RunRow, Store};
use crate::sys::now;

/// A look at the process table for runs of other queues serves every supervisor for this long.
const FOREIGN_TTL: f64 = 5.0;
/// A measurement of the machine serves every supervisor for this long.
pub const SAMPLE_TTL: f64 = 0.75;
/// What another engine said it holds serves for this long.
const PEER_TTL: f64 = 2.0;
const PEER_LIMIT: Duration = Duration::from_secs(3);
/// Two CPU readings further apart than this do not describe the present.
const TICKS_MAX_AGE: f64 = 60.0;

/// How the machine is measured. The real one is `host::sample`; a test gives its own machine.
pub type Sampler = std::sync::Arc<dyn Fn(&Path) -> HostSample + Send + Sync>;

pub fn real_machine() -> Sampler {
    std::sync::Arc::new(host::sample)
}

const OOM_SEEN: &str = "oom_seen";

/// Writes down that the kernel was seen to kill for memory, for every admission of this boot. Whoever
/// sees it says so at once: a count that only shows in the next sample would let a run in meanwhile.
pub fn note_oom_kill(conn: &Connection, boot: &str, at: f64) {
    let _ = store::set_meta(conn, OOM_SEEN, &format!("{at} {boot}"));
}

fn oom_seen(conn: &Connection, boot: &str) -> Option<f64> {
    let text = store::meta(conn, OOM_SEEN)?;
    let (at, seen_on) = text.split_once(' ')?;
    (seen_on == boot).then(|| at.parse().ok()).flatten()
}

/// The machine now: the shared sample while it is no older than `ttl`, a new measurement otherwise.
fn host_within(conn: &Connection, disk: &Path, measure: &Sampler, ttl: f64) -> Result<HostSample, String> {
    let previous = store::host_sample(conn);
    let at = now();
    if let Some(sample) = previous.as_ref().filter(|sample| sample.at <= at && at - sample.at <= ttl) {
        return Ok(HostSample { oom_seen_at: oom_seen(conn, &sample.boot), ..sample.clone() });
    }
    let mut host = measure(disk);
    // A kill for memory is dated when its count is seen to rise.
    let same_boot = previous.as_ref().filter(|sample| sample.boot == host.boot);
    if same_boot.and_then(|sample| sample.oom_kills).zip(host.oom_kills).is_some_and(|(before, now)| now > before) {
        note_oom_kill(conn, &host.boot, host.at);
        let _ = store::incident(conn, None, "oom-kill-seen", serde_json::json!({ "count": host.oom_kills }));
    }
    host.oom_seen_at = oom_seen(conn, &host.boot);
    let comparable = previous.filter(|sample| sample.boot == host.boot && host.at - sample.at <= TICKS_MAX_AGE);
    if let (Some(before), Some(ticks)) = (comparable.as_ref().and_then(|sample| sample.cpu_ticks.as_ref()), host.cpu_ticks.as_ref()) {
        host.cpu_busy = host::cpu_busy(before, ticks);
    }
    store::put_host_sample(conn, &host)?;
    Ok(host)
}

/// The machine now: the shared sample while it is fresh, a new measurement otherwise.
pub fn fresh_host(conn: &Connection, disk: &Path, measure: &Sampler) -> Result<HostSample, String> {
    host_within(conn, disk, measure, SAMPLE_TTL)
}

/// A measurement taken now, however fresh the shared one is: for a moment that goes on a run's record.
pub fn measured_now(conn: &Connection, disk: &Path, measure: &Sampler) -> Result<HostSample, String> {
    host_within(conn, disk, measure, -1.0)
}

/// The machine as last measured by anyone, without writing: for commands that only look.
pub fn seen_host(conn: &Connection, disk: &Path) -> HostSample {
    let at = now();
    store::host_sample(conn).filter(|sample| sample.at <= at && at - sample.at <= 5.0).unwrap_or_else(|| host::sample(disk))
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct PeerCache {
    at: f64,
    reserved_mb: u64,
    workers: u32,
    silent: bool,
}

fn ask_peer(command: &[String]) -> Option<Reservations> {
    let (program, args) = command.split_first()?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let text = crate::sys::capture(program, &args, PEER_LIMIT)?;
    let answer: Reservations = serde_json::from_str(text.trim()).ok()?;
    (answer.schema == 1).then_some(answer)
}

/// What the other engines of this machine hold. One that does not answer is marked silent.
pub fn peers(conn: &Connection, config: &Config) -> Outside {
    if config.peers.is_empty() {
        return Outside::default();
    }
    let cached: Option<PeerCache> = store::meta(conn, "peers").and_then(|text| serde_json::from_str(&text).ok());
    let at = now();
    let cache = match cached.filter(|cache| cache.at <= at && at - cache.at <= PEER_TTL) {
        Some(cache) => cache,
        None => {
            let mut cache = PeerCache { at, ..PeerCache::default() };
            for peer in &config.peers {
                match ask_peer(&peer.reservations) {
                    Some(answer) => {
                        cache.reserved_mb += answer.reserved_mb;
                        cache.workers += answer.workers;
                    }
                    None => cache.silent = true,
                }
            }
            let _ = store::set_meta(conn, "peers", &serde_json::to_string(&cache).unwrap_or_default());
            cache
        }
    };
    Outside { peers_mb: cache.reserved_mb, peer_workers: cache.workers, silent_peer: cache.silent, ..Outside::default() }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct ForeignCache {
    at: f64,
    seen: Vec<ForeignRun>,
}

fn foreign_cache(conn: &Connection, within: f64) -> Option<ForeignCache> {
    let cache: ForeignCache = store::meta(conn, "foreign").and_then(|text| serde_json::from_str(&text).ok())?;
    let at = now();
    (cache.at <= at && at - cache.at <= within).then_some(cache)
}

/// Runs that another FORJEN queue has going on this machine: two users each with a queue of their
/// own, where the machine never declared one. Looked for in the process table at most every few
/// seconds, by whichever supervisor asks first.
///
/// A queue apart does not look (it asked to be blind), and neither does one that declares its peers:
/// it has said how the others are counted.
pub fn foreign(conn: &Connection, config: &Config, queue: &Authority) -> Vec<ForeignRun> {
    if queue.scope == Scope::Isolated || !config.peers.is_empty() {
        return Vec::new();
    }
    if let Some(cache) = foreign_cache(conn, FOREIGN_TTL) {
        return cache.seen;
    }
    let all = procs::supervisors();
    let mine = queue.id();
    // The table of every process is read only when there is someone else's supervisor to ask about.
    let others = all.iter().any(|supervisor| !supervisor.isolated && supervisor.queue != mine);
    let running = if others { procs::foreign_running(all, &procs::table().unwrap_or_default(), &mine) } else { Vec::new() };
    let seen: Vec<ForeignRun> = running.into_iter().map(|supervisor| ForeignRun { pid: supervisor.pid, user: supervisor.user }).collect();
    let cache = ForeignCache { at: now(), seen };
    let _ = store::set_meta(conn, "foreign", &serde_json::to_string(&cache).unwrap_or_default());
    cache.seen
}

/// What was last seen of other queues, if anyone looked in the last minute: for commands that only look.
pub fn foreign_seen(conn: &Connection) -> Vec<ForeignRun> {
    foreign_cache(conn, 60.0).map(|cache| cache.seen).unwrap_or_default()
}

/// What the other engines said last, whenever that was: for commands that only look.
pub fn peers_seen(conn: &Connection) -> Outside {
    let cache: PeerCache = store::meta(conn, "peers").and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    Outside { peers_mb: cache.reserved_mb, peer_workers: cache.workers, silent_peer: cache.silent, ..Outside::default() }
}

/// Megabytes the processes of a run occupied when the machine was measured at `as_of`. A measurement
/// of the run taken after that one would be subtracted from a figure that does not hold it yet: what
/// the run took since then would count as free twice. Without one from before, all it reserved is
/// still promised.
fn occupied_mb(conn: &Connection, run: &str, as_of: f64) -> u64 {
    let query = "SELECT data FROM samples WHERE run = ?1 AND at <= ?2 ORDER BY at DESC LIMIT 1";
    let last: Option<String> = conn.query_row(query, rusqlite::params![run, as_of], |row| row.get(0)).ok();
    last.and_then(|text| serde_json::from_str::<forjen_contract::run::Sample>(&text).ok()).and_then(|sample| sample.rss_mb).unwrap_or(0)
}

/// What registered resources still claim beyond what they already occupy, each dimension against its
/// own measurement: `(memory, disk, tmpfs)`. A megabyte of database is never subtracted from a
/// megabyte of container memory.
pub fn resources_promised(conn: &Connection) -> (u64, u64, u64) {
    let left = |reserved: &str, used: &str| format!("COALESCE(SUM(MAX({reserved} - COALESCE({used}, 0), 0)), 0)");
    let query = format!(
        "SELECT {}, {}, {} FROM resources WHERE released IS NULL",
        left("memory_mb", "used_memory_mb"),
        left("disk_mb", "used_disk_mb"),
        left("tmpfs_mb", "used_tmpfs_mb")
    );
    let mb = |value: i64| value.max(0) as u64;
    conn.query_row(&query, [], |row| Ok((mb(row.get(0)?), mb(row.get(1)?), mb(row.get(2)?)))).unwrap_or((0, 0, 0))
}

/// A profile the ledger names and this machine's settings do not know: admitted like the default.
fn profile_of(config: &Config, row: &RunRow) -> Profile {
    config.profile(&row.view.profile).unwrap_or_default()
}

fn held(conn: &Connection, config: &Config, row: &RunRow, as_of: f64) -> Option<Held> {
    let memory_mb = row.view.memory_mb?;
    let profile = profile_of(config, row);
    Some(Held {
        run: row.view.id.clone(),
        interactive: profile.interactive,
        workers: row.view.workers.unwrap_or(0),
        memory_mb,
        occupied_mb: occupied_mb(conn, &row.view.id, as_of),
        disk_mb: profile.disk_mb,
        tmpfs_mb: profile.tmpfs_mb,
        exclusive: row.view.exclusive.clone(),
        orphaned: row.view.state == RunState::Orphaned,
    })
}

fn waiting(config: &Config, row: &RunRow, paused: bool) -> Option<Waiting> {
    let profile = profile_of(config, row);
    profile.admitted.then(|| Waiting {
        run: row.view.id.clone(),
        profile,
        order: row.order,
        min_workers: row.min_workers,
        max_workers: row.max_workers,
        exclusive: row.view.exclusive.clone(),
        held: paused,
    })
}

/// Who holds what and who waits, from the open runs of the ledger.
pub fn turn<'a>(conn: &Connection, config: &'a Config, host: &'a HostSample, mut outside: Outside) -> Result<Turn<'a>, String> {
    let paused = store::pause(conn).is_some();
    let mut running = Vec::new();
    let mut queue = Vec::new();
    for row in store::open_runs(conn)? {
        // What another system reports is on the record only: it neither waits here nor holds room here.
        if row.view.kind != RunKind::Supervised {
            continue;
        }
        if row.view.state.is_waiting() {
            queue.extend(waiting(config, &row, paused));
        } else {
            running.extend(held(conn, config, &row, host.at));
        }
    }
    (outside.resources_mb, outside.resources_disk_mb, outside.resources_tmpfs_mb) = resources_promised(conn);
    Ok(Turn { host, config, running, queue, outside, slots: config.slots_for(host.cores, host.total_mb), now: now() })
}

/// Writes what a decision means for a waiting run. True when the run is now admitted. `machine` is
/// what the decision saw, and goes on the record of a run that starts.
fn apply(conn: &Connection, config: &Config, row: &RunRow, decision: &Decision, machine: &forjen_contract::run::HostReading) -> Result<bool, String> {
    let id = row.view.id.as_str();
    let waiting = "ended IS NULL AND state IN ('requested', 'queued', 'held')";
    match decision {
        Decision::Start(workers) => {
            let memory = profile_of(config, row).reservation_mb(*workers) as i64;
            let fields: [(&str, &dyn ToSql); 5] =
                [("state", &"admitted"), ("admitted", &now()), ("workers", workers), ("memory_mb", &memory), ("reason", &"")];
            let admitted = store::update(conn, id, waiting, &fields)?;
            if admitted {
                store::event(conn, id, "admitted", serde_json::json!({ "workers": workers, "memory_mb": memory, "host": machine }))?;
            }
            Ok(admitted)
        }
        Decision::Wait(reason) => {
            let state = if reason.contains("paused by the operator") { "held" } else { "queued" };
            if row.view.reason != *reason || row.view.state.as_str() != state {
                store::update(conn, id, waiting, &[("state", &state), ("reason", reason)])?;
                store::event(conn, id, "waiting", serde_json::json!({ "reason": reason }))?;
            }
            Ok(false)
        }
        Decision::Reject(_) => Ok(false),
    }
}

/// One admission attempt for `me`. Looks first without the write lock; takes it only when the answer
/// changes something, and decides again inside it.
pub fn attempt(store: &mut Store, config: &Config, host: &HostSample, outside: Outside, me: &str) -> Result<Decision, String> {
    let Some(row) = store::get(store.conn(), me)? else {
        return Err(format!("run {me} is not in the ledger"));
    };
    if !row.view.state.is_waiting() {
        return Ok(Decision::Wait(row.view.reason));
    }
    let glance = turn(store.conn(), config, host, outside)?.decide(me);
    if matches!(&glance, Decision::Wait(reason) if *reason == row.view.reason) || matches!(glance, Decision::Reject(_)) {
        return Ok(glance);
    }
    let asked = std::time::Instant::now();
    store.atomically(|conn| {
        // The ledger may have been busy for seconds: what was measured before the wait is not now.
        if asked.elapsed().as_secs_f64() > SAMPLE_TTL {
            return Ok(Decision::Wait(row.view.reason.clone()));
        }
        let Some(row) = store::get(conn, me)? else {
            return Err(format!("run {me} left the ledger"));
        };
        let turn = turn(conn, config, host, outside)?;
        let decision = turn.decide(me);
        apply(conn, config, &row, &decision, &host.reading(Some(turn.running.len() as u32)))?;
        Ok(decision)
    })
}

/// What this engine holds, for another engine of the machine to count.
pub fn reservations(conn: &Connection, config: &Config) -> Result<Reservations, String> {
    // Memory another engine must leave alone: what processes and tmpfs are still promised here.
    let (memory, _, tmpfs) = resources_promised(conn);
    let mut answer = Reservations { schema: 1, reserved_mb: memory + tmpfs, workers: 0 };
    for row in store::open_runs(conn)?.into_iter().filter(|row| row.view.kind == RunKind::Supervised) {
        if let Some(held) = held(conn, config, &row, f64::MAX) {
            answer.reserved_mb += held.memory_mb.saturating_sub(held.occupied_mb) + held.tmpfs_mb;
            answer.workers += held.workers;
        }
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::RunRow;

    const GIB: u64 = 1024;

    fn host() -> HostSample {
        HostSample {
            at: now(),
            cores: 16,
            load1: Some(1.0),
            total_mb: Some(64 * GIB),
            available_mb: Some(40 * GIB),
            swap_used_mb: Some(0),
            disk_free_mb: Some(50 * GIB),
            ..HostSample::default()
        }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        (dir, store)
    }

    fn ask(store: &Store, id: &str, profile: &str, order: f64) {
        let mut row = RunRow::new(id, "h", "t", profile);
        row.order = order;
        store::insert(store.conn(), &row).unwrap();
    }

    fn state(store: &Store, id: &str) -> (RunState, Option<u32>, Option<u64>) {
        let view = store::get(store.conn(), id).unwrap().unwrap().view;
        (view.state, view.workers, view.memory_mb)
    }

    #[test]
    fn the_last_room_goes_to_one_run_and_the_next_waits_for_it() {
        let (_dir, mut store) = store();
        let config = Config { slots: Some(1), ..Config::default() };
        let host = host();
        ask(&store, "first", "heavy", 100.0);
        ask(&store, "second", "heavy", 200.0);
        assert_eq!(
            attempt(&mut store, &config, &host, Outside::default(), "second").unwrap(),
            Decision::Wait("waiting for job first, which is ahead in the queue".into())
        );
        assert_eq!(state(&store, "second").0, RunState::Queued);
        assert_eq!(attempt(&mut store, &config, &host, Outside::default(), "first").unwrap(), Decision::Start(4));
        assert_eq!(state(&store, "first"), (RunState::Admitted, Some(4), Some(4096)));
        assert_eq!(attempt(&mut store, &config, &host, Outside::default(), "second").unwrap(), Decision::Wait("heavy slots are reserved".into()));
        assert_eq!(
            attempt(&mut store, &config, &host, Outside::default(), "first").unwrap(),
            Decision::Wait(String::new()),
            "an admitted run is not admitted twice"
        );
        let kinds: Vec<String> = store::events(store.conn(), "second").unwrap().into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, ["waiting", "waiting"], "one event per change of reason, not per poll");
        let ending = store::Ending { state: RunState::Passed, class: None, exit_code: Some(0), signal: None, reason: "" };
        store::finish(store.conn(), "first", &ending).unwrap();
        assert_eq!(attempt(&mut store, &config, &host, Outside::default(), "second").unwrap(), Decision::Start(4));
    }

    #[test]
    fn what_another_system_runs_is_neither_ahead_in_this_queue_nor_in_its_room() {
        let (_dir, mut store) = store();
        let config = Config { slots: Some(1), ..Config::default() };
        // Rows of another kind that are open, whatever state they claim, asked before the real run.
        for (id, state) in [("elsewhere-running", "running"), ("elsewhere-queued", "queued")] {
            let mut row = RunRow::new(id, "h", "deploy", "heavy");
            row.view.kind = RunKind::Observed;
            row.order = 1.0;
            store::insert(store.conn(), &row).unwrap();
            store::update(store.conn(), id, "", &[("state", &state), ("workers", &4), ("memory_mb", &4096)]).unwrap();
        }
        ask(&store, "ours", "heavy", 100.0);
        assert_eq!(attempt(&mut store, &config, &host(), Outside::default(), "ours").unwrap(), Decision::Start(4));
        assert_eq!(reservations(store.conn(), &config).unwrap().workers, 4, "only what this engine admitted is what it holds");
    }

    #[test]
    fn what_a_run_took_after_the_machine_was_measured_is_not_counted_as_free_twice() {
        let (_dir, store) = store();
        let config = Config::default();
        ask(&store, "running", "heavy", 1.0);
        store::update(store.conn(), "running", "", &[("state", &"running"), ("workers", &4), ("memory_mb", &4096)]).unwrap();
        let measured = host();
        let sample = |at: f64, rss: u64| forjen_contract::run::Sample { at, rss_mb: Some(rss), ..Default::default() };
        store::add_sample(store.conn(), "running", &sample(measured.at - 1.0, 500)).unwrap();
        // It grew by 3 GiB after the machine was measured: that figure still has those 3 GiB as available.
        store::add_sample(store.conn(), "running", &sample(measured.at + 0.5, 3500)).unwrap();
        let seen = turn(store.conn(), &config, &measured, Outside::default()).unwrap();
        assert_eq!(seen.running[0].occupied_mb, 500, "the run as it was when the machine was measured");
        let later = HostSample { at: measured.at + 1.0, ..measured.clone() };
        assert_eq!(turn(store.conn(), &config, &later, Outside::default()).unwrap().running[0].occupied_mb, 3500);
        // A run nobody measured before the machine was: everything it reserved is still promised.
        let earlier = HostSample { at: measured.at - 5.0, ..measured };
        assert_eq!(turn(store.conn(), &config, &earlier, Outside::default()).unwrap().running[0].occupied_mb, 0);
    }

    #[test]
    fn what_a_run_and_a_resource_hold_is_what_the_next_one_cannot_have() {
        let (_dir, mut store) = store();
        let config = Config { slots: Some(4), ..Config::default() };
        let tight = HostSample { available_mb: Some(13 * GIB), ..host() };
        ask(&store, "suite", "heavy", 100.0);
        assert_eq!(attempt(&mut store, &config, &tight, Outside::default(), "suite").unwrap(), Decision::Start(4));
        assert_eq!(reservations(store.conn(), &config).unwrap(), Reservations { schema: 1, reserved_mb: 4096, workers: 4 });
        let db = forjen_contract::run::ResourceView {
            id: "res".into(),
            run: "suite".into(),
            kind: "database".into(),
            name: "scratch".into(),
            state: "held".into(),
            memory_mb: 2 * GIB,
            disk_mb: 0,
            tmpfs_mb: 0,
            created: now(),
            released: None,
            used: forjen_contract::run::Used::default(),
            note: String::new(),
        };
        store::add_resource(store.conn(), &db, "token").unwrap();
        ask(&store, "next", "heavy", 200.0);
        // 13 available - 4 promised to the suite - 2 to its database = 7: the floor (4) plus 4 do not fit.
        assert_eq!(
            attempt(&mut store, &config, &tight, Outside::default(), "next").unwrap(),
            Decision::Wait("host memory headroom is below the job reservation".into())
        );
        // The suite ends but leaves the database behind: it still counts, which is the point.
        let ending = store::Ending { state: RunState::Failed, class: None, exit_code: Some(1), signal: None, reason: "" };
        store::finish(store.conn(), "suite", &ending).unwrap();
        assert_eq!(reservations(store.conn(), &config).unwrap().reserved_mb, 2 * GIB);
        assert_eq!(attempt(&mut store, &config, &tight, Outside::default(), "next").unwrap(), Decision::Start(4));
        store::set_resource(store.conn(), "res", "released", true, forjen_contract::run::Used::default(), "").unwrap();
        assert_eq!(reservations(store.conn(), &config).unwrap().reserved_mb, 4096, "only the run that is now admitted");
    }

    #[test]
    fn a_pause_holds_the_queue_and_light_work_never_queues() {
        let (_dir, mut store) = store();
        let config = Config::default();
        let host = host();
        ask(&store, "heavy1", "heavy", 100.0);
        ask(&store, "light1", "light", 50.0);
        let pause = forjen_contract::run::Pause { since: now(), until: now() + 60.0, actor: "ana".into() };
        store::set_pause(store.conn(), Some(&pause)).unwrap();
        assert_eq!(
            attempt(&mut store, &config, &host, Outside::default(), "heavy1").unwrap(),
            Decision::Wait("new admissions are paused by the operator".into())
        );
        assert_eq!(state(&store, "heavy1").0, RunState::Held);
        store::set_pause(store.conn(), None).unwrap();
        assert_eq!(
            attempt(&mut store, &config, &host, Outside::default(), "heavy1").unwrap(),
            Decision::Start(4),
            "the light run ahead of it is not in the queue"
        );
    }

    #[test]
    fn the_machine_is_measured_once_for_everyone_and_cpu_use_comes_from_two_readings() {
        let (dir, store) = store();
        let first = fresh_host(store.conn(), dir.path(), &real_machine()).unwrap();
        assert!(first.cores >= 1 && first.total_mb.is_some(), "{first:?}");
        let again = fresh_host(store.conn(), dir.path(), &real_machine()).unwrap();
        assert_eq!(again.at, first.at, "a fresh sample is shared, not taken again");
        // The ledger keeps the sample as JSON: a time must come back from JSON as it went in, to the
        // last digit, or the comparison above fails once in a while.
        for at in [1796704826.5673585_f64, 1796704826.5673583, 0.1 + 0.2, 1e-7, 1e15 + 0.3] {
            let read: f64 = serde_json::from_str(&serde_json::to_string(&at).unwrap()).unwrap();
            assert_eq!(read.to_bits(), at.to_bits(), "{at}");
        }
        let old = HostSample {
            at: now() - 2.0,
            cpu_ticks: first.cpu_ticks.clone().map(|mut ticks| {
                ticks.total = ticks.total.saturating_sub(1000);
                ticks.idle = ticks.idle.saturating_sub(500);
                ticks
            }),
            ..first.clone()
        };
        store::put_host_sample(store.conn(), &old).unwrap();
        let measured = fresh_host(store.conn(), dir.path(), &real_machine()).unwrap();
        assert!(measured.at > old.at);
        assert_eq!(measured.cpu_busy.is_some(), measured.cpu_ticks.is_some(), "known exactly when the platform has the counter");
    }

    #[test]
    fn another_engine_is_counted_and_a_silent_one_is_not_taken_for_idle() {
        let (_dir, store) = store();
        let peer =
            |name: &str, script: &str| crate::config::Peer { name: name.into(), reservations: vec!["/bin/sh".into(), "-c".into(), script.into()] };
        let config = Config { peers: vec![peer("legacy", r#"echo '{"schema":1,"reserved_mb":3000,"workers":4}'"#)], ..Config::default() };
        let outside = peers(store.conn(), &config);
        assert_eq!((outside.peers_mb, outside.peer_workers, outside.silent_peer), (3000, 4, false));
        store::set_meta(store.conn(), "peers", "{}").unwrap();
        let broken = Config { peers: vec![peer("legacy", "exit 1"), peer("other", "echo not-json")], ..Config::default() };
        assert!(peers(store.conn(), &broken).silent_peer);
        assert_eq!(peers(store.conn(), &Config::default()), Outside::default());
    }

    #[test]
    fn a_kill_for_memory_is_known_to_every_admission_from_the_moment_it_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let kills = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(4));
        let counter = kills.clone();
        let machine: Sampler = std::sync::Arc::new(move |_| HostSample {
            at: now(),
            boot: "boot-1".into(),
            oom_kills: Some(counter.load(std::sync::atomic::Ordering::Relaxed)),
            ..HostSample::default()
        });
        assert_eq!(measured_now(store.conn(), dir.path(), &machine).unwrap().oom_seen_at, None, "a count nobody saw rise dates nothing");
        // The count rises between two measurements: it is dated at the second.
        kills.store(5, std::sync::atomic::Ordering::Relaxed);
        let seen = measured_now(store.conn(), dir.path(), &machine).unwrap();
        assert_eq!(seen.oom_seen_at, Some(seen.at));
        assert_eq!(store::incidents(store.conn(), "kind = 'oom-kill-seen'", &[]).unwrap().len(), 1);
        // A supervisor that saw a kill says so at once, and a sample that is still fresh carries it.
        note_oom_kill(store.conn(), "boot-1", seen.at + 1.0);
        assert_eq!(fresh_host(store.conn(), dir.path(), &machine).unwrap().oom_seen_at, Some(seen.at + 1.0));
        note_oom_kill(store.conn(), "another-boot", seen.at + 2.0);
        assert_eq!(fresh_host(store.conn(), dir.path(), &machine).unwrap().oom_seen_at, None, "a kill of another boot says nothing about this one");
    }
}
