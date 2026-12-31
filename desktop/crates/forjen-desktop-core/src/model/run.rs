//! A run as the screens show it, read from the run contract without refusing what a newer FORJEN adds:
//! a state, class or kind this desktop does not know is kept by name and treated as "not passed, reason
//! unknown" (docs/contracts.md).

use std::collections::BTreeMap;

use forjen_contract::run::{FailureClass, RunKind, RunState};
use serde::Deserialize;

/// A value of one of the contract's closed lists, or a newer one kept by its name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Named<T> {
    Known(T),
    Other(String),
}

impl<T: Copy> Named<T> {
    pub fn known(&self) -> Option<T> {
        match self {
            Named::Known(value) => Some(*value),
            Named::Other(_) => None,
        }
    }
}

fn state_of(text: &str) -> Named<RunState> {
    RunState::parse(text).map_or_else(|| Named::Other(text.to_owned()), Named::Known)
}

fn class_of(text: &str) -> Named<FailureClass> {
    FailureClass::parse(text).map_or_else(|| Named::Other(text.to_owned()), Named::Known)
}

/// How FORJEN knows about a run. An observed run was reported by another system and not measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provenance {
    Supervised,
    Observed,
    Unknown,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Code {
    pub repo: String,
    pub worktree: String,
    pub commit: String,
    pub branch: String,
    pub dirty: bool,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Requester {
    pub kind: String,
    pub name: String,
    pub session: String,
    pub labels: BTreeMap<String, String>,
    pub ci: BTreeMap<String, String>,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Usage {
    pub peak_rss_mb: Option<u64>,
    pub cpu_seconds: Option<f64>,
    pub peak_processes: Option<u32>,
    pub pressure_seconds: Option<f64>,
    pub unmeasured: Vec<String>,
}

/// The wire form, every closed list as text.
#[derive(Deserialize, Clone, Debug)]
struct Wire {
    id: String,
    #[serde(default)]
    origin: String,
    #[serde(default)]
    kind: String,
    state: String,
    #[serde(default)]
    class: Option<String>,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    cleanup: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    check: String,
    #[serde(default)]
    profile: String,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    retry_of: Option<String>,
    #[serde(default)]
    attempt: u32,
    #[serde(default)]
    exit_code: Option<i32>,
    #[serde(default)]
    signal: Option<i32>,
    #[serde(default)]
    requested: f64,
    #[serde(default)]
    started: Option<f64>,
    #[serde(default)]
    ended: Option<f64>,
    #[serde(default)]
    queue_seconds: f64,
    #[serde(default)]
    run_seconds: f64,
    #[serde(default)]
    priority: i32,
    #[serde(default)]
    position: Option<u32>,
    #[serde(default)]
    workers: Option<u32>,
    #[serde(default)]
    memory_mb: Option<u64>,
    #[serde(default)]
    cancel_requested: bool,
    #[serde(default)]
    code: Code,
    #[serde(default)]
    requester: Requester,
    #[serde(default)]
    reused_from: Option<String>,
    #[serde(default)]
    usage: Usage,
    #[serde(default)]
    log: String,
    #[serde(default)]
    log_bytes: u64,
}

/// One run.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub id: String,
    pub origin: String,
    pub provenance: Provenance,
    pub state: Named<RunState>,
    pub class: Option<Named<FailureClass>>,
    pub reason: String,
    pub cleanup: String,
    pub label: String,
    pub check: String,
    pub profile: String,
    pub parent: Option<String>,
    pub retry_of: Option<String>,
    pub attempt: u32,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub requested: f64,
    pub started: Option<f64>,
    pub ended: Option<f64>,
    pub queue_seconds: f64,
    pub run_seconds: f64,
    pub priority: i32,
    pub position: Option<u32>,
    pub workers: Option<u32>,
    pub memory_mb: Option<u64>,
    pub cancel_requested: bool,
    pub code: Code,
    pub requester: Requester,
    pub reused_from: Option<String>,
    pub usage: Usage,
    pub log: String,
    pub log_bytes: u64,
}

impl<'de> Deserialize<'de> for Run {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Wire::deserialize(deserializer).map(Run::from)
    }
}

impl From<Wire> for Run {
    fn from(w: Wire) -> Self {
        let provenance = match RunKind::parse(&w.kind) {
            Some(RunKind::Supervised) => Provenance::Supervised,
            Some(RunKind::Observed) => Provenance::Observed,
            None => Provenance::Unknown,
        };
        Run {
            state: state_of(&w.state),
            class: w.class.as_deref().map(class_of),
            provenance,
            id: w.id,
            origin: w.origin,
            reason: w.reason,
            cleanup: w.cleanup,
            label: w.label,
            check: w.check,
            profile: w.profile,
            parent: w.parent,
            retry_of: w.retry_of,
            attempt: w.attempt,
            exit_code: w.exit_code,
            signal: w.signal,
            requested: w.requested,
            started: w.started,
            ended: w.ended,
            queue_seconds: w.queue_seconds,
            run_seconds: w.run_seconds,
            priority: w.priority,
            position: w.position,
            workers: w.workers,
            memory_mb: w.memory_mb,
            cancel_requested: w.cancel_requested,
            code: w.code,
            requester: w.requester,
            reused_from: w.reused_from,
            usage: w.usage,
            log: w.log,
            log_bytes: w.log_bytes,
        }
    }
}

