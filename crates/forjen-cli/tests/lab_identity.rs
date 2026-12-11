//! Where a session belongs when its working directory is gone: what `forjen lab snapshot` recorded as it
//! started, else git's reflog in the organization's fleet, else unknown and counted, never a path's name.
//! Synthetic organizations in temporary directories; no real name, path or content.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CLAUDE: &str = include_str!("../../forjen-lab/tests/fixtures/claude-session.jsonl");
/// The fixture's first record: 2026-12-01T10:00:00Z.
const STARTED: &str = "2026-12-01T10:00:00Z";

struct World {
    dir: tempfile::TempDir,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

fn git(dir: &Path, date: &str, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(["-c", "core.logAllRefUpdates=true", "-c", "gc.auto=0", "-c", "maintenance.auto=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_COMMITTER_DATE", date)
        .env("GIT_AUTHOR_DATE", date)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

impl World {
    fn new() -> World {
        let world = World { dir: tempfile::tempdir().unwrap() };
        fs::create_dir_all(world.home()).unwrap();
        world.put("codex/sessions/.keep", "");
        world
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn put(&self, rel: &str, text: &str) {
        let full = self.path(rel);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }

    /// A repository whose profile names `org` (or none), with one commit made long before the sessions.
    fn repo(&self, rel: &str, org: Option<&str>) -> PathBuf {
        let profile = org.map_or_else(|| "schema = 1\n".to_string(), |org| format!("schema = 1\n[harness]\norg = \"{org}\"\n"));
        self.put(&format!("{rel}/forjen.toml"), &profile);
        let dir = self.path(rel);
        git(&dir, "2026-01-01T00:00:00Z", &["init", "-q"]);
        git(&dir, "2026-01-01T00:00:00Z", &["add", "-A"]);
        git(&dir, "2026-01-01T00:00:00Z", &["commit", "-q", "-m", "first"]);
        dir.canonicalize().unwrap()
    }

    /// A worktree of `repo` on a new `branch`, created at `date`.
    fn worktree(&self, repo: &Path, rel: &str, branch: &str, date: &str) -> PathBuf {
        let dir = self.path(rel);
        fs::create_dir_all(dir.parent().unwrap()).unwrap();
        git(repo, date, &["worktree", "add", "-q", "-b", branch, dir.to_str().unwrap()]);
        dir.canonicalize().unwrap()
    }

    /// The organization's harness root, with a fleet of the given repositories (paths from the root).
    fn harness(&self, org: &str, repos: &[&str]) -> PathBuf {
        let fleet: String = repos.iter().map(|path| format!("\n[[repo]]\npath = \"{path}\"\n")).collect();
        self.put("work/harness.toml", &format!("schema = 1\norg = \"{org}\"\n"));
        self.put("work/fleet.toml", &format!("schema = 1\n{fleet}"));
        self.path("work")
    }

    /// A Claude transcript of session `id` that worked in `cwd` on `branch`.
    fn transcript(&self, id: &str, cwd: &Path, branch: &str) {
        let text = CLAUDE
            .replace("\"S1\"", &format!("\"{id}\""))
            .replace("/work/api/src", cwd.to_str().unwrap())
            .replace("\"gitBranch\": \"feat/ABC-12-retry\"", &format!("\"gitBranch\": \"{branch}\""));
        self.put(&format!("claude/projects/-p-{id}/{id}.jsonl"), &text);
    }

    fn run(&self, cwd: &Path, org: Option<&str>, args: &[&str], stdin: Option<&str>) -> Ran {
        let mut command = Command::new(env!("CARGO_BIN_EXE_forjen"));
        command
            .current_dir(cwd)
            .args(args)
            .env("FORJEN_HOME", self.home())
            .env("FORJEN_ISOLATED_ENGINE", self.home())
            .env("FORJEN_CACHE_DIR", self.home().join("cache"))
            .env("CLAUDE_CONFIG_DIR", self.path("claude"))
            .env("CODEX_HOME", self.path("codex"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env_remove("FORJEN_ORG")
            .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(org) = org {
            command.env("FORJEN_ORG", org);
        }
        let mut child = command.spawn().unwrap();
        if let Some(text) = stdin {
            child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
        }
        let out = child.wait_with_output().unwrap();
        Ran {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into(),
            err: String::from_utf8_lossy(&out.stderr).into(),
        }
    }

    /// What a session-start hook does: `forjen lab snapshot` with the hook's JSON, in the session's directory.
    fn snapshot(&self, cwd: &Path, org: &str, id: &str) {
        fs::create_dir_all(self.home().join(format!("orgs/{org}/lab"))).unwrap();
        let payload = format!("{{\"session_id\": \"{id}\", \"cwd\": \"{}\"}}", cwd.display());
        let ran = self.run(cwd, None, &["lab", "snapshot", "--agent", "claude"], Some(&payload));
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    }

    fn ingest(&self, from: &Path, org: &str, extra: &[&str]) -> Ran {
        let mut args = vec!["lab", "ingest", "--source", "claude", "--since-days", "100000"];
        args.extend_from_slice(extra);
        let ran = self.run(from, Some(org), &args, None);
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
        ran
    }

    fn kept(&self, org: &str) -> Vec<serde_json::Value> {
        let text = fs::read_to_string(self.home().join(format!("orgs/{org}/lab/sessions.jsonl"))).unwrap_or_default();
        text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }
}

fn remove_worktree(repo: &Path, dir: &Path) {
    git(repo, "2026-12-02T00:00:00Z", &["worktree", "remove", "--force", dir.to_str().unwrap()]);
    assert!(!dir.exists());
}

#[test]
fn a_session_recorded_as_it_started_keeps_its_place_after_its_worktree_is_removed() {
    let w = World::new();
    let repo = w.repo("work/api", Some("a"));
    let tree = w.worktree(&repo, "trees/one", "t/one", STARTED);
    w.snapshot(&tree, "a", "S1");
    let record = fs::read_dir(w.home().join("orgs/a/lab/inventory")).unwrap().next().unwrap().unwrap().path();
    let recorded: serde_json::Value = serde_json::from_str(&fs::read_to_string(&record).unwrap()).unwrap();
    assert_eq!(recorded["place"]["org"], "a");
    assert_eq!(recorded["place"]["repo"], "api");
    assert!(recorded["place"]["identity"].as_str().unwrap().starts_with("git:"), "{recorded}");
    // A resumed session fires the hook again: the first record stands.
    let first = fs::read_to_string(&record).unwrap();
    w.snapshot(&tree, "a", "S1");
    assert_eq!(fs::read_to_string(&record).unwrap(), first);

    w.transcript("S1", &tree, "t/one");
    remove_worktree(&repo, &tree);
    // Moved after the session: the recorded identity still names it.
    fs::rename(&repo, w.path("work/api-renamed")).unwrap();
    let ran = w.ingest(w.dir.path(), "a", &[]);
    let kept = w.kept("a");
    assert_eq!(kept.len(), 1, "{}", ran.out);
    assert_eq!((kept[0]["repo"].as_str(), kept[0]["placement"].as_str()), (Some("api"), Some("recorded")));
    assert_eq!(kept[0]["identity"], recorded["place"]["identity"]);
    assert!(ran.out.contains("1 session(s) placed by what was recorded"), "{}", ran.out);
    let text = fs::read_to_string(w.home().join("orgs/a/lab/sessions.jsonl")).unwrap();
    assert!(!text.contains("trees/one") && !text.contains("t/one"), "neither the directory nor the branch is kept: {text}");
}

#[test]
fn a_session_recorded_in_another_organization_never_enters_this_one() {
    let w = World::new();
    let theirs = w.repo("work/theirs", Some("b"));
    let tree = w.worktree(&theirs, "trees/b", "t/b", STARTED);
    w.snapshot(&tree, "b", "SB");
    // The record lives in b's lab: a reads it as unknown at most, and keeps nothing.
    w.transcript("SB", &tree, "t/b");
    remove_worktree(&theirs, &tree);
    w.harness("a", &["theirs"]);
    let ran = w.ingest(&w.path("work"), "a", &[]);
    assert!(w.kept("a").is_empty(), "{}", ran.out);
    // And from b, it is b's.
    w.ingest(w.dir.path(), "b", &[]);
    assert_eq!(w.kept("b").len(), 1);
}

#[test]
fn without_a_record_git_places_a_gone_worktree_only_on_one_repository_of_the_fleet() {
    let w = World::new();
    let api = w.repo("work/api", Some("a"));
    let web = w.repo("work/web", Some("a"));
    let other = w.repo("work/other", Some("b"));
    w.harness("a", &["api", "web", "other"]);
    let cases = [
        ("SR", &api, "t/only-api", "2026-12-01T09:00:00Z"), // created an hour before: placed
        ("SL", &api, "t/late", "2026-11-01T00:00:00Z"),     // created a month before: outside the time
        ("SO", &other, "t/theirs", STARTED),                // b's repository: not this fleet's member
    ];
    for (id, repo, branch, date) in cases {
        let tree = w.worktree(repo, &format!("trees/{id}"), branch, date);
        w.transcript(id, &tree, branch);
        remove_worktree(repo, &tree);
    }
    // One branch name in two repositories of the fleet.
    for repo in [&api, &web] {
        let name = repo.file_name().unwrap().to_string_lossy().to_string();
        let tree = w.worktree(repo, &format!("trees/two-{name}"), "t/two", STARTED);
        remove_worktree(repo, &tree);
    }
    w.transcript("ST", &w.path("trees/two-api"), "t/two");
    w.transcript("SH", &w.path("trees/detached"), "HEAD");

    let ran = w.ingest(&w.path("work"), "a", &[]);
    let kept = w.kept("a");
    assert_eq!(kept.len(), 1, "{}", ran.out);
    assert_eq!(kept[0]["id"], "claude-code:SR");
    assert_eq!((kept[0]["repo"].as_str(), kept[0]["placement"].as_str()), (Some("api"), Some("reflog")));
    for said in [
        "1 branch created outside the session's time",
        "1 branch in several repositories",
        "1 branch not in any repository of the fleet",
        "1 no branch of its own recorded",
    ] {
        assert!(ran.out.contains(said), "{said}: {}", ran.out);
    }
    // Left out is not processed: an unchanged run still counts them, and `--recover` reads all again
    // without keeping anything twice.
    let again = w.ingest(&w.path("work"), "a", &[]);
    assert!(again.out.contains("4 session(s) left out"), "{}", again.out);
    let recovered = w.ingest(&w.path("work"), "a", &["--recover"]);
    assert!(recovered.out.contains("Read 5 transcript(s)"), "{}", recovered.out);
    assert_eq!(w.kept("a").len(), 1);
    // Without a harness root naming the organization, git is not asked.
    let elsewhere = w.ingest(w.dir.path(), "a", &["--recover"]);
    assert!(elsewhere.out.contains("no fleet to look in"), "{}", elsewhere.out);
    assert_eq!(w.kept("a").len(), 1, "a session kept before stays kept");
}

#[test]
fn what_was_left_out_is_let_go_with_the_window() {
    let w = World::new();
    let api = w.repo("work/api", Some("a"));
    w.harness("a", &["api"]);
    w.transcript("SH", &api.join("gone"), "HEAD");
    w.ingest(&w.path("work"), "a", &[]);
    let unplaced = w.home().join("orgs/a/lab/unplaced.json");
    assert!(fs::read_to_string(&unplaced).unwrap().contains("no branch of its own recorded"));
    w.ingest(&w.path("work"), "a", &["--keep-days", "0"]);
    assert_eq!(fs::read_to_string(&unplaced).unwrap().trim(), "{}");
}

#[test]
fn a_branch_of_the_same_name_here_never_takes_a_session_another_lab_recorded() {
    let w = World::new();
    let theirs = w.repo("work/theirs", Some("b"));
    let api = w.repo("work/api", Some("a"));
    w.harness("a", &["api"]);
    // b's session, recorded in b's lab, on a branch that a's api also has, created an hour before.
    let tree = w.worktree(&theirs, "trees/b", "luis/fix-ci", STARTED);
    w.snapshot(&tree, "b", "SB");
    w.transcript("SB", &tree, "luis/fix-ci");
    remove_worktree(&theirs, &tree);
    let mine = w.worktree(&api, "trees/a", "luis/fix-ci", "2026-12-01T09:30:00Z");
    remove_worktree(&api, &mine);
    let ran = w.ingest(&w.path("work"), "a", &[]);
    assert!(w.kept("a").is_empty(), "{}", ran.out);
}

#[test]
fn git_places_nothing_on_a_long_lived_branch_a_cloned_one_or_one_not_written_in_the_session() {
    let w = World::new();
    let api = w.repo("work/api", Some("a"));
    let web = w.repo("work/web", Some("a"));
    w.harness("a", &["api", "web"]);
    // `main` is in every clone.
    w.transcript("SM", &w.path("trees/main"), "main");
    // An old branch in web and a recent one in api: two repositories have it, so neither is chosen.
    for (repo, date) in [(&web, "2026-10-01T00:00:00Z"), (&api, "2026-12-01T09:30:00Z")] {
        let name = repo.file_name().unwrap().to_string_lossy().to_string();
        let tree = w.worktree(repo, &format!("trees/old-{name}"), "t/both", date);
        remove_worktree(repo, &tree);
    }
    w.transcript("SB", &w.path("trees/old-api"), "t/both");
    // Created two days before and not written while the session ran.
    let tree = w.worktree(&api, "trees/idle", "t/idle", "2026-11-29T10:00:00Z");
    remove_worktree(&api, &tree);
    w.transcript("SI", &tree, "t/idle");
    let ran = w.ingest(&w.path("work"), "a", &[]);
    assert!(w.kept("a").is_empty(), "{}", ran.out);
    for said in ["1 no branch of its own recorded", "1 branch in several repositories", "1 branch not written while the session ran"] {
        assert!(ran.out.contains(said), "{said}: {}", ran.out);
    }
}

#[test]
fn a_record_names_the_organization_of_the_repository_not_the_one_exported() {
    let w = World::new();
    let free = w.repo("work/free", None);
    fs::create_dir_all(w.home().join("orgs/a/lab")).unwrap();
    let payload = format!("{{\"session_id\": \"SF\", \"cwd\": \"{}\"}}", free.display());
    let ran = w.run(&free, Some("a"), &["lab", "snapshot", "--agent", "claude"], Some(&payload));
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    w.transcript("SF", &free, "main");
    let ran = w.ingest(&free, "a", &[]);
    assert!(w.kept("a").is_empty(), "a repository whose profile names no organization is not a's: {}", ran.out);
}

#[test]
fn sessions_left_out_for_want_of_a_fleet_are_asked_again_once_there_is_one() {
    let w = World::new();
    let api = w.repo("work/api", Some("a"));
    let tree = w.worktree(&api, "trees/one", "t/one", "2026-12-01T09:30:00Z");
    w.transcript("S1", &tree, "t/one");
    remove_worktree(&api, &tree);
    let ran = w.ingest(w.dir.path(), "a", &[]);
    assert!(ran.out.contains("no fleet to look in"), "{}", ran.out);
    w.harness("a", &["api"]);
    let ran = w.ingest(&w.path("work"), "a", &[]);
    assert_eq!(w.kept("a").len(), 1, "{}", ran.out);
}
