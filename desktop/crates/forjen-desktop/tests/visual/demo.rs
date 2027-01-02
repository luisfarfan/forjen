//! A made-up organization, as a FORJEN would describe it: enough work under way, failed and waiting for
//! every screen to have something real to lay out. No recorded data of anybody.

use std::time::{SystemTime, UNIX_EPOCH};

use forjen_desktop_core::gateway::{Recording, recorded_as};
use forjen_desktop_core::request::{Machine, Org, Request as R, RunFilter};
use forjen_desktop_core::settings::{OrgEntry, Settings};
use serde_json::{Value, json};

/// The run the screens open: a test that failed in CI's shape, with its log.
pub const FAILED: &str = "f6bc4f9b97951993d03ba48a6b90886e";
const API: &str = "/work/api";

pub fn settings() -> Settings {
    let org = |name: &str| OrgEntry {
        name: name.into(),
        harness: Some(format!("/work/{name}-harness").into()),
        experiments: (name == "acme").then(|| "/work/acme/experiments".into()),
    };
    Settings {
        organizations: vec![org("acme"), org("northwind")],
        projects: ["api", "web", "search"].map(|r| format!("/work/{r}").into()).to_vec(),
        ..Default::default()
    }
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).expect("after 1970").as_secs_f64()
}

pub fn args(request: &R) -> String {
    request.argv().expect("a request").join(" ")
}

pub fn acme(request: R) -> String {
    recorded_as(&R::InOrg { org: Org::new("acme").expect("a name"), request: Box::new(request) }).expect("a request")
}

const REPOS: [(&str, &str); 4] = [("api", "feat/rate-limits"), ("web", "fix/cart-totals"), ("search", "main"), ("billing", "chore/upgrade-node")];
const CHECKS: [(&str, &str, f64); 6] = [
    ("unit tests", "test-suite", 214.),
    ("clippy", "compile", 48.),
    ("integration tests", "container", 612.),
    ("build image", "build", 187.),
    ("format", "light", 2.1),
    ("contract tests", "heavy", 96.),
];

fn run(i: usize, state: &str) -> Value {
    let (repo, branch) = REPOS[(i * 7 / 3) % REPOS.len()];
    let (label, profile, seconds) = CHECKS[(i * 5 + 1) % CHECKS.len()];
    let seconds = seconds * (1. + (i % 5) as f64 * 0.07);
    let requested = now() - 90. - (i * i) as f64 * 41. - i as f64 * 260.;
    let agent = ["claude-code", "codex"][i % 2];
    let mut r = json!({
        "id": if i == 2 { FAILED.to_owned() } else { format!("{:032x}", 0x41da_c631_9cd4_6e54_u128 * (i as u128 + 3)) },
        "origin": "studio", "kind": "supervised", "state": state, "cleanup": "none",
        "label": label, "profile": profile, "attempt": 1, "requested": requested,
        "queue_seconds": (i % 4) as f64 * 11.3, "run_seconds": if state == "queued" { 0. } else { seconds },
        "priority": 0, "workers": 1 + i % 6, "cancel_requested": false, "cwd": format!("/work/{repo}"),
        "code": {"repo": repo, "worktree": format!("/work/{repo}"), "commit": "29bea771a4fc34757d89dee733e3c28c7b59767d",
                 "branch": branch, "dirty": i.is_multiple_of(3)},
        "requester": {"kind": "agent", "name": agent, "session": "4850c902"},
        "command": "75344d9c97a0b6a6", "log": "kept", "log_bytes": 48_213, "forjen": "0.13.0",
        "usage": {"peak_rss_mb": 420 + i * 133 % 3800, "cpu_seconds": seconds * 3.1, "peak_processes": 9},
    });
    match state {
        "queued" => r["position"] = json!(i + 1),
        "running" => r["started"] = json!(now() - seconds * 0.6),
        _ => {
            r["started"] = json!(requested + 12.);
            r["ended"] = json!(requested + 12. + seconds);
            r["exit_code"] = json!(if state == "passed" { 0 } else { 101 });
        }
    }
    if state == "failed" {
        r["class"] = json!("code");
    }
    r
}

