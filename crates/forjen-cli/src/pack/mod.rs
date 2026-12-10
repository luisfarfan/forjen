//! Local packs: reusable knowledge that stays on a machine. All of it is data: what a pack gives the agents
//! of a repository, which repositories get each item, and the versions a machine has held.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use forjen_contract::exit;
use forjen_contract::pack::Remediation;
use forjen_contract::profile::{ExecClass, Profile};
use forjen_static::{packs, safe};

use crate::commands::diagnose;
use crate::context::{self, Ctx};

pub mod content;
pub mod history;
pub mod items;
pub mod lint;
pub mod manifest;
pub mod source;

pub use items::{AgentFile, PackFile};

pub(crate) fn packs_dir() -> PathBuf {
    context::home().join("packs")
}

/// A pack installed on this machine, read whole: a file in it that cannot be read is an error, never a
/// file left out.
pub(crate) fn local_pack(name: &str) -> Result<BTreeMap<String, String>, String> {
    let name = pack_name(name)?;
    let dir = packs_dir().join(name);
    // Missing while something is aside: a replacement is between its renames, or stopped there. Only
    // the packs' turn may put it back; taking it waits for a replacement under way to end.
    if !dir.is_dir() && (aside(name, "old").exists() || aside(name, "new").exists()) {
        let _turn = turn()?;
        recover(name)?;
    }
    installed(name)
}

fn pack_name(name: &str) -> Result<&str, String> {
    let name = safe::relative(name).map_err(|_| format!("{name:?} is not a pack name"))?;
    if name.starts_with('.') {
        return Err(format!("{name:?} is not a pack name"));
    }
    Ok(name)
}

/// The pack as it is on disk, with nothing put back: for those who hold the packs' turn and have
/// recovered first.
pub(crate) fn installed(name: &str) -> Result<BTreeMap<String, String>, String> {
    let dir = packs_dir().join(pack_name(name)?);
    if !dir.is_dir() {
        return Err(format!("no pack named {name:?} on this machine"));
    }
    source::read(&dir)
}

