//! Resource admission: heavy commands of every repository on a machine take turns, so that several agents
//! and several worktrees do not start their test suites at once.
//!
//! There is no daemon. The state is one SQLite file per machine; every process that wants to run a heavy
//! command takes a place in a queue, waits for a slot and for free memory, and gives the slot back when
//! it finishes. A process that dies leaves a row that the others clear. Nothing here ever stops or kills
//! a process it does not own.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use forjen_contract::exec::{ExecOutcome, ExecSpec, ExecStatus, Executor};
use forjen_contract::profile::ExecClass;
use rusqlite::{Connection, TransactionBehavior, params};

pub mod probe;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Heavy commands that may run at the same time on this machine.
    pub heavy_slots: u32,
    /// A heavy command starts only with this much memory available.
    pub min_free_mb: u64,
    /// How long a command waits for room before giving up without running.
    pub max_wait: Duration,
    pub poll: Duration,
    /// With no heavy command of ours running, low memory is someone else's: after this long the command
    /// starts anyway, so the queue cannot hang on a busy machine.
    pub pressure_grace: Duration,
    /// A row whose owner has not been heard from for this long is abandoned.
    pub stale: Duration,
}

impl Config {
    /// Sized from the machine: a slot per four cores and per eight gigabytes, at least one.
    pub fn auto() -> Config {
        let cores = probe::cores();
        let total = probe::total_memory_mb();
        let by_memory = total.map_or(u32::MAX, |mb| (mb / 8192) as u32);
        Config {
            heavy_slots: (cores / 4).min(by_memory).clamp(1, 8),
            min_free_mb: total.map_or(1024, |mb| (mb / 16).max(1024)),
            max_wait: Duration::from_secs(30 * 60),
            poll: Duration::from_millis(1000),
            pressure_grace: Duration::from_secs(60),
            stale: Duration::from_secs(90),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaseInfo {
    pub id: i64,
    pub pid: u32,
    pub state: String,
    pub repo: String,
    pub label: String,
    pub key: String,
    pub age_secs: u64,
}

pub struct Gate {
    db: PathBuf,
    pub config: Config,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Gate {
    /// Opens (and creates) the machine's admission state in `dir`.
    pub fn open(dir: &Path, config: Config) -> Result<Gate, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let gate = Gate {
            db: dir.join("admission.db"),
            config,
        };
        let conn = gate.connect()?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS lease (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                pid INTEGER NOT NULL,
                state TEXT NOT NULL,
                repo TEXT NOT NULL,
                label TEXT NOT NULL,
                key TEXT NOT NULL,
                created INTEGER NOT NULL,
                heartbeat INTEGER NOT NULL
            );",
        )
        .map_err(|e| format!("admission state: {e}"))?;
        Ok(gate)
    }

    fn connect(&self) -> Result<Connection, String> {
        let conn = Connection::open(&self.db).map_err(|e| format!("{}: {e}", self.db.display()))?;
        conn.busy_timeout(Duration::from_secs(10))
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| e.to_string())?;
        Ok(conn)
    }

    /// Removes the rows of processes that are gone or silent.
    fn purge(&self, conn: &Connection) -> Result<(), String> {
        let silent = now() - self.config.stale.as_secs() as i64;
        let rows: Vec<(i64, u32, i64)> = {
            let mut statement = conn
                .prepare("SELECT id, pid, heartbeat FROM lease")
                .map_err(|e| e.to_string())?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };
        for (id, pid, heartbeat) in rows {
            if heartbeat < silent || !probe::alive(pid) {
                conn.execute("DELETE FROM lease WHERE id = ?1", params![id])
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn active(&self) -> Result<Vec<LeaseInfo>, String> {
        let conn = self.connect()?;
        self.purge(&conn)?;
        let mut statement = conn
            .prepare("SELECT id, pid, state, repo, label, key, created FROM lease ORDER BY id")
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |row| {
                Ok(LeaseInfo {
                    id: row.get(0)?,
                    pid: row.get(1)?,
                    state: row.get(2)?,
                    repo: row.get(3)?,
                    label: row.get(4)?,
                    key: row.get(5)?,
                    age_secs: (now() - row.get::<_, i64>(6)?).max(0) as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Another process is running (or waiting to run) the very same thing for the same repository.
    pub fn duplicate(&self, repo: &str, key: &str) -> Result<Option<LeaseInfo>, String> {
        let me = std::process::id();
        Ok(self
            .active()?
            .into_iter()
            .find(|l| !key.is_empty() && l.repo == repo && l.key == key && l.pid != me))
    }

    /// Waits while an identical run is in progress. True when there was one: its result may now be in
    /// the evidence cache, and running again would be wasted work.
    pub fn wait_for_duplicate(&self, repo: &str, key: &str) -> bool {
        let start = Instant::now();
        let mut seen = false;
        while start.elapsed() < self.config.max_wait {
            match self.duplicate(repo, key) {
                Ok(Some(_)) => seen = true,
                _ => break,
            }
            std::thread::sleep(self.config.poll);
        }
        seen
    }

    /// Takes a place in the queue and waits for a slot. `Err` after `max_wait`, without having run.
    fn acquire(&self, spec: &ExecSpec) -> Result<(i64, Duration), String> {
        let start = Instant::now();
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO lease (pid, state, repo, label, key, created, heartbeat) VALUES (?1, 'waiting', ?2, ?3, ?4, ?5, ?5)",
            params![std::process::id(), spec.repo, spec.label, spec.key, now()],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        loop {
            match self.try_start(id, start.elapsed()) {
                Ok(true) => return Ok((id, start.elapsed())),
                Ok(false) => {}
                Err(error) => {
                    self.release(id);
                    return Err(error);
                }
            }
            if start.elapsed() >= self.config.max_wait {
                self.release(id);
                return Err(format!(
                    "no room on this machine after {}s (heavy slots: {})",
                    start.elapsed().as_secs(),
                    self.config.heavy_slots
                ));
            }
            std::thread::sleep(self.config.poll);
        }
    }

    fn try_start(&self, id: i64, waited: Duration) -> Result<bool, String> {
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE lease SET heartbeat = ?1 WHERE id = ?2",
            params![now(), id],
        )
        .map_err(|e| e.to_string())?;
        self.purge(&tx)?;
        let running: u32 = tx
            .query_row(
                "SELECT COUNT(*) FROM lease WHERE state = 'running'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let first: Option<i64> = tx
            .query_row(
                "SELECT MIN(id) FROM lease WHERE state = 'waiting'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let memory_ok = probe::free_memory_mb().is_none_or(|free| free >= self.config.min_free_mb);
        let pressure_is_external = running == 0 && waited >= self.config.pressure_grace;
        let admitted = first == Some(id)
            && running < self.config.heavy_slots
            && (memory_ok || pressure_is_external);
        if admitted {
            tx.execute(
                "UPDATE lease SET state = 'running' WHERE id = ?1",
                params![id],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(admitted)
    }

    fn beat(&self, id: i64) {
        if let Ok(conn) = self.connect() {
            let _ = conn.execute(
                "UPDATE lease SET heartbeat = ?1 WHERE id = ?2",
                params![now(), id],
            );
        }
    }

    fn release(&self, id: i64) {
        if let Ok(conn) = self.connect() {
            let _ = conn.execute("DELETE FROM lease WHERE id = ?1", params![id]);
        }
    }
}

/// An executor that makes heavy commands wait their turn. Light commands pass straight through.
pub struct Admitted<'a, E: Executor> {
    pub inner: E,
    pub gate: &'a Gate,
}

impl<E: Executor + Sync> Executor for Admitted<'_, E> {
    fn run(&self, spec: &ExecSpec) -> ExecOutcome {
        if spec.class != ExecClass::Heavy {
            return self.inner.run(spec);
        }
        let (id, waited) = match self.gate.acquire(spec) {
            Ok(lease) => lease,
            Err(reason) => {
                return ExecOutcome {
                    status: ExecStatus::NotRun(reason),
                    output: String::new(),
                    duration: Duration::ZERO,
                    waited: self.gate.config.max_wait,
                };
            }
        };
        let done = AtomicBool::new(false);
        let mut outcome = std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut since = Instant::now();
                while !done.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(200));
                    if since.elapsed() >= Duration::from_secs(15) {
                        self.gate.beat(id);
                        since = Instant::now();
                    }
                }
            });
            let outcome = self.inner.run(spec);
            done.store(true, Ordering::Relaxed);
            outcome
        });
        self.gate.release(id);
        outcome.waited = waited;
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU32;

    fn config(slots: u32) -> Config {
        Config {
            heavy_slots: slots,
            min_free_mb: 0,
            max_wait: Duration::from_secs(20),
            poll: Duration::from_millis(10),
            pressure_grace: Duration::from_secs(1),
            stale: Duration::from_secs(90),
        }
    }

    fn spec(label: &str, class: ExecClass) -> ExecSpec {
        ExecSpec {
            label: label.into(),
            run: String::new(),
            cwd: PathBuf::from("."),
            timeout: Duration::from_secs(5),
            class,
            env: Vec::new(),
            repo: "/repo".into(),
            key: format!("key-{label}"),
            passthrough: false,
        }
    }

    /// Records how many commands run at once.
    struct Probe<'a> {
        running: &'a AtomicU32,
        peak: &'a AtomicU32,
        order: &'a Mutex<Vec<String>>,
    }

    impl Executor for Probe<'_> {
        fn run(&self, spec: &ExecSpec) -> ExecOutcome {
            let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
            self.order.lock().unwrap().push(spec.label.clone());
            std::thread::sleep(Duration::from_millis(60));
            self.running.fetch_sub(1, Ordering::SeqCst);
            ExecOutcome {
                status: ExecStatus::Exited(0),
                output: String::new(),
                duration: Duration::from_millis(60),
                waited: Duration::ZERO,
            }
        }
    }

    fn peak_of(slots: u32, class: ExecClass, commands: usize) -> u32 {
        let dir = tempfile::tempdir().unwrap();
        let gate = Gate::open(dir.path(), config(slots)).unwrap();
        let (running, peak, order) = (AtomicU32::new(0), AtomicU32::new(0), Mutex::new(Vec::new()));
        std::thread::scope(|scope| {
            for i in 0..commands {
                let admitted = Admitted {
                    inner: Probe {
                        running: &running,
                        peak: &peak,
                        order: &order,
                    },
                    gate: &gate,
                };
                scope.spawn(move || {
                    let outcome = admitted.run(&spec(&format!("c{i}"), class));
                    assert_eq!(outcome.status, ExecStatus::Exited(0));
                });
            }
        });
        assert_eq!(order.lock().unwrap().len(), commands, "every command ran");
        assert!(
            gate.active().unwrap().is_empty(),
            "every slot was given back"
        );
        peak.load(Ordering::SeqCst)
    }

    #[test]
    fn heavy_commands_take_turns() {
        assert_eq!(peak_of(1, ExecClass::Heavy, 5), 1);
        assert!(peak_of(2, ExecClass::Heavy, 6) <= 2);
    }

    #[test]
    fn light_commands_do_not_wait() {
        assert!(peak_of(1, ExecClass::Light, 4) > 1);
    }

    #[test]
    fn a_dead_owner_frees_its_slot() {
        let dir = tempfile::tempdir().unwrap();
        let gate = Gate::open(dir.path(), config(1)).unwrap();
        let conn = gate.connect().unwrap();
        // A row left by a process that no longer exists, and one that has been silent for too long.
        conn.execute("INSERT INTO lease (pid, state, repo, label, key, created, heartbeat) VALUES (4194000, 'running', '/r', 'dead', 'k', ?1, ?1)", params![now()]).unwrap();
        conn.execute("INSERT INTO lease (pid, state, repo, label, key, created, heartbeat) VALUES (?1, 'running', '/r', 'silent', 'k', 0, 0)", params![std::process::id()]).unwrap();
        let (id, _) = gate.acquire(&spec("alive", ExecClass::Heavy)).unwrap();
        let active = gate.active().unwrap();
        assert_eq!(
            active.iter().map(|l| l.label.as_str()).collect::<Vec<_>>(),
            ["alive"]
        );
        gate.release(id);
    }

    #[test]
    fn waiting_ends_without_running() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(1);
        cfg.max_wait = Duration::from_millis(150);
        let gate = Gate::open(dir.path(), cfg).unwrap();
        let (held, _) = gate.acquire(&spec("holder", ExecClass::Heavy)).unwrap();
        let (running, peak, order) = (AtomicU32::new(0), AtomicU32::new(0), Mutex::new(Vec::new()));
        let admitted = Admitted {
            inner: Probe {
                running: &running,
                peak: &peak,
                order: &order,
            },
            gate: &gate,
        };
        let outcome = admitted.run(&spec("late", ExecClass::Heavy));
        assert!(
            matches!(outcome.status, ExecStatus::NotRun(_)),
            "{:?}",
            outcome.status
        );
        assert!(order.lock().unwrap().is_empty(), "it never ran");
        assert_eq!(
            gate.active().unwrap().len(),
            1,
            "the waiter left the queue; the holder is untouched"
        );
        gate.release(held);
    }

    #[test]
    fn identical_runs_are_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let gate = Gate::open(dir.path(), config(2)).unwrap();
        let conn = gate.connect().unwrap();
        // Our parent process stands in for another live process doing the same work.
        let other = std::os::unix::process::parent_id();
        conn.execute("INSERT INTO lease (pid, state, repo, label, key, created, heartbeat) VALUES (?1, 'running', '/repo', 'x', 'same', ?2, ?2)", params![other, now()]).unwrap();
        assert!(gate.duplicate("/repo", "same").unwrap().is_some());
        assert!(gate.duplicate("/repo", "other").unwrap().is_none());
        assert!(gate.duplicate("/elsewhere", "same").unwrap().is_none());
        assert!(gate.duplicate("/repo", "").unwrap().is_none());
    }

    #[test]
    fn the_default_fits_the_machine() {
        let cfg = Config::auto();
        assert!((1..=8).contains(&cfg.heavy_slots));
        assert!(cfg.min_free_mb >= 1024);
    }
}