fn history() -> Value {
    let state = |i: usize| match i {
        2 | 9 | 17 | 18 => "failed",
        13 => "cancelled",
        _ => "passed",
    };
    json!({"schema": 1, "runs": (0..42).map(|i| run(i, state(i))).collect::<Vec<_>>()})
}

fn snapshot() -> Value {
    let mut s: Value = serde_json::from_str(include_str!("../fixtures/snapshot.json")).expect("a fixture");
    s["tool"] = json!("forjen 0.13.0");
    s["captured"] = json!(now());
    s["host"]["id"] = json!("studio");
    s["host"]["load1"] = json!(7.9);
    s["host"]["cpu_percent"] = json!(46.0);
    s["host"]["available_mb"] = json!(18_930);
    s["host"]["swap_used_mb"] = json!(512);
    s["host"]["disk_free_mb"] = json!(412_000);
    s["capacity"]["slots_used"] = json!(3);
    s["capacity"]["workers"] = json!(9);
    s["capacity"]["reserved_mb"] = json!(11_400);
    s["active"] = json!([run(30, "running"), run(31, "running"), run(33, "running"), run(34, "queued"), run(36, "queued")]);
    s["recent"] = json!((0..6).map(|i| run(i, if i == 2 { "failed" } else { "passed" })).collect::<Vec<_>>());
    s
}

fn detail() -> Value {
    let mut d: Value = serde_json::from_str(include_str!("../fixtures/show.json")).expect("a fixture");
    let r = run(2, "failed");
    for (k, v) in r.as_object().expect("an object") {
        if d.get("run").is_some() {
            d["run"][k] = v.clone();
        } else {
            d[k] = v.clone();
        }
    }
    d
}

fn log() -> String {
    let mut lines: Vec<String> = (0..46)
        .map(|i| format!("test quota::window::{} ... ok", ["resets_at_midnight", "counts_bursts", "is_per_tenant", "keeps_order"][i % 4]))
        .collect();
    lines.insert(0, "   Compiling api v2.14.0 (/work/api)".into());
    lines.push("test quota::limits::rejects_after_burst ... FAILED".into());
    lines.push("thread 'quota::limits::rejects_after_burst' panicked at src/quota/limits.rs:88:9:".into());
    lines.push("assertion `left == right` failed: the 101st request is refused".into());
    lines.push("  left: 200".into());
    lines.push(" right: 429".into());
    lines.push("test result: FAILED. 412 passed; 1 failed; 0 ignored; finished in 214.02s".into());
    let record =
        |(i, text): (usize, &String)| json!({"seq": i + 1, "ms": i * 90, "stream": if i > 46 { "err" } else { "out" }, "text": text}).to_string();
    lines.iter().enumerate().map(record).collect::<Vec<_>>().join("\n") + "\n"
}

