//! `forjen harness update`: brings an organization's harness and its repositories up to date by composing
//! what exists. In the harness root, the template files are refreshed and a moved repository's path is
//! rewritten in fleet.toml, as one journaled change (`forjen rollback` there undoes it); the organization's
//! packs are installed into its namespace; a fleet entry with `adopt` and no profile is initialized
//! (`forjen init`); a repository that only lags behind is updated. Each repository is its own turn and its
//! own journal: one that fails is reported, the others go on, and a rerun converges. Last, the inventory of
//! each repository it located is recorded in the organization's namespace when it differs from the last one
//! (`inventory`). Nothing is committed, pushed or fetched, and no file of a repository is run.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use forjen_contract::exit;
use forjen_contract::fleet::FleetState;
use forjen_contract::lock::Lock;
use forjen_contract::profile::Mode;

use super::report::{self, At, Loaded, Located};
use super::{import, inventory, scaffold};
use crate::context::{self, Ctx};
use crate::harness::{self, Enrol};
use crate::materialize::{Action, Item, Plan, Planner};
use crate::pack;

pub struct Args<'a> {
    /// The harness root.
    pub dir: &'a Path,
    /// Where else to look for a repository that moved.
    pub roots: &'a [PathBuf],
    pub worktrees: bool,
    pub dry_run: bool,
    pub yes: bool,
}

// --- the harness root ---------------------------------------------------------------------------------------

/// What the harness root changes: the template files, and fleet.toml where a repository moved.
struct Template {
    plan: Plan,
    /// fleet.toml with its paths fixed, written whole: the person's document, not a template.
    docs: Vec<(String, String)>,
    lock: Option<Lock>,
}

/// Rewrites the `path` of each `[[repo]]` named in `fixes` and nothing else in the file.
fn fix_paths(text: &str, fixes: &[(String, String)]) -> Result<String, String> {
    let mut out = String::new();
    let mut in_repo = false;
    let mut done = BTreeSet::new();
    for line in text.split_inclusive('\n') {
        let head = line.trim();
        if head.starts_with('[') {
            // A table header may carry a comment.
            in_repo = head.split('#').next().unwrap_or("").trim() == "[[repo]]";
        } else if in_repo && head.starts_with("path") && head["path".len()..].trim_start().starts_with('=') {
            let old = toml::from_str::<toml::Table>(head).ok().and_then(|t| t.get("path")?.as_str().map(str::to_string));
            if let Some((from, to)) = old.and_then(|old| fixes.iter().find(|(from, _)| *from == old)) {
                let indent = &line[..line.len() - line.trim_start().len()];
                out.push_str(&format!("{indent}path = {}\n", toml::Value::String(to.clone())));
                done.insert(from.clone());
                continue;
            }
        }
        out.push_str(line);
    }
    match fixes.iter().find(|(from, _)| !done.contains(from)) {
        Some((from, _)) => Err(format!("fleet.toml: no [[repo]] with the path {from:?} to fix")),
        None => Ok(out),
    }
}

fn template(loaded: &Loaded, fixes: &[(String, String)]) -> Result<Template, String> {
    let named = scaffold::named(&loaded.base, None, &Default::default())?;
    let lock = scaffold::read_lock(&loaded.base)?;
    let mut docs = Vec::new();
    if !fixes.is_empty() {
        let text = forjen_static::safe::read_text(&loaded.base, "fleet.toml", forjen_static::safe::MAX_FILE_BYTES)
            .ok_or("fleet.toml cannot be read: its paths cannot be fixed")?;
        let fixed = fix_paths(&text, fixes)?;
        forjen_contract::fleet::Fleet::from_toml(&fixed).map_err(|e| format!("fleet.toml after the fix: {e}"))?;
        docs.push(("fleet.toml".to_string(), fixed));
    }
    let ours = |path: &str| lock.as_ref().is_some_and(|l| l.files.iter().any(|m| m.path == path));
    // A document that is there and that FORJEN does not own was handed to the person (an import edited it,
    // or it was theirs before): it is not refreshed. One FORJEN owns and a person edited is kept and said.
    // `update` refreshes the templates `harness.lock` records; creating them is `init`'s job, so a root
    // that `init` did not write (its pack built elsewhere and installed with `pack add`) gets none.
    let mut desired: Vec<Item> = scaffold::items(&named, &named.manifest.integrations)
        .into_iter()
        .filter(|i| !docs.iter().any(|(d, _)| *d == i.path) && ours(&i.path))
        .collect();
    let except: BTreeSet<String> = desired.iter().map(|i| i.path.clone()).chain(docs.iter().map(|(d, _)| d.clone())).collect();
    desired.extend(import::carried(&loaded.base, lock.as_ref(), &except));
    let planner = Planner { root: &loaded.base, lock: lock.as_ref(), mode: Mode::Versioned, tracked: &|_| false, pending: Default::default() };
    Ok(Template { plan: planner.plan(&desired), docs, lock })
}

/// Carries the template plan out under the harness root's own turn and journal, which `forjen rollback`
/// reads there. What it kept was said in the plan.
fn write_template(dir: &Path, template: &Template) -> Result<(), String> {
    let ctx = Ctx::locate(dir)?;
    let _turn = harness::turn(&ctx)?;
    let journal = ctx.repo_state().join("journal").join(&forjen_static::packs::sha256_hex(dir.to_string_lossy().as_bytes())[..12]);
    let lock = scaffold::lock_for(template.lock.as_ref());
    crate::materialize::apply_as(dir, &template.plan, lock, (&template.docs, scaffold::LOCK), &journal, "harness update").map(|_| ())
}

