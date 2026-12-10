//! How a change travels from a plan to production, and what verifying it costs on the way.
//!
//! - `lab-gate` and `lab-change` are what the lab keeps of the records a planner keeps anyway (REIN's
//!   gate logs and ship states): numbers, identifiers it gives (a change, a task, a run, a commit) and the
//!   shapes of commands; never a path, a branch name, a file list or an argument.
//! - `flow-report` (`forjen lab flow --json`) counts every execution of every verification, says why
//!   each ran, what it took and which repeated a proof; traces each change through the identifiers its
//!   records share; and says what cannot be known, and why.
//! - `velocity-report` (`forjen lab velocity --json`) measures delivery from git and observed runs:
//!   lead time, deployment frequency, change failure rate, recovery time, throughput. A measure without
//!   evidence is absent with its reason, never zero.
//!
//! Joins are made only on identifiers two records both carry (a change's name, a task id, a commit, a
//! working tree's digest, a run's id), never on closeness in time.

use serde::{Deserialize, Serialize};

/// One gate a planner ran: a set of checks (slots) on a working tree, with their outcomes and times.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    pub schema: u32,
    /// A digest of the record as it was read: reading it twice keeps it once.
    pub id: String,
    /// `rein-ship` (a gate of a shipped plan) or `rein-local` (`rein gate`, `rein quick done`).
    pub source: String,
    /// A digest of the machine's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub machine: String,
    /// The repository, as the planner names it.
    pub repo: String,
    /// The change (the plan's name) and the task, when the gate belongs to one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub change: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub task: String,
    /// `task` (what one task reaches) or `full` (the repository's whole certification).
    pub tier: String,
    /// `task`, `repo`, `audit`, `local`: what asked for it.
    pub kind: String,
    /// Unix seconds.
    pub at: f64,
    /// A digest of the working tree's path.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worktree: String,
    /// A digest of the base branch it was judged against.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base: String,
    /// The base commit, when the planner records it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base_sha: String,
    /// The commit judged, and a digest of the uncommitted state of the tree on top of it, when the
    /// planner records them. Without both, whether two gates judged the same code cannot be known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub head: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tree_state: String,
    /// Digests the planner gives of its policy and environment, and its version.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub policy: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub env: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub planner_version: String,
    /// `green`, `red`, `setup`.
    pub decision: String,
    pub exit: i32,
    /// How the tests were chosen for a task gate (`affected`, `all`) and how many targets.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub selection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<u32>,
    pub slots: Vec<GateSlot>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GateSlot {
    /// `lint`, `typecheck`, `test`, `build`, `testIntegration`...
    pub slot: String,
    /// The command's shape (`pytest`, `mise run test:unit`).
    #[serde(default)]
    pub command: String,
    pub seconds: f64,
    /// The planner reused its own earlier result instead of running it.
    pub cached: bool,
    /// `ok`, `failed`, `timeout`, `skipped`, `not_invocable`, `proves_nothing`, `not_observed`.
    pub outcome: String,
    /// The engine's id of the run that executed it, when the planner records it: that run is then the
    /// same execution, removed by identifier.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub run: String,
}

impl GateSlot {
    /// It ran (it was not skipped, reused or impossible to start).
    pub fn ran(&self) -> bool {
        !self.cached && matches!(self.outcome.as_str(), "ok" | "failed" | "timeout" | "proves_nothing")
    }
}

/// A change a planner shipped: its tasks, who did them, where, from which commit.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub schema: u32,
    /// `<change>@<run>`: one run of the plan.
    pub id: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub machine: String,
    /// The repository holding the plan.
    pub root: String,
    pub change: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub run: String,
    /// `done`, `implementing`, `audit`, `cancelled`...
    pub phase: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub audit: String,
    #[serde(default)]
    pub audit_rounds: u32,
    /// The repositories it touched, and a digest of each one's working tree.
    pub repos: Vec<ChangeRepo>,
    pub tasks: Vec<ChangeTask>,
    /// How many files it changed, when recorded.
    #[serde(default)]
    pub changed_files: u32,
    /// Unix seconds of its first and last known moment (a task's start, a gate).
    #[serde(default)]
    pub started: f64,
    #[serde(default)]
    pub ended: f64,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChangeRepo {
    pub repo: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worktree: String,
    /// The last full gate's status there (`passed`, `failed`), when recorded.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gate: String,
    /// The commit it was integrated as, when the planner records it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub integrated: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChangeTask {
    pub id: String,
    pub repo: String,
    /// `implementation`, `gate`, `review`...
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    pub status: String,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub dispatches: u32,
    /// The commit it started from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub launch_head: String,
    #[serde(default)]
    pub started: f64,
}

/// `forjen lab flow --json`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FlowReport {
    pub schema: u32,
    pub forjen: String,
    /// Unix seconds of the window read.
    pub since: f64,
    pub until: f64,
    /// How many records each source gave, after their duplicates were removed.
    pub sources: Vec<SourceCount>,
    /// Every verification, by repository, slot, tier and source.
    pub verifications: Vec<Verification>,
    /// Proofs made again: measured where the records say the code was the same, otherwise listed as
    /// candidates with what is missing to know.
    pub repeats: Vec<Repeat>,
    /// Each change, traced through the identifiers its records share.
    pub changes: Vec<ChangeTrace>,
    /// How many changes and gates were under way at once, at most.
    pub concurrency: Concurrency,
    /// Totals over the window.
    pub totals: FlowTotals,
    /// What a number of changes at once would cost under the recorded policy and under certification
    /// once per integrated candidate, when `--parallel N` asked for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenarios: Vec<Scenario>,
    /// What these records cannot say, and why.
    pub unknowns: Vec<String>,
}

