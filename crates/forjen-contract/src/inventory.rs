//! What a repository is made of, derived from its own files (`repo-inventory`): its stacks, package
//! managers, workspaces, tasks and the tools each runs, test suites, CI, declared services and policy
//! files, each with the files it was read from and their hashes. The files are the source of truth: an
//! inventory is rebuilt from them, never edited. What `harness inventory` prints over a workspace is an
//! `inventory-report`: each repository's inventory, whether it differs from the last one recorded, and
//! which of its tasks and suites a passed run of this machine's ledger verified.

use serde::{Deserialize, Serialize};

use crate::harness::DiscoveryState;

/// One repository's inventory, as `harness update` records it under the organization's namespace.
/// Sorted and free of time: one tree gives the same bytes and the same digest.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RepoInventory {
    pub schema: u32,
    /// The repository's identity (`git:<root commit>`), empty when it has none.
    pub id: String,
    /// sha256 of this document as compact JSON with `digest` empty: it changes when anything below does.
    pub digest: String,
    /// Every file read, with the sha256 of its bytes: the provenance of every entry below.
    pub sources: Vec<Source>,
    pub stacks: Vec<StackFound>,
    pub package_managers: Vec<PackageManager>,
    pub workspaces: Vec<Workspace>,
    pub tasks: Vec<TaskEntry>,
    pub suites: Vec<Suite>,
    pub ci: Ci,
    pub services: Vec<Service>,
    pub policies: Vec<Source>,
    /// The repository has more files than are read (20 000, five directories down): what is above was
    /// found among the first in name order and may be incomplete.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// Relative to the repository.
    pub path: String,
    pub sha256: String,
}

/// A stack of a pack (core or the organization's) whose markers are in the repository.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StackFound {
    pub name: String,
    /// The marker files that say so.
    pub markers: Vec<String>,
}

/// A package manager, from the lockfile a stack's `[[runner]]` names and that is present.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct PackageManager {
    /// The first word of the runner's launcher (`pnpm`, `uv`); the stack's name when its runner names
    /// no launcher (the toolchain manages the packages: `rust`).
    pub name: String,
    pub stack: String,
    pub lockfile: String,
}

/// The members a monorepo declares, globs kept as written.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    /// `npm` (package.json `workspaces`), `pnpm` (pnpm-workspace.yaml), `cargo`, `uv`.
    pub tool: String,
    pub file: String,
    pub members: Vec<String>,
}

/// What is known about an entry. `verified` is never recorded: it is said by `harness inventory` when
/// this machine's ledger holds a passed run of it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum EntryState {
    /// Read; nothing to resolve (it only calls other tasks, scripts or the shell).
    #[default]
    Discovered,
    /// Every tool it runs is one a stack declares.
    Resolved,
    /// It runs a tool no stack declares: see `unknown` and `hint`.
    Unknown,
}

/// A task a runner of the repository declares (`mise`, `make`, `npm`, `just`), as `pipeline discover`
/// reads it, with what its command reaches.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TaskEntry {
    pub runner: String,
    pub name: String,
    pub file: String,
    /// What it runs, as written.
    pub run: String,
    /// How it is started from the repository's root (`pnpm run test`, `make lint`).
    pub invocation: String,
    /// The stack tools it runs, by name.
    pub tools: Vec<String>,
    /// The tasks and scripts it calls (`npm:build`, `script:scripts/ci.sh`).
    pub refs: Vec<String>,
    /// The first words of commands no stack recognizes.
    pub unknown: Vec<String>,
    pub state: EntryState,
    /// How to resolve what is unknown, when something is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

/// A test suite: a task that runs a tool some stack declares a `test` command for, or a stack's `test`
/// command whose conditions hold here. A repository may have several.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    /// `npm:test:e2e` for a task, `pack:<stack>:<id>` for a stack's command.
    pub name: String,
    /// What starts it from the repository's root.
    pub run: String,
    /// The directory it runs in, relative to the repository; empty for the root.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    /// Its test tools.
    pub tools: Vec<String>,
    pub state: EntryState,
}

/// What the CI of the repository declares, from `pipeline discover`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Ci {
    pub systems: Vec<String>,
    pub pipelines: Vec<Source>,
    pub verifying_jobs: u32,
    pub deploying_jobs: u32,
    /// References that could not be resolved (`pipeline discover` says which and why).
    pub unknown: u32,
}

/// A service the repository declares: a compose file's `services`, or a CI job's.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub image: String,
    pub file: String,
}

/// `harness inventory --json`: the inventory of each repository under a root.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InventoryReport {
    pub schema: u32,
    /// The version of FORJEN that read it.
    pub forjen: String,
    pub root: String,
    pub repos: Vec<InventoryEntry>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InventoryEntry {
    /// Relative to the root.
    pub path: String,
    pub state: DiscoveryState,
    #[serde(default)]
    pub problems: Vec<String>,
    pub record: RecordState,
    /// Tasks (`<runner>:<name>`) and suites (their `name`) a passed run of this machine verified.
    #[serde(default)]
    pub verified: Vec<String>,
    pub inventory: RepoInventory,
}

/// How an inventory compares with the last one recorded for its repository.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RecordState {
    /// None was recorded for this repository.
    New,
    Changed,
    Unchanged,
    /// No organization is active, or the repository has no identity: there is nowhere to record it.
    Unrecorded,
}

/// One line of a repository's `history.jsonl`: a version of its inventory, when it was first recorded.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HistoryLine {
    pub digest: String,
    pub at: String,
    pub forjen: String,
}
