//! Which skills an agent could use where a session worked: the repository's own (written by FORJEN from
//! a pack, or by anyone else) and the user's. Recorded when a session starts (FORJEN's session-start hook,
//! `forjen lab snapshot`): what it had. Without that record, looked at when the session is read, and said
//! to be inferred. Names, digests, packs and versions are kept, never a skill's text.

use std::path::{Path, PathBuf};

use forjen_contract::lab::{Availability, Inventory, Place, SkillRef};
use forjen_lab::collect;

/// Where each agent keeps the user's own skills.
pub struct Homes {
    pub claude: PathBuf,
    pub codex: PathBuf,
}

/// The top of the working tree a directory is in: where its `.git` is (a directory, or a worktree's file).
fn top(cwd: &Path) -> Option<&Path> {
    cwd.ancestors().find(|dir| dir.join(".git").exists())
}

/// `<dir>/<name>/SKILL.md` for every skill under a directory, with the digest of its text.
fn skills_in(dir: &Path, scope: &str, pack_of: &dyn Fn(&str) -> (String, String)) -> Vec<SkillRef> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(text) = std::fs::read_to_string(entry.path().join("SKILL.md")) else { continue };
        let (pack, version) = pack_of(&name);
        out.push(SkillRef { pack, version, digest: collect::digest(&text), name, scope: scope.into() });
    }
    out
}

/// The skills an agent of `source` could use in `cwd`, and when they were looked at. None for an agent
/// the lab does not know.
pub fn skills(cwd: &str, source: &str, homes: &Homes) -> Option<collect::Available> {
    let (in_repo, user) = match source {
        collect::claude::SOURCE => (".claude/skills", homes.claude.join("skills")),
        collect::codex::SOURCE => (".agents/skills", homes.codex.join("skills")),
        _ => return None,
    };
    let mut out = Vec::new();
    if let Some(top) = top(Path::new(cwd)) {
        let lock = crate::context::Ctx::locate(top).ok().and_then(|ctx| ctx.lock().ok().flatten());
        // The pack that wrote a skill, and the version of it the repository's lock records.
        let pack_of = |name: &str| {
            let path = format!("{in_repo}/{name}/SKILL.md");
            let Some(lock) = lock.as_ref() else { return Default::default() };
            let pack = lock.files.iter().find(|f| f.path == path).and_then(|m| m.source.split('/').next()).unwrap_or_default();
            let version = lock.packs.iter().find(|p| p.name == pack).map(|p| p.version.clone()).unwrap_or_default();
            (pack.to_string(), version)
        };
        out.extend(skills_in(&top.join(in_repo), "repo", &pack_of));
    }
    // A skill of the repository's wins over the user's of the same name, as agents read them.
    for skill in skills_in(&user, "user", &|_| Default::default()) {
        if !out.iter().any(|s| s.name == skill.name) {
            out.push(skill);
        }
    }
    out.sort();
    Some((out, forjen_engine::sys::now(), Availability::Inferred))
}

fn inventory_dir() -> PathBuf {
    super::dir().join("inventory")
}

fn inventory_file(session: &str) -> PathBuf {
    inventory_dir().join(format!("{}.json", collect::digest(session)))
}

/// What a session had when it started, if it was recorded then.
pub fn recorded(session: &str) -> Option<collect::Available> {
    let inventory: Inventory = super::read_json(&inventory_file(session)).ok()?;
    (inventory.session == session).then_some((inventory.available, inventory.at, Availability::Observed))
}

/// Where a session started, if that was recorded then (FORJEN 0.12.0 and later).
pub fn recorded_place(session: &str) -> Option<Place> {
    let inventory: Inventory = super::read_json(&inventory_file(session)).ok()?;
    (inventory.session == session).then_some(inventory.place?)
}

/// Whether another organization's lab on this machine (or the lab of no organization) recorded the session
/// as it started: then it is that one's, whatever a branch of the same name says here.
pub fn recorded_elsewhere(session: &str) -> bool {
    let file = format!("{}.json", collect::digest(session));
    let mine = inventory_dir();
    let machine = crate::context::machine_home();
    let orgs = std::fs::read_dir(machine.join("orgs")).into_iter().flatten().flatten().map(|e| e.path().join("lab").join("inventory"));
    std::iter::once(machine.join("lab").join("inventory"))
        .chain(orgs)
        .filter(|dir| *dir != mine)
        .any(|dir| super::read_json::<Inventory>(&dir.join(&file)).is_ok_and(|inventory| inventory.session == session))
}

