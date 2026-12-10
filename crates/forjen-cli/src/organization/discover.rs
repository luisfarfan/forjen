//! `forjen harness discover ROOT`: the repositories of a workspace, what each is, what its agents were
//! given and what clashes. It reads and never runs: no script, hook, build or network; no symbolic link
//! is followed; everything is sorted, so one tree gives one document.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use forjen_contract::harness::{Conflict, DiscoveredRepo, DiscoveryState, HarnessDiscovery, HarnessManifest};
use forjen_contract::lock::ManagedKind;
use forjen_contract::pack::StackDef;
use forjen_static::packs::Pack;

use super::classify;
use super::identity::{self, Checkout, Identity};
use crate::context::{LOCK_FILE, VERSION};

/// How deep under ROOT a repository may be, and how many directories are read.
const MAX_DEPTH: usize = 6;
const MAX_DIRS: usize = 50_000;
/// How deep under a repository a project of a monorepo may be (as in `forjen check`).
const STACK_DEPTH: usize = 3;
/// Directories that hold dependencies or build output, never a project of their own.
const NOT_PROJECTS: &[&str] = &["node_modules", "target", "vendor", ".git", "dist", "build", "__pycache__", ".venv"];

/// A directory with a `.git`, found under the root.
struct Found {
    dir: PathBuf,
    rel: String,
    checkout: Checkout,
}

