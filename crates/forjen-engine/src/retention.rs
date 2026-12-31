//! What leaves the history of a machine, and when: logs first, then the runs themselves.

use std::path::Path;

use serde::Serialize;

use crate::config::Config;
use crate::logs;
use crate::store::{self, Store};
use crate::sys::now;

const DAY: f64 = 86_400.0;

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Pruned {
    pub runs_removed: u32,
    pub logs_removed: u32,
}

/// A log is expired once it is gone: one this user could not remove waits for whoever can.
fn expire_log(store: &Store, home: &Path, id: &str) -> bool {
    logs::remove(home, id) && store::update(store.conn(), id, "", &[("log", &"expired")]).unwrap_or(false)
}

/// How much later than the end of its run a log may have been written: the clocks of files are coarse.
const END_SLACK: f64 = 60.0;

/// Settles this user's logs that the ledger lost sight of. FORJEN 0.14.0 and earlier do not find a log
/// kept directly in `logs/`: on a shared queue their retention calls it expired, or drops its record, and
/// leaves its files, and a run they close for a dead supervisor is written down as having none.
///
/// The ledger alone is not taken at its word: it may be new, or an older copy put back, and then it knows
/// nothing of runs whose logs are here, one still being written included. So the files must agree. A
/// record is dropped only past the limit of the history, so a log with none is removed only when nothing
/// in it was written since that limit (never, when the history has none); and an expired one only when
/// nothing in it was written after its run ended. A time in the future is not a past one: it stays.
fn settle_logs(store: &Store, config: &Config, home: &Path) -> Result<u32, String> {
    let mut removed = 0;
    for id in logs::mine(home) {
        let row = store::get(store.conn(), &id)?;
        let over_since = match row.as_ref().map(|row| (row.view.ended, row.view.log.as_str())) {
            None if config.history_days > 0 => now() - f64::from(config.history_days) * DAY,
            Some((Some(ended), "expired")) => ended + END_SLACK,
            Some((Some(_), "none" | "remote")) if logs::has_output(home, &id) => {
                // There is one after all: from here on it has an age and a size like any other.
                let bytes = logs::disk_bytes(home, &id) as i64;
                store::update(store.conn(), &id, "ended IS NOT NULL", &[("log", &"kept"), ("log_bytes", &bytes)])?;
                continue;
            }
            _ => continue,
        };
        if logs::last_written(home, &id).is_some_and(|at| at < over_since) {
            removed += u32::from(logs::remove(home, &id));
        }
    }
    Ok(removed)
}

