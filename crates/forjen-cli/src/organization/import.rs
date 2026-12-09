//! `forjen harness import ROOT`: the repositories under ROOT join fleet.toml, and the `portable` skills,
//! rules and commands of their legacy harnesses are copied into the organization's pack source.
//!
//! It reads the repositories and never writes to them. Copies that are identical merge into one entry
//! whose `consumers` name every repository that held it; a name two repositories hold with different
//! content is a conflict that stays out of the pack until a `[[resolution]]` decides it (D6). `adapter`,
//! `repo-specific` and `secret-bearing` files are never copied (D5).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use forjen_contract::exit;
use forjen_contract::fleet::Fleet;
use forjen_contract::harness::{DiscoveredRepo, DiscoveryState, HarnessDiscovery, HarnessManifest, KnowledgeClass};
use forjen_contract::lock::{Lock, ManagedKind};
use forjen_contract::pack::PackManifest;
use forjen_contract::profile::Mode;
use forjen_static::packs::sha256_hex;

use super::resolve::{Choice, parse_choice};
use super::scaffold::{self, LOCK, MANIFEST};
use super::{classify, discover};
use crate::context::Ctx;
use crate::harness;
use crate::materialize::{self, Action, Item, Plan, Planner};
use crate::pack::items::{self, AgentFile};

const FLEET: &str = "fleet.toml";

pub struct Args<'a> {
    /// The harness root: where harness.toml is.
    pub dir: &'a Path,
    /// The workspace to read, as given and as a path.
    pub root: &'a Path,
    pub shown: &'a str,
    pub dry_run: bool,
    pub yes: bool,
}

/// A name made of what an item of a pack may be called.
pub fn plain_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

// --- what is read ------------------------------------------------------------------------------------------

/// A repository of the workspace that can be imported from.
struct Repo {
    /// Relative to ROOT, as discovery gives it.
    path: String,
    /// Its folder name: what `consumers` and a fleet entry call it.
    name: String,
    dir: PathBuf,
    id: String,
    technologies: Vec<String>,
    files: Vec<forjen_contract::harness::AgentFile>,
}

impl Repo {
    /// Whether a person's `take=<repo>` names this one.
    fn is(&self, who: &str) -> bool {
        self.path == who || self.name == who
    }
}

/// A conflict that holds something back, and why.
struct Pending {
    id: String,
    between: Vec<String>,
    why: String,
}

/// What reading the workspace decided before any file is looked at.
#[derive(Default)]
struct Reading {
    repos: Vec<Repo>,
    pending: Vec<Pending>,
    /// Conflicts a person settled by leaving them out.
    skipped: Vec<String>,
    notes: Vec<String>,
}

/// The repository's name: its git directory's folder (the same from each worktree), else the folder.
fn name_of(path: &str, dir: &Path) -> String {
    if let Some(common) = super::identity::checkout(dir).map(|c| c.common().to_path_buf()) {
        let home = if common.file_name().is_some_and(|n| n == ".git") { common.parent().map(Path::to_path_buf) } else { Some(common) };
        if let Some(name) = home.and_then(|h| h.file_name().map(|n| n.to_string_lossy().trim_end_matches(".git").to_string())) {
            return name;
        }
    }
    let last = if path == "." { dir.file_name().map(|n| n.to_string_lossy().into_owned()) } else { path.rsplit('/').next().map(String::from) };
    last.unwrap_or_default()
}

fn decision(manifest: &HarnessManifest, id: &str) -> Option<Choice> {
    manifest.resolutions.iter().find(|r| r.conflict == id).map(|r| parse_choice(&r.choose))
}

