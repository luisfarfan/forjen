//! What an operator asks of the queue, and the picture of the machine other tools read.
//!
//! An operation carries an identifier chosen by whoever asks. Asking twice with the same identifier
//! does it once and answers the same both times, so a panel may retry without fear. Every operation,
//! applied or refused, stays on the record with who asked.

use std::collections::BTreeMap;
use std::path::Path;

use forjen_contract::run::{Admits, Capacity, HostView, Operation, Pause, QueueView, RunKind, RunState, Snapshot};
use rusqlite::{Connection, params};
use serde_json::Value;

use crate::admit::{self, Ask, Decision, PRIORITY_STEP};
use crate::authority::Authority;
use crate::config::Config;
use crate::host::HostSample;
use crate::store::{self, RunRow, Store};
use crate::sys::{hostname, is_id, now};
use crate::{ledger, queue, reconcile};

pub struct Ask_<'a> {
    pub id: &'a str,
    pub action: &'a str,
    pub target: &'a str,
    pub params: Value,
    pub actor: &'a str,
}

type Refusal = (&'static str, String);

fn refuse<T>(code: &'static str, message: impl Into<String>) -> Result<T, Refusal> {
    Err((code, message.into()))
}

fn target(conn: &Connection, prefix: &str) -> Result<RunRow, Refusal> {
    let id = store::resolve(conn, prefix).map_err(|why| ("unknown", why))?;
    match store::get(conn, &id) {
        Ok(Some(row)) if row.view.ended.is_some() => refuse("ended", format!("run {} already ended as {}", admit::short(&id), row.view.state)),
        Ok(Some(row)) => Ok(row),
        _ => refuse("unknown", format!("run {prefix} is not in the ledger")),
    }
}

fn waiting(row: RunRow) -> Result<RunRow, Refusal> {
    if row.view.state.is_waiting() { Ok(row) } else { refuse("started", format!("run {} is already {}", admit::short(&row.view.id), row.view.state)) }
}

fn going(row: RunRow) -> Result<RunRow, Refusal> {
    match row.view.state {
        RunState::Running | RunState::Suspended => Ok(row),
        state => refuse("waiting", format!("run {} is {state}: only a running run is held or let go", admit::short(&row.view.id))),
    }
}

fn set(conn: &Connection, row: &RunRow, column: &str, value: i64, event: &str) -> Result<String, Refusal> {
    let changed = conn.execute(&format!("UPDATE runs SET {column} = ?1 WHERE id = ?2 AND ended IS NULL"), params![value, row.view.id]);
    if !matches!(changed, Ok(1)) {
        return refuse("gone", "the run ended meanwhile");
    }
    let _ = store::event(conn, &row.view.id, event, Value::Null);
    Ok(row.view.id.clone())
}

fn minutes(params: &Value) -> Result<f64, Refusal> {
    match params.get("minutes").and_then(Value::as_f64) {
        Some(minutes) if (1.0..=120.0).contains(&minutes) => Ok(minutes),
        _ => refuse("invalid", "a pause lasts from 1 to 120 minutes: it ends by itself, so a forgotten pause cannot hold the machine"),
    }
}

/// Applies one action. The words it returns are what the operator reads.
fn apply(conn: &Connection, ask: &Ask_<'_>, boot: &str) -> Result<(String, String), Refusal> {
    let alive = |row: RunRow| {
        if reconcile::supervised(&row, boot) { Ok(row) } else { refuse("orphan", "its supervisor is gone: `forjen engine reconcile` closes it") }
    };
    match ask.action {
        "cancel" => {
            let id = set(conn, &alive(target(conn, ask.target)?)?, "cancel", 1, "cancel-requested")?;
            Ok((id, "its supervisor will stop it and close it as cancelled".into()))
        }
        "withdraw" => {
            let id = set(conn, &alive(waiting(target(conn, ask.target)?)?)?, "cancel", 2, "withdraw-requested")?;
            Ok((id, "it leaves the queue without having run".into()))
        }
        "suspend" => Ok((
            set(conn, &alive(going(target(conn, ask.target)?)?)?, "suspend", 1, "suspend-requested")?,
            "its processes stop in place and keep their memory".into(),
        )),
        "continue" => Ok((set(conn, &alive(going(target(conn, ask.target)?)?)?, "suspend", 0, "continue-requested")?, "its processes go on".into())),
        "priority" => {
            let row = waiting(target(conn, ask.target)?)?;
            let level = ask.params.get("level").and_then(Value::as_i64).filter(|level| (-1..=2).contains(level));
            let Some(level) = level else {
                return refuse("invalid", "a priority is a level from -1 (after everything) to 2 (before everything)");
            };
            let order = row.view.requested - level as f64 * PRIORITY_STEP;
            let _ = conn.execute("UPDATE runs SET priority = ?1, order_key = ?2 WHERE id = ?3 AND ended IS NULL", params![level, order, row.view.id]);
            let _ = store::event(conn, &row.view.id, "priority", serde_json::json!({ "level": level }));
            Ok((row.view.id, format!("it now waits at priority {level}")))
        }
        "pause" => {
            let until = now() + minutes(&ask.params)? * 60.0;
            store::set_pause(conn, Some(&Pause { since: now(), until, actor: ask.actor.into() })).map_err(|why| ("invalid", why))?;
            Ok((String::new(), "no new run is admitted until the pause ends; what is running goes on".into()))
        }
        "resume" => {
            store::set_pause(conn, None).map_err(|why| ("invalid", why))?;
            Ok((String::new(), "admissions go on".into()))
        }
        other => refuse("invalid", format!("`{other}` is not an operation: cancel, withdraw, suspend, continue, priority, pause, resume")),
    }
}

fn read_operation(row: &rusqlite::Row<'_>) -> rusqlite::Result<Operation> {
    let params: String = row.get("params")?;
    Ok(Operation {
        id: row.get("id")?,
        action: row.get("action")?,
        target: row.get("target")?,
        params: serde_json::from_str(&params).unwrap_or_default(),
        actor: row.get("actor")?,
        requested: row.get("requested")?,
        state: row.get("state")?,
        code: row.get("code")?,
        message: row.get("message")?,
    })
}

pub fn operations(conn: &Connection, limit: u32) -> Vec<Operation> {
    let Ok(mut statement) = conn.prepare("SELECT * FROM operations ORDER BY requested DESC LIMIT ?1") else {
        return Vec::new();
    };
    statement.query_map([limit], read_operation).map(|rows| rows.flatten().collect()).unwrap_or_default()
}

/// Does what an operator asks, once per identifier.
pub fn operate(store: &mut Store, ask: &Ask_<'_>) -> Result<Operation, String> {
    if !is_id(ask.id) {
        return Err("an operation needs an identifier of 32 hexadecimal characters, chosen by whoever asks".into());
    }
    let boot = crate::host::boot_id();
    store.atomically(|conn| {
        let before = conn.query_row("SELECT * FROM operations WHERE id = ?1", [ask.id], read_operation).ok();
        if let Some(mut done) = before {
            if done.action != ask.action || (!ask.target.is_empty() && !done.target.starts_with(ask.target)) {
                done.state = "rejected".into();
                done.code = "conflict".into();
                done.message = "this identifier was already used for a different operation".into();
            }
            return Ok(done);
        }
        let (state, target, code, message) = match apply(conn, ask, &boot) {
            Ok((target, message)) => ("applied", target, "", message),
            Err((code, message)) => ("rejected", ask.target.to_string(), code, message),
        };
        let operation = Operation {
            id: ask.id.into(),
            action: ask.action.into(),
            target,
            params: ask.params.clone(),
            actor: ask.actor.into(),
            requested: now(),
            state: state.into(),
            code: code.into(),
            message,
        };
        conn.execute(
            "INSERT INTO operations (id, action, target, params, actor, requested, state, code, message) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                operation.id,
                operation.action,
                operation.target,
                operation.params.to_string(),
                operation.actor,
                operation.requested,
                operation.state,
                operation.code,
                operation.message
            ],
        )
        .map_err(|e| format!("ledger: {e}"))?;
        Ok(operation)
    })
}