pub fn run(root: &Path, shown: &str) -> Result<HarnessDiscovery, String> {
    let meta = fs::metadata(root).map_err(|e| format!("{}: {e}", root.display()))?;
    if !meta.is_dir() {
        return Err(format!("{}: not a directory", root.display()));
    }
    let stacks = stacks()?;
    let manifest = manifest(root)?;
    let mut found = Vec::new();
    let mut budget = MAX_DIRS;
    find(root, ".", 0, &mut budget, &mut found);
    found.sort_by(|a, b| a.rel.cmp(&b.rel));

    // Checkouts that share a git directory are one repository, whether or not its main checkout is under
    // the root: the main checkout speaks for it, else the first worktree by path.
    let mut by_common: BTreeMap<PathBuf, Vec<&Found>> = BTreeMap::new();
    for item in &found {
        by_common.entry(item.checkout.common().to_path_buf()).or_default().push(item);
    }
    let mut out: Vec<DiscoveredRepo> = by_common
        .into_values()
        .map(|mut group| {
            let at = group.iter().position(|f| matches!(f.checkout, Checkout::Main(_))).unwrap_or(0);
            let main = group.remove(at);
            repo(main, &stacks, group.iter().map(|f| f.rel.clone()).collect())
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    let conflicts = conflicts(&out, manifest.as_ref());
    Ok(HarnessDiscovery { schema: forjen_contract::SCHEMA, forjen: VERSION.into(), root: shown.into(), repos: out, conflicts })
}

/// The stacks of the core pack and of the packs of this machine: what technologies are named by.
pub(super) fn stacks() -> Result<Vec<StackDef>, String> {
    let mut stacks = forjen_static::packs::core().stacks()?;
    for name in crate::pack::list_names() {
        let files = crate::pack::local_pack(&name)?;
        stacks.extend(Pack { name: name.clone(), origin: "local".into(), files }.stacks()?);
    }
    Ok(stacks)
}

/// The root's `harness.toml`, when it has one: its resolutions decide conflicts.
fn manifest(root: &Path) -> Result<Option<HarnessManifest>, String> {
    match forjen_static::safe::read_text(root, "harness.toml", forjen_static::safe::MAX_FILE_BYTES) {
        Some(text) => HarnessManifest::from_toml(&text).map(Some).map_err(|e| format!("harness.toml: {e}")),
        None => Ok(None),
    }
}

/// Repositories under `dir`: a directory with `.git` is one and is not entered, except the root itself,
/// which is reported and then searched for repositories nested in it. Links are not followed.
fn find(dir: &Path, rel: &str, depth: usize, budget: &mut usize, out: &mut Vec<Found>) {
    if let Some(checkout) = identity::checkout(dir) {
        out.push(Found { dir: dir.to_path_buf(), rel: rel.into(), checkout });
        if depth > 0 {
            return;
        }
    }
    if depth >= MAX_DEPTH || *budget == 0 {
        return;
    }
    *budget -= 1;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| Some((e.file_name().to_str()?.to_string(), e.path())))
        .filter(|(name, _)| !NOT_PROJECTS.contains(&name.as_str()))
        .collect();
    names.sort();
    for (name, path) in names {
        let child = if rel == "." { name } else { format!("{rel}/{name}") };
        find(&path, &child, depth + 1, budget, out);
    }
}

fn repo(item: &Found, stacks: &[StackDef], mut worktrees: Vec<String>) -> DiscoveredRepo {
    let (identity, state, problems) = match identity::of(&item.dir) {
        Identity::Known(id) => (Some(id), DiscoveryState::Found, Vec::new()),
        Identity::Unable(why) => (None, DiscoveryState::Unable, vec![why]),
    };
    worktrees.sort();
    DiscoveredRepo {
        path: item.rel.clone(),
        identity,
        state,
        worktrees,
        technologies: technologies(&item.dir, stacks),
        files: classify::agent_files(&item.dir, &owned(&item.dir)),
        problems,
        checkouts: Vec::new(),
    }
}

/// The files FORJEN's lock says it wrote whole here, with the hash it wrote.
fn owned(dir: &Path) -> BTreeMap<String, String> {
    let Some(text) = forjen_static::safe::read_text(dir, LOCK_FILE, forjen_static::safe::MAX_FILE_BYTES) else {
        return BTreeMap::new();
    };
    let Ok(lock) = forjen_contract::lock::Lock::from_json(&text) else {
        return BTreeMap::new();
    };
    lock.files.into_iter().filter(|f| f.kind == ManagedKind::File).map(|f| (f.path, f.sha256)).collect()
}

/// The names of the stacks whose marker files are in the repository, to a bounded depth.
fn technologies(dir: &Path, stacks: &[StackDef]) -> Vec<String> {
    let mut names = BTreeSet::new();
    let mut pending = vec![(dir.to_path_buf(), 0usize)];
    while let Some((current, depth)) = pending.pop() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let (Some(name), Ok(kind)) = (entry.file_name().to_str().map(str::to_string), entry.file_type()) else {
                continue;
            };
            if kind.is_file() {
                names.extend(stacks.iter().filter(|s| s.markers.contains(&name)).map(|s| s.name.clone()));
            } else if kind.is_dir() && depth < STACK_DEPTH && !NOT_PROJECTS.contains(&name.as_str()) && !name.starts_with('.') {
                pending.push((entry.path(), depth + 1));
            }
        }
    }
    names.into_iter().collect()
}

/// Two repositories with one identity are one project twice.
fn conflicts(repos: &[DiscoveredRepo], manifest: Option<&HarnessManifest>) -> Vec<Conflict> {
    let mut by_identity: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for repo in repos {
        if let Some(id) = &repo.identity {
            by_identity.entry(id).or_default().push(repo.path.clone());
        }
    }
    let decided = |id: &str| manifest.is_some_and(|m| m.resolutions.iter().any(|r| r.conflict == id));
    by_identity
        .into_iter()
        .filter(|(_, between)| between.len() > 1)
        .map(|(id, mut between)| {
            between.sort();
            let id = format!("identity:{id}");
            Conflict { resolved: decided(&id), id, between }
        })
        .collect()
}

/// What to do about two places with one identity: they share their first commit, so they are clones,
/// worktrees of nothing in common, forks or copies of one project.
pub fn identity_hint(id: &str) -> String {
    format!(
        "these share one history (clones, forks or copies of one project); keep one: forjen harness resolve {id} take=<path of the one to keep> \
         (the others are left out), or skip to leave all of them out"
    )
}