/// The repositories that were read, with each identity-clash settled as the manifest says (D2, D6).
fn read(found: &HarnessDiscovery, root: &Path, manifest: &HarnessManifest, harness_root: &Path) -> Reading {
    let mut reading = Reading::default();
    let mut by_identity: BTreeMap<String, Vec<Repo>> = BTreeMap::new();
    for item in &found.repos {
        let dir = if item.path == "." { root.to_path_buf() } else { root.join(&item.path) };
        let canonical = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        if canonical == harness_root {
            continue;
        }
        match (&item.identity, item.state) {
            (Some(id), DiscoveryState::Found) => by_identity.entry(id.clone()).or_default().push(repo(item, id, canonical)),
            _ => reading.notes.push(format!("not imported: {} ({})", item.path, item.problems.join("; "))),
        }
    }
    for (id, mut group) in by_identity {
        group.sort_by(|a, b| a.path.cmp(&b.path));
        if group.len() == 1 {
            reading.repos.append(&mut group);
            continue;
        }
        let conflict = format!("identity:{id}");
        let between: Vec<String> = group.iter().map(|r| r.path.clone()).collect();
        match decision(manifest, &conflict) {
            None => reading.pending.push(Pending {
                id: conflict,
                between,
                why: "one project in two places: clones, forks or copies share a history".into(),
            }),
            Some(Choice::Skip) => reading.skipped.push(conflict),
            Some(Choice::Take(who)) => match group.iter().position(|r| r.is(&who)) {
                Some(at) => reading.repos.push(group.swap_remove(at)),
                None => reading.pending.push(Pending { id: conflict, between, why: format!("take={who} names none of them") }),
            },
            Some(Choice::Rename(_)) => reading.pending.push(Pending { id: conflict, between, why: "a repository cannot be renamed here".into() }),
        }
    }
    reading.repos.sort_by(|a, b| a.path.cmp(&b.path));
    reading
}

fn repo(item: &DiscoveredRepo, id: &str, canonical: PathBuf) -> Repo {
    Repo {
        name: name_of(&item.path, &canonical),
        path: item.path.clone(),
        id: id.into(),
        technologies: item.technologies.clone(),
        files: item.files.clone(),
        dir: canonical,
    }
}

// --- the fleet ---------------------------------------------------------------------------------------------

fn quoted(text: &str) -> String {
    toml::Value::String(text.into()).to_string()
}

/// `to` as seen from the directory `from`: both absolute.
pub(super) fn relative(from: &Path, to: &Path) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let parts: Vec<String> = std::iter::repeat_n("..".to_string(), a.len() - common)
        .chain(b[common..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()))
        .collect();
    if parts.is_empty() { ".".into() } else { parts.join("/") }
}

fn ensure_newline(text: &str) -> String {
    if text.ends_with('\n') { text.to_string() } else { format!("{text}\n") }
}

#[derive(Default)]
struct FleetEdit {
    /// fleet.toml as it should be, when it changes.
    text: Option<String>,
    added: Vec<String>,
    listed: usize,
}

/// Each repository that is not in fleet.toml yet is appended with its `id`, its path from the manifest and
/// its detected tags. What the file holds stays as it is, and a repository it already lists (by `id` or
/// by path) is not touched.
fn fleet_edit(current: Option<&str>, repos: &[Repo], harness_root: &Path) -> Result<FleetEdit, String> {
    let listed = match current {
        Some(text) => Fleet::from_toml(text).map_err(|e| format!("{FLEET}: {e}"))?.repos,
        None => Vec::new(),
    };
    let places: Vec<(Option<&str>, Option<PathBuf>)> =
        listed.iter().map(|e| (e.id.as_deref(), harness_root.join(&e.path).canonicalize().ok())).collect();
    let mut edit = FleetEdit::default();
    let mut text = current.map_or_else(|| "schema = 1\n".to_string(), ensure_newline);
    for repo in repos {
        if places.iter().any(|(id, at)| *id == Some(repo.id.as_str()) || at.as_deref() == Some(repo.dir.as_path())) {
            edit.listed += 1;
            continue;
        }
        let rel = relative(harness_root, &repo.dir);
        text.push_str(&format!("\n[[repo]]\npath = {}\nid = {}\n", quoted(&rel), quoted(&repo.id)));
        if !repo.technologies.is_empty() {
            let tags: Vec<String> = repo.technologies.iter().map(|t| quoted(t)).collect();
            text.push_str(&format!("tags = [{}]\n", tags.join(", ")));
        }
        edit.added.push(rel);
    }
    edit.text = (!edit.added.is_empty()).then_some(text);
    Ok(edit)
}