pub fn host_view(sample: &HostSample) -> HostView {
    HostView {
        id: hostname(),
        platform: std::env::consts::OS.into(),
        cores: sample.cores,
        load1: sample.load1,
        cpu_busy: sample.cpu_busy,
        total_mb: sample.total_mb,
        available_mb: sample.available_mb,
        swap_used_mb: sample.swap_used_mb,
        disk_free_mb: sample.disk_free_mb,
        pressure: sample.pressure,
        shared_mb: sample.shared_mb,
        oom_kills: sample.oom_kills,
        limited_by: sample.limited_by.clone(),
        unknown: sample.unknown.clone(),
    }
}

/// What admission holds and what it would answer each profile right now.
fn capacity(conn: &Connection, config: &Config, host: &HostSample) -> Result<Capacity, String> {
    let outside = queue::peers_seen(conn);
    let turn = queue::turn(conn, config, host, outside)?;
    let background = turn.running.iter().filter(|held| !held.interactive).count() as u32;
    let paused = store::pause(conn).is_some();
    let mut admits = BTreeMap::new();
    for name in config.profile_names() {
        let Some(profile) = config.profile(&name).filter(|profile| profile.admitted) else {
            continue;
        };
        let answer =
            match admit::capacity(host, config, &turn.running, turn.outside, &Ask { profile: &profile, min_workers: None, max_workers: None }) {
                _ if paused => Admits { workers: 0, reason: "new admissions are paused by the operator".into() },
                Decision::Start(_) if !profile.interactive && background >= turn.slots => {
                    Admits { workers: 0, reason: "heavy slots are reserved".into() }
                }
                Decision::Start(workers) => Admits { workers, reason: String::new() },
                Decision::Wait(reason) | Decision::Reject(reason) => Admits { workers: 0, reason },
            };
        admits.insert(name, answer);
    }
    Ok(Capacity {
        slots_used: background,
        slots_total: turn.slots,
        interactive_used: turn.running.iter().filter(|held| held.interactive).map(|held| held.workers).sum(),
        interactive_total: (host.cores / 4).clamp(1, 4),
        workers: turn.running.iter().map(|held| held.workers).sum(),
        reserved_mb: turn.running.iter().map(|held| held.memory_mb.saturating_sub(held.occupied_mb)).sum(),
        resources_mb: turn.outside.resources_mb + turn.outside.resources_tmpfs_mb,
        disk_promised_mb: turn.running.iter().map(|held| held.disk_mb).sum::<u64>() + turn.outside.resources_disk_mb,
        tmpfs_promised_mb: turn.running.iter().map(|held| held.tmpfs_mb).sum::<u64>() + turn.outside.resources_tmpfs_mb,
        peers_mb: turn.outside.peers_mb,
        exclusive: turn.running.iter().filter(|held| !held.exclusive.is_empty()).map(|held| (held.exclusive.clone(), held.run.clone())).collect(),
        admits,
    })
}

