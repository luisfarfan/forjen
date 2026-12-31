//! The ledger: one SQLite file per machine with every run, what happened to it, what it used and what it
//! left behind. It is the queue while a run is open and the history once it is final; nothing is moved
//! between the two, so a run has one identity for life.
//!
//! Rows are only ever added or completed. The single removal is retention (`retention::prune`), which a
//! person configures. Output is not here: logs are files beside the database (`logs`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use forjen_contract::run::{
    Cleanup, CodeState, Event, FailureClass, Incident, Pause, Requester, ResourceView, RunKind, RunState, RunView, Sample, Usage, Used,
};
use rusqlite::types::ToSql;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params};

use crate::host::HostSample;
use crate::sys::now;

pub const FILE: &str = "ledger-v1.sqlite3";

/// The version of the tables. A ledger written by a newer FORJEN is refused instead of guessed at.
const VERSION: i64 = 2;

/// What each version added to the one before. A ledger is brought forward one step at a time, inside
/// the transaction that opens it; nothing is ever dropped or rewritten.
const MIGRATIONS: &[(i64, &str)] = &[(
    2,
    "ALTER TABLE resources ADD COLUMN tmpfs_mb INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE resources ADD COLUMN used_memory_mb INTEGER;
     ALTER TABLE resources ADD COLUMN used_disk_mb INTEGER;
     ALTER TABLE resources ADD COLUMN used_tmpfs_mb INTEGER;",
)];

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS runs (
    id TEXT PRIMARY KEY, origin TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL,
    class TEXT, reason TEXT NOT NULL DEFAULT '', cleanup TEXT NOT NULL DEFAULT 'none',
    label TEXT NOT NULL, check_id TEXT NOT NULL DEFAULT '', profile TEXT NOT NULL,
    parent TEXT, retry_of TEXT, attempt INTEGER NOT NULL DEFAULT 1,
    exit_code INTEGER, signal INTEGER,
    requested REAL NOT NULL, order_key REAL NOT NULL, admitted REAL, started REAL, ended REAL,
    priority INTEGER NOT NULL DEFAULT 0, workers INTEGER, memory_mb INTEGER,
    min_workers INTEGER, max_workers INTEGER, exclusive TEXT NOT NULL DEFAULT '', dedup_key TEXT NOT NULL DEFAULT '',
    queue_timeout REAL NOT NULL DEFAULT 0, run_timeout REAL, stall_timeout REAL,
    cancel INTEGER NOT NULL DEFAULT 0, suspend INTEGER NOT NULL DEFAULT 0, members TEXT NOT NULL DEFAULT '{}',
    supervisor INTEGER NOT NULL DEFAULT 0, supervisor_identity TEXT NOT NULL DEFAULT '',
    pgid INTEGER NOT NULL DEFAULT 0, leader_identity TEXT NOT NULL DEFAULT '', boot TEXT NOT NULL DEFAULT '',
    cwd TEXT NOT NULL DEFAULT '', code TEXT NOT NULL DEFAULT '{}', requester TEXT NOT NULL DEFAULT '{}',
    command TEXT NOT NULL DEFAULT '', evidence_key TEXT NOT NULL DEFAULT '', reused_from TEXT,
    usage TEXT NOT NULL DEFAULT '{}', log TEXT NOT NULL DEFAULT 'none', log_bytes INTEGER NOT NULL DEFAULT 0,
    forjen TEXT NOT NULL DEFAULT '', source TEXT
);
CREATE INDEX IF NOT EXISTS runs_open ON runs(ended, order_key);
CREATE INDEX IF NOT EXISTS runs_recent ON runs(requested);
CREATE INDEX IF NOT EXISTS runs_parent ON runs(parent);
CREATE UNIQUE INDEX IF NOT EXISTS runs_source ON runs(source) WHERE source IS NOT NULL;
CREATE TABLE IF NOT EXISTS events (run TEXT NOT NULL, seq INTEGER NOT NULL, at REAL NOT NULL, kind TEXT NOT NULL, data TEXT, PRIMARY KEY (run, seq));
CREATE TABLE IF NOT EXISTS samples (run TEXT NOT NULL, at REAL NOT NULL, data TEXT NOT NULL, PRIMARY KEY (run, at));
CREATE TABLE IF NOT EXISTS resources (
    id TEXT PRIMARY KEY, run TEXT NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL, token TEXT NOT NULL,
    state TEXT NOT NULL, memory_mb INTEGER NOT NULL DEFAULT 0, disk_mb INTEGER NOT NULL DEFAULT 0,
    tmpfs_mb INTEGER NOT NULL DEFAULT 0, created REAL NOT NULL, released REAL,
    used_memory_mb INTEGER, used_disk_mb INTEGER, used_tmpfs_mb INTEGER, note TEXT NOT NULL DEFAULT '');
