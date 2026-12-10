use super::*;
use forjen_contract::lab::Tokens;
use forjen_contract::perf::Confidence;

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
        same: Vec::new(),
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

#[test]
fn after_adoption_the_runs_are_read_against_the_baseline_as_the_candidate_was() {
    let side = |label: &str, base: f64| -> Vec<RunView> {
        (0..12).map(|i| run(&format!("{label}{i}"), label, RunState::Passed, f64::from(i), base + f64::from(i % 5))).collect()
    };
    let runs: Vec<RunView> = side("test", 100.0).into_iter().chain(side("test-split", 60.0)).chain(side("test-adopted", 100.0)).collect();
    assert_eq!(experiment(&exp(10), &runs, "0.4.0", "d").unwrap().verdict, ExperimentVerdict::Lower, "the candidate was faster");
    let adopted = Selector { label: "test-adopted".into(), ..Selector::default() };
    let r = after(&exp(10), &adopted, &runs, "0.4.0", "d").unwrap();
    assert_eq!((r.runs, r.verdict), (12, ExperimentVerdict::NoDifference), "and the gain did not hold once adopted");
}

fn on(id: &str, check: &str, state: RunState, at: f64, seconds: f64, commit: &str) -> RunView {
    let mut r = run(id, check, state, at, seconds);
    r.check = check.into();
    r.code.commit = commit.into();
    r
}

#[test]
fn bottlenecks_rank_the_time_spent_by_repository_and_check_and_tell_their_kinds_apart() {
    let mut runs = Vec::new();
    // A slow suite: 40 passes of 10 minutes on 40 commits.
    for i in 0..40 {
        runs.push(on(&format!("s{i}"), "pytest", RunState::Passed, f64::from(i), 600.0, &format!("c{i}")));
    }
    // A flaky one: the same commit fails then passes, five times.
    for i in 0..5 {
        runs.push(on(&format!("f{i}"), "e2e", RunState::Failed, f64::from(i), 300.0, &format!("k{i}")));
        runs.push(on(&format!("p{i}"), "e2e", RunState::Passed, f64::from(i) + 0.5, 300.0, &format!("k{i}")));
    }
    // Proven again: four passes of one clean commit.
    for i in 0..4 {
        runs.push(on(&format!("r{i}"), "lint", RunState::Passed, f64::from(i), 200.0, "same"));
    }
    // One test, then another, on one commit: other commands, so neither repeated nor flaky.
    for i in 0..6 {
        let mut r = on(&format!("o{i}"), "test:one", if i % 2 == 0 { RunState::Failed } else { RunState::Passed }, f64::from(i), 900.0, "one");
        r.command = format!("pytest tests/test_{i}.py");
        runs.push(r);
    }
    // Reported by another system without a command: one commit failed and passed, but which proof each
    // run was cannot be told.
    for i in 0..4 {
        let mut r = on(&format!("x{i}"), "observed", if i % 2 == 0 { RunState::Failed } else { RunState::Passed }, f64::from(i), 600.0, "obs");
        r.command.clear();
        runs.push(r);
    }
    let mut nameless = on("n1", "x", RunState::Passed, 0.0, 1.0, "c");
    nameless.code.repo.clear();
    runs.push(nameless);
    // Contention: eight runs gave up after waiting ten minutes each; they never started.
    for i in 0..8 {
        let mut r = on(&format!("w{i}"), "pytest", RunState::Expired, f64::from(i), 0.0, &format!("w{i}"));
        r.started = None;
        r.ended = Some(f64::from(i) + 600.0);
        r.queue_seconds = 600.0;
        runs.push(r);
    }
    let report = bottlenecks(&runs, &[], &["bad.toml: no".into()], "0.8.0");
    let ids: Vec<&str> = report.bottlenecks.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids.first(), Some(&"slow:api:pytest"), "the most time first: {ids:?}");
    let slow = &report.bottlenecks[0];
    assert_eq!((slow.runs, slow.confidence, slow.hours), (40, Confidence::High, 6.67));
    assert!(ids.contains(&"flaky:api:e2e") && !ids.contains(&"failing:api:e2e"), "a commit that failed and passed is flaky: {ids:?}");
    assert!(ids.contains(&"repeated:api:lint"), "three proofs made again: {ids:?}");
    assert!(
        ids.contains(&"failing:api:test:one")
            && !ids.iter().any(|i| i.ends_with("api:test:one") && !i.starts_with("failing") && !i.starts_with("slow")),
        "{ids:?}"
    );
    let repeated = report.bottlenecks.iter().find(|b| b.id == "repeated:api:lint").unwrap();
    assert_eq!((repeated.runs, repeated.confidence), (3, Confidence::Low));
    assert!(report.unknowns.iter().any(|u| u.starts_with("1 run(s) name no repository")));
    assert!(!ids.contains(&"flaky:api:observed") && !ids.contains(&"repeated:api:observed"), "{ids:?}");
    assert!(report.unknowns.iter().any(|u| u.starts_with("4 run(s) recorded neither")), "{:?}", report.unknowns);
    assert!(report.unknowns.iter().any(|u| u.contains("not measured")), "cost and risk are said to be unmeasured");
    assert!(report.unknowns.iter().any(|u| u == "experiment not read: bad.toml: no"), "{:?}", report.unknowns);
    let waiting = report.bottlenecks.iter().find(|b| b.id == "waiting:api:pytest").expect("the runs that gave up waiting are counted");
    assert!(waiting.measure.contains("8 of them gave up"), "{}", waiting.measure);
    assert!(waiting.hours >= 1.33, "{}", waiting.hours);

    let e = exp(10);
    let tried = forjen_contract::perf::ExperimentFile {
        schema: 1,
        name: e.name,
        hypothesis: e.hypothesis,
        metric: e.metric,
        baseline: Selector { repo: "api".into(), check: "pytest".into(), ..Selector::default() },
        candidate: e.candidate,
        min_runs: 10,
        same: Vec::new(),
        after: None,
        record: Some(forjen_contract::perf::ExperimentRecord { status: forjen_contract::perf::ExperimentStatus::Rejected, ..Default::default() }),
    };
    let report = bottlenecks(&runs, &[("split.toml".into(), tried)], &[], "0.8.0");
    let slow = report.bottlenecks.iter().find(|b| b.id == "slow:api:pytest").unwrap();
    assert_eq!(slow.tried.len(), 1, "a speed experiment whose baseline selects the same check answers its slowness");
    let waiting = report.bottlenecks.iter().find(|b| b.id == "waiting:api:pytest").unwrap();
    assert!(waiting.tried.is_empty(), "but not its waits: they are another measure");
    assert_eq!(slow.tried[0].status, forjen_contract::perf::ExperimentStatus::Rejected);
    assert!(report.bottlenecks.iter().find(|b| b.id == "flaky:api:e2e").unwrap().tried.is_empty());
}

