//! `forjen harness inventory [ROOT]`: what each repository under ROOT is made of, derived from its own
//! files (`build`), said against the last version recorded for it (`store`) and joined with the runs this
//! machine saw pass (`verified`). It reads and never runs or writes; `harness update` records.

use std::path::Path;

use forjen_contract::exit;
use forjen_contract::harness::DiscoveryState;
use forjen_contract::inventory::{EntryState, InventoryEntry, InventoryReport, RecordState, RepoInventory, TaskShape};
use forjen_contract::pack::StackDef;

use super::discover;
use super::identity::{self, Identity};
use crate::context::VERSION;

pub mod build;
mod native;
pub mod store;
mod tools;
mod verified;

/// What `harness inventory` takes.
#[derive(clap::Args)]
pub struct Given {
    #[arg(default_value = ".")]
    root: std::path::PathBuf,
    #[arg(long)]
    json: bool,
    /// With `--json`: print how each task was read (`inventory-tasks`: its shape, whether it is dynamic,
    /// the programs the repository's manifests declare, each suite's identity) instead of the inventory.
    #[arg(long, requires = "json")]
    tasks: bool,
    /// List the recorded versions of one repository (its path or its `git:` identity) instead.
    #[arg(long, value_name = "REPO", conflicts_with = "json")]
    history: Option<String>,
}

/// `forjen harness inventory`, run in `dir`.
pub fn command(dir: &Path, given: &Given) -> Result<i32, String> {
    let shown = given.root.display().to_string();
    run(&Args { root: &dir.join(&given.root), shown: &shown, json: given.json, tasks: given.tasks, history: given.history.as_deref() })
}

pub struct Args<'a> {
    pub root: &'a Path,
    pub shown: &'a str,
    pub json: bool,
    /// Print the `inventory-tasks` document (with `json`).
    pub tasks: bool,
    /// A repository (a path relative to the current directory, or its identity) whose versions to list.
    pub history: Option<&'a str>,
}

pub fn run(args: &Args) -> Result<i32, String> {
    if let Some(which) = args.history {
        return history(which);
    }
    let found = discover::run(args.root, args.shown)?;
    let stacks = discover::stacks()?;
    let base = store::base();
    let runs = verified::passed_runs();
    let mut repos = Vec::new();
    for repo in &found.repos {
        let dir = args.root.join(&repo.path);
        let inventory = build::inventory(&dir, repo.identity.as_deref().unwrap_or_default(), &stacks)?;
        repos.push(InventoryEntry {
            path: repo.path.clone(),
            state: repo.state,
            problems: repo.problems.clone(),
            record: store::compare(base.as_deref(), &inventory),
            verified: verified::of(&inventory, &dir, &runs),
            inventory,
        });
    }
    let report = InventoryReport { schema: forjen_contract::SCHEMA, forjen: VERSION.into(), root: args.shown.into(), repos };
    if args.json && args.tasks {
        println!("{}", serde_json::to_string_pretty(&tasks_of(&report)).map_err(|e| e.to_string())?);
    } else if args.json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        print!("{}", to_text(&report));
    }
    let unable = report.repos.iter().any(|r| r.state == DiscoveryState::Unable);
    Ok(if unable { exit::UNABLE } else { exit::PASS })
}

/// How each task and suite of the report was read: the facts `inventory-report` cannot carry.
pub fn tasks_of(report: &InventoryReport) -> forjen_contract::inventory::InventoryTasks {
    use forjen_contract::inventory::{InventoryTasks, SuiteReading, TaskReading, TasksOfRepo};
    let repos = report
        .repos
        .iter()
        .map(|entry| TasksOfRepo {
            path: entry.path.clone(),
            tasks: entry
                .inventory
                .tasks
                .iter()
                .map(|t| TaskReading {
                    runner: t.runner.clone(),
                    name: t.name.clone(),
                    file: t.file.clone(),
                    shape: t.shape,
                    dynamic: t.dynamic,
                    declared: t.declared.clone(),
                })
                .collect(),
            suites: entry
                .inventory
                .suites
                .iter()
                .map(|s| SuiteReading { name: s.name.clone(), cwd: s.cwd.clone(), identity: s.identity.clone() })
                .collect(),
        })
        .collect();
    InventoryTasks { schema: report.schema, forjen: report.forjen.clone(), root: report.root.clone(), repos }
}

