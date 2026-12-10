//! The desktop against the real `forjen` binary, in a queue of its own (`FORJEN_ISOLATED_ENGINE`), so the
//! machine's queue is never touched. Proves that every document the desktop reads parses as FORJEN writes
//! it today, and that an operation goes through `engine operate` and comes back.
//!
//! The binary is `FORJEN_DESKTOP_BIN`, else the usual places. Without one the tests say so and pass,
//! unless `FORJEN_DESKTOP_CONTRACT=1` (CI) requires it: then the binary must be FORJEN 0.4.0 or later, and
//! every document of the lab and of 0.4.1 it offers must parse. What a 0.4.0 binary does not offer is
//! read the way the desktop falls back to.

use std::path::PathBuf;
use std::process::Command;

use forjen_desktop_core::exec::CancelToken;
use forjen_desktop_core::gateway::{Cli, Client, locate_binary};
use forjen_desktop_core::ops::{plan_for_queue, plan_for_run};
use forjen_desktop_core::request::{Action, Machine, Org, RunFilter};
use forjen_desktop_core::source::Problem;

struct Fixture {
    client: Client<Cli>,
    queue: tempfile::TempDir,
    home: tempfile::TempDir,
    binary: PathBuf,
}

fn fixture() -> Option<Fixture> {
    let Some(binary) = locate_binary(None) else {
        assert!(std::env::var("FORJEN_DESKTOP_CONTRACT").as_deref() != Ok("1"), "FORJEN_DESKTOP_CONTRACT=1 and no forjen binary found");
        eprintln!("no forjen binary: contract tests not run");
        return None;
    };
    let queue = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let env = vec![
        ("FORJEN_ISOLATED_ENGINE".to_owned(), queue.path().to_string_lossy().into_owned()),
        ("FORJEN_HOME".to_owned(), home.path().to_string_lossy().into_owned()),
    ];
    Some(Fixture { client: Client::new(Cli { binary: binary.clone(), env }), queue, home, binary })
}

fn required() -> bool {
    std::env::var("FORJEN_DESKTOP_CONTRACT").as_deref() == Ok("1")
}