#[test]
fn a_repository_name_with_a_colon_does_not_make_two_ids_one() {
    let mut runs = Vec::new();
    for i in 0..5 {
        let mut a = on(&format!("a{i}"), "c", RunState::Passed, f64::from(i), 600.0, &format!("a{i}"));
        a.code.repo = "a:b".into();
        let mut b = on(&format!("b{i}"), "b:c", RunState::Passed, f64::from(i), 600.0, &format!("b{i}"));
        b.code.repo = "a".into();
        runs.extend([a, b]);
    }
    let ids: Vec<String> = bottlenecks(&runs, &[], &[], "0.8.0").bottlenecks.into_iter().map(|b| b.id).collect();
    assert!(ids.contains(&"slow:a%3Ab:c".to_string()) && ids.contains(&"slow:a:b:c".to_string()), "{ids:?}");
}

#[test]
fn one_machine_does_not_repeat_another_machines_proof() {
    let mut runs = Vec::new();
    for (i, origin) in ["host-a", "host-b", "host-c", "host-d"].iter().enumerate() {
        let mut r = on(&format!("m{i}"), "lint", RunState::Passed, i as f64, 600.0, "same");
        r.origin = (*origin).into();
        runs.push(r);
    }
    let ids: Vec<String> = bottlenecks(&runs, &[], &[], "0.8.0").bottlenecks.into_iter().map(|b| b.id).collect();
    assert!(!ids.iter().any(|i| i.starts_with("repeated")), "{ids:?}");
}

