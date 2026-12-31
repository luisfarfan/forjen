use std::collections::BTreeMap;

use forjen_contract::live::{
    DeliveryKind, DeliveryObservation, DeliveryState, LiveCertified, LiveCommit, LiveFlow, LiveNode, LiveRelation, LiveState,
};
use forjen_contract::run::{RunState, RunView};
use serde_json::json;

use super::agents;
use super::graph::{self, Agent, Ancestry, Candidate, Facts, Repo, Session, Stage, Tip, Tree};
use super::{orca, reflog};

const NOW: f64 = 1_800_000_000.0;

fn sha(letter: char) -> String {
    letter.to_string().repeat(40)
}

/// Which commits each tip holds, and which changes it holds under other commits.
#[derive(Default)]
struct Git {
    holds: Vec<(char, char)>,
    same: Vec<(char, char)>,
    missing: Vec<char>,
}

impl Ancestry for Git {
    fn contains(&self, _: &str, tip: &str, commit: &str) -> Option<bool> {
        let has = |list: &[(char, char)]| list.iter().any(|(t, c)| sha(*t) == tip && sha(*c) == commit);
        (!self.missing.iter().any(|m| sha(*m) == commit)).then(|| tip == commit || has(&self.holds))
    }

    fn equivalent(&self, _: &str, tip: &str, commit: &str) -> Option<bool> {
        Some(self.same.iter().any(|(t, c)| sha(*t) == tip && sha(*c) == commit))
    }
}

fn tip(name: &str, commit: char) -> Option<Tip> {
    Some(Tip { name: name.into(), commit: sha(commit), at: Some(NOW) })
}

/// A working tree at `/wt/<name>` whose last commit, when it made one, is `made`.
fn tree(name: &str, start: char, made: Option<char>) -> Tree {
    let commits = made.map(|c| LiveCommit { commit: sha(c), at: NOW, subject: "work".into() });
    Tree {
        path: format!("/wt/{name}"),
        branch: name.into(),
        head: sha(made.unwrap_or(start)),
        start: sha(start),
        made: commits.into_iter().collect(),
        changes: Some(0),
        ..Tree::default()
    }
}

fn repo(trees: Vec<Tree>) -> Repo {
    Repo {
        name: "api".into(),
        path: "/api".into(),
        remote: "acme/api".into(),
        integration: tip("origin/develop", 'd'),
        production: tip("origin/main", 'm'),
        trees,
        ..Repo::default()
    }
}

fn facts(repos: Vec<Repo>) -> Facts {
    Facts { now: NOW, since: NOW - 86_400.0, repos, ..Facts::default() }
}

fn run(id: &str, commit: char, state: &str, requester: serde_json::Value) -> RunView {
    serde_json::from_value(json!({
        "id": id, "origin": "m", "kind": "observed", "state": state, "reason": "", "cleanup": "none", "label": "ci", "profile": "", "attempt": 1,
        "requested": NOW - 10.0, "ended": if RunState::parse(state).unwrap().is_final() { json!(NOW - 5.0) } else { json!(null) },
        "queue_seconds": 0.0, "run_seconds": 5.0, "priority": 0, "cancel_requested": false, "cwd": "", "command": "", "evidence_key": "", "log": "", "log_bytes": 0, "forjen": "",
        "code": {"repo": "api", "worktree": "", "commit": sha(commit), "branch": "", "dirty": false, "snapshot": ""}, "requester": requester, "usage": {}
    }))
    .unwrap()
}

fn ci(id: &str, commit: char, state: &str, job: &str) -> RunView {
    run(
        id,
        commit,
        state,
        json!({"kind": "ci", "name": "ci", "session": "", "labels": {}, "ci": {"workflow": "verify", "job": job, "repository": "acme/api"}}),
    )
}

fn said(kind: DeliveryKind, id: &str, state: DeliveryState, commit: char, at: f64) -> DeliveryObservation {
    let environment = if matches!(kind, DeliveryKind::Deployment | DeliveryKind::Served) { "prod" } else { "" };
    DeliveryObservation {
        schema: 1,
        source: "provider".into(),
        source_id: id.into(),
        kind,
        repository: "acme/API".into(),
        state,
        name: id.into(),
        commit: sha(commit),
        merge_commit: String::new(),
        target: "develop".into(),
        environment: environment.into(),
        digest: String::new(),
        url: String::new(),
        at,
        observed: at,
    }
}

