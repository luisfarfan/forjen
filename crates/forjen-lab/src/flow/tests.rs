use forjen_contract::flow::{Change, ChangeRepo, ChangeTask, Gate, GateSlot};
use forjen_contract::lab::Session;
use forjen_contract::run::RunView;

use super::{Input, report};
use crate::collect::rein::{LOCAL, SHIP};

fn slot(name: &str, seconds: f64, outcome: &str, cached: bool) -> GateSlot {
    GateSlot { slot: name.into(), command: String::new(), seconds, cached, outcome: outcome.into(), run: String::new() }
}

fn ship(id: &str, at: f64, kind: &str, task: &str, decision: &str, slots: Vec<GateSlot>) -> Gate {
    Gate {
        schema: 1,
        id: id.into(),
        source: SHIP.into(),
        repo: "api".into(),
        change: "c1".into(),
        task: task.into(),
        tier: if kind == "task" { "task".into() } else { "full".into() },
        kind: kind.into(),
        at,
        decision: decision.into(),
        exit: if decision == "green" { 0 } else { 1 },
        slots,
        ..Gate::default()
    }
}

fn local(id: &str, at: f64, head: &str, tree: &str, outcome: &str) -> Gate {
    Gate {
        schema: 1,
        id: id.into(),
        source: LOCAL.into(),
        repo: "api".into(),
        tier: "full".into(),
        kind: "gate".into(),
        at,
        head: head.into(),
        tree_state: tree.into(),
        decision: if outcome == "ok" { "green".into() } else { "red".into() },
        slots: vec![slot("test", 100.0, outcome, false)],
        ..Gate::default()
    }
}

fn change() -> Change {
    Change {
        schema: 1,
        id: "c1@run_1".into(),
        source: SHIP.into(),
        root: "api".into(),
        change: "c1".into(),
        run: "run_1".into(),
        phase: "done".into(),
        repos: vec![ChangeRepo { repo: "api".into(), worktree: "wt1".into(), ..ChangeRepo::default() }],
        tasks: vec![ChangeTask {
            id: "T1".into(),
            repo: "api".into(),
            agent: "claude".into(),
            status: "done".into(),
            launch_head: "abc1234".into(),
            started: 10.0,
            ..ChangeTask::default()
        }],
        started: 10.0,
        ..Change::default()
    }
}

fn input<'a>(gates: &'a [Gate], changes: &'a [Change], sessions: &'a [Session], runs: &'a [RunView]) -> Input<'a> {
    Input { gates, changes, sessions, runs, since: 0.0, until: 1e12, organization: None, parallel: None }
}

fn gates() -> Vec<Gate> {
    vec![
        ship("g1", 20.0, "task", "T1", "red", vec![slot("lint", 1.0, "ok", false), slot("test", 60.0, "failed", false)]),
        ship("g2", 30.0, "task", "T1", "green", vec![slot("lint", 0.0, "ok", true), slot("test", 50.0, "ok", false)]),
        ship("g3", 40.0, "repo", "", "green", vec![slot("test", 600.0, "ok", false)]),
        // Run again with no task gate in between: a candidate repeat.
        ship("g4", 50.0, "repo", "", "green", vec![slot("test", 610.0, "ok", false)]),
        ship("g5", 60.0, "task", "T1", "green", vec![slot("test", 40.0, "ok", false)]),
        // After a task gate: not a repeat.
        ship("g6", 70.0, "repo", "", "green", vec![slot("test", 620.0, "ok", false)]),
    ]
}

#[test]
fn every_execution_is_counted_once_with_the_reason_it_ran() {
    let mut gates = gates();
    gates.push(gates[0].clone()); // the same record read twice
    let report = report(&input(&gates, &[change()], &[], &[]), "test");
    let task_test = report.verifications.iter().find(|v| v.slot == "test" && v.tier == "task").expect("task test");
    assert_eq!((task_test.executions, task_test.failed), (3, 1));
    let reasons: Vec<(&str, u32)> = task_test.reasons.iter().map(|r| (r.reason.as_str(), r.executions)).collect();
    assert_eq!(reasons, [("task-again-after-green", 1), ("task-gate", 1), ("task-retry-after-red", 1)]);
    let lint = report.verifications.iter().find(|v| v.slot == "lint").expect("lint");
    assert_eq!((lint.executions, lint.cached), (1, 1));
    let full = report.verifications.iter().find(|v| v.tier == "full").expect("full");
    assert_eq!(full.executions, 3);
    assert_eq!(report.totals.gates, 6);
}