/// What the screens group runs by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Outcome {
    Waiting,
    Active,
    Passed,
    /// The change's problem: `code`, `test`.
    Failed,
    /// The machine's problem, or a stop: worth a look, not the code's fault.
    Stopped,
    /// Nothing ran (rejected, expired, withdrawn) or proof was reused.
    NotRun,
    Reused,
    /// A state or class this desktop does not know: not passed, reason unknown.
    Unknown,
}

impl Run {
    pub fn is_open(&self) -> bool {
        self.state.known().is_some_and(|s| !s.is_final())
    }

    pub fn outcome(&self) -> Outcome {
        let Some(state) = self.state.known() else { return Outcome::Unknown };
        match state {
            RunState::Requested | RunState::Queued | RunState::Held => Outcome::Waiting,
            RunState::Admitted | RunState::Running | RunState::Suspended | RunState::Orphaned => Outcome::Active,
            RunState::Passed => Outcome::Passed,
            RunState::Reused => Outcome::Reused,
            RunState::Withdrawn | RunState::Rejected | RunState::Expired | RunState::NotStarted => Outcome::NotRun,
            RunState::Failed => match self.class.as_ref().and_then(Named::known) {
                Some(FailureClass::Code | FailureClass::Test) | None => Outcome::Failed,
                Some(FailureClass::Unknown) => Outcome::Unknown,
                Some(_) => Outcome::Stopped,
            },
            RunState::Interrupted | RunState::Cancelled | RunState::Abandoned => Outcome::Stopped,
        }
    }

    /// Whether the failure belongs to the machine and retrying is right (docs/integration.md §5).
    pub fn machine_failure(&self) -> bool {
        matches!(
            self.class.as_ref().and_then(Named::known),
            Some(FailureClass::Infrastructure | FailureClass::Admission | FailureClass::OomConfirmed | FailureClass::KilledUnknown)
        )
    }

    pub fn state_text(&self) -> &str {
        match &self.state {
            Named::Known(state) => state.as_str(),
            Named::Other(text) => text,
        }
    }

    /// The state as a person reads it: FORJEN's own word in English, one this desktop does not know as it
    /// came. Logic compares [`Run::state_text`], never this.
    pub fn state_words(&self) -> &str {
        use crate::i18n::tr;
        match self.state_text() {
            "requested" => tr("requested"),
            "queued" => tr("queued"),
            "held" => tr("held"),
            "admitted" => tr("admitted"),
            "running" => tr("running"),
            "suspended" => tr("suspended"),
            "orphaned" => tr("orphaned"),
            "passed" => tr("passed"),
            "failed" => tr("failed"),
            "interrupted" => tr("interrupted"),
            "cancelled" => tr("cancelled"),
            "abandoned" => tr("abandoned"),
            "reused" => tr("reused"),
            "withdrawn" => tr("withdrawn"),
            "rejected" => tr("rejected"),
            "expired" => tr("expired"),
            "not-started" => tr("not-started"),
            other => other,
        }
    }

    /// The class of failure as a person reads it, the same way.
    pub fn class_words(&self) -> Option<&str> {
        use crate::i18n::tr;
        Some(match self.class_text()? {
            "code" => tr("by the check"),
            "test" => tr("test"),
            "infrastructure" => tr("infrastructure"),
            "cancellation" => tr("cancellation"),
            "admission" => tr("admission"),
            "oom-confirmed" => tr("oom-confirmed"),
            "killed-unknown" => tr("killed-unknown"),
            "timeout" => tr("timeout"),
            "stalled" => tr("stalled"),
            "unknown" => tr("unknown"),
            other => other,
        })
    }

    pub fn class_text(&self) -> Option<&str> {
        self.class.as_ref().map(|class| match class {
            Named::Known(class) => class.as_str(),
            Named::Other(text) => text.as_str(),
        })
    }

    /// Who asked, in a few words: the agent or CI, else the kind.
    pub fn requester_text(&self) -> String {
        let r = &self.requester;
        match (r.kind.as_str(), r.name.as_str()) {
            ("", "") => "—".into(),
            (kind, "") => kind.into(),
            (_, name) => name.into(),
        }
    }