/// The binary's version as `(major, minor, patch)`.
fn version(caps: &forjen_desktop_core::gateway::Capabilities) -> (u32, u32, u32) {
    let mut parts = caps.version.split(['.', '-']).map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

impl Fixture {
    /// A pack with one skill, installed in this FORJEN_HOME from a source directory.
    fn pack(&self) {
        let source = self.home.path().join("source");
        std::fs::create_dir_all(source.join("skills/api")).unwrap();
        std::fs::write(source.join("pack.toml"), "name = \"house\"\nversion = \"1.0.0\"\nlicense = \"private\"\nowner = \"platform\"\n").unwrap();
        std::fs::write(
            source.join("skills/api/SKILL.md"),
            "---\nname: api\ndescription: Work on the api. Use when asked about the api or its errors.\n---\n\n# api\n",
        )
        .unwrap();
        let out = Command::new(&self.binary).env("FORJEN_HOME", self.home.path()).args(["pack", "add"]).arg(&source).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    /// One supervised run in the isolated queue, with a log.
    fn run(&self, label: &str, script: &str) {
        let status = Command::new(&self.binary)
            .env("FORJEN_ISOLATED_ENGINE", self.queue.path())
            .env("FORJEN_HOME", self.home.path())
            .args(["run", "--light", "--label", label, "--", "sh", "-c", script])
            .output()
            .unwrap();
        assert!(status.status.code().is_some(), "{status:?}");
    }
}

#[test]
fn history_detail_explanation_and_log_parse_as_forjen_writes_them() {
    let Some(f) = fixture() else { return };
    f.run("ok", "echo hello from the desktop test");
    f.run("broken", "echo about to fail >&2; exit 3");
    let cancel = CancelToken::new();
    let caps = f.client.capabilities(&cancel).unwrap();
    assert!(caps.has("engine-snapshot") && caps.has("run-list"), "{caps:?}");

    let snapshot = f.client.snapshot(&Machine::Local, &cancel).unwrap();
    assert_eq!(snapshot.queue.scope, "isolated");
    assert!(snapshot.ledger);

    let list = f.client.runs(&Machine::Local, &RunFilter { limit: 50, ..Default::default() }, &cancel).unwrap();
    let labels: Vec<&str> = list.runs.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["broken", "ok"]);
    let broken = &list.runs[0];
    assert_eq!((broken.state_text(), broken.exit_code), ("failed", Some(3)));

    let detail = f.client.run_detail(&Machine::Local, &broken.id, &cancel).unwrap();
    assert_eq!(detail.run.id, broken.id);
    assert!(!detail.events.is_empty());
    let explanation = f.client.explain(&Machine::Local, &broken.id, &cancel).unwrap();
    assert!(!explanation.verdict.is_empty());

    let ok = &list.runs[1];
    let log = f.client.log_tail(&Machine::Local, &ok.id, 65536, &cancel).unwrap();
    assert!(log.iter().any(|r| r.text.contains("hello from the desktop test")), "{log:?}");
}

#[test]
fn a_pause_goes_through_the_queue_and_back() {
    let Some(f) = fixture() else { return };
    f.run("first", "true");
    let cancel = CancelToken::new();
    let pause = plan_for_queue(&Machine::Local, Action::Pause, Some(5)).unwrap();
    let answer = f.client.operate(&pause.request(), &cancel).unwrap();
    assert!(answer.done(), "{answer:?}");
    assert!(f.client.snapshot(&Machine::Local, &cancel).unwrap().pause.is_some());
    let again = f.client.operate(&pause.request(), &cancel).unwrap();
    assert_eq!(again.state, answer.state, "the same identifier is the same operation");
    let resume = plan_for_queue(&Machine::Local, Action::Resume, None).unwrap();
    assert!(f.client.operate(&resume.request(), &cancel).unwrap().done());
    assert!(f.client.snapshot(&Machine::Local, &cancel).unwrap().pause.is_none());
}

#[test]
fn a_refused_operation_is_an_answer_not_an_error() {
    let Some(f) = fixture() else { return };
    f.run("done", "true");
    let cancel = CancelToken::new();
    let run = f.client.runs(&Machine::Local, &RunFilter { limit: 1, ..Default::default() }, &cancel).unwrap().runs.remove(0);
    // The desktop would not offer this (the run ended); the queue must refuse it all the same.
    let mut running = run.clone();
    running.state = forjen_desktop_core::model::run::Named::Known(forjen_contract::run::RunState::Running);
    let plan = plan_for_run(&Machine::Local, &running, None, Action::Cancel, None).unwrap();
    let answer = f.client.operate(&plan.request(), &cancel).unwrap();
    assert!(!answer.done());
    assert!(!answer.code.is_empty(), "{answer:?}");
}

#[test]
fn a_repository_reads_as_check_and_static_verify_reports() {
    let Some(f) = fixture() else { return };
    let repo = tempfile::tempdir().unwrap();
    std::fs::write(repo.path().join("main.py"), "def f(x):\n    return x + 1\n").unwrap();
    let git = |args: &[&str]| Command::new("git").args(args).current_dir(repo.path()).output().unwrap();
    git(&["init", "-q"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "add", "."]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "one"]);
    let cancel = CancelToken::new();
    let check = f.client.check(repo.path(), false, &cancel).unwrap();
    assert!(check.git);
    assert_eq!(check.files.get("python"), Some(&1), "{:?}", check.files);
    let plan = f.client.init_plan(repo.path(), forjen_desktop_core::request::AdoptionMode::Local, &cancel).unwrap();
    assert!(plan.contains("forjen.toml"), "{plan}");
    let verdict = f.client.verify_static(repo.path(), &cancel).unwrap();
    assert!(matches!(verdict.verdict, forjen_contract::report::Verdict::Pass | forjen_contract::report::Verdict::Unable), "{verdict:?}");
    assert!(!repo.path().join("forjen.toml").exists(), "a plan writes nothing");
}

#[test]
fn the_binary_is_one_the_desktop_was_built_for() {
    let Some(f) = fixture() else { return };
    let caps = f.client.capabilities(&CancelToken::new()).unwrap();
    if required() {
        assert!(version(&caps) >= (0, 4, 0), "FORJEN_DESKTOP_CONTRACT=1 needs FORJEN 0.4.0 or later: {}", caps.version);
        assert!(caps.lab(), "a 0.4 binary lists the lab's schemas: {caps:?}");
    }
    if version(&caps) >= (0, 4, 1) {
        for feature in ["runs-list-cursor", "runs-logs-after", "snapshot-remotes", "lab-propose-expect"] {
            assert!(caps.feature(feature), "0.4.1 names {feature}: {:?}", caps.features);
        }
        for schema in ["pack-catalog", "pack-history", "doctor-report", "feature-list"] {
            assert!(caps.has(schema), "0.4.1 lists {schema}");
        }
    } else {
        assert!(caps.features.is_empty(), "before 0.4.1 nothing beyond the documents is used: {:?}", caps.features);
    }
}

