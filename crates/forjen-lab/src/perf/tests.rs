use super::*;
use forjen_contract::lab::Tokens;

fn run(id: &str, label: &str, state: RunState, requested: f64, seconds: f64) -> RunView {
    let mut view: RunView = serde_json::from_value(serde_json::json!({
        "id": id, "origin": "host-a", "kind": "supervised", "state": state.as_str(), "reason": "", "cleanup": "none", "label": label,
        "check": "", "profile": "heavy", "attempt": 1, "requested": requested, "queue_seconds": 1.0, "run_seconds": seconds, "priority": 0,
        "exclusive": "", "cancel_requested": false, "cwd": "/w/api", "code": {"repo": "api", "worktree": "/w/api", "commit": "c1", "branch": "b", "dirty": false},
        "requester": {"kind": "agent", "name": "claude-code"}, "command": "cargo test", "evidence_key": "", "usage": {}, "log": "", "log_bytes": 0, "forjen": "0.4.0"
    }))
    .expect("a run view");
    view.started = Some(requested + 1.0);
    view.ended = Some(requested + 1.0 + seconds);
    view
}

#[test]
fn runs_are_grouped_by_machine_repository_worktree_requester_namespace_and_check() {
    let mut ci = run("c1", "build", RunState::Passed, 0.0, 30.0);
    ci.origin = "runner-7".into();
    ci.requester.kind = "ci".into();
    ci.requester.name = "github-actions".into();
    ci.kind = forjen_contract::run::RunKind::Observed;
    let mut oom = run("a2", "rein:verify", RunState::Failed, 10.0, 5.0);
    oom.class = Some(FailureClass::OomConfirmed);
    oom.usage.peak_rss_mb = Some(9000);
    oom.usage.cpu_seconds = Some(4.0);
    let mut reused = run("a3", "rein:verify", RunState::Reused, 20.0, 0.0);
    reused.started = None;
    let runs = vec![run("a1", "rein:verify", RunState::Passed, 0.0, 10.0), oom, reused, ci];
    let r = report(&runs, &[], "0.4.0");
    assert_eq!(r.machines.len(), 2, "machines are told apart, by digest");
    assert!(!r.machines.iter().any(|m| m.contains("host")), "never by name");
    let ns = &r.runs["namespace"];
    let rein = ns.iter().find(|g| g.key == "rein").unwrap();
    assert_eq!((rein.runs, rein.failed, rein.oom, rein.reused, rein.peak_rss_mb, rein.cpu_seconds), (3, 1, 1, 1, Some(9000), Some(4.0)));
    assert_eq!(rein.run_p50, 10.0, "a reused run did not run: it is not timed");
    let who: Vec<&str> = r.runs["requester"].iter().map(|g| g.key.as_str()).collect();
    assert_eq!(who, ["agent:claude-code", "ci:github-actions"]);
    assert!(r.runs["worktree"][0].key.len() == 12 && !r.runs["worktree"][0].key.contains('/'), "a worktree by digest");
    let ci_group = r.runs["requester"].iter().find(|g| g.key.starts_with("ci")).unwrap();
    assert_eq!(ci_group.peak_rss_mb, None, "what no run reported is absent, not zero");
}

#[test]
fn the_critical_path_follows_the_child_that_ended_last() {
    let root = run("p", "ship", RunState::Passed, 0.0, 100.0);
    let mut fast = run("k1", "lint", RunState::Passed, 2.0, 5.0);
    fast.parent = Some("p".into());
    let mut slow = run("k2", "test", RunState::Passed, 2.0, 60.0);
    slow.parent = Some("p".into());
    slow.queue_seconds = 20.0;
    let mut deep = run("k3", "e2e", RunState::Passed, 30.0, 40.0);
    deep.parent = Some("k2".into());
    let paths = critical(&[root, fast, slow, deep]);
    assert_eq!(paths.len(), 1);
    let chain: Vec<&str> = paths[0].steps.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(chain, ["ship", "test", "e2e"]);
    assert_eq!(paths[0].queued, 22.0);
    assert_eq!(paths[0].seconds, 101.0);
}

