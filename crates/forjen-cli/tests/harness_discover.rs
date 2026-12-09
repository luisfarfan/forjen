//! `forjen harness discover`: the repositories of a workspace, on synthetic organizations made in
//! temporary directories. Nothing here names a real company, path or content.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

struct Workspace {
    dir: tempfile::TempDir,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn json(&self) -> Value {
        serde_json::from_str(&self.out).unwrap_or_else(|e| panic!("not JSON ({e}):\n{}\n{}", self.out, self.err))
    }
}

/// A credential-shaped value that is not one: it is written here, so it can be looked for in the output.
const TOKEN: &str = concat!("sk_", "live_", "0123456789abcdefghijklmnop");

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

impl Workspace {
    fn new() -> Workspace {
        let workspace = Workspace { dir: tempfile::tempdir().unwrap() };
        fs::create_dir_all(workspace.home()).unwrap();
        workspace
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let full = self.root().join(rel);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }

    /// A repository with one commit holding `files`.
    fn repo(&self, rel: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = self.path(rel);
        fs::create_dir_all(&dir).unwrap();
        git_in(&dir, &["init", "-q"]);
        for (path, text) in files {
            self.write(&format!("{rel}/{path}"), text);
        }
        if files.is_empty() {
            return dir;
        }
        git_in(&dir, &["add", "-A"]);
        git_in(&dir, &["commit", "-q", "-m", "first"]);
        dir
    }

    fn forjen(&self, args: &[&str]) -> Ran {
        let out = Command::new(env!("CARGO_BIN_EXE_forjen"))
            .current_dir(self.dir.path())
            .args(args)
            .env("FORJEN_HOME", self.home())
            .env("FORJEN_ISOLATED_ENGINE", self.home())
            .env("FORJEN_CACHE_DIR", self.home().join("cache"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        Ran {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into(),
            err: String::from_utf8_lossy(&out.stderr).into(),
        }
    }

    fn discover(&self) -> Ran {
        self.forjen(&["harness", "discover", self.root().to_str().unwrap(), "--json"])
    }
}

fn repo_of<'a>(doc: &'a Value, path: &str) -> &'a Value {
    doc["repos"].as_array().unwrap().iter().find(|r| r["path"] == path).unwrap_or_else(|| panic!("no repository {path} in {doc}"))
}

fn paths(doc: &Value) -> Vec<&str> {
    doc["repos"].as_array().unwrap().iter().map(|r| r["path"].as_str().unwrap()).collect()
}

#[test]
fn a_repository_keeps_its_identity_when_its_folder_is_renamed_or_moved() {
    let ws = Workspace::new();
    ws.repo("alpha", &[("README.md", "alpha\n")]);
    let before = ws.discover();
    assert_eq!(before.code, 0, "{}", before.err);
    let id = repo_of(&before.json(), "alpha")["identity"].as_str().unwrap().to_string();
    assert!(id.starts_with("git:") && id.len() == 44, "{id}");

    fs::rename(ws.path("alpha"), ws.path("beta")).unwrap();
    fs::create_dir_all(ws.path("teams/core")).unwrap();
    fs::rename(ws.path("beta"), ws.path("teams/core/gamma")).unwrap();
    let after = ws.discover().json();
    assert_eq!(paths(&after), ["teams/core/gamma"]);
    assert_eq!(repo_of(&after, "teams/core/gamma")["identity"], id.as_str());
}

#[test]
fn a_linked_worktree_is_its_repository_and_not_a_second_one() {
    let ws = Workspace::new();
    let main = ws.repo("service", &[("README.md", "service\n")]);
    git_in(&main, &["worktree", "add", "-q", ws.path("service-feature").to_str().unwrap(), "-b", "feature"]);
    let doc = ws.discover().json();
    assert_eq!(paths(&doc), ["service"], "{doc}");
    let repo = repo_of(&doc, "service");
    assert_eq!(repo["worktrees"], serde_json::json!(["service-feature"]));
    assert!(doc["conflicts"].as_array().unwrap().is_empty());
}

