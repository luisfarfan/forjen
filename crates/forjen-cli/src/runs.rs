//! The commands over the machine's engine: `run`, `runs`, `engine` and `resource`.
//!
//! What they print with `--json` is the contract other tools read (`forjen schema`); the text is for
//! people and may change.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use forjen_contract::exit;
use forjen_contract::run::{ExternalRun, FailureClass, RunList, RunReport, RunState, RunView, Used};
use forjen_engine::config::Config;
use forjen_engine::control::{self, Ask_};
use forjen_engine::store::{self, Store};
use forjen_engine::{ledger, logs, queue, reconcile, resources, retention, say, sys};
use serde::Serialize;

use crate::context::{self, Ctx, VERSION};
use crate::engine::{self, Origin};

/// The exit code of a question that has no answer here (an unknown run, an operation that was refused).
const REFUSED: i32 = exit::FAIL;

pub struct RunArgs {
    pub command: Vec<String>,
    pub light: bool,
    pub profile: Option<String>,
    pub label: Option<String>,
    pub priority: i32,
    pub exclusive: Option<String>,
    pub key: Option<String>,
    pub queue_timeout: Option<f64>,
    pub timeout: Option<f64>,
    pub stall_timeout: Option<f64>,
    pub min_workers: Option<u32>,
    pub max_workers: Option<u32>,
    pub test: bool,
    pub retries: u32,
    pub report: Option<PathBuf>,
}

/// Failures of the machine and not of the command: the only ones worth trying again.
fn worth_retrying(run: &RunView) -> bool {
    run.state == RunState::Abandoned
        || matches!(run.class, Some(FailureClass::Infrastructure | FailureClass::OomConfirmed | FailureClass::KilledUnknown))
}

/// Waits before another attempt, a little longer each time. False when FORJEN was interrupted meanwhile.
fn pause_before(attempt: u32) -> bool {
    for _ in 0..attempt * 20 {
        if engine::stopping() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    !engine::stopping()
}

pub fn run(ctx: &Ctx, args: RunArgs) -> Result<i32, String> {
    let Some(program) = args.command.first() else {
        return Err("nothing to run: forjen run -- <command>".into());
    };
    let origin = Origin::locate(ctx)?;
    let profile = args.profile.clone().unwrap_or_else(|| if args.light { "light" } else { "heavy" }.to_string());
    // The program's own name: the first word of a command line, without its directory.
    let word = program.split_whitespace().next().unwrap_or(program);
    let label =
        args.label.clone().unwrap_or_else(|| Path::new(word).file_name().map_or(word.to_string(), |name| name.to_string_lossy().into_owned()));
    let mut first: Option<String> = None;
    let mut attempt = 1;
    loop {
        let mut request = origin.request(&label, &profile);
        // One argument is a command line for the shell; several are a program and its arguments.
        request.argv = if args.command.len() == 1 { vec!["/bin/sh".into(), "-c".into(), program.clone()] } else { args.command.clone() };
        request.cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        request.priority = args.priority;
        request.exclusive = args.exclusive.clone().unwrap_or_default();
        request.key = args.key.clone().unwrap_or_default();
        (request.queue_timeout, request.run_timeout, request.stall_timeout) = (args.queue_timeout, args.timeout, args.stall_timeout);
        (request.min_workers, request.max_workers) = (args.min_workers, args.max_workers);
        (request.test, request.echo) = (args.test, true);
        (request.retry_of, request.attempt) = (first.clone(), attempt);
        let finished = origin.run(&request);
        let again = finished.run.as_ref().is_some_and(worth_retrying) && attempt <= args.retries;
        if again && pause_before(attempt) {
            let why = finished.run.as_ref().map_or("", |run| run.reason.as_str());
            eprintln!("forjen: attempt {attempt} of {} did not fail because of the command ({why}); trying again", args.retries + 1);
            first.get_or_insert(request.id);
            attempt += 1;
            continue;
        }
        if let (Some(path), Some(run)) = (&args.report, finished.run) {
            let report = RunReport { schema: 1, tool: format!("forjen {VERSION}"), run, exit_code: finished.exit_code };
            engine::write_report(path, &json(&report)?)?;
        }
        return Ok(finished.exit_code);
    }
}

fn json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string_pretty(value).map_err(|e| e.to_string())
}

fn print_json<T: Serialize>(value: &T) -> Result<(), String> {
    println!("{}", json(value)?);
    Ok(())
}