/// Two repositories with work under way, one that only waits, and what each is linked to.
fn live() -> String {
    let t = now();
    let node = |id: &str, kind: &str, repo: &str, label: &str, state: &str, why: &str, ago: f64| {
        let source = match kind {
            _ if label.starts_with("codex") => "codex",
            "session" | "agent" => "claude-code",
            "verification" => "ledger",
            _ => "git",
        };
        json!({"id": id, "kind": kind, "repo": repo, "label": label, "state": state, "why": why, "at": t - ago, "source": source, "evidence": id})
    };
    let commit = |c: char| c.to_string().repeat(40);
    // A tree at a commit, with what it holds.
    let tree = |repo: &str, branch: &str, state: &str, at: char, uncommitted: u32, subjects: &[&str], ago: f64| {
        let mut one = node(&format!("tree:{repo}:{branch}"), "worktree", repo, branch, state, "", ago);
        one["commit"] = json!(commit(at));
        one["facts"] = json!({"uncommitted": uncommitted.to_string(), "ahead": subjects.len().to_string(), "path": format!("/work/{repo}/{}", branch.replace('/', "-"))});
        let made = subjects.iter().enumerate().map(|(i, s)| json!({"commit": commit(at), "at": t - ago - 900. * i as f64, "subject": s}));
        one["commits"] = made.collect();
        one
    };
    let at = |mut one: Value, c: char| {
        one["commit"] = json!(commit(c));
        one
    };
    let nodes = json!([
        node("repository:api", "repository", "api", "api", "active", "two sessions are working in it", 12.),
        node("session:1", "session", "api", "claude-code 3fa9c21b", "active", "a turn is in progress", 12.),
        node("agent:1", "agent", "api", "explorer", "done", "it finished", 900.),
        node("agent:2", "agent", "api", "test writer", "active", "not finished, and writing its record", 20.),
        tree("api", "feat/rate-limits", "active", 'a', 3, &["Refuse the request after the burst", "Count requests per tenant"], 40.),
        tree("web", "feat/rate-limits", "active", 'b', 0, &["Say when a tenant can try again"], 600.),
        tree("billing", "feat/rate-limits", "active", 'c', 0, &["Read the limit of each plan"], 1500.),
        at(node("run:1", "verification", "web", "integration tests", "active", "running", 240.), 'b'),
        at(node("run:2", "verification", "billing", "unit tests", "passed", "passed", 1400.), 'c'),
        node("pull:3", "pull", "billing", "#118", "waiting", "open", 1300.),
        node("session:2", "session", "api", "claude-code 91be07d4", "idle", "open; its last turn ended", 2400.),
        tree("api", "claude/http-client-upgrade-4c81e2", "idle", 'd', 0, &["Move every call to the new client"], 2500.),
        at(node("candidate:1", "candidate", "api", "http-client-upgrade", "failed", "CI failed on this commit", 2300.), 'd'),
        at(node("run:3", "verification", "api", "unit tests", "failed", "1 of 413 tests failed", 2300.), 'd'),
        node("session:3", "session", "web", "claude-code 5d20aa17", "blocked", "it is waiting for a person's answer", 130.),
        tree("web", "fix/cart-totals", "idle", 'e', 1, &["Add the discount before the tax"], 200.),
        node("session:4", "session", "search", "codex 77f3c0e9", "active", "a turn started and has not ended", 30.),
        tree("search", "feat/synonyms", "active", 'f', 5, &[], 60.),
        tree("api", "chore/licences", "idle", '1', 0, &["Name the licence of each package"], 14_000.),
        tree("web", "chore/licences", "idle", '2', 0, &["Name the licence of each package"], 14_400.),
        tree("search", "docs/ranking", "idle", '3', 2, &[], 30_000.),
        tree("api", "fix/timeouts", "idle", '4', 0, &["Give up after ten seconds"], 21_000.),
        tree("web", "feat/dark-receipts", "idle", '5', 0, &["Draw receipts in the dark"], 32_000.),
        at(node("run:4", "verification", "api", "unit tests", "passed", "passed", 20_000.), '4'),
        node("run:5", "verification", "search", "Nightly index 0f3b2a91c", "failed", "failed: rebuild index", 26_000.),
        node("branch:api:origin/main", "branch", "api", "origin/main", "done", "changes integrate here", 20_000.),
        node("branch:web:origin/main", "branch", "web", "origin/main", "done", "changes integrate here", 30_000.),
        node("branch:search:origin/main", "branch", "search", "origin/main", "done", "changes integrate here", 50_000.),
        node("deployment:1", "deployment", "api", "production", "passed", "it succeeded", 18_000.),
    ]);
    let edge =
        |from: &str, to: &str, relation: &str| json!({"from": from, "to": to, "relation": relation, "basis": "commit aaaaaaaaa", "source": "git"});
    let http = "tree:api:claude/http-client-upgrade-4c81e2";
    let edges = json!([
        edge("session:1", "agent:1", "started"),
        edge("session:1", "agent:2", "started"),
        edge("session:1", "tree:api:feat/rate-limits", "works-in"),
        edge("session:1", "tree:web:feat/rate-limits", "works-in"),
        edge("session:1", "tree:billing:feat/rate-limits", "works-in"),
        edge("tree:web:feat/rate-limits", "run:1", "verified"),
        edge("tree:billing:feat/rate-limits", "run:2", "verified"),
        edge("tree:billing:feat/rate-limits", "pull:3", "offered"),
        edge("session:2", http, "works-in"),
        edge(http, "candidate:1", "offered"),
        edge("candidate:1", "run:3", "verified"),
        edge("session:3", "tree:web:fix/cart-totals", "works-in"),
        edge("session:4", "tree:search:feat/synonyms", "works-in"),
        edge("tree:api:fix/timeouts", "run:4", "verified"),
        edge("tree:api:fix/timeouts", "branch:api:origin/main", "integrated"),
        edge("tree:api:fix/timeouts", "deployment:1", "delivered"),
        edge("tree:web:feat/dark-receipts", "branch:web:origin/main", "integrated"),
        edge("branch:search:origin/main", "run:5", "verified"),
    ]);
    let document = json!({"schema": 1, "at": t, "since": t - 86_400., "org": "acme", "machine": "studio", "forjen": "0.13.0", "nodes": nodes, "edges": edges,
    "sources": [
        {"name": "git", "state": "read", "detail": "4 repositories", "newest": t - 12.},
        {"name": "claude-code", "state": "read", "detail": "3 sessions", "newest": t - 12.},
        {"name": "rein", "state": "absent", "detail": "none here"},
    ], "unknowns": ["what is open on another machine is not seen here"]});
    format!("{document}\n")
}

