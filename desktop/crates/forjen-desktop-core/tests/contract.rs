//! The desktop against the real `forjen` binary, in a queue of its own (`FORJEN_ISOLATED_ENGINE`), so the
//! machine's queue is never touched. Proves that every document the desktop reads parses as FORJEN writes
//! it today, and that an operation goes through `engine operate` and comes back.
//!
//! The binary is `FORJEN_DESKTOP_BIN`, else the usual places. Without one the tests say so and pass,
//! unless `FORJEN_DESKTOP_CONTRACT=1` (CI) requires it.

use std::path::PathBuf;
use std::process::Command;

use forjen_desktop_core::exec::CancelToken;
use forjen_desktop_core::gateway::{Cli, Client, locate_binary};
use forjen_desktop_core::ops::{plan_for_queue, plan_for_run};
use forjen_desktop_core::request::{Action, Machine, RunFilter};

struct Fixture {
    client: Client<Cli>,
    queue: tempfile::TempDir,
    binary: PathBuf,
}

fn fixture() -> Option<Fixture> {
    let Some(binary) = locate_binary(None) else {
        assert!(std::env::var("FORJEN_DESKTOP_CONTRACT").as_deref() != Ok("1"), "FORJEN_DESKTOP_CONTRACT=1 and no forjen binary found");
        eprintln!("no forjen binary: contract tests not run");
        return None;
    };
    let queue = tempfile::tempdir().unwrap();
    let env = vec![("FORJEN_ISOLATED_ENGINE".to_owned(), queue.path().to_string_lossy().into_owned())];
    Some(Fixture { client: Client::new(Cli { binary: binary.clone(), env }), queue, binary })
}

impl Fixture {
    /// One supervised run in the isolated queue, with a log.
    fn run(&self, label: &str, script: &str) {
        let status = Command::new(&self.binary)
            .env("FORJEN_ISOLATED_ENGINE", self.queue.path())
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
    let plan = plan_for_run(&Machine::Local, &running, Action::Cancel, None).unwrap();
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

/// The improvement lab's documents, against a FORJEN 0.4.0 binary named by `FORJEN_DESKTOP_LAB_BIN`, with
/// a `FORJEN_HOME` and a queue of their own. Skipped without one: 0.4.0 is not released yet.
#[test]
fn the_lab_documents_parse_as_forjen_0_4_writes_them() {
    let Some(binary) = std::env::var_os("FORJEN_DESKTOP_LAB_BIN").map(PathBuf::from) else {
        eprintln!("FORJEN_DESKTOP_LAB_BIN not set: lab contract not run");
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let queue = tempfile::tempdir().unwrap();
    let env = vec![
        ("FORJEN_HOME".to_owned(), home.path().to_string_lossy().into_owned()),
        ("FORJEN_ISOLATED_ENGINE".to_owned(), queue.path().to_string_lossy().into_owned()),
    ];
    let client = Client::new(Cli { binary, env });
    let cancel = CancelToken::new();
    let caps = client.capabilities(&cancel).unwrap();
    assert!(caps.lab(), "a 0.4.0 binary lists the lab's schemas: {caps:?}");
    let report = client.lab_report(&caps, 7, &cancel).unwrap();
    assert!(report.from <= report.to);
    let perf = client.perf_report(&caps, 7, &cancel).unwrap();
    assert!(perf.from <= perf.to);
    assert!(client.proposals(&caps, &cancel).unwrap().is_empty(), "a fresh FORJEN_HOME has no proposals");
}
