//! The desktop's own record of what a person asked it to do, one JSON object per line in the desktop's
//! data directory. The queue records every operation too; this record adds what the person was shown
//! and confirmed, and lets an operation whose answer was lost be sent again under the same identifier.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ops::Plan;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub at: f64,
    pub id: String,
    /// `confirmed` before it is sent; `answered` or `failed` after.
    pub phase: String,
    /// The machine, or the repository, it acts on.
    pub machine: String,
    pub action: String,
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub params: serde_json::Value,
    #[serde(default)]
    pub title: String,
    /// The queue's answer: `applied`, `stopping`, `rejected`.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub message: String,
}

impl Entry {
    /// The operation again, under the same identifier, for a queue operation whose answer was lost.
    /// Changes to a repository are not sent again from the record: they are planned anew.
    pub fn resend(&self) -> Option<crate::request::Request> {
        use crate::request::{Action, Machine, OperationId, Request};
        let action = [Action::Cancel, Action::Withdraw, Action::Suspend, Action::Continue, Action::Priority, Action::Pause, Action::Resume]
            .into_iter()
            .find(|a| a.as_str() == self.action)?;
        let machine = if self.machine == "local" { Machine::Local } else { Machine::remote(&self.machine)? };
        let id = OperationId::parse(&self.id)?;
        Some(Request::Operate { machine, action, run: self.run.clone(), id, params: self.params.clone() })
    }
}

pub struct Audit {
    path: PathBuf,
}

/// Seconds since the epoch.
pub fn epoch_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

impl Audit {
    pub fn new(dir: &Path) -> Audit {
        Audit { path: dir.join("operations.jsonl") }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one entry, durably.
    pub fn record(&self, entry: &Entry) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let mut line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
        line.push('\n');
        let mut file = OpenOptions::new().create(true).append(true).open(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        file.write_all(line.as_bytes()).and_then(|()| file.sync_data()).map_err(|e| e.to_string())
    }

    fn entry(plan: &Plan, phase: &str, state: &str, message: &str) -> Entry {
        Entry {
            at: epoch_now(),
            id: plan.id.as_str().to_owned(),
            phase: phase.into(),
            machine: plan.request().target(),
            action: plan.request().verb().into(),
            run: plan.run().map(str::to_owned),
            params: plan.params(),
            title: plan.title.clone(),
            state: state.into(),
            message: message.into(),
        }
    }

    /// Written before the operation is sent: if this fails, nothing is sent.
    pub fn confirmed(&self, plan: &Plan) -> Result<(), String> {
        self.record(&Self::entry(plan, "confirmed", "", ""))
    }

    pub fn answered(&self, plan: &Plan, state: &str, message: &str) -> Result<(), String> {
        self.record(&Self::entry(plan, "answered", state, message))
    }

    pub fn failed(&self, plan: &Plan, message: &str) -> Result<(), String> {
        self.record(&Self::entry(plan, "failed", "", message))
    }

    /// Every entry, oldest first. A damaged line is skipped, never fatal.
    pub fn entries(&self) -> Vec<Entry> {
        fs::read_to_string(&self.path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// Operations confirmed whose answer never arrived (an answer that was "no" is an answer): sending them again with the same identifier is safe.
    pub fn unanswered(&self) -> Vec<Entry> {
        let entries = self.entries();
        entries
            .iter()
            .filter(|e| e.phase == "confirmed")
            .filter(|e| !entries.iter().any(|later| later.id == e.id && later.phase == "answered"))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::plan_for_queue;
    use crate::request::{Action, Machine};

    #[test]
    fn an_operation_without_an_answer_is_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let audit = Audit::new(dir.path());
        let first = plan_for_queue(&Machine::Local, Action::Pause, Some(5)).unwrap();
        let second = plan_for_queue(&Machine::Local, Action::Resume, None).unwrap();
        audit.confirmed(&first).unwrap();
        audit.answered(&first, "applied", "").unwrap();
        audit.confirmed(&second).unwrap();
        audit.failed(&second, "no answer within 15 s").unwrap();
        let lost = audit.unanswered();
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].id, second.id.as_str());
        assert_eq!(audit.entries().len(), 4);
        assert_eq!(lost[0].resend(), Some(second.request()), "sent again under the same identifier");
    }

    #[test]
    fn a_damaged_line_does_not_hide_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let audit = Audit::new(dir.path());
        let plan = plan_for_queue(&Machine::Local, Action::Resume, None).unwrap();
        audit.confirmed(&plan).unwrap();
        let mut file = OpenOptions::new().append(true).open(audit.path()).unwrap();
        file.write_all(b"{not json\n").unwrap();
        audit.answered(&plan, "applied", "").unwrap();
        assert_eq!(audit.entries().len(), 2);
        assert!(audit.unanswered().is_empty());
    }
}
