//! `forjen harness plan`, `validate` and `status`: where the fleet of an organization stands, whether the
//! harness agrees with itself, and both in a line. They read the harness root and the repositories and
//! write nothing.
//!
//! `plan` states each repository with the computation `fleet status` uses, so both print the same
//! changes for one repository. A repository that is not at its fleet path is looked for by its `id`
//! under the workspace roots (the directories the fleet's repositories live in, and each `--root`).

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use forjen_contract::exit;
use forjen_contract::fleet::{Fleet, FleetRepo, FleetState};
use forjen_contract::harness::{Conflict, HarnessManifest, HarnessRepo, HarnessReport, HarnessState};
use forjen_contract::pack::{PackManifest, Receiver};

use super::identity::{self, Identity};
use super::import::relative;
use super::scaffold::MANIFEST;
use super::{discover, policy};
use crate::context::{Ctx, VERSION};
use crate::pack::items::{self, AgentFile};

const FLEET: &str = "fleet.toml";

pub struct Args<'a> {
    /// The harness root.
    pub dir: &'a Path,
    /// Where else to look for a repository that moved, besides the directories of the fleet.
    pub roots: &'a [PathBuf],
    pub json: bool,
}

pub(super) struct Loaded {
    pub(super) manifest: HarnessManifest,
    pub(super) fleet: Fleet,
    /// The harness root, absolute: the fleet's paths are relative to it.
    pub(super) base: PathBuf,
}

/// harness.toml and fleet.toml. A harness.toml that cannot be read is the one thing that cannot be judged.
pub(super) fn load(dir: &Path) -> Result<Loaded, String> {
    let base = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let text = forjen_static::safe::read_text(&base, MANIFEST, forjen_static::safe::MAX_FILE_BYTES)
        .ok_or_else(|| format!("no readable {MANIFEST} in {}: run this in the harness root", dir.display()))?;
    let manifest = HarnessManifest::from_toml(&text).map_err(|e| format!("{MANIFEST}: {e}"))?;
    let fleet = match forjen_static::safe::read_text(&base, FLEET, forjen_static::safe::MAX_FILE_BYTES) {
        Some(text) => Fleet::from_toml(&text).map_err(|e| format!("{FLEET}: {e}"))?,
        None => Fleet { schema: forjen_contract::SCHEMA, repos: Vec::new() },
    };
    Ok(Loaded { manifest, fleet, base })
}

// --- finding what moved ------------------------------------------------------------------------------------

/// The repositories under the workspace roots by identity, read once and only when one is needed.
struct Search {
    roots: Vec<PathBuf>,
    /// Each repository found by identity, and whether every root could be read.
    index: OnceCell<(Vec<(String, PathBuf)>, bool)>,
}

impl Search {
    fn new(loaded: &Loaded, extra: &[PathBuf]) -> Search {
        let mut roots: Vec<PathBuf> = extra.iter().filter_map(|r| loaded.base.join(r).canonicalize().ok()).collect();
        roots.extend(loaded.fleet.repos.iter().filter_map(|r| loaded.base.join(&r.path).parent()?.canonicalize().ok()));
        roots.sort();
        roots.dedup();
        Search { roots, index: OnceCell::new() }
    }

    fn held_by(&self, id: &str) -> Vec<PathBuf> {
        let (index, _) = self.read();
        index.iter().filter(|(found, _)| found == id).map(|(_, dir)| dir.clone()).collect()
    }

    /// Whether every root could be read: only then can a repository be said not to be on this machine.
    fn read_every_root(&self) -> bool {
        self.read().1
    }

    fn read(&self) -> &(Vec<(String, PathBuf)>, bool) {
        self.index.get_or_init(|| {
            let mut all = Vec::new();
            let mut every = true;
            for root in &self.roots {
                // A root that cannot be read finds nothing: a repository not found is then reported lost.
                let Ok(found) = discover::run(root, &root.display().to_string()) else {
                    every = false;
                    continue;
                };
                all.extend(found.repos.into_iter().filter_map(|r| Some((r.identity?, root.join(r.path)))));
            }
            all.sort();
            all.dedup();
            (all, every)
        })
    }
}

