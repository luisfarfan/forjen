//! The run contract: what the engine records about every execution, and the documents other tools read
//! (`forjen runs …`, `forjen engine snapshot`). Consumers depend on these JSON shapes, never on the text
//! FORJEN prints for people.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Exit codes of `forjen run` when the command's own code does not apply.
pub mod exit {
    /// No room on the machine within the wait: the command did not run.
    pub const EXPIRED: i32 = 75;
    /// Stopped for running too long or for making no progress.
    pub const TIMEOUT: i32 = 124;
    /// Admission could not be decided or the run was lost: the command's result is unknown.
    pub const REJECTED: i32 = 125;
    /// The command could not be started.
    pub const NOT_STARTED: i32 = 126;
    /// Cancelled on request.
    pub const CANCELLED: i32 = 143;
}

macro_rules! text_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident => $text:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$vmeta])* #[serde(rename = $text)] $variant,)+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant,)+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text,)+
                }
            }

            pub fn parse(text: &str) -> Option<$name> {
                match text {
                    $($text => Some($name::$variant),)+
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

text_enum! {
    /// Where a run is in its life. The first seven are open; the rest are final.
    RunState {
        /// Recorded; its code state is being identified.
        Requested => "requested",
        /// Waiting for room on the machine.
        Queued => "queued",
        /// Waiting while an operator has paused new admissions.
        Held => "held",
        /// Room was reserved; the command is being started.
        Admitted => "admitted",
        Running => "running",
        /// Stopped in place on request; it keeps its reservation.
        Suspended => "suspended",
        /// Its supervisor is gone and its processes are still there.
        Orphaned => "orphaned",
        Passed => "passed",
        /// The command ran to its end and failed.
        Failed => "failed",
        /// Stopped from outside without anyone asking: a time limit, no progress, a signal.
        Interrupted => "interrupted",
        /// Stopped on request after it had started.
        Cancelled => "cancelled",
        /// Taken out of the queue on request before it started.
        Withdrawn => "withdrawn",
        /// Admission could not be decided safely, or the request was invalid: nothing ran.
        Rejected => "rejected",
        /// No room within the wait: nothing ran.
        Expired => "expired",
        /// An earlier proof of exactly this was reused: nothing ran.
        Reused => "reused",
        /// Its supervisor disappeared: the outcome is unknown.
        Abandoned => "abandoned",
        /// Admitted, and the command could not be launched.
        NotStarted => "not-started",
    }
}

impl RunState {
    pub fn is_final(self) -> bool {
        !matches!(
            self,
            RunState::Requested
                | RunState::Queued
                | RunState::Held
                | RunState::Admitted
                | RunState::Running
                | RunState::Suspended
                | RunState::Orphaned
        )
    }

    /// Still waiting for its turn.
    pub fn is_waiting(self) -> bool {
        matches!(self, RunState::Requested | RunState::Queued | RunState::Held)
    }
}

text_enum! {
    /// Why a run did not pass, as far as the evidence goes. Never a guess: without evidence it is `unknown`.
    FailureClass {
        /// The command judged the code and said no (a lint, a build, a type check).
        Code => "code",
        /// A test command ran to its end and failed.
        Test => "test",
        /// The machine or the tooling failed, not the code.
        Infrastructure => "infrastructure",
        Cancellation => "cancellation",
        /// It never ran: no room, or admission could not be decided.
        Admission => "admission",
        /// The kernel reported killing a process of this run for memory.
        OomConfirmed => "oom-confirmed",
        /// Killed by a signal nobody here sent, with no evidence of the cause.
        KilledUnknown => "killed-unknown",
        Timeout => "timeout",
        /// Stopped after making no progress for the configured time.
        Stalled => "stalled",
        Unknown => "unknown",
    }
}

text_enum! {
    /// What became of what a run left behind: processes, temporary files, registered resources.
    Cleanup {
        /// Nothing to clean.
        None => "none",
        Cleaning => "cleaning",
        Cleaned => "cleaned",
        /// Something is left that could not be removed, or whose ownership could not be proven.
        Pending => "pending",
    }
}

text_enum! {
    /// How FORJEN knows about a run.
    RunKind {
        /// FORJEN started and watched it.
        Supervised => "supervised",
        /// Reported by another system (a CI job, a step that failed before FORJEN ran).
        Observed => "observed",
    }
}

/// Who or what asked for a run, as names and digests: never arguments, prompts or secrets.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Requester {
    /// `agent`, `ci`, `person` or `unknown`.
    pub kind: String,
    /// The tool: `claude-code`, `codex`, `github-actions`…
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// A short digest of the session identifier, enough to group the runs of one session.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub session: String,
    /// Declared by the caller: task, plan, workflow, deploy and any other label of the integrating tool.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    /// The closed list of CI facts: repository, sha, ref, run, attempt, job, workflow, event, runner.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub ci: BTreeMap<String, String>,
}

/// The exact code a run was about.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CodeState {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub repo: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub worktree: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub commit: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub branch: String,
    /// The working tree differs from the commit.
    pub dirty: bool,
    /// Digest of the uncommitted state (changes and untracked files); empty when clean or not read.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub snapshot: String,
}