/// The recorded versions of one repository, oldest first.
fn history(which: &str) -> Result<i32, String> {
    let base = store::base().ok_or("no organization is active here: inventories are recorded only in an organization's namespace")?;
    let id = if which.starts_with("git:") {
        which.to_string()
    } else {
        match identity::of(Path::new(which)) {
            Identity::Known(id) => id,
            Identity::Unable(why) => return Err(format!("{which}: {why}")),
        }
    };
    let lines = store::history(&base, &id);
    if lines.is_empty() {
        println!("no inventory of {id} is recorded: `forjen harness update` records it");
    }
    for line in lines {
        println!("{}  {}  forjen {}", line.digest, line.at, line.forjen);
    }
    Ok(exit::PASS)
}

fn record_name(state: RecordState) -> &'static str {
    match state {
        RecordState::New => "new",
        RecordState::Changed => "changed",
        RecordState::Unchanged => "unchanged",
        RecordState::Unrecorded => "unrecorded",
    }
}

/// The counts and the digest, and whether the repository was read only in part.
fn totals(inv: &RepoInventory) -> String {
    let partial = if inv.truncated { "  partial: more files than are read; what is above may be incomplete\n" } else { "" };
    let mut shapes = std::collections::BTreeMap::new();
    for task in &inv.tasks {
        *shapes.entry(task.shape.map(shape_name).unwrap_or("not read")).or_insert(0) += 1;
    }
    let dynamic = inv.tasks.iter().filter(|t| t.dynamic).count();
    let mut shapes: Vec<String> = shapes.into_iter().map(|(name, n)| format!("{n} {name}")).collect();
    if dynamic > 0 {
        shapes.push(format!("{dynamic} run a program known only when they run"));
    }
    format!(
        "  tasks: {} ({}), sources: {}, digest {}\n{partial}",
        inv.tasks.len(),
        shapes.join(", "),
        inv.sources.len(),
        &inv.digest[..16.min(inv.digest.len())]
    )
}

fn shape_name(shape: TaskShape) -> &'static str {
    match shape {
        TaskShape::Shell => "shell",
        TaskShape::Alias => "alias",
        TaskShape::Wrapper => "wrapper",
        TaskShape::Command => "command",
        TaskShape::Pipeline => "pipeline",
    }
}

/// The suites, one line per identity: variants (`test:e2e:headed`) after the first name.
fn suites(repo: &InventoryEntry) -> Vec<String> {
    let mut by_identity: Vec<(&str, Vec<&forjen_contract::inventory::Suite>)> = Vec::new();
    for suite in &repo.inventory.suites {
        let key = if suite.identity.is_empty() { suite.name.as_str() } else { suite.identity.as_str() };
        match by_identity.iter_mut().find(|(k, _)| *k == key) {
            Some((_, group)) => group.push(suite),
            None => by_identity.push((key, vec![suite])),
        }
    }
    by_identity
        .into_iter()
        .map(|(_, group)| {
            let first = group[0];
            let passed = group.iter().any(|s| repo.verified.iter().any(|v| v == &s.name));
            let state = if passed { "passed here on this commit" } else { entry_state(first.state) };
            let variants = if group.len() > 1 {
                format!(" (also {})", group[1..].iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", "))
            } else {
                String::new()
            };
            format!("{} [{}] {state}{variants}", first.name, first.tools.join(" "))
        })
        .collect()
}