fn show_template(base: &Path, template: &Template, fixes: &[(String, String)]) {
    let own = |path: &str| template.docs.iter().any(|(d, _)| d == path);
    for step in template.plan.steps.iter().filter(|s| !own(&s.path)) {
        match &step.action {
            Action::Create => println!("  template   create {}", step.path),
            Action::Update => println!("  template   update {}", step.path),
            Action::Adopt => println!("  template   adopt {}", step.path),
            Action::Remove => println!("  template   remove {}", step.path),
            Action::Keep(why) => println!("  kept       {}: {why}", step.path),
            Action::Unchanged => {}
        }
    }
    for (from, to) in fixes {
        println!("  path fix   fleet.toml: {from} -> {to} ({})", base.join(to).display());
    }
}

// --- the packs ---------------------------------------------------------------------------------------------

enum PackDo {
    Install,
    Current,
    /// An older source, or other contents under the installed version: left uninstalled and said. It is a
    /// person's to decide, so it counts as a problem (exit 1), but the repositories keep the installed pack.
    Kept(String),
    /// Contents a person rolled back from on this machine: not installed again, and not a failure.
    Held(String),
    Failed(String),
}

struct PackPlan {
    /// The directory's name under `packs/`.
    shown: String,
    name: String,
    version: String,
    /// The files that were judged: what is installed, and nothing read later.
    files: std::collections::BTreeMap<String, String>,
    doing: PackDo,
}

/// The pack sources under `packs/` of the harness root and what installing each would do.
fn pack_plans(loaded: &Loaded) -> Vec<PackPlan> {
    let org = loaded.manifest.org.as_str();
    if loaded.base.join("packs").symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        let why = "packs/ is a symbolic link: FORJEN follows no links, so no pack of it is read or installed".to_string();
        let doing = PackDo::Failed(why);
        return vec![PackPlan { shown: String::new(), name: String::new(), version: String::new(), files: Default::default(), doing }];
    }
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(loaded.base.join("packs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .map(|dir| {
            let shown = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let failed = |why: String| PackPlan {
                shown: shown.clone(),
                name: shown.clone(),
                version: String::new(),
                files: Default::default(),
                doing: PackDo::Failed(why),
            };
            let files = match pack::source::read(&dir) {
                Ok(files) => files,
                Err(why) => return failed(why),
            };
            let manifest = match pack::validate_form(&files) {
                Ok(manifest) => manifest,
                Err(why) => return failed(why),
            };
            if !report::in_namespace(org, &manifest.name) {
                return failed(format!("the pack {:?} is outside the namespace of {org} (its packs are named {org} or {org}-…)", manifest.name));
            }
            let doing = judge_pack(&manifest.name, &manifest.version, &files);
            // Only what would be installed is judged for emptiness: an older source is kept apart already.
            let installed = matches!(doing, PackDo::Install).then(|| pack::installed(&manifest.name).ok()).flatten();
            if let Some(why) = installed.and_then(|now| emptied(&shown, &manifest.name, &files, &now)) {
                return failed(why);
            }
            PackPlan { shown, name: manifest.name, version: manifest.version, files, doing }
        })
        .collect()
}

