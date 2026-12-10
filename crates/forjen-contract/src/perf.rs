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
    /// What both sides must share for a run to be compared: `command` (the same command line, by its
    /// digest), `machine`, `requester` (its kind). A run whose value the other side never had is left out
    /// and counted in `not_comparable`. Empty: every selected run is compared, as before 0.9.0.
    #[serde(skip)]
    pub same: Vec<String>,
}

/// An experiment's file: the experiment, and what it led to. The file, in the repository that owns the
/// change, is the record: FORJEN reads it and never writes it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExperimentFile {
    pub schema: u32,
    pub name: String,
    pub hypothesis: String,
    /// `run_seconds`, `queue_seconds`, `cpu_seconds` or `peak_rss_mb`.
    pub metric: String,
    pub baseline: Selector,
    pub candidate: Selector,
    #[serde(default = "min_runs")]
    pub min_runs: u32,
    /// What both sides must share for a run to be compared: `command` (the same command line, by its
    /// digest), `machine`, `requester` (its kind). A run whose value the other side never had is left out,
    /// counted in the result's `confounders`. Empty: every selected run is compared, as before 0.9.0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub same: Vec<String>,
    /// The runs after the candidate was adopted, read against the baseline the same way: whether the
    /// gain held once it was the rule. Absent until there is something adopted to measure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Selector>,
    /// Where the experiment stands, as the people who run it write it down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<ExperimentRecord>,
}

impl ExperimentFile {
    /// The experiment itself: what is compared, and how.
    pub fn experiment(&self) -> Experiment {
        Experiment {
            schema: self.schema,
            name: self.name.clone(),
            hypothesis: self.hypothesis.clone(),
            metric: self.metric.clone(),
            baseline: self.baseline.clone(),
            candidate: self.candidate.clone(),
            min_runs: self.min_runs,
            same: self.same.clone(),
        }
    }
}

/// What an experiment led to, kept in its file (`[record]`) whether it worked or not: a rejected
/// experiment is what keeps the next one from repeating it without new evidence.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExperimentRecord {
    #[serde(default)]
    pub status: ExperimentStatus,
    /// The repository that owns the change (the fix lives there, never in FORJEN).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner: String,
    /// The bottleneck it answers: an `id` from `forjen lab bottlenecks`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub opportunity: String,
    /// The pull request or commit that carries the candidate.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub change: String,
    /// Who decided what, and why.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub decision: String,
    /// How the candidate is undone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rollback: String,
}

/// Where an experiment stands.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum ExperimentStatus {
    /// Written down, nothing run yet.
    #[default]
    Proposed,
    /// The candidate is being run.
    Running,
    /// A person adopted the candidate.
    Adopted,
    /// A person decided against it: the result, the reasons and the file stay.
    Rejected,
    /// Adopted, then undone.
    RolledBack,
}

impl ExperimentStatus {
    pub fn name(self) -> &'static str {
        match self {
            ExperimentStatus::Proposed => "proposed",
            ExperimentStatus::Running => "running",
            ExperimentStatus::Adopted => "adopted",
            ExperimentStatus::Rejected => "rejected",
            ExperimentStatus::RolledBack => "rolled-back",
        }
    }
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
    /// Selected runs left out because the other side shares none of their `same` values: they are not
    /// compared, and the verdict is read without them.
    /// Also said in `confounders` (the document is read closed since 0.7.0).
    #[serde(skip)]
    pub not_comparable: u32,
    /// The runs read, each side, at most twenty: enough to check by hand.
    pub evidence: Vec<String>,
}

/// What the runs after adoption say against the baseline.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AfterResult {
    pub runs: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<f64>,
    pub verdict: ExperimentVerdict,
    #[serde(default)]
    pub failed: u32,
    pub failure_verdict: ExperimentVerdict,
}

