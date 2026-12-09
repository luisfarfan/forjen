//! Reading a git repository. The only module that starts a process, and the only process it starts is
//! `git`, with read-only commands and with everything a repository could use to run code switched off
//! (hooks, the file-system monitor, external diff and text conversion drivers, prompts).

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::safe;

pub struct Repo {
    root: PathBuf,
    /// Asked with the root, in the same run of git: every worktree shares it.
    common: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rev {
    Commit(String),
    /// The files on disk, committed or not.
    Worktree,
}

impl Rev {
    pub fn label(&self) -> &str {
        match self {
            Rev::Commit(id) => id,
            Rev::Worktree => "worktree",
        }
    }
}

/// What a change is compared against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    Commit(String),
    /// A repository without history: everything is new.
    Nothing,
}

fn command(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root);
    for setting in ["core.fsmonitor=false", "core.hooksPath=/dev/null", "core.quotePath=false", "diff.external=", "core.pager=cat"] {
        cmd.arg("-c").arg(setting);
    }
    cmd.arg("--no-pager");
    cmd.env("GIT_OPTIONAL_LOCKS", "0").env("GIT_NO_LAZY_FETCH", "1").env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
    cmd.stdin(Stdio::null());
    cmd
}

impl Repo {
    /// The repository that holds `dir`. `Ok(None)` when it is not in one; `Err` when git cannot run.
    pub fn discover(dir: &Path) -> Result<Option<Repo>, String> {
        let ask = |args: &[&str]| command(dir).args(args).output().map_err(|e| format!("git is not available: {e}"));
        let both = ask(&["rev-parse", "--show-toplevel", "--path-format=absolute", "--git-common-dir"])?;
        // git before 2.31 has no --path-format: ask for the top level alone, as before.
        let output = if both.status.success() { both } else { ask(&["rev-parse", "--show-toplevel"])? };
        if !output.status.success() {
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.lines().map(|l| l.trim_end_matches('\r'));
        let root = lines.next().unwrap_or_default().to_string();
        let common = lines.next().filter(|l| !l.is_empty()).map(PathBuf::from);
        Ok(Some(Repo { root: PathBuf::from(root), common }))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn run(&self, args: &[&str]) -> Option<Vec<u8>> {
        let output = command(&self.root).args(args).output().ok()?;
        output.status.success().then_some(output.stdout)
    }

    fn line(&self, args: &[&str]) -> Option<String> {
        let out = String::from_utf8_lossy(&self.run(args)?).trim().to_string();
        (!out.is_empty()).then_some(out)
    }

    /// The directory shared by every worktree of the repository: where local state lives.
    pub fn common_dir(&self) -> Option<PathBuf> {
        self.common.clone().or_else(|| self.line(&["rev-parse", "--path-format=absolute", "--git-common-dir"]).map(PathBuf::from))
    }

    /// The working trees of the repository that exist on disk, the main one first.
    pub fn worktrees(&self) -> Vec<PathBuf> {
        let Some(out) = self.run(&["worktree", "list", "--porcelain", "-z"]) else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&out);
        // One record per tree, its fields separated by NUL: a bare repository has no files to manage.
        let trees = text.split("\0\0").filter(|record| !record.split('\0').any(|field| field == "bare"));
        trees
            .filter_map(|record| record.split('\0').find_map(|field| field.strip_prefix("worktree ")))
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .collect()
    }

    pub fn head(&self) -> Option<String> {
        self.resolve("HEAD")
    }

    pub fn resolve(&self, rev: &str) -> Option<String> {
        if rev.starts_with('-') {
            return None;
        }
        self.line(&["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])
    }

    pub fn tree_of(&self, commit: &str) -> Option<String> {
        self.line(&["rev-parse", "--verify", "--quiet", &format!("{commit}^{{tree}}")])
    }

    pub fn is_shallow(&self) -> bool {
        self.line(&["rev-parse", "--is-shallow-repository"]).as_deref() == Some("true")
    }

    /// The commits reachable from HEAD that have no parent, sorted. Empty when there are no commits.
    pub fn root_commits(&self) -> Vec<String> {
        let out = self.run(&["rev-list", "--max-parents=0", "HEAD"]).unwrap_or_default();
        let mut roots: Vec<String> = String::from_utf8_lossy(&out).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        roots.sort();
        roots
    }

    /// Uncommitted changes or untracked files.
    pub fn is_dirty(&self) -> bool {
        self.run(&["status", "--porcelain", "--untracked-files=normal"]).is_none_or(|out| !out.is_empty())
    }

    pub fn current_branch(&self) -> Option<String> {
        self.line(&["symbolic-ref", "--quiet", "--short", "HEAD"])
    }

    /// The ref a change is measured against: the declared integration branch, else the remote's default
    /// branch, else a conventional name. The remote copy is preferred: it is what others have.
    pub fn integration_ref(&self, declared: &str) -> Option<String> {
        let mut candidates: Vec<String> = Vec::new();
        if declared.is_empty() {
            if let Some(default) = self.line(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]) {
                candidates.push(default);
            }
            for name in ["main", "master"] {
                candidates.push(format!("origin/{name}"));
            }
            candidates.extend(["main".to_string(), "master".to_string()]);
        } else {
            candidates.push(format!("origin/{declared}"));
            candidates.push(declared.to_string());
        }
        candidates.into_iter().find(|c| self.resolve(c).is_some())
    }

    pub fn merge_base(&self, a: &str, b: &str) -> Option<String> {
        self.line(&["merge-base", a, b])
    }

    /// The base of the current change.
    ///
    /// - explicit `--base`: that commit, or an error.
    /// - no commits yet: nothing, everything is new.
    /// - otherwise the merge-base of HEAD with the integration branch. A shallow clone that does not
    ///   hold it, or a repository whose integration branch cannot be found, is an error: FORJEN does
    ///   not guess a base.
    pub fn base(&self, explicit: Option<&str>, declared_branch: &str) -> Result<Base, String> {
        self.base_of(self.head().as_deref(), explicit, declared_branch)
    }

    /// The base of a change that ends at `head`: the commit named, or where `head` left the
    /// integration branch.
    pub fn base_of(&self, head: Option<&str>, explicit: Option<&str>, declared_branch: &str) -> Result<Base, String> {
        if let Some(rev) = explicit {
            return self.resolve(rev).map(Base::Commit).ok_or_else(|| format!("base {rev:?} is not a commit in this repository"));
        }
        let Some(head) = head.map(str::to_string) else {
            return Ok(Base::Nothing);
        };
        let Some(integration) = self.integration_ref(declared_branch) else {
            return Err("cannot find the integration branch: set project.integration_branch in forjen.toml or pass --base".into());
        };
        match self.merge_base(&head, &integration) {
            Some(base) => Ok(Base::Commit(base)),
            None if self.is_shallow() => {
                Err(format!("shallow clone: the history shared with {integration} is missing (git fetch --unshallow, or pass --base)"))
            }
            None => Err(format!("HEAD shares no history with {integration}: pass --base")),
        }
    }

    /// Every regular file of a revision. Links and submodules are left out.
    pub fn paths(&self, rev: &Rev) -> Result<Vec<String>, String> {
        let mut out: Vec<String> = match rev {
            Rev::Commit(id) => {
                let raw = self.run(&["ls-tree", "-r", "-z", "--full-tree", id]).ok_or_else(|| format!("cannot list {id}"))?;
                raw.split(|b| *b == 0)
                    .filter_map(|entry| {
                        let entry = std::str::from_utf8(entry).ok()?;
                        let (meta, path) = entry.split_once('\t')?;
                        let mut fields = meta.split(' ');
                        let (mode, kind) = (fields.next()?, fields.next()?);
                        (kind == "blob" && mode != "120000").then(|| path.to_string())
                    })
                    .collect()
            }
            Rev::Worktree => {
                let raw = self.run(&["ls-files", "-z", "--cached", "--others", "--exclude-standard"]).ok_or("cannot list the working tree")?;
                raw.split(|b| *b == 0)
                    .filter_map(|p| std::str::from_utf8(p).ok())
                    .filter(|p| !p.is_empty())
                    .filter(|p| safe::resolve(&self.root, p).is_ok_and(|full| std::fs::symlink_metadata(full).is_ok_and(|m| m.file_type().is_file())))
                    .map(str::to_string)
                    .collect()
            }
        };
        out.retain(|p| safe::relative(p).is_ok());
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// The text of the given files. Missing, binary and oversized files are left out.
    pub fn read(&self, rev: &Rev, paths: &[String]) -> Result<BTreeMap<String, String>, String> {
        match rev {
            Rev::Worktree => {
                Ok(paths.iter().filter_map(|p| safe::read_text(&self.root, p, safe::MAX_FILE_BYTES).map(|text| (p.clone(), text))).collect())
            }
            Rev::Commit(id) => self.read_blobs(id, paths),
        }
    }

    fn read_blobs(&self, commit: &str, paths: &[String]) -> Result<BTreeMap<String, String>, String> {
        let wanted: Vec<&String> = paths.iter().filter(|p| !p.contains('\n')).collect();
        let mut child = command(&self.root)
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("git cat-file: {e}"))?;
        let mut stdin = child.stdin.take().expect("piped");
        let requests: String = wanted.iter().map(|p| format!("{commit}:{p}\n")).collect();
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(requests.as_bytes());
        });
        let mut reader = BufReader::new(child.stdout.take().expect("piped"));
        let mut out = BTreeMap::new();
        for path in wanted {
            let mut header = String::new();
            reader.read_line(&mut header).map_err(|e| e.to_string())?;
            let fields: Vec<&str> = header.split_whitespace().collect();
            if fields.len() != 3 || fields[1] != "blob" {
                if fields.len() == 3 {
                    skip(&mut reader, fields[2].parse::<u64>().unwrap_or(0) + 1)?;
                }
                continue;
            }
            let size: u64 = fields[2].parse().map_err(|_| "git cat-file: unexpected header".to_string())?;
            if size > safe::MAX_FILE_BYTES {
                skip(&mut reader, size + 1)?;
                continue;
            }
            let mut data = vec![0u8; size as usize];
            reader.read_exact(&mut data).map_err(|e| e.to_string())?;
            skip(&mut reader, 1)?;
            if !data.contains(&0) {
                out.insert(path.clone(), String::from_utf8_lossy(&data).into_owned());
            }
        }
        let _ = writer.join();
        let _ = child.wait();
        Ok(out)
    }