pub(super) enum At {
    Here,
    Moved,
    Lost(String),
    /// Nothing at its fleet path and nothing under the workspace roots with its `id`: not on this machine.
    Absent(String),
}

/// A repository of the fleet and the directory it is in.
pub(super) struct Located<'a> {
    pub(super) entry: &'a FleetRepo,
    pub(super) dir: PathBuf,
    pub(super) at: At,
}

fn locate<'a>(loaded: &Loaded, entry: &'a FleetRepo, search: &Search) -> Located<'a> {
    let dir = loaded.base.join(&entry.path);
    let here = |dir: PathBuf| Located { entry, dir, at: At::Here };
    let absent = |dir: PathBuf, why: String| Located { entry, dir, at: At::Absent(why) };
    // Only what is not there at all: a path that cannot be read is not a repository this machine lacks.
    let missing = std::fs::symlink_metadata(&dir).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    let Some(id) = &entry.id else {
        return if missing { absent(dir, format!("nothing at {}: not on this machine", entry.path)) } else { here(dir) };
    };
    let found = if identity::checkout(&dir).is_some() { Some(identity::of(&dir)) } else { None };
    let wrong = match found {
        // Not readable (shallow, no commits): it cannot be said to be elsewhere.
        Some(Identity::Known(ref known)) if known == id => return here(dir),
        Some(Identity::Unable(_)) => return here(dir),
        Some(Identity::Known(known)) => format!("the repository at {} is {known}, not {id}", entry.path),
        None => format!("no repository at {}", entry.path),
    };
    let mut elsewhere = search.held_by(id);
    let lost = |why: String| Located { entry, dir: dir.clone(), at: At::Lost(why) };
    match elsewhere.len() {
        0 if missing && search.read_every_root() => {
            absent(dir.clone(), format!("nothing at {} and none under the workspace roots has the id {id}: not on this machine", entry.path))
        }
        0 => lost(format!("{wrong}, and none under the workspace roots has the id {id}")),
        1 => Located { entry, dir: elsewhere.remove(0), at: At::Moved },
        _ => {
            let names: Vec<String> = elsewhere.iter().map(|d| relative(&loaded.base, d)).collect();
            lost(format!("{wrong}, and several under the workspace roots have the id {id}: {}", names.join(", ")))
        }
    }
}

pub(super) fn locate_all<'a>(loaded: &'a Loaded, extra: &[PathBuf]) -> Vec<Located<'a>> {
    let search = Search::new(loaded, extra);
    loaded.fleet.repos.iter().map(|entry| locate(loaded, entry, &search)).collect()
}

// --- the plan ----------------------------------------------------------------------------------------------

fn plan_of(loaded: &Loaded, at: &Located) -> HarnessRepo {
    let entry = at.entry;
    let discovered = || match identity::of(&at.dir) {
        Identity::Known(id) => Some(id),
        Identity::Unable(_) => None,
    };
    let id = entry.id.clone().or_else(discovered);
    let mut repo =
        HarnessRepo { path: entry.path.clone(), id, state: HarnessState::Unable, new_path: None, changes: Vec::new(), problems: Vec::new() };
    if let At::Lost(why) = &at.at {
        repo.problems.push(why.clone());
        return repo;
    }
    if let At::Absent(why) = &at.at {
        repo.state = HarnessState::Absent;
        repo.problems.push(why.clone());
        return repo;
    }
    let status = crate::fleet::status_at(&at.dir, entry);
    repo.state = match status.state {
        FleetState::Current => HarnessState::Current,
        FleetState::Drift => HarnessState::Drift,
        FleetState::Unable => HarnessState::Unable,
    };
    if matches!(at.at, At::Moved) {
        let dir = at.dir.canonicalize().unwrap_or_else(|_| at.dir.clone());
        repo.new_path = Some(relative(&loaded.base, &dir));
        if repo.state != HarnessState::Unable {
            repo.state = HarnessState::Moved;
        }
    }
    repo.changes = status.changes;
    repo.problems = status.problems;
    if lacks_org(at) {
        // Left to a person by update: what it would write there is not a plan.
        repo.changes.clear();
        repo.problems.push(missing_org(&loaded.manifest.org));
        if repo.state == HarnessState::Current {
            repo.state = HarnessState::Drift;
        }
    }
    repo
}