    /// The labels an integrating tool attached (task, plan, worker…), REIN's among them.
    pub fn label(&self, key: &str) -> Option<&str> {
        self.requester.labels.get(key).map(String::as_str)
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct RunList {
    /// The cursor of the next, older page, when this one stopped at its limit (FORJEN 0.4.1).
    #[serde(default)]
    pub next: Option<String>,
    pub runs: Vec<Run>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Event {
    #[serde(default)]
    pub seq: u32,
    pub at: f64,
    pub kind: String,
    #[serde(default)]
    pub data: serde_json::Value,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Sample {
    pub at: f64,
    pub rss_mb: Option<u64>,
    pub cpu_seconds: Option<f64>,
    pub host_available_mb: Option<u64>,
    pub host_load: Option<f64>,
    pub pressure: Option<f64>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Incident {
    pub at: f64,
    #[serde(default)]
    pub run: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub detail: serde_json::Value,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Used {
    pub memory_mb: Option<u64>,
    pub disk_mb: Option<u64>,
    pub tmpfs_mb: Option<u64>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Resource {
    pub id: String,
    #[serde(default)]
    pub run: String,
    pub kind: String,
    pub name: String,
    pub state: String,
    #[serde(default)]
    pub memory_mb: u64,
    #[serde(default)]
    pub disk_mb: u64,
    #[serde(default)]
    pub tmpfs_mb: u64,
    #[serde(default)]
    pub created: f64,
    #[serde(default)]
    pub released: Option<f64>,
    #[serde(default)]
    pub used: Used,
    #[serde(default)]
    pub note: String,
}

/// `runs show`.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct RunDetail {
    pub run: Run,
    #[serde(default)]
    pub events: Vec<Event>,
    #[serde(default)]
    pub samples: Vec<Sample>,
    #[serde(default)]
    pub resources: Vec<Resource>,
    #[serde(default)]
    pub incidents: Vec<Incident>,
    #[serde(default)]
    pub children: Vec<Run>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Wait {
    pub reason: String,
    pub seconds: f64,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct HostReading {
    pub available_mb: Option<u64>,
    pub swap_used_mb: Option<u64>,
    pub load1: Option<f64>,
    pub pressure: Option<f64>,
    pub other_runs: Option<u32>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Neighbour {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub overlap_seconds: f64,
    #[serde(default)]
    pub peak_rss_mb: Option<u64>,
}

/// `runs explain`: the verdict, each sentence resting on the ledger, and what is not known.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Explanation {
    pub verdict: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub unknown: Vec<String>,
    #[serde(default)]
    pub waits: Vec<Wait>,
    #[serde(default)]
    pub admitted_with: Option<HostReading>,
    #[serde(default)]
    pub ended_with: Option<HostReading>,
    #[serde(default)]
    pub neighbours: Vec<Neighbour>,
    #[serde(default)]
    pub incidents: Vec<Incident>,
}

/// One record of `runs logs --json`.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct LogRecord {
    /// Its place in the run's log (FORJEN 0.4.1): a reader resumes after the last one it holds.
    #[serde(default)]
    pub seq: Option<u64>,
    #[serde(default)]
    pub ms: u64,
    #[serde(default)]
    pub stream: String,
    #[serde(default)]
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(json: &str) -> Run {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_newer_state_is_kept_and_read_as_not_passed() {
        let r = run(r#"{"id":"ab12","state":"teleported","kind":"supervised"}"#);
        assert_eq!(r.state, Named::Other("teleported".into()));
        assert_eq!(r.outcome(), Outcome::Unknown);
        assert!(!r.is_open());
        assert_eq!(r.state_text(), "teleported");
    }

    #[test]
    fn failures_are_split_by_whose_problem_they_are() {
        let code = run(r#"{"id":"a1b2","state":"failed","class":"test"}"#);
        let machine = run(r#"{"id":"a1b2","state":"failed","class":"oom-confirmed"}"#);
        let unknown = run(r#"{"id":"a1b2","state":"failed","class":"cosmic-ray"}"#);
        assert_eq!(code.outcome(), Outcome::Failed);
        assert!(!code.machine_failure());
        assert_eq!(machine.outcome(), Outcome::Stopped);
        assert!(machine.machine_failure());
        assert_eq!(unknown.class_text(), Some("cosmic-ray"));
    }

    #[test]
    fn observed_runs_say_so() {
        let r = run(r#"{"id":"a1b2","state":"passed","kind":"observed"}"#);
        assert_eq!(r.provenance, Provenance::Observed);
        assert_eq!(run(r#"{"id":"a1b2","state":"passed"}"#).provenance, Provenance::Unknown);
    }

    #[test]
    fn absent_measurements_stay_absent() {
        let r = run(r#"{"id":"a1b2","state":"running","usage":{"cpu_seconds":1.5}}"#);
        assert_eq!(r.usage.peak_rss_mb, None);
        assert_eq!(r.usage.cpu_seconds, Some(1.5));
        assert!(r.is_open());
    }
}
