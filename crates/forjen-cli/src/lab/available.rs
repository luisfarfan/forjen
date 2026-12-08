//! Which skills an agent could use where a session worked: the repository's own (written by FORJEN from
//! a pack, or by anyone else) and the user's. Looked at when the session is read, so it says what was
//! there then; names and digests are kept, never a skill's text.

use std::path::{Path, PathBuf};

use forjen_contract::lab::SkillRef;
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
fn skills_in(dir: &Path, scope: &str, pack_of: &dyn Fn(&str) -> String) -> Vec<SkillRef> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(text) = std::fs::read_to_string(entry.path().join("SKILL.md")) else { continue };
        out.push(SkillRef { pack: pack_of(&name), digest: collect::digest(&text), name, scope: scope.into() });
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
        let pack_of = |name: &str| {
            let path = format!("{in_repo}/{name}/SKILL.md");
            lock.as_ref()
                .and_then(|lock| lock.files.iter().find(|f| f.path == path))
                .and_then(|managed| managed.source.split('/').next().map(str::to_string))
                .unwrap_or_default()
        };
        out.extend(skills_in(&top.join(in_repo), "repo", &pack_of));
    }
    // A skill of the repository's wins over the user's of the same name, as agents read them.
    for skill in skills_in(&user, "user", &|_| String::new()) {
        if !out.iter().any(|s| s.name == skill.name) {
            out.push(skill);
        }
    }
    out.sort();
    Some((out, forjen_engine::sys::now()))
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
        let (claude, _) = skills(&cwd, collect::claude::SOURCE, &homes).unwrap();
        let seen: Vec<(&str, &str)> = claude.iter().map(|s| (s.name.as_str(), s.scope.as_str())).collect();
        assert_eq!(seen, [("api", "repo"), ("mine", "user"), ("shared", "repo")]);
        assert_eq!(claude[0].digest, collect::digest("api v1"), "the version is the digest of the text, the same wherever it is copied");
        let (codex, _) = skills(&cwd, collect::codex::SOURCE, &homes).unwrap();
        assert_eq!(codex.len(), 1);
        assert!(skills(&cwd, "other-agent", &homes).is_none());
    }
}