fn by<'a>(flow: &'a LiveFlow, start: &str) -> &'a LiveNode {
    flow.nodes
        .iter()
        .find(|n| n.id.starts_with(start))
        .unwrap_or_else(|| panic!("{start} is not in {:?}", flow.nodes.iter().map(|n| &n.id).collect::<Vec<_>>()))
}

fn joined(flow: &LiveFlow, from: &str, to: &str, relation: LiveRelation) -> Option<String> {
    flow.edges.iter().find(|e| e.from.starts_with(from) && e.to.starts_with(to) && e.relation == relation).map(|e| e.basis.clone())
}

#[test]
fn the_commit_a_tree_started_from_is_not_one_it_produced() {
    let git = Git { holds: vec![('d', 'a')], ..Git::default() };
    let flow = graph::assemble(&facts(vec![repo(vec![tree("new", 'a', None)])]), &git);
    let new = by(&flow, "worktree:/wt/new");
    assert_eq!((new.facts["started from"].as_str(), new.commits.len()), (sha('a').as_str(), 0));
    assert_eq!(joined(&flow, "worktree:/wt/new", "branch:", LiveRelation::Integrated), None, "its start is in develop; nothing of it is");
}

#[test]
fn integration_is_known_by_the_commit_by_its_patch_or_not_at_all() {
    let trees = vec![tree("merged", 'a', Some('b')), tree("rebased", 'a', Some('c')), tree("open", 'a', Some('e'))];
    let git = Git { holds: vec![('d', 'b')], same: vec![('d', 'c')], ..Git::default() };
    let flow = graph::assemble(&facts(vec![repo(trees)]), &git);
    assert!(joined(&flow, "worktree:/wt/merged", "branch:", LiveRelation::Integrated).unwrap().contains("in its history"));
    assert!(joined(&flow, "worktree:/wt/rebased", "branch:", LiveRelation::Integrated).unwrap().contains("rebase or cherry-pick"));
    assert_eq!(joined(&flow, "worktree:/wt/open", "branch:", LiveRelation::Integrated), None);
    assert_eq!(by(&flow, "worktree:/wt/open").facts["integrated"], "not yet");
    let blind = graph::assemble(&facts(vec![repo(vec![tree("open", 'a', Some('e'))])]), &Git { missing: vec!['e'], ..Git::default() });
    assert_eq!(by(&blind, "worktree:").facts["integrated"], "git could not say", "not knowing is not a no");
}

#[test]
fn work_is_delivered_only_where_a_commit_that_holds_it_is() {
    let trees = vec![tree("out", 'a', Some('b')), tree("waits", 'a', Some('c'))];
    let mut all = facts(vec![repo(trees)]);
    all.deliveries = vec![said(DeliveryKind::Deployment, "1", DeliveryState::Succeeded, '1', NOW)];
    let git = Git { holds: vec![('d', 'b'), ('d', 'c'), ('m', 'b'), ('m', '1'), ('1', 'b')], ..Git::default() };
    let flow = graph::assemble(&all, &git);
    for to in ["branch:api:origin/main", "deployment:api:prod"] {
        assert!(joined(&flow, "worktree:/wt/out", to, LiveRelation::Delivered).is_some(), "{to}");
        assert_eq!(joined(&flow, "worktree:/wt/waits", to, LiveRelation::Delivered), None, "{to}: integrated is not delivered");
    }
}