/// Applies the machine's retention: history older than its limit goes, logs older than theirs go, and
/// past the total cap the oldest logs go first. Open runs are never touched.
pub fn prune(store: &Store, config: &Config, home: &Path) -> Result<Pruned, String> {
    let conn = store.conn();
    let mut done = Pruned { logs_removed: settle_logs(store, config, home)?, ..Pruned::default() };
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::tests::{Past, ran, setup};
    use crate::redact::Redactor;
    use crate::store::RunRow;
    use forjen_contract::run::RunState;

    /// Writes the log of a run and leaves it going.
    fn begin(home: &Path, id: &str, output: &[u8]) -> logs::Writer {
        let mut log = logs::Writer::create(home, id, 4, Redactor::new(&[], std::iter::empty()));
        log.write(0, output);
        log
    }

    /// Makes a file or a directory last written that many days ago.
    fn age(path: &Path, days: f64) {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(now() - days * DAY);
        std::fs::File::open(path).unwrap().set_modified(at).unwrap();
    }

    fn age_log(dir: &Path, days: f64) {
        std::fs::read_dir(dir).unwrap().for_each(|entry| age(&entry.unwrap().path(), days));
        age(dir, days);
    }

    #[test]
    fn a_ledger_started_again_removes_no_log_that_may_still_matter() {
        let home = tempfile::tempdir().unwrap();
        crate::authority::lay_out(home.path());
        let dir = |digit: char| home.path().join("logs").join(digit.to_string().repeat(32));
        for digit in "123456".chars() {
            begin(home.path(), &digit.to_string().repeat(32), b"output\n").close();
        }
        // Three fresh, one from the future, one old but for its last file, and one old whole.
        age_log(&dir('4'), -400.0);
        age(&dir('5'), 400.0);
        age_log(&dir('6'), 400.0);
        // The first retention of a new ledger is due at once: any run applies it.
        let store = Store::open(home.path()).unwrap();
        let endless = Config { history_days: 0, ..Config::default() };
        assert_eq!(prune(&store, &endless, home.path()).unwrap(), Pruned::default(), "a history with no limit drops no record");
        prune_when_due(&store, &Config::default(), home.path());
        let left: String = "123456".chars().filter(|digit| dir(*digit).exists()).collect();
        assert_eq!(left, "12345");
    }

    #[test]
    fn an_older_ledger_put_back_removes_no_log_of_a_run_it_does_not_know() {
        let home = tempfile::tempdir().unwrap();
        crate::authority::lay_out(home.path());
        let ledger = home.path().join(crate::authority::LEDGER_DIR).join(store::FILE);
        let (going, late, copy) = ("a".repeat(32), "b".repeat(32), home.path().join("tmp").join("copy"));
        let store = Store::open(home.path()).unwrap();
        // The copy says that this one expired, and more was written in it since.
        let ended = now() - 40.0 * DAY;
        ran(&store, &Past { id: &late, repo: "api", started: ended - 5.0, ended, state: RunState::Passed });
        store::update(store.conn(), &late, "", &[("log", &"expired")]).unwrap();
        drop(store);
        std::fs::copy(&ledger, &copy).unwrap();

        let store = Store::open(home.path()).unwrap();
        store::insert(store.conn(), &RunRow::new(&going, "host-a", "t", "heavy")).unwrap();
        let mut log = begin(home.path(), &going, b"before\n");
        begin(home.path(), &late, b"written since\n").close();
        drop(store);
        for name in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(ledger.with_file_name(format!("{}{name}", store::FILE)));
        }
        std::fs::copy(&copy, &ledger).unwrap();

        let store = Store::open(home.path()).unwrap();
        assert!(store::get(store.conn(), &going).unwrap().is_none(), "the copy does not know the run");
        assert_eq!(prune(&store, &Config::default(), home.path()).unwrap(), Pruned::default());
        log.write(0, b"after\n");
        log.close();
        assert_eq!(logs::tail(home.path(), &going, 100), "before\nafter\n");
        assert_eq!(logs::tail(home.path(), &late, 100), "written since\n");
    }

    #[test]
    fn a_log_the_ledger_lost_sight_of_is_settled_and_no_other_is_touched() {
        let home = tempfile::tempdir().unwrap();
        crate::authority::lay_out(home.path());
        let store = Store::open(home.path()).unwrap();
        let at = now() - 1.0;
        let id = |digit: char| digit.to_string().repeat(32);
        let write = |digit: char, output: &[u8]| drop(begin(home.path(), &id(digit), output).close());
        // Every state a record can be in while a log of the run is on disk, as each version leaves them.
        let over = [('1', "expired"), ('2', "none"), ('3', "remote"), ('4', "kept"), ('5', "truncated"), ('6', "lost"), ('7', "none")];
        for (digit, state) in over {
            write(digit, if digit == '7' { b"" } else { b"output\n" });
            ran(&store, &Past { id: &id(digit), repo: "api", started: at, ended: at + 1.0, state: RunState::Passed });
            store::update(store.conn(), &id(digit), "", &[("log", &state)]).unwrap();
        }
        // Open runs, one waiting, one going, whatever is written of their logs; and one with no record.
        for (digit, state, log) in [('8', "queued", "none"), ('9', "running", "expired")] {
            write(digit, b"output\n");
            store::insert(store.conn(), &RunRow::new(&id(digit), "host-a", "t", "heavy")).unwrap();
            store::update(store.conn(), &id(digit), "", &[("state", &state), ("log", &log)]).unwrap();
        }
        write('a', b"output\n");
        age_log(&home.path().join("logs").join(id('a')), 400.0);
        // What is not the log of a run: a link with the name of one, an area, a name nobody gives.
        let logs_dir = home.path().join("logs");
        let elsewhere = home.path().join("tmp").join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("000001.log"), "1 o precious\n").unwrap();
        std::os::unix::fs::symlink(&elsewhere, logs_dir.join(id('b'))).unwrap();
        for name in ["cc", "notes"] {
            std::fs::create_dir(logs_dir.join(name)).unwrap();
        }

        assert_eq!(prune(&store, &Config::default(), home.path()).unwrap(), Pruned { runs_removed: 0, logs_removed: 2 });
        let there = |name: &str| logs_dir.join(name).symlink_metadata().is_ok();
        assert!(!there(&id('1')) && !there(&id('a')), "expired, or old and of no run");
        for name in "23456789b".chars().map(id).chain(["cc".into(), "notes".into()]) {
            assert!(there(&name), "{name}");
        }
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 1);
        let said = |digit: char| store::get(store.conn(), &id(digit)).unwrap().unwrap().view.log;
        let states: Vec<String> = "23456789".chars().map(said).collect();
        assert_eq!(states, ["kept", "kept", "kept", "truncated", "lost", "none", "none", "expired"]);
        assert_eq!(prune(&store, &Config::default(), home.path()).unwrap(), Pruned::default(), "a second time there is nothing to do");
        // What was found again counts for the cap.
        let tiny = Config { logs: crate::config::Logs { max_total_mb: 0, ..Default::default() }, ..Config::default() };
        assert_eq!(prune(&store, &tiny, home.path()).unwrap().logs_removed, 5);
        assert!(there(&id('8')) && there(&id('9')), "an open run always keeps its own");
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
}