/// What a run used, measured while it ran.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Usage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak_rss_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak_processes: Option<u32>,
    /// The least memory the machine had available while it ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_host_available_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_host_swap_mb: Option<u64>,
    /// How long the machine was under critical memory pressure while it ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure_seconds: Option<f64>,
    /// The least free disk the machine had while it ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_host_disk_free_mb: Option<u64>,
    /// What could not be measured on this platform, said once.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unmeasured: Vec<String>,
}

/// One run as the ledger holds it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct RunView {
    pub id: String,
    /// The machine that recorded it.
    pub origin: String,
    pub kind: RunKind,
    pub state: RunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<FailureClass>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    pub cleanup: Cleanup,
    pub label: String,
    /// The check of the profile this run was, when it was one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub check: String,
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The run this one repeats, and which attempt it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_of: Option<String>,
    pub attempt: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<i32>,
    /// Unix seconds.
    pub requested: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admitted: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<f64>,
    /// From asked for to admitted: waiting for room (to started when it was never admitted).
    pub queue_seconds: f64,
    pub run_seconds: f64,
    /// From admitted to started: preparing the run (resources, its process), apart from the wait for
    /// room. Absent from runs read by a FORJEN before 0.9.0, whose `queue_seconds` includes it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub setup_seconds: f64,
    pub priority: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workers: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub exclusive: String,
    pub cancel_requested: bool,
    /// Its supervisor is alive and is the process that registered it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supervised: Option<bool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    pub code: CodeState,
    pub requester: Requester,
    /// Digest of the command line. The line itself is never stored.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Key of what a pass proves, when the caller gave one; and the run whose proof was reused.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub evidence_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reused_from: Option<String>,
    pub usage: Usage,
    /// `kept`, `truncated`, `lost` (could not be written), `expired` (removed by retention) or `none`.
    pub log: String,
    pub log_bytes: u64,
    pub forjen: String,
}

/// One thing that happened to a run, in order.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Event {
    pub seq: u32,
    pub at: f64,
    pub kind: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub data: serde_json::Value,
}

/// One measurement of a run and of the machine around it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Sample {
    pub at: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rss_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub processes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_available_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_swap_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_load: Option<f64>,
    /// Share of the last seconds some task waited for memory (Linux), or the pressure level (macOS).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure: Option<f64>,
    /// Free space on the disk FORJEN keeps its data on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_disk_free_mb: Option<u64>,
}

/// What a resource occupies now, by what it occupies it in. The three are different things and are never
/// added up: memory is what its processes hold, disk is storage, and tmpfs is storage that lives in
/// memory (it counts against the machine's memory and cannot be reclaimed until it is deleted). A
/// dimension its adapter does not report is absent, never zero.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Used {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmpfs_mb: Option<u64>,
}

impl Used {
    pub fn is_empty(&self) -> bool {
        self.memory_mb.is_none() && self.disk_mb.is_none() && self.tmpfs_mb.is_none()
    }
}