fn to_text(report: &InventoryReport) -> String {
    let mut out = format!("{} repositories under {}\n", report.repos.len(), report.root);
    for repo in &report.repos {
        let inv = &repo.inventory;
        let id = if inv.id.is_empty() { "unable" } else { &inv.id };
        out.push_str(&format!("\n{}  {id}  {}\n", repo.path, record_name(repo.record)));
        let mut line = |label: &str, items: Vec<String>| {
            if !items.is_empty() {
                out.push_str(&format!("  {label}: {}\n", items.join(", ")));
            }
        };
        line("stacks", inv.stacks.iter().map(|s| s.name.clone()).collect());
        line("package managers", inv.package_managers.iter().map(|p| format!("{} ({})", p.name, p.lockfile)).collect());
        line("workspaces", inv.workspaces.iter().map(|w| format!("{}: {}", w.file, w.members.join(" "))).collect());
        line("suites", suites(repo));
        let declared: std::collections::BTreeSet<&str> = inv.tasks.iter().flat_map(|t| t.declared.iter().map(String::as_str)).collect();
        line("declared by the repository's manifests", declared.into_iter().map(str::to_string).collect());
        let unknown = inv.tasks.iter().filter(|t| t.state == EntryState::Unknown);
        line("unknown", unknown.clone().map(|t| format!("{} in {}:{}", t.unknown.join(" "), t.runner, t.name)).collect());
        line("ci", inv.ci.pipelines.iter().map(|p| p.path.clone()).collect());
        line(
            "services",
            inv.services.iter().map(|s| if s.image.is_empty() { s.name.clone() } else { format!("{} ({})", s.name, s.image) }).collect(),
        );
        line("policies", inv.policies.iter().map(|p| p.path.clone()).collect());
        out.push_str(&totals(inv));
        if let Some(task) = unknown.clone().next() {
            out.push_str(&format!("  hint: {}\n", task.hint));
        }
        for problem in &repo.problems {
            out.push_str(&format!("  problem: {problem}\n"));
        }
    }
    out
}

fn entry_state(state: EntryState) -> &'static str {
    match state {
        EntryState::Discovered => "discovered",
        EntryState::Resolved => "resolved",
        EntryState::Unknown => "unknown",
    }
}

/// An inventory `harness update` would record, and how it compares with the last one.
pub struct Pending {
    pub path: String,
    pub state: RecordState,
    pub inventory: RepoInventory,
}

/// The inventories of these repositories (`(shown path, directory)`) that are not recorded yet. A
/// repository without an identity has nowhere to be recorded; one that cannot be read is an error.
pub fn pending(repos: &[(String, &Path)]) -> Result<Vec<Pending>, String> {
    let Some(base) = store::base() else {
        return Ok(Vec::new());
    };
    let stacks: Vec<StackDef> = discover::stacks()?;
    let mut out = Vec::new();
    for (path, dir) in repos {
        let Identity::Known(id) = identity::of(dir) else {
            continue;
        };
        let inventory = build::inventory(dir, &id, &stacks).map_err(|e| format!("{path}: {e}"))?;
        let state = store::compare(Some(&base), &inventory);
        if state != RecordState::Unchanged {
            out.push(Pending { path: path.clone(), state, inventory });
        }
    }
    Ok(out)
}

/// Records what `pending` found, under the store's own turn: every checkout of the harness root shares
/// the organization's store, so the harness root's turn alone does not keep two records apart.
pub fn record(pending: &[Pending]) -> Result<(), String> {
    let base = store::base().ok_or("no organization is active: there is nowhere to record an inventory")?;
    std::fs::create_dir_all(&base).map_err(|e| format!("{}: {e}", base.display()))?;
    let _turn = crate::harness::exclusive(&base.join(".lock"), "recording the inventories of this organization")?;
    for item in pending {
        store::record(&base, &item.inventory).map_err(|e| format!("{}: {e}", item.path))?;
        println!("  inventory  recorded   {}", item.path);
    }
    Ok(())
}

pub fn show_pending(pending: &[Pending]) {
    for item in pending {
        println!("  inventory  record     {} ({})", item.path, record_name(item.state));
    }
}

#[cfg(test)]
mod tests;
