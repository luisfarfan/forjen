//! The performance lab: how the work of agents, people and CI uses the machines, observed from the runs
//! the engine recorded and the sessions the lab read, across machines, repositories, worktrees, sessions
//! and namespaces. It observes and compares; it changes nothing (no limit, no pipeline).
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The runs of one group, measured. A measure no run of the group reported is absent, never zero.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub key: String,
    pub runs: u32,
    pub failed: u32,
    /// Ended by a lack of memory, as the engine classified it.
    pub oom: u32,
    /// Stopped for running past their time.
    pub timed_out: u32,
    /// Not run: the evidence of an earlier pass of the same code was reused.
    pub reused: u32,
    pub queue_p50: f64,
    pub queue_p95: f64,
    pub run_p50: f64,
    pub run_p95: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_rss_mb: Option<u64>,
    /// The least memory the machine had left while one of them ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_host_available_mb: Option<u64>,
    /// Seconds some task waited for memory while they ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_seconds: Option<f64>,
    /// The least free disk the machine had while one of them ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_host_disk_free_mb: Option<u64>,
    /// Storage the resources they registered (containers, databases, temporary directories) took on disk
    /// and in tmpfs: the larger of what each was registered to need and what was measured. Absent when
    /// they registered none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_disk_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_tmpfs_mb: Option<u64>,
    /// Temporary directories they registered, and of all they registered, how many are still not
    /// released (the release failed, or whose they are could not be proven).
    #[serde(default)]
    pub temp_dirs: u32,
    #[serde(default)]
    pub resources_pending: u32,
    /// What they left behind: cleaned up, or still pending.
    #[serde(default)]
    pub cleaned: u32,
    #[serde(default)]
    pub cleanup_pending: u32,
    /// What the reused ones did not spend: the time of the runs whose proof they reused, where that run is
    /// among those read.
    #[serde(default)]
    pub reused_seconds_saved: f64,
}

/// One repository and branch, across what touched it: the sessions of agents (and the worktrees they
/// worked in), the runs on this machine and those CI reported, and those of REIN. The branch is a
/// digest, as sessions keep it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Correlation {
    pub repo: String,
    pub branch: String,
    pub worktrees: u32,
    pub sessions: u32,
    pub session_seconds: f64,
    pub rebases: u32,
    pub rebase_seconds: f64,
    /// Runs FORJEN supervised, and of them failed.
    pub runs: u32,
    pub failed: u32,
    /// Runs another system reported (CI), and of them failed.
    pub ci_runs: u32,
    pub ci_failed: u32,
    /// Runs whose namespace is REIN's, and sessions that invoked one of its skills.
    pub rein_runs: u32,
    pub rein_sessions: u32,
    pub reused: u32,
    pub reused_seconds_saved: f64,
}

/// One step of a critical path: a run, and what it spent waiting and running.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PathStep {
    pub run: String,
    pub label: String,
    pub queue_seconds: f64,
    pub run_seconds: f64,
}

/// The chain of runs that decided how long a run with children took: from it, the child that ended
/// last, and so on.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CriticalPath {
    pub root: String,
    pub label: String,
    /// From the request of the first run to the end of the last.
    pub seconds: f64,
    /// Of those, spent waiting in the queue along the chain.
    pub queued: f64,
    pub steps: Vec<PathStep>,
}

/// What sessions did that runs do not show, per group (a repository, a namespace of skills).
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SessionGroup {
    pub key: String,
    pub sessions: u32,
    pub seconds: f64,
    pub tokens: u64,
    pub verifications: u32,
    pub rebases: u32,
    pub rebase_seconds: f64,
    /// Commands whose output spoke of a lack of memory.
    pub oom: u32,
}

/// `forjen lab perf --json`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PerfReport {
    pub schema: u32,
    pub forjen: String,
    pub from: f64,
    pub to: f64,
    /// Digests of the machines the runs and sessions came from.
    pub machines: Vec<String>,
    /// Runs by `machine`, `repo`, `worktree`, `requester` (`agent:claude-code`, `ci:github-actions`),
    /// `namespace` and `check`.
    pub runs: BTreeMap<String, Vec<Group>>,
    /// Sessions by `repo`, `worktree`, `machine` and `namespace` (of the skills they invoked).
    pub sessions: BTreeMap<String, Vec<SessionGroup>>,
    pub critical: Vec<CriticalPath>,
    /// Repositories and branches, most touched first, at most twenty.
    #[serde(default)]
    pub correlated: Vec<Correlation>,
}

/// Which runs a side of an experiment is made of. Every field given must match; none given matches all.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub check: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repo: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub machine: String,
    /// `agent:claude-code`, `ci:github-actions`, or a kind alone (`ci`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub requester: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub namespace: String,
    /// Unix seconds: runs requested from, and before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<f64>,
}

/// An experiment written down before it is read: what is compared, by which measure, and how many runs a
/// side needs before anything is said.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Experiment {
    pub schema: u32,
    pub name: String,
    pub hypothesis: String,
    /// `run_seconds`, `queue_seconds`, `cpu_seconds` or `peak_rss_mb`.
    pub metric: String,
    pub baseline: Selector,
    pub candidate: Selector,
    #[serde(default = "min_runs")]
    pub min_runs: u32,
}

fn min_runs() -> u32 {
    10
}

/// What an experiment's runs say.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ExperimentVerdict {
    /// A side has fewer runs than the experiment asked for: nothing is said.
    InsufficientEvidence,
    /// No difference the runs can tell from chance.
    NoDifference,
    Lower,
    Higher,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExperimentResult {
    pub schema: u32,
    pub forjen: String,
    pub experiment: Experiment,
    /// Digest of the experiment as written: the result is about that one.
    pub digest: String,
    pub baseline_runs: u32,
    pub candidate_runs: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_median: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_median: Option<f64>,
    /// Two-sided, by the rank-sum test (normal approximation, ties corrected).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<f64>,
    pub verdict: ExperimentVerdict,
    /// Runs each side selected that failed (failed, interrupted, out of memory, timed out): a candidate
    /// that is faster when it passes and fails more often is not better.
    #[serde(default)]
    pub baseline_failed: u32,
    #[serde(default)]
    pub candidate_failed: u32,
    /// Two-sided, by Fisher's exact test on passed against failed; absent with too few runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_p: Option<f64>,
    /// How the failure rate went with the candidate, read the same way as `verdict`.
    #[serde(default = "insufficient")]
    pub failure_verdict: ExperimentVerdict,
    /// What else differs between the sides and could explain a difference: machines, FORJEN versions,
    /// repositories, requesters, when they ran. A result with any is to be read with them.
    #[serde(default)]
    pub confounders: Vec<String>,
    /// The runs read, each side, at most twenty: enough to check by hand.
    pub evidence: Vec<String>,
}

fn insufficient() -> ExperimentVerdict {
    ExperimentVerdict::InsufficientEvidence
}
