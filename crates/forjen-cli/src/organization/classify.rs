//! Knowledge classification (D5): every agent file a repository holds gets exactly one class. The files
//! are read as text and never run; a symbolic link is not a file here.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use forjen_contract::harness::{AgentFile, KnowledgeClass};
use forjen_static::safe::MAX_FILE_BYTES;

use crate::pack::items::{self, AgentFile as Item};

/// Agent files that sit at a known place of a repository.
const FILES: &[&str] = &["AGENTS.md", "CLAUDE.md", "GEMINI.md", ".cursorrules", ".windsurfrules", ".mcp.json", ".github/copilot-instructions.md"];
/// Directories that hold agent configuration, read to a bounded depth.
const DIRS: &[&str] = &[".claude", ".codex", ".agents", ".cursor", ".gemini"];
const MAX_DEPTH: usize = 6;

/// Files whose name says they configure a tool instead of teaching an agent.
const ADAPTER_NAMES: &[&str] = &["settings.json", "settings.local.json", ".mcp.json", "mcp.json", "config.toml", "hooks.json"];
const ADAPTER_DIRS: &[&str] = &["hooks", "scripts", "bin"];
const SCRIPT_EXTENSIONS: &[&str] = &["sh", "bash", "zsh", "fish", "py", "js", "mjs", "cjs", "ts", "rb", "pl", "ps1", "bat", "cmd"];

/// The agent files of the working tree at `root`, sorted by path. `locked` is what FORJEN's lock says it
/// wrote here: path to hash. A locked file whose content changed since is a person's.
pub fn agent_files(root: &Path, locked: &BTreeMap<String, String>) -> Vec<AgentFile> {
    let mut paths: BTreeSet<String> = FILES.iter().map(|p| (*p).to_string()).collect();
    for dir in DIRS {
        list(root, dir, 0, &mut paths);
    }
    paths.iter().filter_map(|path| classify_file(root, path, locked)).collect()
}

/// Every entry below `dir`, links skipped, by relative path.
fn list(root: &Path, dir: &str, depth: usize, out: &mut BTreeSet<String>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(root.join(dir)) else {
        return;
    };
    for entry in entries.flatten() {
        let (Some(name), Ok(kind)) = (entry.file_name().to_str().map(str::to_string), entry.file_type()) else {
            continue;
        };
        let rel = format!("{dir}/{name}");
        if kind.is_dir() {
            list(root, &rel, depth + 1, out);
        } else if kind.is_file() {
            out.insert(rel);
        }
    }
}

/// What a file holds, as far as it can be read: its bytes' hash, its text, whether it is executable.
struct Read {
    sha256: Option<String>,
    text: Option<String>,
    executable: bool,
}

fn read(root: &Path, path: &str) -> Option<Read> {
    let full = forjen_static::safe::resolve(root, path).ok()?;
    let meta = fs::symlink_metadata(&full).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let executable = is_executable(&meta);
    if meta.len() > MAX_FILE_BYTES {
        return Some(Read { sha256: None, text: None, executable });
    }
    let bytes = fs::read(&full).ok()?;
    let sha256 = Some(forjen_static::packs::sha256_hex(&bytes));
    let text = (!bytes.contains(&0)).then(|| String::from_utf8_lossy(&bytes).into_owned());
    Some(Read { sha256, text, executable })
}

#[cfg(unix)]
fn is_executable(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &fs::Metadata) -> bool {
    false
}

fn classify_file(root: &Path, path: &str, locked: &BTreeMap<String, String>) -> Option<AgentFile> {
    let read = read(root, path)?;
    if let Some(line) = read.text.as_deref().and_then(|text| credential_line(path, text)) {
        return Some(AgentFile { path: path.into(), class: KnowledgeClass::SecretBearing, sha256: None, line: Some(line) });
    }
    let owned = read.sha256.as_ref().is_some_and(|sha| locked.get(path) == Some(sha));
    let class = classify(path, read.text.as_deref(), read.executable, owned);
    Some(AgentFile { path: path.into(), class, sha256: read.sha256, line: None })
}

/// The line of the first credential-shaped value, by the same judgement a pack's files pass.
fn credential_line(path: &str, text: &str) -> Option<u32> {
    let files = BTreeMap::from([(path.to_string(), text.to_string())]);
    let held = crate::pack::credentials(&files, &|| forjen_engine::redact::Redactor::new(&[], std::iter::empty()));
    held.first()?.rsplit_once(':')?.1.parse().ok()
}

