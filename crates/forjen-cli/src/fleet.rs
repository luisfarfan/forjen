//! `forjen fleet`: the repositories a team distributes its packs to, seen at once. `status` says where each
//! stands (files to write, packs of another version, edits a person made, a profile that disagrees with
//! the fleet); `apply` brings the ones that only lag behind up to date. A profile that disagrees is the
//! repository's policy: the fleet reports it and leaves it to a person.

use std::path::{Path, PathBuf};

use forjen_contract::exit;
use forjen_contract::fleet::{Fleet, FleetReport, FleetState, PackState, RepoReport};

use crate::context::{Ctx, VERSION};
use crate::harness;
use crate::materialize::Action;

pub(crate) fn manifest(path: &Path) -> Result<(Fleet, PathBuf), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let fleet = Fleet::from_toml(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
    Ok((fleet, base))
}

fn unable(path: &str, name: String, why: String) -> RepoReport {
    RepoReport { path: path.into(), name, state: FleetState::Unable, packs: Vec::new(), changes: Vec::new(), kept: Vec::new(), problems: vec![why] }
}

/// The packs a repository uses: the version its lock records, and the one this machine has.
fn packs(ctx: &Ctx, names: &[String]) -> Result<Vec<PackState>, String> {
    let lock = ctx.lock()?.unwrap_or_else(|| forjen_contract::lock::Lock::new(VERSION, Default::default()));
    let installed = crate::commands::locked_packs(names)?;
    let mut out = Vec::new();
    for name in names.iter().filter(|n| n.as_str() != "core") {
        let locked = lock.packs.iter().find(|p| &p.name == name);
        let here = installed.iter().find(|p| &p.name == name);
        let owner = crate::pack::local_pack(name)
            .ok()
            .and_then(|files| files.get("pack.toml").and_then(|t| toml::from_str::<forjen_contract::pack::PackManifest>(t).ok()))
            .map(|m| m.owner)
            .unwrap_or_default();
        let version = |p: Option<&forjen_contract::lock::LockedPack>| {
            p.map(|p| format!("{} ({})", p.version, &p.sha256[..12])).unwrap_or_else(|| "none".into())
        };
        out.push(PackState { name: name.clone(), locked: version(locked), installed: version(here), owner });
    }
    Ok(out)
}

/// What the fleet expects of the profile that the profile does not say. `core` is FORJEN's own pack, which
/// every profile holds (`init` adds it): a fleet entry that does not name it agrees with a profile that does.
pub(crate) fn disagreements(expected: &forjen_contract::fleet::FleetRepo, profile: &forjen_contract::profile::Profile) -> Vec<String> {
    let mut out = Vec::new();
    fn sorted<'a>(list: &'a [String], skip: &str) -> Vec<&'a String> {
        let mut list: Vec<&String> = list.iter().filter(|p| p.as_str() != skip).collect();
        list.sort();
        list.dedup();
        list
    }
    let same = |a: &[String], b: &[String]| sorted(a, "") == sorted(b, "");
    let same_packs = |a: &[String], b: &[String]| sorted(a, "core") == sorted(b, "core");
    if let Some(tags) = &expected.tags
        && !same(tags, &profile.harness.tags)
    {
        out.push(format!("the fleet gives it the tags {tags:?}; its profile says {:?}", profile.harness.tags));
    }
    if let Some(packs) = &expected.packs
        && !same_packs(packs, &profile.harness.packs)
    {
        out.push(format!("the fleet gives it the packs {packs:?}; its profile lists {:?}", profile.harness.packs));
    }
    out
}

/// The profile of a repository the fleet can work on: present, readable, and of the active organization.
fn usable_profile(ctx: &Ctx) -> Result<forjen_contract::profile::Profile, String> {
    let profile = ctx.profile()?.ok_or("no profile: FORJEN is not installed there")?;
    match other_organization(&profile) {
        Some(why) => Err(why),
        None => Ok(profile),
    }
}

/// Why a repository whose profile names another organization than the active one is left alone.
fn other_organization(profile: &forjen_contract::profile::Profile) -> Option<String> {
    let theirs = profile.harness.org.as_ref()?;
    match crate::context::organization() {
        Some(active) if active == theirs => None,
        Some(active) => Some(format!("its profile names the organization {theirs}, not {active}: left alone")),
        None => Some(format!(
            "its profile names the organization {theirs} and none is active: left alone. Run it with FORJEN_ORG={theirs}, or from the root of {theirs}'s harness"
        )),
    }
}

