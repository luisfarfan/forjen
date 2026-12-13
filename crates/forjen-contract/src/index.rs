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
}

/// What a program can ask of this FORJEN beyond reading its documents (`forjen schema --features`, from
/// 0.4.1). A FORJEN without the command offers none of them. Kept apart from `schema-index`, whose 0.4.0
/// shape is closed.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FeatureList {
    pub schema: u32,
    /// The version of FORJEN that printed it.
    pub forjen: String,
    /// Names from `FEATURES`.
    pub features: Vec<String>,
}

/// What a program can ask of this version beyond reading its documents:
/// - `runs-list-cursor`: `runs list --cursor NEXT`, and `next` in `run-list`;
/// - `runs-logs-after`: `runs logs --json --after SEQ`, and `seq` in each `run-log-record`
///   (`--tail` with `--json` prints records too);
/// - `snapshot-remotes`: `remotes` in `engine-snapshot`;
/// - `lab-propose-expect`: `lab propose NUMBER --expect OPPORTUNITY` drafts only the opportunity shown,
///   and `--pack` must name the pack of the last list;
/// - `organizational-harness`: the `harness`, `harness-discovery` and `harness-report` documents, `id`,
///   `product`, `team` and `adopt` in a fleet entry, and `org` in a profile's `[harness]`;
/// - `pipeline-map`: `pipeline discover --json` and the `pipeline-map` document;
/// - `engineering-flow`: `lab ingest --source rein`, `lab flow --json` and `lab velocity --json`, and the
///   `lab-gate`, `lab-change`, `flow-report` and `velocity-report` documents;
/// - `lab-export-repo`: `lab export --repo NAME` (repeatable) exports only the sessions of those repositories;
/// - `self-lifecycle`: `self check|update|rollback`, and the `self-check` document;
/// - `harness-tools`: `[tools.<name>]` in a profile, `tools check`, and the `tools-report` document;
/// - `repo-inventory`: `harness inventory --json` and the `inventory-report` document, and the
///   `repo-inventory` documents `harness update` records in the organization's namespace;
/// - `inventory-tasks`: `harness inventory --tasks --json` and the `inventory-tasks` document;
/// - `harness-checkouts`: `harness checkouts [ROOT] --json` and the `checkout-report` document;
/// - `live-flow`: `lab live [DIR]... --json [--follow]` and the `live-flow` document, `lab observe` and the
///   `delivery-observation` document, and `[flow]` in `harness.toml`.
pub const FEATURES: &[&str] = &[
    "runs-list-cursor",
    "runs-logs-after",
    "snapshot-remotes",
    "lab-propose-expect",
    "organizational-harness",
    "lab-export-repo",
    "pipeline-map",
    "engineering-flow",
    "self-lifecycle",
    "harness-tools",
    "repo-inventory",
    "inventory-tasks",
    "harness-checkouts",
    "live-flow",
];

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
    ("harness discover --json", "harness-discovery"),
    ("harness plan --json", "harness-report"),
    ("harness validate --json", "harness-report"),
    ("harness status --json", "harness-report"),
    ("harness inventory --json", "inventory-report"),
    ("harness inventory --tasks", "inventory-tasks"),
    ("harness checkouts --json", "checkout-report"),
    ("pipeline discover --json", "pipeline-map"),
    ("lab flow --json", "flow-report"),
    ("lab velocity --json", "velocity-report"),
    ("lab live --json", "live-flow"),
    ("pack list --json", "pack-catalog"),
    ("pack history --json", "pack-history"),
    ("doctor --json", "doctor-report"),
    ("lab analyze --json", "lab-report"),
    ("lab opportunities --json", "lab-opportunities"),
    ("lab proposals --json", "lab-proposal-list"),
    ("lab perf --json", "perf-report"),
    ("lab experiment --json", "perf-experiment-result"),
    ("lab experiments --json", "perf-experiment-list"),
    ("lab bottlenecks --json", "bottleneck-report"),
    ("schema --json", "schema-index"),
    ("schema --features", "feature-list"),
    ("self check --json", "self-check"),
    ("tools check --json", "tools-report"),
];

/// Outputs for inspection and operation by a person, not for programs: their shape may change in any
/// release. A program asks the engine through `engine snapshot` and `engine operate`.
pub const UNSTABLE_OUTPUTS: &[&str] = &["measure --json", "engine reconcile --json", "engine maintain --json"];