fn tokens(input: u64, output: u64) -> Value {
    json!({"input": input, "output": output, "cache_read": input * 14, "cache_write": input * 2})
}

fn lab() -> Value {
    let usage = |name: &str, pack: &str, sessions: u32, invocations: u32, troubled: u32| {
        json!({"name": name, "version": "1.2.0", "pack": pack, "sessions": sessions, "invocations": invocations,
               "available": sessions + 21, "troubled": troubled, "tokens": tokens(u64::from(sessions) * 41_000, u64::from(sessions) * 9_000)})
    };
    json!({"schema": 1, "forjen": "0.13.0", "from": now() - 30. * 86_400., "to": now(), "sources": {"claude-code": 94, "codex": 31},
        "totals": {"sessions": 125, "runs": 1840, "commands": 9120, "verifications": 412, "tool_errors": 64, "seconds": 401_000., "tokens": tokens(5_200_000, 1_100_000)},
        "models": [usage("claude-opus", "", 81, 0, 4), usage("gpt-codex", "", 31, 0, 3), usage("claude-haiku", "", 13, 0, 0)],
        "skills": [usage("api", "house", 44, 61, 5), usage("deploy", "house", 12, 14, 1), usage("code-review", "core", 38, 52, 2), usage("db-migrations", "house", 3, 3, 2)],
        "insights": [
            {"kind": "repeated-command", "basis": "measured", "subject": "cargo test", "summary": "The whole test suite ran 41 times with no change in between", "measure": 41., "unit": "runs", "next": "Reuse the evidence of the same tree", "evidence": []},
            {"kind": "skill-trouble", "basis": "association", "subject": "db-migrations", "summary": "Sessions that used db-migrations ended with more tool errors", "measure": 2., "unit": "sessions", "next": "Read two of those sessions", "evidence": []}],
        "not_seen": ["sessions on other machines"]})
}

fn perf() -> Value {
    let group = |key: &str, runs: u32, failed: u32, p50: f64| {
        json!({"key": key, "runs": runs, "failed": failed, "oom": 0, "timed_out": failed / 9, "reused": runs / 6, "queue_p50": 2.1, "queue_p95": 48., "run_p50": p50,
               "run_p95": p50 * 2.6, "cpu_seconds": f64::from(runs) * p50 * 2., "peak_rss_mb": 3900, "min_host_available_mb": 6100, "reused_seconds_saved": f64::from(runs) * 9.})
    };
    let repos = [group("api", 912, 61, 88.), group("web", 541, 22, 41.), group("search", 248, 9, 120.), group("billing", 139, 18, 64.)];
    let checks = [
        group("unit tests", 804, 48, 96.),
        group("integration tests", 210, 31, 540.),
        group("clippy", 522, 12, 37.),
        group("build image", 96, 4, 171.),
    ];
    json!({"schema": 1, "forjen": "0.13.0", "from": now() - 30. * 86_400., "to": now(), "machines": ["studio"],
        "runs": {"repo": repos, "check": checks, "machine": [group("studio", 1840, 110, 72.)], "requester": [group("agent:claude-code", 1310, 80, 70.), group("agent:codex", 530, 30, 75.)]},
        "sessions": {"repo": [{"key": "api", "sessions": 61, "seconds": 201_000., "tokens": 3_100_000, "verifications": 240, "rebases": 12, "rebase_seconds": 900., "oom": 0},
                              {"key": "web", "sessions": 40, "seconds": 118_000., "tokens": 1_900_000, "verifications": 121, "rebases": 4, "rebase_seconds": 210., "oom": 0}]},
        "critical": [{"label": "verify api", "root": "aa", "seconds": 870., "queued": 48., "steps": [
            {"label": "build image", "run": "a1", "queue_seconds": 12., "run_seconds": 187.}, {"label": "integration tests", "run": "a2", "queue_seconds": 36., "run_seconds": 612.}]}],
        "correlated": [{"repo": "api", "branch": "feat/rate-limits", "worktrees": 1, "runs": 64, "failed": 9, "reused": 12, "reused_seconds_saved": 1400., "sessions": 5,
                        "session_seconds": 14_100., "rebases": 2, "rebase_seconds": 80., "rein_runs": 4, "rein_sessions": 3, "ci_runs": 6, "ci_failed": 1}]})
}

