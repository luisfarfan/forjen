//! Reading the history: listing runs, everything about one, why it ended as it did, moving history
//! between machines, recording what other systems report, and retention.
//!
//! Each machine's ledger is the truth about what ran on it. `export` writes runs as lines of JSON and
//! `import` merges such lines into another ledger, where they keep the name of the machine they came
//! from: collecting every machine's export into one place gives the whole history without any machine
//! depending on another to run.

use std::io::{BufRead, Write};
use std::path::Path;

use forjen_contract::run::{
    Cleanup, Event, Explanation, ExternalRun, FailureClass, HostReading, Incident, Neighbour, ResourceView, RunDetail, RunKind, RunState, RunView,
    Sample, Wait,
};
use rusqlite::Connection;
use rusqlite::types::ToSql;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::logs;
use crate::store::{self, Ending, RunRow, Store};
use crate::sys::{new_id, now, sha256_hex};

const DAY: f64 = 86_400.0;

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub repo: Option<String>,
    pub state: Option<RunState>,
    pub class: Option<FailureClass>,
    pub since: Option<f64>,
    pub parent: Option<String>,
    pub session: Option<String>,
    pub check: Option<String>,
    /// Only runs that are not final.
    pub open: bool,
    pub limit: u32,
    /// Only the runs after this place in the order of the list (older ones): see [`cursor_of`].
    pub after: Option<Cursor>,
}

/// A place in the list of runs, newest first: the run's request time and identifier.
#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    pub requested: f64,
    pub id: String,
}

/// The cursor after `run`, as `runs list` gives it: opaque to whoever reads it, exact for the ledger.
pub fn cursor_of(run: &RunView) -> String {
    format!("{:016x}.{}", run.requested.to_bits(), run.id)
}

/// Reads a cursor `cursor_of` wrote.
pub fn parse_cursor(text: &str) -> Result<Cursor, String> {
    let bad = || format!("`{text}` is not a cursor of `runs list`: give back the `next` of a list as it was printed");
    let (bits, id) = text.split_once('.').ok_or_else(bad)?;
    let bits = u64::from_str_radix(bits, 16).map_err(|_| bad())?;
    let requested = f64::from_bits(bits);
    let id_ok = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_hexdigit());
    if !requested.is_finite() || !id_ok {
        return Err(bad());
    }
    Ok(Cursor { requested, id: id.to_owned() })
}

/// The runs that match, newest first.
/// Per worktree (the path a run's code state names), the runs asked for since `since` and when the last
/// was: one grouped read, for views that need only how active each checkout is.
pub fn worktree_activity(conn: &Connection, since: f64) -> Result<Vec<(String, u32, f64)>, String> {
    let sql = "SELECT json_extract(code, '$.worktree') AS tree, count(*), max(requested) FROM runs \
               WHERE requested >= ?1 AND tree IS NOT NULL AND tree != '' GROUP BY tree";
    let mut statement = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows = statement.query_map([since], |row| Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?, row.get::<_, f64>(2)?)));
    rows.map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn list(conn: &Connection, filter: &Filter) -> Result<Vec<RunView>, String> {
    let state = filter.state.map(RunState::as_str);
    let class = filter.class.map(FailureClass::as_str);
    let limit = i64::from(if filter.limit == 0 { 50 } else { filter.limit });
    let wanted: [(&str, Option<&dyn ToSql>); 7] = [
        // A repository is named by its path or by the end of it.
        ("('/' || json_extract(code, '$.repo')) LIKE ('%/' || ltrim(?, '/'))", filter.repo.as_ref().map(|v| v as &dyn ToSql)),
        ("state = ?", state.as_ref().map(|v| v as &dyn ToSql)),
        ("class = ?", class.as_ref().map(|v| v as &dyn ToSql)),
        ("requested >= ?", filter.since.as_ref().map(|v| v as &dyn ToSql)),
        ("parent = ?", filter.parent.as_ref().map(|v| v as &dyn ToSql)),
        ("json_extract(requester, '$.session') = ?", filter.session.as_ref().map(|v| v as &dyn ToSql)),
        ("check_id = ?", filter.check.as_ref().map(|v| v as &dyn ToSql)),
    ];
    let mut conditions: Vec<&str> = vec!["1 = 1"];
    let mut values: Vec<&dyn ToSql> = Vec::new();
    for (condition, value) in wanted {
        if let Some(value) = value {
            conditions.push(condition);
            values.push(value);
        }
    }
    if filter.open {
        conditions.push("ended IS NULL");
    }
    // After the cursor in the order below (requested newest first, then id): a range on `requested`, so
    // the index on it is used however deep the page.
    if let Some(after) = &filter.after {
        conditions.push("requested <= ? AND NOT (requested = ? AND id <= ?)");
        values.extend([&after.requested as &dyn ToSql, &after.requested, &after.id]);
    }
    values.push(&limit);
    let condition = format!("{} ORDER BY requested DESC, id LIMIT ?", conditions.join(" AND "));
    Ok(store::select(conn, &condition, &values)?.into_iter().map(|row| row.view).collect())
}

fn resources_of(conn: &Connection, run: &str) -> Result<Vec<ResourceView>, String> {
    Ok(store::resources(conn, "run = ?1", &[&run])?.into_iter().map(|(view, _)| view).collect())
}

