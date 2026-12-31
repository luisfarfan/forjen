//! What git says of refs and of how two commits relate: read for views of work under way. Answers about
//! two commits never change, so whoever asks may keep them.

use super::{Repo, command, output};

/// A ref that names a commit, and when that commit was made.
#[derive(Clone, Debug, PartialEq)]
pub struct Ref {
    pub name: String,
    pub commit: String,
    pub at: f64,
}

/// Commits of the other side compared by patch before giving up: each costs a diff.
const MAX_COMPARED: u32 = 400;

impl Repo {
    /// The refs matching any of the patterns `git for-each-ref` takes, the newest commit first. `outside`:
    /// only those whose commit is not in the history of that one.
    pub fn refs(&self, patterns: &[String], outside: Option<&str>) -> Vec<Ref> {
        let plain = |p: &&String| p.starts_with("refs/") && !p.contains(char::is_whitespace);
        let wanted: Vec<&str> = patterns.iter().filter(plain).map(String::as_str).collect();
        if wanted.is_empty() {
            return Vec::new();
        }
        let only = outside.map(|tip| format!("--no-merged={tip}"));
        let mut args = vec!["for-each-ref", "--sort=-committerdate", "--format=%(objecttype) %(objectname) %(committerdate:unix) %(refname)"];
        args.extend(only.as_deref());
        args.extend(wanted);
        let out = self.run(&args).unwrap_or_default();
        String::from_utf8_lossy(&out)
            .lines()
            .filter_map(|line| {
                let mut fields = line.strip_prefix("commit ")?.splitn(3, ' ');
                let (commit, at, name) = (fields.next()?, fields.next()?, fields.next()?);
                Some(Ref { name: name.into(), commit: commit.into(), at: at.parse().ok()? })
            })
            .collect()
    }

    /// Whether `commit` is in the history of `tip`; none when git cannot tell.
    pub fn contains(&self, tip: &str, commit: &str) -> Option<bool> {
        let status = output(command(&self.root).args(["merge-base", "--is-ancestor", commit, tip]), self.limit)?.status;
        match status.code() {
            Some(0) => Some(true),
            Some(1) => Some(false),
            _ => None,
        }
    }

    /// How many commits `tip` has that `base` does not.
    pub fn ahead(&self, base: &str, tip: &str) -> Option<u32> {
        self.line(&["rev-list", "--count", &format!("{base}..{tip}")])?.parse().ok()
    }

    /// Whether each change between the history of `tip` and `commit` is in `tip` under another commit, by
    /// patch. None when there is nothing to compare, or too much.
    pub fn equivalent(&self, tip: &str, commit: &str) -> Option<bool> {
        if self.ahead(commit, tip)? > MAX_COMPARED || self.ahead(tip, commit)? > MAX_COMPARED {
            return None;
        }
        let out = self.run(&["cherry", tip, commit])?;
        let text = String::from_utf8_lossy(&out);
        let mut lines = text.lines().peekable();
        lines.peek()?;
        Some(lines.all(|line| line.starts_with("- ")))
    }

    /// The last `limit` commits of a history, the newest first.
    pub fn recent(&self, tip: &str, limit: u32) -> Vec<String> {
        let out = self.run(&["rev-list", &format!("--max-count={limit}"), tip, "--"]).unwrap_or_default();
        String::from_utf8_lossy(&out).lines().map(str::to_string).collect()
    }

    /// The repository as its remote names it (`owner/name`, any depth of groups), whatever the protocol.
    pub fn remote_name(&self) -> Option<String> {
        remote_name(&self.line(&["remote", "get-url", "origin"])?)
    }
}

fn remote_name(url: &str) -> Option<String> {
    let path = match url.split_once("://") {
        Some((scheme, rest)) if scheme != "file" => rest.split_once('/')?.1,
        Some(_) => return None,
        // `git@host:owner/name.git`; a path on this machine names no remote repository.
        None => url.split_once(':').filter(|(host, _)| !host.contains('/'))?.1,
    };
    let name = path.trim_matches('/').trim_end_matches(".git");
    (name.contains('/') && !name.contains(char::is_whitespace)).then(|| name.to_string())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    pub fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    pub fn commit(dir: &Path, file: &str) -> String {
        std::fs::write(dir.join(file), file).unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-qm", file]);
        git(dir, &["rev-parse", "HEAD"])
    }

    #[test]
    fn a_remote_is_named_the_same_by_each_protocol_and_a_path_names_none() {
        for url in ["git@github.com:acme/api.git", "https://github.com/acme/api", "ssh://git@github.com/acme/api.git"] {
            assert_eq!(remote_name(url).as_deref(), Some("acme/api"), "{url}");
        }
        assert_eq!(remote_name("https://user:secret@gitlab.example.com/group/sub/api.git").as_deref(), Some("group/sub/api"));
        for url in ["/srv/git/api.git", "../api", "file:///srv/git/api.git"] {
            assert_eq!(remote_name(url), None, "{url}");
        }
    }

    #[test]
    fn a_cherry_picked_change_is_equivalent_and_not_contained() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(dir, &["init", "-q", "-b", "main"]);
        commit(dir, "one");
        git(dir, &["checkout", "-qb", "work"]);
        let made = commit(dir, "two");
        git(dir, &["checkout", "-q", "main"]);
        commit(dir, "three");
        git(dir, &["cherry-pick", &made]);
        let repo = Repo::discover(dir).unwrap().unwrap();
        let tip = repo.head().unwrap();
        assert_eq!((repo.contains(&tip, &made), repo.equivalent(&tip, &made)), (Some(false), Some(true)));
        assert_eq!(repo.ahead(&tip, &made), Some(1));
        git(dir, &["checkout", "-q", "work"]);
        let more = commit(dir, "four");
        assert_eq!(repo.equivalent(&tip, &more), Some(false), "a change that is not there is not there");
        assert_eq!(repo.contains(&tip, &"0".repeat(40)), None, "a commit this clone does not have is unknown, not absent");
        let refs = repo.refs(&["refs/heads/*".into()], Some(&tip));
        assert_eq!(refs.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["refs/heads/work"]);
        assert!(repo.refs(&["--exec=x".into()], None).is_empty(), "only a ref pattern reaches git");
    }
}