/// `n` repeated sequences, and one skill whose sessions go badly.
fn opportunities(n: usize) -> Value {
    let steps = [
        ["docker build", "docker push", "kubectl apply"],
        ["pnpm install", "orval", "tsc"],
        ["gh pr create", "gh pr checks", "gh run view"],
        ["terraform plan", "terraform apply", "curl"],
        ["alembic revision", "alembic upgrade", "psql"],
        ["helm lint", "helm template", "helm upgrade"],
        ["gh release create", "gh release upload", "gh release view"],
        ["docker compose", "docker logs", "docker exec"],
    ];
    let create = steps.iter().take(n).enumerate().map(|(i, s)| {
        let support = 31 - i * 3;
        let ids: Vec<String> = (0..support.min(10)).map(|s| session_id(i + s)).collect();
        json!({"kind": "create", "skills": [format!("flow-{}", s.join("-").replace(' ', "-"))], "support": support, "basis": "measured", "evidence": ids,
               "summary": format!("{support} session(s) ran `{}` in this order, and no skill speaks of it", s.join("` → `"))})
    });
    let modify = json!({"kind": "modify", "summary": "4 of 11 sessions with `api` ended in trouble (36%), against 12% of the 83 without it; seen together, not shown to cause it", "skills": ["api"], "support": 4,
                        "basis": "association", "evidence": [session_id(1), session_id(4), session_id(6), session_id(9)]});
    json!({"schema": 1, "pack": "house", "opportunities": create.chain([modify]).collect::<Vec<_>>()})
}

fn session_id(i: usize) -> String {
    format!("claude-code:5e55{i:04}-0000-4000-8000-00000000{i:04}")
}

/// `lab export`: one session per line. The fixture answers with text, so it is a string here.
fn sessions() -> Value {
    let repos = ["api", "web", "search"];
    let line = |i: usize| json!({"schema": 1, "id": session_id(i), "source": "claude-code", "repo": repos[i % 3], "started": now() - i as f64 * 50_000., "ended": now()});
    Value::String((0..14).map(|i| format!("{}\n", line(i))).collect())
}

/// Longer than the widest window draws in one line.
const LONG: &str = "Wait for the health check before moving traffic, say which of the three regions goes first and why, keep the previous version warm until the smoke test ends, and name the person who can stop a deploy that is already half way through";

/// What a screen of the skills shows in the states the usual demo is not in.
#[derive(Clone, Copy, Debug)]
pub enum Skills {
    /// Nothing repeats, and no proposal was drafted.
    Empty,
    Many,
    /// A FORJEN before the lab.
    Old,
}