/// The document as it is printed: the same bytes for the same tree.
pub fn to_json(discovery: &HarnessDiscovery) -> String {
    let mut text = serde_json::to_string_pretty(discovery).expect("a discovery always serializes");
    text.push('\n');
    text
}

pub fn to_text(discovery: &HarnessDiscovery) -> String {
    let mut out = format!("{} repositories under {}\n", discovery.repos.len(), discovery.root);
    for repo in &discovery.repos {
        let id = repo.identity.as_deref().unwrap_or("unable");
        out.push_str(&format!("\n{}  {id}\n", repo.path));
        if !repo.technologies.is_empty() {
            out.push_str(&format!("  technologies: {}\n", repo.technologies.join(", ")));
        }
        if repo.checkouts.is_empty() {
            for tree in &repo.worktrees {
                out.push_str(&format!("  worktree: {tree}\n"));
            }
        }
        out.push_str(&checkouts_text(&repo.checkouts));
        for file in &repo.files {
            let at = file.line.map(|l| format!(":{l}")).unwrap_or_default();
            out.push_str(&format!("  {}{at}  {}\n", class_name(file.class), file.path));
        }
        for problem in &repo.problems {
            out.push_str(&format!("  problem: {problem}\n"));
        }
    }
    for conflict in &discovery.conflicts {
        let state = if conflict.resolved { "resolved" } else { "unresolved" };
        out.push_str(&format!("\nconflict {} ({state}): {}\n", conflict.id, conflict.between.join(", ")));
        if !conflict.resolved && conflict.id.starts_with("identity:") {
            out.push_str(&format!("  {}\n", identity_hint(&conflict.id)));
        }
    }
    out
}

/// One line per checkout, after a count of those that hold work, drift or were not seen running.
fn checkouts_text(checkouts: &[forjen_contract::harness::CheckoutState]) -> String {
    use forjen_contract::harness::HarnessDrift;
    if checkouts.len() < 2 {
        return String::new();
    }
    let count = |f: &dyn Fn(&&forjen_contract::harness::CheckoutState) -> bool| checkouts.iter().filter(f).count();
    let mut out = format!(
        "  checkouts: {} ({} with uncommitted work, {} whose harness differs from the main checkout's, {} missing, {} with no run here in 30 days)\n",
        checkouts.len(),
        count(&|c| c.changes.is_some_and(|n| n > 0)),
        count(&|c| c.harness == HarnessDrift::Differs),
        count(&|c| c.missing),
        count(&|c| c.runs == 0),
    );
    for c in checkouts {
        let mut notes = Vec::new();
        notes.push(if c.branch.is_empty() { format!("detached at {}", &c.head[..12.min(c.head.len())]) } else { c.branch.clone() });
        if c.main {
            notes.push("main".into());
        }
        match c.changes {
            Some(n) if n > 0 => notes.push(format!("{n} uncommitted")),
            None if !c.missing => notes.push("not readable".into()),
            _ => {}
        }
        if c.missing {
            notes.push("missing: git still lists it".into());
        }
        if c.harness == HarnessDrift::Differs {
            notes.push("harness differs".into());
        }
        if !c.rein_change.is_empty() {
            notes.push(format!("rein {}", c.rein_change));
        }
        notes.push(if c.runs == 0 { "no run seen".into() } else { format!("{} run(s)", c.runs) });
        out.push_str(&format!("    {}  {}\n", c.path, notes.join(", ")));
    }
    out
}

/// 0 when every repository was read and nothing clashes; 1 for an unresolved conflict; 126 when one
/// could not be judged.
pub fn exit_code(discovery: &HarnessDiscovery) -> i32 {
    use forjen_contract::exit;
    if discovery.repos.iter().any(|r| r.state == DiscoveryState::Unable) {
        exit::UNABLE
    } else if discovery.conflicts.iter().any(|c| !c.resolved) {
        exit::FAIL
    } else {
        exit::PASS
    }
}

fn class_name(class: forjen_contract::harness::KnowledgeClass) -> String {
    serde_json::to_value(class).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}