/// The organization a working directory's repository names in its profile (none: empty), and the
/// repository, as they are now.
pub fn place_of(cwd: &str) -> Place {
    let identity = match top(Path::new(cwd)).map(crate::organization::identity::of) {
        Some(crate::organization::identity::Identity::Known(id)) => id,
        _ => String::new(),
    };
    let org = crate::context::Ctx::locate(Path::new(cwd)).ok().and_then(|ctx| crate::context::profile_org(&ctx)).unwrap_or_default();
    Place { org, repo: super::ingest::repository(cwd), identity }
}

/// The agent's own name for the session, as a hook is given it.
fn session_id(payload: &serde_json::Value) -> Option<&str> {
    ["session_id", "sessionId", "thread_id"].iter().find_map(|key| payload.get(*key)?.as_str()).filter(|id| !id.is_empty())
}

/// Records what an agent could use as a session starts, from what its session-start hook is given (`cwd`,
/// `session_id`). Only where the lab is in use on this machine (`$FORJEN_HOME/lab` exists): a hook never
/// starts it. Never fails a session: what cannot be recorded is not.
pub fn record(agent: &str, payload: &serde_json::Value, homes: &Homes) -> Option<PathBuf> {
    let source = match agent {
        "claude" | "claude-code" => collect::claude::SOURCE,
        "codex" => collect::codex::SOURCE,
        _ => return None,
    };
    if !super::dir().is_dir() {
        return None;
    }
    let id = session_id(payload)?;
    let cwd =
        payload.get("cwd").and_then(|v| v.as_str()).map(str::to_string).or_else(|| std::env::current_dir().ok().map(|d| d.display().to_string()))?;
    let session = format!("{source}:{id}");
    let file = inventory_file(&session);
    // The hook fires again on a resumed, cleared or compacted session, with the same id: what the session
    // had is what it had when it began, recorded once.
    if file.exists() {
        return None;
    }
    let (available, at, _) = skills(&cwd, source, homes)?;
    let place = Some(place_of(&cwd));
    super::write_json(&file, &Inventory { schema: forjen_contract::SCHEMA, session, at, available, place }).ok()?;
    Some(file)
}

/// Lets go of what was recorded before `cutoff` (Unix seconds).
pub fn forget_before(cutoff: f64) -> usize {
    let mut gone = 0;
    for entry in std::fs::read_dir(inventory_dir()).into_iter().flatten().flatten() {
        let old = super::read_json::<Inventory>(&entry.path()).is_ok_and(|i| i.at < cutoff);
        if old && std::fs::remove_file(entry.path()).is_ok() {
            gone += 1;
        }
    }
    gone
}

/// Where this user's agents keep their skills.
pub fn homes() -> Homes {
    Homes { claude: super::env_dir("CLAUDE_CONFIG_DIR", ".claude"), codex: super::env_dir("CODEX_HOME", ".codex") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repositorys_skills_and_the_users_with_where_each_came_from() {
        let dir = tempfile::tempdir().unwrap();
        let put = |path: &str, text: &str| {
            let full = dir.path().join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        };
        put("repo/.git/HEAD", "ref: refs/heads/main\n");
        put("repo/.claude/skills/api/SKILL.md", "api v1");
        put("repo/.claude/skills/shared/SKILL.md", "repo's");
        put("claude/skills/shared/SKILL.md", "user's");
        put("claude/skills/mine/SKILL.md", "mine");
        put("repo/.agents/skills/api/SKILL.md", "api v1");
        let homes = Homes { claude: dir.path().join("claude"), codex: dir.path().join("codex") };
        let cwd = dir.path().join("repo/src").to_string_lossy().into_owned();
        let (claude, _, how) = skills(&cwd, collect::claude::SOURCE, &homes).unwrap();
        assert_eq!(how, Availability::Inferred, "looked at now, not when a session started");
        let seen: Vec<(&str, &str)> = claude.iter().map(|s| (s.name.as_str(), s.scope.as_str())).collect();
        assert_eq!(seen, [("api", "repo"), ("mine", "user"), ("shared", "repo")]);
        assert_eq!(claude[0].digest, collect::digest("api v1"), "the version is the digest of the text, the same wherever it is copied");
        let (codex, ..) = skills(&cwd, collect::codex::SOURCE, &homes).unwrap();
        assert_eq!(codex.len(), 1);
        assert!(skills(&cwd, "other-agent", &homes).is_none());
    }
}
