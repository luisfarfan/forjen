//! What FORJEN publishes about its own contracts (`forjen schema --json`): the documents it reads and
//! writes, each with its version and the digest of its JSON Schema, and which command prints which. A
//! program built against these (a desktop application, a pipeline) checks the index before it trusts a
//! document.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SchemaIndex {
    pub schema: u32,
    /// The version of FORJEN that printed it.
    pub forjen: String,
    pub documents: Vec<Document>,
    pub commands: Vec<CommandOutput>,
    /// Options a program may use beyond the documents' shapes, by name (`FEATURES`). Absent from FORJEN
    /// before 0.4.1: a program then uses none of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

/// What a program can ask of this version beyond reading its documents:
/// - `runs-list-cursor`: `runs list --cursor NEXT`, and `next` in `run-list`;
/// - `runs-logs-after`: `runs logs --json --after SEQ`, and `seq` in each `run-log-record`
///   (`--tail` with `--json` prints records too);
/// - `snapshot-remotes`: `remotes` in `engine-snapshot`.
pub const FEATURES: &[&str] = &["runs-list-cursor", "runs-logs-after", "snapshot-remotes"];

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub name: String,
    /// The `schema` its documents carry.
    pub version: u32,
    /// sha256 of its JSON Schema as `forjen schema NAME` prints it: it changes when the shape does.
    pub sha256: String,
}

/// A command that prints a document, and which.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CommandOutput {
    /// As typed, without `forjen`: `verify --json`, `lab perf --json`.
    pub command: String,
    pub document: String,
}

/// Which command prints which document. Every command with a `--json` (or a `--report`) is here or among
/// `UNSTABLE_OUTPUTS`; a test walks the commands to keep it so.
pub const COMMAND_OUTPUTS: &[(&str, &str)] = &[
    ("verify --json", "verify-report"),
    ("check --json", "check-report"),
    ("backtest --json", "backtest-report"),
    ("mutate --json", "mutation-report"),
    ("certified --json", "certification"),
    ("trust --json", "approval"),
    ("run --report", "run-report"),
    ("runs list --json", "run-list"),
    ("runs show --json", "run-detail"),
    ("runs explain --json", "run-explanation"),
    ("runs logs --json", "run-log-record"),
    ("resource list --json", "resource-list"),
    ("engine snapshot", "engine-snapshot"),
    ("engine operate --json", "engine-operation"),
    ("engine reservations", "engine-reservations"),
    ("pack lint --json", "pack-lint"),
    ("fleet status --json", "fleet-report"),
    ("pack list --json", "pack-catalog"),
    ("pack history --json", "pack-history"),
    ("doctor --json", "doctor-report"),
    ("lab analyze --json", "lab-report"),
    ("lab opportunities --json", "lab-opportunities"),
    ("lab proposals --json", "lab-proposal-list"),
    ("lab perf --json", "perf-report"),
    ("lab experiment --json", "perf-experiment-result"),
    ("schema --json", "schema-index"),
];

/// Outputs for inspection and operation by a person, not for programs: their shape may change in any
/// release. A program asks the engine through `engine snapshot` and `engine operate`.
pub const UNSTABLE_OUTPUTS: &[&str] = &["measure --json", "engine reconcile --json", "engine maintain --json"];