    /// Path → an id of its content, for every file of a revision. Two revisions hold the same file when
    /// the ids are equal. For the working tree, files that differ from the index are hashed from disk.
    pub fn content_ids(&self, rev: &Rev) -> Result<BTreeMap<String, String>, String> {
        let entries = |raw: Vec<u8>, id_field: usize| -> BTreeMap<String, String> {
            raw.split(|b| *b == 0)
                .filter_map(|entry| {
                    let entry = std::str::from_utf8(entry).ok()?;
                    let (meta, path) = entry.split_once('\t')?;
                    Some((path.to_string(), meta.split(' ').nth(id_field)?.to_string()))
                })
                .collect()
        };
        match rev {
            Rev::Commit(id) => Ok(entries(self.run(&["ls-tree", "-r", "-z", "--full-tree", id]).ok_or_else(|| format!("cannot list {id}"))?, 2)),
            Rev::Worktree => {
                let mut out = entries(self.run(&["ls-files", "-s", "-z"]).ok_or("cannot list the index")?, 1);
                let status = self
                    .run(&["status", "--porcelain=v1", "-z", "--untracked-files=all", "--no-renames"])
                    .ok_or("cannot read the status of the working tree")?;
                for entry in status.split(|b| *b == 0).filter_map(|e| std::str::from_utf8(e).ok()).filter(|e| e.len() > 3) {
                    let path = &entry[3..];
                    let on_disk =
                        safe::resolve(&self.root, path).ok().filter(|full| std::fs::symlink_metadata(full).is_ok_and(|m| m.file_type().is_file()));
                    match on_disk.and_then(|full| std::fs::read(full).ok()) {
                        Some(bytes) => out.insert(path.to_string(), format!("w:{}", crate::packs::sha256_hex(&bytes))),
                        None => out.remove(path),
                    };
                }
                Ok(out)
            }
        }
    }