fn worst(states: impl Iterator<Item = HarnessState>) -> HarnessState {
    states.fold(HarnessState::Current, |worst, state| match (worst, state) {
        (HarnessState::Unable, _) | (_, HarnessState::Unable) => HarnessState::Unable,
        (HarnessState::Drift | HarnessState::Moved, _) | (_, HarnessState::Drift | HarnessState::Moved) => HarnessState::Drift,
        // A repository not on this machine is said, and judges nothing.
        _ => HarnessState::Current,
    })
}

fn exit_for(state: HarnessState) -> i32 {
    match state {
        HarnessState::Current | HarnessState::Absent => exit::PASS,
        HarnessState::Drift | HarnessState::Moved => exit::FAIL,
        HarnessState::Unable => exit::UNABLE,
    }
}

// --- what the harness says of itself -----------------------------------------------------------------------

/// What `validate` found: conflicts a person can decide, and problems that only a change can fix.
#[derive(Default)]
struct Checked {
    conflicts: Vec<Conflict>,
    problems: Vec<String>,
    /// Problems that belong to one repository of the fleet, by its path.
    by_repo: BTreeMap<String, Vec<String>>,
}

/// A pack source of the harness root, read.
struct Source {
    dir: String,
    manifest: PackManifest,
    files: BTreeMap<String, String>,
}

/// `org` or `org-…`: the names the organization's packs have.
pub(super) fn in_namespace(org: &str, name: &str) -> bool {
    name == org || name.strip_prefix(org).is_some_and(|rest| rest.starts_with('-') && rest.len() > 1)
}

/// What a repository adopted into the harness with a profile that names no organization must do: its
/// commands would use the global namespace while the harness installs into the organization's.
pub(super) fn missing_org(org: &str) -> String {
    format!(
        "its profile names no organization, so FORJEN there reads the global namespace, not {org}'s: add `org = \"{org}\"` under [harness] in its forjen.toml (the profile is the repository's, so it was left as it is)"
    )
}

/// A repository whose profile is there and names no organization: a policy conflict that only its owner settles.
fn lacks_org(at: &Located) -> bool {
    !matches!(at.at, At::Lost(_) | At::Absent(_))
        && Ctx::locate(&at.dir).ok().and_then(|ctx| ctx.profile().ok().flatten()).is_some_and(|p| p.harness.org.is_none())
}

/// The pack sources under `packs/` of the harness root.
fn sources(loaded: &Loaded, checked: &mut Checked) -> Vec<Source> {
    let org = loaded.manifest.org.as_str();
    if loaded.base.join("packs").symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        checked.problems.push("packs/ is a symbolic link: FORJEN follows no links, so no pack of it is read".into());
        return Vec::new();
    }
    let mut dirs: Vec<String> = std::fs::read_dir(loaded.base.join("packs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|name| !name.starts_with('.'))
        .collect();
    dirs.sort();
    let mut out = Vec::new();
    for dir in dirs {
        let files = match crate::pack::source::read(&loaded.base.join("packs").join(&dir)) {
            Ok(files) => files,
            Err(why) => {
                checked.problems.push(format!("packs/{dir}: {why}"));
                continue;
            }
        };
        let manifest = match files.get("pack.toml").map(|t| toml::from_str::<PackManifest>(t)) {
            Some(Ok(manifest)) => manifest,
            Some(Err(why)) => {
                checked.problems.push(format!("packs/{dir}/pack.toml: {why}"));
                continue;
            }
            None => {
                checked.problems.push(format!("packs/{dir}: no pack.toml"));
                continue;
            }
        };
        for name in [dir.as_str(), manifest.name.as_str()].into_iter().collect::<BTreeSet<_>>() {
            if !in_namespace(org, name) {
                checked
                    .problems
                    .push(format!("packs/{dir}: the pack {name:?} is outside the namespace of {org} (its packs are named {org} or {org}-…)"));
            }
        }
        for at in crate::pack::credentials(&files, &|| forjen_engine::redact::Redactor::new(&[], std::iter::empty())) {
            checked.problems.push(format!("packs/{dir}/{at}: holds a credential (the value is not shown): keep it out of the pack"));
        }
        out.push(Source { dir, manifest, files });
    }
    out
}

fn kind_name(kind: AgentFile) -> &'static str {
    match kind {
        AgentFile::Skill | AgentFile::SkillFile => "skill",
        AgentFile::Rule => "rule",
        AgentFile::Command => "command",
    }
}