/// The whole queue of this machine, read without changing anything on it.
pub fn snapshot(queue: &Authority, config: &Config, history: u32) -> Result<Snapshot, String> {
    let home = queue.dir.as_path();
    let mut picture = Snapshot {
        queue: QueueView { dir: home.to_string_lossy().into_owned(), scope: queue.scope.as_str().into(), foreign: Vec::new() },
        schema: 1,
        tool: format!("forjen {}", env!("CARGO_PKG_VERSION")),
        captured: now(),
        role: config.role.clone(),
        ledger: false,
        host: HostView::default(),
        capacity: Capacity::default(),
        pause: None,
        active: Vec::new(),
        recent: Vec::new(),
        resources: Vec::new(),
        operations: Vec::new(),
        remotes: config.remotes.keys().cloned().collect(),
    };
    let Some(store) = Store::read_only(home)? else {
        let sample = crate::host::sample(if home.exists() { home } else { Path::new("/") });
        picture.host = host_view(&sample);
        return Ok(picture);
    };
    let conn = store.conn();
    let sample = queue::seen_host(conn, home);
    let boot = crate::host::boot_id();
    picture.ledger = true;
    picture.queue.foreign = queue::foreign_seen(conn);
    picture.host = host_view(&sample);
    picture.capacity = capacity(conn, config, &sample)?;
    picture.pause = store::pause(conn);
    let mut position = 0;
    for row in store::open_runs(conn)? {
        let mut view = row.view.clone();
        // A run another system reported is supervised there and queues there, not here: it has no
        // supervisor to lose and holds no place in this queue.
        if view.kind == RunKind::Supervised {
            position += 1;
            view.supervised = Some(reconcile::supervised(&row, &boot));
            view.position = view.state.is_waiting().then_some(position);
        }
        picture.active.push(view);
    }
    picture.recent =
        ledger::list(conn, &ledger::Filter { limit: history, ..ledger::Filter::default() })?.into_iter().filter(|run| run.ended.is_some()).collect();
    picture.resources = store::resources(conn, "released IS NULL", &[])?.into_iter().map(|(view, _)| view).collect();
    picture.operations = operations(conn, 20);
    Ok(picture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procs;

    const OP: &str = "0123456789abcdef0123456789abcde";

    fn setup() -> (tempfile::TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        let store = Store::open(home.path()).unwrap();
        (home, store)
    }

    /// A run supervised by this very test process.
    fn mine(store: &Store, id: &str, state: &str) {
        let mut row = RunRow::new(id, "h", "suite", "heavy");
        row.supervisor = std::process::id() as i32;
        row.supervisor_identity = procs::identity(row.supervisor).unwrap();
        row.boot = crate::host::boot_id();
        store::insert(store.conn(), &row).unwrap();
        store::update(store.conn(), id, "", &[("state", &state), ("memory_mb", &4096), ("workers", &4)]).unwrap();
    }

    fn ask<'a>(n: u32, action: &'a str, target: &'a str, params: Value) -> (String, &'a str, &'a str, Value) {
        (format!("{OP}{n:x}"), action, target, params)
    }

    fn run(store: &mut Store, (id, action, target, params): (String, &str, &str, Value)) -> Operation {
        operate(store, &Ask_ { id: &id, action, target, params, actor: "ana" }).unwrap()
    }

    fn row(store: &Store, id: &str) -> RunRow {
        store::get(store.conn(), id).unwrap().unwrap()
    }

    #[test]
    fn an_operation_is_applied_once_and_answers_the_same_when_asked_again() {
        let (_home, mut store) = setup();
        mine(&store, "aaaa0001", "running");
        let first = run(&mut store, ask(1, "cancel", "aaaa", Value::Null));
        assert_eq!((first.state.as_str(), first.target.as_str(), first.actor.as_str()), ("applied", "aaaa0001", "ana"));
        assert_eq!(row(&store, "aaaa0001").cancel, 1);
        store.conn().execute("UPDATE runs SET cancel = 0", []).unwrap();
        let again = run(&mut store, ask(1, "cancel", "aaaa", Value::Null));
        assert_eq!(again, first);
        assert_eq!(row(&store, "aaaa0001").cancel, 0, "the second ask did nothing new");
        let other = run(&mut store, ask(1, "suspend", "aaaa", Value::Null));
        assert_eq!((other.state.as_str(), other.code.as_str()), ("rejected", "conflict"));
        assert!(operate(&mut store, &Ask_ { id: "short", action: "resume", target: "", params: Value::Null, actor: "ana" }).is_err());
        assert_eq!(operations(store.conn(), 10).len(), 1);
    }

    #[test]
    fn each_operation_applies_only_to_the_state_it_makes_sense_for() {
        let (_home, mut store) = setup();
        mine(&store, "aaaa0001", "running");
        mine(&store, "bbbb0002", "queued");
        let code = |op: Operation| (op.state, op.code);
        let refused = |code: &str| ("rejected".to_string(), code.to_string());
        assert_eq!(code(run(&mut store, ask(1, "withdraw", "aaaa", Value::Null))), refused("started"));
        assert_eq!(code(run(&mut store, ask(2, "suspend", "bbbb", Value::Null))), refused("waiting"));
        assert_eq!(code(run(&mut store, ask(3, "cancel", "cccc", Value::Null))), refused("unknown"));
        assert_eq!(code(run(&mut store, ask(4, "priority", "bbbb", serde_json::json!({ "level": 9 })))), refused("invalid"));
        assert_eq!(code(run(&mut store, ask(5, "pause", "", serde_json::json!({ "minutes": 600 })))), refused("invalid"));
        assert_eq!(code(run(&mut store, ask(6, "explode", "", Value::Null))), refused("invalid"));
        assert_eq!(run(&mut store, ask(7, "withdraw", "bbbb", Value::Null)).state, "applied");
        assert_eq!(row(&store, "bbbb0002").cancel, 2);
        assert_eq!(run(&mut store, ask(8, "suspend", "aaaa", Value::Null)).state, "applied");
        assert!(row(&store, "aaaa0001").suspend);
        assert_eq!(run(&mut store, ask(9, "continue", "aaaa", Value::Null)).state, "applied");
        assert!(!row(&store, "aaaa0001").suspend);
        let ending = store::Ending { state: RunState::Passed, class: None, exit_code: Some(0), signal: None, reason: "" };
        store::finish(store.conn(), "aaaa0001", &ending).unwrap();
        assert_eq!(code(run(&mut store, ask(10, "cancel", "aaaa", Value::Null))), refused("ended"));
    }

    #[test]
    fn a_run_whose_supervisor_is_gone_cannot_be_ordered_about() {
        let (_home, mut store) = setup();
        let mut dead = RunRow::new("dddd0001", "h", "suite", "heavy");
        dead.supervisor = 2_000_000_000;
        dead.supervisor_identity = "never".into();
        store::insert(store.conn(), &dead).unwrap();
        let answer = run(&mut store, ask(1, "cancel", "dddd", Value::Null));
        assert_eq!((answer.state.as_str(), answer.code.as_str()), ("rejected", "orphan"));
    }

    #[test]
    fn priority_moves_a_waiting_run_and_a_pause_ends_by_itself() {
        let (_home, mut store) = setup();
        mine(&store, "aaaa0001", "queued");
        let before = row(&store, "aaaa0001").order;
        assert_eq!(run(&mut store, ask(1, "priority", "aaaa", serde_json::json!({ "level": 2 }))).state, "applied");
        let after = row(&store, "aaaa0001");
        assert_eq!((after.view.priority, after.order), (2, before - 2.0 * PRIORITY_STEP));
        assert_eq!(run(&mut store, ask(2, "pause", "", serde_json::json!({ "minutes": 5 }))).state, "applied");
        let pause = store::pause(store.conn()).unwrap();
        assert!((pause.until - pause.since - 300.0).abs() < 1.0 && pause.actor == "ana");
        assert_eq!(run(&mut store, ask(3, "resume", "", Value::Null)).state, "applied");
        assert!(store::pause(store.conn()).is_none());
    }

    #[test]
    fn the_snapshot_reads_everything_and_writes_nothing() {
        let (home, mut store) = setup();
        let empty = tempfile::tempdir().unwrap();
        let queue = |dir: &Path| Authority { dir: dir.to_path_buf(), scope: crate::authority::Scope::User };
        let none = snapshot(&queue(empty.path()), &Config::default(), 5).unwrap();
        assert!(!none.ledger && none.host.cores >= 1 && none.active.is_empty());
        assert_eq!(std::fs::read_dir(empty.path()).unwrap().count(), 0);

        mine(&store, "aaaa0001", "running");
        mine(&store, "bbbb0002", "queued");
        store::update(store.conn(), "aaaa0001", "", &[("exclusive", &"suite")]).unwrap();
        let job = forjen_contract::run::ExternalRun {
            source: "ci".into(),
            source_id: "run-9/job-1".into(),
            label: "deploy".into(),
            state: RunState::Running,
            class: None,
            reason: String::new(),
            exit_code: None,
            requested: 1.0,
            started: Some(2.0),
            ended: None,
            code: Default::default(),
            requester: Default::default(),
            parent: None,
        };
        let observed = crate::ledger::observe(store.conn(), "ci", &job).unwrap();
        run(&mut store, ask(1, "pause", "", serde_json::json!({ "minutes": 5 })));
        drop(store);
        let before = std::fs::read(home.path().join(store::FILE)).unwrap();
        let picture = snapshot(&queue(home.path()), &Config { slots: Some(1), ..Config::default() }, 5).unwrap();
        assert_eq!((picture.queue.dir.as_str(), picture.queue.scope.as_str()), (home.path().to_str().unwrap(), "user"));
        assert_eq!(std::fs::read(home.path().join(store::FILE)).unwrap(), before, "looking changes nothing");
        assert!(picture.ledger && picture.pause.is_some());
        assert_eq!(
            picture.active.iter().filter(|run| run.id != observed).map(|run| (run.id.as_str(), run.supervised, run.position)).collect::<Vec<_>>(),
            [("aaaa0001", Some(true), None), ("bbbb0002", Some(true), Some(2))]
        );
        // A job a pipeline reports as running is open here, and nobody's orphan: doctor must not send
        // `engine reconcile` after it, which never closes it.
        let job = picture.active.iter().find(|run| run.id == observed).expect("the observed run is open");
        assert_eq!((job.kind, job.supervised), (RunKind::Observed, None));
        assert_eq!(
            (picture.capacity.slots_used, picture.capacity.slots_total, picture.capacity.workers, picture.capacity.reserved_mb),
            (1, 1, 4, 4096)
        );
        assert_eq!(picture.capacity.exclusive["suite"], "aaaa0001");
        assert_eq!(picture.capacity.admits["heavy"], Admits { workers: 0, reason: "new admissions are paused by the operator".into() });
        assert!(!picture.capacity.admits.contains_key("light"));
        assert_eq!(picture.operations.len(), 1);
        let text = serde_json::to_value(&picture).unwrap();
        assert_eq!(text["schema"], 1);
    }
}