/// The ledger of this machine for reading. A machine that never ran anything has none.
fn reading(home: &Path) -> Result<Store, String> {
    Store::read_only(home)?.ok_or_else(|| format!("this machine has no history yet ({} holds no ledger)", home.display()))
}

fn seconds(value: f64) -> String {
    if value >= 3600.0 {
        format!("{:.1}h", value / 3600.0)
    } else if value >= 60.0 {
        format!("{:.1}m", value / 60.0)
    } else {
        format!("{value:.1}s")
    }
}

fn outcome(run: &RunView) -> String {
    match run.class {
        Some(class) => format!("{} ({class})", run.state),
        None => run.state.to_string(),
    }
}

fn line(run: &RunView) -> String {
    let what = if run.check.is_empty() { run.label.clone() } else { format!("{} [{}]", run.label, run.check) };
    format!(
        "{}  {:<26} {:<11} queue {:>7}  run {:>7}  {}  {what}",
        &run.id[..8],
        outcome(run),
        run.profile,
        seconds(run.queue_seconds),
        seconds(run.run_seconds),
        context::stamp(run.requested)
    )
}

pub struct ListArgs {
    pub repo: Option<String>,
    pub state: Option<String>,
    pub class: Option<String>,
    pub since_hours: Option<f64>,
    pub session: Option<String>,
    pub check: Option<String>,
    pub parent: Option<String>,
    pub open: bool,
    pub limit: u32,
    pub cursor: Option<String>,
    pub json: bool,
}

fn named<T>(text: &Option<String>, parse: impl Fn(&str) -> Option<T>, what: &str, known: &[&str]) -> Result<Option<T>, String> {
    match text {
        None => Ok(None),
        Some(text) => parse(text).map(Some).ok_or_else(|| format!("`{text}` is not a {what}. Known: {}", known.join(", "))),
    }
}

pub fn list(args: ListArgs) -> Result<i32, String> {
    let states: Vec<&str> = RunState::ALL.iter().map(|s| s.as_str()).collect();
    let classes: Vec<&str> = FailureClass::ALL.iter().map(|c| c.as_str()).collect();
    let filter = ledger::Filter {
        repo: args.repo,
        state: named(&args.state, RunState::parse, "state", &states)?,
        class: named(&args.class, FailureClass::parse, "failure class", &classes)?,
        since: args.since_hours.map(|hours| sys::now() - hours * 3600.0),
        parent: args.parent,
        // A session is named by its identifier or by the digest the history shows for it.
        session: args.session.as_deref().map(|given| {
            let is_digest = given.len() == 8 && given.bytes().all(|b| b.is_ascii_hexdigit());
            if is_digest { given.to_string() } else { ledger::session_digest(given) }
        }),
        check: args.check,
        open: args.open,
        limit: args.limit,
        after: args.cursor.as_deref().map(ledger::parse_cursor).transpose()?,
    };
    let home = context::queue()?.dir;
    let runs = match Store::read_only(&home)? {
        Some(store) => ledger::list(store.conn(), &filter)?,
        None => Vec::new(),
    };
    if args.json {
        // A full page may have more after it; a shorter one is the last.
        let full = args.limit > 0 && runs.len() >= args.limit as usize;
        let next = if full { runs.last().map(ledger::cursor_of) } else { None };
        print_json(&RunList { schema: 1, runs, next })?;
    } else if runs.is_empty() {
        println!("no runs match");
    } else {
        runs.iter().for_each(|run| println!("{}", line(run)));
    }
    Ok(exit::PASS)
}

fn field(name: &str, value: impl std::fmt::Display) {
    println!("  {name:<12} {value}");
}