/// The numeric `major.minor.patch` of a version; a pre-release or build suffix is ignored.
fn core_version(version: &str) -> Option<[u64; 3]> {
    let core = version.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

/// What installing this source would do, given what is installed. A source older than the installed
/// version, or with the installed version and other contents, is never installed: going back is
/// `forjen pack rollback`, and a version never names other contents.
fn judge_pack(name: &str, version: &str, files: &std::collections::BTreeMap<String, String>) -> PackDo {
    let Ok(current) = pack::installed(name) else {
        return PackDo::Install;
    };
    if current.is_empty() || pack::history::identity(&current) == pack::history::identity(files) {
        return if current.is_empty() { PackDo::Install } else { PackDo::Current };
    }
    let has = pack::history::version_of(&current);
    let back = format!("to go back use `forjen pack rollback {name}`");
    if has == version {
        return PackDo::Kept(format!(
            "is {version} with other contents than the installed {name} {has}: not installed; give the new contents a new version"
        ));
    }
    match (core_version(version), core_version(&has)) {
        (Some(source), Some(installed)) if source < installed => {
            PackDo::Kept(format!("is {version}, the installed {name} is {has}: not installed; {back}"))
        }
        // Only a source that would move the pack forward can be one a person went back from.
        _ => match pack::history::rolled_back_from(name, &pack::history::identity(files)) {
            Some(at) => PackDo::Held(format!(
                "is {version}, which was rolled back from on {at}: the installed {name} {has} stays; a new version installs, \
                 or `forjen pack add <this directory>` takes {version} back"
            )),
            None => PackDo::Install,
        },
    }
}

/// Why a pack source with no item may not replace an installed pack that has some: installing it would take
/// every file the pack gave out of every repository. `None` when it may.
fn emptied(
    shown: &str,
    name: &str,
    source: &std::collections::BTreeMap<String, String>,
    installed: &std::collections::BTreeMap<String, String>,
) -> Option<String> {
    let items = |files: &std::collections::BTreeMap<String, String>| files.keys().filter(|p| pack::items::agent_file(p).is_some()).count();
    let held = items(installed);
    (items(source) == 0 && held > 0).then(|| {
        format!(
            "packs/{shown} holds no skill, rule or command, and the installed pack {name} holds {held} file(s) of them: installing it would remove them \
             from every repository, so it was not installed. Put the pack's items in packs/{shown}, or remove packs/{shown} if the pack is built elsewhere"
        )
    })
}

// --- the repositories --------------------------------------------------------------------------------------

struct Adoption {
    mode: Mode,
    packs: Vec<String>,
    tags: Vec<String>,
    /// `[policy] hooks`: the adopted profile says it.
    hooks: Option<bool>,
}

/// The local profile of a repository whose fleet entry says `adopt = "local"`, restated with the tags and
/// packs the fleet gives it. There the fleet is where a person declares them, and the profile outside the
/// repository is FORJEN's copy, written by the `forjen init` that adopted it: keeping it in step is the
/// update's job, not a person's. Only a profile FORJEN wrote, by the hash it recorded (`PROFILE_HASH`), is
/// restated: one a person edited since, or one the repository holds (`forjen.toml`), is left to them.
struct Restate {
    /// The profile as it was read; it is written only if it is still that when the turn is taken.
    was: String,
    now: String,
    said: Vec<String>,
}

enum Do {
    Current,
    /// Not installed and not asked to be: nothing is done, and it is not a failure.
    Skip(String),
    /// Its profile disagrees with the fleet or names another organization: the repository's policy, left to a person.
    Left(String),
    Failed(String),
    Adopt(Adoption),
    Restate(Restate),
    Update(Vec<String>),
}

struct RepoPlan {
    path: String,
    doing: Do,
    kept: Vec<String>,
    /// A local profile that agrees with its `adopt = "local"` entry and that FORJEN has no record of writing,
    /// as it was judged: its hash is recorded, once and only if it is still this text, so that the fleet can
    /// restate it later.
    claim: Option<String>,
}

/// The profile of a repository: absent, or present and read. A profile that is there and cannot be read is
/// an error, not an absence.
fn profile_of(ctx: &Ctx) -> Result<Option<forjen_contract::profile::Profile>, String> {
    let theirs = ctx.root.join(forjen_static::policy_delta::PROFILE_FILE);
    for path in [theirs, ctx.local_profile_path()] {
        if path.symlink_metadata().is_ok()
            && let Err(e) = std::fs::read_to_string(&path)
        {
            return Err(format!("its profile cannot be read: {}: {e}", path.display()));
        }
    }
    ctx.profile().map_err(|why| format!("its profile cannot be read: {why}"))
}

/// `pending` names the packs this update installs before it comes to the repositories.
fn plan_repo(loaded: &Loaded, at: &Located, worktrees: bool, pending: &[String], src: &Source) -> RepoPlan {
    let mut plan = RepoPlan { path: at.entry.path.clone(), doing: Do::Current, kept: Vec::new(), claim: None };
    match decide(loaded, at, worktrees, pending, src) {
        Ok((doing, kept, claim)) => (plan.doing, plan.kept, plan.claim) = (doing, kept, claim),
        Err(why) => plan.doing = Do::Failed(why),
    }
    plan
}

/// What the fleet entry says to do when FORJEN is not installed in the repository.
fn unprofiled(entry: &forjen_contract::fleet::FleetRepo, org: &str, hooks: Option<bool>) -> Do {
    match entry.adopt.as_deref() {
        Some(how) => Do::Adopt(Adoption {
            mode: if how == "local" { Mode::Local } else { Mode::Versioned },
            packs: entry.packs.clone().unwrap_or_else(|| vec![org.to_string()]),
            tags: entry.tags.clone().unwrap_or_default(),
            hooks,
        }),
        None => Do::Skip("FORJEN is not installed there and its fleet entry has no `adopt`".into()),
    }
}

/// Where FORJEN records the local profile it last wrote, beside it in the repository's state: one line with
/// the hash of each text it wrote (two only while a restate is under way, so that a run stopped between its
/// writes leaves a profile that is still FORJEN's) and, when the harness root is a git repository,
/// `fleet <commit>`: the commit of the checkout of the harness whose fleet.toml it followed.
const PROFILE_HASH: &str = "profile.sha256";

struct Record {
    written: Vec<String>,
    fleet: Option<String>,
}

fn record_of(ctx: &Ctx) -> Option<Record> {
    let text = std::fs::read_to_string(ctx.repo_state().join(PROFILE_HASH)).ok()?;
    let fleet = text.lines().find_map(|l| l.strip_prefix("fleet ")).map(|c| c.trim().to_string());
    Some(Record { written: text.lines().filter(|l| !l.starts_with("fleet ")).map(|l| l.trim().to_string()).collect(), fleet })
}

fn sha(text: &str) -> String {
    forjen_static::packs::sha256_hex(text.as_bytes())
}

/// Whether the local profile is one FORJEN wrote: its hash is recorded. `None` when nothing was recorded (a
/// profile adopted before this record existed, or written by someone else).
fn written_by_forjen(ctx: &Ctx, text: &str) -> Option<bool> {
    Some(record_of(ctx)?.written.contains(&sha(text)))
}

/// Records `texts` as the local profiles FORJEN wrote, following the harness at commit `fleet`. Called with
/// the repository's turn held.
fn record_profile(ctx: &Ctx, texts: &[&str], fleet: Option<&str>) -> Result<(), String> {
    let mut record: String = texts.iter().map(|t| format!("{}\n", sha(t))).collect();
    if let Some(commit) = fleet {
        record.push_str(&format!("fleet {commit}\n"));
    }
    crate::materialize::write_atomic(&ctx.repo_state().join(PROFILE_HASH), record.as_bytes())
}

/// The commit the checkout of the harness root is at, when it is a git repository with one.
fn fleet_commit(base: &Path) -> Option<String> {
    Ctx::locate(base).ok()?.repo?.head()
}

/// The checkout of the harness this run follows: its root, the text of its fleet.toml when the run began,
/// and the commit it is at (`None`: not a git checkout with a commit). The commit is read only when a guard
/// needs it, so that a run with nothing to do starts no git process; under each repository's turn the
/// checkout must still be at that commit with that fleet.toml.
struct Source<'a> {
    base: &'a Path,
    fleet: std::cell::RefCell<Option<String>>,
    head: std::cell::OnceCell<Option<String>>,
}

impl Source<'_> {
    fn head(&self) -> Option<&str> {
        self.head.get_or_init(|| fleet_commit(self.base)).as_deref()
    }
}