/// The improvement lab's documents, with a `FORJEN_HOME` and a queue of their own.
#[test]
fn the_lab_documents_parse_as_forjen_writes_them() {
    let Some(f) = fixture() else { return };
    let cancel = CancelToken::new();
    let caps = f.client.capabilities(&cancel).unwrap();
    if !caps.lab() {
        assert!(!required(), "the lab is part of the contract");
        eprintln!("FORJEN {} has no lab: not run", caps.version);
        return;
    }
    f.run("lab", "true");
    let report = f.client.lab().lab_report(&caps, 7, &cancel).unwrap();
    assert!(report.from <= report.to);
    let perf = f.client.lab().perf_report(&caps, 7, &cancel).unwrap();
    assert!(perf.from <= perf.to);
    assert!(f.client.lab().proposals(&caps, &cancel).unwrap().is_empty(), "a fresh FORJEN_HOME has no proposals");
    // Opportunities are found in one installed pack.
    f.pack();
    let found = f.client.lab().opportunities(&caps, 7, "house", &cancel).unwrap();
    assert_eq!(found.pack, "house");
    assert!(found.opportunities.iter().all(|o| !o.kind.is_empty() && !o.printed.is_empty()), "{found:?}");
    if caps.feature("lab-propose-expect") {
        // A list read again since it was shown: the draft is refused rather than made of another one.
        let other = r#"{"kind":"create","skills":["elsewhere"],"basis":"association","summary":"not shown","support":1}"#;
        let plan = forjen_desktop_core::ops::plan_propose(1, Some("house"), "not shown", Some(other.into()));
        let answer = f.client.execute(&plan, &cancel).expect("FORJEN answers").answer;
        eprintln!("propose --expect answered: {answer:?}");
        assert_eq!(answer.state, "rejected", "a mismatched opportunity is refused: {answer:?}");
        assert!(f.client.lab().proposals(&caps, &cancel).unwrap().is_empty(), "and nothing was drafted");
    }
    if caps.has("pack-history") {
        let history = f.client.lab().pack_history(&caps, "house", &cancel).unwrap();
        assert_eq!(history.installed.version, "1.0.0");
        assert!(history.restorable().is_empty(), "the only version is the one installed: nothing to roll back to");
        let catalog = f.client.lab().pack_catalog(&caps, &cancel).unwrap();
        let house = catalog.packs.iter().find(|p| p.name == "house").expect("listed");
        assert_eq!((house.skills.as_slice(), house.owner.as_str()), (&["api".to_owned()][..], "platform"));
    }
    f.client.reservations(&caps, &cancel).unwrap();
    assert!(f.client.resources(&cancel).unwrap().is_empty(), "nothing registered in a fresh queue");
}

/// A repository with one merge on `main` and a workflow: what Delivery and Pipelines read.
fn demo_repository() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(repo.path())
            .args(["-c", "user.name=demo", "-c", "user.email=demo@example.invalid"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    std::fs::create_dir_all(repo.path().join(".github/workflows")).unwrap();
    std::fs::write(
        repo.path().join(".github/workflows/ci.yml"),
        "name: CI\non: [push]\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - run: cargo test\n",
    )
    .unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "init"]);
    git(&["checkout", "-qb", "feature"]);
    std::fs::write(repo.path().join("a"), "a").unwrap();
    git(&["add", "a"]);
    git(&["commit", "-qm", "feature"]);
    git(&["checkout", "-q", "main"]);
    git(&["merge", "-q", "--no-ff", "feature", "-m", "merge feature"]);
    repo
}

/// Flow, Delivery and Pipelines (FORJEN 0.6.0), with a `FORJEN_HOME` and a queue of their own.
#[test]
fn flow_velocity_and_pipelines_parse_as_forjen_writes_them() {
    let Some(f) = fixture() else { return };
    let cancel = CancelToken::new();
    let caps = f.client.capabilities(&cancel).unwrap();
    if !caps.has("flow-report") {
        assert!(version(&caps) < (0, 6, 0), "0.6.0 offers the flow report");
        assert!(matches!(f.client.lab().flow(&caps, 7, &cancel), Err(forjen_desktop_core::source::Problem::Unsupported { .. })));
        return;
    }
    let flow = f.client.lab().flow(&caps, 7, &cancel).unwrap();
    assert!(flow.since <= flow.until);
    assert_eq!(flow.totals.executions, 0, "a fresh FORJEN_HOME has no gate: {:?}", flow.totals);
    assert!(!flow.unknowns.is_empty(), "and says why nothing is known");

    let repo = demo_repository();
    let velocity = f.client.lab().velocity(&caps, repo.path(), 7, &cancel).unwrap();
    assert_eq!(velocity.branch, "main");
    let measure = |name: &str| velocity.measures.iter().find(|m| m.name == name).unwrap_or_else(|| panic!("{name} listed"));
    assert!(measure("lead-time").value.is_some(), "a merge landed: its lead time is measured");
    let tokens = measure("tokens-per-change");
    assert!(tokens.value.is_none() && !tokens.basis.is_empty(), "no session: absent with its reason, never 0: {tokens:?}");

    let map = f.client.lab().pipelines(&caps, repo.path(), &cancel).unwrap();
    let summary = &map.repos.first().expect("the repository").summary;
    assert_eq!((summary.pipelines, summary.jobs, summary.verifying_jobs), (1, 1, 1), "{summary:?}");
}