fn status_of(base: &Path, expected: &forjen_contract::fleet::FleetRepo) -> RepoReport {
    status_at(&base.join(&expected.path), expected)
}

/// Where one repository of the fleet stands, read in `dir`: the computation `fleet status` and
/// `harness plan` share. `dir` is where the repository is, which is not always where the fleet lists it.
pub(crate) fn status_at(dir: &Path, expected: &forjen_contract::fleet::FleetRepo) -> RepoReport {
    let ctx = match Ctx::locate(dir) {
        Ok(ctx) => ctx,
        Err(why) => return unable(&expected.path, String::new(), why),
    };
    let name = ctx.repo_name();
    let profile = match usable_profile(&ctx) {
        Ok(profile) => profile,
        Err(why) => return unable(&expected.path, name, why),
    };
    let (plan, packs) = match (harness::drift(&ctx), packs(&ctx, &profile.harness.packs)) {
        (Ok(plan), Ok(packs)) => (plan, packs),
        (Err(why), _) | (_, Err(why)) => return unable(&expected.path, name, why),
    };
    let mut report = RepoReport {
        path: expected.path.clone(),
        name,
        state: FleetState::Current,
        packs,
        changes: Vec::new(),
        kept: Vec::new(),
        problems: disagreements(expected, &profile),
    };
    for step in &plan.steps {
        match &step.action {
            Action::Create | Action::Update | Action::Remove | Action::Adopt => {
                report.changes.push(format!("{:?} {}", step.action, step.path).to_lowercase())
            }
            Action::Keep(why) => report.kept.push(format!("{} ({why})", step.path)),
            Action::Unchanged => {}
        }
    }
    if !report.changes.is_empty() || !report.problems.is_empty() || report.packs.iter().any(|p| p.locked != p.installed) {
        report.state = FleetState::Drift;
    }
    report
}

fn report(path: &Path) -> Result<FleetReport, String> {
    let (fleet, base) = manifest(path)?;
    Ok(FleetReport { schema: forjen_contract::SCHEMA, forjen: VERSION.into(), repos: fleet.repos.iter().map(|r| status_of(&base, r)).collect() })
}

fn print(report: &FleetReport) {
    for repo in &report.repos {
        println!("{:?} {} ({})", repo.state, repo.path, repo.name);
        for pack in repo.packs.iter().filter(|p| p.locked != p.installed) {
            println!("  pack {}: installed there {}, on this machine {}", pack.name, pack.locked, pack.installed);
        }
        for line in repo.problems.iter().chain(&repo.changes) {
            println!("  {line}");
        }
        for kept in &repo.kept {
            println!("  kept: {kept}");
        }
    }
}

pub fn status(path: &Path, json: bool) -> Result<i32, String> {
    let report = report(path)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        print(&report);
    }
    let worst = report.repos.iter().map(|r| r.state).fold(FleetState::Current, |worst, s| match (worst, s) {
        (FleetState::Unable, _) | (_, FleetState::Unable) => FleetState::Unable,
        (FleetState::Drift, _) | (_, FleetState::Drift) => FleetState::Drift,
        _ => FleetState::Current,
    });
    Ok(match worst {
        FleetState::Current => exit::PASS,
        FleetState::Drift => exit::FAIL,
        FleetState::Unable => exit::UNABLE,
    })
}

/// Updates every repository that only lags behind. One whose profile disagrees with the fleet, or that
/// cannot be read, is named and left alone.
pub fn apply(path: &Path, worktrees: bool, dry_run: bool, yes: bool) -> Result<i32, String> {
    let (fleet, base) = manifest(path)?;
    let state = report(path)?;
    let mut left = Vec::new();
    for (expected, repo) in fleet.repos.iter().zip(&state.repos) {
        if repo.state == FleetState::Unable || !repo.problems.is_empty() {
            println!("== {}: left alone: {}", repo.path, repo.problems.join("; "));
            left.push(repo.path.clone());
            continue;
        }
        println!("== {}", repo.path);
        let ctx = Ctx::locate(&base.join(&expected.path))?;
        let _turn = if dry_run { None } else { Some(harness::turn(&ctx)?) };
        let done = if worktrees { harness::update_worktrees(&ctx, dry_run, yes) } else { harness::Apply { ctx: &ctx, dry_run, yes }.update() };
        if let Err(why) = done {
            println!("  not updated: {why}");
            left.push(repo.path.clone());
        }
    }
    if left.is_empty() {
        Ok(exit::PASS)
    } else {
        eprintln!("forjen: {} repositor(ies) not brought up to date: {}", left.len(), left.join(", "));
        Ok(exit::UNABLE)
    }
}