// --- the knowledge -----------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Skill,
    Rule,
    Command,
}

impl Group {
    fn word(self) -> &'static str {
        match self {
            Group::Skill => "skill",
            Group::Rule => "rule",
            Group::Command => "command",
        }
    }

    /// The table of pack.toml and the folder of the pack that hold it.
    fn dir(self) -> &'static str {
        match self {
            Group::Skill => "skills",
            Group::Rule => "rules",
            Group::Command => "commands",
        }
    }

    fn of(kind: AgentFile) -> Group {
        match kind {
            AgentFile::Skill | AgentFile::SkillFile => Group::Skill,
            AgentFile::Rule => Group::Rule,
            AgentFile::Command => Group::Command,
        }
    }
}

/// Files of one item as a repository holds them, by their path in a pack.
type Files = BTreeMap<String, String>;

/// One version of an item, and who holds it.
struct Variant {
    files: Files,
    holders: BTreeSet<String>,
}

/// An item that goes into the pack.
struct Entry {
    group: Group,
    name: String,
    files: Files,
    /// The identities of the repositories that hold it: they follow a repository when its folder is renamed.
    consumers: BTreeSet<String>,
    source: String,
}

impl Entry {
    fn from(group: Group, name: &str, variant: &Variant, repos: &[Repo]) -> Entry {
        // The identity survives a rename; the name serves where git cannot tell the identity (a shallow clone).
        let holders = repos.iter().filter(|r| variant.holders.contains(&r.path));
        let consumers = holders.flat_map(|r| [r.id.clone(), r.name.clone()]).filter(|c| !c.is_empty()).collect();
        let source = format!("import/{}", variant.holders.iter().next().map_or("", String::as_str));
        Entry { group, name: name.into(), files: variant.files.clone(), consumers, source }
    }

    /// The same content under another name.
    fn renamed(self, name: &str) -> Entry {
        let (old, group) = (self.name.clone(), self.group);
        let place = |path: &str| match group {
            Group::Skill => path.replacen(&format!("skills/{old}/"), &format!("skills/{name}/"), 1),
            _ => path.replacen(&format!("{}/{old}.md", group.dir()), &format!("{}/{name}.md", group.dir()), 1),
        };
        let files = self
            .files
            .iter()
            .map(|(path, text)| (place(path), if path.ends_with("/SKILL.md") { rename_in_front_matter(text, name) } else { text.clone() }))
            .collect();
        Entry { name: name.into(), files, ..self }
    }
}

/// The `name:` of a skill's front matter, when it has one.
fn rename_in_front_matter(text: &str, name: &str) -> String {
    let Some(rest) = text.strip_prefix("---\n") else {
        return text.into();
    };
    let end = rest.find("\n---").unwrap_or(0);
    let mut head: Vec<String> = rest[..end].lines().map(String::from).collect();
    if let Some(line) = head.iter_mut().find(|l| l.starts_with("name:")) {
        *line = format!("name: {name}");
    }
    format!("---\n{}{}", head.join("\n"), &rest[end..])
}

/// Every portable item the repositories hold: by group and name, then by repository.
fn held(repos: &[Repo], reading_notes: &mut Vec<String>) -> BTreeMap<(Group, String), BTreeMap<String, Files>> {
    let mut held: BTreeMap<(Group, String), BTreeMap<String, Files>> = BTreeMap::new();
    for repo in repos {
        for file in repo.files.iter().filter(|f| f.class == KnowledgeClass::Portable) {
            let Some(pack_path) = classify::item_path(&file.path) else {
                continue;
            };
            let Some((kind, name, _)) = items::agent_file(&pack_path) else {
                continue;
            };
            let Some(text) = forjen_static::safe::read_text(&repo.dir, &file.path, forjen_static::safe::MAX_FILE_BYTES) else {
                continue;
            };
            let files = held.entry((Group::of(kind), name.to_string())).or_default().entry(repo.path.clone()).or_default();
            match files.get(&pack_path) {
                Some(first) if *first != text => {
                    reading_notes.push(format!("{}: {} differs between agent folders; the first is used", repo.path, file.path))
                }
                Some(_) => {}
                None => {
                    files.insert(pack_path, text);
                }
            }
        }
    }
    // A skill is its SKILL.md: without a portable one the rest of its files mean nothing.
    held.retain(|(group, name), by_repo| {
        by_repo.retain(|repo, files| {
            let whole = *group != Group::Skill || files.contains_key(&format!("skills/{name}/SKILL.md"));
            if !whole {
                reading_notes.push(format!("{repo}: skill {name} has no portable SKILL.md: not imported"));
            }
            whole
        });
        !by_repo.is_empty()
    });
    held
}