fn describe(run: &RunView) {
    println!("run {}  {}", run.id, outcome(run));
    if !run.reason.is_empty() {
        field("reason", &run.reason);
    }
    field("label", if run.check.is_empty() { run.label.clone() } else { format!("{} (check {})", run.label, run.check) });
    field("profile", format!("{}, priority {}, attempt {}", run.profile, run.priority, run.attempt));
    field("requested", format!("{} on {} by {}", context::stamp(run.requested), run.origin, run.requester.kind));
    field("times", format!("queue {}, run {}", seconds(run.queue_seconds), seconds(run.run_seconds)));
    if let (Some(workers), Some(memory)) = (run.workers, run.memory_mb) {
        field("reserved", format!("{workers} worker(s), {memory} MiB"));
    }
    if let Some(peak) = run.usage.peak_rss_mb {
        field(
            "used",
            format!(
                "peak {peak} MiB, {:.1}s of CPU, {} process(es) at most",
                run.usage.cpu_seconds.unwrap_or(0.0),
                run.usage.peak_processes.unwrap_or(0)
            ),
        );
    }
    let code = &run.code;
    if !code.commit.is_empty() {
        let state = if code.dirty { format!(" + uncommitted changes {}", code.snapshot) } else { String::new() };
        field("code", format!("{} {}{state} ({})", code.branch, &code.commit[..code.commit.len().min(12)], code.worktree));
    }
    if let Some(code) = run.exit_code {
        field("exit", code);
    }
    field("cleanup", run.cleanup);
    field("log", format!("{} ({} bytes): forjen runs logs {}", run.log, run.log_bytes, &run.id[..8]));
    for (name, other) in [("parent", &run.parent), ("retry of", &run.retry_of), ("reused from", &run.reused_from)] {
        if let Some(other) = other {
            field(name, other);
        }
    }
}

pub fn show(id: &str, as_json: bool) -> Result<i32, String> {
    let store = reading(&context::queue()?.dir)?;
    let detail = ledger::show(store.conn(), &store::resolve(store.conn(), id)?)?;
    if as_json {
        print_json(&detail)?;
        return Ok(exit::PASS);
    }
    describe(&detail.run);
    println!("events:");
    for event in &detail.events {
        let data = if event.data.is_null() { String::new() } else { format!("  {}", event.data) };
        println!("  {}  {}{data}", context::stamp(event.at), event.kind);
    }
    for resource in &detail.resources {
        println!("resource: {} {} is {} ({} MiB reserved)", resource.kind, resource.name, resource.state, resource.memory_mb);
    }
    for incident in &detail.incidents {
        println!("incident: {} at {}  {}", incident.kind, context::stamp(incident.at), incident.detail);
    }
    for child in &detail.children {
        println!("child: {}", line(child));
    }
    Ok(exit::PASS)
}

pub fn explain(id: &str, as_json: bool) -> Result<i32, String> {
    let store = reading(&context::queue()?.dir)?;
    let explanation = ledger::explain(store.conn(), &store::resolve(store.conn(), id)?)?;
    if as_json {
        print_json(&explanation)?;
        return Ok(exit::PASS);
    }
    println!("run {}: {}", &explanation.run.id[..8], explanation.verdict);
    for (title, lines) in [("evidence", &explanation.evidence), ("not known", &explanation.unknown)] {
        if !lines.is_empty() {
            println!("{title}:");
            lines.iter().for_each(|line| println!("  - {line}"));
        }
    }
    for (moment, machine) in [("admitted", &explanation.admitted_with), ("ended", &explanation.ended_with)] {
        if let Some(machine) = machine {
            println!("machine when it {moment}: {}", serde_json::to_string(machine).map_err(|e| e.to_string())?);
        }
    }
    for near in &explanation.neighbours {
        let used = near.peak_rss_mb.map_or("use unknown".to_string(), |mb| format!("peak {mb} MiB"));
        println!("at the same time: {} {} ({}), {} together, {used}", &near.id[..8], near.label, near.profile, seconds(near.overlap_seconds));
    }
    for resource in &explanation.resources_held {
        println!("held meanwhile: {} {} ({} MiB)", resource.kind, resource.name, resource.memory_mb);
    }
    for incident in &explanation.incidents {
        println!("incident: {} at {}  {}", incident.kind, context::stamp(incident.at), incident.detail);
    }
    Ok(exit::PASS)
}

/// One record as a line of `runs logs --json` (`run-log-record`).
fn json_record(record: &logs::Record) -> String {
    let line = forjen_contract::run::LogRecord { seq: Some(record.seq), ms: record.ms, stream: record.stream.clone(), text: record.text.clone() };
    serde_json::to_string(&line).unwrap_or_default()
}

fn cannot_print(error: std::io::Error) -> String {
    format!("the log could not be printed whole: {error}")
}