/// `forjen lab experiments --json`: every experiment of a directory, worked or not, each read from the
/// runs as a single file is.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExperimentList {
    pub schema: u32,
    pub forjen: String,
    pub experiments: Vec<ListedExperiment>,
    /// Files that could not be read as an experiment, with why.
    #[serde(default)]
    pub problems: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ListedExperiment {
    /// The file, relative to the directory read.
    pub file: String,
    pub result: ExperimentResult,
    /// What its file says it led to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<ExperimentRecord>,
    /// The runs its `after` selected, read against the baseline as the candidate is. Absent without
    /// `after`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<AfterResult>,
}

/// What a bottleneck costs.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum BottleneckKind {
    /// Time the check's runs took.
    Slow,
    /// Time the check's runs waited for room, those given up on in the queue included.
    Waiting,
    /// Time spent on failed runs of a proof that never passed in the window, or that cannot be told
    /// apart (no evidence key, no command, a dirty tree).
    Failing,
    /// Time spent on failed runs of a proof that also passed: the same evidence key, or the same clean
    /// commit and command, both failed and passed. Not proof of a flaky check (the environment may have
    /// changed), but where to look.
    Flaky,
    /// Time spent proving again what was proven: a passing run of the same proof as an earlier pass
    /// (same evidence key, or same clean commit and command), that ran instead of reusing it.
    Repeated,
}

impl BottleneckKind {
    pub fn name(self) -> &'static str {
        match self {
            BottleneckKind::Slow => "slow",
            BottleneckKind::Waiting => "waiting",
            BottleneckKind::Failing => "failing",
            BottleneckKind::Flaky => "flaky",
            BottleneckKind::Repeated => "repeated",
        }
    }
}

/// How much the evidence behind a number can carry.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum Confidence {
    /// Fewer than 10 runs.
    Low,
    /// 10 to 29.
    Medium,
    /// 30 or more.
    High,
}

/// An experiment already written down for a bottleneck.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Tried {
    pub file: String,
    pub name: String,
    pub status: ExperimentStatus,
}

/// One place where verification time goes, measured from the runs. Facts only: what it would cost to
/// fix and what could break are not measured, and are left to whoever investigates.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Bottleneck {
    /// Stable across reports: `<kind>:<repo>:<check>`.
    pub id: String,
    pub kind: BottleneckKind,
    /// The repository the runs were of: where a fix would live.
    pub repo: String,
    /// The check, else the label, of the runs.
    pub check: String,
    /// What it cost in the window, in hours: summed over its runs, so runs that overlapped count each.
    pub hours: f64,
    /// The same runs as elapsed time: the hours in which at least one of them was running (or waiting,
    /// for `waiting`). Below `hours` when they overlapped. Absent from reports before 0.9.0.
    /// Said in `measure` too (the document is read closed since 0.8.0).
    #[serde(skip)]
    pub wall_hours: Option<f64>,
    /// How many different commands (by digest) its runs ran: above one, the label groups different work.
    #[serde(skip)]
    pub commands: Option<u32>,
    /// The runs behind the number.
    pub runs: u32,
    pub confidence: Confidence,
    /// `hours` weighted by confidence (1, 0.6, 0.3): the order of the list.
    pub score: f64,
    /// The measure, as a sentence.
    pub measure: String,
    /// Some of the runs behind it, at most ten: enough to check by hand.
    pub evidence: Vec<String>,
    /// Experiments of `--experiments DIR` that answer it: by `record.opportunity`, else (`slow` and
    /// `waiting` only) by a baseline that selects the same repository and check with a metric of that kind.
    #[serde(default)]
    pub tried: Vec<Tried>,
}

/// `forjen lab bottlenecks --json`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BottleneckReport {
    pub schema: u32,
    pub forjen: String,
    pub from: f64,
    pub to: f64,
    /// Runs read in the window.
    pub runs: u32,
    pub bottlenecks: Vec<Bottleneck>,
    /// What the runs cannot say, and why.
    #[serde(default)]
    pub unknowns: Vec<String>,
}

fn insufficient() -> ExperimentVerdict {
    ExperimentVerdict::InsufficientEvidence
}