/// Everything the ledger holds about one run.
pub fn show(conn: &Connection, id: &str) -> Result<RunDetail, String> {
    let row = store::get(conn, id)?.ok_or_else(|| format!("run {id} is not in the ledger"))?;
    Ok(RunDetail {
        schema: 1,
        run: row.view,
        events: store::events(conn, id)?,
        samples: store::samples(conn, id)?,
        resources: resources_of(conn, id)?,
        incidents: store::incidents(conn, "run = ?1", &[&id])?,
        children: store::select(conn, "parent = ?1 ORDER BY requested", &[&id])?.into_iter().map(|row| row.view).collect(),
    })
}

fn overlap(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.1.min(b.1) - a.0.max(b.0)).max(0.0)
}

/// Runs that held room on this machine while `run` was going.
fn neighbours(conn: &Connection, run: &RunView, window: (f64, f64)) -> Result<Vec<Neighbour>, String> {
    let condition = "id != ?1 AND origin = ?2 AND started IS NOT NULL AND started < ?4 AND COALESCE(ended, ?4) > ?3 ORDER BY started";
    let rows = store::select(conn, condition, &[&run.id, &run.origin, &window.0, &window.1])?;
    Ok(rows
        .into_iter()
        .map(|row| row.view)
        .map(|other| Neighbour {
            overlap_seconds: overlap(window, (other.started.unwrap_or(window.0), other.ended.unwrap_or(window.1))),
            id: other.id,
            label: other.label,
            profile: other.profile,
            state: other.state,
            peak_rss_mb: other.usage.peak_rss_mb,
            memory_mb: other.memory_mb,
        })
        .collect())
}

fn verdict(run: &RunView) -> String {
    let class = run.class.map(|class| format!(" ({class})")).unwrap_or_default();
    let how = match (run.exit_code, run.signal) {
        (_, Some(signal)) => format!(", ended by signal {signal}"),
        (Some(code), None) if run.ended.is_some() => format!(", exit {code}"),
        _ => String::new(),
    };
    let why = if run.reason.is_empty() { String::new() } else { format!(": {}", run.reason) };
    format!("{}{class}{how}{why}", run.state)
}

/// What is measured about a run, as sentences, and what is not known about it.
fn measured(run: &RunView, samples: &[Sample]) -> (Vec<String>, Vec<String>) {
    let mut evidence = Vec::new();
    let mut unknown: Vec<String> = run.usage.unmeasured.clone();
    evidence.push(format!("waited {:.1}s for room and ran {:.1}s", run.queue_seconds, run.run_seconds));
    match (run.usage.peak_rss_mb, run.memory_mb) {
        (Some(peak), Some(reserved)) if peak > reserved => {
            evidence.push(format!("its processes peaked at {peak} MiB, above the {reserved} MiB its profile reserves"))
        }
        (Some(peak), Some(reserved)) => evidence.push(format!("its processes peaked at {peak} MiB of the {reserved} MiB reserved")),
        (Some(0), None) => unknown.push("what its processes used: it ended before they could be measured".into()),
        (Some(peak), None) => evidence.push(format!("its processes peaked at {peak} MiB (it was not admitted against memory)")),
        (None, _) if run.started.is_some() => {
            unknown.push("what its processes used: it ended before it was measured, or the process table could not be read".into())
        }
        (None, _) => {}
    }
    if let Some(least) = run.usage.min_host_available_mb {
        evidence.push(format!("the machine's available memory went as low as {least} MiB while it ran"));
    }
    if let Some(pressure) = samples.iter().filter_map(|sample| sample.pressure).reduce(f64::max).filter(|pressure| *pressure > 0.0) {
        evidence.push(format!("memory pressure reached {pressure:.2} while it ran"));
    }
    match run.log.as_str() {
        "lost" => unknown.push("its output: the log could not be written".into()),
        "truncated" => evidence.push("its log outgrew the cap: the beginning and the end were kept".into()),
        "expired" => unknown.push("its output: the log was removed by retention".into()),
        _ => {}
    }
    if run.class == Some(FailureClass::KilledUnknown) {
        unknown.push("who ended it: the evidence does not say".into());
    }
    if run.kind == RunKind::Observed {
        unknown.push("everything FORJEN measures itself: this run was reported by another system, not supervised".into());
    }
    (evidence, unknown)
}

/// How long the run waited for each reason, in the order the reasons first appeared.
fn waits(run: &RunView, events: &[Event]) -> Vec<Wait> {
    let mut out: Vec<Wait> = Vec::new();
    let mut open: Option<(&str, f64)> = None;
    let mut close = |open: &mut Option<(&str, f64)>, at: f64| {
        let Some((reason, since)) = open.take() else { return };
        match out.iter_mut().find(|wait| wait.reason == reason) {
            Some(wait) => wait.seconds += (at - since).max(0.0),
            None => out.push(Wait { reason: reason.to_string(), seconds: (at - since).max(0.0) }),
        }
    };
    for event in events {
        match event.kind.as_str() {
            "waiting" => {
                close(&mut open, event.at);
                open = event.data["reason"].as_str().map(|reason| (reason, event.at));
            }
            "admitted" | "inherited" | "started" => close(&mut open, event.at),
            _ => {}
        }
    }
    close(&mut open, run.admitted.or(run.ended).unwrap_or_else(now));
    out
}

/// The machine as an event of the run recorded it.
fn machine_at(events: &[Event], kind: &str) -> Option<HostReading> {
    let event = events.iter().rev().find(|event| event.kind == kind)?;
    serde_json::from_value(event.data.get("host")?.clone()).ok()
}

