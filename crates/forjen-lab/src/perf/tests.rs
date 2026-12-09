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
    let r = report(&runs, &[], &[], "0.4.0");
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
    let r = report(&[], &[], &[s, plain], "0.4.0");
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
    let r = experiment(&exp(10), &with_failures, "0.4.0", "d").unwrap();
    assert_eq!(r.candidate_runs, 0, "only runs that passed are measured");
    assert_eq!((r.baseline_failed, r.candidate_failed, r.failure_verdict), (0, 12, ExperimentVerdict::Higher), "but every failure is counted");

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

#[test]
fn groups_measure_disk_temporary_resources_cleanup_and_what_reuse_saved() {
    let mut first = run("a1", "verify", RunState::Passed, 0.0, 120.0);
    first.usage.min_host_disk_free_mb = Some(9000);
    first.cleanup = forjen_contract::run::Cleanup::Cleaned;
    let mut again = run("a2", "verify", RunState::Reused, 10.0, 0.0);
    again.reused_from = Some("a1".into());
    let mut left = run("a3", "verify", RunState::Failed, 20.0, 5.0);
    left.usage.min_host_disk_free_mb = Some(700);
    left.cleanup = forjen_contract::run::Cleanup::Pending;
    let resource = |id: &str, run: &str, kind: &str, state: &str, disk: u64, used: Option<u64>| -> ResourceView {
        let mut r: ResourceView = serde_json::from_value(serde_json::json!({
            "id": id, "run": run, "kind": kind, "name": id, "state": state, "memory_mb": 0, "disk_mb": disk, "created": 0.0
        }))
        .unwrap();
        r.used.disk_mb = used;
        r
    };
    let resources = [resource("t1", "a1", "tempdir", "released", 100, Some(300)), resource("d1", "a3", "postgres", "pending", 500, None)];
    let r = report(&[first, again, left], &resources, &[], "0.4.0");
    let g = &r.runs["check"][0];
    assert_eq!((g.min_host_disk_free_mb, g.resource_disk_mb, g.resource_tmpfs_mb), (Some(700), Some(800), Some(0)), "measured beats registered");
    assert_eq!((g.temp_dirs, g.resources_pending, g.cleaned, g.cleanup_pending), (1, 1, 1, 1));
    assert_eq!(g.reused_seconds_saved, 120.0, "a reused run saved what the run it reused took");
    let none = report(&[run("b1", "lint", RunState::Passed, 0.0, 1.0)], &[], &[], "0.4.0");
    assert_eq!(none.runs["check"][0].resource_disk_mb, None, "no resources: absent, not zero");
}

#[test]
fn a_repository_and_branch_tie_together_sessions_worktrees_ci_and_rein() {
    let mut ci = run("c1", "build", RunState::Failed, 0.0, 30.0);
    ci.kind = forjen_contract::run::RunKind::Observed;
    ci.code.worktree = String::new();
    let rein = run("r1", "rein:verify", RunState::Passed, 5.0, 10.0);
    let mut other = run("o1", "build", RunState::Passed, 5.0, 10.0);
    other.code.branch = "main".into();
    let rebase =
        Step::Command { at: 0.0, shape: "git rebase".into(), kind: CommandKind::Rebase, seconds: Some(8.0), failed: None, signals: Vec::new() };
    let session = Session {
        id: "a:1".into(),
        repo: "api".into(),
        branch: digest("b"),
        worktree: "elsewhere".into(),
        started: 0.0,
        ended: 300.0,
        steps: vec![Step::Skill { at: 0.0, name: "rein:ship".into(), version: String::new() }, rebase],
        ..Session::default()
    };
    let r = report(&[ci, rein, other], &[], &[session], "0.4.0");
    let b = r.correlated.iter().find(|c| c.branch == digest("b")).expect("the branch the session and the runs share");
    assert_eq!((b.repo.as_str(), b.sessions, b.runs, b.ci_runs, b.ci_failed, b.rein_runs, b.rein_sessions), ("api", 1, 1, 1, 1, 1, 1));
    assert_eq!((b.rebases, b.rebase_seconds, b.worktrees), (1, 8.0, 2), "the session's worktree and the runs' are two");
    assert!(!r.correlated.iter().any(|c| c.branch == "main" || c.branch == "b"), "a branch is never named");
    assert_eq!(r.correlated.len(), 2);
}

#[test]
fn an_experiment_names_what_else_differs_between_its_sides() {
    let side = |label: &str, at: f64, version: &str, origin: &str| -> Vec<RunView> {
        (0..12)
            .map(|i| {
                let mut r = run(&format!("{label}{i}"), label, RunState::Passed, at + f64::from(i), 100.0);
                r.forjen = version.into();
                r.origin = origin.into();
                r
            })
            .collect()
    };
    let before_after: Vec<RunView> = side("test", 0.0, "0.3.0", "host-a").into_iter().chain(side("test-split", 1000.0, "0.4.0", "host-b")).collect();
    let r = experiment(&exp(10), &before_after, "0.4.0", "d").unwrap();
    let said = r.confounders.join(" | ");
    assert!(said.contains("machines: the baseline ran on 1 machine(s), the candidate on 1, 0 of them shared"), "{said}");
    assert!(said.contains("FORJEN versions: the baseline 0.3.0; the candidate 0.4.0") && said.contains("time:"), "{said}");
    assert!(!said.contains("host-"), "machines are counted, never named");
    let interleaved: Vec<RunView> = side("test", 0.0, "0.4.0", "host-a").into_iter().chain(side("test-split", 0.5, "0.4.0", "host-a")).collect();
    assert!(experiment(&exp(10), &interleaved, "0.4.0", "d").unwrap().confounders.is_empty(), "same machines, version, repository and time");
}