/// The versions of one item, the first held by the repository that sorts first.
fn variants(by_repo: &BTreeMap<String, Files>) -> Vec<Variant> {
    let mut found: Vec<Variant> = Vec::new();
    for (repo, files) in by_repo {
        match found.iter_mut().find(|v| v.files == *files) {
            Some(same) => {
                same.holders.insert(repo.clone());
            }
            None => found.push(Variant { files: files.clone(), holders: BTreeSet::from([repo.clone()]) }),
        }
    }
    found
}

/// What one name comes to: entries for the pack, a conflict that holds it back, or a decision to skip.
enum Outcome {
    Import(Vec<Entry>),
    Blocked(Pending),
    Skipped(String),
}

struct Context<'a> {
    repos: &'a [Repo],
    manifest: &'a HarnessManifest,
    /// `group:name` of every item that exists or will, for a rename to collide with.
    taken: &'a BTreeSet<String>,
}

fn settle(ctx: &Context, group: Group, name: &str, by_repo: &BTreeMap<String, Files>) -> Outcome {
    let versions = variants(by_repo);
    let everyone: BTreeSet<String> = versions.iter().flat_map(|v| v.holders.iter().cloned()).collect();
    if let [only] = versions.as_slice() {
        return Outcome::Import(vec![Entry::from(group, name, only, ctx.repos)]);
    }
    let id = format!("{}:{name}", group.word());
    let between: Vec<String> = everyone.iter().cloned().collect();
    let blocked = |why: String| Outcome::Blocked(Pending { id: id.clone(), between: between.clone(), why });
    match decision(ctx.manifest, &id) {
        None => blocked("held with different content".into()),
        Some(Choice::Skip) => Outcome::Skipped(id),
        Some(Choice::Take(who)) => {
            let chosen = ctx.repos.iter().find(|r| r.is(&who) && everyone.contains(&r.path));
            match chosen.and_then(|r| versions.iter().find(|v| v.holders.contains(&r.path))) {
                // The name is the organization's now: every repository that held it receives it.
                Some(version) => {
                    Outcome::Import(vec![Entry::from(group, name, &Variant { files: version.files.clone(), holders: everyone }, ctx.repos)])
                }
                None => blocked(format!("take={who} names no repository that holds it")),
            }
        }
        Some(Choice::Rename(new)) => {
            let free = !ctx.taken.contains(&format!("{}:{new}", group.word()));
            match versions.as_slice() {
                [first, second] if plain_name(&new) && free => {
                    Outcome::Import(vec![Entry::from(group, name, first, ctx.repos), Entry::from(group, name, second, ctx.repos).renamed(&new)])
                }
                [_, _] => blocked(format!("rename={new}: that name is not free or not a name")),
                _ => blocked(format!("rename={new} keeps two versions and {} are held: take one or skip", versions.len())),
            }
        }
    }
}

/// What the knowledge of the repositories comes to.
#[derive(Default)]
struct Knowledge {
    entries: Vec<Entry>,
    pending: Vec<Pending>,
    skipped: Vec<String>,
}