#[test]
fn a_squash_is_known_only_by_what_the_provider_says_it_was_merged_as() {
    let mut all = facts(vec![repo(vec![tree("squashed", 'a', Some('b'))])]);
    all.deliveries = vec![DeliveryObservation { merge_commit: sha('f'), ..said(DeliveryKind::Pull, "7", DeliveryState::Merged, 'b', NOW - 60.0) }];
    let git = Git { holds: vec![('d', 'f')], ..Git::default() };
    let flow = graph::assemble(&all, &git);
    assert!(joined(&flow, "worktree:/wt/squashed", "pull:", LiveRelation::Offered).is_some());
    assert!(joined(&flow, "pull:api:7", "branch:api:origin/develop", LiveRelation::Integrated).unwrap().contains("in its history"));
    assert_eq!(joined(&flow, "worktree:", "branch:", LiveRelation::Integrated), None, "git alone does not say so, and nor does this");
    let said_of = by(&flow, "worktree:/wt/squashed").facts["integrated"].clone();
    assert!(said_of.contains("pull request 7 was merged as fffffffff"), "nor is it called pending: {said_of}");
    assert_eq!(joined(&flow, "worktree:", "branch:api:origin/main", LiveRelation::Delivered), None);
    let shipped = graph::assemble(&all, &Git { holds: vec![('d', 'f'), ('m', 'f')], ..Git::default() });
    assert!(joined(&shipped, "worktree:", "branch:api:origin/main", LiveRelation::Delivered).unwrap().contains("fffffffff"));
    let unfetched = graph::assemble(&all, &Git { missing: vec!['f'], ..Git::default() });
    assert!(joined(&unfetched, "pull:", "branch:", LiveRelation::Integrated).unwrap().contains("not in the branch as last fetched"));
}

#[test]
fn agents_hang_from_whoever_started_them_and_share_their_sessions_tree() {
    let agent = |id: &str, parent: &str, cwd: &str| Agent {
        id: id.into(),
        parent: parent.into(),
        cwd: cwd.into(),
        state: LiveState::Active,
        ..Agent::default()
    };
    let session = Session {
        source: "claude-code".into(),
        id: "0000aaaa-1".into(),
        cwd: "/wt/one/src".into(),
        state: LiveState::Active,
        agents: vec![agent("child", "lead", ""), agent("lead", "", ""), agent("apart", "", "/wt/two"), agent("orphan", "gone", "")],
        ..Session::default()
    };
    let all =
        Facts { sessions: vec![session], ..facts(vec![repo(vec![tree("one", 'a', None), tree("two", 'a', None), tree("one-more", 'a', None)])]) };
    let flow = graph::assemble(&all, &Git::default());
    let agent = |id: &str| format!("agent:claude-code:0000aaaa-1:{id}");
    assert!(joined(&flow, &agent("lead"), &agent("child"), LiveRelation::Started).is_some());
    assert!(joined(&flow, "session:", &agent("lead"), LiveRelation::Started).is_some());
    assert!(joined(&flow, "session:", &agent("orphan"), LiveRelation::Started).unwrap().contains("not listed"));
    assert!(joined(&flow, &agent("apart"), "worktree:/wt/two", LiveRelation::WorksIn).is_some());
    assert_eq!(joined(&flow, &agent("lead"), "worktree:", LiveRelation::WorksIn), None, "no tree of its own is said, not assumed");
    assert_eq!(by(&flow, "worktree:/wt/one").state, LiveState::Active);
    assert_eq!(by(&flow, "worktree:/wt/one-more").state, LiveState::Idle, "a path that only begins the same is another tree");
    assert_eq!(by(&flow, "repository:api").state, LiveState::Active);
}

#[test]
fn a_session_reaches_other_repositories_by_the_runs_it_asked_for() {
    let mut web = repo(vec![tree("web", 'a', None)]);
    web.name = "web".into();
    let session = Session { source: "claude-code".into(), id: "s-1".into(), in_runs: "ab12cd34".into(), cwd: "/wt/one".into(), ..Session::default() };
    let mut there = run("r1", 'a', "passed", json!({"kind": "agent", "name": "claude-code", "session": "ab12cd34", "labels": {}, "ci": {}}));
    there.code.worktree = "/wt/web".into();
    let mut other = there.clone();
    (other.id, other.requester.session) = ("r2".into(), "ffffffff".into());
    let all = Facts { sessions: vec![session], runs: vec![there, other], ..facts(vec![repo(vec![tree("one", 'a', None)]), web]) };
    let flow = graph::assemble(&all, &Git::default());
    assert!(joined(&flow, "session:claude-code:s-1", "worktree:/wt/web", LiveRelation::WorksIn).unwrap().contains("run r1"));
}

fn candidate(name: &str, commit: char, stage: Stage) -> Candidate {
    Candidate { reference: format!("refs/q/{name}"), name: name.into(), commit: sha(commit), at: Some(NOW), stage }
}

