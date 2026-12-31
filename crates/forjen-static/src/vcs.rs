//! Reading a git repository. The only module that starts a process, and the only process it starts is
//! `git`, with read-only commands and with everything a repository could use to run code switched off
//! (hooks, the file-system monitor, external diff and text conversion drivers, prompts).

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::safe;

pub struct Repo {
    root: PathBuf,
    /// Asked with the root, in the same run of git: every worktree shares it.
    common: Option<PathBuf>,
    /// How long one question may take: for whoever keeps asking and would rather not know than wait.
    pub limit: Option<Duration>,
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

/// A commit that landed on a branch (see [`Repo::landed`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Landed {
    pub sha: String,
    pub at: f64,
    pub first_authored: f64,
    /// Whether it landed as a merge. A commit made on the branch itself has no landing moment in git: its
    /// commit time is when it was made, not when it was pushed.
    pub merged: bool,
    pub reverts: Option<String>,
    /// When the reverted commit landed on the branch: the first commit of the first-parent line that
    /// contains it.
    pub reverted_landed: Option<f64>,
}

/// The commit a message says it reverts (`This reverts commit <sha>.`, as `git revert` writes it).
fn reverted(message: &str) -> Option<String> {
    let rest = &message[message.find("This reverts commit ")? + "This reverts commit ".len()..];
    let sha: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
    (sha.len() >= 7).then_some(sha)
}

/// What a change is compared against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    Commit(String),
    /// A repository without history: everything is new.
    Nothing,
}

pub mod ancestry;
pub mod refs;

/// One worktree as `git worktree list --porcelain` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeRecord {
    pub path: String,
    pub head: String,
    /// Empty when detached.
    pub branch: String,
    pub locked: bool,
    /// Listed, but its directory is gone.
    pub missing: bool,
    /// The repository itself, bare: it has no working tree (only the first record can be).
    pub bare: bool,
}

/// How long the count of one checkout may take.
const COUNT_LIMIT: Duration = Duration::from_secs(20);

