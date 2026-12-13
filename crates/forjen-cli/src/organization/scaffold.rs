//! `forjen harness init`: the files of an organization's harness root, written from templates embedded in
//! the binary. The same plan, `--dry-run`, `--yes`, ownership by hash and journal as every other change
//! FORJEN makes; ownership is recorded in `harness.lock`, with the version of the templates.

use std::collections::BTreeMap;
use std::path::Path;

use forjen_contract::exit;
use forjen_contract::harness::{HarnessManifest, Integrations, check_org};
use forjen_contract::lock::{Lock, ManagedKind};
use forjen_contract::profile::Mode;
use forjen_static::packs::sha256_hex;

use crate::context::{Ctx, VERSION};
use crate::harness;
use crate::materialize::{self, Item, Planner};

/// The version of the templates this binary writes. A refresh of the templates raises it.
pub const TEMPLATE: u32 = 1;
/// Where the harness root records what FORJEN wrote.
pub const LOCK: &str = "harness.lock";
/// The manifest, which names the organization.
pub const MANIFEST: &str = "harness.toml";
/// The integrations a harness root can opt into (`--with`, `[integrations]`).
pub const INTEGRATIONS: [&str; 5] = ["github", "gitlab", "claude", "codex", "rein"];

const README: &str = include_str!("templates/README.md");
const FLEET: &str = include_str!("templates/fleet.toml");
const PACK: &str = include_str!("templates/pack.toml");
const SKILL: &str = include_str!("templates/skill.md");
const GITHUB: &str = include_str!("templates/github.yml");
const GITLAB: &str = include_str!("templates/gitlab-ci.yml");
const REIN: &str = include_str!("templates/flow.config.json");

const MANIFEST_HEADER: &str = "# The organization's engineering harness. `forjen guide harness` explains each part.\n\
# [integrations] are opt-in files in this directory; [[resolution]] records how a conflict was decided.\n\n";

pub struct Args<'a> {
    pub dir: &'a Path,
    pub org: Option<&'a str>,
    pub with: &'a [String],
    pub dry_run: bool,
    pub yes: bool,
}

/// The integrations `--with` names.
fn parse_with(with: &[String]) -> Result<Integrations, String> {
    let mut chosen = Integrations::default();
    for name in with {
        match name.as_str() {
            "github" => chosen.github = true,
            "gitlab" => chosen.gitlab = true,
            "claude" => chosen.claude = true,
            "codex" => chosen.codex = true,
            "rein" => chosen.rein = true,
            other => return Err(format!("--with {other:?}: the integrations are {}", INTEGRATIONS.join(", "))),
        }
    }
    Ok(chosen)
}

fn union(a: &Integrations, b: &Integrations) -> Integrations {
    Integrations {
        github: a.github || b.github,
        gitlab: a.gitlab || b.gitlab,
        claude: a.claude || b.claude,
        codex: a.codex || b.codex,
        rein: a.rein || b.rein,
    }
}

/// What the harness root names itself: its text, its manifest, and whether it was already there.
#[derive(Debug)]
pub(super) struct Named {
    pub(super) text: String,
    pub(super) manifest: HarnessManifest,
}

/// The manifest the root already has, or the one it is given.
pub(super) fn named(dir: &Path, org: Option<&str>, chosen: &Integrations) -> Result<Named, String> {
    if let Some(text) = forjen_static::safe::read_text(dir, MANIFEST, forjen_static::safe::MAX_FILE_BYTES) {
        let manifest = HarnessManifest::from_toml(&text).map_err(|e| format!("{MANIFEST}: {e}"))?;
        if let Some(org) = org.filter(|org| *org != manifest.org) {
            return Err(format!("{MANIFEST} names organization {:?}, not {org:?}: nothing was changed", manifest.org));
        }
        return Ok(Named { text, manifest });
    }
    let org = org.ok_or("--org NAME is needed: this directory has no harness.toml to say which organization it is")?;
    check_org("--org", org)?;
    if org == "core" {
        return Err("--org \"core\": the organization's pack is named after it, and `core` is FORJEN's own".into());
    }
    let manifest = HarnessManifest {
        schema: 1,
        org: org.into(),
        integrations: chosen.clone(),
        policy: Default::default(),
        flow: Default::default(),
        resolutions: Vec::new(),
    };
    Ok(Named { text: format!("{MANIFEST_HEADER}{}", manifest.to_toml()), manifest })
}