#[test]
fn a_candidate_is_as_its_queue_and_its_ci_say() {
    let mut api = repo(vec![tree("one", 'a', Some('b'))]);
    api.candidates = vec![
        candidate("red", 'b', Stage::Offered),
        candidate("green", 'c', Stage::Offered),
        candidate("turn", 'e', Stage::Turn),
        candidate("out", 'f', Stage::Rejected),
        candidate("in", '1', Stage::Offered),
        candidate("quiet", '2', Stage::Offered),
    ];
    let runs = vec![
        ci("r5", 'c', "passed", "lint"),
        ci("r4", 'c', "passed", "test"),
        ci("r3", 'c', "failed", "test"),
        ci("r2", 'b', "passed", "lint"),
        ci("r1", 'b', "failed", "test"),
    ];
    let all = Facts { runs, ..facts(vec![api]) };
    let flow = graph::assemble(&all, &Git { holds: vec![('d', '1')], ..Git::default() });
    let state = |name: &str| by(&flow, &format!("candidate:api:refs/q/{name}")).state;
    assert_eq!(state("red"), LiveState::Failed);
    assert_eq!(state("green"), LiveState::Passed, "the last attempt of a job answers for it");
    assert_eq!((state("turn"), state("out"), state("in")), (LiveState::Active, LiveState::Failed, LiveState::Done));
    assert_eq!(state("quiet"), LiveState::Unknown, "no verification on record is not a failure, nor a pass");
    assert!(joined(&flow, "worktree:/wt/one", "candidate:api:refs/q/red", LiveRelation::Offered).is_some());
    assert_eq!(by(&flow, "candidate:api:refs/q/green").certified, None, "a pipeline that passed is not a certification");
}

#[test]
fn a_workflow_that_failed_is_not_hidden_by_one_still_running() {
    let of = |name: &str, run: RunView| {
        let mut run = run;
        run.requester.ci.insert("workflow".into(), name.into());
        run
    };
    for runs in [["running", "failed"], ["failed", "running"], ["failed", "passed"]] {
        let mut api = repo(vec![]);
        api.candidates = vec![candidate("one", 'b', Stage::Offered)];
        let runs = vec![of("build", ci("r2", 'b', runs[0], "test")), of("lint", ci("r1", 'b', runs[1], "test"))];
        let flow = graph::assemble(&Facts { runs, ..facts(vec![api]) }, &Git::default());
        assert_eq!(by(&flow, "candidate:").state, LiveState::Failed);
    }
}

#[test]
fn a_deployment_that_was_replaced_is_never_the_current_one() {
    let mut all = facts(vec![repo(vec![])]);
    all.deliveries = vec![
        // Its provider dates the replaced one when it was replaced: after the one that took its place.
        said(DeliveryKind::Deployment, "1", DeliveryState::Superseded, 'b', NOW - 90.0),
        said(DeliveryKind::Deployment, "2", DeliveryState::Succeeded, 'c', NOW - 100.0),
        said(DeliveryKind::Served, "p", DeliveryState::Observed, 'c', NOW - 50.0),
    ];
    assert_eq!(by(&graph::assemble(&all, &Git::default()), "served:").state, LiveState::Passed);
    all.deliveries[2] = said(DeliveryKind::Served, "p", DeliveryState::Observed, 'b', NOW - 200.0);
    let flow = graph::assemble(&all, &Git::default());
    let served = by(&flow, "served:");
    assert_eq!(served.state, LiveState::Stale, "an answer from before a deployment does not contradict it");
    assert!(served.why.starts_with("not asked since ccccccccc"), "{}", served.why);
}