#[test]
fn two_clones_of_one_project_are_an_identity_conflict() {
    let ws = Workspace::new();
    let origin = ws.repo("origin", &[("README.md", "one project\n")]);
    git_in(ws.dir.path(), &["clone", "-q", origin.to_str().unwrap(), ws.path("clone").to_str().unwrap()]);
    let ran = ws.discover();
    let doc = ran.json();
    assert_eq!(ran.code, 1, "an unresolved conflict is exit 1");
    let id = repo_of(&doc, "origin")["identity"].as_str().unwrap();
    assert_eq!(repo_of(&doc, "clone")["identity"], id);
    let conflicts = doc["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["id"], format!("identity:{id}"));
    assert_eq!(conflicts[0]["between"], serde_json::json!(["clone", "origin"]));
    assert_eq!(conflicts[0]["resolved"], false);

    // A person's resolution in harness.toml decides it.
    ws.write("harness.toml", &format!("schema = 1\norg = \"acme\"\n\n[[resolution]]\nconflict = \"identity:{id}\"\nchoose = \"origin\"\n"));
    let ran = ws.discover();
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(ran.json()["conflicts"][0]["resolved"], true);
}

#[test]
fn a_repository_without_commits_is_unable_and_has_no_identity() {
    let ws = Workspace::new();
    ws.repo("fresh", &[]);
    ws.repo("done", &[("README.md", "x\n")]);
    let ran = ws.discover();
    assert_eq!(ran.code, 126);
    let doc = ran.json();
    let fresh = repo_of(&doc, "fresh");
    assert_eq!(fresh["state"], "unable");
    assert!(fresh.get("identity").is_none());
    assert!(fresh["problems"][0].as_str().unwrap().contains("no commits"));
    assert_eq!(repo_of(&doc, "done")["state"], "found");
}

#[test]
fn discovery_is_byte_identical_follows_no_link_and_runs_nothing() {
    let ws = Workspace::new();
    let marker = ws.dir.path().join("marker");
    let script = format!("#!/bin/sh\necho ran > {}\n", marker.display());
    let repo = ws.repo(
        "app",
        &[
            ("package.json", "{\"scripts\":{\"postinstall\":\"sh install.sh\"}}\n"),
            ("install.sh", &script),
            ("Makefile", "all:\n\tsh install.sh\n"),
            (".claude/hooks/pre.sh", &script),
            (".claude/settings.json", "{\"hooks\":{}}\n"),
        ],
    );
    // What git itself would run if it were asked to: neither is run by discovery.
    fs::write(
        repo.join(".git/config"),
        format!("[core]\n\trepositoryformatversion = 0\n\tfsmonitor = {}\n", marker.with_file_name("fsmonitor.sh").display()),
    )
    .unwrap();
    fs::write(marker.with_file_name("fsmonitor.sh"), &script).unwrap();
    fs::write(repo.join(".git/hooks/post-checkout"), &script).unwrap();

    // A repository outside the root, reached only through links.
    let outside = tempfile::tempdir().unwrap();
    let elsewhere = outside.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    git_in(&elsewhere, &["init", "-q"]);
    fs::write(elsewhere.join("a.txt"), "a").unwrap();
    git_in(&elsewhere, &["add", "-A"]);
    git_in(&elsewhere, &["commit", "-q", "-m", "x"]);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&elsewhere, ws.path("linked")).unwrap();
        std::os::unix::fs::symlink(ws.path("app/install.sh"), ws.path("app/.claude/linked.md")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, ws.path("app/.claude/skills")).unwrap();
    }

    let first = ws.discover();
    let second = ws.discover();
    assert_eq!(first.code, 0, "{}", first.err);
    assert_eq!(first.out, second.out, "the same tree gives the same bytes");
    assert!(!marker.exists(), "discovery ran a file of the tree");
    let doc = first.json();
    assert_eq!(paths(&doc), ["app"], "a symbolic link is not followed");
    let files: Vec<&str> = repo_of(&doc, "app")["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(files, [".claude/hooks/pre.sh", ".claude/settings.json"]);
}