fn render(template: &str, org: &str) -> String {
    template.replace("{org}", org).replace("{version}", VERSION)
}

fn item(path: &str, content: String) -> Item {
    Item { path: path.into(), kind: ManagedKind::File, content, source: format!("template/{TEMPLATE}/{path}"), key: String::new() }
}

/// Every file the root should hold: the harness, then each integration the manifest opts into.
pub(super) fn items(named: &Named, enabled: &Integrations) -> Vec<Item> {
    let org = named.manifest.org.as_str();
    let mut items = vec![
        item(MANIFEST, named.text.clone()),
        item("fleet.toml", render(FLEET, org)),
        item(&format!("packs/{org}/pack.toml"), render(PACK, org)),
        item("README.md", render(README, org)),
    ];
    let optional = [
        (enabled.github, ".github/workflows/forjen-harness.yml", GITHUB),
        (enabled.gitlab, ".gitlab-ci.yml", GITLAB),
        (enabled.claude, ".claude/skills/forjen-harness/SKILL.md", SKILL),
        (enabled.codex, ".agents/skills/forjen-harness/SKILL.md", SKILL),
        (enabled.rein, "flow.config.json", REIN),
    ];
    items.extend(optional.iter().filter(|(on, ..)| *on).map(|(_, path, template)| item(path, render(template, org))));
    items
}

/// A generated file must pass the judgement every pack passes: no value in the shape of a credential.
fn without_credentials(items: &[Item]) -> Result<(), String> {
    let files: BTreeMap<String, String> = items.iter().map(|i| (i.path.clone(), i.content.clone())).collect();
    let held = crate::pack::credentials(&files, &|| forjen_engine::redact::Redactor::new(&[], std::iter::empty()));
    if held.is_empty() { Ok(()) } else { Err(format!("a template holds a credential-shaped value ({}): this is a defect", held.join(", "))) }
}

pub(super) fn read_lock(dir: &Path) -> Result<Option<Lock>, String> {
    let Some(text) = forjen_static::safe::read_text(dir, LOCK, forjen_static::safe::MAX_FILE_BYTES) else {
        return Ok(None);
    };
    let lock = Lock::from_json(&text).map_err(|e| format!("{LOCK}: {e}"))?;
    match lock.template {
        Some(found) if found > TEMPLATE => Err(format!("{LOCK}: written with template {found}, newer than this FORJEN's {TEMPLATE}")),
        _ => Ok(Some(lock)),
    }
}

pub(super) fn lock_for(previous: Option<&Lock>) -> Lock {
    let mut lock = Lock::new(VERSION, previous.map_or(Mode::Versioned, |l| l.mode));
    lock.template = Some(TEMPLATE);
    lock
}

fn show(dir: &Path, plan: &materialize::Plan, lock_exists: bool) {
    println!("Plan for {}:", dir.display());
    if plan.changes() > 0 {
        println!("  {:<10} {LOCK}", if lock_exists { "update" } else { "create" });
    }
    harness::print_plan(plan, &[]);
}

pub(super) fn report_kept(plan: &materialize::Plan) {
    for step in plan.kept() {
        if let materialize::Action::Keep(why) = &step.action {
            println!("  kept as it is: {} ({why})", step.path);
        }
    }
}

/// Integrations the manifest does not list: written because `--with` asked, but not recorded for next time.
fn note_unlisted(named: &Named, enabled: &Integrations) {
    if *enabled != named.manifest.integrations {
        println!("Note: {MANIFEST} is yours and was not changed; list the integrations in its [integrations] table to keep them.");
    }
}