#[test]
fn what_is_served_is_compared_with_what_was_deployed() {
    let mut all = facts(vec![repo(vec![])]);
    let git = Git { holds: vec![('m', 'b'), ('m', 'c'), ('c', 'b')], ..Git::default() };
    all.deliveries = vec![
        said(DeliveryKind::Deployment, "1", DeliveryState::Succeeded, 'b', NOW - 500.0),
        said(DeliveryKind::Deployment, "2", DeliveryState::Failed, 'c', NOW - 100.0),
        said(DeliveryKind::Served, "p", DeliveryState::Observed, 'b', NOW - 50.0),
    ];
    let flow = graph::assemble(&all, &git);
    assert_eq!(by(&flow, "deployment:api:prod:2").state, LiveState::Failed);
    assert_eq!(by(&flow, "served:api:prod").state, LiveState::Passed, "a deployment that failed is not what should be served");
    assert!(joined(&flow, "deployment:api:prod:1", "served:api:prod", LiveRelation::Delivered).is_some());
    all.deliveries[1].state = DeliveryState::Succeeded;
    let flow = graph::assemble(&all, &git);
    let served = by(&flow, "served:api:prod");
    assert_eq!(served.state, LiveState::Blocked);
    assert!(served.why.contains("bbbbbbbbb") && served.why.contains("ccccccccc"), "{}", served.why);
    assert_eq!(joined(&flow, "deployment:", "served:", LiveRelation::Delivered), None);
    all.deliveries[2].observed = NOW - 3.0 * 86_400.0;
    assert_eq!(by(&graph::assemble(&all, &git), "served:api:prod").state, LiveState::Stale);
}

#[test]
fn a_rollback_is_a_deployment_older_than_the_one_before_it() {
    let mut all = facts(vec![repo(vec![])]);
    all.deliveries = vec![
        said(DeliveryKind::Deployment, "1", DeliveryState::Superseded, 'c', NOW - 500.0),
        said(DeliveryKind::Deployment, "2", DeliveryState::Succeeded, 'b', NOW - 100.0),
    ];
    let flow = graph::assemble(&all, &Git { holds: vec![('c', 'b'), ('m', 'c'), ('m', 'b')], ..Git::default() });
    assert_eq!(by(&flow, "deployment:api:prod:2").facts["rollback of"], sha('c'));
}

#[test]
fn a_deployment_told_twice_is_one() {
    let mut all = facts(vec![repo(vec![])]);
    let mut job = ci("r1", 'b', "passed", "deploy");
    job.requester.labels.extend([("deploy".to_string(), "true".to_string()), ("url".to_string(), "https://example.com/job/1".to_string())]);
    all.runs = vec![job];
    let count = |all: &Facts| graph::assemble(all, &Git::default()).nodes.iter().filter(|n| n.id.starts_with("deployment:")).count();
    assert_eq!(count(&all), 1);
    let told =
        DeliveryObservation { url: "https://example.com/job/1".into(), ..said(DeliveryKind::Deployment, "1", DeliveryState::Succeeded, 'b', NOW) };
    all.deliveries = vec![told.clone()];
    assert_eq!(count(&all), 1, "the provider's own record, joined by its address");
    all.deliveries = vec![DeliveryObservation { url: "https://example.com/job/2".into(), ..told }];
    assert_eq!(count(&all), 2);
}

#[test]
fn the_order_the_records_come_in_changes_nothing() {
    let mut all = facts(vec![repo(vec![tree("one", 'a', Some('b')), tree("two", 'a', Some('c'))])]);
    all.deliveries = vec![said(DeliveryKind::Pull, "7", DeliveryState::Open, 'b', NOW), said(DeliveryKind::Pull, "8", DeliveryState::Open, 'c', NOW)];
    let git = Git::default();
    let first = graph::assemble(&all, &git);
    all.deliveries.reverse();
    all.repos[0].trees.reverse();
    all.deliveries.push(all.deliveries[0].clone());
    assert!(graph::assemble(&all, &git).says_the_same(&first));
}

#[test]
fn another_repositorys_deliveries_are_not_this_ones() {
    let mut all = facts(vec![repo(vec![])]);
    all.deliveries = vec![DeliveryObservation { repository: "other/api".into(), ..said(DeliveryKind::Pull, "7", DeliveryState::Open, 'b', NOW) }];
    assert!(!graph::assemble(&all, &Git::default()).nodes.iter().any(|n| n.id.starts_with("pull:")));
    all.repos[0].remote = String::new();
    all.deliveries[0].repository = String::new();
    assert!(!graph::assemble(&all, &Git::default()).nodes.iter().any(|n| n.id.starts_with("pull:")), "no remote matches no name");
}