#[test]
fn a_full_gate_again_with_no_task_between_is_a_candidate_never_a_proof() {
    let report = report(&input(&gates(), &[change()], &[], &[]), "test");
    assert_eq!(report.repeats.len(), 1);
    let repeat = &report.repeats[0];
    assert_eq!((repeat.basis.as_str(), repeat.executions, repeat.seconds), ("no-task-between", 1, 610.0));
    assert!(report.unknowns.iter().any(|u| u.contains("name no commit")), "{:?}", report.unknowns);
}

#[test]
fn a_pass_on_the_same_commit_and_tree_is_a_measured_repeat() {
    let gates = vec![
        local("a", 1.0, "abc1234", "t1", "ok"),
        local("b", 2.0, "abc1234", "t1", "ok"),
        local("c", 3.0, "abc1234", "t2", "ok"), // another tree: not the same code
        local("d", 4.0, "def5678", "", "ok"),
        local("e", 5.0, "def5678", "", "ok"), // no tree state: cannot be proven
    ];
    let report = report(&input(&gates, &[], &[], &[]), "test");
    assert_eq!(report.repeats.len(), 1);
    assert_eq!((report.repeats[0].basis.as_str(), report.repeats[0].executions), ("same-code", 1));
    assert!(report.unknowns.iter().any(|u| u.starts_with("2 of 5 local gate(s)")), "{:?}", report.unknowns);
}

#[test]
fn a_change_is_traced_by_identifiers_and_says_what_cannot_be_joined() {
    let session = Session { id: "s".into(), worktree: "wt1".into(), started: 0.0, ended: 100.0, ..Session::default() };
    let other = Session { id: "o".into(), worktree: "elsewhere".into(), started: 15.0, ended: 25.0, ..Session::default() };
    let report = report(&input(&gates(), &[change()], &[session, other], &[]), "test");
    let trace = &report.changes[0];
    assert_eq!((trace.gates, trace.sessions, trace.span_seconds), (6, 1, 60.0));
    assert_eq!(trace.tasks[0].red_gates, 1);
    let state = |step: &str| trace.links.iter().find(|l| l.step == step).map(|l| l.state.as_str()).unwrap();
    assert_eq!(state("worktree"), "known");
    assert_eq!(state("commit"), "known");
    assert_eq!(state("integration"), "unknown");
    assert_eq!(state("production"), "unknown");
}

#[test]
fn a_supervised_run_of_the_planner_is_not_counted_twice() {
    let run = |id: &str, label: &str| -> RunView {
        serde_json::from_value(serde_json::json!({
            "id": id, "origin": "host-a", "kind": "supervised", "state": "passed", "reason": "", "cleanup": "none", "label": label,
            "check": "test", "profile": "heavy", "attempt": 1, "requested": 1.0, "started": 1.0, "ended": 9.0, "queue_seconds": 0.0,
            "run_seconds": 8.0, "priority": 0, "exclusive": "", "cancel_requested": false, "cwd": "/w/api",
            "code": {"repo": "api", "worktree": "/w/api", "commit": "c1", "branch": "b", "dirty": false},
            "requester": {"kind": "agent", "name": "claude-code"}, "command": "pytest", "evidence_key": "", "usage": {}, "log": "", "log_bytes": 0, "forjen": "0.5.0"
        }))
        .expect("a run view")
    };
    let (run, own) = (run("r", "rein:verify"), run("q", "build"));
    let report = report(&input(&gates(), &[change()], &[], &[run, own]), "test");
    let engine: Vec<_> = report.verifications.iter().filter(|v| v.source == "engine").collect();
    assert_eq!(engine.len(), 1, "only the run outside the planner's namespace is counted");
    let dup = report.sources.iter().find(|s| s.source == "engine (rein)").expect("seen");
    assert_eq!(dup.duplicates, 1);
    assert_eq!((report.totals.supervised, report.totals.executions), (1, 7), "the engine's run is counted apart, never added");
    assert!(report.unknowns.iter().any(|u| u.contains("counted apart")));

    // A slot that names the engine's run: that run is the same execution, removed by its id.
    let mut gates = gates();
    gates[0].slots[1].run = "q".into();
    let report = super::report(&input(&gates, &[change()], &[], &[own_run()]), "test");
    assert_eq!(report.totals.supervised, 0, "{:?}", report.verifications);
    assert_eq!(report.sources.iter().find(|s| s.source == "engine (rein)").map(|s| s.duplicates), Some(1));
    assert!(
        report.unknowns.iter().any(|u| u.contains("1 of 8 gate slot(s) are joined") && u.contains("(1 name one, 0 of those")),
        "{:?}",
        report.unknowns
    );
    gates[0].slots[0].run = "not-in-this-ledger".into();
    let report = super::report(&input(&gates, &[change()], &[], &[own_run()]), "test");
    let joined = report.unknowns.iter().find(|u| u.contains("joined to the engine run")).expect("the fraction is said");
    assert!(joined.contains("2 name one, 1 of those are not in the ledger read"), "{joined}");
}