CREATE UNIQUE INDEX IF NOT EXISTS resources_name ON resources(kind, name) WHERE released IS NULL;
CREATE TABLE IF NOT EXISTS incidents (id INTEGER PRIMARY KEY AUTOINCREMENT, at REAL NOT NULL, run TEXT, kind TEXT NOT NULL, detail TEXT);
CREATE TABLE IF NOT EXISTS operations (
    id TEXT PRIMARY KEY, action TEXT NOT NULL, target TEXT NOT NULL DEFAULT '', params TEXT NOT NULL DEFAULT 'null',
    actor TEXT NOT NULL, requested REAL NOT NULL, state TEXT NOT NULL, code TEXT NOT NULL DEFAULT '', message TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS host_sample (singleton INTEGER PRIMARY KEY CHECK (singleton = 1), data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS pause (singleton INTEGER PRIMARY KEY CHECK (singleton = 1), since REAL NOT NULL, until REAL NOT NULL, actor TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

/// How long an opening ledger keeps trying while another process has the file to itself.
const OPEN_PATIENCE: Duration = Duration::from_secs(15);
/// The same for one that only reads: it has nothing to create, so it gives up sooner.
const READ_PATIENCE: Duration = Duration::from_secs(2);

fn busy(error: &rusqlite::Error) -> bool {
    matches!(error.sqlite_error_code(), Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked))
}

fn sql<T>(result: rusqlite::Result<T>) -> Result<T, String> {
    result.map_err(|e| format!("ledger: {e}"))
}

/// A run with what the engine needs to drive it and other tools never see.
#[derive(Clone, Debug, PartialEq)]
pub struct RunRow {
    pub view: RunView,
    /// Queue position: when it asked, moved earlier by its priority.
    pub order: f64,
    pub min_workers: Option<u32>,
    pub max_workers: Option<u32>,
    pub dedup_key: String,
    pub queue_timeout: f64,
    pub run_timeout: Option<f64>,
    pub stall_timeout: Option<f64>,
    pub supervisor: i32,
    pub supervisor_identity: String,
    pub group: i32,
    pub leader_identity: String,
    pub boot: String,
    /// What an operator asked of it: 0 nothing, 1 cancel, 2 withdraw (leave the queue).
    pub cancel: i64,
    /// An operator asked for its processes to be stopped in place until told otherwise.
    pub suspend: bool,
    /// The processes its supervisor last saw in it, each with its start moment: the proof of ownership
    /// that outlives the supervisor.
    pub members: BTreeMap<i32, String>,
    /// For an observed run: the reporting system and its identifier there.
    pub source: Option<String>,
}

impl RunRow {
    pub fn new(id: &str, origin: &str, label: &str, profile: &str) -> RunRow {
        let at = now();
        RunRow {
            view: RunView {
                id: id.into(),
                origin: origin.into(),
                kind: RunKind::Supervised,
                state: RunState::Requested,
                class: None,
                reason: String::new(),
                cleanup: Cleanup::None,
                label: label.into(),
                check: String::new(),
                profile: profile.into(),
                parent: None,
                retry_of: None,
                attempt: 1,
                exit_code: None,
                signal: None,
                requested: at,
                admitted: None,
                started: None,
                ended: None,
                queue_seconds: 0.0,
                setup_seconds: 0.0,
                run_seconds: 0.0,
                priority: 0,
                position: None,
                workers: None,
                memory_mb: None,
                exclusive: String::new(),
                cancel_requested: false,
                supervised: None,
                cwd: String::new(),
                code: CodeState::default(),
                requester: Requester::default(),
                command: String::new(),
                evidence_key: String::new(),
                reused_from: None,
                usage: Usage::default(),
                log: "none".into(),
                log_bytes: 0,
                forjen: env!("CARGO_PKG_VERSION").into(),
            },
            order: at,
            min_workers: None,
            max_workers: None,
            dedup_key: String::new(),
            queue_timeout: 0.0,
            run_timeout: None,
            stall_timeout: None,
            supervisor: 0,
            supervisor_identity: String::new(),
            group: 0,
            leader_identity: String::new(),
            boot: String::new(),
            cancel: 0,
            suspend: false,
            members: BTreeMap::new(),
            source: None,
        }
    }
}

fn json<T: serde::de::DeserializeOwned + Default>(row: &Row<'_>, column: &str) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    Ok(serde_json::from_str(&text).unwrap_or_default())
}

/// SQLite integers are signed: sizes are stored as such and never negative.
fn size(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<u64>> {
    Ok(row.get::<_, Option<i64>>(column)?.map(|value| value.max(0) as u64))
}

/// The wait for room (asked for → admitted), the preparation (admitted → started) and the run (started →
/// ended). A run never admitted waited until it started or ended. A run another system reported without
/// saying when it started waited for nothing FORJEN saw: its span is unknown, not a wait.
fn timing(view: &mut RunView) {
    let end = view.ended.unwrap_or_else(now);
    let observed = view.kind == RunKind::Observed && view.started.is_none();
    let admitted = view.admitted.or(view.started);
    view.queue_seconds = if observed { 0.0 } else { (admitted.unwrap_or(end) - view.requested).max(0.0) };
    view.setup_seconds = match (view.admitted, view.started) {
        (Some(admitted), Some(started)) => (started - admitted).max(0.0),
        _ => 0.0,
    };
    view.run_seconds = view.started.map_or(0.0, |started| (end - started).max(0.0));
}

fn read(row: &Row<'_>) -> rusqlite::Result<RunRow> {
    let text = |column: &str| row.get::<_, String>(column);
    let mut view = RunView {
        id: text("id")?,
        origin: text("origin")?,
        kind: RunKind::parse(&text("kind")?).unwrap_or(RunKind::Supervised),
        state: RunState::parse(&text("state")?).unwrap_or(RunState::Abandoned),
        class: row.get::<_, Option<String>>("class")?.as_deref().and_then(FailureClass::parse),
        reason: text("reason")?,
        cleanup: Cleanup::parse(&text("cleanup")?).unwrap_or(Cleanup::None),
        label: text("label")?,
        check: text("check_id")?,
        profile: text("profile")?,
        parent: row.get("parent")?,
        retry_of: row.get("retry_of")?,
        attempt: row.get("attempt")?,
        exit_code: row.get("exit_code")?,
        signal: row.get("signal")?,
        requested: row.get("requested")?,
        admitted: row.get("admitted")?,
        started: row.get("started")?,
        ended: row.get("ended")?,
        queue_seconds: 0.0,
        setup_seconds: 0.0,
        run_seconds: 0.0,
        priority: row.get("priority")?,
        position: None,
        workers: row.get("workers")?,
        memory_mb: size(row, "memory_mb")?,
        exclusive: text("exclusive")?,
        cancel_requested: row.get::<_, i64>("cancel")? != 0,
        supervised: None,
        cwd: text("cwd")?,
        code: json(row, "code")?,
        requester: json(row, "requester")?,
        command: text("command")?,
        evidence_key: text("evidence_key")?,
        reused_from: row.get("reused_from")?,
        usage: json(row, "usage")?,
        log: text("log")?,
        log_bytes: size(row, "log_bytes")?.unwrap_or(0),
        forjen: text("forjen")?,
    };
    timing(&mut view);
    Ok(RunRow {
        view,
        order: row.get("order_key")?,
        min_workers: row.get("min_workers")?,
        max_workers: row.get("max_workers")?,
        dedup_key: text("dedup_key")?,
        queue_timeout: row.get("queue_timeout")?,
        run_timeout: row.get("run_timeout")?,
        stall_timeout: row.get("stall_timeout")?,
        supervisor: row.get("supervisor")?,
        supervisor_identity: text("supervisor_identity")?,
        group: row.get("pgid")?,
        leader_identity: text("leader_identity")?,
        boot: text("boot")?,
        cancel: row.get("cancel")?,
        suspend: row.get::<_, i64>("suspend")? != 0,
        members: json(row, "members")?,
        source: row.get("source")?,
    })
}

/// The ledger by the real path of its directory. It is opened refusing links, and that refusal covers
/// the whole path: the way to the queue may go through one (the administrator's, or the system's own),
/// the ledger itself is the file in the directory and never what a link left there points to.
fn in_place(file: &Path) -> PathBuf {
    match (file.parent().and_then(|dir| dir.canonicalize().ok()), file.file_name()) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => file.to_path_buf(),
    }
}

/// Where the ledger of the queue in `dir` is: in the part of a shared queue its users write, or in
/// the directory of a queue that is one user's.
pub fn ledger_file(dir: &Path) -> PathBuf {
    if crate::authority::is_shared(dir) { dir.join(crate::authority::LEDGER_DIR).join(FILE) } else { dir.join(FILE) }
}

/// In a queue several users share, each file of the ledger is one file with one name. A user could
/// remove one and give its name to a file of somebody else's, for whoever opens the ledger next to
/// write in: where the system does not refuse such links there is no shared queue at all
/// ([`crate::authority::links_protected`]), and here what is about to be opened is looked at once more.
fn one_name_each(dir: &Path, file: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    if !crate::authority::is_shared(dir) {
        return Ok(());
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    for suffix in ["", "-wal", "-shm"] {
        let part = file.with_file_name(format!("{name}{suffix}"));
        match std::fs::symlink_metadata(&part) {
            Ok(meta) if !meta.is_file() || meta.nlink() != 1 => {
                return Err(format!("{}: not a file with one name: it is not opened", part.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The file of a ledger may be written by every user of a shared queue, so nothing in it is taken
/// for part of the program: triggers and views, which FORJEN never makes, do not run, what the
/// schema says is not trusted, and the file's own structure cannot be rewritten through SQL.
fn guard(conn: &Connection) -> rusqlite::Result<()> {
    use rusqlite::config::DbConfig;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    Ok(())
}

pub struct Store {
    conn: Connection,
    pub dir: PathBuf,
}

impl Store {
    /// Opens the machine's ledger in `dir`, creating it and bringing its tables up to date.
    pub fn open(dir: &Path) -> Result<Store, String> {
        let fresh = !dir.exists();
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if fresh {
            restrict(dir, 0o700);
        }
        let file = ledger_file(dir);
        // The file exists with its permissions before SQLite opens it: the journal files SQLite makes
        // beside it take theirs from it, and in a queue several users share each must be able to write them.
        one_name_each(dir, &file)?;
        crate::sys::append_to(&file, crate::sys::modes(dir).ledger).map_err(|e| format!("{}: {e}", file.display()))?;
        // Several processes may open a ledger that does not exist yet at the same moment. Creating it
        // and switching its journal need the file to themselves for an instant, and SQLite answers
        // "locked" to the others at once instead of waiting: they try again.
        let deadline = Instant::now() + OPEN_PATIENCE;
        loop {
            match Store::prepare(&file) {
                Ok(Ok(conn)) => return Ok(Store { conn, dir: dir.to_path_buf() }),
                Ok(Err(newer)) => {
                    return Err(format!("{}: written by a newer FORJEN (ledger version {newer}); update FORJEN on this machine", file.display()));
                }
                Err(error) if busy(&error) && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
                Err(error) => return Err(format!("{}: {error}", file.display())),
            }
        }
    }

    /// A connection with the tables in place, or the version of a ledger too new to be read.
    fn prepare(file: &Path) -> rusqlite::Result<Result<Connection, i64>> {
        let flags =
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let mut conn = Connection::open_with_flags(in_place(file), flags)?;
        guard(&conn)?;
        conn.busy_timeout(Duration::from_secs(10))?;
        let mode: String = conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            conn.pragma_update(None, "journal_mode", "WAL")?;
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > VERSION {
            return Ok(Err(version));
        }
        if version == 0 {
            tx.execute_batch(SCHEMA)?;
        } else {
            for (_, step) in MIGRATIONS.iter().filter(|(to, _)| *to > version) {
                tx.execute_batch(step)?;
            }
        }
        if version < VERSION {
            tx.pragma_update(None, "user_version", VERSION)?;
        }
        tx.commit()?;
        Ok(Ok(conn))
    }

    /// Opens an existing ledger for reading. Nothing is created, migrated or written: looking at a
    /// machine never changes it. `None` when the machine has no ledger.
    pub fn read_only(dir: &Path) -> Result<Option<Store>, String> {
        let file = ledger_file(dir);
        if !file.is_file() {
            return Ok(None);
        }
        one_name_each(dir, &file)?;
        // Another process may be creating this ledger right now. For an instant SQLite answers "locked"
        // at once while the journal is switched: that is waited for. And until the tables are committed
        // the file has none: that is a machine with no ledger yet, not a ledger of another version.
        let deadline = Instant::now() + READ_PATIENCE;
        let (conn, version) = loop {
            match Store::look(&file) {
                Err(error) if busy(&error) && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
                looked => break looked.map_err(|e| format!("{}: {e}", file.display()))?,
            }
        };
        let Some(version) = version else {
            return Ok(None);
        };
        if version != VERSION {
            return Err(format!("{}: ledger version {version}, this FORJEN reads version {VERSION}", file.display()));
        }
        Ok(Some(Store { conn, dir: dir.to_path_buf() }))
    }

    /// A connection that cannot write, and the version of the ledger behind it: none while the file
    /// has no tables. A file that has tables and no version is not a ledger in the making, and keeps
    /// its version 0 to be refused by.
    fn look(file: &Path) -> rusqlite::Result<(Connection, Option<i64>)> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let conn = Connection::open_with_flags(in_place(file), flags)?;
        guard(&conn)?;
        conn.busy_timeout(Duration::from_secs(2))?;
        let version = {
            // One snapshot for both answers: a new ledger commits its tables and its version together.
            let snapshot = conn.unchecked_transaction()?;
            let version: i64 = snapshot.query_row("PRAGMA user_version", [], |row| row.get(0))?;
            let tables: i64 = snapshot.query_row("SELECT COUNT(*) FROM sqlite_master", [], |row| row.get(0))?;
            (version != 0 || tables != 0).then_some(version)
        };
        Ok((conn, version))
    }

    /// Runs `work` holding the write lock from its first statement, so a decision and the write that
    /// follows from it see the same queue.
    pub fn atomically<T>(&mut self, work: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        let tx = sql(self.conn.transaction_with_behavior(TransactionBehavior::Immediate))?;
        let value = work(&tx)?;
        sql(tx.commit())?;
        Ok(value)
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }
}

/// Ties the queue to the machine it counts. A directory reached from two machines (a shared or mounted
/// home) would otherwise be one queue for two memories, each closing the other's runs as dead.
/// A machine that cannot name itself is not checked.
pub fn bind_machine(conn: &Connection, machine: &str) -> Result<(), String> {
    let known = meta(conn, "machine").unwrap_or_default();
    if machine.is_empty() || known == machine {
        return Ok(());
    }
    if known.is_empty() {
        return set_meta(conn, "machine", machine);
    }
    let open: i64 = sql(conn.query_row("SELECT COUNT(*) FROM runs WHERE ended IS NULL AND kind = 'supervised'", [], |row| row.get(0)))?;
    if open > 0 {
        return Err(format!(
            "this queue belongs to another machine, which has {open} run(s) open in it: two machines cannot share a queue. \
             If that machine no longer uses this directory, `forjen engine reconcile --adopt` closes them and keeps the queue here"
        ));
    }
    set_meta(conn, "machine", machine)?;
    incident(conn, None, "queue-moved", serde_json::json!({ "from": known, "to": machine }))
}

/// Takes a queue over from the machine that left it: its open runs are closed as what they are here,
/// abandoned. Returns how many. Only for an operator who knows that machine is gone.
pub fn adopt_machine(conn: &Connection, machine: &str) -> Result<usize, String> {
    let known = meta(conn, "machine").unwrap_or_default();
    if machine.is_empty() || known.is_empty() || known == machine {
        return Ok(0);
    }
    let reason = "it was open when this queue was taken over from another machine";
    let ending = Ending { state: RunState::Abandoned, class: Some(FailureClass::Infrastructure), exit_code: None, signal: None, reason };
    let mut closed = 0;
    for row in open_runs(conn)?.into_iter().filter(|row| row.view.kind == RunKind::Supervised) {
        closed += usize::from(finish(conn, &row.view.id, &ending)?);
    }
    set_meta(conn, "machine", machine)?;
    incident(conn, None, "queue-adopted", serde_json::json!({ "from": known, "to": machine, "closed": closed }))?;
    Ok(closed)
}

fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

fn as_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "{}".into())
}

pub fn insert(conn: &Connection, row: &RunRow) -> Result<(), String> {
    let v = &row.view;
    let fields: Vec<(&str, Box<dyn ToSql>)> = vec![
        ("id", Box::new(v.id.clone())),
        ("origin", Box::new(v.origin.clone())),
        ("kind", Box::new(v.kind.as_str())),
        ("state", Box::new(v.state.as_str())),
        ("class", Box::new(v.class.map(FailureClass::as_str))),
        ("reason", Box::new(v.reason.clone())),
        ("label", Box::new(v.label.clone())),
        ("check_id", Box::new(v.check.clone())),
        ("profile", Box::new(v.profile.clone())),
        ("parent", Box::new(v.parent.clone())),
        ("retry_of", Box::new(v.retry_of.clone())),
        ("attempt", Box::new(v.attempt)),
        ("exit_code", Box::new(v.exit_code)),
        ("requested", Box::new(v.requested)),
        ("order_key", Box::new(row.order)),
        ("started", Box::new(v.started)),
        ("ended", Box::new(v.ended)),
        ("priority", Box::new(v.priority)),
        ("min_workers", Box::new(row.min_workers)),
        ("max_workers", Box::new(row.max_workers)),
        ("exclusive", Box::new(v.exclusive.clone())),
        ("dedup_key", Box::new(row.dedup_key.clone())),
        ("queue_timeout", Box::new(row.queue_timeout)),
        ("run_timeout", Box::new(row.run_timeout)),
        ("stall_timeout", Box::new(row.stall_timeout)),
        ("supervisor", Box::new(row.supervisor)),
        ("supervisor_identity", Box::new(row.supervisor_identity.clone())),
        ("boot", Box::new(row.boot.clone())),
        ("cwd", Box::new(v.cwd.clone())),
        ("code", Box::new(as_json(&v.code))),
        ("requester", Box::new(as_json(&v.requester))),
        ("command", Box::new(v.command.clone())),
        ("evidence_key", Box::new(v.evidence_key.clone())),
        ("reused_from", Box::new(v.reused_from.clone())),
        ("forjen", Box::new(v.forjen.clone())),
        ("source", Box::new(row.source.clone())),
    ];
    let names: Vec<&str> = fields.iter().map(|(name, _)| *name).collect();
    let marks: Vec<String> = (1..=fields.len()).map(|n| format!("?{n}")).collect();
    let values: Vec<&dyn ToSql> = fields.iter().map(|(_, value)| value.as_ref()).collect();
    sql(conn.execute(&format!("INSERT INTO runs ({}) VALUES ({})", names.join(", "), marks.join(", ")), values.as_slice()))?;
    Ok(())
}

/// Sets columns of one run. `guard` is an extra condition, so a change applies only to the state it
/// was decided for. True when a row changed.
pub fn update(conn: &Connection, id: &str, guard: &str, fields: &[(&str, &dyn ToSql)]) -> Result<bool, String> {
    let sets: Vec<String> = fields.iter().enumerate().map(|(n, (name, _))| format!("{name} = ?{}", n + 1)).collect();
    let mut values: Vec<&dyn ToSql> = fields.iter().map(|(_, value)| *value).collect();
    values.push(&id);
    let condition = if guard.is_empty() { String::new() } else { format!(" AND {guard}") };
    let statement = format!("UPDATE runs SET {} WHERE id = ?{}{condition}", sets.join(", "), values.len());
    Ok(sql(conn.execute(&statement, values.as_slice()))? > 0)
}

/// What a run ended as.
pub struct Ending<'a> {
    pub state: RunState,
    pub class: Option<FailureClass>,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub reason: &'a str,
}

/// Closes a run. Only an open run can be closed: the first to write its ending wins, and a late writer
/// (a supervisor that woke up after being given up on) changes nothing.
pub fn finish(conn: &Connection, id: &str, ending: &Ending<'_>) -> Result<bool, String> {
    let class = ending.class.map(FailureClass::as_str);
    let fields: [(&str, &dyn ToSql); 6] = [
        ("state", &ending.state.as_str()),
        ("class", &class),
        ("exit_code", &ending.exit_code),
        ("signal", &ending.signal),
        ("reason", &ending.reason),
        ("ended", &now()),
    ];
    let closed = update(conn, id, "ended IS NULL", &fields)?;
    if closed {
        event(
            conn,
            id,
            ending.state.as_str(),
            serde_json::json!({ "reason": ending.reason, "exit_code": ending.exit_code, "signal": ending.signal }),
        )?;
    }
    Ok(closed)
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<RunRow>, String> {
    sql(conn.query_row("SELECT * FROM runs WHERE id = ?1", params![id], read).optional())
}

/// The runs that match a condition written by this crate (never by a caller's text).
pub fn select(conn: &Connection, condition: &str, values: &[&dyn ToSql]) -> Result<Vec<RunRow>, String> {
    let mut statement = sql(conn.prepare(&format!("SELECT * FROM runs WHERE {condition}")))?;
    let rows = sql(statement.query_map(values, read))?;
    sql(rows.collect())
}

/// Every run that is not final, in queue order.
pub fn open_runs(conn: &Connection) -> Result<Vec<RunRow>, String> {
    select(conn, "ended IS NULL ORDER BY order_key, id", &[])
}

/// Resolves a prefix of an identifier (at least four characters) to the one run it names.
pub fn resolve(conn: &Connection, prefix: &str) -> Result<String, String> {
    if prefix.len() < 4 || !prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("`{prefix}` is not a run identifier: give at least its first four characters"));
    }
    let like = format!("{}%", prefix.to_lowercase());
    let mut statement = sql(conn.prepare("SELECT id FROM runs WHERE id LIKE ?1 LIMIT 2"))?;
    let found: Vec<String> = sql(sql(statement.query_map(params![like], |row| row.get(0)))?.collect())?;
    match found.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!("no run starts with `{prefix}`")),
        _ => Err(format!("more than one run starts with `{prefix}`: give more characters")),
    }
}

pub fn event(conn: &Connection, run: &str, kind: &str, data: serde_json::Value) -> Result<(), String> {
    let data = (!data.is_null()).then(|| data.to_string());
    sql(conn.execute(
        "INSERT INTO events (run, seq, at, kind, data) VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM events WHERE run = ?1), ?2, ?3, ?4)",
        params![run, now(), kind, data],
    ))?;
    Ok(())
}

pub fn events(conn: &Connection, run: &str) -> Result<Vec<Event>, String> {
    let mut statement = sql(conn.prepare("SELECT seq, at, kind, data FROM events WHERE run = ?1 ORDER BY seq"))?;
    let rows = sql(statement.query_map(params![run], |row| {
        let data: Option<String> = row.get(3)?;
        Ok(Event {
            seq: row.get(0)?,
            at: row.get(1)?,
            kind: row.get(2)?,
            data: data.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default(),
        })
    }))?;
    sql(rows.collect())
}

pub fn add_sample(conn: &Connection, run: &str, sample: &Sample) -> Result<(), String> {
    let data = serde_json::to_string(sample).map_err(|e| e.to_string())?;
    sql(conn.execute("INSERT OR REPLACE INTO samples (run, at, data) VALUES (?1, ?2, ?3)", params![run, sample.at, data]))?;
    Ok(())
}

pub fn samples(conn: &Connection, run: &str) -> Result<Vec<Sample>, String> {
    let mut statement = sql(conn.prepare("SELECT data FROM samples WHERE run = ?1 ORDER BY at"))?;
    let rows = sql(statement.query_map(params![run], |row| row.get::<_, String>(0)))?;
    Ok(rows.flatten().filter_map(|text| serde_json::from_str(&text).ok()).collect())
}

/// Keeps one sample in two of a run: called when a long run has too many, so its series stays bounded.
pub fn thin_samples(conn: &Connection, run: &str) -> Result<(), String> {
    sql(conn.execute(
        "DELETE FROM samples WHERE run = ?1 AND at IN (SELECT at FROM (SELECT at, ROW_NUMBER() OVER (ORDER BY at) AS n FROM samples WHERE run = ?1) WHERE n % 2 = 0)",
        params![run],
    ))?;
    Ok(())
}

pub fn incident(conn: &Connection, run: Option<&str>, kind: &str, detail: serde_json::Value) -> Result<(), String> {
    sql(conn.execute("INSERT INTO incidents (at, run, kind, detail) VALUES (?1, ?2, ?3, ?4)", params![now(), run, kind, detail.to_string()]))?;
    Ok(())
}

pub fn incidents(conn: &Connection, condition: &str, values: &[&dyn ToSql]) -> Result<Vec<Incident>, String> {
    let mut statement = sql(conn.prepare(&format!("SELECT at, run, kind, detail FROM incidents WHERE {condition} ORDER BY at")))?;
    let rows = sql(statement.query_map(values, |row| {
        let detail: Option<String> = row.get(3)?;
        Ok(Incident {
            at: row.get(0)?,
            run: row.get(1)?,
            kind: row.get(2)?,
            detail: detail.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default(),
        })
    }))?;
    sql(rows.collect())
}

/// The last measurement of the machine any supervisor took.
pub fn host_sample(conn: &Connection) -> Option<HostSample> {
    let text: String = conn.query_row("SELECT data FROM host_sample WHERE singleton = 1", [], |row| row.get(0)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn put_host_sample(conn: &Connection, sample: &HostSample) -> Result<(), String> {
    let data = serde_json::to_string(sample).map_err(|e| e.to_string())?;
    sql(conn.execute("INSERT OR REPLACE INTO host_sample (singleton, data) VALUES (1, ?1)", params![data]))?;
    Ok(())
}

/// The operator's pause of new admissions, while it lasts.
pub fn pause(conn: &Connection) -> Option<Pause> {
    conn.query_row("SELECT since, until, actor FROM pause WHERE singleton = 1 AND until > ?1", params![now()], |row| {
        Ok(Pause { since: row.get(0)?, until: row.get(1)?, actor: row.get(2)? })
    })
    .ok()
}

pub fn set_pause(conn: &Connection, value: Option<&Pause>) -> Result<(), String> {
    sql(conn.execute("DELETE FROM pause", []))?;
    if let Some(pause) = value {
        sql(
            conn.execute("INSERT INTO pause (singleton, since, until, actor) VALUES (1, ?1, ?2, ?3)", params![pause.since, pause.until, pause.actor])
        )?;
    }
    Ok(())
}

pub fn meta(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |row| row.get(0)).ok()
}

/// Whether a job that is done every `every` seconds is due, taking it for this caller if it is. One
/// statement decides: of several processes that look together, one gets it.
pub fn claim_due(conn: &Connection, key: &str, every: f64) -> bool {
    let at = crate::sys::now();
    let claimed = conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value WHERE CAST(meta.value AS REAL) <= ?3",
        params![key, at.to_string(), at - every],
    );
    claimed.is_ok_and(|changed| changed == 1)
}

pub fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    sql(conn.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", params![key, value]))?;
    Ok(())
}

fn read_resource(row: &Row<'_>) -> rusqlite::Result<(ResourceView, String)> {
    let view = ResourceView {
        id: row.get("id")?,
        run: row.get("run")?,
        kind: row.get("kind")?,
        name: row.get("name")?,
        state: row.get("state")?,
        memory_mb: size(row, "memory_mb")?.unwrap_or(0),
        disk_mb: size(row, "disk_mb")?.unwrap_or(0),
        tmpfs_mb: size(row, "tmpfs_mb")?.unwrap_or(0),
        created: row.get("created")?,
        released: row.get("released")?,
        used: Used { memory_mb: size(row, "used_memory_mb")?, disk_mb: size(row, "used_disk_mb")?, tmpfs_mb: size(row, "used_tmpfs_mb")? },
        note: row.get("note")?,
    };
    Ok((view, row.get("token")?))
}

/// Resources that match a condition written by this crate, each with the token that proves ownership.
pub fn resources(conn: &Connection, condition: &str, values: &[&dyn ToSql]) -> Result<Vec<(ResourceView, String)>, String> {
    let mut statement = sql(conn.prepare(&format!("SELECT * FROM resources WHERE {condition} ORDER BY created")))?;
    let rows = sql(statement.query_map(values, read_resource))?;
    sql(rows.collect())
}

pub fn add_resource(conn: &Connection, view: &ResourceView, token: &str) -> Result<(), String> {
    sql(conn.execute(
        "INSERT INTO resources (id, run, kind, name, token, state, memory_mb, disk_mb, tmpfs_mb, created, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![view.id, view.run, view.kind, view.name, token, view.state, view.memory_mb as i64, view.disk_mb as i64, view.tmpfs_mb as i64, view.created, view.note],
    ))
    .map_err(|e| if e.contains("UNIQUE") { format!("a {} named `{}` is already registered and not released", view.kind, view.name) } else { e })?;
    Ok(())
}

/// Sets the state of a resource. A dimension the measurement does not carry keeps what was last known.
pub fn set_resource(conn: &Connection, id: &str, state: &str, released: bool, used: Used, note: &str) -> Result<(), String> {
    let at = released.then(now);
    let mb = |value: Option<u64>| value.map(|mb| mb as i64);
    sql(conn.execute(
        "UPDATE resources SET state = ?2, released = COALESCE(?3, released), used_memory_mb = COALESCE(?4, used_memory_mb),
         used_disk_mb = COALESCE(?5, used_disk_mb), used_tmpfs_mb = COALESCE(?6, used_tmpfs_mb), note = ?7 WHERE id = ?1",
        params![id, state, at, mb(used.memory_mb), mb(used.disk_mb), mb(used.tmpfs_mb), note],
    ))?;
    Ok(())
}

#[cfg(test)]
mod unit_tests;