#[test]
fn a_certification_is_of_what_was_certified() {
    let of = |head_proven: bool, earlier_proven: bool, changes: Option<u32>, counting: bool| {
        let one = Tree { head_proven, earlier_proven, changes, counting, ..tree("x", 'a', None) };
        let flow = graph::assemble(&facts(vec![repo(vec![one])]), &Git::default());
        let fact = |id: &str| by(&flow, id).facts.get("uncommitted").cloned();
        (by(&flow, "worktree:/wt/x").certified, fact("worktree:/wt/x"), fact("repository:api"))
    };
    let said = |n: &str| Some(n.to_string());
    assert_eq!(of(true, false, Some(0), false), (Some(LiveCertified::Exact), said("0"), said("0")));
    assert_eq!(of(true, false, Some(2), false).0, Some(LiveCertified::Outdated), "what is uncommitted was not certified");
    assert_eq!(of(true, false, None, false), (Some(LiveCertified::Outdated), None, said("0")), "and what cannot be counted may be there");
    assert_eq!(of(false, true, Some(0), false).0, Some(LiveCertified::Outdated));
    assert_eq!(of(false, false, Some(0), false).0, Some(LiveCertified::None));
    let counting = || said("counting");
    assert_eq!(of(true, false, None, true), (None, counting(), counting()), "not counted yet is neither exact nor outdated, nor clean");
    assert_eq!(of(false, true, None, true).0, None);
    assert_eq!(of(false, false, None, true).0, Some(LiveCertified::None), "that none is on record does not wait");
}

#[test]
fn a_reflog_tells_what_was_made_from_what_was_visited() {
    let (a, b, c) = (sha('a'), sha('b'), sha('c'));
    let who = "T <t@t>";
    let text = format!(
        "{z} {a} {who} 10 +0000\n{a} {b} {who} 20 +0000\tcommit: one: two\n{b} {a} {who} 30 +0000\tcheckout: moving from x to y\n{a} {c} {who} 40 +0000\tmerge dev: Fast-forward\n{c} {b} {who} 50 +0000\trebase (pick): three\n{b} {c} {who} 60 +0000\tpull --rebase origin dev (pick): four\n{c} {b} {who} 70 +0000\tcherry-pick: fast-forward\n{b} {c} {who} 80 +0000\tpull --rebase origin dev (finish): returning to x\nbroken\n",
        z = "0".repeat(40)
    );
    let log = reflog::read(&text);
    assert_eq!((log.start.as_str(), log.last), (a.as_str(), Some(80.0)));
    assert_eq!(
        log.made.iter().map(|m| (m.commit.as_str(), m.subject.as_str())).collect::<Vec<_>>(),
        [(b.as_str(), "one: two"), (b.as_str(), "three"), (c.as_str(), "four")]
    );
}

#[test]
fn a_turn_that_ended_is_not_a_session_that_ended_nor_one_that_vanished() {
    let open = |status: &str| {
        agents::registered(&json!({"sessionId": "0123-4567-89", "pid": 4242, "cwd": "/w", "status": status, "name": "the secret plan"}).to_string())
            .unwrap()
    };
    assert_eq!(open("busy").state(true).0, LiveState::Active);
    assert_eq!(open("idle").state(true).0, LiveState::Idle);
    assert_eq!(open("waiting").state(true).0, LiveState::Blocked);
    assert_eq!(open("").state(true).0, LiveState::Unknown, "a process that runs is not work");
    assert_eq!(open("busy").state(false).0, LiveState::Unknown);
    assert!(!format!("{:?}", open("busy")).contains("secret"), "a conversation's title is not read");
    for bad in [json!({"sessionId": "../../etc", "pid": 5}), json!({"sessionId": "0123-4567", "pid": 1}), json!({"sessionId": "0123-4567"})] {
        assert_eq!(agents::registered(&bad.to_string()), None);
    }
}