fn own_run() -> RunView {
    serde_json::from_value(serde_json::json!({
        "id": "q", "origin": "host-a", "kind": "supervised", "state": "passed", "reason": "", "cleanup": "none", "label": "build",
        "check": "test", "profile": "heavy", "attempt": 1, "requested": 1.0, "started": 1.0, "ended": 9.0, "queue_seconds": 0.0,
        "run_seconds": 8.0, "priority": 0, "exclusive": "", "cancel_requested": false, "cwd": "/w/api",
        "code": {"repo": "api", "worktree": "/w/api", "commit": "c1", "branch": "b", "dirty": false},
        "requester": {"kind": "agent", "name": "claude-code"}, "command": "pytest", "evidence_key": "", "usage": {}, "log": "", "log_bytes": 0, "forjen": "0.5.0"
    }))
    .expect("a run view")
}

#[test]
fn concurrency_counts_changes_that_overlap() {
    let mut second = change();
    second.id = "c2@run_2".into();
    second.change = "c2".into();
    second.started = 25.0;
    let mut third = change();
    third.id = "c3@run_3".into();
    third.change = "c3".into();
    third.started = 500.0;
    let mut gates = gates();
    gates.push(Gate { id: "x".into(), change: "c2".into(), at: 45.0, ..gates[2].clone() });
    gates.push(Gate { id: "y".into(), change: "c3".into(), at: 510.0, ..gates[2].clone() });
    let report = report(&input(&gates, &[change(), second, third], &[], &[]), "test");
    assert_eq!(report.concurrency.max_changes, 2);
    assert_eq!(report.concurrency.by_repo[0].max_changes, 2);
}

#[test]
fn a_scenario_certifies_the_candidate_once_and_keeps_its_conditions() {
    let mut i = input(&[], &[], &[], &[]);
    let gates = gates();
    let changes = [change()];
    i.gates = &gates;
    i.changes = &changes;
    i.parallel = Some(10);
    let report = report(&i, "test");
    let s = &report.scenarios[0];
    // Task gates 1+60+50+40 = 151 s; three full gates of a median 610 s.
    assert_eq!((s.task_seconds, s.full_gates, s.full_seconds), (151.0, 3.0, 610.0));
    assert_eq!(s.recorded_seconds, 10.0 * (151.0 + 3.0 * 610.0));
    assert_eq!(s.candidate_seconds, 10.0 * 151.0 + 610.0);
    assert_eq!(s.candidate_with_failure_seconds, 10.0 * 151.0 + 610.0 * 6.0);
    assert!(s.conditions.iter().any(|c| c.contains("exact commit")));
}

#[test]
fn the_same_records_give_the_same_report() {
    let a = serde_json::to_string(&report(&input(&gates(), &[change()], &[], &[]), "t")).unwrap();
    let mut reversed = gates();
    reversed.reverse();
    let b = serde_json::to_string(&report(&input(&reversed, &[change()], &[], &[]), "t")).unwrap();
    assert_eq!(a, b);
}

#[test]
fn a_shipped_gate_written_again_in_its_trees_local_log_is_counted_once() {
    let mut gates = gates();
    for g in &mut gates {
        g.worktree = "wt1".into();
    }
    let mut echo = gates[2].clone();
    echo.id = "echo".into();
    echo.source = LOCAL.into();
    echo.kind = "gate".into();
    echo.at += 1.0;
    let mut other_tree = echo.clone();
    other_tree.id = "elsewhere".into();
    other_tree.worktree = "wt2".into();
    let mut other_time = echo.clone();
    other_time.id = "slower".into();
    other_time.slots[0].seconds += 0.001;
    gates.extend([echo, other_tree, other_time]);
    let report = report(&input(&gates, &[change()], &[], &[]), "test");
    assert_eq!(report.totals.gates, 8, "the echo is left out, the other two are not");
    let local = report.sources.iter().find(|s| s.source == LOCAL).unwrap();
    assert_eq!((local.records, local.duplicates), (3, 1));
}