fn knowledge(repos: &[Repo], manifest: &HarnessManifest, pack: &PackManifest, notes: &mut Vec<String>) -> Knowledge {
    let held = held(repos, notes);
    let mut taken: BTreeSet<String> = held.keys().map(|(g, n)| format!("{}:{n}", g.word())).collect();
    let tables = [(Group::Skill, &pack.skills), (Group::Rule, &pack.rules), (Group::Command, &pack.commands)];
    taken.extend(tables.iter().flat_map(|(g, table)| table.keys().map(|n| format!("{}:{n}", g.word()))));
    let ctx = Context { repos, manifest, taken: &taken };
    let mut out = Knowledge::default();
    for ((group, name), by_repo) in &held {
        match settle(&ctx, *group, name, by_repo) {
            Outcome::Import(entries) => out.entries.extend(entries),
            Outcome::Blocked(pending) => out.pending.push(pending),
            Outcome::Skipped(id) => out.skipped.push(id),
        }
    }
    out
}

// --- pack.toml ---------------------------------------------------------------------------------------------

fn list(names: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    format!("[{}]", names.into_iter().map(|n| quoted(n.as_ref())).collect::<Vec<_>>().join(", "))
}

/// Replaces (or adds) the `consumers` line of the table `header`; None when the table is not written the
/// way this edit can find it.
fn set_consumers(text: &str, header: &str, consumers: &str) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let start = lines.iter().position(|l| l.trim() == header)?;
    let end = lines[start + 1..].iter().position(|l| l.trim_start().starts_with('[')).map_or(lines.len(), |n| start + 1 + n);
    let key = (start + 1..end).find(|&i| lines[i].trim_start().strip_prefix("consumers").is_some_and(|r| r.trim_start().starts_with('=')));
    let line = format!("consumers = {consumers}");
    match key {
        Some(at) => {
            let last = (at..end).find(|&i| lines[i].contains(']')).unwrap_or(at);
            lines.splice(at..=last, [line]);
        }
        None => lines.insert(start + 1, line),
    }
    Some(lines.join("\n") + "\n")
}

/// pack.toml with a `[skills.<n>]`, `[rules.<n>]` or `[commands.<n>]` table for each entry: the repositories
/// that held it are its `consumers`. A table that is already there is a person's; only repositories it
/// does not name yet are added to it.
fn pack_edit(current: &str, entries: &[Entry], notes: &mut Vec<String>) -> Result<Option<String>, String> {
    let pack: PackManifest = toml::from_str(current).map_err(|e| format!("packs: pack.toml: {e}"))?;
    let mut text = ensure_newline(current);
    for entry in entries {
        let table = match entry.group {
            Group::Skill => &pack.skills,
            Group::Rule => &pack.rules,
            Group::Command => &pack.commands,
        };
        let header = format!("[{}.{}]", entry.group.dir(), entry.name);
        match table.get(&entry.name) {
            None => text.push_str(&format!("\n{header}\nconsumers = {}\norigin = \"repo\"\n", list(&entry.consumers))),
            Some(existing) => {
                let everyone = existing.consumers.iter().any(|c| c == "_all");
                if everyone || entry.consumers.iter().all(|c| existing.consumers.contains(c)) {
                    continue;
                }
                let union: BTreeSet<&String> = existing.consumers.iter().chain(&entry.consumers).collect();
                match set_consumers(&text, &header, &list(union)) {
                    Some(edited) => text = edited,
                    None => notes.push(format!("pack.toml: {header} is not written in a form import can edit: add its consumers by hand")),
                }
            }
        }
    }
    Ok((text != current).then_some(text))
}

// --- writing -----------------------------------------------------------------------------------------------

/// What the lock says FORJEN wrote here and that is still as it was written, as items: planning with them
/// keeps them where they are. A file a person edited is left out, so the plan keeps it and reports it.
pub(super) fn carried(dir: &Path, lock: Option<&Lock>, except: &BTreeSet<String>) -> Vec<Item> {
    let files = lock.map_or(&[][..], |l| l.files.as_slice());
    files
        .iter()
        .filter(|m| m.kind == ManagedKind::File && !except.contains(&m.path))
        .filter_map(|m| {
            let text = forjen_static::safe::read_text(dir, &m.path, forjen_static::safe::MAX_FILE_BYTES)?;
            (sha256_hex(text.as_bytes()) == m.sha256).then(|| Item {
                path: m.path.clone(),
                kind: m.kind,
                content: text,
                source: m.source.clone(),
                key: m.key.clone(),
            })
        })
        .collect()
}