/// An item two packs give is one name with two owners: `skill:<n>`, `rule:<n>`, `command:<n>`.
fn duplicates(sources: &[Source]) -> Vec<(String, Vec<String>)> {
    let mut by_item: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for source in sources {
        for file in items::files_of(&source.manifest.name, &source.manifest, &source.files) {
            if file.distribution.status == forjen_contract::pack::Status::Active {
                by_item.entry(format!("{}:{}", kind_name(file.kind), file.name)).or_default().insert(source.dir.clone());
            }
        }
    }
    by_item.into_iter().filter(|(_, packs)| packs.len() > 1).map(|(id, packs)| (id, packs.into_iter().collect())).collect()
}

fn conflict(manifest: &HarnessManifest, id: String, between: Vec<String>) -> Conflict {
    Conflict { resolved: manifest.resolutions.iter().any(|r| r.conflict == id), id, between }
}

/// Two entries of the fleet with one `id` are one project twice.
fn identities(loaded: &Loaded) -> Vec<Conflict> {
    let mut by_id: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for entry in &loaded.fleet.repos {
        if let Some(id) = &entry.id {
            by_id.entry(id).or_default().push(entry.path.clone());
        }
    }
    by_id
        .into_iter()
        .filter(|(_, between)| between.len() > 1)
        .map(|(id, mut between)| {
            between.sort();
            conflict(&loaded.manifest, format!("identity:{id}"), between)
        })
        .collect()
}

/// The tags and packs a repository gets its items by, against the pack sources of this harness.
fn selections(
    loaded: &Loaded,
    at: &Located,
    profile: Option<&forjen_contract::profile::Profile>,
    ctx: &Ctx,
    sources: &[Source],
    out: &mut Vec<String>,
) {
    let entry = at.entry;
    let tags: Vec<String> = entry.tags.clone().or_else(|| profile.map(|p| p.harness.tags.clone())).unwrap_or_default();
    let packs: Vec<String> =
        entry.packs.clone().or_else(|| profile.map(|p| p.harness.packs.clone())).unwrap_or_else(|| vec![loaded.manifest.org.clone()]);
    let agents: Vec<String> = profile.map(|p| p.harness.agents.clone()).unwrap_or_else(|| vec!["claude".into(), "codex".into()]);
    let name = ctx.repo_name();
    let id = match identity::of(&ctx.root) {
        Identity::Known(id) => id,
        Identity::Unable(_) => String::new(),
    };
    let mut seen = BTreeSet::new();
    for source in sources.iter().filter(|s| packs.contains(&s.dir) || packs.contains(&s.manifest.name)) {
        for file in items::files_of(&source.manifest.name, &source.manifest, &source.files) {
            for agent in &agents {
                if let Err(why) = file.for_receiver(&Receiver { repo: &name, id: &id, tags: &tags, agent })
                    && seen.insert(why.clone())
                {
                    out.push(why);
                }
            }
        }
    }
}

/// What a repository's profile says against the organization: no organization named, or a policy it contradicts.
fn profile_findings(
    loaded: &Loaded,
    entry: &FleetRepo,
    profile: &forjen_contract::profile::Profile,
    checked: &mut Checked,
    problems: &mut Vec<String>,
) {
    if profile.harness.org.is_none() {
        // Never settled by a decision: the repository would keep reading the wrong namespace.
        let id = format!("policy:{}:org", entry.path);
        checked.conflicts.push(Conflict { resolved: false, id, between: vec![entry.path.clone()] });
        problems.push(missing_org(&loaded.manifest.org));
    }
    for (what, why) in policy::contradictions(&loaded.manifest.policy, profile) {
        let found = conflict(&loaded.manifest, format!("policy:{}:{what}", entry.path), vec![entry.path.clone()]);
        // A person's decision settles it: it is no longer a problem of the repository.
        if !found.resolved {
            problems.push(why);
        }
        checked.conflicts.push(found);
    }
}