/// Prints the records of a run after position `after`. The position of the last one printed, and whether
/// anybody still reads.
fn print_records(home: &Path, id: &str, after: Option<u64>, as_json: bool) -> Result<(Option<u64>, bool), String> {
    let records = logs::read_after(home, id, after);
    let mut out = std::io::stdout().lock();
    let mut last = after;
    for record in &records {
        let written = if as_json {
            writeln!(out, "{}", json_record(record))
        } else if record.stream == "gap" {
            writeln!(out, "[forjen: {}]", record.text)
        } else {
            writeln!(out, "{}", record.text)
        };
        if !say::still_read(written).map_err(cannot_print)? {
            return Ok((last, false));
        }
        last = Some(record.seq);
    }
    Ok((last, true))
}

/// The records of the last `bytes` of a run's log, as JSON lines with their positions.
fn print_tail_records(home: &Path, id: &str, bytes: usize) -> Result<(), String> {
    let records = logs::read_after(home, id, None);
    let mut size = 0;
    let mut start = records.len();
    for record in records.iter().rev() {
        size += record.text.len() + 1;
        if size > bytes && start < records.len() {
            break;
        }
        start -= 1;
    }
    let mut out = std::io::stdout().lock();
    for record in &records[start..] {
        if !say::still_read(writeln!(out, "{}", json_record(record))).map_err(cannot_print)? {
            break;
        }
    }
    Ok(())
}