#[test]
fn an_experiment_compares_only_what_both_sides_share() {
    // The baseline mixes two commands on two machines; the candidate ran one of them, on one machine.
    let mut runs = Vec::new();
    for i in 0..12 {
        let mut a = run(&format!("b{i}"), "python3", RunState::Passed, f64::from(i), 100.0 + f64::from(i % 3));
        a.command = if i % 2 == 0 { "affected".into() } else { "one-test".into() };
        a.origin = if i % 3 == 0 { "host-b".into() } else { "host-a".into() };
        runs.push(a);
        let mut c = run(&format!("c{i}"), "test:affected", RunState::Passed, 100.0 + f64::from(i), 100.0 + f64::from(i % 3));
        c.command = "affected".into();
        runs.push(c);
    }
    let mut e = exp(3);
    e.baseline = Selector { label: "python3".into(), ..Selector::default() };
    e.candidate = Selector { label: "test:affected".into(), ..Selector::default() };
    let all = experiment(&e, &runs, "0.9.0", "d").unwrap();
    assert_eq!((all.baseline_runs, all.not_comparable), (12, 0), "without `same`, every selected run is compared");
    e.same = vec!["command".into(), "machine".into()];
    let paired = experiment(&e, &runs, "0.9.0", "d").unwrap();
    // Baseline runs of `affected` on host-a: i in {2, 4, 8, 10}.
    assert_eq!((paired.baseline_runs, paired.candidate_runs, paired.not_comparable), (4, 12, 8));
    // The values go together: a baseline run of `affected` on host-b has no candidate that is both.
    let mut odd = run("c-odd", "test:affected", RunState::Passed, 300.0, 100.0);
    (odd.command, odd.origin) = ("one-test".into(), "host-b".into());
    runs.push(odd);
    let paired = experiment(&e, &runs, "0.9.0", "d").unwrap();
    assert_eq!(paired.baseline_runs, 6, "one-test on host-b (i = 3, 9) joins; affected on host-b (i = 0, 6) still does not");
    e.same = vec!["branch".into()];
    assert!(experiment(&e, &runs, "0.9.0", "d").unwrap_err().contains("one of command, machine, requester"));
}

#[test]
fn bottlenecks_say_elapsed_time_beside_summed_time_and_count_a_parent_once() {
    let mut runs = Vec::new();
    // Ten runs of 100 s, two at a time: 1000 s summed, 500 s elapsed.
    for i in 0..10 {
        let mut r = on(&format!("s{i}"), "suite", RunState::Passed, f64::from(i / 2) * 100.0, 100.0, &format!("c{i}"));
        r.started = Some(r.requested);
        r.ended = Some(r.requested + 100.0);
        r.command = format!("cmd{}", i % 2);
        runs.push(r);
    }
    // A parent that started three children: its time is theirs.
    for i in 0..3 {
        let mut parent = on(&format!("p{i}"), "door", RunState::Passed, 5000.0 + f64::from(i) * 400.0, 300.0, &format!("d{i}"));
        parent.started = Some(parent.requested);
        let mut child = on(&format!("k{i}"), "door", RunState::Passed, parent.requested + 1.0, 290.0, &format!("e{i}"));
        child.parent = Some(parent.id.clone());
        runs.push(parent);
        runs.push(child);
    }
    let report = bottlenecks(&runs, &[], &[], "0.9.0");
    let suite = report.bottlenecks.iter().find(|b| b.id == "slow:api:suite").unwrap();
    assert_eq!((suite.hours, suite.wall_hours, suite.commands), (0.28, Some(0.14), Some(2)));
    let door = report.bottlenecks.iter().find(|b| b.id == "slow:api:door").unwrap();
    assert_eq!(door.runs, 3, "only the children: a parent is not counted twice");
    assert!(report.unknowns.iter().any(|u| u.starts_with("3 run(s) started other runs")), "{:?}", report.unknowns);
    assert!(suite.measure.contains("elapsed 0.14 h") && suite.measure.contains("2 different commands"), "{}", suite.measure);

    // A parent that waited 40 minutes for room before starting its children: that wait is its own.
    let mut waited = on("w0", "door", RunState::Passed, 9000.0, 300.0, "f0");
    waited.queue_seconds = 2400.0;
    waited.started = Some(waited.requested + 2400.0);
    let mut child = on("w1", "door", RunState::Passed, 11_401.0, 290.0, "f1");
    child.parent = Some("w0".into());
    runs.extend([waited, child]);
    let report = bottlenecks(&runs, &[], &[], "0.9.0");
    let wait = report.bottlenecks.iter().find(|b| b.id == "waiting:api:door").expect("the parent's wait is a bottleneck");
    assert!(wait.hours >= 0.66, "{wait:?}");
}