/// An estimate from measured medians, never a measurement: what N changes in one repository would spend
/// on verification as the records show it done, and as it could be done without weakening it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub repo: String,
    pub changes: u32,
    /// Changes of the window the medians come from.
    pub sample: u32,
    /// Medians per change: seconds of task gates that ran, full gates, and seconds of one full gate.
    pub task_seconds: f64,
    pub full_gates: f64,
    pub full_seconds: f64,
    /// N changes as recorded: each its task gates and its own full gates.
    pub recorded_seconds: f64,
    /// Task gates as recorded, one full gate on the integrated candidate of all N, and no full gate run
    /// again on code it already passed.
    pub candidate_seconds: f64,
    /// The same, when the integrated candidate fails once and the culprit is found by halving.
    pub candidate_with_failure_seconds: f64,
    /// What has to hold for the candidate to be as safe as the recorded policy.
    pub conditions: Vec<String>,
}

/// `forjen lab velocity --json`: delivery measured from a repository's history and the lab's records.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct VelocityReport {
    pub schema: u32,
    pub forjen: String,
    pub repo: String,
    /// The branch read (its first-parent history).
    pub branch: String,
    pub since: f64,
    pub until: f64,
    pub measures: Vec<Measure>,
}

/// One measure: a value with its basis, or absent with the reason. Never zero for "unknown".
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    /// `lead-time`, `deployment-frequency`, `change-failure-rate`, `recovery-time`, `throughput`,
    /// `verification-seconds-per-change`, `tokens-per-change`.
    pub name: String,
    /// The unit of `value` and of the quantiles.
    pub unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p50: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p90: Option<f64>,
    /// How many observations it rests on.
    pub count: u32,
    /// What it is read from, or why it is absent.
    pub basis: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SourceCount {
    pub source: String,
    pub records: u32,
    /// Records of this source that another source already counted (the same execution seen twice).
    #[serde(default)]
    pub duplicates: u32,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Verification {
    pub repo: String,
    pub slot: String,
    /// `task`, `full`, or the engine's `label` for a supervised run.
    pub tier: String,
    /// `rein-ship`, `rein-local`, `engine`, `ci`.
    pub source: String,
    /// Executions that ran, those served from the planner's cache, and the failures among those that ran.
    pub executions: u32,
    pub cached: u32,
    pub failed: u32,
    pub seconds: f64,
    pub p50: f64,
    pub p95: f64,
    /// Why they ran, each reason with its executions and seconds.
    pub reasons: Vec<Reason>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Reason {
    /// `task-gate`, `task-retry-after-red`, `task-again-after-green`, `full-gate`, `full-retry-after-red`,
    /// `full-again-after-green`, `local`, `supervised`, `ci`.
    pub reason: String,
    pub executions: u32,
    pub seconds: f64,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    /// `same-code` (measured: the records name the same commit or evidence key), `no-task-between`
    /// (a full gate passed again with no task gate in between: likely the same code, not proven).
    pub basis: String,
    pub repo: String,
    #[serde(default)]
    pub change: String,
    pub slot: String,
    /// Executions that repeated a pass, and their seconds.
    pub executions: u32,
    pub seconds: f64,
    /// What would make the repetition provable or avoidable.
    pub next_step: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChangeTrace {
    pub change: String,
    #[serde(default)]
    pub run: String,
    pub root: String,
    pub phase: String,
    #[serde(default)]
    pub audit: String,
    pub repos: Vec<String>,
    pub tasks: Vec<TaskTrace>,
    /// Gates of the change, the seconds its slots ran, and of those the tests.
    pub gates: u32,
    pub gate_seconds: f64,
    pub test_seconds: f64,
    /// From its first known moment to its last.
    pub span_seconds: f64,
    /// Sessions of agents in its working trees (joined by the tree's digest), their hours and tokens.
    pub sessions: u32,
    pub session_seconds: f64,
    pub tokens: u64,
    /// Runs the engine supervised or CI reported for its commits or trees.
    pub runs: u32,
    /// Each link of the chain, `known` or `unknown` with the reason.
    pub links: Vec<Link>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TaskTrace {
    pub id: String,
    pub repo: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default)]
    pub model: String,
    pub status: String,
    pub attempts: u32,
    pub gates: u32,
    pub red_gates: u32,
    pub gate_seconds: f64,
}

/// One step of organization → repository → plan → task → agent → worktree → commit → integration → CI →
/// release → production.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub step: String,
    /// `known` or `unknown`.
    pub state: String,
    /// The identifier that joins it (a run id, a commit) or why it cannot be joined.
    pub detail: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Concurrency {
    pub max_changes: u32,
    /// Changes under way at once, by repository: the most for each.
    pub by_repo: Vec<RepoConcurrency>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RepoConcurrency {
    pub repo: String,
    pub max_changes: u32,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FlowTotals {
    pub gates: u32,
    /// Executions of the planner's gates. Runs the engine supervised and runs CI reported are counted
    /// apart (`supervised`, `ci`), never added to these: a gate's check that runs under `forjen run` is
    /// seen by both, and no identifier they share tells which run was which gate.
    pub executions: u32,
    pub cached: u32,
    pub failed: u32,
    pub seconds: f64,
    /// Seconds of passes that repeated a pass (both bases).
    pub repeated_seconds: f64,
    pub changes: u32,
    pub supervised: u32,
    pub supervised_seconds: f64,
    pub ci: u32,
    pub ci_seconds: f64,
    /// The slots of the planner's gates, those that name the engine run they ran as (REIN >= 3.2
    /// records it), and of those the ones whose run is in the ledger read: how much of the planner's
    /// work is joined to the engine's by an identifier rather than by time or text.
    #[serde(default)]
    pub slots: u32,
    #[serde(default)]
    pub slots_with_run: u32,
    #[serde(default)]
    pub slots_joined: u32,
}