fn check(loaded: &Loaded, located: &[Located]) -> Checked {
    let mut checked = Checked { conflicts: identities(loaded), ..Checked::default() };
    let sources = sources(loaded, &mut checked);
    for (id, between) in duplicates(&sources) {
        checked.conflicts.push(conflict(&loaded.manifest, id, between));
    }
    let org = loaded.manifest.org.as_str();
    for at in located.iter().filter(|at| !matches!(at.at, At::Lost(_))) {
        let entry = at.entry;
        let mut problems = Vec::new();
        for pack in entry.packs.iter().flatten().filter(|p| p.as_str() != "core" && !in_namespace(org, p)) {
            problems.push(format!("the fleet gives it the pack {pack:?}, outside the namespace of {org}"));
        }
        // What fleet.toml says of a repository is judged on every machine; its directory only where it is.
        let ctx = if matches!(at.at, At::Absent(_)) { None } else { Ctx::locate(&at.dir).ok() };
        let Some(ctx) = ctx else {
            if !problems.is_empty() {
                checked.by_repo.insert(entry.path.clone(), problems);
            }
            continue;
        };
        let profile = match ctx.profile() {
            Ok(profile) => profile,
            Err(why) => {
                problems.push(format!("its profile cannot be read: {why}"));
                None
            }
        };
        if let Some(profile) = &profile {
            profile_findings(loaded, at.entry, profile, &mut checked, &mut problems);
        }
        selections(loaded, at, profile.as_ref(), &ctx, &sources, &mut problems);
        if !problems.is_empty() {
            checked.by_repo.insert(entry.path.clone(), problems);
        }
    }
    checked.conflicts.sort_by(|a, b| a.id.cmp(&b.id));
    checked
}

fn pending(conflicts: &[Conflict]) -> impl Iterator<Item = &Conflict> {
    conflicts.iter().filter(|c| !c.resolved)
}

// --- the commands ------------------------------------------------------------------------------------------

fn finish(report: &HarnessReport, json: bool, text: &dyn Fn(&HarnessReport) -> String) -> Result<(), String> {
    if json {
        println!("{}", serde_json::to_string_pretty(report).map_err(|e| e.to_string())?);
    } else {
        print!("{}", text(report));
    }
    Ok(())
}

