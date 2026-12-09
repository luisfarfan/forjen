//! Evidence about the project's own commands: the difference between "there is a test command", "it runs",
//! "it really tests" and "it passed".

use serde::{Deserialize, Serialize};

/// The state of a check. Ordered from least to most established for the first four.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    /// Seen in a script, a CI file or a pack; never run.
    Detected,
    /// Proposed for the profile with its source; never run.
    Proposed,
    /// The command starts.
    Runnable,
    /// The command was seen doing its job and failing when it must.
    Effective,
    /// An effective command ran and succeeded.
    Passed,
    /// An effective command ran and failed.
    Failed,
    /// The command exited 0 but nothing shows that it checked anything.
    Insufficient,
    /// The environment could not run it (missing tool, timeout, killed).
    Unable,
    /// The project declares no command of this kind.
    Absent,
    /// Not run this time, with the reason (selection, quarantine).
    Skipped,
}

impl CheckStatus {
    /// Only these count as a verification that happened and succeeded.
    pub fn is_green(self) -> bool {
        matches!(self, CheckStatus::Passed)
    }
}

/// Proof that a command is effective, valid while `key` (command, lockfiles, tool versions, canary) holds.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Effectiveness {
    pub check: String,
    /// Hash of everything the proof depends on. A different key means the proof is stale.
    pub key: String,
    /// The count the signature captured in the normal run (tests run, files checked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_count: Option<u64>,
    /// The canary made the command fail and its output named the sentinel.
    pub canary_failed_as_expected: bool,
    pub established_at: String,
    pub tool_version: String,
}

/// One run of one check.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct CheckResult {
    pub id: String,
    pub kind: crate::profile::CheckKind,
    pub status: CheckStatus,
    pub required: bool,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// The passing evidence came from the cache (same content, command, tools and environment).
    #[serde(default)]
    pub reused: bool,
    /// Content key of this run's evidence.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// What a person or an agent needs to know: why it was skipped, what is missing, the tail of the output.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output_tail: String,
    /// The run of the machine's ledger that produced this result (`forjen runs show`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub run: String,
}

/// How much of the project a verification covered.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Every declared check ran (or reused valid evidence) over the whole tree.
    Full,
    /// Only the checks the change touches. Never a certification.
    Selected,
}

/// Whether the commands a profile declares are approved on this machine: `forjen trust --json`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Approval {
    pub schema: u32,
    /// Identifies exactly the commands shown. It changes when any of them does.
    pub fingerprint: String,
    pub approved: bool,
    /// How the approval in force was given: `terminal`, `yes` or `pinned`. Empty when there is none or
    /// when it predates this record.
    pub how: String,
    pub approved_at: String,
    pub commands: Vec<String>,
    /// The profile whose commands these are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<crate::report::ProfileUsed>,
}

/// A record that a full verification passed for an exact tree.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Certification {
    pub schema: u32,
    /// Git tree hash of what was verified: the same content certifies wherever it is committed.
    pub tree: String,
    pub commit: String,
    pub base: String,
    pub checks: Vec<CheckResult>,
    pub forjen: String,
    pub certified_at: String,
}

/// `forjen doctor --json`: what this machine and this repository are missing, one check at a time.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct DoctorReport {
    pub schema: u32,
    pub forjen: String,
    pub os: String,
    pub arch: String,
    pub checks: Vec<DoctorCheck>,
    /// How many checks are not ok: the exit code is 1 when any.
    pub problems: u32,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct DoctorCheck {
    pub ok: bool,
    /// What was found, for a person; with the command that fixes it when there is one.
    pub text: String,
}
