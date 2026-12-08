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

pub mod history;
pub mod items;
pub mod lint;

pub use items::{AgentFile, PackFile};

pub(crate) fn packs_dir() -> PathBuf {
    context::home().join("packs")
}

pub(crate) fn local_pack(name: &str) -> Result<BTreeMap<String, String>, String> {
    let name = safe::relative(name).map_err(|_| format!("{name:?} is not a pack name"))?;
    let dir = packs_dir().join(name);
    let files = safe::walk(&dir, &|_| false);
    if files.is_empty() {
        return Err(format!("no pack named {name:?} on this machine"));
    }
    Ok(files.into_iter().filter_map(|path| safe::read_text(&dir, &path, safe::MAX_FILE_BYTES).map(|text| (path, text))).collect())
}

/// The names of the local packs of this machine.
pub fn list_names() -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(packs_dir()).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

pub fn list() -> Result<i32, String> {
    let core = packs::core();
    let manifest = core.manifest()?;
    println!("{:<16}{:<10}{:<10}{}", manifest.name, manifest.version, "embedded", manifest.description);
    for name in list_names() {
        let Ok(files) = local_pack(&name) else {
            continue;
        };
        let manifest: Option<forjen_contract::pack::PackManifest> = files.get("pack.toml").and_then(|text| toml::from_str(text).ok());
        match manifest {
            Some(m) => println!("{:<16}{:<10}{:<10}{}", m.name, m.version, "local", m.description),
            None => println!("{name:<16}{:<10}{:<10}invalid: no readable pack.toml", "?", "local"),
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
fn pack_file_allowed(path: &str) -> bool {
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

pub(crate) fn validate_pack(files: &BTreeMap<String, String>) -> Result<forjen_contract::pack::PackManifest, String> {
    let manifest: forjen_contract::pack::PackManifest =
        toml::from_str(files.get("pack.toml").ok_or("the pack has no pack.toml")?).map_err(|e| format!("pack.toml: {e}"))?;
    if manifest.name == "core" || safe::relative(&manifest.name).is_err() || manifest.name.contains('/') {
        return Err(format!("{:?} cannot be the name of a local pack", manifest.name));
    }
    for (path, text) in files {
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
    }
    items::validate(&manifest, files)?;
    Ok(manifest)
}

fn install_pack(files: &BTreeMap<String, String>) -> Result<String, String> {
    let manifest = validate_pack(files)?;
    let current = local_pack(&manifest.name).unwrap_or_default();
    if history::before_replacing(&manifest.name, &current, files)? {
        replace(&manifest.name, files)?;
    }
    Ok(manifest.name)
}

/// Puts these files where the pack of that name lives, in place of what was there.
pub(crate) fn replace(name: &str, files: &BTreeMap<String, String>) -> Result<(), String> {
    let dir = packs_dir().join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    for (path, text) in files {
        crate::materialize::write_atomic(&dir.join(path), text.as_bytes())?;
    }
    Ok(())
}

/// Copies a pack from a directory into this machine's packs, after checking that it is only data.
pub fn add(dir: &Path) -> Result<i32, String> {
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let files: BTreeMap<String, String> = safe::walk(&dir, &|_| false)
        .into_iter()
        .filter_map(|path| safe::read_text(&dir, &path, safe::MAX_FILE_BYTES).map(|text| (path, text)))
        .collect();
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