pub fn logs(id: &str, follow: bool, tail: Option<usize>, as_json: bool, after: Option<u64>) -> Result<i32, String> {
    let home = context::queue()?.dir;
    let store = reading(&home)?;
    let id = store::resolve(store.conn(), id)?;
    let ended = |store: &Store| store::get(store.conn(), &id).ok().flatten().is_none_or(|row| row.view.state.is_final());
    if let Some(bytes) = tail {
        if as_json {
            print_tail_records(&home, &id, bytes)?;
        } else {
            print!("{}", logs::tail(&home, &id, bytes));
        }
        return Ok(exit::PASS);
    }
    let mut seen = after;
    loop {
        // Read the state first: what a run wrote before it ended is then never missed.
        let done = !follow || ended(&store) || engine::stopping();
        let (last, read) = print_records(&home, &id, seen, as_json)?;
        if !read {
            return Ok(exit::PASS);
        }
        seen = last;
        if done {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if seen.is_none()
        && after.is_none()
        && let Some(row) = store::get(store.conn(), &id)?
    {
        if row.view.log == "remote" {
            // The log is where the run happened. Read from there when this queue knows the way.
            return match crate::remote::of_origin(&row.view.origin) {
                Some(machine) => crate::remote::forward(&machine, &crate::remote::without_remote(&std::env::args().skip(1).collect::<Vec<_>>())),
                None => {
                    eprintln!(
                        "forjen: the log of run {} is on the machine that ran it ({}): `forjen runs logs {} --remote MACHINE`",
                        &id[..8],
                        row.view.origin,
                        &id[..8]
                    );
                    Ok(exit::FAIL)
                }
            };
        }
        eprintln!("forjen: run {} has no output to show (log: {})", &id[..8], row.view.log);
    }
    Ok(exit::PASS)
}

fn input(path: &str) -> Result<Box<dyn BufRead>, String> {
    if path == "-" {
        return Ok(Box::new(std::io::BufReader::new(std::io::stdin())));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    Ok(Box::new(std::io::BufReader::new(file)))
}

pub fn export(since_hours: Option<f64>, out: Option<&Path>) -> Result<i32, String> {
    let store = reading(&context::queue()?.dir)?;
    let since = since_hours.map(|hours| sys::now() - hours * 3600.0);
    let written = match out {
        Some(path) => {
            let mut file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
            ledger::export(store.conn(), since, &mut file)?
        }
        None => ledger::export(store.conn(), since, &mut say::Out)?,
    };
    eprintln!("forjen: exported {written} run(s)");
    Ok(exit::PASS)
}

/// The runs of this machine's ledger since a moment, as `runs export` writes them. A machine with no
/// ledger has none.
pub fn since(at: f64) -> Result<Vec<RunView>, String> {
    let Some(store) = Store::read_only(&context::queue()?.dir)? else { return Ok(Vec::new()) };
    ledger::finished_since(store.conn(), at)
}

/// The resources the runs of `since` registered, released or not.
pub fn resources_since(at: f64) -> Result<Vec<forjen_contract::run::ResourceView>, String> {
    let Some(store) = Store::read_only(&context::queue()?.dir)? else { return Ok(Vec::new()) };
    let rows = store::resources(store.conn(), "run IN (SELECT id FROM runs WHERE ended IS NOT NULL AND requested >= ?1)", &[&at])?;
    Ok(rows.into_iter().map(|(view, _)| view).collect())
}

pub fn import(path: &str) -> Result<i32, String> {
    let mut store = Store::open(&context::queue()?.dir)?;
    let done = ledger::import(&mut store, &mut input(path)?, None)?;
    println!("imported {} run(s); {} were already here or not finished where they came from", done.added, done.skipped);
    Ok(exit::PASS)
}

/// The largest report of other systems' runs that is read at once.
const OBSERVE_MAX: u64 = 16 * 1024 * 1024;

/// Records what another system reports about a run it made: one JSON document, or one per line.
pub fn observe(path: &str) -> Result<i32, String> {
    let mut text = String::new();
    let read = input(path)?.take(OBSERVE_MAX + 1).read_to_string(&mut text).map_err(|e| format!("{path}: {e}"))?;
    if read as u64 > OBSERVE_MAX {
        return Err(format!("{path} is larger than {} MiB: report the runs in several files", OBSERVE_MAX / 1024 / 1024));
    }
    let reports: Vec<ExternalRun> = match serde_json::from_str::<ExternalRun>(&text) {
        Ok(one) => vec![one],
        Err(whole) => {
            let lines: Result<Vec<ExternalRun>, _> = text.lines().filter(|line| !line.trim().is_empty()).map(serde_json::from_str).collect();
            lines.map_err(|_| format!("{path} is not a run report (forjen schema external-run): {whole}"))?
        }
    };
    let store = Store::open(&context::queue()?.dir)?;
    let origin = sys::hostname();
    for report in &reports {
        println!("{}", ledger::observe(store.conn(), &origin, report)?);
    }
    Ok(exit::PASS)
}

pub fn prune() -> Result<i32, String> {
    let home = context::queue()?.dir;
    let (store, config) = (Store::open(&home)?, Config::load(&home)?);
    let done = retention::prune(&store, &config, &home)?;
    println!("removed {} run(s) past {} days and the logs of {} run(s)", done.runs_removed, config.history_days, done.logs_removed);
    Ok(exit::PASS)
}

/// Asks the engine for something on behalf of whoever is at this terminal.
pub fn operate(ctx: &Ctx, id: Option<String>, action: &str, target: &str, params: serde_json::Value, as_json: bool) -> Result<i32, String> {
    let origin = Origin::locate(ctx)?;
    let mut store = Store::open(&origin.engine.home)?;
    let id = id.unwrap_or_else(sys::new_id);
    let done = control::operate(&mut store, &Ask_ { id: &id, action, target, params, actor: &origin.actor() })?;
    if as_json {
        print_json(&done)?;
    } else if done.state == "rejected" {
        eprintln!("forjen: not done ({}): {}", done.code, done.message);
    } else {
        println!("{}: {} {}", done.state, done.action, done.target);
    }
    Ok(if done.state == "rejected" { REFUSED } else { exit::PASS })
}

pub fn snapshot(history: u32) -> Result<i32, String> {
    let queue = context::queue()?;
    print_json(&control::snapshot(&queue, &Config::load(&queue.dir)?, history)?)?;
    Ok(exit::PASS)
}

pub fn status() -> Result<i32, String> {
    let queue = context::queue()?;
    let config = Config::load(&queue.dir)?;
    let picture = control::snapshot(&queue, &config, 5)?;
    let host = &picture.host;
    let known = |value: Option<u64>| value.map_or("unknown".to_string(), |mb| format!("{mb} MiB"));
    println!(
        "{} ({}, {}): {} cores, memory {} of {} available",
        host.id,
        host.platform,
        picture.role,
        host.cores,
        known(host.available_mb),
        known(host.total_mb)
    );
    if !host.limited_by.is_empty() {
        println!("  limited by {}", host.limited_by);
    }
    if !host.unknown.is_empty() {
        println!("  not measurable here: {}", host.unknown.join(", "));
    }
    let capacity = &picture.capacity;
    println!(
        "background {} of {} slot(s), short lane {} of {}; memory: {} MiB promised to runs, {} MiB to their resources, {} MiB to other engines",
        capacity.slots_used,
        capacity.slots_total,
        capacity.interactive_used,
        capacity.interactive_total,
        capacity.reserved_mb,
        capacity.resources_mb,
        capacity.peers_mb
    );
    if capacity.disk_promised_mb + capacity.tmpfs_promised_mb > 0 {
        println!("storage promised and not yet written: {} MiB of disk, {} MiB of tmpfs", capacity.disk_promised_mb, capacity.tmpfs_promised_mb);
    }
    if !config.enabled {
        println!("admission is off (config.toml): runs are recorded and never wait");
    }
    if let Some(pause) = &picture.pause {
        println!("new admissions are paused until {} (by {})", context::stamp(pause.until), pause.actor);
    }
    for (profile, admits) in &capacity.admits {
        let answer = if admits.workers > 0 { format!("would start with {} worker(s)", admits.workers) } else { admits.reason.clone() };
        println!("  {profile:<12} {answer}");
    }
    println!("{} open run(s):", picture.active.len());
    picture.active.iter().for_each(|run| println!("  {}", line(run)));
    for resource in &picture.resources {
        println!("resource: {} {} is {} (run {})", resource.kind, resource.name, resource.state, &resource.run[..resource.run.len().min(8)]);
    }
    Ok(exit::PASS)
}

pub fn reservations() -> Result<i32, String> {
    let home = context::queue()?.dir;
    let config = Config::load(&home)?;
    let held = match Store::read_only(&home)? {
        Some(store) => queue::reservations(store.conn(), &config)?,
        None => forjen_contract::run::Reservations { schema: 1, ..Default::default() },
    };
    println!("{}", serde_json::to_string(&held).map_err(|e| e.to_string())?);
    Ok(exit::PASS)
}

/// Closes the runs whose supervisors died and releases what they provably left behind.
pub fn reconcile(as_json: bool, adopt: bool) -> Result<i32, String> {
    let home = context::queue()?.dir;
    let (mut store, config) = (Store::open(&home)?, Config::load(&home)?);
    if adopt {
        // All of it or none: a queue half taken over would belong to neither machine.
        let machine = forjen_engine::host::machine_id();
        let closed = store.atomically(|conn| forjen_engine::store::adopt_machine(conn, &machine))?;
        eprintln!("forjen: this queue is now this machine's; {closed} run(s) the other machine left open were closed as abandoned");
    }
    let report = reconcile::everything(&store, &config, &home)?;
    if as_json {
        print_json(&report)?;
        return Ok(exit::PASS);
    }
    println!(
        "{} run(s) closed as abandoned, {} left open with live processes, {} process(es) stopped, {} resource(s) released, {} pending",
        report.abandoned.len(),
        report.orphaned.len(),
        report.processes_stopped,
        report.resources_released,
        report.resources_pending
    );
    for unproven in &report.unproven {
        println!("  not touched: processes {:?} may be what run {} left, and nothing proves it", unproven.pids, &unproven.run[..8]);
    }
    for found in &report.unowned {
        let size = sizes(&found.used).unwrap_or_else(|| "size unknown".to_string());
        println!("  not touched: {} `{}` ({size}) exists and no run registered it", found.kind, found.name);
    }
    Ok(exit::PASS)
}

pub fn maintain(as_json: bool, quiet: bool, every: Option<u64>) -> Result<i32, String> {
    let home = context::queue()?.dir;
    let (store, config) = (Store::open(&home)?, Config::load(&home)?);
    if every.is_some() {
        forjen_engine::maintain::expect_every(store.conn(), every)?;
    }
    let report = forjen_engine::maintain::run(&store, &config, &home)?;
    if as_json {
        print_json(&report)?;
        return Ok(exit::PASS);
    }
    let done = &report.reconciled;
    let nothing = done.abandoned.is_empty() && done.resources_released == 0 && report.pruned.runs_removed + report.pruned.logs_removed == 0;
    if !(quiet && nothing) {
        println!(
            "{} run(s) closed as abandoned, {} resource(s) released, {} pending; {} run(s) and {} log(s) past their retention removed",
            done.abandoned.len(),
            done.resources_released,
            done.resources_pending,
            report.pruned.runs_removed,
            report.pruned.logs_removed
        );
    }
    Ok(exit::PASS)
}

/// Prints the run this process belongs to. Quiet and exit 1 when it belongs to none.
pub fn current() -> Result<i32, String> {
    let Some(store) = Store::read_only(&context::queue()?.dir)? else {
        return Ok(exit::FAIL);
    };
    let table = forjen_engine::procs::table().ok_or("the processes of this machine cannot be listed here")?;
    match ledger::run_of_process(store.conn(), &table, std::process::id() as i32)? {
        Some(id) => {
            println!("{id}");
            Ok(exit::PASS)
        }
        None => Ok(exit::FAIL),
    }
}

pub fn profiles() -> Result<i32, String> {
    let config = Config::load(&context::queue()?.dir)?;
    for name in config.profile_names() {
        let Some(profile) = config.profile(&name) else { continue };
        let room = if profile.admitted {
            format!(
                "{}-{} worker(s), {} MiB + {} MiB per worker",
                profile.min_workers, profile.max_workers, profile.memory_mb, profile.worker_memory_mb
            )
        } else {
            "never waits".to_string()
        };
        println!("{name:<12} {room}{}", if profile.interactive { ", short lane" } else { "" });
    }
    Ok(exit::PASS)
}

/// Sizes by dimension, for a person: `300 MiB of memory, 12 MiB of tmpfs`. Nothing when none is known.
fn sizes(used: &Used) -> Option<String> {
    let parts: Vec<String> = [("memory", used.memory_mb), ("disk", used.disk_mb), ("tmpfs", used.tmpfs_mb)]
        .into_iter()
        .filter_map(|(name, mb)| mb.map(|mb| format!("{mb} MiB of {name}")))
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

pub struct ResourceArgs {
    pub kind: String,
    pub name: String,
    pub run: Option<String>,
    pub memory_mb: u64,
    pub disk_mb: u64,
    pub tmpfs_mb: u64,
    pub note: String,
}

/// The run a resource belongs to: named, or the one this command is running inside.
fn owner(run: Option<String>) -> Result<String, String> {
    run.or_else(|| std::env::var("FORJEN_RUN_ID").ok())
        .ok_or_else(|| "a resource belongs to a run: pass --run, or call this from inside `forjen run`".to_string())
}

pub fn resource_register(args: ResourceArgs) -> Result<i32, String> {
    let store = Store::open(&context::queue()?.dir)?;
    let run = store::resolve(store.conn(), &owner(args.run)?)?;
    let request = resources::Request {
        run: &run,
        kind: &args.kind,
        name: &args.name,
        memory_mb: args.memory_mb,
        disk_mb: args.disk_mb,
        tmpfs_mb: args.tmpfs_mb,
        note: &args.note,
    };
    // The token goes on the resource itself (a label, a comment): it is what proves ownership later.
    println!("{}", resources::register(store.conn(), &request)?.token);
    Ok(exit::PASS)
}

pub fn resource_tempdir(run: Option<String>) -> Result<i32, String> {
    let home = context::queue()?.dir;
    let store = Store::open(&home)?;
    let run = store::resolve(store.conn(), &owner(run)?)?;
    println!("{}", resources::tempdir(store.conn(), &home, &run)?.0.display());
    Ok(exit::PASS)
}

pub fn resource_release(kind: &str, name: &str) -> Result<i32, String> {
    let home = context::queue()?.dir;
    let (store, config) = (Store::open(&home)?, Config::load(&home)?);
    println!("{}", resources::released_by_owner(store.conn(), &config, &home, kind, name)?);
    Ok(exit::PASS)
}

pub fn resource_list(all: bool, as_json: bool) -> Result<i32, String> {
    let home = context::queue()?.dir;
    let found = match Store::read_only(&home)? {
        Some(store) => store::resources(store.conn(), if all { "1 = 1" } else { "released IS NULL" }, &[])?,
        None => Vec::new(),
    };
    let views: Vec<_> = found.into_iter().map(|(view, _)| view).collect();
    if as_json {
        print_json(&views)?;
        return Ok(exit::PASS);
    }
    if views.is_empty() {
        println!("no resources are registered");
    }
    for view in &views {
        let reserved = Used { memory_mb: Some(view.memory_mb), disk_mb: Some(view.disk_mb), tmpfs_mb: Some(view.tmpfs_mb) };
        let reserved = sizes(&Used {
            memory_mb: reserved.memory_mb.filter(|mb| *mb > 0),
            disk_mb: reserved.disk_mb.filter(|mb| *mb > 0),
            tmpfs_mb: reserved.tmpfs_mb.filter(|mb| *mb > 0),
        })
        .map_or("nothing reserved".to_string(), |text| format!("reserved {text}"));
        let used = sizes(&view.used).map_or(String::new(), |text| format!(", using {text}"));
        println!("{:<9} {} {}  run {}  {reserved}{used}", view.state, view.kind, view.name, &view.run[..view.run.len().min(8)]);
    }
    Ok(exit::PASS)
}
