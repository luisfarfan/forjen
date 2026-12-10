//! The versions of a local pack this machine has held. A pack that changes takes a new version; the one
//! it replaces is kept, so that going back is one command and the repositories follow with `update`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use forjen_contract::exit;
use forjen_static::packs;
use serde::{Deserialize, Serialize};

use crate::context;

fn dir(name: &str) -> PathBuf {
    context::home().join("pack-history").join(name)
}

/// One line of a pack's history: when a version was put aside or brought back.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Entry {
    at: String,
    version: String,
    sha256: String,
    event: String,
}

/// The identity of a pack's files: the same as the lock records.
pub fn identity(files: &BTreeMap<String, String>) -> String {
    let content: String = files.iter().map(|(path, text)| format!("{path}\0{}\0", packs::sha256_hex(text.as_bytes()))).collect();
    packs::sha256_hex(content.as_bytes())
}

pub(crate) fn version_of(files: &BTreeMap<String, String>) -> String {
    files.get("pack.toml").and_then(|text| toml::from_str::<forjen_contract::pack::PackManifest>(text).ok()).map(|m| m.version).unwrap_or_default()
}

fn entries(name: &str) -> Vec<Entry> {
    let text = std::fs::read_to_string(dir(name).join("index.jsonl")).unwrap_or_default();
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

fn note(name: &str, entry: &Entry) -> Result<(), String> {
    let path = dir(name).join("index.jsonl");
    std::fs::create_dir_all(dir(name)).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    writeln!(file, "{}", serde_json::to_string(entry).unwrap_or_default()).map_err(|e| format!("{}: {e}", path.display()))
}

fn stored(name: &str, version: &str, sha: &str) -> PathBuf {
    dir(name).join(format!("{version}-{}", &sha[..12]))
}

/// Puts a version aside, once.
/// A kept copy as it is on disk, if it is still exactly what was kept.
fn kept(name: &str, version: &str, sha: &str) -> Result<BTreeMap<String, String>, String> {
    let place = stored(name, version, sha);
    let files = super::source::read(&place).map_err(|why| format!("the kept copy of {name} {version} cannot be read: {why}"))?;
    if identity(&files) != sha {
        return Err(format!("the kept copy of {name} {version} is not what was kept: it was changed after it was kept"));
    }
    Ok(files)
}

/// Keeps a version once, whole and read-only: written apart, then renamed into place. A copy already
/// kept is checked, never written over.
fn keep(name: &str, files: &BTreeMap<String, String>, event: &str) -> Result<(), String> {
    let (version, sha) = (version_of(files), identity(files));
    let place = stored(name, &version, &sha);
    if place.exists() {
        kept(name, &version, &sha)?;
    } else {
        let staging = dir(name).join(format!(".{version}-{}.{}", &sha[..12], std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        for (path, text) in files {
            let file = staging.join(path);
            super::content::write(&file, text)?;
            read_only(&file)?;
        }
        std::fs::rename(&staging, &place).map_err(|e| format!("{}: {e}", place.display()))?;
    }
    note(name, &Entry { at: context::now(), version, sha256: sha, event: event.into() })
}

fn read_only(path: &std::path::Path) -> Result<(), String> {
    let mut permissions = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(path, permissions).map_err(|e| format!("{}: {e}", path.display()))
}

/// Before a pack is replaced: a change needs a new version, and the version replaced is kept.
pub fn before_replacing(name: &str, current: &BTreeMap<String, String>, next: &BTreeMap<String, String>) -> Result<bool, String> {
    if current.is_empty() {
        return Ok(true);
    }
    if identity(current) == identity(next) {
        return Ok(false);
    }
    let (was, will) = (version_of(current), version_of(next));
    if was == will {
        return Err(format!(
            "pack {name} {was} is on this machine with other contents: give the new contents a new version (the lock of each repository records it, and going back needs them apart)"
        ));
    }
    let sha = identity(next);
    if let Some(other) = entries(name).iter().find(|e| e.version == will && e.sha256 != sha) {
        return Err(format!(
            "pack {name} {will} meant other contents on this machine ({}): a version once given is never given to other contents",
            &other.sha256[..12.min(other.sha256.len())]
        ));
    }
    keep(name, current, "replaced")?;
    Ok(true)
}

/// When a person last went back from these exact contents with `forjen pack rollback`, if that is the last
/// thing this machine's history says of them. Contents rolled back from are not installed again by an
/// update: only a new version, or a `forjen pack add` a person runs, brings them forward.
pub fn rolled_back_from(name: &str, sha: &str) -> Option<String> {
    entries(name).into_iter().rev().find(|e| e.sha256 == sha).filter(|e| e.event == "rolled back from").map(|e| e.at)
}

/// The next patch version (`1.2.3` → `1.2.4`), for a pack saved again under the same name.
pub fn next_patch(version: &str) -> String {
    let mut parts: Vec<u64> = version.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    parts.resize(3, 0);
    parts[2] += 1;
    format!("{}.{}.{}", parts[0], parts[1], parts[2])
}

pub fn list(name: &str, json: bool) -> Result<i32, String> {
    let current = super::local_pack(name)?;
    let installed = forjen_contract::pack::PackVersion { version: version_of(&current), sha256: identity(&current) };
    let entries: Vec<forjen_contract::pack::PackHistoryEntry> = entries(name)
        .into_iter()
        .rev()
        .map(|entry| forjen_contract::pack::PackHistoryEntry {
            restorable: entry.event == "restored" || kept(name, &entry.version, &entry.sha256).is_ok(),
            at: entry.at,
            version: entry.version,
            sha256: entry.sha256,
            event: entry.event,
        })
        .collect();
    if json {
        let history = forjen_contract::pack::PackHistory { schema: forjen_contract::SCHEMA, name: name.into(), installed, entries };
        println!("{}", serde_json::to_string_pretty(&history).map_err(|e| e.to_string())?);
        return Ok(exit::PASS);
    }
    println!("{name} {} (installed, {})", installed.version, &installed.sha256[..12]);
    for entry in &entries {
        let state = if entry.restorable { "" } else { "  (kept copy damaged)" };
        println!("  {}  {} ({})  {}{state}", entry.at, entry.version, &entry.sha256[..12.min(entry.sha256.len())], entry.event);
    }
    Ok(exit::PASS)
}

/// Brings back a version kept before: the newest other than the installed one, or `to`.
pub fn rollback(name: &str, to: Option<&str>) -> Result<i32, String> {
    let _turn = super::turn()?;
    super::recover(name)?;
    let current = super::installed(name)?;
    let installed = identity(&current);
    let target = entries(name)
        .into_iter()
        .rev()
        .find(|e| e.sha256 != installed && to.is_none_or(|v| v == e.version))
        .ok_or_else(|| format!("no other version of {name} was kept on this machine{}", to.map(|v| format!(" as {v}")).unwrap_or_default()))?;
    let files = kept(name, &target.version, &target.sha256).map_err(|why| format!("{why}: refused"))?;
    super::validate_pack(&files)?;
    keep(name, &current, "rolled back from")?;
    super::replace(name, &files)?;
    note(name, &Entry { at: context::now(), version: target.version.clone(), sha256: target.sha256, event: "restored".into() })?;
    println!(
        "Restored pack {name} {} (was {}). Run `forjen update --worktrees` in each repository that uses it, or `forjen fleet apply`.",
        target.version,
        version_of(&current)
    );
    Ok(exit::PASS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_a_version_and_never_a_path() {
        let pack = |version: &str| BTreeMap::from([("pack.toml".to_string(), format!("name = \"p\"\nversion = \"{version}\"\nlicense = \"x\"\n"))]);
        assert!(super::super::validate_pack(&pack("1.2.3-rc.1+build.5")).is_ok());
        for bad in ["../../../x", "1.0/2", "", ".1", "1..2", "1 2"] {
            assert!(super::super::validate_pack(&pack(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_saved_pack_counts_its_patch_up() {
        assert_eq!(next_patch("0.1.0"), "0.1.1");
        assert_eq!(next_patch("2"), "2.0.1");
    }

    #[test]
    fn a_change_needs_a_new_version_and_the_same_contents_need_nothing() {
        let pack = |version: &str, body: &str| {
            BTreeMap::from([
                ("pack.toml".to_string(), format!("name = \"p\"\nversion = \"{version}\"\nlicense = \"x\"\n")),
                ("guides/a.md".to_string(), body.to_string()),
            ])
        };
        assert_eq!(before_replacing("p", &BTreeMap::new(), &pack("1.0.0", "a")), Ok(true));
        assert_eq!(before_replacing("p", &pack("1.0.0", "a"), &pack("1.0.0", "a")), Ok(false));
        assert!(before_replacing("p", &pack("1.0.0", "a"), &pack("1.0.0", "b")).unwrap_err().contains("new version"));
    }
}