    /// How many of the last `commits` commits touched each file: where the code changes most.
    /// The last commits of the checked-out history that have a parent, newest first, following first
    /// parents: `(commit, parent, subject)`.
    pub fn history(&self, last: u32) -> Vec<(String, String, String)> {
        let limit = format!("-n{last}");
        let Some(raw) = self.run(&["log", &limit, "--first-parent", "--format=%H%x1f%P%x1f%s%x1e"]) else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&raw);
        let commit = |record: &str| {
            let mut fields = record.trim().split('\u{1f}');
            let (commit, parents, subject) = (fields.next()?, fields.next()?, fields.next().unwrap_or(""));
            let parent = parents.split(' ').next().filter(|p| !p.is_empty())?;
            Some((commit.to_string(), parent.to_string(), subject.to_string()))
        };
        text.split('\u{1e}').filter_map(commit).collect()
    }

    pub fn churn(&self, commits: u32) -> BTreeMap<String, u32> {
        let mut out = BTreeMap::new();
        let limit = format!("-n{commits}");
        let Some(raw) = self.run(&["log", &limit, "--no-merges", "--name-only", "--format=", "-z"]) else {
            return out;
        };
        for path in raw.split(|b| *b == 0 || *b == b'\n').filter_map(|p| std::str::from_utf8(p).ok()).filter(|p| !p.is_empty()) {
            *out.entry(path.to_string()).or_default() += 1;
        }
        out
    }
}

