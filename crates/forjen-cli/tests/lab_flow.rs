//! `forjen lab ingest --source rein`, `lab flow` and `lab velocity` on synthetic organizations in
//! temporary directories: no real name, path or record.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::Digest;

struct World {
    dir: tempfile::TempDir,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

fn git_in(dir: &Path, when: &str, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_DATE", when)
        .env("GIT_COMMITTER_DATE", when)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// The name REIN gives the local gate log of a checkout.
fn rein_log_name(checkout: &Path) -> String {
    let path = checkout.to_string_lossy();
    let hash: String = sha2::Sha256::digest(path.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("{}-{hash}.jsonl", checkout.file_name().unwrap().to_string_lossy())
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64()
}

impl World {
    fn new() -> World {
        let world = World { dir: tempfile::tempdir().unwrap() };
        fs::create_dir_all(world.path("home")).unwrap();
        fs::create_dir_all(world.path("rein-log")).unwrap();
        world
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn put(&self, rel: &str, text: &str) {
        let full = self.path(rel);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }

    /// A repository whose profile names `org`, with one shipped change and one local gate log.
    fn planner_repo(&self, rel: &str, org: &str) -> PathBuf {
        self.put(&format!("{rel}/forjen.toml"), &format!("schema = 1\n[harness]\norg = \"{org}\"\n"));
        let dir = self.path(rel);
        git_in(&dir, "@1800000000 +0000", &["init", "-q"]);
        git_in(&dir, "@1800000000 +0000", &["add", "-A"]);
        git_in(&dir, "@1800000000 +0000", &["commit", "-q", "-m", "first"]);
        let t = now() - 3600.0;
        let tree = "/somewhere/secret-tree";
        let gate = |at: f64, kind: &str, task: &str, decision: &str, test: f64| {
            format!(
                r#"{{"at":{at},"change":"c1","decision":"{decision}","exit":{},"kind":"{kind}","repo":"svc","reason":"a reason with /somewhere/secret","slots":[{{"cached":false,"command":"pytest tests/secret_test.py","elapsedMs":{},"exitCode":0,"outcome":"{}","slot":"test"}}],"task":"{task}","tier":"{}","worktree":"{tree}"}}"#,
                if decision == "green" { 0 } else { 1 },
                (test * 1000.0) as u64,
                if decision == "green" { "ok" } else { "failed" },
                if kind == "task" { "task" } else { "full" },
            )
        };
        let log = [
            gate(t, "task", "T1", "red", 30.0),
            gate(t + 60.0, "task", "T1", "green", 20.0),
            gate(t + 120.0, "repo", "", "green", 300.0),
            gate(t + 600.0, "repo", "", "green", 310.0),
        ]
        .join("\n");
        self.put(&format!("{rel}/.rein/ship/c1.gates.jsonl"), &(log + "\n"));
        self.put(
            &format!("{rel}/.rein/ship/archive/c1.json"),
            &format!(
                r#"{{"change":"c1","run_id":"run_1","phase":"done","audit_result":"approved","worktree_paths":{{"svc":"{tree}"}},"changed_files":["secret.py"],"tasks":{{"T1":{{"id":"T1","repo":"svc","agent":"claude","status":"done","launch_head":"0123456789abcdef0123456789abcdef01234567","started_at":{t}}}}}}}"#
            ),
        );
        let local = format!(
            r#"{{"at":{},"base":"main","exit":0,"decision":"green","head":"0123456789abcdef0123456789abcdef01234567","treeState":"abcdef01","kind":"gate","repo":"svc","slots":[{{"cached":false,"command":"pytest","elapsedMs":5000,"outcome":"ok","slot":"test"}}],"tier":"full"}}"#,
            t + 700.0
        );
        self.put(
            &format!("rein-log/{}", rein_log_name(&dir)),
            &format!("{local}\n{}\n", local.replace(&format!("{}", t + 700.0), &format!("{}", t + 800.0))),
        );
        dir
    }

    fn forjen(&self, org: Option<&str>, args: &[&str]) -> Ran {
        let mut command = Command::new(env!("CARGO_BIN_EXE_forjen"));
        command
            .current_dir(self.dir.path())
            .args(args)
            .env("FORJEN_HOME", self.path("home"))
            .env("FORJEN_ISOLATED_ENGINE", self.path("home"))
            .env("FORJEN_CACHE_DIR", self.path("home/cache"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env_remove("FORJEN_ORG")
            .env_remove("REIN_GATE_LOG_DIR")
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

    fn ingest(&self, org: Option<&str>, roots: &[&Path]) -> Ran {
        let log = self.path("rein-log");
        let mut args = vec!["lab", "ingest", "--source", "rein", "--rein-log-dir", log.to_str().unwrap()];
        for root in roots {
            args.extend(["--rein-root", root.to_str().unwrap()]);
        }
        self.forjen(org, &args)
    }
}

fn json(ran: &Ran) -> serde_json::Value {
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{e}: {}", ran.out))
}

#[test]
fn a_planners_records_become_a_flow_without_paths_and_reading_again_adds_nothing() {
    let w = World::new();
    let svc = w.planner_repo("svc", "acme");
    let first = w.ingest(Some("acme"), &[&svc]);
    assert_eq!(first.code, 0, "{}{}", first.out, first.err);
    assert!(first.out.contains("6 new gate(s), 1 new change(s)"), "{}", first.out);
    let again = w.ingest(Some("acme"), &[&svc]);
    assert!(again.out.contains("0 new gate(s), 0 new change(s)"), "{}", again.out);

    let kept = fs::read_to_string(w.path("home/orgs/acme/lab/gates.jsonl")).unwrap()
        + &fs::read_to_string(w.path("home/orgs/acme/lab/changes.jsonl")).unwrap();
    for secret in ["/somewhere", "secret", "a reason"] {
        assert!(!kept.contains(secret), "{secret} kept: {kept}");
    }

    let report = json(&w.forjen(Some("acme"), &["lab", "flow", "--json", "--parallel", "10"]));
    assert_eq!(report["totals"]["gates"], 6);
    assert_eq!(report["totals"]["executions"], 6);
    let repeats = report["repeats"].as_array().unwrap();
    let basis: Vec<&str> = repeats.iter().map(|r| r["basis"].as_str().unwrap()).collect();
    assert_eq!(basis, ["no-task-between", "same-code"], "{repeats:?}");
    let change = &report["changes"][0];
    assert_eq!((change["change"].as_str(), change["gates"].as_u64()), (Some("c1"), Some(4)));
    let integration = change["links"].as_array().unwrap().iter().find(|l| l["step"] == "integration").unwrap();
    assert_eq!(integration["state"], "unknown");
    assert_eq!(report["scenarios"][0]["changes"], 10);
}

#[test]
fn an_organization_reads_only_its_own_planners_records() {
    let w = World::new();
    let mine = w.planner_repo("mine", "acme");
    let theirs = w.planner_repo("theirs", "other");
    w.put("rein-log/unplaced-0000000000000000.jsonl", "{}\n");
    let ran = w.ingest(Some("acme"), &[&mine, &theirs]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("its profile names another organization"), "{}", ran.out);
    assert!(ran.out.contains("1 local gate log(s) of checkouts whose profile names another organization"), "{}", ran.out);
    assert!(ran.out.contains("1 local gate log(s) of no checkout of the roots given"), "{}", ran.out);
    let report = json(&w.forjen(Some("acme"), &["lab", "flow", "--json"]));
    assert_eq!(report["totals"]["gates"], 6, "only acme's: {report}");
    assert!(!w.path("home/orgs/other").exists());
    assert!(!w.path("home/lab/gates.jsonl").exists(), "nothing at the paths of no organization");
}

#[test]
fn velocity_measures_the_history_and_says_what_it_cannot() {
    let w = World::new();
    let repo = w.path("hist");
    fs::create_dir_all(&repo).unwrap();
    let at = |offset: f64| format!("@{} +0000", (now() - 86_400.0 * 5.0 + offset) as u64);
    git_in(&repo, &at(0.0), &["init", "-q"]);
    fs::write(repo.join("a"), "1").unwrap();
    git_in(&repo, &at(0.0), &["add", "-A"]);
    git_in(&repo, &at(0.0), &["commit", "-q", "-m", "root"]);
    git_in(&repo, &at(0.0), &["checkout", "-q", "-b", "topic"]);
    fs::write(repo.join("a"), "2").unwrap();
    git_in(&repo, &at(3600.0), &["commit", "-q", "-am", "work"]);
    git_in(&repo, &at(3600.0), &["checkout", "-q", "main"]);
    git_in(&repo, &at(7200.0), &["merge", "-q", "--no-ff", "-m", "merge", "topic"]);
    git_in(&repo, &at(7200.0), &["tag", "-a", "v1", "-m", "v1"]);
    let report = json(
        &w.forjen(None, &["lab", "velocity", repo.to_str().unwrap(), "--branch", "main", "--since-days", "30", "--release-tags", "v*", "--json"]),
    );
    let measure = |name: &str| report["measures"].as_array().unwrap().iter().find(|m| m["name"] == name).unwrap().clone();
    assert_eq!(measure("lead-time")["p50"], 1.0, "{report}");
    assert_eq!(measure("deployment-frequency")["count"], 1);
    assert!(measure("recovery-time")["value"].is_null());
    assert!(measure("tokens-per-change")["basis"].as_str().unwrap().contains("no agent session"));
}
