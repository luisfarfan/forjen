//! What a pack gives the agents of a repository: skills with the files beside them, rules and commands,
//! and which repositories get each one.

use std::collections::BTreeMap;

use forjen_contract::pack::{Distribution, PackManifest, Receiver, Status};

/// The kinds of item a pack writes where agents read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AgentFile {
    /// `skills/<name>/SKILL.md`: listed in every session, read when it applies.
    Skill,
    /// `skills/<name>/<path>`: a file the skill sends its reader to (a reference, a template, a script to
    /// run by hand). Written beside the skill; FORJEN never runs it.
    SkillFile,
    /// `rules/<name>.md`: read in every session, or when one of the paths it names is touched.
    Rule,
    /// `commands/<name>.md`: a command a person types in Claude Code (`/name`).
    Command,
}

/// Plain names: `a-z`, digits, `-`, `_`. `forjen-` is kept for what the tool itself installs.
fn plain(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// A part of a path inside a skill: no hidden files, nothing that climbs.
fn plain_part(part: &str) -> bool {
    !part.is_empty() && !part.starts_with('.') && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The item a path of a pack is: its kind, its name, and its path inside the item (`SKILL.md`,
/// `references/api.md`, or the file of a rule or a command).
/// How deep the files beside a skill's `SKILL.md` may go (`references/a/b/c/d/e.md` is six).
pub const MAX_SKILL_DEPTH: usize = 6;

/// The skills FORJEN itself writes: a pack may not carry these names. Any other `forjen-` name is a team's.
pub const CORE_SKILLS: &[&str] = &["forjen-start", "forjen-improve", "forjen-maintain", "forjen-evolve", "forjen-harness"];

pub fn agent_file(path: &str) -> Option<(AgentFile, &str, &str)> {
    let parts: Vec<&str> = path.split('/').collect();
    let (kind, name, rel) = match parts.as_slice() {
        ["skills", name, "SKILL.md"] => (AgentFile::Skill, *name, "SKILL.md"),
        ["skills", name, rest @ ..] if (1..=MAX_SKILL_DEPTH).contains(&rest.len()) && rest.iter().all(|p| plain_part(p)) => {
            (AgentFile::SkillFile, *name, &path["skills/".len() + name.len() + 1..])
        }
        ["rules", file] => (AgentFile::Rule, file.strip_suffix(".md")?, *file),
        ["commands", file] => (AgentFile::Command, file.strip_suffix(".md")?, *file),
        _ => return None,
    };
    (plain(name) && !CORE_SKILLS.contains(&name)).then_some((kind, name, rel))
}

/// One file of an item of a pack, with how its item is distributed.
#[derive(Clone, Debug)]
pub struct PackFile {
    pub pack: String,
    pub kind: AgentFile,
    pub name: String,
    pub rel: String,
    pub text: String,
    pub distribution: Distribution,
}

impl PackFile {
    /// Where it comes from, as the lock records it.
    pub fn source(&self) -> String {
        match self.kind {
            AgentFile::Skill | AgentFile::SkillFile => format!("{}/skills/{}/{}", self.pack, self.name, self.rel),
            AgentFile::Rule => format!("{}/rules/{}", self.pack, self.rel),
            AgentFile::Command => format!("{}/commands/{}", self.pack, self.rel),
        }
    }

    /// Whether the repository gets it, for this agent.
    pub fn for_receiver(&self, receiver: &Receiver) -> Result<bool, String> {
        self.distribution.selects(&format!("{}/{}", self.pack, self.name), receiver)
    }
}

/// The entry of an item in the manifest, or the default: active, for every repository.
pub fn distribution(manifest: &PackManifest, kind: AgentFile, name: &str) -> Distribution {
    let entries = match kind {
        AgentFile::Skill | AgentFile::SkillFile => &manifest.skills,
        AgentFile::Rule => &manifest.rules,
        AgentFile::Command => &manifest.commands,
    };
    entries.get(name).cloned().unwrap_or_default()
}

/// Every file of every item of a pack.
pub fn files_of(pack: &str, manifest: &PackManifest, files: &BTreeMap<String, String>) -> Vec<PackFile> {
    files
        .iter()
        .filter_map(|(path, text)| {
            let (kind, name, rel) = agent_file(path)?;
            Some(PackFile {
                pack: pack.into(),
                kind,
                name: name.into(),
                rel: rel.into(),
                text: text.clone(),
                distribution: distribution(manifest, kind, name),
            })
        })
        .collect()
}

/// The entries of a manifest agree with its files: each names an item the pack holds (a retired one may
/// have left), and none requires and excludes the same tag.
pub fn validate(manifest: &PackManifest, files: &BTreeMap<String, String>) -> Result<(), String> {
    let has = |kind: AgentFile, name: &str| files.keys().filter_map(|p| agent_file(p)).any(|(k, n, _)| k == kind && n == name);
    let groups = [
        ("skills", AgentFile::Skill, &manifest.skills),
        ("rules", AgentFile::Rule, &manifest.rules),
        ("commands", AgentFile::Command, &manifest.commands),
    ];
    for (group, kind, entries) in groups {
        for (name, entry) in entries.iter() {
            if !has(kind, name) && entry.status != Status::Retired {
                return Err(format!("pack.toml: [{group}.{name}] names nothing the pack holds"));
            }
            entry_holds(group, name, entry)?;
            dependents_hold(group, name, entry, entries, &|n| has(kind, n))?;
        }
    }
    for path in files.keys() {
        if let Some((AgentFile::SkillFile, name, _)) = agent_file(path)
            && !files.contains_key(&format!("skills/{name}/SKILL.md"))
        {
            return Err(format!("{path}: a file of a skill sits beside its SKILL.md, and skills/{name}/SKILL.md is not there"));
        }
    }
    Ok(())
}

/// What one entry says is coherent on its own.
fn entry_holds(group: &str, name: &str, entry: &Distribution) -> Result<(), String> {
    if let Some(tag) = entry.requires.iter().find(|t| entry.excludes.contains(t)) {
        return Err(format!("pack.toml: [{group}.{name}] requires and excludes {tag:?}"));
    }
    if entry.consumers.is_empty() {
        return Err(format!("pack.toml: [{group}.{name}] has no consumers (`_all` for every repository)"));
    }
    // A selector names a repository, an id or a tag exactly: a wildcard would match nothing, silently. Any
    // other character may be in a folder name, which `harness import` writes here.
    if let Some(bad) = entry.consumers.iter().find(|c| c.trim().is_empty() || c.trim() != c.as_str() || c.contains(['*', '?'])) {
        return Err(format!(
            "pack.toml: [{group}.{name}] consumers {bad:?} is not a selector: a consumer is a repository, an id or a tag, \
             matched exactly, or `_all` for every repository"
        ));
    }
    if group != "skills" && !entry.agents.is_empty() && !entry.agents.iter().any(|a| a == "claude") {
        return Err(format!(
            "pack.toml: [{group}.{name}] is only for {}, which reads no {group} of its own: no repository would receive it",
            entry.agents.join(", ")
        ));
    }
    if entry.critical && entry.status == Status::Retired {
        return Err(format!("pack.toml: [{group}.{name}] is critical and retired: a person decides one or the other"));
    }
    Ok(())
}

/// The items that rely on this one exist, and none of them is left active without it.
fn dependents_hold(
    group: &str,
    name: &str,
    entry: &Distribution,
    entries: &BTreeMap<String, Distribution>,
    held: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    for user in &entry.used_by {
        let status = entries.get(user).map(|e| e.status);
        if status.is_none() && !held(user) {
            return Err(format!("pack.toml: [{group}.{name}] is used by {user:?}, which the pack does not have"));
        }
        if entry.status == Status::Retired && status != Some(Status::Retired) {
            return Err(format!("pack.toml: [{group}.{name}] is retired while {user:?}, which uses it, is not"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_each_path_of_a_pack_is() {
        assert_eq!(agent_file("skills/release/SKILL.md"), Some((AgentFile::Skill, "release", "SKILL.md")));
        assert_eq!(agent_file("skills/release/references/api.md"), Some((AgentFile::SkillFile, "release", "references/api.md")));
        assert_eq!(agent_file("rules/10-commits.md"), Some((AgentFile::Rule, "10-commits", "10-commits.md")));
        assert_eq!(agent_file("commands/ship.md"), Some((AgentFile::Command, "ship", "ship.md")));
        // As deep as the files of Engineering's skills go (scripts/data/fonts/…), and no deeper.
        assert_eq!(agent_file("skills/a/b/c/d/e/f/g.md").map(|(k, ..)| k), Some(AgentFile::SkillFile));
        assert_eq!(agent_file("skills/forjen-deploy/SKILL.md").map(|(k, ..)| k), Some(AgentFile::Skill), "a team's own forjen- name");
        for refused in [
            "skills/forjen-start/SKILL.md",
            "skills/Release/SKILL.md",
            "skills/a/.env",
            "skills/a/../b.md",
            "skills/a/b/c/d/e/f/g/h.md",
            "rules/x.txt",
        ] {
            assert_eq!(agent_file(refused), None, "{refused}");
        }
    }

    #[test]
    fn entries_must_agree_with_the_files() {
        let files = BTreeMap::from([("skills/a/SKILL.md".to_string(), String::new()), ("skills/b/notes.md".to_string(), String::new())]);
        let manifest = |extra: &str| toml::from_str::<PackManifest>(&format!("name = \"p\"\nversion = \"1\"\nlicense = \"x\"\n{extra}")).unwrap();
        let only_a = BTreeMap::from([("skills/a/SKILL.md".to_string(), String::new())]);
        assert!(validate(&manifest(""), &files).unwrap_err().contains("skills/b/SKILL.md is not there"));
        assert!(validate(&manifest("[skills.gone]\n"), &only_a).is_err());
        assert!(validate(&manifest("[skills.gone]\nstatus = \"retired\"\n"), &only_a).is_ok(), "a retired skill may have left the pack");
        assert!(validate(&manifest("[skills.a]\nrequires = [\"x\"]\nexcludes = [\"x\"]\n"), &only_a).is_err());
        assert!(validate(&manifest("[skills.a]\nconsumers = []\n"), &only_a).is_err());
        for pattern in ["*", "api-*", "svc?", "", " ", " web"] {
            let refused = validate(&manifest(&format!("[skills.a]\nconsumers = [{pattern:?}]\n")), &only_a).unwrap_err();
            assert!(refused.contains("`_all`"), "{refused}");
        }
        for folder in ["billing api", "svc[legacy]", "git:0123abcd", "_all"] {
            assert!(validate(&manifest(&format!("[skills.a]\nconsumers = [{folder:?}]\n")), &only_a).is_ok(), "{folder}");
        }
    }

    #[test]
    fn what_other_items_rely_on_or_the_team_cannot_lose_stays() {
        let files = BTreeMap::from([("skills/a/SKILL.md".to_string(), String::new()), ("skills/b/SKILL.md".to_string(), String::new())]);
        let manifest = |extra: &str| toml::from_str::<PackManifest>(&format!("name = \"p\"\nversion = \"1\"\nlicense = \"x\"\n{extra}")).unwrap();
        assert!(validate(&manifest("[skills.a]\nused_by = [\"b\"]\n"), &files).is_ok());
        assert!(validate(&manifest("[skills.a]\nused_by = [\"nobody\"]\n"), &files).unwrap_err().contains("does not have"));
        let orphaned = validate(&manifest("[skills.a]\nstatus = \"retired\"\nused_by = [\"b\"]\n"), &files).unwrap_err();
        assert!(orphaned.contains("retired while \"b\""), "{orphaned}");
        let both = "[skills.a]\nstatus = \"retired\"\nused_by = [\"b\"]\n[skills.b]\nstatus = \"retired\"\n";
        assert!(validate(&manifest(both), &files).is_ok(), "retired together");
        assert!(validate(&manifest("[skills.a]\nstatus = \"retired\"\ncritical = true\n"), &files).unwrap_err().contains("critical"));
        let rule = BTreeMap::from([("rules/style.md".to_string(), String::new())]);
        let codex_only = validate(&manifest("[rules.style]\nagents = [\"codex\"]\n"), &rule).unwrap_err();
        assert!(codex_only.contains("no repository would receive it"), "a rule nobody can read is said, not dropped: {codex_only}");
    }
}