/// Carries out a plan under the harness root's own turn and journal (what `forjen rollback` reads there).
/// `docs` are the person's documents that were edited in place: written whole, and no longer owned by the
/// templates, so that a refresh of them never replaces what was added.
pub(super) fn write(dir: &Path, plan: &Plan, lock: Lock, docs: &[(String, String)], what: &str) -> Result<(), String> {
    let ctx = Ctx::locate(dir)?;
    let _turn = harness::turn(&ctx)?;
    let root = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let journal = ctx.repo_state().join("journal").join(&sha256_hex(root.to_string_lossy().as_bytes())[..12]);
    materialize::apply_as(&root, plan, lock, (docs, LOCK), &journal, what)?;
    scaffold::report_kept(plan);
    Ok(())
}

pub(super) fn changed(plan: &Plan, docs: &[(String, String)]) -> bool {
    let own = |path: &str| docs.iter().any(|(d, _)| d == path);
    !docs.is_empty()
        || plan.steps.iter().any(|s| !own(&s.path) && matches!(s.action, Action::Create | Action::Update | Action::Adopt | Action::Remove))
}

pub(super) fn show(dir: &Path, plan: &Plan, docs: &[(String, String)]) {
    println!("Plan for {}:", dir.display());
    let own = |path: &str| docs.iter().any(|(d, _)| d == path);
    for (path, _) in docs {
        println!("  {:<10} {path}", if dir.join(path).exists() { "update" } else { "create" });
    }
    for step in plan.steps.iter().filter(|s| !own(&s.path)) {
        match &step.action {
            Action::Create => println!("  create     {}", step.path),
            Action::Update => println!("  update     {}", step.path),
            Action::Adopt => println!("  adopt      {}", step.path),
            Action::Remove => println!("  remove     {}", step.path),
            Action::Keep(why) => println!("  keep       {}: {why}", step.path),
            Action::Unchanged => {}
        }
    }
}

// --- the command -------------------------------------------------------------------------------------------

/// What is said about what was left: conflicts, skipped repositories, files never copied.
fn report_left(repos: &[Repo], pending: &[Pending], skipped: &[String], notes: &[String]) {
    for note in notes {
        println!("Note: {note}");
    }
    for id in skipped {
        println!("Skipped by decision: {id}");
    }
    let mut refused: BTreeMap<&str, usize> = BTreeMap::new();
    for repo in repos {
        for file in &repo.files {
            let why = match file.class {
                KnowledgeClass::Adapter => "adapter",
                KnowledgeClass::RepoSpecific => "repo-specific",
                KnowledgeClass::SecretBearing => "secret-bearing",
                _ => continue,
            };
            *refused.entry(why).or_default() += 1;
            if let (KnowledgeClass::SecretBearing, Some(line)) = (file.class, file.line) {
                println!("Refused: {}/{}:{line} holds a credential-shaped value (it is not copied or shown)", repo.path, file.path);
            }
        }
    }
    if !refused.is_empty() {
        let counts: Vec<String> = refused.iter().map(|(why, n)| format!("{n} {why}")).collect();
        println!("Not copied, by class: {}", counts.join(", "));
    }
    for conflict in pending {
        println!("Conflict {} ({}): {}", conflict.id, conflict.why, conflict.between.join(", "));
        if conflict.id.starts_with("identity:") {
            println!("  {}", super::discover::identity_hint(&conflict.id));
        } else {
            println!("  decide it with: forjen harness resolve {} take=<repo>|skip|rename=<name>", conflict.id);
        }
    }
}

fn exit_code(found: &HarnessDiscovery, pending: &[Pending]) -> i32 {
    if found.repos.iter().any(|r| r.state == DiscoveryState::Unable) {
        exit::UNABLE
    } else if pending.is_empty() {
        exit::PASS
    } else {
        exit::FAIL
    }
}