/// Something a run created outside its own processes: a container, a database, a directory.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct ResourceView {
    pub id: String,
    pub run: String,
    pub kind: String,
    pub name: String,
    /// `held`, `released`, `pending` (release failed or ownership not proven) or `lost` (already gone).
    pub state: String,
    /// What it was registered to need, in each dimension: memory of its processes, storage on disk,
    /// and storage in tmpfs.
    pub memory_mb: u64,
    pub disk_mb: u64,
    #[serde(default)]
    pub tmpfs_mb: u64,
    pub created: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<f64>,
    /// What its adapter last measured, by dimension.
    #[serde(default, skip_serializing_if = "Used::is_empty")]
    pub used: Used,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// Something that went wrong around the runs: a kill by the kernel, a full disk, a lost supervisor.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Incident {
    pub at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    pub kind: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub detail: serde_json::Value,
}

/// `forjen runs show`: everything about one run.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct RunDetail {
    pub schema: u32,
    pub run: RunView,
    pub events: Vec<Event>,
    pub samples: Vec<Sample>,
    pub resources: Vec<ResourceView>,
    pub incidents: Vec<Incident>,
    pub children: Vec<RunView>,
}

/// `forjen runs list`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct RunList {
    pub schema: u32,
    pub runs: Vec<RunView>,
    /// When the list stopped at its limit: the cursor of the next, older page (`runs list --cursor`).
    /// Absent on the last page, and from FORJEN before 0.4.1. Opaque: it is only given back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// The machine at one moment of a run: when it was admitted, or when it ended. What the machine does
/// not report is absent.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct HostReading {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swap_used_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load1: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_busy: Option<f64>,
    /// From 0 to 1, where 1 is critical.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure: Option<f64>,
    /// Memory in tmpfs and shared segments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_mb: Option<u64>,
    /// Kills for memory the kernel had counted by then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oom_kills: Option<u64>,
    /// Other runs of this engine that held room at that moment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_runs: Option<u32>,
}

/// Time a run spent waiting for one reason.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Wait {
    pub reason: String,
    pub seconds: f64,
}

/// Another run that overlapped the one being explained.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Neighbour {
    pub id: String,
    pub label: String,
    pub profile: String,
    pub state: RunState,
    pub overlap_seconds: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_rss_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u64>,
}

/// `forjen runs explain`: why a run ended as it did, what it used and what else was going on. Every
/// statement comes with the evidence it rests on; what is not known is said to be unknown.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Explanation {
    pub schema: u32,
    pub run: RunView,
    pub verdict: String,
    pub evidence: Vec<String>,
    pub unknown: Vec<String>,
    /// Every reason it waited for, with the time each one took.
    #[serde(default)]
    pub waits: Vec<Wait>,
    /// The machine when it was admitted and when it ended, for a run that got that far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admitted_with: Option<HostReading>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_with: Option<HostReading>,
    pub neighbours: Vec<Neighbour>,
    pub resources_held: Vec<ResourceView>,
    pub incidents: Vec<Incident>,
}

/// The machine as admission sees it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct HostView {
    pub id: String,
    pub platform: String,
    pub cores: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load1: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_busy: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swap_used_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_free_mb: Option<u64>,
    /// From 0 to 1, where 1 is critical.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure: Option<f64>,
    /// Memory in tmpfs and shared segments, which cannot be reclaimed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_mb: Option<u64>,
    /// Kills for memory the kernel has counted since it started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oom_kills: Option<u64>,
    /// The limits of the container or VM this process is in, when it is in one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub limited_by: String,
    /// Measurements this platform could not give.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
}

/// What admission would answer each profile right now.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Admits {
    pub workers: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Capacity {
    pub slots_used: u32,
    pub slots_total: u32,
    pub interactive_used: u32,
    pub interactive_total: u32,
    pub workers: u32,
    pub reserved_mb: u64,
    /// Memory registered resources (containers, temporary databases) still claim beyond what they
    /// occupy, of runs that ended or not. Their tmpfs is part of it: tmpfs lives in memory.
    pub resources_mb: u64,
    /// Disk and tmpfs those resources and the running profiles still claim beyond what they occupy.
    pub disk_promised_mb: u64,
    pub tmpfs_promised_mb: u64,
    /// Reservations other engines on this machine declare.
    pub peers_mb: u64,
    pub exclusive: BTreeMap<String, String>,
    pub admits: BTreeMap<String, Admits>,
}

/// An operator's pause of new admissions.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Pause {
    pub since: f64,
    pub until: f64,
    pub actor: String,
}

