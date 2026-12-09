//! Organization namespaces: what one organization keeps on a machine is kept apart from another's.
//! Synthetic organizations in temporary directories; no real name, path or content.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CLAUDE: &str = include_str!("../../forjen-lab/tests/fixtures/claude-session.jsonl");

struct World {
    dir: tempfile::TempDir,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

fn git_in(dir: &Path, args: &[&str]) {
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
}

impl World {
    fn new() -> World {
        let world = World { dir: tempfile::tempdir().unwrap() };
        fs::create_dir_all(world.home()).unwrap();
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

    /// A repository whose profile names `org` (or none).
    fn repo(&self, rel: &str, org: Option<&str>) -> PathBuf {
        let profile = match org {
            Some(org) => format!("schema = 1\n[harness]\norg = \"{org}\"\n"),
            None => "schema = 1\n".to_string(),
        };
        self.put(&format!("{rel}/forjen.toml"), &profile);
        let dir = self.path(rel);
        git_in(&dir, &["init", "-q"]);
        git_in(&dir, &["add", "-A"]);
        git_in(&dir, &["commit", "-q", "-m", "first"]);
        dir
    }

    fn pack(&self, name: &str) -> PathBuf {
        self.put(
            &format!("packs-src/{name}/pack.toml"),
            &format!("name = \"{name}\"\nversion = \"1.0.0\"\ndescription = \"A pack\"\nlicense = \"private\"\n"),
        );
        self.put(&format!("packs-src/{name}/guides/review.md"), "# Review\n");
        self.path(&format!("packs-src/{name}"))
    }

    fn run(&self, cwd: &Path, org: Option<&str>, args: &[&str]) -> Ran {
        let mut command = Command::new(env!("CARGO_BIN_EXE_forjen"));
        command
            .current_dir(cwd)
            .args(args)
            .env("FORJEN_HOME", self.home())
            .env("FORJEN_ISOLATED_ENGINE", self.home())
            .env("FORJEN_CACHE_DIR", self.home().join("cache"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env_remove("FORJEN_ORG")
            .stdin(Stdio::null());
        if let Some(org) = org {
            command.env("FORJEN_ORG", org);
        }
        let out = command.output().unwrap();
        Ran {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into(),
            err: String::from_utf8_lossy(&out.stderr).into(),
        }
    }

    fn forjen(&self, org: Option<&str>, args: &[&str]) -> Ran {
        self.run(self.dir.path(), org, args)
    }
}

#[test]
fn packs_and_their_history_live_in_the_namespace_of_the_active_organization() {
    let w = World::new();
    let (a, b) = (w.pack("pack-a"), w.pack("pack-b"));
    assert_eq!(w.forjen(Some("a"), &["pack", "add", a.to_str().unwrap()]).code, 0);
    assert_eq!(w.forjen(Some("b"), &["pack", "add", b.to_str().unwrap()]).code, 0);
    assert!(w.home().join("orgs/a/packs/pack-a").is_dir());
    assert!(w.home().join("orgs/b/packs/pack-b").is_dir());
    assert!(!w.home().join("packs").exists(), "nothing at the paths of 0.4.1 while an organization is active");
    assert!(!w.home().join("orgs/a/packs/pack-b").exists());

    let listed = w.forjen(Some("a"), &["pack", "list"]).out;
    assert!(listed.contains("pack-a") && !listed.contains("pack-b"), "{listed}");
    let shown = w.forjen(Some("a"), &["pack", "show", "pack-b"]);
    assert_ne!(shown.code, 0, "a pack of b is not installed from a");
    assert!(!shown.out.contains("review.md"));
    let linted = w.forjen(Some("a"), &["pack", "lint", "pack-b"]);
    assert_ne!(linted.code, 0, "a pack of b is not linted from a: {}", linted.out);

    // A second version in a: its history is a's alone.
    w.put("packs-src/pack-a/pack.toml", "name = \"pack-a\"\nversion = \"1.1.0\"\ndescription = \"A pack\"\nlicense = \"private\"\n");
    assert_eq!(w.forjen(Some("a"), &["pack", "add", a.to_str().unwrap()]).code, 0);
    assert!(w.home().join("orgs/a/pack-history/pack-a").exists());
    assert!(!w.home().join("orgs/b/pack-history").exists());
}

#[test]
fn without_an_organization_state_stays_at_the_paths_of_0_4_1() {
    let w = World::new();
    let a = w.pack("pack-a");
    assert_eq!(w.forjen(None, &["pack", "add", a.to_str().unwrap()]).code, 0);
    assert!(w.home().join("packs/pack-a").is_dir());
    assert!(!w.home().join("orgs").exists());
    assert!(!w.forjen(Some("a"), &["pack", "list"]).out.contains("pack-a"), "an organization does not read the machine's packs");
}

#[test]
fn the_profile_and_the_environment_naming_two_organizations_judge_nothing() {
    let w = World::new();
    let repo = w.repo("repo", Some("b"));
    let ran = w.run(&repo, Some("a"), &["pack", "list"]);
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("FORJEN_ORG") && ran.err.contains("forjen.toml"), "{}", ran.err);
    assert_eq!(fs::read_dir(w.home()).unwrap().count(), 0, "nothing was written");
    // The profile alone sets the organization; the same name in both is no disagreement.
    assert_eq!(w.run(&repo, None, &["pack", "list"]).code, 0);
    assert_eq!(w.run(&repo, Some("b"), &["pack", "list"]).code, 0);
    // A name that is not an organization is refused too.
    assert_eq!(w.forjen(Some("Not Valid"), &["pack", "list"]).code, 126);
}

#[test]
fn the_fleet_leaves_a_repository_of_another_organization_alone() {
    let w = World::new();
    w.repo("fleet/own", Some("a"));
    let other = w.repo("fleet/other", Some("b"));
    w.put("fleet/fleet.toml", "schema = 1\n\n[[repo]]\npath = \"own\"\n\n[[repo]]\npath = \"other\"\n");
    let manifest = w.path("fleet/fleet.toml");
    let before = fs::read_to_string(other.join("forjen.toml")).unwrap();
    let files = |dir: &Path| fs::read_dir(dir).unwrap().count();
    let other_files = files(&other);

    let status = w.run(&w.path("fleet"), Some("a"), &["fleet", "status", "--manifest", manifest.to_str().unwrap(), "--json"]);
    assert_eq!(status.code, 126, "{}{}", status.out, status.err);
    let doc: serde_json::Value = serde_json::from_str(&status.out).unwrap();
    let state = |path: &str| doc["repos"].as_array().unwrap().iter().find(|r| r["path"] == path).unwrap()["state"].clone();
    assert_eq!(state("other"), "unable");
    assert!(doc["repos"][1]["problems"][0].as_str().unwrap().contains("names the organization b"));

    let applied = w.run(&w.path("fleet"), Some("a"), &["fleet", "apply", "--manifest", manifest.to_str().unwrap(), "--yes"]);
    assert_eq!(applied.code, 126, "{}{}", applied.out, applied.err);
    assert!(applied.out.contains("other: left alone"), "{}", applied.out);
    assert_eq!(files(&other), other_files, "nothing was written to it");
    assert_eq!(fs::read_to_string(other.join("forjen.toml")).unwrap(), before);
    assert!(!other.join("forjen.lock").exists());
}

#[test]
fn lab_ingest_keeps_only_the_sessions_of_the_organization() {
    let w = World::new();
    let (mine, theirs, none) = (w.repo("work/mine", Some("a")), w.repo("work/theirs", Some("b")), w.repo("work/plain", None));
    for (id, repo) in [("SA", &mine), ("SB", &theirs), ("SN", &none)] {
        let cwd = repo.canonicalize().unwrap();
        let text = CLAUDE.replace("\"S1\"", &format!("\"{id}\"")).replace("/work/api/src", cwd.to_str().unwrap());
        w.put(&format!("claude/projects/-p-{id}/{id}.jsonl"), &text);
    }
    w.put("codex/sessions/.keep", "");
    let (claude, codex) = (w.path("claude"), w.path("codex"));
    let ran = w.forjen(
        Some("a"),
        &["lab", "ingest", "--since-days", "100000", "--claude-dir", claude.to_str().unwrap(), "--codex-dir", codex.to_str().unwrap()],
    );
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let kept = fs::read_to_string(w.home().join("orgs/a/lab/sessions.jsonl")).unwrap();
    assert_eq!(kept.lines().count(), 1, "{kept}");
    assert!(kept.contains("claude-code:SA"), "{kept}");
    assert!(!w.home().join("lab").exists(), "the lab of the machine is untouched");
}

#[test]
fn without_an_organization_the_fleet_does_not_touch_a_repository_that_names_one() {
    let w = World::new();
    let repo = w.repo("fleet/a", Some("acme"));
    w.put("fleet/fleet.toml", "schema = 1\n\n[[repo]]\npath = \"a\"\n");
    let manifest = w.path("fleet/fleet.toml");
    // A pack of the same name sits in the global namespace.
    let pack = w.pack("acme");
    assert_eq!(w.forjen(None, &["pack", "add", pack.to_str().unwrap()]).code, 0);
    let (before, files) = (fs::read_to_string(repo.join("forjen.toml")).unwrap(), fs::read_dir(&repo).unwrap().count());
    let applied = w.run(&w.path("fleet"), None, &["fleet", "apply", "--manifest", manifest.to_str().unwrap(), "--yes"]);
    assert_eq!(applied.code, 126, "{}{}", applied.out, applied.err);
    assert!(applied.out.contains("organization acme") && applied.out.contains("FORJEN_ORG=acme"), "{}", applied.out);
    assert_eq!(fs::read_dir(&repo).unwrap().count(), files, "nothing was written to it");
    assert_eq!(fs::read_to_string(repo.join("forjen.toml")).unwrap(), before);
    let status = w.run(&w.path("fleet"), None, &["fleet", "status", "--manifest", manifest.to_str().unwrap(), "--json"]);
    assert_eq!(status.code, 126, "{}{}", status.out, status.err);
}

#[test]
fn without_an_organization_lab_ingest_keeps_no_session_of_a_repository_that_names_one() {
    let w = World::new();
    let (named, plain) = (w.repo("work/named", Some("a")), w.repo("work/plain", None));
    for (id, repo) in [("SA", &named), ("SN", &plain)] {
        let cwd = repo.canonicalize().unwrap();
        let text = CLAUDE.replace("\"S1\"", &format!("\"{id}\"")).replace("/work/api/src", cwd.to_str().unwrap());
        w.put(&format!("claude/projects/-p-{id}/{id}.jsonl"), &text);
    }
    w.put("codex/sessions/.keep", "");
    let (claude, codex) = (w.path("claude"), w.path("codex"));
    let ran = w
        .forjen(None, &["lab", "ingest", "--since-days", "100000", "--claude-dir", claude.to_str().unwrap(), "--codex-dir", codex.to_str().unwrap()]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let kept = fs::read_to_string(w.home().join("lab/sessions.jsonl")).unwrap();
    assert_eq!(kept.lines().count(), 1, "{kept}");
    assert!(kept.contains("claude-code:SN") && !kept.contains("claude-code:SA"), "{kept}");
}

/// A log with a use of a skill in each of two repositories' sessions, in a session nobody read, and in none.
const SKILL_LOG: &str = r#"{"ts": "2026-12-08T10:00:00Z", "repo": "mine", "skill": "triage", "via": "model", "session": "SA"}
{"ts": "2026-12-08T10:01:00Z", "repo": "theirs", "skill": "triage", "via": "model", "session": "SB"}
{"ts": "2026-12-08T10:02:00Z", "repo": "plain", "skill": "triage", "via": "model", "session": "SX"}
{"ts": "2026-12-08T10:03:00Z", "repo": "plain", "skill": "triage", "via": "model"}
"#;

fn ingest_with_the_log(w: &World, org: Option<&str>) -> Ran {
    let (mine, theirs) = (w.repo("work/mine", Some("a")), w.repo("work/theirs", Some("b")));
    for (id, repo) in [("SA", &mine), ("SB", &theirs)] {
        let cwd = repo.canonicalize().unwrap();
        let text = CLAUDE.replace("\"S1\"", &format!("\"{id}\"")).replace("/work/api/src", cwd.to_str().unwrap());
        w.put(&format!("claude/projects/-p-{id}/{id}.jsonl"), &text);
    }
    w.put("codex/sessions/.keep", "");
    w.put("skill-usage.jsonl", SKILL_LOG);
    let (claude, codex, log) = (w.path("claude"), w.path("codex"), w.path("skill-usage.jsonl"));
    let args = [
        "lab",
        "ingest",
        "--since-days",
        "100000",
        "--keep-days",
        "100000",
        "--claude-dir",
        claude.to_str().unwrap(),
        "--codex-dir",
        codex.to_str().unwrap(),
        "--skill-log",
        log.to_str().unwrap(),
    ];
    w.forjen(org, &args)
}

#[test]
fn the_skill_log_creates_no_session_in_an_organizations_lab() {
    let w = World::new();
    let ran = ingest_with_the_log(&w, Some("a"));
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("1 use(s) of skills came from the log."), "{}", ran.out);
    assert!(ran.out.contains("3 use(s) of skills from the log left out: not this organization's."), "{}", ran.out);
    let kept = fs::read_to_string(w.home().join("orgs/a/lab/sessions.jsonl")).unwrap();
    assert_eq!(kept.lines().count(), 1, "only the session of the organization: {kept}");
    assert!(kept.contains("claude-code:SA") && kept.contains("triage"), "its use enriched the kept session: {kept}");
    assert!(!kept.contains("skill-events") && !kept.contains("SB") && !kept.contains("SX"), "{kept}");
    assert!(!w.home().join("lab").exists(), "the lab of the machine is untouched");
}

#[test]
fn without_an_organization_the_skill_log_folds_every_event() {
    let w = World::new();
    let ran = ingest_with_the_log(&w, None);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("4 use(s) of skills came from the log.") && !ran.out.contains("left out"), "{}", ran.out);
    let kept = fs::read_to_string(w.home().join("lab/sessions.jsonl")).unwrap();
    assert!(kept.contains("skill-events:SX") && kept.contains("skill-events:SB"), "{kept}");
}

#[test]
fn a_harness_toml_that_is_forjens_and_wrong_names_the_file_and_turns_nothing_off() {
    let w = World::new();
    let pack = w.pack("acme");
    w.put("root/harness.toml", "schema = 1\norg = \"acme\"\n[policy]\nmodes = \"local\"\n");
    let root = w.path("root");
    for args in [vec!["pack", "add", pack.to_str().unwrap()], vec!["harness", "validate"], vec!["pack", "list"]] {
        let ran = w.run(&root, None, &args);
        assert_eq!(ran.code, 126, "{args:?}: {}{}", ran.out, ran.err);
        assert!(ran.err.contains("harness.toml") && ran.err.contains("modes"), "{args:?}: {}", ran.err);
    }
    assert_eq!(fs::read_dir(w.home()).unwrap().count(), 0, "nothing was written, not even in the global namespace");
    // Another tool's harness.toml, with no organization of FORJEN's, is none of FORJEN's business.
    w.put("other/harness.toml", "[runner]\nparallel = true\n");
    assert_eq!(w.run(&w.path("other"), None, &["pack", "list"]).code, 0);
}