/// The names of the local packs of this machine.
pub fn list_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(packs_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

/// One change at a time to the packs of this machine, across processes: two `pack add`, a `pack save`
/// and a rollback started together would each replace what the other is writing.
pub(crate) fn turn() -> Result<std::fs::File, String> {
    std::fs::create_dir_all(packs_dir()).map_err(|e| format!("{}: {e}", packs_dir().display()))?;
    crate::harness::exclusive(&packs_dir().join(".lock"), "changing the packs of this machine")
}

fn aside(name: &str, what: &str) -> PathBuf {
    packs_dir().join(format!(".{name}.{what}"))
}

/// A replacement that stopped between its two renames left the previous pack aside: it is put back.
/// Called with the packs' turn held.
pub(crate) fn recover(name: &str) -> Result<(), String> {
    let (dir, old) = (packs_dir().join(name), aside(name, "old"));
    if !dir.exists() && old.is_dir() {
        std::fs::rename(&old, &dir).map_err(|e| format!("{}: {e}", old.display()))?;
    }
    Ok(())
}

/// One entry of the catalogue, from a pack's files.
fn catalog_entry(name: &str, origin: &str, files: &BTreeMap<String, String>) -> forjen_contract::pack::PackEntry {
    let manifest: Option<forjen_contract::pack::PackManifest> = files.get("pack.toml").and_then(|text| toml::from_str(text).ok());
    let keys = |map: &BTreeMap<String, forjen_contract::pack::Distribution>| map.keys().cloned().collect::<Vec<_>>();
    let sha256 = history::identity(files);
    // A skill is a `skills/<name>/SKILL.md` in the pack, whether or not `pack.toml` gives it a
    // distribution entry; the entries name skills too.
    let skills = |m: &forjen_contract::pack::PackManifest| {
        let mut names: std::collections::BTreeSet<String> = m.skills.keys().cloned().collect();
        names.extend(
            files.keys().filter_map(|path| path.strip_prefix("skills/")?.strip_suffix("/SKILL.md")).filter(|n| !n.contains('/')).map(str::to_owned),
        );
        names.into_iter().collect::<Vec<_>>()
    };
    match manifest {
        Some(m) => forjen_contract::pack::PackEntry {
            name: name.into(),
            version: m.version.clone(),
            origin: origin.into(),
            description: m.description.clone(),
            owner: m.owner.clone(),
            sha256,
            valid: true,
            skills: skills(&m),
            rules: keys(&m.rules),
            commands: keys(&m.commands),
        },
        None => forjen_contract::pack::PackEntry { name: name.into(), origin: origin.into(), sha256, ..Default::default() },
    }
}

pub fn list(json: bool) -> Result<i32, String> {
    let core = packs::core();
    let mut packs = vec![catalog_entry(&core.manifest()?.name, "embedded", &core.files)];
    for name in list_names() {
        let Ok(files) = local_pack(&name) else {
            continue;
        };
        packs.push(catalog_entry(&name, "local", &files));
    }
    if json {
        let catalog = forjen_contract::pack::PackCatalog { schema: forjen_contract::SCHEMA, packs };
        println!("{}", serde_json::to_string_pretty(&catalog).map_err(|e| e.to_string())?);
        return Ok(exit::PASS);
    }
    for pack in &packs {
        if pack.valid {
            println!("{:<16}{:<10}{:<10}{}", pack.name, pack.version, pack.origin, pack.description);
        } else {
            println!("{:<16}{:<10}{:<10}invalid: no readable pack.toml", pack.name, "?", pack.origin);
        }
    }
    Ok(exit::PASS)
}

pub fn show(name: &str) -> Result<i32, String> {
    let (files, origin) = if name == "core" {
        (packs::core().files, "embedded in this binary".to_string())
    } else {
        (local_pack(name)?, packs_dir().join(name).display().to_string())
    };
    println!("{name} ({origin})");
    if let Some(manifest) = files.get("pack.toml") {
        println!("\n{}", manifest.trim());
    }
    println!("\nFiles:");
    for (path, text) in &files {
        println!("  {path} ({} bytes, sha256 {})", text.len(), &packs::sha256_hex(text.as_bytes())[..12]);
    }
    Ok(exit::PASS)
}

/// File names a pack may hold. Packs are data: nothing in one is ever executed.
pub(crate) fn pack_file_allowed(path: &str) -> bool {
    path == "pack.toml"
        || path == "remediation.toml"
        || (path.starts_with("stacks/") && path.ends_with(".toml"))
        || (path.starts_with("guides/") && path.ends_with(".md"))
        || items::agent_file(path).is_some()
}

/// The files of the items of the local packs named, each with how its item is distributed. Two packs
/// cannot hold the same item: one name, one owner.
pub fn agent_files(names: &[String]) -> Result<Vec<PackFile>, String> {
    let mut out: Vec<PackFile> = Vec::new();
    for pack in names.iter().filter(|n| n.as_str() != "core") {
        let files = local_pack(pack)?;
        let manifest = validate_pack(&files)?;
        for file in items::files_of(pack, &manifest, &files) {
            if let Some(other) = out.iter().find(|f| f.pack != *pack && f.kind == file.kind && f.name == file.name) {
                return Err(format!("packs {} and {pack} both hold {}: one name, one owner", other.pack, file.source()));
            }
            out.push(file);
        }
    }
    Ok(out)
}

/// A pack FORJEN may install, update from, keep or publish: its form, and no credential in any file. Every
/// way a pack reaches this machine or a repository passes here; nobody has to remember to run the lint.
pub(crate) fn validate_pack(files: &BTreeMap<String, String>) -> Result<forjen_contract::pack::PackManifest, String> {
    // The same installed pack is judged for every repository and worktree a fleet command visits: its
    // verdict is kept per process, by the identity of its contents, so a pack that changes is judged again.
    type Verdicts = std::sync::Mutex<std::collections::HashMap<String, Result<forjen_contract::pack::PackManifest, String>>>;
    static JUDGED: std::sync::OnceLock<Verdicts> = std::sync::OnceLock::new();
    let key = history::identity(files);
    let judged = JUDGED.get_or_init(Default::default);
    if let Some(verdict) = judged.lock().ok().and_then(|seen| seen.get(&key).cloned()) {
        return verdict;
    }
    let verdict = judge_pack(files);
    if let Ok(mut seen) = judged.lock() {
        seen.insert(key, verdict.clone());
    }
    verdict
}

fn judge_pack(files: &BTreeMap<String, String>) -> Result<forjen_contract::pack::PackManifest, String> {
    let manifest = validate_form(files)?;
    let held = credentials(files, &|| forjen_engine::redact::Redactor::new(&[], std::iter::empty()));
    if !held.is_empty() {
        let shown: Vec<&str> = held.iter().take(12).map(String::as_str).collect();
        let more = if held.len() > shown.len() { format!(" and {} more", held.len() - shown.len()) } else { String::new() };
        return Err(format!("the pack holds a credential (the values are not shown): {}{more}. Keep it out of the pack", shown.join(", ")));
    }
    Ok(manifest)
}

/// The files whose lines are source code, where a credential is written between quotes.
/// A declared script run by an interpreter of code (node, python…), read as code. One run by a shell is
/// not: a shell writes a value without quotes (`export TOKEN=…`), as an environment file does.
fn interpreted(text: &str) -> bool {
    const INTERPRETERS: &[&str] = &["node", "deno", "bun", "python", "python3", "ruby", "ts-node", "tsx"];
    let shebang = content::readable(text).and_then(|t| t.lines().next()).unwrap_or("");
    content::is_script(text) && shebang.split([' ', '/']).any(|word| INTERPRETERS.contains(&word))
}

const CODE: &[&str] = &["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx", "py", "rb", "go", "rs", "java", "kt", "swift", "php", "cs", "scala"];

/// `path:line` of every line a redaction takes for a credential. A doubt is a credential; a secret's
/// name beside a reference (a variable, a placeholder, a path, an expression in code) is not. Each file
/// is read on its own: what one leaves open (a key block) is not carried into the next.
pub(crate) fn credentials(files: &BTreeMap<String, String>, redactor: &dyn Fn() -> forjen_engine::redact::Redactor) -> Vec<String> {
    let mut held = Vec::new();
    for (path, text) in files.iter().filter_map(|(path, text)| Some((path, content::readable(text)?))) {
        let mut redactor = redactor();
        let code = path.rsplit_once('.').is_some_and(|(_, ext)| CODE.contains(&ext)) || interpreted(&files[path]);
        for (index, line) in text.lines().enumerate() {
            if redactor.shape_in(0, line, code) == Some(forjen_engine::redact::Shape::Credential) {
                held.push(format!("{path}:{}", index + 1));
            }
        }
    }
    held
}

/// The form of a pack: its name and version, where each file is and what it reads as.
pub(crate) fn validate_form(files: &BTreeMap<String, String>) -> Result<forjen_contract::pack::PackManifest, String> {
    let manifest: forjen_contract::pack::PackManifest =
        toml::from_str(files.get("pack.toml").ok_or("the pack has no pack.toml")?).map_err(|e| format!("pack.toml: {e}"))?;
    identity(&manifest)?;
    for (path, text) in files {
        pack_file(path, text)?;
    }
    scripts(&manifest, files)?;
    items::validate(&manifest, files)?;
    Ok(manifest)
}

/// A name and a version that can name directories: the pack's, and the copy kept of each version.
fn identity(manifest: &forjen_contract::pack::PackManifest) -> Result<(), String> {
    let name = &manifest.name;
    if name == "core" || safe::relative(name).is_err() || name.contains('/') || name.starts_with('.') {
        return Err(format!("{name:?} cannot be the name of a local pack"));
    }
    // Letters, digits, `.`, `+` and `-`, as a version is written.
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-');
    let version = &manifest.version;
    if version.is_empty() || !version.chars().all(plain) || version.starts_with('.') || version.contains("..") {
        return Err(format!("pack.toml: {version:?} is not a version (letters, digits, `.`, `+` and `-`)"));
    }
    Ok(())
}

/// The scripts a pack runs are the ones it declares, each a script of one of its skills; every other file
/// is text or an image of a skill's assets.
fn scripts(manifest: &forjen_contract::pack::PackManifest, files: &BTreeMap<String, String>) -> Result<(), String> {
    for path in &manifest.executables {
        let under_a_skill = path.starts_with("skills/") && path.matches('/').count() >= 2 && !path.ends_with("/SKILL.md");
        if !under_a_skill || !files.get(path).is_some_and(|text| content::is_script(text)) {
            return Err(format!("pack.toml: {path} is declared executable and is not a script (text starting with `#!`) of a skill of the pack"));
        }
    }
    if let Some((path, _)) = files.iter().find(|(path, text)| content::is_script(text) && !manifest.executables.contains(path)) {
        return Err(format!("{path}: executable and not declared in pack.toml (`executables`)"));
    }
    Ok(())
}

/// One file of a pack: allowed where it is, and readable as what its place says it is.
fn pack_file(path: &str, text: &str) -> Result<(), String> {
    if content::is_image(text) {
        let (bytes, _) = content::to_disk(text);
        return if content::image_allowed(path, &bytes) { Ok(()) } else { Err(format!("{path}: an image is carried only among a skill's assets")) };
    }
    let text = content::readable(text).unwrap_or_default();
    if !pack_file_allowed(path) {
        return Err(format!(
            "{path}: a local pack holds pack.toml, remediation.toml, stacks/*.toml, guides/*.md, skills/<name>/SKILL.md with the files beside it, rules/<name>.md and commands/<name>.md"
        ));
    }
    // What an agent will read as instructions has nothing a reviewer cannot see, and a skill says
    // what it is for: its description is all an agent knows of it until it opens it.
    if let Some((kind, ..)) = items::agent_file(path) {
        if let Some(hidden) = forjen_static::instructions::scan(path, text).first() {
            return Err(hidden.clone());
        }
        if kind == AgentFile::Skill && !forjen_static::instructions::describes_itself(text) {
            return Err(format!("{path}: a skill starts with a front matter that gives its `name` and its `description`"));
        }
    }
    if path.starts_with("stacks/") {
        toml::from_str::<forjen_contract::pack::StackDef>(text).map_err(|e| format!("{path}: {e}"))?;
    }
    if path == "remediation.toml" {
        toml::from_str::<Remediation>(text).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(())
}

fn install_pack(files: &BTreeMap<String, String>) -> Result<String, String> {
    install_judged(files, || Ok(true)).map(|(name, _)| name)
}

/// Installs exactly these files when `still`, run with the packs' turn held and what is installed put back,
/// says they are still to be installed (`false`: left as they are): what was judged before the turn is
/// judged again under it. The pack's name, and whether the files are the installed pack now.
pub(crate) fn install_judged(files: &BTreeMap<String, String>, still: impl FnOnce() -> Result<bool, String>) -> Result<(String, bool), String> {
    let manifest = validate_pack(files)?;
    let _turn = turn()?;
    recover(&manifest.name)?;
    if !still()? {
        return Ok((manifest.name, false));
    }
    let current = if packs_dir().join(&manifest.name).exists() { installed(&manifest.name)? } else { BTreeMap::new() };
    if history::before_replacing(&manifest.name, &current, files)? {
        replace(&manifest.name, files)?;
    }
    Ok((manifest.name, true))
}

/// Puts these files where the pack of that name lives, in place of what was there, whole or not at all:
/// they are written apart, then take its place by renames. Called with the packs' turn held.
pub(crate) fn replace(name: &str, files: &BTreeMap<String, String>) -> Result<(), String> {
    let (dir, staging, old) = (packs_dir().join(name), aside(name, "new"), aside(name, "old"));
    recover(name)?;
    for leftover in [&staging, &old] {
        if leftover.exists() {
            std::fs::remove_dir_all(leftover).map_err(|e| format!("{}: {e}", leftover.display()))?;
        }
    }
    for (path, text) in files {
        content::write(&staging.join(path), text)?;
    }
    if dir.exists() {
        std::fs::rename(&dir, &old).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::rename(&staging, &dir).map_err(|e| format!("{}: {e}", staging.display()))?;
    if old.exists() {
        std::fs::remove_dir_all(&old).map_err(|e| format!("{}: {e}", old.display()))?;
    }
    Ok(())
}

/// Copies a pack from a directory into this machine's packs, after checking that it is only data.
pub fn add(dir: &Path) -> Result<i32, String> {
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let files = source::read(&dir)?;
    let name = install_pack(&files)?;
    println!("Added pack {name} ({} file(s)). List it under [harness] packs in a profile to use it.", files.len());
    Ok(exit::PASS)
}

/// Saves the commands this repository has declared as a local pack, so that the next project of the
/// same kind starts from them. Only the commands and their proofs are saved: no limits, no exceptions,
/// no paths, no environment.
pub fn save(ctx: &Ctx, name: &str) -> Result<i32, String> {
    let profile: Profile = ctx.profile()?.ok_or("no profile here: there is nothing to save")?;
    let report = diagnose(ctx, &[], false)?;
    let markers: Vec<String> = report.stacks.iter().flat_map(|s| s.evidence.iter()).filter(|p| !p.contains('/')).cloned().collect();
    if markers.is_empty() || profile.checks.is_empty() {
        return Err("nothing to save: the pack needs at least one declared check and one recognizable file at the root (a manifest)".into());
    }
    let mut stack = format!("name = {name:?}\nmarkers = {markers:?}\n");
    for check in profile.checks.iter().filter(|c| c.cwd.is_empty()) {
        let kind = serde_json::to_value(check.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let class = if check.class == ExecClass::Heavy { "heavy" } else { "light" };
        stack.push_str(&format!("\n[[command]]\nid = {:?}\nkind = {kind:?}\nrun = {:?}\nclass = {class:?}\n", check.id, check.run));
        if check.signature.is_some() || check.canary.is_some() {
            stack.push_str(&format!("\n[[tool]]\nname = {:?}\nmatch = {:?}\n", check.id, format!("^{}$", regex::escape(&check.run))));
            if let Some(signature) = &check.signature {
                stack.push_str(&format!("signature = {:?}\n", signature.pattern));
            }
            if let Some(canary) = &check.canary {
                let (dir, file) = canary.path.rsplit_once('/').unwrap_or((".", &canary.path));
                stack.push_str(&format!(
                    "\n[tool.canary]\nfile = {file:?}\ndirs = [{dir:?}]\ncontent = {:?}\nexpect = {:?}\n",
                    canary.content, canary.expect
                ));
            }
        }
    }
    let pack = |version: &str| {
        let manifest = format!(
            "name = {name:?}\nversion = {version:?}\ndescription = \"Commands saved from a project on this machine\"\nlicense = \"LicenseRef-private\"\n\n[[provenance]]\nwhat = \"Declared commands and their proofs\"\nsource = \"forjen pack save\"\n"
        );
        BTreeMap::from([("pack.toml".to_string(), manifest), (format!("stacks/{name}.toml"), stack.clone())])
    };
    // Saved again with other commands, the pack takes the next version; with the same, it stays as it is.
    let existing =
        local_pack(name).ok().and_then(|files| files.get("pack.toml").and_then(|t| toml::from_str::<forjen_contract::pack::PackManifest>(t).ok()));
    let mut files = pack(existing.as_ref().map_or("0.1.0", |m| m.version.as_str()));
    if let Some(manifest) = existing
        && history::identity(&files) != history::identity(&local_pack(name).unwrap_or_default())
    {
        files = pack(&history::next_patch(&manifest.version));
    }
    let name = install_pack(&files)?;
    println!("Saved pack {name} in {}. It stays on this machine.", packs_dir().join(&name).display());
    Ok(exit::PASS)
}

#[cfg(test)]
mod catalog_tests {
    use super::*;

    #[test]
    fn a_verdict_is_kept_for_the_same_contents_only() {
        let pack = |guide: &str| {
            BTreeMap::from([
                ("pack.toml".to_string(), "name = \"memo\"\nversion = \"1.0.0\"\nlicense = \"x\"\n".to_string()),
                ("guides/a.md".to_string(), guide.to_string()),
            ])
        };
        assert!(validate_pack(&pack("Read the diff.\n")).is_ok());
        assert!(validate_pack(&pack("Read the diff.\n")).is_ok(), "the kept verdict");
        let token = concat!("sk_", "live_", "0123456789abcdefghijklmnop");
        let leaked = validate_pack(&pack(&format!("Set the key:\n\napi_key = \"{token}\"\n")));
        assert!(leaked.unwrap_err().contains("credential"), "other contents under the same name are judged again");
    }

    #[test]
    fn a_skill_is_listed_by_its_file_or_its_entry_once() {
        let files: BTreeMap<String, String> = [
            ("pack.toml", "name = \"house\"\nversion = \"1.0.0\"\nlicense = \"private\"\n\n[skills.db]\nstatus = \"active\"\n"),
            ("skills/api/SKILL.md", "---\nname: api\n---\n"),
            ("skills/db/SKILL.md", "---\nname: db\n---\n"),
            ("skills/api/refs/SKILL.md", "not a skill of its own"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let entry = catalog_entry("house", "local", &files);
        assert!(entry.valid, "{entry:?}");
        assert_eq!(entry.skills, ["api", "db"]);
    }
}