#[test]
fn each_agent_file_has_one_class_and_a_secret_is_never_shown() {
    let ws = Workspace::new();
    let secret_skill = format!("---\nname: deploy\ndescription: Deploy.\n---\nSet the key:\n\napi_key = \"{TOKEN}\"\n");
    ws.repo(
        "svc",
        &[
            ("AGENTS.md", "# svc\nThis repository.\n"),
            (".claude/skills/review/SKILL.md", "---\nname: review\ndescription: Review a diff.\n---\nRead the diff.\n"),
            (".claude/skills/deploy/SKILL.md", &secret_skill),
            (".claude/rules/style.md", "Keep functions short.\n"),
            (".claude/rules/api.md", "---\npaths:\n  - src/api/**\n---\nNo raw SQL.\n"),
            (".claude/commands/ship.md", "Ship the change.\n"),
            (".claude/settings.json", "{}\n"),
            (".claude/skills/review/scripts/run.sh", "echo hi\n"),
            (".claude/skills/forjen-start/SKILL.md", "---\nname: forjen-start\ndescription: x\n---\nx\n"),
        ],
    );
    let ran = ws.discover();
    assert!(!ran.out.contains(TOKEN) && !ran.err.contains(TOKEN), "the value is absent from the output");
    let doc = ran.json();
    let classes: std::collections::BTreeMap<&str, &str> =
        repo_of(&doc, "svc")["files"].as_array().unwrap().iter().map(|f| (f["path"].as_str().unwrap(), f["class"].as_str().unwrap())).collect();
    let expect = [
        ("AGENTS.md", "repo-specific"),
        (".claude/skills/review/SKILL.md", "portable"),
        (".claude/skills/deploy/SKILL.md", "secret-bearing"),
        (".claude/rules/style.md", "portable"),
        (".claude/rules/api.md", "repo-specific"),
        (".claude/commands/ship.md", "portable"),
        (".claude/settings.json", "adapter"),
        (".claude/skills/review/scripts/run.sh", "adapter"),
        (".claude/skills/forjen-start/SKILL.md", "forjen-owned"),
    ];
    assert_eq!(classes.len(), expect.len(), "{classes:?}");
    for (path, class) in expect {
        assert_eq!(classes[path], class, "{path}");
    }
    let secret = repo_of(&doc, "svc")["files"].as_array().unwrap().iter().find(|f| f["class"] == "secret-bearing").unwrap().clone();
    assert_eq!(secret["line"], 7, "refused by path and line");
    assert!(secret.get("sha256").is_none(), "a secret-bearing file is not hashed into the output");

    let text = ws.forjen(&["harness", "discover", ws.root().to_str().unwrap()]);
    assert!(!text.out.contains(TOKEN), "nor in the text form");
    assert!(text.out.contains("secret-bearing:7  .claude/skills/deploy/SKILL.md"), "{}", text.out);
}

#[test]
fn technologies_come_from_the_stacks_of_the_core_pack_and_the_organizations_packs() {
    let ws = Workspace::new();
    ws.repo("api", &[("Cargo.toml", "[package]\nname = \"a\"\n"), ("web/package.json", "{}\n"), ("tools/build.zig", "")]);
    let before = ws.discover().json();
    assert_eq!(repo_of(&before, "api")["technologies"], serde_json::json!(["node", "rust"]));

    // The organization's pack adds a stack of its own.
    let pack = ws.dir.path().join("org-pack");
    fs::create_dir_all(pack.join("stacks")).unwrap();
    fs::write(pack.join("pack.toml"), "name = \"acme\"\nversion = \"1.0.0\"\nlicense = \"Apache-2.0\"\n").unwrap();
    fs::write(pack.join("stacks/zig.toml"), "name = \"zig\"\nmarkers = [\"build.zig\"]\n").unwrap();
    let added = ws.forjen(&["pack", "add", pack.to_str().unwrap()]);
    assert_eq!(added.code, 0, "{}{}", added.out, added.err);
    let after = ws.discover().json();
    assert_eq!(repo_of(&after, "api")["technologies"], serde_json::json!(["node", "rust", "zig"]));
}

fn class_of<'a>(repo: &'a Value, path: &str) -> &'a str {
    repo["files"].as_array().unwrap().iter().find(|f| f["path"] == path).unwrap_or_else(|| panic!("no file {path}"))["class"].as_str().unwrap()
}