/// Why this checkout of the harness may not change a profile: the commit of the harness the profile was last
/// set from is not in this checkout's history, so this fleet.toml is older than, or apart from, the one that
/// set it, or there is no history to tell. Git decides it; FORJEN keeps no version of its own. `None` when it
/// may, or when no commit was recorded.
fn older_checkout(ctx: &Ctx, src: &Source) -> Option<String> {
    let recorded = record_of(ctx)?.fleet?;
    let short = |c: &str| c.chars().take(12).collect::<String>();
    let record = ctx.repo_state().join(PROFILE_HASH);
    let commit = (4..=64).contains(&recorded.len()) && recorded.chars().all(|c| c.is_ascii_hexdigit());
    let repo = src.head().and_then(|_| Ctx::locate(src.base).ok()).and_then(|harness| harness.repo);
    let contains =
        commit && src.head().zip(repo.as_ref()).is_some_and(|(head, repo)| repo.merge_base(&recorded, head).as_deref() == Some(recorded.as_str()));
    if contains {
        return None;
    }
    let this = src.head().map_or_else(|| "which is not a git checkout with a commit".to_string(), |head| format!("({})", short(head)));
    let remedy = if repo.as_ref().is_some_and(|r| r.is_shallow()) {
        "This checkout is shallow: `git fetch --unshallow` there, and rerun"
    } else {
        "Run the update from a checkout that holds that commit (git pull), or revert there"
    };
    Some(format!(
        "its local profile was set from commit {} of the harness, which this checkout {this} does not contain: an older or other \
         checkout does not change it. {remedy}. If the harness's history was rewritten and that commit is gone for good, remove {} \
         and the next update records the profile again once it agrees with its entry",
        short(&recorded),
        record.display()
    ))
}

/// Under the repository's turn, before its profile or its record is written: the judgment of the plan still
/// holds. The harness checkout is at the commit and holds the fleet.toml the run planned on, and that commit
/// contains the one recorded with the profile (another run may have recorded a newer one meanwhile).
fn source_holds(ctx: &Ctx, src: &Source) -> Result<(), String> {
    let fleet = std::fs::read_to_string(src.base.join("fleet.toml")).ok();
    if fleet_commit(src.base).as_deref() != src.head() || fleet != *src.fleet.borrow() {
        return Err("the checkout of the harness or its fleet.toml changed while this update ran: nothing was changed here; rerun it".into());
    }
    older_checkout(ctx, src).map_or(Ok(()), Err)
}

/// The text of the local profile when the fleet may own it: the entry says `adopt = "local"` and the
/// repository holds no profile of its own.
fn fleet_owned(ctx: &Ctx, entry: &forjen_contract::fleet::FleetRepo) -> Option<String> {
    if entry.adopt.as_deref() != Some("local") || ctx.root.join(forjen_static::policy_delta::PROFILE_FILE).symlink_metadata().is_ok() {
        return None;
    }
    std::fs::read_to_string(ctx.local_profile_path()).ok()
}

/// What to do in one repository, the files of it that are kept as a person left them, and whether its
/// local profile is to be recorded as FORJEN's. An `Err` is a repository that cannot be judged.
fn decide(loaded: &Loaded, at: &Located, worktrees: bool, pending: &[String], src: &Source) -> Result<(Do, Vec<String>, Option<String>), String> {
    if let At::Lost(why) = &at.at {
        return Err(why.clone());
    }
    if let At::Absent(why) = &at.at {
        return Ok((Do::Skip(why.clone()), Vec::new(), None));
    }
    let org = loaded.manifest.org.as_str();
    let ctx = Ctx::locate(&at.dir)?;
    let Some(profile) = profile_of(&ctx)? else {
        return Ok((unprofiled(at.entry, org, loaded.manifest.policy.hooks), Vec::new(), None));
    };
    if let Some(theirs) = profile.harness.org.as_deref().filter(|theirs| *theirs != org) {
        return Ok((Do::Left(format!("its profile names the organization {theirs}, not {org}: left alone")), Vec::new(), None));
    }
    if profile.harness.org.is_none() {
        return Ok((Do::Left(report::missing_org(org)), Vec::new(), None));
    }
    let owned = fleet_owned(&ctx, at.entry);
    let agrees = crate::fleet::disagreements(at.entry, &profile).is_empty();
    let status = crate::fleet::status_at(&at.dir, at.entry);
    let kept = status.kept.clone();
    if let Some(text) = owned.as_deref().filter(|_| !agrees) {
        let doing = match written_by_forjen(&ctx, text) {
            Some(true) => match older_checkout(&ctx, src) {
                Some(why) => Do::Left(why),
                None => restate(&ctx, at.entry, &profile, text, pending).unwrap_or_else(Do::Left),
            },
            _ => Do::Left(format!(
                "{}; its local profile is not the one FORJEN last wrote, so it is not restated: a person's edit wins. \
                 Make its tags and packs say what the entry says, and the next update keeps it in step again",
                crate::fleet::disagreements(at.entry, &profile).join("; ")
            )),
        };
        return Ok((doing, kept, None));
    }
    // A profile that agrees with its entry and that FORJEN did not last write (adopted by other tooling, or
    // edited by a person since) is recorded: what the fleet restates from then on is that text. Not from an
    // older checkout, whose commit would let it restate the profile later.
    let claim = owned.filter(|text| written_by_forjen(&ctx, text) != Some(true)).filter(|_| older_checkout(&ctx, src).is_none());
    Ok((judge(status, &ctx, at, (worktrees, !pending.is_empty())), kept, claim))
}