/// A harness root is the top level of its repository, or in none: refused before anything is written.
fn at_a_top_level(dir: &Path) -> Result<(), String> {
    let Some(existing) = dir.ancestors().find(|a| a.is_dir()) else {
        return Ok(());
    };
    let Ok(Some(repo)) = forjen_static::vcs::Repo::discover(existing) else {
        return Ok(());
    };
    let top = repo.root().canonicalize().unwrap_or_else(|_| repo.root().to_path_buf());
    // A directory that does not exist yet is below the nearest one that does.
    let here = if existing == dir { dir.canonicalize().ok() } else { None };
    if here.as_deref() == Some(top.as_path()) { Ok(()) } else { Err(crate::context::not_the_top_level(dir, &top)) }
}

pub fn init(args: &Args) -> Result<i32, String> {
    at_a_top_level(args.dir)?;
    let chosen = parse_with(args.with)?;
    let named = named(args.dir, args.org, &chosen)?;
    let enabled = union(&named.manifest.integrations, &chosen);
    let items = items(&named, &enabled);
    without_credentials(&items)?;
    let previous = read_lock(args.dir)?;
    let planner = Planner { root: args.dir, lock: previous.as_ref(), mode: Mode::Versioned, tracked: &|_| false, pending: Default::default() };
    let plan = planner.plan(&items);
    if plan.changes() == 0 {
        println!("Nothing to change.");
        report_kept(&plan);
        return Ok(exit::PASS);
    }
    show(args.dir, &plan, previous.is_some());
    note_unlisted(&named, &enabled);
    if args.dry_run {
        println!("Dry run: nothing was changed.");
        return Ok(exit::PASS);
    }
    if !harness::confirm("Apply?", args.yes)? {
        println!("Nothing was changed.");
        return Ok(exit::PASS);
    }
    write(args.dir, &plan, lock_for(previous.as_ref()))?;
    println!("\nWritten. Next: forjen harness discover ROOT, then forjen harness validate.\nTo undo this: forjen rollback");
    Ok(exit::PASS)
}

/// Carries the plan out under the root's own turn and journal.
fn write(dir: &Path, plan: &materialize::Plan, lock: Lock) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let ctx = Ctx::locate(dir)?;
    let _turn = harness::turn(&ctx)?;
    let root = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let journal = ctx.repo_state().join("journal").join(&sha256_hex(root.to_string_lossy().as_bytes())[..12]);
    materialize::apply_as(&root, plan, lock, (&[], LOCK), &journal, "harness init")?;
    report_kept(plan);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Integrations {
        parse_with(&INTEGRATIONS.map(String::from)).unwrap()
    }

    fn rendered() -> Vec<Item> {
        let named = named(Path::new("/nonexistent-harness-root"), Some("acme"), &all()).unwrap();
        items(&named, &all())
    }

    #[test]
    fn every_template_is_free_of_credentials() {
        let items = rendered();
        assert_eq!(items.len(), 9);
        without_credentials(&items).unwrap();
    }

    #[test]
    fn the_organization_pack_source_is_a_valid_pack() {
        let files: BTreeMap<String, String> =
            rendered().into_iter().filter_map(|i| i.path.strip_prefix("packs/acme/").map(|rel| (rel.to_string(), i.content))).collect();
        let manifest = crate::pack::validate_form(&files).unwrap();
        assert_eq!(manifest.name, "acme");
    }

    #[test]
    fn integrations_and_organizations_are_checked() {
        assert!(parse_with(&["gitlab".into(), "nope".into()]).unwrap_err().contains("nope"));
        for bad in ["Acme", "core", ""] {
            assert!(named(Path::new("/nonexistent-harness-root"), Some(bad), &Integrations::default()).is_err(), "{bad:?}");
        }
        assert!(named(Path::new("/nonexistent-harness-root"), None, &Integrations::default()).unwrap_err().contains("--org"));
    }
}