/// What changed on the machine between the admission and the end, as sentences.
fn machine_change(before: &HostReading, after: &HostReading) -> Vec<String> {
    let mut out = Vec::new();
    if let (Some(was), Some(is)) = (before.oom_kills, after.oom_kills)
        && is > was
    {
        out.push(format!("the kernel counted {} kill(s) for memory between its admission and its end", is - was));
    }
    if let (Some(was), Some(is)) = (before.available_mb, after.available_mb) {
        out.push(format!("the machine had {was} MiB available when it was admitted and {is} MiB when it ended"));
    }
    if let (Some(was), Some(is)) = (before.shared_mb, after.shared_mb)
        && is > was + 256
    {
        out.push(format!("tmpfs and shared memory grew from {was} MiB to {is} MiB while it ran"));
    }
    out
}

/// Why a run ended as it did: only what the ledger can show, with what it cannot show listed apart.
pub fn explain(conn: &Connection, id: &str) -> Result<Explanation, String> {
    let detail = show(conn, id)?;
    let run = detail.run;
    let window = (run.started.unwrap_or(run.requested), run.ended.unwrap_or_else(now));
    let (mut evidence, unknown) = measured(&run, &detail.samples);
    let waits = waits(&run, &detail.events);
    evidence.extend(waits.iter().filter(|wait| wait.seconds >= 1.0).map(|wait| format!("waited {:.0}s because {}", wait.seconds, wait.reason)));
    let (admitted_with, ended_with) = (machine_at(&detail.events, "admitted"), machine_at(&detail.events, "finished"));
    if let (Some(before), Some(after)) = (&admitted_with, &ended_with) {
        evidence.extend(machine_change(before, after));
    }
    let around = neighbours(conn, &run, window)?;
    if !around.is_empty() {
        let reserved: u64 = around.iter().filter_map(|n| n.memory_mb).sum();
        evidence.push(format!("{} other run(s) held room at the same time, {reserved} MiB reserved between them", around.len()));
    }
    let held = store::resources(
        conn,
        "created < ?2 AND COALESCE(released, ?2) > ?1 AND run IN (SELECT id FROM runs WHERE origin = ?3)",
        &[&window.0, &window.1, &run.origin],
    )?;
    let held: Vec<ResourceView> = held.into_iter().map(|(view, _)| view).collect();
    let foreign: u64 = held.iter().filter(|resource| resource.run != run.id).map(|resource| resource.memory_mb).sum();
    if foreign > 0 {
        evidence.push(format!("resources registered by other runs claimed {foreign} MiB during it"));
    }
    if run.cleanup == Cleanup::Pending {
        evidence.push("something it left behind could not be removed or proven to be its own: see its resources and incidents".into());
    }
    let mut incidents = detail.incidents;
    incidents.extend(store::incidents(conn, "run IS NOT ?1 AND at >= ?2 AND at <= ?3", &[&run.id, &window.0, &window.1])?);
    Ok(Explanation {
        schema: 1,
        verdict: verdict(&run),
        run,
        evidence,
        unknown,
        waits,
        admitted_with,
        ended_with,
        neighbours: around,
        resources_held: held,
        incidents,
    })
}

/// A line of an export: one run with everything about it.
#[derive(Serialize, Deserialize)]
struct Line {
    schema: u32,
    kind: String,
    run: RunView,
    #[serde(default)]
    events: Vec<Event>,
    #[serde(default)]
    samples: Vec<Sample>,
    #[serde(default)]
    resources: Vec<ResourceView>,
    #[serde(default)]
    incidents: Vec<Incident>,
}

/// Writes every final run requested since `since`, one JSON document per line. Returns how many.
/// The runs that ended, asked for since a moment, oldest first.
pub fn finished_since(conn: &Connection, since: f64) -> Result<Vec<RunView>, String> {
    Ok(finished(conn, since)?.into_iter().map(|row| row.view).collect())
}

fn finished(conn: &Connection, since: f64) -> Result<Vec<store::RunRow>, String> {
    store::select(conn, "ended IS NOT NULL AND requested >= ?1 ORDER BY requested, id", &[&since])
}

pub fn export(conn: &Connection, since: Option<f64>, out: &mut dyn Write) -> Result<u32, String> {
    let rows = finished(conn, since.unwrap_or(0.0))?;
    let mut written = 0;
    for row in rows {
        let detail = show(conn, &row.view.id)?;
        let line = Line {
            schema: 1,
            kind: "run".into(),
            run: detail.run,
            events: detail.events,
            samples: detail.samples,
            resources: detail.resources,
            incidents: detail.incidents,
        };
        let text = serde_json::to_string(&line).map_err(|e| e.to_string())?;
        writeln!(out, "{text}").map_err(|e| format!("cannot write the export: {e}"))?;
        written += 1;
    }
    Ok(written)
}

/// The longest line of an export that is read.
const IMPORT_LINE_MAX: u64 = 32 * 1024 * 1024;

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Imported {
    pub added: u32,
    /// Already in this ledger, or not final yet on the machine that exported them.
    pub skipped: u32,
}