/// The local profile restated with the fleet's tags and packs. `Err` says why it cannot be: the repository
/// is then left to a person, as it was before.
fn restate(
    ctx: &Ctx,
    entry: &forjen_contract::fleet::FleetRepo,
    profile: &forjen_contract::profile::Profile,
    was: &str,
    pending: &[String],
) -> Result<Do, String> {
    let path = ctx.local_profile_path();
    let mut wanted = profile.clone();
    let mut said = Vec::new();
    let tags = entry.tags.as_ref().filter(|t| **t != profile.harness.tags);
    if let Some(tags) = tags {
        said.push(format!("tags {:?} -> {tags:?}", profile.harness.tags));
        wanted.harness.tags = tags.clone();
    }
    // `core` is FORJEN's own pack: the profile keeps it where it had it.
    let packs = entry.packs.as_ref().map(|packs| {
        let mut packs: Vec<String> = packs.iter().filter(|p| p.as_str() != "core").cloned().collect();
        if profile.harness.packs.iter().chain(entry.packs.iter().flatten()).any(|p| p == "core") {
            packs.insert(0, "core".into());
        }
        packs
    });
    let packs = packs.filter(|packs| *packs != profile.harness.packs);
    if let Some(packs) = &packs {
        said.push(format!("packs {:?} -> {packs:?}", profile.harness.packs));
        wanted.harness.packs = packs.clone();
    }
    // A pack this machine does not hold, and that this update does not install, would leave the repository
    // unusable: judged here, so that the plan says what the run would do.
    let held: Vec<String> = wanted.harness.packs.iter().filter(|p| !pending.contains(p)).cloned().collect();
    if let Err(why) = crate::commands::locked_packs(&held) {
        return Err(format!("the fleet gives it packs this machine cannot use ({why}): its profile is not restated"));
    }
    let now = restated(was, tags.map(Vec::as_slice), packs.as_deref()).map_err(|why| format!("{}: {why}", path.display()))?;
    // Only the two lists change: anything else in the profile coming out different is refused.
    let read = forjen_contract::profile::Profile::from_toml(&now).map_err(|e| format!("{}: restated, it does not read: {e}", path.display()))?;
    if read != wanted {
        return Err(format!("{}: its tags and packs cannot be restated without changing something else", path.display()));
    }
    Ok(Do::Restate(Restate { was: was.to_string(), now, said }))
}

/// One `key = [..]` line of a list.
fn list_line(key: &str, list: &[String]) -> String {
    format!("{key} = {}\n", toml::Value::Array(list.iter().cloned().map(toml::Value::String).collect()))
}

/// The key a line of a TOML table sets, if it is `tags` or `packs`.
fn list_key(raw: &str) -> Option<&'static str> {
    match raw.split('=').next().unwrap_or("").trim() {
        "tags" => Some("tags"),
        "packs" => Some("packs"),
        _ => None,
    }
}

/// The profile's text with the `tags` and `packs` of its `[harness]` table set where given, every other line
/// as it was. A key the table leaves to its default is written at its end. A list written over several lines
/// is not restated: that profile is not one FORJEN wrote.
fn restated(text: &str, tags: Option<&[String]>, packs: Option<&[String]>) -> Result<String, String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let header = |raw: &str| raw.trim().starts_with('[');
    let start = lines
        .iter()
        .position(|raw| header(raw) && raw.trim().split('#').next().unwrap_or("").trim() == "[harness]")
        .ok_or("it has no [harness] table")?;
    let end = lines[start + 1..].iter().position(|raw| header(raw)).map_or(lines.len(), |at| start + 1 + at);
    let wanted = |key: &str| if key == "tags" { tags } else { packs };
    let mut table = String::new();
    let mut written = BTreeSet::new();
    for raw in &lines[start + 1..end] {
        let Some((key, list)) = list_key(raw).and_then(|key| Some((key, wanted(key)?))) else {
            table.push_str(raw);
            continue;
        };
        if !raw.contains(']') {
            return Err(format!("its `{key}` is written over several lines"));
        }
        table.push_str(&raw[..raw.len() - raw.trim_start().len()]);
        table.push_str(&list_line(key, list));
        written.insert(key);
    }
    if !table.is_empty() && !table.ends_with('\n') {
        table.push('\n');
    }
    for key in ["packs", "tags"].into_iter().filter(|key| !written.contains(key)) {
        if let Some(list) = wanted(key) {
            table.push_str(&list_line(key, list));
        }
    }
    Ok([lines[..=start].concat(), table, lines[end..].concat()].concat())
}

fn judge(status: forjen_contract::fleet::RepoReport, ctx: &Ctx, at: &Located, (worktrees, packs_pending): (bool, bool)) -> Do {
    match status.state {
        FleetState::Unable if packs_pending && status.problems.iter().any(|p| p.contains("no pack named")) => {
            Do::Update(vec!["(judged once the packs are installed)".into()])
        }
        FleetState::Unable => Do::Failed(status.problems.join("; ")),
        _ if !status.problems.is_empty() => Do::Left(status.problems.join("; ")),
        FleetState::Drift if status.changes.is_empty() => Do::Update(vec!["packs of another version".into()]),
        FleetState::Drift => Do::Update(status.changes),
        FleetState::Current if worktrees && lagging_trees(ctx, at) => Do::Update(vec!["its other working trees".into()]),
        FleetState::Current => Do::Current,
    }
}

/// Whether a working tree of the repository other than this one is behind.
fn lagging_trees(ctx: &Ctx, at: &Located) -> bool {
    let Some(repo) = ctx.repo.as_ref() else {
        return false;
    };
    repo.worktrees().into_iter().filter(|tree| tree.canonicalize().ok().as_deref() != Some(ctx.root.as_path())).any(|tree| {
        // A tree with no profile is skipped by the update too.
        Ctx::locate(&tree).is_ok_and(|here| here.profile().ok().flatten().is_some())
            && crate::fleet::status_at(&tree, at.entry).state != FleetState::Current
    })
}