#[test]
fn the_doctor_reads_as_checks_whatever_the_version() {
    let Some(f) = fixture() else { return };
    let cancel = CancelToken::new();
    let caps = f.client.capabilities(&cancel).unwrap();
    let repo = tempfile::tempdir().unwrap();
    let doctor = f.client.doctor(&caps, repo.path(), &cancel).unwrap();
    assert!(!doctor.checks.is_empty(), "{doctor:?}");
    assert_eq!(doctor.problems as usize, doctor.checks.iter().filter(|c| !c.ok).count());
}

#[test]
fn the_pack_catalog_and_history_parse_when_offered() {
    let Some(f) = fixture() else { return };
    let cancel = CancelToken::new();
    let caps = f.client.capabilities(&cancel).unwrap();
    if !caps.has("pack-catalog") {
        assert!(version(&caps) < (0, 4, 1), "0.4.1 offers the pack catalog");
        return;
    }
    let catalog = f.client.lab().pack_catalog(&caps, &cancel).unwrap();
    let names: Vec<&str> = catalog.packs.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["core"], "a fresh FORJEN_HOME holds only the embedded pack: {catalog:?}");
    assert!(catalog.packs[0].valid && !catalog.packs[0].version.is_empty());
    assert!(f.client.lab().pack_history(&caps, "absent", &cancel).is_err(), "an unknown pack is refused, not made up");
}

#[test]
fn pages_by_cursor_follow_each_other_without_a_run_lost_or_repeated() {
    let Some(f) = fixture() else { return };
    let cancel = CancelToken::new();
    let caps = f.client.capabilities(&cancel).unwrap();
    for i in 0..5 {
        f.run(&format!("r{i}"), "true");
    }
    if !caps.cursors() {
        let all = f.client.runs(&Machine::Local, &RunFilter { limit: 2, ..Default::default() }, &cancel).unwrap();
        assert!(all.next.is_none(), "an older FORJEN gives no cursor: the desktop asks for more instead");
        return;
    }
    let mut seen = Vec::new();
    let mut cursor = None;
    for _ in 0..5 {
        let page = f.client.runs(&Machine::Local, &RunFilter { limit: 2, cursor: cursor.clone(), ..Default::default() }, &cancel).unwrap();
        seen.extend(page.runs.iter().map(|r| r.label.clone()));
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen, ["r4", "r3", "r2", "r1", "r0"], "newest first, each run once");
}

#[test]
fn a_log_read_after_a_position_gives_the_rest_once() {
    let Some(f) = fixture() else { return };
    let cancel = CancelToken::new();
    let caps = f.client.capabilities(&cancel).unwrap();
    f.run("lines", "for i in 1 2 3 4; do echo line $i; done");
    let id = f.client.runs(&Machine::Local, &RunFilter { limit: 1, ..Default::default() }, &cancel).unwrap().runs.remove(0).id;
    let all = f.client.log_tail(&Machine::Local, &id, 65536, &cancel).unwrap();
    let texts: Vec<&str> = all.iter().map(|r| r.text.as_str()).filter(|t| t.starts_with("line")).collect();
    assert_eq!(texts, ["line 1", "line 2", "line 3", "line 4"]);
    if !caps.log_offsets() {
        return;
    }
    let second = all.iter().find(|r| r.text == "line 2").and_then(|r| r.seq).expect("0.4.1 gives every record its position");
    let mut rest = Vec::new();
    // The run ended: the follow gives what is after the position and stops.
    f.client
        .follow_log(&Machine::Local, &id, Some(second), &cancel, &mut |r| {
            rest.push(r);
            forjen_desktop_core::exec::Flow::Continue
        })
        .unwrap();
    let texts: Vec<&str> = rest.iter().map(|r| r.text.as_str()).filter(|t| t.starts_with("line")).collect();
    assert_eq!(texts, ["line 3", "line 4"], "nothing before the position, nothing twice");
    assert!(rest.windows(2).all(|w| w[0].seq < w[1].seq), "positions only grow");
}