/// Records a resource of an imported run.
fn import_resource(conn: &Connection, mut resource: ResourceView) -> Result<(), String> {
    // What another machine still holds claims nothing here.
    if resource.released.is_none() {
        resource.state = format!("remote-{}", resource.state);
    }
    let released = resource.released.unwrap_or_else(now);
    conn.execute(
        "INSERT OR IGNORE INTO resources (id, run, kind, name, token, state, memory_mb, disk_mb, tmpfs_mb, created, released, used_memory_mb, used_disk_mb, used_tmpfs_mb, note)
         VALUES (?1, ?2, ?3, ?4, '', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        rusqlite::params![
            resource.id,
            resource.run,
            resource.kind,
            resource.name,
            resource.state,
            resource.memory_mb as i64,
            resource.disk_mb as i64,
            resource.tmpfs_mb as i64,
            resource.created,
            released,
            resource.used.memory_mb.map(|mb| mb as i64),
            resource.used.disk_mb.map(|mb| mb as i64),
            resource.used.tmpfs_mb.map(|mb| mb as i64),
            resource.note
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn import_line(conn: &Connection, mut line: Line, origin: Option<&str>) -> Result<bool, String> {
    if line.schema != 1 || line.kind != "run" {
        return Err(format!("unsupported export line: schema {} kind `{}`", line.schema, line.kind));
    }
    // A machine speaks for itself: what it sends as another machine's is not taken.
    if origin.is_some_and(|expected| line.run.origin != expected) {
        return Err(format!("run {} says it comes from `{}`, and this export is `{}`'s", line.run.id, line.run.origin, origin.unwrap_or_default()));
    }
    // Nothing ended after now: a date ahead would outlive every retention.
    let present = now();
    line.run.ended = line.run.ended.map(|at| at.min(present));
    // An export may come from anywhere: what it names must be runs, and only its own.
    let view = &line.run;
    let named = [Some(&view.id), view.parent.as_ref(), view.retry_of.as_ref(), view.reused_from.as_ref()];
    if let Some(bad) = named.into_iter().flatten().find(|id| !crate::sys::is_id(id)) {
        return Err(format!("`{}` is not a run identifier", bad.chars().take(40).collect::<String>()));
    }
    let foreign = line.resources.iter().any(|r| r.run != view.id) || line.incidents.iter().any(|i| i.run.as_ref().is_some_and(|run| *run != view.id));
    if foreign {
        return Err(format!("the line of run {} holds records of another run", view.id));
    }
    if line.run.ended.is_none() || store::get(conn, &line.run.id)?.is_some() {
        return Ok(false);
    }
    let mut row = RunRow::new(&line.run.id, &line.run.origin, &line.run.label, &line.run.profile);
    row.order = line.run.requested;
    row.view = line.run;
    let view = &row.view;
    store::insert(conn, &row)?;
    let class = view.class.map(FailureClass::as_str);
    let usage = serde_json::to_string(&view.usage).unwrap_or_default();
    // A log lives on the machine that wrote it: here only its record does.
    let log = if matches!(view.log.as_str(), "none" | "lost" | "expired") { view.log.as_str() } else { "remote" };
    let fields: [(&str, &dyn ToSql); 11] = [
        ("class", &class),
        ("signal", &view.signal),
        ("admitted", &view.admitted),
        ("workers", &view.workers),
        ("memory_mb", &view.memory_mb.map(|mb| mb as i64)),
        ("cleanup", &view.cleanup.as_str()),
        ("usage", &usage),
        ("log", &log),
        ("log_bytes", &(view.log_bytes as i64)),
        ("reason", &view.reason),
        ("attempt", &view.attempt),
    ];
    store::update(conn, &view.id, "", &fields)?;
    for event in line.events {
        let data = (!event.data.is_null()).then(|| event.data.to_string());
        conn.execute(
            "INSERT OR IGNORE INTO events (run, seq, at, kind, data) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![view.id, event.seq, event.at, event.kind, data],
        )
        .map_err(|e| e.to_string())?;
    }
    for sample in line.samples {
        store::add_sample(conn, &view.id, &sample)?;
    }
    for resource in line.resources {
        import_resource(conn, resource)?;
    }
    for incident in line.incidents {
        conn.execute(
            "INSERT INTO incidents (at, run, kind, detail) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![incident.at, incident.run, incident.kind, incident.detail.to_string()],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(true)
}

/// Merges an export into this ledger. Importing the same lines again adds nothing. With `origin`,
/// every run must be of that machine.
pub fn import(store: &mut Store, input: &mut dyn BufRead, origin: Option<&str>) -> Result<Imported, String> {
    let mut done = Imported::default();
    let (mut number, mut bytes) = (0, Vec::new());
    loop {
        number += 1;
        bytes.clear();
        // One run per line, and a run's record is bounded: a line that is not is not an export.
        let read = std::io::Read::take(&mut *input, IMPORT_LINE_MAX + 1)
            .read_until(b'\n', &mut bytes)
            .map_err(|e| format!("cannot read the export: {e}"))?;
        if read == 0 {
            return Ok(done);
        }
        if read as u64 > IMPORT_LINE_MAX {
            return Err(format!("line {number} is longer than {} MiB: not an export of runs", IMPORT_LINE_MAX / 1024 / 1024));
        }
        let text = String::from_utf8_lossy(&bytes);
        if text.trim().is_empty() {
            continue;
        }
        let line: Line = serde_json::from_str(&text).map_err(|e| format!("line {number}: {e}"))?;
        if store.atomically(|conn| import_line(conn, line, origin)).map_err(|e| format!("line {number}: {e}"))? {
            done.added += 1;
        } else {
            done.skipped += 1;
        }
    }
}

/// Records a run another system reports. The same report twice is one run; a later report of the same
/// run completes it (a job first seen running, then seen finished).
pub fn observe(conn: &Connection, origin: &str, external: &ExternalRun) -> Result<String, String> {
    if external.source.is_empty() || external.source_id.is_empty() || external.label.is_empty() {
        return Err("an observed run needs `source`, `source_id` and `label`".into());
    }
    // What is observed already happened or is happening elsewhere: it never waits for room here.
    if external.state.is_waiting() {
        return Err(format!("an observed run is running or ended: `{}` is a state of this engine's own queue", external.state.as_str()));
    }
    if external.parent.as_ref().is_some_and(|parent| !crate::sys::is_id(parent)) {
        return Err("`parent` is not a run identifier".into());
    }
    let source = format!("{}:{}", external.source, external.source_id);
    let known = store::select(conn, "source = ?1", &[&source])?.into_iter().next();
    let id = match &known {
        Some(row) => row.view.id.clone(),
        None => {
            let mut row = RunRow::new(&new_id(), origin, &external.label, "observed");
            row.view.kind = RunKind::Observed;
            row.view.requested = external.requested;
            row.view.parent = external.parent.clone();
            row.view.code = external.code.clone();
            row.view.requester = external.requester.clone();
            row.view.forjen = String::new();
            row.order = external.requested;
            row.source = Some(source);
            store::insert(conn, &row)?;
            store::event(conn, &row.view.id, "observed", serde_json::json!({ "source": external.source }))?;
            row.view.id
        }
    };
    if known.is_some_and(|row| row.view.ended.is_some()) {
        return Ok(id);
    }
    store::update(conn, &id, "ended IS NULL", &[("state", &external.state.as_str()), ("started", &external.started), ("reason", &external.reason)])?;
    if external.state.is_final() {
        let ending = Ending { state: external.state, class: external.class, exit_code: external.exit_code, signal: None, reason: &external.reason };
        store::finish(conn, &id, &ending)?;
        if let Some(ended) = external.ended {
            store::update(conn, &id, "", &[("ended", &ended)])?;
        }
    }
    Ok(id)
}

/// Records that a check was not run because an earlier run already proved the same thing.
pub fn record_reused(conn: &Connection, origin: &str, template: &RunRow, from: Option<&str>) -> Result<String, String> {
    let mut row = template.clone();
    row.view.id = new_id();
    row.view.origin = origin.into();
    row.view.reused_from = from.map(String::from);
    store::insert(conn, &row)?;
    let ending = Ending {
        state: RunState::Reused,
        class: None,
        exit_code: Some(0),
        signal: None,
        reason: "an earlier run already proved the same thing about the same code",
    };
    store::finish(conn, &row.view.id, &ending)?;
    Ok(row.view.id)
}

/// The open run a process is part of: the nearest of the process and its ancestors that is the
/// command of a run, or one of the processes its supervisor recorded. Proven by process identity
/// (number and start moment), never by what the environment says.
pub fn run_of_process(conn: &Connection, table: &[crate::procs::Proc], pid: i32) -> Result<Option<String>, String> {
    let rows: Vec<RunRow> = store::open_runs(conn)?.into_iter().filter(|row| row.view.kind == RunKind::Supervised && row.group > 0).collect();
    let own = table.iter().find(|p| p.pid == pid);
    for process in own.into_iter().chain(crate::procs::ancestors(table, pid)) {
        let is_of = |row: &&RunRow| {
            (row.group == process.pid && row.leader_identity == process.start) || row.members.get(&process.pid) == Some(&process.start)
        };
        if let Some(row) = rows.iter().find(is_of) {
            return Ok(Some(row.view.id.clone()));
        }
    }
    Ok(None)
}

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Pruned {
    pub runs_removed: u32,
    pub logs_removed: u32,
}

/// A log is expired once it is gone: one this user could not remove waits for whoever can.
fn expire_log(store: &Store, home: &Path, id: &str) -> bool {
    logs::remove(home, id) && store::update(store.conn(), id, "", &[("log", &"expired")]).unwrap_or(false)
}

/// Applies the machine's retention: history older than its limit goes, logs older than theirs go, and
/// past the total cap the oldest logs go first. Open runs are never touched.
pub fn prune(store: &Store, config: &Config, home: &Path) -> Result<Pruned, String> {
    let conn = store.conn();
    let mut done = Pruned::default();
    if config.history_days > 0 {
        let before = now() - f64::from(config.history_days) * DAY;
        for row in store::select(conn, "ended IS NOT NULL AND ended < ?1", &[&before])? {
            let id = row.view.id.as_str();
            // The record is what says there is a log: it stays while its log does.
            if !logs::remove(home, id) {
                continue;
            }
            for table in ["events", "samples", "incidents"] {
                conn.execute(&format!("DELETE FROM {table} WHERE run = ?1"), [id]).map_err(|e| e.to_string())?;
            }
            conn.execute("DELETE FROM resources WHERE run = ?1 AND released IS NOT NULL", [id]).map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM runs WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
            done.runs_removed += 1;
        }
        // What is on the machine's own record, not on a run's, follows the same history.
        conn.execute("DELETE FROM incidents WHERE run IS NULL AND at < ?1", [before]).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM operations WHERE requested < ?1", [before]).map_err(|e| e.to_string())?;
    }
    let kept = "ended IS NOT NULL AND log IN ('kept', 'truncated', 'lost')";
    let before = now() - f64::from(config.logs.keep_days) * DAY;
    for row in store::select(conn, &format!("{kept} AND ended < ?1"), &[&before])? {
        done.logs_removed += u32::from(expire_log(store, home, &row.view.id));
    }
    let cap = config.logs.max_total_mb * 1024 * 1024;
    let mut total = 0;
    for row in store::select(conn, &format!("{kept} ORDER BY ended DESC"), &[])? {
        total += logs::disk_bytes(home, &row.view.id);
        if total > cap {
            done.logs_removed += u32::from(expire_log(store, home, &row.view.id));
        }
    }
    Ok(done)
}

/// Retention at most once an hour, from whichever supervisor notices it is due.
pub fn prune_when_due(store: &Store, config: &Config, home: &Path) {
    if store::claim_due(store.conn(), "pruned_at", 3600.0) {
        let _ = prune(store, config, home);
    }
}

/// A digest that names a session without holding its identifier.
pub fn session_digest(session: &str) -> String {
    sha256_hex(session.as_bytes())[..8].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redact::Redactor;

    fn setup() -> (tempfile::TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        let store = Store::open(home.path()).unwrap();
        (home, store)
    }

    struct Past<'a> {
        id: &'a str,
        repo: &'a str,
        started: f64,
        ended: f64,
        state: RunState,
    }

    fn ran(store: &Store, past: &Past<'_>) {
        let mut row = RunRow::new(past.id, "host-a", "suite", "heavy");
        row.view.requested = past.started - 2.0;
        row.view.code.repo = past.repo.into();
        row.view.requester.session = "sess0001".into();
        store::insert(store.conn(), &row).unwrap();
        let usage = serde_json::json!({ "peak_rss_mb": 5000, "min_host_available_mb": 900 }).to_string();
        let fields: [(&str, &dyn ToSql); 4] = [("started", &past.started), ("memory_mb", &4096), ("workers", &4), ("usage", &usage)];
        store::update(store.conn(), past.id, "", &fields).unwrap();
        let class = (past.state != RunState::Passed).then_some(FailureClass::KilledUnknown);
        let ending = Ending { state: past.state, class, exit_code: Some(if class.is_some() { 137 } else { 0 }), signal: None, reason: "" };
        store::finish(store.conn(), past.id, &ending).unwrap();
        store::update(store.conn(), past.id, "", &[("ended", &past.ended)]).unwrap();
    }

    #[test]
    fn runs_are_listed_newest_first_and_filtered() {
        let (_home, store) = setup();
        let t = now() - 1000.0;
        ran(&store, &Past { id: "aaaa1", repo: "api", started: t, ended: t + 50.0, state: RunState::Passed });
        ran(&store, &Past { id: "aaaa2", repo: "web", started: t + 100.0, ended: t + 150.0, state: RunState::Interrupted });
        ran(&store, &Past { id: "aaaa3", repo: "api", started: t + 200.0, ended: t + 250.0, state: RunState::Interrupted });
        let ids = |filter: Filter| list(store.conn(), &filter).unwrap().into_iter().map(|run| run.id).collect::<Vec<_>>();
        assert_eq!(ids(Filter::default()), ["aaaa3", "aaaa2", "aaaa1"]);
        assert_eq!(ids(Filter { repo: Some("api".into()), ..Filter::default() }), ["aaaa3", "aaaa1"]);
        assert_eq!(ids(Filter { state: Some(RunState::Interrupted), limit: 1, ..Filter::default() }), ["aaaa3"]);
        assert_eq!(ids(Filter { class: Some(FailureClass::KilledUnknown), since: Some(t + 50.0), ..Filter::default() }), ["aaaa3", "aaaa2"]);
        assert_eq!(ids(Filter { session: Some("sess0001".into()), ..Filter::default() }).len(), 3);
        assert!(ids(Filter { open: true, ..Filter::default() }).is_empty());
    }

    #[test]
    fn pages_follow_each_other_without_a_run_lost_or_repeated() {
        let (_home, store) = setup();
        let t = now() - 1000.0;
        // Runs asked for at the same instant are where a page boundary loses or repeats one.
        for (n, started) in [t, t, t, t + 10.0, t + 10.0, t + 20.0, t, t + 30.0].into_iter().enumerate() {
            let id = format!("bbb{n}");
            ran(&store, &Past { id: &id, repo: "api", started, ended: started + 1.0, state: RunState::Passed });
        }
        let whole: Vec<String> = list(store.conn(), &Filter { limit: 100, ..Filter::default() }).unwrap().into_iter().map(|r| r.id).collect();
        let mut paged = Vec::new();
        let mut after = None;
        loop {
            let page = list(store.conn(), &Filter { limit: 3, after: after.clone(), ..Filter::default() }).unwrap();
            paged.extend(page.iter().map(|r| r.id.clone()));
            match page.last() {
                Some(last) if page.len() == 3 => after = Some(parse_cursor(&cursor_of(last)).unwrap()),
                _ => break,
            }
        }
        assert_eq!(paged, whole);
        assert_eq!(whole.len(), 8);
        for bad in ["", "abc", "zz.aaaa", "7ff8000000000000.aaaa", "3ff0000000000000.a;b"] {
            assert!(parse_cursor(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_explanation_states_what_is_measured_and_lists_what_is_not_known() {
        let (_home, store) = setup();
        let t = now() - 1000.0;
        ran(&store, &Past { id: "victim", repo: "api", started: t, ended: t + 100.0, state: RunState::Interrupted });
        ran(&store, &Past { id: "beside", repo: "web", started: t + 40.0, ended: t + 300.0, state: RunState::Passed });
        ran(&store, &Past { id: "after", repo: "web", started: t + 500.0, ended: t + 600.0, state: RunState::Passed });
        store::incident(store.conn(), None, "oom-kill", serde_json::json!({ "on_machine": 1 })).unwrap();
        store.conn().execute("UPDATE incidents SET at = ?1", [t + 99.0]).unwrap();
        let found = explain(store.conn(), "victim").unwrap();
        assert!(found.verdict.starts_with("interrupted (killed-unknown), exit 137"), "{}", found.verdict);
        assert_eq!(found.neighbours.iter().map(|n| (n.id.as_str(), n.overlap_seconds)).collect::<Vec<_>>(), [("beside", 60.0)]);
        assert!(found.evidence.iter().any(|line| line.contains("peaked at 5000 MiB, above the 4096 MiB")), "{:?}", found.evidence);
        assert!(found.evidence.iter().any(|line| line.contains("as low as 900 MiB")));
        assert!(found.evidence.iter().any(|line| line.contains("1 other run(s) held room")));
        assert!(found.unknown.iter().any(|line| line.starts_with("who ended it")));
        assert_eq!(found.incidents.iter().map(|i| i.kind.as_str()).collect::<Vec<_>>(), ["oom-kill"], "what happened on the machine meanwhile");
        assert!(explain(store.conn(), "nope").is_err());
    }

    #[test]
    fn history_moves_between_machines_once_and_claims_nothing_there() {
        let (_home_a, a) = setup();
        let t = now() - 1000.0;
        ran(&a, &Past { id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", repo: "api", started: t, ended: t + 10.0, state: RunState::Passed });
        store::event(a.conn(), "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", "started", serde_json::json!({ "pid": 1 })).unwrap();
        store::add_sample(a.conn(), "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", &Sample { at: t + 1.0, rss_mb: Some(10), ..Sample::default() }).unwrap();
        let left = ResourceView {
            id: "res1".into(),
            run: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1".into(),
            kind: "database".into(),
            name: "x".into(),
            state: "pending".into(),
            memory_mb: 8192,
            disk_mb: 0,
            tmpfs_mb: 0,
            created: t,
            released: None,
            used: forjen_contract::run::Used::default(),
            note: String::new(),
        };
        store::add_resource(a.conn(), &left, "token").unwrap();
        store::insert(a.conn(), &RunRow::new("still-open", "host-a", "t", "heavy")).unwrap();
        let mut exported = Vec::new();
        assert_eq!(export(a.conn(), None, &mut exported).unwrap(), 1, "only runs that are final");
        assert!(!String::from_utf8_lossy(&exported).contains("token"), "the proof of ownership stays on its machine");

        let (_home_b, mut b) = setup();
        assert_eq!(import(&mut b, &mut exported.as_slice(), None).unwrap(), Imported { added: 1, skipped: 0 });
        assert_eq!(import(&mut b, &mut exported.as_slice(), None).unwrap(), Imported { added: 0, skipped: 1 });
        let detail = show(b.conn(), "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1").unwrap();
        assert_eq!((detail.run.origin.as_str(), detail.run.state, detail.run.usage.peak_rss_mb), ("host-a", RunState::Passed, Some(5000)));
        assert_eq!((detail.events.len(), detail.samples.len(), detail.resources[0].state.as_str()), (2, 1, "remote-pending"));
        assert_eq!(crate::queue::resources_promised(b.conn()), (0, 0, 0), "another machine's leftovers take no room here");
        assert!(import(&mut b, &mut "{not json".as_bytes(), None).is_err());
    }

    #[test]
    fn an_export_names_runs_and_nothing_else_on_the_machine_that_reads_it() {
        let (_home_a, a) = setup();
        let t = now() - 400.0 * DAY;
        ran(&a, &Past { id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", repo: "api", started: t, ended: t + 10.0, state: RunState::Passed });
        let mut exported = Vec::new();
        export(a.conn(), None, &mut exported).unwrap();
        let honest = String::from_utf8(exported).unwrap();

        // A line that names a directory of the reader instead of a run, as an old run whose log is due to go.
        let (home_b, mut b) = setup();
        let victim = home_b.path().join("victim");
        std::fs::create_dir_all(victim.join("work")).unwrap();
        for name in ["../victim", "../../victim", victim.to_str().unwrap(), "ñandú"] {
            let forged = honest.replace("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", name).replace("\"log\":\"none\"", "\"log\":\"kept\"");
            let refused = import(&mut b, &mut forged.as_bytes(), None).unwrap_err();
            assert!(refused.contains("is not a run identifier"), "{refused}");
            assert!(logs::remove(home_b.path(), name), "a name that is not a run's has no log, and nothing is removed for it");
            assert_eq!((logs::disk_bytes(home_b.path(), name), logs::summary(home_b.path(), name).is_none()), (0, true));
        }
        prune(&b, &Config::default(), home_b.path()).unwrap();
        assert!(victim.join("work").is_dir(), "nothing outside the logs is ever removed");

        // A line may carry only the records of its own run.
        let mut line: serde_json::Value = serde_json::from_str(honest.trim()).unwrap();
        line["incidents"] = serde_json::json!([{ "id": 1, "at": t, "run": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb2", "kind": "oom-kill", "detail": {} }]);
        let refused = import(&mut b, &mut line.to_string().as_bytes(), None).unwrap_err();
        assert!(refused.contains("holds records of another run"), "{refused}");
        assert_eq!(list(b.conn(), &Filter::default()).unwrap().len(), 0, "a refused line leaves nothing behind");
    }

    #[test]
    fn what_another_system_reports_is_recorded_once_as_observed() {
        let (_home, store) = setup();
        let mut job = ExternalRun {
            source: "ci".into(),
            source_id: "run-77/job-3".into(),
            label: "deploy".into(),
            state: RunState::Running,
            class: None,
            reason: String::new(),
            exit_code: None,
            requested: 1000.0,
            started: Some(1010.0),
            ended: None,
            code: Default::default(),
            requester: Default::default(),
            parent: None,
        };
        let id = observe(store.conn(), "host-a", &job).unwrap();
        assert_eq!(show(store.conn(), &id).unwrap().run.state, RunState::Running);
        job.state = RunState::NotStarted;
        job.class = Some(FailureClass::Infrastructure);
        job.reason = "the runner lost its connection before the first step".into();
        job.ended = Some(1050.0);
        assert_eq!(observe(store.conn(), "host-a", &job).unwrap(), id, "the same run, completed");
        let run = show(store.conn(), &id).unwrap().run;
        assert_eq!(
            (run.kind, run.state, run.class, run.ended),
            (RunKind::Observed, RunState::NotStarted, Some(FailureClass::Infrastructure), Some(1050.0))
        );
        assert_eq!(observe(store.conn(), "host-a", &job).unwrap(), id);
        assert_eq!(list(store.conn(), &Filter::default()).unwrap().len(), 1);
        assert!(explain(store.conn(), &id).unwrap().unknown.iter().any(|line| line.contains("reported by another system")));
        job.source_id.clear();
        assert!(observe(store.conn(), "host-a", &job).is_err());
        // A run somewhere else is never in this machine's queue: reported as waiting, it would be
        // ahead of every real run for ever.
        job.source_id = "run-78/job-1".into();
        job.ended = None;
        for waiting in [RunState::Requested, RunState::Queued, RunState::Held] {
            job.state = waiting;
            assert!(observe(store.conn(), "host-a", &job).unwrap_err().contains("this engine's own queue"));
        }
        assert_eq!(list(store.conn(), &Filter::default()).unwrap().len(), 1);
    }

    #[test]
    fn retention_removes_old_logs_first_then_old_history_and_never_an_open_run() {
        let (home, store) = setup();
        let day = |days: f64| now() - days * DAY;
        ran(&store, &Past { id: "a1c1e", repo: "api", started: day(400.0), ended: day(400.0) + 5.0, state: RunState::Passed });
        ran(&store, &Past { id: "1a5730", repo: "api", started: day(40.0), ended: day(40.0) + 5.0, state: RunState::Passed });
        ran(&store, &Past { id: "70da1", repo: "api", started: day(0.1), ended: day(0.1) + 5.0, state: RunState::Passed });
        store::insert(store.conn(), &RunRow::new("09e1", "host-a", "t", "heavy")).unwrap();
        for id in ["a1c1e", "1a5730", "70da1", "09e1"] {
            let mut log = logs::Writer::create(home.path(), id, 4, Redactor::new(&[], std::iter::empty()));
            log.write(0, b"output\n");
            log.close();
            store::update(store.conn(), id, "", &[("log", &"kept")]).unwrap();
        }
        let done = prune(&store, &Config::default(), home.path()).unwrap();
        assert_eq!(done, Pruned { runs_removed: 1, logs_removed: 1 });
        assert!(store::get(store.conn(), "a1c1e").unwrap().is_none());
        let log_of = |id: &str| store::get(store.conn(), id).unwrap().unwrap().view.log;
        assert_eq!((log_of("1a5730").as_str(), log_of("70da1").as_str(), log_of("09e1").as_str()), ("expired", "kept", "kept"));
        assert!(
            logs::read(home.path(), "1a5730", 0).is_empty()
                && !logs::read(home.path(), "70da1", 0).is_empty()
                && !logs::read(home.path(), "09e1", 0).is_empty()
        );
        let keep_all = Config { history_days: 0, ..Config::default() };
        assert_eq!(prune(&store, &keep_all, home.path()).unwrap(), Pruned::default());
        let tiny = Config { logs: crate::config::Logs { max_total_mb: 0, ..Default::default() }, ..Config::default() };
        assert_eq!(
            prune(&store, &tiny, home.path()).unwrap().logs_removed,
            1,
            "past the cap the oldest finished logs go; the open run keeps its own"
        );
        assert_eq!((log_of("70da1").as_str(), log_of("09e1").as_str()), ("expired", "kept"));
    }

    #[test]
    fn a_reused_proof_is_on_the_record() {
        let (_home, store) = setup();
        let mut template = RunRow::new("template", "h", "test", "test-suite");
        template.view.check = "test".into();
        template.dedup_key = "api\0key1".into();
        let id = record_reused(store.conn(), "host-a", &template, Some("earlier-run")).unwrap();
        let run = show(store.conn(), &id).unwrap().run;
        assert_eq!((run.state, run.reused_from.as_deref(), run.exit_code), (RunState::Reused, Some("earlier-run"), Some(0)));
    }
}
