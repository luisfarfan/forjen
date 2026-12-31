//! The desktop's own record of what a person asked it to do, one JSON object per line in the desktop's
//! data directory. The queue records every operation too; this record adds what the person was shown
//! and confirmed, and lets an operation whose answer was lost be sent again under the same identifier.

use crate::i18n::tr;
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
    /// `low`, `medium` or `high` (ops::Risk), as the person was shown it.
    #[serde(default)]
    pub risk: String,
    /// For a high-risk operation: the person ticked that it cannot be undone.
    #[serde(default)]
    pub acknowledged: bool,
}

impl Entry {
    /// Whether it was an operation on a queue: those are sent again under their identifier; a change in a
    /// repository or the lab is planned anew instead.
    pub fn is_queue_operation(&self) -> bool {
        self.resend().is_some()
    }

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

/// Past this many entries the record is compacted: every operation still waiting for an answer is kept,
/// and the newest of the others.
pub const COMPACT_AFTER: usize = 20_000;
const KEEP_AFTER_COMPACTING: usize = 5_000;

impl Audit {
    pub fn new(dir: &Path) -> Audit {
        Audit { path: dir.join("operations.jsonl") }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Held while the record is written or rewritten, so that another instance of the desktop never
    /// appends to a file that a compaction is about to replace. Released when dropped.
    fn lock(&self) -> Result<fs::File, String> {
        let dir = self.path.parent().map(Path::to_path_buf).unwrap_or_default();
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = self.path.with_extension("lock");
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        file.lock().map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(file)
    }

    /// Appends one entry, durably: the line and, the first time, the directory entry of the file.
    pub fn record(&self, entry: &Entry) -> Result<(), String> {
        let _held = self.lock()?;
        let dir = self.path.parent().map(Path::to_path_buf).unwrap_or_default();
        let created = !self.path.exists();
        let mut line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
        line.push('\n');
        let mut file = OpenOptions::new().create(true).append(true).open(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        file.write_all(line.as_bytes()).and_then(|()| file.sync_data()).map_err(|e| e.to_string())?;
        if created {
            sync_dir(&dir);
        }
        Ok(())
    }

    fn entry(plan: &Plan, phase: &str, state: &str, message: &str, acknowledged: bool) -> Entry {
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
            risk: plan.risk.as_str().into(),
            acknowledged,
        }
    }

    /// Written before the operation is sent: if this fails, nothing is sent. A high-risk plan is refused
    /// here unless the person acknowledged it.
    pub fn confirmed(&self, plan: &Plan, acknowledged: bool) -> Result<(), String> {
        if plan.risk.needs_acknowledgement() && !acknowledged {
            return Err(tr("this operation cannot be undone and was not acknowledged").into());
        }
        self.record(&Self::entry(plan, "confirmed", "", "", acknowledged))
    }

    pub fn answered(&self, plan: &Plan, state: &str, message: &str) -> Result<(), String> {
        self.record(&Self::entry(plan, "answered", state, message, false))
    }

    pub fn failed(&self, plan: &Plan, message: &str) -> Result<(), String> {
        self.record(&Self::entry(plan, "failed", "", message, false))
    }

    /// The queue's own record shows what became of an operation whose answer was lost.
    pub fn reconciled(&self, entry: &Entry, state: &str, message: &str) -> Result<(), String> {
        let mut answer = entry.clone();
        (answer.at, answer.phase, answer.state, answer.message) = (epoch_now(), "answered".into(), state.into(), message.into());
        self.record(&answer)
    }

    /// A change in a repository or the lab that was interrupted (the app stopped): said once, not sent again.
    pub fn abandoned(&self, entry: &Entry) -> Result<(), String> {
        let mut answer = entry.clone();
        (answer.at, answer.phase, answer.state) = (epoch_now(), "interrupted".into(), String::new());
        answer.message = tr("the desktop stopped before FORJEN answered; plan it again to run it").into();
        self.record(&answer)
    }

    /// Every entry, oldest first. A damaged line is skipped, never fatal.
    pub fn entries(&self) -> Vec<Entry> {
        fs::read_to_string(&self.path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// Operations confirmed whose answer never arrived (an answer that was "no" is an answer; so is an
    /// interruption already said).
    pub fn unanswered(&self) -> Vec<Entry> {
        unanswered_of(&self.entries())
    }

    /// Rewrites the record when it has grown past `COMPACT_AFTER`, atomically (a new file renamed over the
    /// old): nothing waiting for an answer is dropped. Returns how many entries were dropped.
    pub fn compact(&self) -> Result<usize, String> {
        // Read and replaced under the lock: an entry another instance appends meanwhile waits for it.
        let _held = self.lock()?;
        let entries = self.entries();
        if entries.len() <= COMPACT_AFTER {
            return Ok(0);
        }
        let waiting: std::collections::HashSet<String> = unanswered_of(&entries).into_iter().map(|e| e.id).collect();
        let cut = entries.len().saturating_sub(KEEP_AFTER_COMPACTING);
        let kept: Vec<&Entry> = entries.iter().enumerate().filter(|(i, e)| *i >= cut || waiting.contains(&e.id)).map(|(_, e)| e).collect();
        let mut text = String::new();
        for entry in &kept {
            text.push_str(&serde_json::to_string(entry).map_err(|e| e.to_string())?);
            text.push('\n');
        }
        let temporary = self.path.with_extension("jsonl.tmp");
        let mut file = fs::File::create(&temporary).map_err(|e| format!("{}: {e}", temporary.display()))?;
        file.write_all(text.as_bytes()).and_then(|()| file.sync_all()).map_err(|e| e.to_string())?;
        fs::rename(&temporary, &self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        if let Some(dir) = self.path.parent() {
            sync_dir(dir);
        }
        Ok(entries.len() - kept.len())
    }
}

/// A change that failed before FORJEN answered (no binary, a timeout, an answer that could not be read)
/// was said to the person when it happened: it is closed. A queue operation that failed so stays open:
/// the queue may have received it, and its own record says so (`reconciled`).
fn unanswered_of(entries: &[Entry]) -> Vec<Entry> {
    let closed: std::collections::HashSet<&str> = entries
        .iter()
        .filter(|e| matches!(e.phase.as_str(), "answered" | "interrupted") || (e.phase == "failed" && !e.is_queue_operation()))
        .map(|e| e.id.as_str())
        .collect();
    let mut seen = std::collections::HashSet::new();
    entries.iter().filter(|e| e.phase == "confirmed" && !closed.contains(e.id.as_str()) && seen.insert(e.id.as_str())).cloned().collect()
}

/// Makes a new or renamed file's directory entry durable. Best effort: not every platform allows it.
fn sync_dir(dir: &Path) {
    if let Ok(handle) = fs::File::open(dir) {
        let _ = handle.sync_all();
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
        audit.confirmed(&first, false).unwrap();
        audit.answered(&first, "applied", "").unwrap();
        audit.confirmed(&second, false).unwrap();
        audit.failed(&second, "no answer within 15 s").unwrap();
        let lost = audit.unanswered();
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].id, second.id.as_str());
        assert_eq!(audit.entries().len(), 4);
        assert_eq!(lost[0].resend(), Some(second.request()), "sent again under the same identifier");
    }

    #[test]
    fn a_change_that_failed_before_an_answer_is_closed_but_a_queue_operation_stays_open() {
        let dir = tempfile::tempdir().unwrap();
        let audit = Audit::new(dir.path());
        let verify = crate::ops::plan_gate(std::path::Path::new("/tmp/repo"));
        audit.confirmed(&verify, false).unwrap();
        audit.failed(&verify, "no answer within 15 s").unwrap();
        assert!(audit.unanswered().is_empty(), "said when it failed: not reported later as interrupted");
        let pause = plan_for_queue(&Machine::Local, Action::Resume, None).unwrap();
        audit.confirmed(&pause, false).unwrap();
        audit.failed(&pause, "no answer within 15 s").unwrap();
        assert_eq!(audit.unanswered().len(), 1, "the queue may have it: its own record says");
    }

    #[test]
    fn an_entry_appended_by_another_instance_while_compacting_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (one, other) = (Audit::new(dir.path()), Audit::new(dir.path()));
        let plan = plan_for_queue(&Machine::Local, Action::Resume, None).unwrap();
        one.confirmed(&plan, false).unwrap();
        one.answered(&plan, "applied", "").unwrap();
        // A long record, written at once rather than entry by entry.
        let pair = fs::read_to_string(one.path()).unwrap();
        fs::write(one.path(), pair.repeat(COMPACT_AFTER / 2 + 1)).unwrap();
        let late = plan_for_queue(&Machine::Local, Action::Pause, Some(5)).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| one.compact().unwrap());
            s.spawn(|| other.confirmed(&late, false).unwrap());
        });
        assert!(one.unanswered().iter().any(|e| e.id == late.id.as_str()), "the entry written meanwhile is still there");
    }

    #[test]
    fn a_damaged_line_does_not_hide_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let audit = Audit::new(dir.path());
        let plan = plan_for_queue(&Machine::Local, Action::Resume, None).unwrap();
        audit.confirmed(&plan, false).unwrap();
        let mut file = OpenOptions::new().append(true).open(audit.path()).unwrap();
        file.write_all(b"{not json\n").unwrap();
        audit.answered(&plan, "applied", "").unwrap();
        assert_eq!(audit.entries().len(), 2);
        assert!(audit.unanswered().is_empty());
    }

    #[test]
    fn a_high_risk_operation_is_not_recorded_or_sent_without_its_acknowledgement() {
        let dir = tempfile::tempdir().unwrap();
        let audit = Audit::new(dir.path());
        let run: crate::model::run::Run =
            serde_json::from_str(r#"{"id":"0123456789abcdef0123456789abcdef","kind":"supervised","state":"running","priority":0}"#).unwrap();
        let cancel = crate::ops::plan_for_run(&Machine::Local, &run, None, Action::Cancel, None).unwrap();
        assert!(audit.confirmed(&cancel, false).is_err());
        assert!(audit.entries().is_empty());
        audit.confirmed(&cancel, true).unwrap();
        let entry = &audit.entries()[0];
        assert_eq!((entry.risk.as_str(), entry.acknowledged), ("high", true));
    }

    #[test]
    fn reconciling_and_interrupting_close_an_operation_once() {
        let dir = tempfile::tempdir().unwrap();
        let audit = Audit::new(dir.path());
        let queue = plan_for_queue(&Machine::Local, Action::Pause, Some(5)).unwrap();
        let gate = crate::ops::plan_gate(std::path::Path::new("/w/app"));
        audit.confirmed(&queue, false).unwrap();
        audit.confirmed(&gate, false).unwrap();
        let lost = audit.unanswered();
        assert_eq!(lost.len(), 2);
        assert!(lost[0].is_queue_operation() && !lost[1].is_queue_operation());
        audit.reconciled(&lost[0], "applied", "found in the queue's record").unwrap();
        audit.abandoned(&lost[1]).unwrap();
        assert!(audit.unanswered().is_empty());
    }

    #[test]
    fn compacting_keeps_every_operation_still_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let audit = Audit::new(dir.path());
        let waiting = plan_for_queue(&Machine::Local, Action::Resume, None).unwrap();
        audit.confirmed(&waiting, false).unwrap();
        let mut text = std::fs::read_to_string(audit.path()).unwrap();
        let done = plan_for_queue(&Machine::Local, Action::Resume, None).unwrap();
        let line = serde_json::to_string(&Audit::entry(&done, "answered", "applied", "", false)).unwrap();
        for _ in 0..COMPACT_AFTER {
            text.push_str(&line);
            text.push('\n');
        }
        std::fs::write(audit.path(), text).unwrap();
        let dropped = audit.compact().unwrap();
        assert_eq!(dropped, COMPACT_AFTER + 1 - KEEP_AFTER_COMPACTING - 1);
        assert_eq!(audit.unanswered().len(), 1);
        assert_eq!(audit.unanswered()[0].id, waiting.id.as_str());
        assert_eq!(audit.compact().unwrap(), 0);
    }
}