#[test]
fn worktrees_of_a_repository_outside_the_root_are_one_repository_not_a_conflict() {
    let ws = Workspace::new();
    let main = ws.dir.path().join("elsewhere/service");
    fs::create_dir_all(&main).unwrap();
    git_in(&main, &["init", "-q"]);
    fs::write(main.join("README.md"), "service\n").unwrap();
    git_in(&main, &["add", "-A"]);
    git_in(&main, &["commit", "-q", "-m", "first"]);
    fs::create_dir_all(ws.root()).unwrap();
    for (name, branch) in [("wt1", "one"), ("wt2", "two")] {
        git_in(&main, &["worktree", "add", "-q", ws.path(name).to_str().unwrap(), "-b", branch]);
    }
    let ran = ws.discover();
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let doc = ran.json();
    assert_eq!(doc["repos"].as_array().unwrap().len(), 1, "{doc}");
    assert_eq!(doc["repos"][0]["path"], "wt1");
    assert_eq!(doc["repos"][0]["worktrees"], serde_json::json!(["wt2"]));
    assert!(doc["conflicts"].as_array().unwrap().is_empty(), "{doc}");
}

#[test]
fn a_root_that_is_a_repository_is_reported_and_the_repositories_nested_in_it_too() {
    let ws = Workspace::new();
    let root = ws.root();
    fs::create_dir_all(&root).unwrap();
    git_in(&root, &["init", "-q"]);
    fs::write(root.join("README.md"), "the workspace\n").unwrap();
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-q", "-m", "first"]);
    ws.repo("app", &[("README.md", "app\n")]);
    ws.repo("teams/core/lib", &[("README.md", "lib\n")]);
    let ran = ws.discover();
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(paths(&ran.json()), [".", "app", "teams/core/lib"]);
}

#[test]
fn an_empty_or_broken_git_directory_does_not_borrow_the_enclosing_repository() {
    let ws = Workspace::new();
    let outer = ws.dir.path();
    fs::write(outer.join("README.md"), "outer\n").unwrap();
    git_in(outer, &["init", "-q"]);
    git_in(outer, &["add", "README.md"]);
    git_in(outer, &["commit", "-q", "-m", "first"]);
    fs::create_dir_all(ws.path("broken/.git")).unwrap();
    let ran = ws.discover();
    let doc = ran.json();
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    let broken = repo_of(&doc, "broken");
    assert_eq!(broken["state"], "unable", "{doc}");
    assert!(broken.get("identity").is_none(), "{doc}");
}

#[test]
fn only_what_forjen_wrote_is_forjen_owned_a_teams_own_forjen_name_is_theirs() {
    let ws = Workspace::new();
    ws.repo(
        "app",
        &[
            (".claude/skills/forjen-deploy/SKILL.md", "---\nname: forjen-deploy\ndescription: Ship our way.\n---\nDeploy.\n"),
            (".claude/skills/forjen-start/SKILL.md", "---\nname: forjen-start\n---\nbody\n"),
            ("README.md", "app\n"),
        ],
    );
    let doc = ws.discover().json();
    let repo = repo_of(&doc, "app");
    assert_eq!(class_of(repo, ".claude/skills/forjen-deploy/SKILL.md"), "portable");
    assert_eq!(class_of(repo, ".claude/skills/forjen-start/SKILL.md"), "forjen-owned");
}

#[test]
fn a_fork_conflict_names_both_paths_and_says_how_to_settle_it() {
    let ws = Workspace::new();
    let origin = ws.repo("origin", &[("README.md", "one project\n")]);
    git_in(ws.dir.path(), &["clone", "-q", origin.to_str().unwrap(), ws.path("fork").to_str().unwrap()]);
    let ran = ws.forjen(&["harness", "discover", ws.root().to_str().unwrap()]);
    assert_eq!(ran.code, 1);
    assert!(ran.out.contains("fork, origin") && ran.out.contains("harness resolve identity:git:") && ran.out.contains("take=<path"), "{}", ran.out);
}