#[test]
fn an_agent_is_working_only_while_it_is_seen_writing() {
    let meta = |extra: serde_json::Value| {
        let mut all: BTreeMap<String, serde_json::Value> =
            BTreeMap::from([("agentType".into(), json!("Explore")), ("description".into(), json!("read the payroll"))]);
        all.extend(extra.as_object().unwrap().clone());
        agents::started(&serde_json::to_string(&all).unwrap()).unwrap()
    };
    let open = meta(json!({"parentAgentId": "a1", "worktreePath": "/wt/x"}));
    assert_eq!((open.parent.as_str(), open.worktree.as_str(), open.role.as_str()), ("a1", "/wt/x", "Explore"));
    assert!(!format!("{open:?}").contains("payroll"), "what it was asked is not read");
    assert_eq!(open.state(Some(true), Some(2.0)).0, LiveState::Active);
    assert_eq!(open.state(Some(true), Some(900.0)).0, LiveState::Unknown);
    assert_eq!(open.state(Some(false), Some(2.0)).0, LiveState::Unknown);
    assert_eq!(open.state(None, Some(2.0)).0, LiveState::Done);
    assert_eq!(meta(json!({"finished": true})).state(Some(true), Some(1.0)).0, LiveState::Done);
    assert_eq!(meta(json!({"stoppedByUser": true})).state(Some(true), Some(1.0)).0, LiveState::Cancelled);
}

#[test]
fn a_codex_thread_names_the_one_that_started_it() {
    let line = |source: serde_json::Value| {
        json!({"type": "session_meta", "payload": {"id": "01a2235a-668b", "cwd": "/w", "timestamp": "2026-12-11T20:24:53.689Z", "source": source, "base_instructions": {"text": "private"}}}).to_string()
    };
    let spawned = agents::thread(&line(json!({"subagent": {"thread_spawn": {"parent_thread_id": "01a222cd-6b41", "depth": 1}}}))).unwrap();
    assert_eq!((spawned.parent.as_str(), spawned.origin.as_str()), ("01a222cd-6b41", "subagent"));
    let own = agents::thread(&line(json!("cli"))).unwrap();
    assert_eq!((own.parent.as_str(), own.origin.as_str()), ("", "cli"));
    let event = |kind: &str| json!({"type": "event_msg", "payload": {"type": kind}}).to_string();
    let ended = format!("{}\n{}", event("task_started"), event("task_complete"));
    assert_eq!(agents::turn(agents::turn_event(&ended), 1.0).0, LiveState::Idle);
    assert_eq!(agents::turn(agents::turn_event(&event("task_started")), 1.0).0, LiveState::Active);
    assert_eq!(agents::turn(agents::turn_event(&event("task_started")), 4000.0).0, LiveState::Unknown);
    assert_eq!(agents::turn(agents::turn_event(&event("turn_aborted")), 1.0).0, LiveState::Cancelled);
    assert_eq!(agents::turn(None, 1.0).0, LiveState::Unknown, "a record that grows is not a turn");
    let written = json!({"type": "response_item", "payload": {"type": "message", "text": "\"task_started\" and \"turn_aborted\""}}).to_string();
    assert_eq!(agents::turn_event(&format!("{ended}\n{written}")), Some(agents::Turn::Ended), "what is written in a turn is not an event");
    let job = |state: &str| agents::job(&json!({"sessionId": "0123-4567", "state": state}).to_string()).unwrap().state;
    assert_eq!((job("working"), job("done")), (LiveState::Unknown, LiveState::Done), "a file that says working is not a process at work");
}

#[test]
fn orca_gives_lineage_and_pull_requests_and_never_a_conversation() {
    let text = json!({"result": {"worktrees": [
        {"hostId": "local", "path": "/wt/web", "parentWorktreeId": "r1::/wt/lead", "agents": [{"agentType": "claude", "state": "working", "prompt": "the secret plan", "conversationName": "secret"}],
         "linkedPR": {"number": 9, "state": "merged", "url": "https://example.com/9", "checksStatus": "success", "title": "secret"}},
        {"hostId": "ssh:x", "path": "/remote", "agents": []}]}})
    .to_string();
    let trees = orca::read(&text).unwrap();
    assert_eq!(trees.len(), 1, "another machine's workspaces are not this one's");
    assert_eq!((trees[0].parent.as_str(), trees[0].agents.get("claude working")), ("/wt/lead", Some(&1)));
    assert_eq!(trees[0].pull.as_ref().unwrap().number, "9");
    assert!(!format!("{trees:?}").contains("secret"));
    assert_eq!(orca::read("{\"ok\":false}"), None);
}