fn state_name(state: HarnessState) -> String {
    serde_json::to_value(state).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

fn repo_lines(repo: &HarnessRepo) -> String {
    let mut out = format!("{} {}\n", state_name(repo.state), repo.path);
    if let Some(new) = &repo.new_path {
        out.push_str(&format!("  moved to {new}\n"));
    }
    for line in repo.problems.iter().chain(&repo.changes) {
        out.push_str(&format!("  {line}\n"));
    }
    out
}

fn conflict_line(conflict: &Conflict) -> String {
    let state = if conflict.resolved { "resolved" } else { "unresolved" };
    let hint = if !conflict.resolved && conflict.id.starts_with("identity:") {
        format!("  {}\n", super::discover::identity_hint(&conflict.id))
    } else {
        String::new()
    };
    format!("conflict {} ({state}): {}\n{hint}", conflict.id, conflict.between.join(", "))
}

/// `forjen harness plan`: each repository of the fleet, where it stands and what an update would change.
pub fn plan(args: &Args) -> Result<i32, String> {
    let loaded = load(args.dir)?;
    let located = locate_all(&loaded, args.roots);
    let repos: Vec<HarnessRepo> = located.iter().map(|at| plan_of(&loaded, at)).collect();
    let state = worst(repos.iter().map(|r| r.state));
    let report = HarnessReport {
        schema: forjen_contract::SCHEMA,
        forjen: VERSION.into(),
        org: loaded.manifest.org.clone(),
        state,
        repos,
        conflicts: Vec::new(),
        problems: Vec::new(),
    };
    finish(&report, args.json, &|r| r.repos.iter().map(repo_lines).collect())?;
    Ok(exit_for(state))
}

/// `forjen harness validate`: whether the harness agrees with itself. Exit 1 for an unresolved conflict
/// or a problem, 0 for none; 126 (an `Err`) when harness.toml cannot be read.
pub fn validate(args: &Args, harness_only: bool) -> Result<i32, String> {
    let loaded = load(args.dir)?;
    let located = if harness_only { Vec::new() } else { locate_all(&loaded, args.roots) };
    let checked = check(&loaded, &located);
    let repos: Vec<HarnessRepo> = located
        .iter()
        .filter_map(|at| {
            let mut problems = checked.by_repo.get(&at.entry.path).cloned().unwrap_or_default();
            let mut state = HarnessState::Drift;
            match &at.at {
                At::Lost(why) => problems.push(why.clone()),
                // Said, not a disagreement of the harness with itself.
                At::Absent(why) if problems.is_empty() => {
                    problems.push(why.clone());
                    state = HarnessState::Absent;
                }
                _ => {}
            }
            (!problems.is_empty()).then(|| HarnessRepo {
                path: at.entry.path.clone(),
                id: at.entry.id.clone(),
                state,
                new_path: None,
                changes: Vec::new(),
                problems,
            })
        })
        .collect();
    let clean = repos.iter().all(|r| r.state == HarnessState::Absent) && checked.problems.is_empty() && pending(&checked.conflicts).next().is_none();
    let state = if clean { HarnessState::Current } else { HarnessState::Drift };
    let report = HarnessReport {
        schema: forjen_contract::SCHEMA,
        forjen: VERSION.into(),
        org: loaded.manifest.org.clone(),
        state,
        repos,
        conflicts: checked.conflicts,
        problems: checked.problems,
    };
    finish(&report, args.json, &|r| {
        let mut out = String::new();
        out.extend(r.problems.iter().map(|p| format!("problem: {p}\n")));
        out.extend(r.repos.iter().map(repo_lines));
        out.extend(r.conflicts.iter().map(conflict_line));
        out.push_str(if clean { "The harness agrees with itself.\n" } else { "The harness does not agree with itself.\n" });
        out
    })?;
    Ok(if clean { exit::PASS } else { exit::FAIL })
}

/// `forjen harness status`: the repositories by state and the conflicts still waiting for a decision.
pub fn status(args: &Args) -> Result<i32, String> {
    let loaded = load(args.dir)?;
    let located = locate_all(&loaded, args.roots);
    let repos: Vec<HarnessRepo> = located.iter().map(|at| plan_of(&loaded, at)).collect();
    let conflicts = check(&loaded, &located).conflicts;
    let state = worst(repos.iter().map(|r| r.state));
    let waiting = pending(&conflicts).count();
    let report = HarnessReport {
        schema: forjen_contract::SCHEMA,
        forjen: VERSION.into(),
        org: loaded.manifest.org.clone(),
        state,
        repos,
        conflicts,
        problems: Vec::new(),
    };
    finish(&report, args.json, &|r| {
        let count = |s: HarnessState| r.repos.iter().filter(|repo| repo.state == s).count();
        let mut out = format!(
            "{}: {} repositories: {} current, {} drift, {} moved, {} unable, {} not on this machine\n{waiting} conflicts pending\n",
            r.org,
            r.repos.len(),
            count(HarnessState::Current),
            count(HarnessState::Drift),
            count(HarnessState::Moved),
            count(HarnessState::Unable),
            count(HarnessState::Absent)
        );
        for repo in r.repos.iter().filter(|repo| repo.state == HarnessState::Absent) {
            out.push_str(&format!("absent {}: not on this machine\n", repo.path));
        }
        out.extend(pending(&r.conflicts).map(conflict_line));
        out
    })?;
    Ok(if waiting > 0 && state == HarnessState::Current { exit::FAIL } else { exit_for(state) })
}