pub fn gateway_with(state: Skills) -> Recording {
    let (found, proposals) = match state {
        Skills::Old => {
            let schemas = concat!(include_str!("../fixtures/schema.txt"), "harness-report\n");
            return gateway().answer("--version", 0, "forjen 0.3.0\n").answer("schema", 0, schemas);
        }
        Skills::Empty => (json!({"schema": 1, "pack": "house", "opportunities": []}), json!({"schema": 1, "proposals": []})),
        Skills::Many => {
            let one = |i: usize, state: &str| {
                json!({"id": format!("2026-12-{:02}-modify-api-{i:08}", 10 + i), "pack": "house", "kind": "modify", "state": state, "summary": format!("Say what API error {i} means"),
                       "skills": ["api"], "author": {"kind": "agent", "name": "claude-code"}, "files": [{"path": "skills/api/SKILL.md"}]})
            };
            let states = ["published", "evaluated", "rejected", "approved", "draft", "evaluated", "published"];
            let list: Vec<Value> = states.iter().enumerate().map(|(i, s)| one(i, s)).collect();
            (opportunities(8), json!({"schema": 1, "proposals": list}))
        }
    };
    gateway().answer(&acme(R::LabOpportunities { since_days: 30, pack: "house".into() }), 0, &found.to_string()).answer(
        &acme(R::LabProposals),
        0,
        &proposals.to_string(),
    )
}

/// The same answers where what people and agents write as a name or a summary is a paragraph.
pub fn gateway_in_long_words() -> Recording {
    let long = |text: &str, short: &str| {
        let said = text.replace(&format!("\"{short}\""), &Value::from(LONG).to_string());
        assert_ne!(said, text, "{short:?} is no longer in the demo");
        said
    };
    let experiments = R::LabExperiments { dir: "/work/acme/experiments".into() };
    let analysis = long(&lab().to_string(), "Sessions that used db-migrations ended with more tool errors");
    let mut g = gateway().answer(&acme(experiments), 126, &long(include_str!("../fixtures/experiments.json"), "api tests in four shards"));
    for (request, answer) in [
        (R::LabAnalyze { since_days: 30 }, analysis),
        (R::LabFlow { since_days: 30 }, long(&crate::time::flow(), "add-search")),
        (R::PipelineDiscover { repo: API.into() }, long(include_str!("../fixtures/pipeline.json"), "CI")),
    ] {
        g = g.answer(&args(&request), 0, &answer).answer(&acme(request), 0, &answer);
    }
    g
}

/// This machine declares another one, and the program that reaches it is not installed.
pub fn gateway_with_an_unread_machine() -> Recording {
    let mut here = snapshot();
    here["remotes"] = json!(["build-linux"]);
    let there = Machine::remote("build-linux").expect("a name");
    let said = "forjen: machine `build-linux`: cannot start vmctl: No such file or directory (os error 2)\n";
    gateway().answer(&args(&R::Snapshot(Machine::Local)), 0, &here.to_string()).refuse(&args(&R::Snapshot(there)), 126, said)
}

