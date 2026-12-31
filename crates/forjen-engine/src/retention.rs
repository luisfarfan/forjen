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

/// Settles this user's logs that the ledger lost sight of. FORJEN 0.14.0 and earlier do not find a log
/// kept directly in `logs/`: on a shared queue their retention calls it expired, or drops its record, and
/// leaves its files, and a run they close for a dead supervisor is written down as having none.
///
/// The logs are listed before the ledger is asked. A run is in the ledger before its log is made, and an
/// open one is never dropped from it: a log with no record is of a run that is over, not of one starting.
fn settle_logs(store: &Store, home: &Path) -> Result<u32, String> {
    let mut removed = 0;
    for id in logs::mine(home) {
        let row = store::get(store.conn(), &id)?;
        if row.as_ref().is_some_and(|row| row.view.ended.is_none()) {
            continue;
        }
        match row.as_ref().map(|row| row.view.log.as_str()) {
            None | Some("expired") => removed += u32::from(logs::remove(home, &id)),
            // There is one after all: from here on it has an age and a size like any other.
            Some("none" | "remote") if logs::has_output(home, &id) => {
                let bytes = logs::disk_bytes(home, &id) as i64;
                store::update(store.conn(), &id, "ended IS NOT NULL", &[("log", &"kept"), ("log_bytes", &bytes)])?;
            }
            Some(_) => {}
        }
    }
    Ok(removed)
}

/// Applies the machine's retention: history older than its limit goes, logs older than theirs go, and
/// past the total cap the oldest logs go first. Open runs are never touched.
pub fn prune(store: &Store, config: &Config, home: &Path) -> Result<Pruned, String> {
    let conn = store.conn();
    let mut done = Pruned { logs_removed: settle_logs(store, home)?, ..Pruned::default() };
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

    #[test]
    fn a_log_the_ledger_lost_sight_of_is_settled_and_no_other_is_touched() {
        let home = tempfile::tempdir().unwrap();
        crate::authority::lay_out(home.path());
        let store = Store::open(home.path()).unwrap();
        let at = now() - 60.0;
        let id = |digit: char| digit.to_string().repeat(32);
        let write = |digit: char, output: &[u8]| {
            let mut log = logs::Writer::create(home.path(), &id(digit), 4, Redactor::new(&[], std::iter::empty()));
            log.write(0, output);
            log.close();
        };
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
        assert!(!there(&id('1')) && !there(&id('a')), "expired, or of no run");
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
