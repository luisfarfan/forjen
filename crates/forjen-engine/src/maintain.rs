//! What keeps a queue true while nothing runs.
//!
//! Supervisors reconcile as they wait: a run left open by a dead supervisor is closed by the next run
//! that asks for room. On a machine where nothing asks, it would stay open, its resources registered
//! and its logs uncounted, until someone looked. This is the same work for a scheduler to call
//! (`forjen engine schedule install`), safe to run at any moment and by several at once.

use std::path::Path;

use serde::Serialize;

use crate::config::Config;
use crate::store::{self, Store};
use crate::sys::now;
use crate::{reconcile, retention};

const DONE_AT: &str = "maintained_at";
const EVERY: &str = "maintain_every";

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Report {
    pub reconciled: reconcile::Report,
    pub pruned: retention::Pruned,
    /// The journal was folded back into the ledger.
    pub compacted: bool,
}

/// Closes what died, releases what it provably left, applies retention and compacts the ledger.
pub fn run(store: &Store, config: &Config, home: &Path) -> Result<Report, String> {
    let reconciled = reconcile::everything(store, config, home)?;
    let pruned = retention::prune(store, config, home)?;
    // A queue nobody writes to keeps its journal as large as its busiest moment unless it is folded back.
    let compacted = store.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").is_ok();
    store::set_meta(store.conn(), DONE_AT, &now().to_string())?;
    Ok(Report { reconciled, pruned, compacted })
}

/// Records that a scheduler was asked to call maintenance every `seconds` (nothing when removed):
/// from then on, maintenance that stops arriving is a problem `doctor` names.
pub fn expect_every(conn: &rusqlite::Connection, seconds: Option<u64>) -> Result<(), String> {
    store::set_meta(conn, EVERY, &seconds.map_or(String::new(), |seconds| seconds.to_string()))
}

#[derive(Debug, PartialEq)]
pub enum Standing {
    /// Nobody asked for periodic maintenance on this machine.
    Unscheduled,
    /// Scheduled, and it ran this many seconds ago.
    Current(f64),
    /// Scheduled every `every` seconds, and it has not run for `age` (never, when there is none).
    Late { every: f64, age: Option<f64> },
}

/// Late means three periods without it: one missed tick is a sleeping laptop, three is a broken timer.
pub fn standing(every: Option<f64>, age: Option<f64>) -> Standing {
    match (every, age) {
        (None, _) => Standing::Unscheduled,
        (Some(every), Some(age)) if age <= every * 3.0 => Standing::Current(age),
        (Some(every), age) => Standing::Late { every, age },
    }
}

pub fn standing_of(conn: &rusqlite::Connection) -> Standing {
    let number = |key: &str| store::meta(conn, key).and_then(|text| text.parse::<f64>().ok());
    standing(number(EVERY).filter(|every| *every > 0.0), number(DONE_AT).map(|at| (now() - at).max(0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::RunRow;
    use forjen_contract::run::RunState;

    #[test]
    fn maintenance_closes_what_died_applies_retention_and_says_when_it_ran() {
        let home = tempfile::tempdir().unwrap();
        let store = Store::open(home.path()).unwrap();
        let conn = store.conn();
        assert_eq!(standing_of(conn), Standing::Unscheduled);
        // A run whose supervisor is not a process of this machine any more.
        let mut dead = RunRow::new("dead", "host", "build", "heavy");
        dead.supervisor = 2_000_000_000;
        dead.supervisor_identity = "long ago".into();
        dead.boot = crate::host::boot_id();
        store::insert(conn, &dead).unwrap();
        // And an episode on the machine's record older than its history.
        store::incident(conn, None, "pressure-while-running", serde_json::json!({})).unwrap();
        conn.execute("UPDATE incidents SET at = 0", []).unwrap();
        let config = Config::default();
        let report = run(&store, &config, home.path()).unwrap();
        assert_eq!(report.reconciled.abandoned, ["dead"]);
        assert!(report.compacted);
        assert_eq!(store::get(conn, "dead").unwrap().unwrap().view.state, RunState::Abandoned);
        assert!(store::incidents(conn, "kind = 'pressure-while-running'", &[]).unwrap().is_empty(), "past its history");
        // Twice changes nothing.
        assert_eq!(run(&store, &config, home.path()).unwrap().reconciled.abandoned, Vec::<String>::new());
        expect_every(conn, Some(300)).unwrap();
        assert!(matches!(standing_of(conn), Standing::Current(age) if age < 5.0));
        expect_every(conn, None).unwrap();
        assert_eq!(standing_of(conn), Standing::Unscheduled);
    }

    #[test]
    fn maintenance_that_stops_arriving_is_late_after_three_periods() {
        assert_eq!(standing(None, Some(1e9)), Standing::Unscheduled);
        assert_eq!(standing(Some(300.0), Some(899.0)), Standing::Current(899.0));
        assert_eq!(standing(Some(300.0), Some(901.0)), Standing::Late { every: 300.0, age: Some(901.0) });
        assert_eq!(standing(Some(300.0), None), Standing::Late { every: 300.0, age: None });
    }
}
