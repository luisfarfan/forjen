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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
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
    /// Every tool it runs is one a stack recognizes or a manifest of the repository declares.
    Resolved,
    /// It runs a tool no stack recognizes and no manifest declares: see `unknown` and `hint`.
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
    /// The stack tools it runs, by name: tools a stack of a pack recognizes.
    pub tools: Vec<String>,
    /// The tasks, scripts and executables of the repository it calls (`npm:build`, `script:scripts/ci.sh`,
    /// `bin:<name>` for one a manifest of the repository builds: pyproject `[project.scripts]`,
    /// package.json `bin`).
    pub refs: Vec<String>,
    /// Programs no stack recognizes but a manifest of the repository declares as a dependency or a tool
    /// (package.json, pyproject.toml, mise.toml `[tools]`, `.tool-versions`), by the name it runs as.
    /// Printed in `inventory-tasks`, never here: `inventory-report` objects are read closed since 0.8.0.
    #[serde(skip)]
    pub declared: Vec<String>,
    /// The first words of commands neither a stack nor a manifest accounts for. The shell, its builtins,
    /// the base system's utilities, a version or help probe (`cargo --version`) and a module of the
    /// interpreter's standard library are never unknown.
    pub unknown: Vec<String>,
    pub state: EntryState,
    /// How to resolve what is unknown, when something is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// What the task is, by its commands. Absent when it was not read (inventories of 0.8.0).
    #[serde(skip)]
    pub shape: Option<TaskShape>,
    /// A program it runs is known only when it runs (`"$engine"`, `sh -c "$command"`, `eval`): what it
    /// reaches may be more than is listed.
    #[serde(skip)]
    pub dynamic: bool,
}

/// What a task is, by the commands it runs (the shell and the system's utilities not counted).
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum TaskShape {
    /// Only the shell and the system's utilities.
    Shell,
    /// One call of another task or script, nothing else: another name for it.
    Alias,
    /// One command started through a launcher that runs it (`forjen run -- …`, an execution script given
    /// as a variable, `sh -c '…'`).
    Wrapper,
    /// One command.
    Command,
    /// Several commands or calls, in sequence or piped.
    Pipeline,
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
    /// What it tests, as one canonical text: the directory and the test commands it runs, with what
    /// changes only how a run is shown or watched (`--headed`, `--ui`, `--reporter`, `-v`) left out and
    /// configuration, projects and filters kept. Suites with one identity are variants of one suite
    /// (`test:e2e` and `test:e2e:headed`). Empty when no test command was read (inventories of 0.8.0).
    /// Printed in `inventory-tasks`, never here.
    #[serde(skip)]
    pub identity: String,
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

/// How each task of each repository was read (`harness inventory --tasks --json`): what it is, whether
/// what it runs is known only when it runs, the programs the repository's manifests declare, and the
/// identity of each suite. Printed apart from `inventory-report`, whose objects a 0.8.0 reader reads
/// closed; joined to it by the repository's `path` and the task's `runner` and `name`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InventoryTasks {
    pub schema: u32,
    pub forjen: String,
    pub root: String,
    pub repos: Vec<TasksOfRepo>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TasksOfRepo {
    /// As in `inventory-report`.
    pub path: String,
    pub tasks: Vec<TaskReading>,
    pub suites: Vec<SuiteReading>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TaskReading {
    pub runner: String,
    pub name: String,
    pub file: String,
    /// What the task is, by its commands; absent when it was not read.
    #[serde(default)]
    pub shape: Option<TaskShape>,
    /// A program it runs is known only when it runs (`"$engine"`, `sh -c "$command"`, `eval`): what it
    /// reaches may be more than is listed.
    #[serde(default)]
    pub dynamic: bool,
    /// Programs no stack recognizes but a manifest of the repository declares (package.json,
    /// pyproject.toml, requirements, mise.toml `[tools]`, `.tool-versions`), by the name they run as.
    #[serde(default)]
    pub declared: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SuiteReading {
    pub name: String,
    pub cwd: String,
    /// Its directory and test commands without the words that only change how a run is shown or watched
    /// (`--headed`, `--ui`, `--reporter`, `-v`); configuration, projects, filters and environment kept.
    /// Suites with one identity are variants of one suite. Empty when no test command was read.
    pub identity: String,
}

#[cfg(test)]
mod tests {
    /// A document reads back as it is printed: `truncated` is left out when false.
    #[test]
    fn an_inventory_that_was_not_truncated_reads_back() {
        let inventory = super::RepoInventory { schema: crate::SCHEMA, id: "git:x".into(), ..Default::default() };
        let text = serde_json::to_string(&inventory).unwrap();
        assert!(!text.contains("truncated"), "{text}");
        let back: super::RepoInventory = serde_json::from_str(&text).expect("it reads back");
        assert_eq!(back, inventory);
    }
}