/// One request an operator made, and what came of it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Operation {
    pub id: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub params: serde_json::Value,
    pub actor: String,
    pub requested: f64,
    /// `applied`, `rejected` or `stopping`.
    pub state: String,
    /// For a rejection, a stable code: `unknown`, `ended`, `started`, `waiting`, `invalid`, `conflict`…
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub code: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
}

/// A run that another FORJEN queue has going on the same machine: work this queue cannot count.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
pub struct ForeignRun {
    /// Its supervisor.
    pub pid: i32,
    pub user: String,
}

/// Which queue answered.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct QueueView {
    pub dir: String,
    /// `machine` (declared for every user of the machine), `user`, or `isolated` (apart, because the
    /// process asked: it does not see the machine's other runs).
    pub scope: String,
    /// Runs of other queues seen on this machine. While there is one, nothing here is admitted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub foreign: Vec<ForeignRun>,
}

/// `forjen engine snapshot`: the whole queue of this machine, read without changing anything.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub schema: u32,
    pub tool: String,
    pub captured: f64,
    /// `workstation` or `ci`.
    pub role: String,
    /// False when this machine has no ledger yet.
    pub ledger: bool,
    #[serde(default)]
    pub queue: QueueView,
    pub host: HostView,
    pub capacity: Capacity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause: Option<Pause>,
    pub active: Vec<RunView>,
    pub recent: Vec<RunView>,
    pub resources: Vec<ResourceView>,
    pub operations: Vec<Operation>,
    /// The machines this queue can reach (`--remote NAME`), by name only: how it reaches them stays in its
    /// settings. Absent from FORJEN before 0.4.1, and when it reaches none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remotes: Vec<String>,
}

/// `forjen engine reservations`: what this engine holds, for another engine on the same machine to count.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
pub struct Reservations {
    pub schema: u32,
    pub reserved_mb: u64,
    pub workers: u32,
}

/// A run another system reports (`forjen runs import`): a CI job that failed before FORJEN started, a
/// deploy, a step of a pipeline. It is recorded as observed, never as supervised.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExternalRun {
    /// Stable in the reporting system: importing it twice records it once.
    pub source: String,
    pub source_id: String,
    pub label: String,
    pub state: RunState,
    #[serde(default)]
    pub class: Option<FailureClass>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub exit_code: Option<i32>,
    pub requested: f64,
    #[serde(default)]
    pub started: Option<f64>,
    #[serde(default)]
    pub ended: Option<f64>,
    #[serde(default)]
    pub code: CodeState,
    #[serde(default)]
    pub requester: Requester,
    /// The supervised run this one belongs with, when the reporter knows it.
    #[serde(default)]
    pub parent: Option<String>,
}

/// The report `forjen run --report FILE` writes when the run ends: what a caller needs to act on it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct RunReport {
    pub schema: u32,
    pub tool: String,
    pub run: RunView,
    /// The exit code `forjen run` returns.
    pub exit_code: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_round_trip_and_split_into_open_and_final() {
        for state in RunState::ALL {
            assert_eq!(RunState::parse(state.as_str()), Some(*state));
        }
        let open: Vec<&str> = RunState::ALL.iter().filter(|s| !s.is_final()).map(|s| s.as_str()).collect();
        assert_eq!(open, ["requested", "queued", "held", "admitted", "running", "suspended", "orphaned"]);
        assert_eq!(serde_json::to_string(&RunState::NotStarted).unwrap(), "\"not-started\"");
        assert_eq!(FailureClass::parse("oom-confirmed"), Some(FailureClass::OomConfirmed));
        assert_eq!(RunState::parse("done"), None);
    }
}

/// One line of `forjen runs logs --json`: what a run wrote, as it was kept.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct LogRecord {
    /// Where the record is in the run's log: increasing, and stable while the log is kept. A reader that
    /// lost its connection resumes after the last one it saw (`runs logs RUN --json --after SEQ`), so no
    /// line is missed or read twice. Absent from FORJEN before 0.4.1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// Milliseconds since the run started.
    pub ms: u64,
    /// `stdout`, `stderr`, or `gap`: lines that were not kept, and `text` says why.
    pub stream: String,
    pub text: String,
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}