/// The one class of a file that holds no credential.
fn classify(path: &str, text: Option<&str>, executable: bool, owned: bool) -> KnowledgeClass {
    let segments: Vec<&str> = path.split('/').collect();
    let name = segments.last().copied().unwrap_or_default();
    let core = item_path(path).and_then(|rest| rest.strip_prefix("skills/").map(|r| r.split('/').next().unwrap_or_default().to_string()));
    if owned || core.is_some_and(|n| items::CORE_SKILLS.contains(&n.as_str())) {
        return KnowledgeClass::ForjenOwned;
    }
    let script = name.rsplit_once('.').is_some_and(|(_, ext)| SCRIPT_EXTENSIONS.contains(&ext)) || text.is_none_or(|t| t.starts_with("#!"));
    let configures = ADAPTER_NAMES.contains(&name) || segments[..segments.len() - 1].iter().any(|s| ADAPTER_DIRS.contains(s));
    if executable || script || configures {
        return KnowledgeClass::Adapter;
    }
    match (item_path(path), text) {
        (Some(item), Some(text)) if items::agent_file(&item).is_some_and(|(kind, ..)| !(kind == Item::Rule && names_paths(text))) => {
            KnowledgeClass::Portable
        }
        _ => KnowledgeClass::RepoSpecific,
    }
}

/// Where the same item would be in a pack: skills, rules and commands, whatever agent reads them.
pub(super) fn item_path(path: &str) -> Option<String> {
    let rest = [".claude/", ".agents/", ".codex/"].iter().find_map(|prefix| path.strip_prefix(prefix))?;
    let (kind, _) = rest.split_once('/')?;
    ["skills", "rules", "commands"].contains(&kind).then(|| rest.to_string())
}

/// A rule whose front matter names `paths` applies to this repository's files: it is not portable.
fn names_paths(text: &str) -> bool {
    let Some(body) = text.strip_prefix("---") else {
        return false;
    };
    body.lines().skip(1).take_while(|l| l.trim_end() != "---").any(|l| l.trim_start().starts_with("paths:"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(path: &str, text: &str) -> KnowledgeClass {
        classify(path, Some(text), false, false)
    }

    #[test]
    fn each_kind_of_file_gets_its_class() {
        assert_eq!(class(".claude/skills/review/SKILL.md", "---\nname: review\n---\nRead the diff."), KnowledgeClass::Portable);
        assert_eq!(class(".claude/skills/review/references/a.md", "notes"), KnowledgeClass::Portable);
        assert_eq!(class(".claude/commands/ship.md", "Ship it."), KnowledgeClass::Portable);
        assert_eq!(class(".claude/rules/style.md", "Keep it short."), KnowledgeClass::Portable);
        assert_eq!(class(".claude/rules/api.md", "---\npaths:\n  - src/api/**\n---\nNo raw SQL."), KnowledgeClass::RepoSpecific);
        assert_eq!(class("AGENTS.md", "This repo."), KnowledgeClass::RepoSpecific);
        assert_eq!(class(".claude/settings.json", "{}"), KnowledgeClass::Adapter);
        assert_eq!(class(".claude/skills/review/scripts/run.sh", "echo"), KnowledgeClass::Adapter);
        assert_eq!(class(".claude/hooks/pre.md", "x"), KnowledgeClass::Adapter);
        assert_eq!(class(".claude/skills/forjen-start/SKILL.md", "x"), KnowledgeClass::ForjenOwned);
        assert_eq!(classify(".claude/commands/x.md", None, false, false), KnowledgeClass::Adapter, "binary or too large");
        assert_eq!(classify(".claude/commands/x.md", Some("x"), true, false), KnowledgeClass::Adapter, "executable");
        assert_eq!(classify("AGENTS.md", Some("x"), false, true), KnowledgeClass::ForjenOwned);
        assert_eq!(class(".claude/skills/forjen-deploy/SKILL.md", "Deploy our way."), KnowledgeClass::Portable, "a team's own forjen- name");
        assert_eq!(class(".claude/skills/forjen-harness/SKILL.md", "x"), KnowledgeClass::ForjenOwned);
    }
}