fn read_document(dir: &Path, name: &str) -> Option<String> {
    forjen_static::safe::read_text(dir, name, forjen_static::safe::MAX_FILE_BYTES)
}

pub fn run(args: &Args) -> Result<i32, String> {
    let manifest_text = read_document(args.dir, MANIFEST)
        .ok_or_else(|| format!("no {MANIFEST} in {}: run this in the harness root (forjen harness init DIR creates one)", args.dir.display()))?;
    let manifest = HarnessManifest::from_toml(&manifest_text).map_err(|e| format!("{MANIFEST}: {e}"))?;
    let harness_root = args.dir.canonicalize().map_err(|e| format!("{}: {e}", args.dir.display()))?;
    let pack_path = format!("packs/{}/pack.toml", manifest.org);
    let pack_text = read_document(args.dir, &pack_path).ok_or_else(|| format!("no {pack_path}: run forjen harness init first"))?;
    let pack: PackManifest = toml::from_str(&pack_text).map_err(|e| format!("{pack_path}: {e}"))?;

    let found = discover::run(args.root, args.shown)?;
    let root = args.root.canonicalize().map_err(|e| format!("{}: {e}", args.root.display()))?;
    let mut reading = read(&found, &root, &manifest, &harness_root);
    let mut notes = std::mem::take(&mut reading.notes);
    let fleet = fleet_edit(read_document(args.dir, FLEET).as_deref(), &reading.repos, &harness_root)?;
    let known = knowledge(&reading.repos, &manifest, &pack, &mut notes);
    let pack_text_new = pack_edit(&pack_text, &known.entries, &mut notes)?;

    let mut docs: Vec<(String, String)> = Vec::new();
    docs.extend(fleet.text.clone().map(|t| (FLEET.to_string(), t)));
    docs.extend(pack_text_new.map(|t| (pack_path.clone(), t)));
    let lock = scaffold::read_lock(args.dir)?;
    let imported: Vec<Item> = known
        .entries
        .iter()
        .flat_map(|e| {
            let org = manifest.org.as_str();
            e.files.iter().map(move |(rel, text)| Item {
                path: format!("packs/{org}/{rel}"),
                kind: ManagedKind::File,
                content: text.clone(),
                source: e.source.clone(),
                key: String::new(),
            })
        })
        .collect();
    let mut except: BTreeSet<String> = docs.iter().map(|(path, _)| path.clone()).collect();
    except.extend(imported.iter().map(|i| i.path.clone()));
    let mut desired = carried(args.dir, lock.as_ref(), &except);
    desired.extend(imported);
    let planner = Planner { root: args.dir, lock: lock.as_ref(), mode: Mode::Versioned, tracked: &|_| false, pending: Default::default() };
    let plan = planner.plan(&desired);

    let pending: Vec<Pending> = reading.pending.into_iter().chain(known.pending).collect();
    let skipped: Vec<String> = reading.skipped.into_iter().chain(known.skipped).collect();
    summarize(&reading.repos, &fleet, &known.entries);
    report_left(&reading.repos, &pending, &skipped, &notes);
    let code = exit_code(&found, &pending);
    if !changed(&plan, &docs) {
        println!("Nothing to change.");
        scaffold::report_kept(&plan);
        return Ok(code);
    }
    show(args.dir, &plan, &docs);
    if args.dry_run {
        println!("Dry run: nothing was changed.");
        return Ok(code);
    }
    if !harness::confirm("Apply?", args.yes)? {
        println!("Nothing was changed.");
        return Ok(code);
    }
    write(args.dir, &plan, scaffold::lock_for(lock.as_ref()), &docs, "harness import")?;
    println!("\nImported. To undo this: forjen rollback");
    Ok(code)
}

fn summarize(repos: &[Repo], fleet: &FleetEdit, entries: &[Entry]) {
    println!("{} repositories read: {} to add to {FLEET}, {} already listed", repos.len(), fleet.added.len(), fleet.listed);
    for entry in entries {
        let who: Vec<&str> = entry.consumers.iter().map(String::as_str).collect();
        println!("  {} {}  <- {}", entry.group.word(), entry.name, who.join(", "));
    }
}