pub fn gateway() -> Recording {
    let schemas = [
        include_str!("../fixtures/schema.txt").trim(),
        "pack-catalog\npack-history\ndoctor-report\nfeature-list\nlab-report\nperf-report\nlab-proposal-list\nlab-opportunities\nlab-proposal",
        "flow-report\nvelocity-report\npipeline-map\nharness-report\nharness-discovery\nbottleneck-report\nperf-experiment-list",
        "checkout-report\ninventory-report\ninventory-tasks\nlive-flow\n",
    ]
    .join("\n");
    let catalog = json!({"schema": 1, "packs": [
        {"name": "core", "version": "0.13.0", "origin": "embedded", "valid": true, "skills": ["code-review"]},
        {"name": "house", "version": "1.3.0", "origin": "local", "owner": "platform", "valid": true, "skills": ["api", "deploy", "db-migrations"]},
        {"name": "frontend", "version": "0.4.1", "origin": "local", "owner": "web", "valid": true, "skills": ["components"]}]});
    let history_of_pack = json!({"schema": 1, "name": "house", "installed": {"version": "1.3.0", "sha256": "cc"}, "entries": [
        {"at": "2026-11-12", "version": "1.1.0", "sha256": "aa", "event": "added", "restorable": true},
        {"at": "2026-11-28", "version": "1.2.0", "sha256": "bb", "event": "added", "restorable": true},
        {"at": "2026-12-09", "version": "1.3.0", "sha256": "cc", "event": "added", "restorable": true}]});
    let proposals = json!({"schema": 1, "proposals": [
        {"id": "p-draft", "pack": "house", "kind": "modify", "state": "draft", "summary": "Say what each API error means", "skills": ["api"], "author": {"kind": "agent", "name": "claude"}, "files": [{"path": "skills/api/SKILL.md"}]},
        {"id": "2026-12-22-create-db-migrations-5e6f7a8b", "pack": "house", "kind": "create", "state": "evaluated", "summary": "A skill for reversible migrations", "skills": ["db-migrations"], "author": {"kind": "agent", "name": "codex"}, "files": [{"path": "skills/db-migrations/SKILL.md"}]},
        // What an agent writes as its summary may be a paragraph: it is the card's title all the same.
        {"id": "2026-12-22-modify-deploy-0a1b2c3d", "pack": "house", "kind": "modify", "state": "evaluated", "summary": LONG, "skills": ["deploy"], "author": {"kind": "agent", "name": "claude-code"}, "files": [{"path": "skills/deploy/SKILL.md"}]}]});
    let opportunities = opportunities(3);
    let first = R::Runs(Machine::Local, RunFilter { limit: 2000, ..Default::default() });
    let log_tail = R::RunLogs { machine: Machine::Local, run: FAILED.into(), tail: 256 * 1024, follow: false, after: None };
    let experiments = Some("/work/acme/experiments".into());
    let status = include_str!("../fixtures/harness-status.json");
    let mut g = Recording::default()
        .answer("--version", 0, "forjen 0.13.0\n")
        .answer("schema", 0, &schemas)
        .answer("schema --features", 0, r#"{"schema":1,"forjen":"0.13.0","features":["runs-list-cursor","runs-logs-after","snapshot-remotes"]}"#)
        .answer(&args(&R::Snapshot(Machine::Local)), 0, &snapshot().to_string())
        .answer(&args(&first), 0, &history().to_string())
        .answer(&args(&R::RunShow(Machine::Local, FAILED.into())), 0, &detail().to_string())
        .answer(&args(&R::RunExplain(Machine::Local, FAILED.into())), 0, include_str!("../fixtures/explain.json"))
        .answer(&args(&log_tail), 0, &log())
        .answer(&acme(R::LabLive { roots: vec!["/work/acme-harness".into()] }), 0, &live())
        .answer(&acme(R::HarnessStatus { root: "/work/acme-harness".into() }), 0, status)
        .answer(&acme(R::LabBottlenecks { since_days: 30, experiments }), 0, &crate::time::bottlenecks())
        .answer(&acme(R::LabExperiments { dir: "/work/acme/experiments".into() }), 126, include_str!("../fixtures/experiments.json"));
    // Read for the organization or for this machine, whichever screen asks.
    for (request, answer) in [
        (R::PackCatalog, catalog),
        (R::LabProposals, proposals),
        (R::PackHistory("house".into()), history_of_pack),
        (R::LabOpportunities { since_days: 30, pack: "house".into() }, opportunities),
        (R::LabSessions { since_days: 30 }, sessions()),
        (R::LabAnalyze { since_days: 30 }, lab()),
        (R::LabPerf { since_days: 30 }, perf()),
    ] {
        // What is not one document is given as the text it is.
        let said = answer.as_str().map_or_else(|| answer.to_string(), str::to_owned);
        g = g.answer(&args(&request), 0, &said).answer(&acme(request), 0, &said);
    }
    let flow = crate::time::flow();
    for (request, answer) in [
        (R::LabFlow { since_days: 30 }, flow.as_str()),
        (R::LabVelocity { repo: API.into(), since_days: 30 }, include_str!("../fixtures/velocity.json")),
        (R::PipelineDiscover { repo: API.into() }, include_str!("../fixtures/pipeline.json")),
    ] {
        g = g.answer(&args(&request), 0, answer).answer(&acme(request), 0, answer);
    }
    let record = r#"{"schema":1,"tree":"t1","commit":"29bea771a","base":"b1","checks":[],"forjen":"0.13.0","certified_at":"2026-12-13T16:35:44Z"}"#;
    g.answer("-C /work/api certified --json", 0, record)
        .answer("-C /work/search certified --json", 0, record)
        .answer("-C /work/web certified --json", 1, "null\n")
        .answer("-C /work/services/catalog certified --json", 1, "null\n")
        .refuse("-C /work/billing certified --json", 126, "forjen: not a git repository")
}