fn show_repo(plan: &RepoPlan) {
    match &plan.doing {
        Do::Current => {}
        Do::Skip(why) => println!("  skip       {}: {why}", plan.path),
        Do::Left(why) => println!("  left       {}: {why}", plan.path),
        Do::Failed(why) => println!("  failed     {}: {why}", plan.path),
        Do::Restate(r) => {
            println!("  profile    {}: {} (its fleet entry says adopt = \"local\"), then brought up to date", plan.path, r.said.join("; "));
        }
        Do::Adopt(a) => {
            let mode = if a.mode == Mode::Local { "local" } else { "versioned" };
            let hooks = if a.hooks == Some(false) { ", hooks = false" } else { "" };
            println!("  adopt      {}: forjen init --mode {mode} (packs {:?}, tags {:?}{hooks})", plan.path, a.packs, a.tags);
        }
        Do::Update(changes) => {
            println!("  fleet      {}", plan.path);
            for change in changes {
                println!("               {change}");
            }
        }
    }
    for kept in &plan.kept {
        println!("  kept       {}: {kept}", plan.path);
    }
    if plan.claim.is_some() {
        println!("  profile    {}: recorded as the one its fleet entry (adopt = \"local\") keeps in step", plan.path);
    }
}

fn adopt(ctx: &Ctx, a: &Adoption, org: &str, src: &Source) -> Result<(), String> {
    let _turn = harness::turn(ctx)?;
    source_holds(ctx, src)?;
    let report = crate::commands::diagnose(ctx, &a.packs, false)?;
    let enrol = Enrol { packs: a.packs.clone(), tags: a.tags.clone(), org: Some(org.to_string()), hooks: a.hooks };
    harness::Apply { ctx, dry_run: false, yes: true }.init(&report, Some(a.mode), None, enrol)?;
    if a.mode != Mode::Local {
        return Ok(());
    }
    let path = ctx.local_profile_path();
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    record_profile(ctx, &[&text], src.head())
}

/// Writes the restated profile under the repository's turn, if it is still what was planned on, and brings
/// the repository up to date with it. If that fails, the profile it had is put back and its working trees
/// are brought back in step with it, as far as they can be.
///
/// The record names both texts before the profile changes and only the one it settles on after, each write
/// under the turn: wherever a run stops, the profile on disk is one FORJEN recorded, and the next run
/// converges from it.
fn restate_profile(ctx: &Ctx, r: &Restate, worktrees: bool, src: &Source) -> Result<(), String> {
    let path = ctx.local_profile_path();
    // Returns the commit the record named before, read under the same turn.
    let swap = |from: &str, to: &str, fleet: Option<&str>, judged: Option<&Source>| -> Result<Option<String>, String> {
        let _turn = harness::turn(ctx)?;
        let is = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if is != from {
            return Err(format!("{} changed while this update ran: left as it is; rerun it", path.display()));
        }
        if let Some(src) = judged {
            source_holds(ctx, src)?;
        }
        let previous = record_of(ctx).and_then(|rec| rec.fleet);
        record_profile(ctx, &[from, to], fleet)?;
        crate::materialize::write_atomic(&path, to.as_bytes())?;
        Ok(previous)
    };
    let settle = |text: &str, fleet: Option<&str>| -> Result<(), String> {
        let _turn = harness::turn(ctx)?;
        match std::fs::read_to_string(&path) {
            Ok(is) if is == text => record_profile(ctx, &[text], fleet),
            _ => Ok(()),
        }
    };
    let previous = swap(&r.was, &r.now, src.head(), Some(src))?;
    println!("  profile    {}", r.said.join("; "));
    if let Err(why) = bring_up_to_date(ctx, worktrees) {
        if let Err(back) = swap(&r.now, &r.was, previous.as_deref(), None) {
            return Err(format!("{why}; putting its profile back failed: {back}"));
        }
        let back = match bring_up_to_date(ctx, worktrees) {
            Ok(()) => "its profile and its working trees were put back as they were".to_string(),
            Err(again) => format!("its profile was put back as it was; bringing its working trees back failed too: {again}"),
        };
        settle(&r.was, previous.as_deref())?;
        return Err(format!("{why}; {back}"));
    }
    settle(&r.now, src.head())
}

fn bring_up_to_date(ctx: &Ctx, worktrees: bool) -> Result<(), String> {
    let _turn = harness::turn(ctx)?;
    if worktrees { harness::update_worktrees(ctx, false, true) } else { harness::Apply { ctx, dry_run: false, yes: true }.update() }
}

// --- the command -------------------------------------------------------------------------------------------

/// What each moved repository's path becomes in fleet.toml.
fn path_fixes(loaded: &Loaded, located: &[Located]) -> Vec<(String, String)> {
    located
        .iter()
        .filter(|at| matches!(at.at, At::Moved))
        .map(|at| {
            let dir = at.dir.canonicalize().unwrap_or_else(|_| at.dir.clone());
            (at.entry.path.clone(), import::relative(&loaded.base, &dir))
        })
        .collect()
}

/// Everything `update` would do, judged once.
struct Plans {
    template: Template,
    fixes: Vec<(String, String)>,
    template_changes: bool,
    packs: Vec<PackPlan>,
    repos: Vec<RepoPlan>,
    /// Inventories that differ from the last one recorded.
    inventories: Vec<inventory::Pending>,
}

impl Plans {
    fn packs_pending(&self) -> bool {
        self.packs.iter().any(|p| matches!(p.doing, PackDo::Install))
    }

    /// Something FORJEN can write.
    fn writes(&self) -> bool {
        self.template_changes
            || self.packs_pending()
            || self.repos.iter().any(|r| r.claim.is_some() || matches!(r.doing, Do::Adopt(_) | Do::Restate(_) | Do::Update(_)))
            || !self.inventories.is_empty()
    }

