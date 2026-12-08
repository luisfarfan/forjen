//! What `forjen mutate` reports: for each critical function, how many broken versions of it the tests
//! caught and which ones they let through.

use serde::{Deserialize, Serialize};

use crate::report::{ProfileUsed, Tool, Verdict};

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct MutationReport {
    pub schema: u32,
    pub tool: Tool,
    /// Commit, or `worktree` when uncommitted changes were judged.
    pub head: String,
    /// The commit changed functions are found against. Empty without `--base`: every declared function runs.
    pub base: String,
    /// The profile that declared the functions, the scores and the tests. Absent when none was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileUsed>,
    pub targets: Vec<TargetReport>,
    /// Declared functions the base had and the head no longer has at their path.
    pub missing: Vec<MissingFunction>,
    /// Killed over mutants of all targets, to three decimals. Absent when there was no mutant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    pub verdict: Verdict,
    pub exit_code: i32,
    pub seconds: f64,
    /// Why nothing could be judged (not approved, the tests fail without a mutant, a tool is missing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One function judged: a declared one, or a helper in the same file that it calls.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct TargetReport {
    pub path: String,
    pub entity: String,
    pub invariant: String,
    /// For a helper: the declared function that reaches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// Mutants that were run and judged.
    pub mutants: u32,
    pub killed: u32,
    /// Mutants left out because the changed file no longer parses.
    pub skipped: u32,
    /// Killed over mutants, to three decimals. Absent when there was no mutant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    pub survived: Vec<Survivor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A mutant the tests did not notice.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Survivor {
    pub line: u32,
    pub operator: String,
    pub description: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct MissingFunction {
    pub path: String,
    pub entity: String,
    pub invariant: String,
    pub message: String,
}