#[test]
fn sessions_show_rebases_memory_and_namespaces_of_skills() {
    let step =
        |kind, seconds: f64, signals: Vec<String>| Step::Command { at: 0.0, shape: "x".into(), kind, seconds: Some(seconds), failed: None, signals };
    let mut s = Session { id: "a:1".into(), repo: "api".into(), machine: "m1".into(), started: 0.0, ended: 600.0, ..Session::default() };
    s.steps = vec![
        Step::Skill { at: 0.0, name: "rein:ship".into(), version: String::new() },
        step(CommandKind::Rebase, 12.0, Vec::new()),
        step(CommandKind::Verify, 40.0, vec!["oom".into()]),
    ];
    s.models = vec![forjen_contract::lab::ModelUse { model: "m".into(), turns: 1, tokens: Tokens { input: 10, ..Tokens::default() } }];
    let plain = Session { id: "a:2".into(), repo: "api".into(), started: 0.0, ended: 60.0, ..Session::default() };
    let r = report(&[], &[s, plain], "0.4.0");
    let rein = r.sessions["namespace"].iter().find(|g| g.key == "rein").unwrap();
    assert_eq!((rein.sessions, rein.rebases, rein.rebase_seconds, rein.oom, rein.verifications, rein.tokens), (1, 1, 12.0, 1, 1, 10));
    assert_eq!(r.sessions["repo"][0].sessions, 2);
    assert!(r.sessions["namespace"].iter().any(|g| g.key.is_empty() && g.sessions == 1), "a session without a namespace is counted apart");
}

fn exp(min_runs: u32) -> Experiment {
    Experiment {
        schema: 1,
        name: "split-tests".into(),
        hypothesis: "splitting the suite shortens it".into(),
        metric: "run_seconds".into(),
        baseline: Selector { label: "test".into(), ..Selector::default() },
        candidate: Selector { label: "test-split".into(), ..Selector::default() },
        min_runs,
    }
}

#[test]
fn an_experiment_says_nothing_without_enough_runs_and_tells_a_shift_from_chance() {
    let side = |label: &str, base: f64, n: u32| -> Vec<RunView> {
        (0..n).map(|i| run(&format!("{label}{i}"), label, RunState::Passed, f64::from(i), base + f64::from(i % 5))).collect()
    };
    let few: Vec<RunView> = side("test", 100.0, 4).into_iter().chain(side("test-split", 60.0, 4)).collect();
    let r = experiment(&exp(10), &few, "0.4.0", "d").unwrap();
    assert_eq!((r.verdict, r.p), (ExperimentVerdict::InsufficientEvidence, None));

    let shifted: Vec<RunView> = side("test", 100.0, 12).into_iter().chain(side("test-split", 60.0, 12)).collect();
    let r = experiment(&exp(10), &shifted, "0.4.0", "d").unwrap();
    assert_eq!(r.verdict, ExperimentVerdict::Lower, "{r:?}");
    assert_eq!(r.evidence.len(), 20);

    let same: Vec<RunView> = side("test", 100.0, 12).into_iter().chain(side("test-split", 100.0, 12)).collect();
    assert_eq!(experiment(&exp(10), &same, "0.4.0", "d").unwrap().verdict, ExperimentVerdict::NoDifference);

    let mut failed = side("test-split", 1.0, 12);
    failed.iter_mut().for_each(|r| r.state = RunState::Failed);
    let with_failures: Vec<RunView> = side("test", 100.0, 12).into_iter().chain(failed).collect();
    assert_eq!(experiment(&exp(10), &with_failures, "0.4.0", "d").unwrap().candidate_runs, 0, "only runs that passed are measured");

    // Tied medians hide nothing: twelve waits of 0s and eight of 5s against twenty of 0s is lower.
    let waits = |label: &str, fives: u32| -> Vec<RunView> {
        (0..20)
            .map(|i| {
                let mut r = run(&format!("{label}{i}"), label, RunState::Passed, f64::from(i), 10.0);
                r.queue_seconds = if i < fives { 5.0 } else { 0.0 };
                r
            })
            .collect()
    };
    let queued: Vec<RunView> = waits("test", 8).into_iter().chain(waits("test-split", 0)).collect();
    let r = experiment(&Experiment { metric: "queue_seconds".into(), ..exp(10) }, &queued, "0.4.0", "d").unwrap();
    assert_eq!((r.baseline_median, r.candidate_median, r.verdict), (Some(0.0), Some(0.0), ExperimentVerdict::Lower), "{r:?}");

    let overlap = Experiment { candidate: Selector::default(), ..exp(1) };
    assert!(experiment(&overlap, &same, "0.4.0", "d").unwrap_err().contains("both sides"));
    assert!(experiment(&Experiment { metric: "vibes".into(), ..exp(1) }, &same, "0.4.0", "d").is_err());
}