    /// What FORJEN cannot do alone: a pack or a repository that is unusable, or that is a person's to decide.
    fn problems(&self) -> Vec<String> {
        let repos = self.repos.iter().filter_map(|r| match &r.doing {
            Do::Failed(why) | Do::Left(why) => Some(format!("{}: {why}", r.path)),
            _ => None,
        });
        self.packs.iter().filter_map(failed_pack).chain(repos).collect()
    }

    fn show(&self, loaded: &Loaded) {
        println!("Harness root {}:", loaded.base.display());
        show_template(&loaded.base, &self.template, &self.fixes);
        for pack in &self.packs {
            match &pack.doing {
                PackDo::Install => println!("  pack       install {} {} into the namespace of {}", pack.name, pack.version, loaded.manifest.org),
                PackDo::Kept(why) => println!("  kept       packs/{}: {why}", pack.name),
                PackDo::Held(why) => println!("  held       packs/{}: {why}", pack.name),
                PackDo::Failed(why) => println!("  failed     packs/{}: {why}", pack.name),
                PackDo::Current => {}
            }
        }
        self.repos.iter().for_each(show_repo);
        inventory::show_pending(&self.inventories);
    }
}

fn plans(loaded: &Loaded, located: &[Located], args: &Args, src: &Source) -> Result<Plans, String> {
    let fixes = path_fixes(loaded, located);
    let template = template(loaded, &fixes)?;
    let packs = pack_plans(loaded);
    let pending: Vec<String> = packs.iter().filter(|p| matches!(p.doing, PackDo::Install)).map(|p| p.name.clone()).collect();
    let repos = located.iter().map(|at| plan_repo(loaded, at, args.worktrees, &pending, src)).collect();
    let template_changes = import::changed(&template.plan, &template.docs);
    let inventories = inventory::pending(&found(located))?;
    Ok(Plans { template, fixes, template_changes, packs, repos, inventories })
}

/// The repositories of the fleet that were found, by their fleet path.
fn found<'a>(located: &'a [Located]) -> Vec<(String, &'a Path)> {
    located.iter().filter(|at| !matches!(at.at, At::Lost(_) | At::Absent(_))).map(|at| (at.entry.path.clone(), at.dir.as_path())).collect()
}

/// Records the inventories that changed, read again now that the packs and the repositories are up to
/// date, under the harness root's turn.
fn record_inventories(loaded: &Loaded, located: &[Located]) -> Result<(), String> {
    let pending = inventory::pending(&found(located))?;
    if pending.is_empty() {
        return Ok(());
    }
    let _turn = harness::turn(&Ctx::locate(&loaded.base)?)?;
    inventory::record(&pending)
}

pub fn run(args: &Args) -> Result<i32, String> {
    // Before it is parsed: what the run plans on is this text, and it is checked again before any write.
    let fleet = std::fs::read_to_string(args.dir.join("fleet.toml")).ok();
    let loaded = report::load(args.dir)?;
    let org = loaded.manifest.org.clone();
    if context::organization() != Some(org.as_str()) {
        return Err(format!("this is not the harness root of {org}: run `forjen harness update` in the directory that holds its harness.toml"));
    }
    let located = report::locate_all(&loaded, args.roots);
    let src = Source { base: &loaded.base, fleet: std::cell::RefCell::new(fleet), head: std::cell::OnceCell::new() };
    let plans = plans(&loaded, &located, args, &src)?;
    plans.show(&loaded);
    let problems = plans.problems();
    if !plans.writes() && problems.is_empty() {
        println!("Nothing to do.");
        return Ok(exit::PASS);
    }
    if args.dry_run {
        println!("Dry run: nothing was changed.");
        return Ok(if problems.is_empty() { exit::PASS } else { exit::FAIL });
    }
    // Only what needs a person: there is nothing to apply.
    if !plans.writes() {
        return finish(problems);
    }
    if !harness::confirm("Apply?", args.yes)? {
        println!("Nothing was changed.");
        return Ok(exit::PASS);
    }
    let failures = apply(&loaded, &located, &plans, (args, &src));
    println!("\nUpdated. Nothing was committed, pushed or fetched. To undo the harness root: forjen rollback; a repository: forjen rollback there");
    finish(failures)
}

/// Carries the plans out: the harness root, the packs, then each repository in its own turn. What fails is
/// said and returned; the rest goes on.
fn apply(loaded: &Loaded, located: &[Located], plans: &Plans, (args, src): (&Args, &Source)) -> Vec<String> {
    let mut failures: Vec<String> = plans.packs.iter().filter_map(failed_pack).collect();
    if plans.template_changes {
        match write_template(&loaded.base, &plans.template) {
            // The paths of moved repositories were fixed in it: that is the fleet.toml the rest follows.
            Ok(()) => *src.fleet.borrow_mut() = std::fs::read_to_string(loaded.base.join("fleet.toml")).ok(),
            Err(why) => {
                println!("  failed     harness root: {why}");
                failures.push(format!("the harness root: {why}"));
            }
        }
    }
    for pack in plans.packs.iter().filter(|p| matches!(p.doing, PackDo::Install)) {
        if let Err(why) = install_planned(pack) {
            println!("  failed     packs/{}: {why}", pack.name);
            failures.push(format!("pack {}: {why}", pack.name));
        }
    }
    // Judged again: the packs are on this machine now.
    for at in located {
        let now = plan_repo(loaded, at, args.worktrees, &[], src);
        println!("== {}", now.path);
        let done = carry_out(&now, at, &loaded.manifest.org, (args.worktrees, src)).and_then(|()| claim(&now, at, src));
        if let Err(why) = done {
            println!("  not updated: {why}");
            failures.push(format!("{}: {why}", now.path));
        }
    }
    if let Err(why) = record_inventories(loaded, located) {
        println!("  failed     inventory: {why}");
        failures.push(format!("the inventory: {why}"));
    }
    failures
}