/// A rollback planned and confirmed in the desktop goes through FORJEN and the history says so.
#[test]
fn a_pack_rollback_planned_here_brings_back_the_version_kept() {
    let Some(f) = fixture() else { return };
    let cancel = CancelToken::new();
    let caps = f.client.capabilities(&cancel).unwrap();
    if !caps.has("pack-history") {
        return;
    }
    f.pack();
    // A second version of the same pack: the first is kept.
    let source = f.home.path().join("source");
    std::fs::write(source.join("pack.toml"), "name = \"house\"\nversion = \"1.1.0\"\nlicense = \"private\"\nowner = \"platform\"\n").unwrap();
    let out = Command::new(&f.binary).env("FORJEN_HOME", f.home.path()).args(["pack", "add"]).arg(&source).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let history = f.client.lab().pack_history(&caps, "house", &cancel).unwrap();
    assert_eq!(history.installed.version, "1.1.0");
    let back: Vec<&str> = history.restorable().iter().map(|e| e.version.as_str()).collect();
    assert_eq!(back, ["1.0.0"]);

    let plan = forjen_desktop_core::ops::plan_pack_rollback("house", "1.1.0", Some("1.0.0"));
    assert!(plan.request().writes());
    let done = f.client.execute(&plan, &cancel).unwrap();
    assert!(done.answer.done(), "{:?}", done.answer);
    assert_eq!(f.client.lab().pack_history(&caps, "house", &cancel).unwrap().installed.version, "1.0.0");
}

/// A workspace of one repository with a linked worktree and an unknown tool: what Organization → Harness
/// reads of it (discover, checkouts, inventory and its tasks), each only when this FORJEN offers it.
#[test]
fn a_workspace_reads_as_forjen_writes_it_for_an_organization() {
    let Some(f) = fixture() else { return };
    let cancel = CancelToken::new();
    let caps = f.client.capabilities(&cancel).unwrap();
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("app");
    std::fs::create_dir_all(&app).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&app)
            .args(["-c", "user.name=demo", "-c", "user.email=demo@example.invalid"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    std::fs::write(app.join("package.json"), r#"{"name":"app","scripts":{"test":"vitest run","gen":"weirdtool --go"}}"#).unwrap();
    std::fs::write(app.join("package-lock.json"), "{}").unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "init"]);
    git(&["worktree", "add", "-q", "../app-wt", "-b", "feature"]);
    let acme = Org::new("acme").unwrap();
    let org = f.client.org(&acme);
    if caps.has("harness-discovery") {
        let found = org.discover(&caps, root.path(), &cancel).unwrap();
        assert!(found.repos.iter().any(|r| r.path == "app"), "{found:?}");
    }
    if caps.has("checkout-report") {
        let report = org.checkouts(&caps, root.path(), &cancel).unwrap();
        let app = report.repos.iter().find(|r| r.path == "app").expect("app listed");
        assert_eq!(app.checkouts.len(), 2, "the main checkout and its worktree: {app:?}");
        assert!(app.checkouts[0].main && app.checkouts.iter().all(|c| c.changes.is_some()), "{app:?}");
    } else {
        assert!(matches!(org.checkouts(&caps, root.path(), &cancel), Err(Problem::Unsupported { .. })));
    }
    if !caps.has("inventory-report") {
        assert!(!required() || version(&caps) < (0, 8, 0), "0.8.0 offers the inventory");
        return;
    }
    let inventory = org.inventory(&caps, root.path(), &cancel).unwrap();
    let entry = inventory.repos.iter().find(|r| r.path == "app").expect("app inventoried");
    let unknown = forjen_desktop_core::workspace::unknown_tools(&entry.inventory);
    assert!(unknown.iter().any(|u| u.tool == "weirdtool" && u.task == "npm:gen" && !u.hint.is_empty()), "{unknown:?}");
    if caps.has("inventory-tasks") {
        let tasks = org.inventory_tasks(&caps, root.path(), &cancel).unwrap();
        let reading = forjen_desktop_core::workspace::tasks_of(&tasks, "app").expect("app's tasks read");
        assert_eq!(reading.tasks.len(), entry.inventory.tasks.len(), "one reading per task");
        let groups = forjen_desktop_core::workspace::suite_groups(entry, Some(reading));
        assert!(groups.iter().map(|g| g.names.len()).sum::<usize>() == entry.inventory.suites.len(), "every suite in one group: {groups:?}");
    } else {
        assert!(matches!(org.inventory_tasks(&caps, root.path(), &cancel), Err(Problem::Unsupported { .. })));
    }
}