fn skip(reader: &mut impl Read, bytes: u64) -> Result<(), String> {
    std::io::copy(&mut reader.take(bytes), &mut std::io::sink()).map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
    }

    #[test]
    fn reads_commits_and_the_working_tree() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Repo::discover(dir.path()).unwrap().is_none());
        git(dir.path(), &["init", "-q"]);
        let repo = Repo::discover(dir.path()).unwrap().unwrap();
        assert_eq!(repo.base(None, "").unwrap(), Base::Nothing, "no commits: everything is new");
        fs::create_dir(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/a.py"), "x = 1\n").unwrap();
        fs::write(dir.path().join(".gitignore"), "ignored/\n").unwrap();
        git(dir.path(), &["add", "-A"]);
        git(dir.path(), &["commit", "-q", "-m", "one"]);
        let first = repo.head().unwrap();
        assert_eq!(repo.base(None, "").unwrap(), Base::Commit(first.clone()), "on the integration branch the base is its tip");
        git(dir.path(), &["checkout", "-q", "-b", "topic"]);
        fs::write(dir.path().join("src/a.py"), "x = 2\n").unwrap();
        git(dir.path(), &["commit", "-q", "-am", "two"]);
        fs::write(dir.path().join("src/b.py"), "y = 1\n").unwrap();
        fs::create_dir(dir.path().join("ignored")).unwrap();
        fs::write(dir.path().join("ignored/c.py"), "z = 1\n").unwrap();
        assert_eq!(repo.base(None, "").unwrap(), Base::Commit(first.clone()));
        assert!(repo.base(Some("nope"), "").is_err());
        assert!(repo.base(None, "release").is_err(), "a declared branch that does not exist is not guessed");
        let commit = Rev::Commit(first);
        assert_eq!(repo.paths(&commit).unwrap(), [".gitignore", "src/a.py"]);
        assert_eq!(repo.paths(&Rev::Worktree).unwrap(), [".gitignore", "src/a.py", "src/b.py"]);
        let wanted = vec!["src/a.py".to_string(), "src/missing.py".to_string()];
        assert_eq!(repo.read(&commit, &wanted).unwrap()["src/a.py"], "x = 1\n");
        assert_eq!(repo.read(&Rev::Worktree, &wanted).unwrap()["src/a.py"], "x = 2\n");
        assert_eq!(repo.read(&commit, &wanted).unwrap().len(), 1);
        let ids = repo.content_ids(&Rev::Worktree).unwrap();
        let committed = repo.content_ids(&Rev::Commit(repo.head().unwrap())).unwrap();
        assert_eq!(ids["src/a.py"], committed["src/a.py"], "unchanged files keep the id git gave them");
        assert!(ids["src/b.py"].starts_with("w:") && !committed.contains_key("src/b.py"));
        assert_ne!(committed["src/a.py"], repo.content_ids(&commit).unwrap()["src/a.py"]);
        assert!(repo.is_dirty());
        assert_eq!(repo.churn(10)["src/a.py"], 2);
        assert_eq!(repo.current_branch().as_deref(), Some("topic"));
    }
}