fn carry_out(now: &RepoPlan, at: &Located, org: &str, (worktrees, src): (bool, &Source)) -> Result<(), String> {
    match &now.doing {
        Do::Adopt(a) => adopt(&Ctx::locate(&at.dir)?, a, org, src),
        Do::Restate(r) => restate_profile(&Ctx::locate(&at.dir)?, r, worktrees, src),
        Do::Update(_) => bring_up_to_date(&Ctx::locate(&at.dir)?, worktrees),
        Do::Failed(why) => Err(why.clone()),
        Do::Left(why) => Err(format!("left to a person: {why}")),
        Do::Skip(why) => {
            println!("  skipped: {why}");
            Ok(())
        }
        Do::Current => {
            println!("  nothing to change");
            Ok(())
        }
    }
}

/// Records a local profile its fleet entry keeps in step as FORJEN's, under the repository's turn, if it is
/// still the text that was judged: one a person changed meanwhile is theirs.
fn claim(now: &RepoPlan, at: &Located, src: &Source) -> Result<(), String> {
    let Some(judged) = now.claim.as_deref() else {
        return Ok(());
    };
    let ctx = Ctx::locate(&at.dir)?;
    let _turn = harness::turn(&ctx)?;
    let path = ctx.local_profile_path();
    if std::fs::read_to_string(&path).ok().as_deref() != Some(judged) {
        println!("  profile    {} changed while this update ran: not recorded as FORJEN's", path.display());
        return Ok(());
    }
    source_holds(&ctx, src)?;
    record_profile(&ctx, &[judged], src.head())?;
    println!("  profile    recorded as the one its fleet entry keeps in step");
    Ok(())
}

/// Installs the files the plan judged, judged again with the packs' turn held: another run may have installed
/// the pack while this one waited for it, and nothing read from the source after the plan is installed.
fn install_planned(plan: &PackPlan) -> Result<(), String> {
    let (_, installed) = pack::install_judged(&plan.files, || match judge_pack(&plan.name, &plan.version, &plan.files) {
        PackDo::Install => match pack::installed(&plan.name).ok().and_then(|now| emptied(&plan.shown, &plan.name, &plan.files, &now)) {
            Some(why) => Err(why),
            None => Ok(true),
        },
        PackDo::Current => Ok(false),
        PackDo::Held(why) => {
            println!("  held       packs/{}: {why}", plan.shown);
            Ok(false)
        }
        PackDo::Kept(why) | PackDo::Failed(why) => Err(format!("{why} (it changed while this update waited for its turn)")),
    })?;
    if installed {
        println!("  pack       installed {} {}", plan.name, plan.version);
    }
    Ok(())
}

fn failed_pack(pack: &PackPlan) -> Option<String> {
    match &pack.doing {
        PackDo::Failed(why) | PackDo::Kept(why) => Some(format!("packs/{}: {why}", pack.name)),
        _ => None,
    }
}

fn finish(mut failures: Vec<String>) -> Result<i32, String> {
    if failures.is_empty() {
        return Ok(exit::PASS);
    }
    failures.sort();
    failures.dedup();
    eprintln!("forjen: {} part(s) of the harness were not brought up to date; a rerun picks them up once the cause is removed:", failures.len());
    for failure in &failures {
        eprintln!("  {failure}");
    }
    Ok(exit::FAIL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_named_path_of_a_repo_table_changes() {
        let text = "schema = 1\n\n# keep\n[[repo]]\npath = \"../ws/a\"\nid = \"git:1\"\n\n[[repo]]\npath = \"../ws/b\"\npacks = [\"path\"]\n";
        let fixed = fix_paths(text, &[("../ws/a".into(), "../ws/c".into())]).unwrap();
        assert_eq!(fixed, text.replace("../ws/a", "../ws/c"));
        assert!(fix_paths(text, &[("../ws/zz".into(), "x".into())]).is_err());
        let commented = text.replace("[[repo]]\npath = \"../ws/a\"", "[[repo]] # the first\npath = \"../ws/a\"");
        let fixed = fix_paths(&commented, &[("../ws/a".into(), "../ws/c".into())]).unwrap();
        assert_eq!(fixed, commented.replace("../ws/a", "../ws/c"));
    }

    #[test]
    fn a_profile_is_restated_line_by_line_and_refused_when_it_cannot_be() {
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let text = "# mine\nschema = 1\n\n[harness]\nmode = \"local\"\npacks = [\"core\", \"a\"]\ntags = [\"x\"] # kept\n\n[[check]]\nname = \"t\"\n";
        let out = restated(text, Some(&list(&["y"])), Some(&list(&["core", "b"]))).unwrap();
        assert_eq!(out, text.replace("[\"core\", \"a\"]", "[\"core\", \"b\"]").replace("tags = [\"x\"] # kept", "tags = [\"y\"]"));
        // A key the profile left to its default is written at the end of [harness].
        let bare = "schema = 1\n[harness]\nmode = \"local\"\n[[check]]\nname = \"t\"\n";
        let out = restated(bare, Some(&list(&["y"])), Some(&list(&["core"]))).unwrap();
        assert_eq!(out, "schema = 1\n[harness]\nmode = \"local\"\npacks = [\"core\"]\ntags = [\"y\"]\n[[check]]\nname = \"t\"\n");
        assert!(restated("schema = 1\n[harness]\ntags = [\n  \"x\",\n]\n", Some(&list(&["y"])), None).is_err());
        assert!(restated("schema = 1\n", Some(&list(&["y"])), None).is_err());
        // A list that does not change is not rewritten: its comment and line ending stay.
        let crlf = "[harness]\r\npacks = [\"core\"] # mine\r\ntags = [\"x\"]\r\n";
        assert_eq!(restated(crlf, Some(&list(&["y"])), None).unwrap(), "[harness]\r\npacks = [\"core\"] # mine\r\ntags = [\"y\"]\n");
    }
}