/// What a command printed, or nothing when it could not run or did not end in time.
fn output(cmd: &mut Command, limit: Option<Duration>) -> Option<Output> {
    let Some(limit) = limit else { return cmd.output().ok() };
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    // It is read while it runs, or it would stop with its pipe full. The reader is not waited for past the
    // limit: something git started could still hold the other end.
    let (said, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.read_to_end(&mut bytes).is_ok();
        let _ = said.send(read.then_some(bytes));
    });
    let start = Instant::now();
    let stdout = heard.recv_timeout(limit).ok().flatten();
    while stdout.is_some() && start.elapsed() < limit {
        match child.try_wait() {
            Ok(Some(status)) => return Some(Output { status, stdout: stdout.unwrap_or_default(), stderr: Vec::new() }),
            Ok(None) => std::thread::sleep(Duration::from_millis(1)),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

/// The programs a repository's own configuration would have git run over its files as it compares them
/// (`filter.<name>.clean` and `.process`), switched off. Those of the person's own configuration
/// (git-lfs, usually) are theirs. None when git could not say, or a name could not be given back to it.
fn filters_off(dir: &Path) -> Option<Vec<String>> {
    let mut ask = command(dir);
    ask.args(["config", "--show-scope", "--name-only", "-z", "--get-regexp", r"^filter\..*\.(clean|process|smudge|required)$"]);
    let out = output(&mut ask, Some(COUNT_LIMIT))?;
    if !out.status.success() {
        return (out.status.code() == Some(1)).then(Vec::new);
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let mut fields = text.split('\0');
    let mut off = Vec::new();
    while let (Some(scope), Some(key)) = (fields.next(), fields.next()) {
        if matches!(scope, "local" | "worktree") {
            let (driver, _) = key.rsplit_once('.').filter(|(driver, _)| !driver.contains('='))?;
            off.extend(["clean=", "process=", "required=false"].map(|setting| format!("{driver}.{setting}")));
        }
    }
    Some(off)
}

/// How many paths of the checkout at `dir` have uncommitted changes, untracked files included; none when
/// git cannot read it. Takes no lock: reading never writes the index.
pub fn changed_paths(dir: &Path) -> Option<u32> {
    let mut ask = command(dir);
    for setting in filters_off(dir)? {
        ask.arg("-c").arg(setting);
    }
    let out = output(ask.args(["status", "--porcelain=v1", "-z", "--untracked-files=normal"]), Some(COUNT_LIMIT))?;
    if !out.status.success() {
        return None;
    }
    // A rename names two paths in one entry: `R  new\0old\0`.
    let mut count = 0u32;
    let mut entries = out.stdout.split(|b| *b == 0).filter(|e| !e.is_empty());
    while let Some(entry) = entries.next() {
        count += 1;
        if matches!(entry.first(), Some(b'R' | b'C')) {
            entries.next();
        }
    }
    Some(count)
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
        Ok(Some(Repo { root: PathBuf::from(root), common, limit: None }))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn run(&self, args: &[&str]) -> Option<Vec<u8>> {
        let output = output(command(&self.root).args(args), self.limit)?;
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

    /// Every worktree git lists, in git's order (the main one, or the bare repository, first), missing
    /// directories kept (`missing`).
    pub fn worktree_records(&self) -> Vec<WorktreeRecord> {
        let Some(out) = self.run(&["worktree", "list", "--porcelain", "-z"]) else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&out);
        let mut records = Vec::new();
        for record in text.split("\0\0").filter(|r| !r.is_empty()) {
            let fields: Vec<&str> = record.split('\0').collect();
            let value = |key: &str| fields.iter().find_map(|f| f.strip_prefix(key)).map(str::to_string);
            let Some(path) = value("worktree ") else { continue };
            records.push(WorktreeRecord {
                missing: !Path::new(&path).is_dir(),
                head: value("HEAD ").unwrap_or_default(),
                branch: value("branch ").map(|b| b.trim_start_matches("refs/heads/").to_string()).unwrap_or_default(),
                locked: fields.iter().any(|f| *f == "locked" || f.starts_with("locked ")),
                bare: fields.contains(&"bare"),
                path,
            });
        }
        records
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

    /// The files the change from `base` to `head` moved, as git's rename detection finds them: new path →
    /// old path. Only the diff between the two is compared; on the working tree, a move git does not
    /// track (an untracked new path) is not seen.
    pub fn renames(&self, base: &str, head: &Rev) -> Result<BTreeMap<String, String>, String> {
        let mut args = vec!["diff", "--name-status", "-z", "-M", "--diff-filter=R", base];
        if let Rev::Commit(id) = head {
            args.push(id);
        }
        args.push("--");
        let raw = self.run(&args).ok_or_else(|| format!("cannot compare {base} with {}", head.label()))?;
        // `R<score>\0old\0new\0` per move.
        let fields: Vec<String> = raw.split(|b| *b == 0).map(|f| String::from_utf8_lossy(f).into_owned()).collect();
        let (entries, _) = fields.as_chunks::<3>();
        Ok(entries.iter().filter(|[status, ..]| status.starts_with('R')).map(|[_, old, new]| (new.clone(), old.clone())).collect())
    }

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

    /// What the branch's history says about delivery: what landed, the release tags, and where the code
    /// changes most.
    pub fn delivery(&self) -> Delivery<'_> {
        Delivery(self)
    }
}

/// Delivery read from a repository's history (see [`Repo::delivery`]).
pub struct Delivery<'a>(&'a Repo);

impl Delivery<'_> {
    /// How many of the last `commits` commits touched each file: where the code changes most.
    pub fn churn(&self, commits: u32) -> BTreeMap<String, u32> {
        let mut out = BTreeMap::new();
        let limit = format!("-n{commits}");
        let Some(raw) = self.0.run(&["log", &limit, "--no-merges", "--name-only", "--format=", "-z"]) else {
            return out;
        };
        for path in raw.split(|b| *b == 0 || *b == b'\n').filter_map(|p| std::str::from_utf8(p).ok()).filter(|p| !p.is_empty()) {
            *out.entry(path.to_string()).or_default() += 1;
        }
        out
    }

    /// What landed on `branch` since a moment, following first parents, newest first, at most `limit`:
    /// each commit, when it was committed, the earliest authoring time of the commits it brought (a
    /// merge brings those of its second parent's side), and the commit it reverts when one of their
    /// messages says `This reverts commit <sha>`.
    pub fn landed(&self, branch: &str, since: f64, limit: usize) -> Vec<Landed> {
        // git reads `@<seconds>` as a date only for large values: a moment before 1973 is left to the filter.
        let after = format!("--since=@{}", since as u64);
        let mut args = vec!["log", "--first-parent", "--format=%H%x1f%ct%x1f%at%x1f%P%x1f%B%x1e", branch, "--"];
        if since >= 1e8 {
            args.insert(2, &after);
        }
        let Some(raw) = self.0.run(&args) else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&raw);
        let mut out = Vec::new();
        for record in text.split('\u{1e}').map(str::trim).filter(|r| !r.is_empty()).take(limit) {
            let fields: Vec<&str> = record.splitn(5, '\u{1f}').collect();
            let [sha, committed, authored, parents, body] = fields[..] else { continue };
            let parents: Vec<&str> = parents.split(' ').filter(|p| !p.is_empty()).collect();
            let mut first = authored.parse::<f64>().unwrap_or(0.0);
            let mut reverts = reverted(body);
            if let [p1, p2] = parents[..] {
                let range = format!("{p1}..{p2}");
                if let Some(side) = self.0.run(&["log", "--format=%at%x1f%B%x1e", &range, "--"]) {
                    for commit in String::from_utf8_lossy(&side).split('\u{1e}') {
                        let (at, message) = commit.trim().split_once('\u{1f}').unwrap_or((commit.trim(), ""));
                        if let Ok(at) = at.parse::<f64>() {
                            first = first.min(at);
                        }
                        reverts = reverts.or_else(|| reverted(message));
                    }
                }
            }
            let at: f64 = committed.parse().unwrap_or(0.0);
            if at >= since {
                let reverted_landed = reverts.as_deref().and_then(|bad| self.landed_at(bad, branch));
                out.push(Landed { sha: sha.to_string(), at, first_authored: first, merged: parents.len() > 1, reverts, reverted_landed });
            }
        }
        out
    }

    /// When `commit` landed on `branch`: the commit time of the oldest first-parent commit that contains it.
    fn landed_at(&self, commit: &str, branch: &str) -> Option<f64> {
        let range = format!("{commit}^..{branch}");
        let raw = self.0.run(&["log", "--first-parent", "--ancestry-path", "--format=%ct", &range, "--"])?;
        String::from_utf8_lossy(&raw).lines().filter_map(|l| l.trim().parse::<f64>().ok()).next_back()
    }

    /// The tags matching a pattern (`v*`, `api-v*`) and when each was made.
    pub fn tags(&self, pattern: &str) -> Vec<(String, f64)> {
        let refs = format!("refs/tags/{pattern}");
        let Some(raw) = self.0.run(&["for-each-ref", "--format=%(refname:short)%1f%(creatordate:unix)", &refs]) else {
            return Vec::new();
        };
        String::from_utf8_lossy(&raw)
            .lines()
            .filter_map(|line| line.split_once('\u{1f}'))
            .filter_map(|(name, at)| Some((name.to_string(), at.trim().parse().ok()?)))
            .collect()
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
        assert_eq!(repo.delivery().churn(10)["src/a.py"], 2);
        assert_eq!(repo.current_branch().as_deref(), Some("topic"));
    }

    #[test]
    fn what_landed_with_its_authoring_time_reverts_and_release_tags() {
        let dir = tempfile::tempdir().unwrap();
        let at = |when: &str, args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_DATE", when)
                .env("GIT_COMMITTER_DATE", when)
                .output()
                .unwrap();
            assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
        };
        at("@1000 +0000", &["init", "-q"]);
        fs::write(dir.path().join("a"), "1").unwrap();
        at("@1000 +0000", &["add", "-A"]);
        at("@1000 +0000", &["commit", "-q", "-m", "root"]);
        at("@1000 +0000", &["checkout", "-q", "-b", "topic"]);
        fs::write(dir.path().join("a"), "2").unwrap();
        at("@2000 +0000", &["commit", "-q", "-am", "work"]);
        at("@2000 +0000", &["checkout", "-q", "main"]);
        at("@5000 +0000", &["merge", "-q", "--no-ff", "-m", "merge topic", "topic"]);
        at("@5000 +0000", &["tag", "-a", "v1", "-m", "v1"]);
        let repo = Repo::discover(dir.path()).unwrap().unwrap();
        let merged = repo.head().unwrap();
        at("@9000 +0000", &["revert", "--no-edit", "-m", "1", &merged]);
        let landed = repo.delivery().landed("main", 0.0, 100);
        assert_eq!(landed.len(), 3, "first parents only: {landed:?}");
        assert_eq!((landed[1].at, landed[1].first_authored), (5000.0, 2000.0), "a merge brings its side's earliest commit");
        assert!(landed[1].merged && !landed[0].merged && !landed[2].merged, "only the merge is a merge: {landed:?}");
        assert_eq!(landed[0].reverts.as_deref(), Some(merged.as_str()));
        assert_eq!(landed[0].reverted_landed, Some(5000.0));
        assert_eq!(repo.delivery().landed("main", 6000.0, 100).len(), 1, "only since the moment asked");
        assert_eq!(repo.delivery().tags("v*"), [("v1".to_string(), 5000.0)]);
        assert!(repo.delivery().tags("release-*").is_empty());
    }
}
