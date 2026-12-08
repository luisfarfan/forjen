//! What the commands report: the diagnosis of `check` and the verdict of `verify`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::evidence::{Certification, CheckResult, Scope};
use crate::finding::Finding;
use crate::profile::CheckDecl;

/// Which profile a command judged with: where it came from and the SHA-256 of the bytes it read, so
/// that whoever asked can check it is the one it meant.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct ProfileUsed {
    /// `repository`: the repository's own `forjen.toml`. `local`: the one local mode keeps beside the
    /// git data. `given`: the file named with `--profile`.
    pub source: String,
    pub sha256: String,
}

/// The static gate replayed over a stretch of history (`forjen backtest`).
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct BacktestReport {
    pub schema: u32,
    pub tool: Tool,
    /// Newest first.
    pub commits: Vec<BacktestCommit>,
    pub pass: u32,
    pub fail: u32,
    pub unable: u32,
    /// Blocking findings over all the commits, by rule.
    pub by_rule: BTreeMap<String, u32>,
}

/// One commit judged against its first parent.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct BacktestCommit {
    pub commit: String,
    pub base: String,
    pub subject: String,
    pub verdict: Verdict,
    /// Findings that would have blocked.
    pub findings: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_rule: BTreeMap<String, u32>,
    /// Why it could not be judged, when it could not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub version: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Pass,
    Fail,
    /// FORJEN could not judge. Never to be read as a pass.
    Unable,
}

impl Verdict {
    pub fn exit_code(self) -> i32 {
        match self {
            Verdict::Pass => crate::exit::PASS,
            Verdict::Fail => crate::exit::FAIL,
            Verdict::Unable => crate::exit::UNABLE,
        }
    }
}

/// A change to the policy, classified mechanically by its direction.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct PolicyDelta {
    /// What changed: `limits.python.source.cyclomatic`, `sources.exclude`, `check.test.required`…
    pub what: String,
    pub direction: PolicyDirection,
    pub detail: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PolicyDirection {
    Tightens,
    Loosens,
    Neutral,
}

/// What `verify` found about quality.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
pub struct Quality {
    pub findings: Vec<Finding>,
    /// Files analyzed per language.
    pub analyzed: BTreeMap<String, u32>,
    pub changed_files: u32,
    /// What this run could not see (unparsable files, languages without structural support).
    #[serde(default)]
    pub limitations: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct VerifyReport {
    pub schema: u32,
    pub tool: Tool,
    pub verdict: Verdict,
    pub exit_code: i32,
    pub scope: Scope,
    /// Commit, or `worktree` when uncommitted changes were judged.
    pub head: String,
    /// Empty tree hash for a repository without history.
    pub base: String,
    pub quality: Quality,
    pub checks: Vec<CheckResult>,
    /// Kinds of verification the project does not have (`test`, `lint`…): the result is partial by nature.
    pub absent: Vec<String>,
    pub policy: Vec<PolicyDelta>,
    /// Why the verdict is what it is, one line each, most important first.
    pub reasons: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certification: Option<Certification>,
}

/// A place worth improving first: complex code that changes often.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Hotspot {
    pub path: String,
    pub entity: String,
    pub line: u32,
    /// Commits that touched the file in the observed window.
    pub changes: u32,
    pub metric: String,
    pub value: f64,
    pub limit: f64,
}

/// How one measure is spread over all the code that has it: where the limits stand against the code.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Spread {
    pub metric: String,
    /// How many functions, classes or files were measured.
    pub count: u32,
    pub p50: u32,
    pub p90: u32,
    pub p99: u32,
    pub max: u32,
}

/// The same logic written twice: where each copy is.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Repeated {
    pub path: String,
    pub line: u32,
    pub other_path: String,
    pub other_line: u32,
    pub lines: u32,
}

/// Something over a limit today (debt). Reported by `check`, never blocking by itself.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Debt {
    pub rule: String,
    pub count: u32,
    /// Worst offenders first.
    pub worst: Vec<Hotspot>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct DetectedStack {
    pub name: String,
    /// The markers that revealed it.
    pub evidence: Vec<String>,
    /// `certified` (structural analysis backed by conformance cases) or `findings-only`.
    pub support: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct HarnessState {
    pub installed: bool,
    pub agents: Vec<String>,
    /// Instruction files the agents already read here (`AGENTS.md`, `CLAUDE.md`…).
    pub instruction_files: Vec<String>,
    /// What is wrong in instruction files (hidden characters, pointers to files that are not there), as
    /// `path:line: what`.
    pub warnings: Vec<String>,
    /// What an agent carries into every session here, by file: the instructions loaded before any
    /// work is asked for. What is read on demand (a rule scoped to paths, the body of a skill, the
    /// instructions of a subdirectory) is not in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_load: Vec<SessionFile>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct SessionFile {
    pub path: String,
    pub bytes: u64,
}

/// The read-only diagnosis of a repository.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct CheckReport {
    pub schema: u32,
    pub tool: Tool,
    pub root: String,
    pub git: bool,
    pub stacks: Vec<DetectedStack>,
    /// Commands found, each with its source; none has been run.
    pub proposals: Vec<CheckDecl>,
    /// Kinds of verification nothing was found for.
    pub absent: Vec<String>,
    pub files: BTreeMap<String, u32>,
    pub code_lines: BTreeMap<String, u32>,
    pub debt: Vec<Debt>,
    pub hotspots: Vec<Hotspot>,
    pub duplication_groups: u32,
    /// The longest groups of repeated logic.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repeated: Vec<Repeated>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spread: Vec<Spread>,
    /// How many groups of files import each other in a circle, and the first of them.
    #[serde(default)]
    pub cycle_count: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cycles: Vec<Vec<String>>,
    /// The commit that was read, when it was not the working tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    pub harness: HarnessState,
    pub limitations: Vec<String>,
}
