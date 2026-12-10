//! Each change, traced through the identifiers its records share: plan → task → agent → working tree →
//! commit → integration → CI → release → production. A link no identifier joins is `unknown`, with why.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::flow::{Change, ChangeTrace, Concurrency, Gate, Link, RepoConcurrency, TaskTrace};

use super::{Input, round};
use crate::collect::rein::SHIP;

pub struct Traces {
    pub traces: Vec<ChangeTrace>,
    /// Each change's repositories and the moments it began and ended, for concurrency.
    pub spans: Vec<(Vec<String>, f64, f64)>,
}

fn known(step: &str, detail: String) -> Link {
    Link { step: step.into(), state: "known".into(), detail }
}

fn unknown(step: &str, why: &str) -> Link {
    Link { step: step.into(), state: "unknown".into(), detail: why.into() }
}

fn ran_seconds(gate: &Gate, only: Option<&str>) -> f64 {
    gate.slots.iter().filter(|s| s.ran() && only.is_none_or(|o| s.slot == o)).map(|s| s.seconds).sum()
}

/// The runs of one change are told apart by their run id, which REIN's gate log does not record: the
/// gates of a change shipped more than once belong to all of its runs together.
pub fn changes(input: &Input<'_>, gates: &[&Gate]) -> Traces {
    let mut by_name: BTreeMap<(String, String), Vec<&Change>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for change in input.changes.iter().filter(|c| seen.insert(c.id.as_str())) {
        by_name.entry((change.root.clone(), change.change.clone())).or_default().push(change);
    }
    let mut traces = Vec::new();
    let mut spans = Vec::new();
    for ((root, name), runs) in by_name {
        let repos: BTreeSet<String> = runs.iter().flat_map(|c| c.repos.iter().map(|r| r.repo.clone())).collect();
        let mine: Vec<&&Gate> = gates.iter().filter(|g| g.source == SHIP && g.change == name && repos.contains(&g.repo)).collect();
        let started = runs.iter().map(|c| c.started).filter(|t| *t > 0.0).fold(f64::INFINITY, f64::min);
        let ended = mine.iter().map(|g| g.at).fold(started, f64::max);
        if !(started.is_finite() && started >= input.since && started <= input.until) && mine.is_empty() {
            continue;
        }
        let last = runs.iter().max_by(|a, b| a.started.total_cmp(&b.started)).expect("a change has a run");
        let tasks: Vec<TaskTrace> = last
            .tasks
            .iter()
            .map(|t| {
                let own: Vec<&&&Gate> = mine.iter().filter(|g| g.kind == "task" && g.task == t.id && g.repo == t.repo).collect();
                TaskTrace {
                    id: t.id.clone(),
                    repo: t.repo.clone(),
                    agent: t.agent.clone(),
                    model: t.model.clone(),
                    status: t.status.clone(),
                    attempts: t.attempts,
                    gates: own.len() as u32,
                    red_gates: own.iter().filter(|g| super::red(g)).count() as u32,
                    gate_seconds: round(own.iter().map(|g| ran_seconds(g, None)).sum()),
                }
            })
            .collect();
        let trees: BTreeSet<&str> = runs.iter().flat_map(|c| c.repos.iter().map(|r| r.worktree.as_str())).filter(|w| !w.is_empty()).collect();
        let sessions: Vec<_> = input.sessions.iter().filter(|s| trees.contains(s.worktree.as_str())).collect();
        let heads: BTreeSet<&str> = runs.iter().flat_map(|c| c.tasks.iter().map(|t| t.launch_head.as_str())).filter(|h| !h.is_empty()).collect();
        let integrated: BTreeSet<&str> = runs.iter().flat_map(|c| c.repos.iter().map(|r| r.integrated.as_str())).filter(|h| !h.is_empty()).collect();
        let ci: Vec<_> = input.runs.iter().filter(|r| r.requester.kind == "ci" && integrated.contains(r.code.commit.as_str())).collect();
        let links = links(
            input,
            last,
            &Joined { repos: &repos, trees: &trees, heads: &heads, integrated: &integrated, ci: ci.len(), sessions: sessions.len() },
        );
        spans.push((repos.iter().cloned().collect(), if started.is_finite() { started } else { ended }, ended));
        traces.push(ChangeTrace {
            change: name,
            run: runs.iter().map(|c| c.run.as_str()).filter(|r| !r.is_empty()).collect::<Vec<_>>().join(","),
            root,
            phase: last.phase.clone(),
            audit: last.audit.clone(),
            repos: repos.into_iter().collect(),
            tasks,
            gates: mine.len() as u32,
            gate_seconds: round(mine.iter().map(|g| ran_seconds(g, None)).sum()),
            test_seconds: round(mine.iter().map(|g| ran_seconds(g, Some("test"))).sum()),
            span_seconds: if started.is_finite() { round(ended - started) } else { 0.0 },
            sessions: sessions.len() as u32,
            session_seconds: round(sessions.iter().map(|s| s.seconds()).sum()),
            tokens: sessions.iter().map(|s| s.tokens().total()).sum(),
            runs: ci.len() as u32,
            links,
        });
    }
    Traces { traces, spans }
}

/// What a change's records were joined to, by identifier.
struct Joined<'a> {
    repos: &'a BTreeSet<String>,
    /// The digests of its working trees, the commits its tasks started from and the commits it was
    /// integrated as.
    trees: &'a BTreeSet<&'a str>,
    heads: &'a BTreeSet<&'a str>,
    integrated: &'a BTreeSet<&'a str>,
    /// CI runs of an integrated commit, and agent sessions in its trees.
    ci: usize,
    sessions: usize,
}

fn links(input: &Input<'_>, change: &Change, joined: &Joined<'_>) -> Vec<Link> {
    let Joined { repos, trees, heads, integrated, ci, sessions } = *joined;
    let agents: BTreeSet<&str> = change.tasks.iter().map(|t| t.agent.as_str()).filter(|a| !a.is_empty()).collect();
    vec![
        match input.organization {
            Some(org) => known("organization", org.into()),
            None => unknown("organization", "no organization is active"),
        },
        known("repository", repos.iter().cloned().collect::<Vec<_>>().join(", ")),
        known("plan", if change.run.is_empty() { change.change.clone() } else { format!("{} (run {})", change.change, change.run) }),
        known("task", format!("{} task(s)", change.tasks.len())),
        if agents.is_empty() {
            unknown("agent", "the plan's state names no agent")
        } else {
            known("agent", agents.into_iter().collect::<Vec<_>>().join(", "))
        },
        match (trees.is_empty(), sessions) {
            (true, _) => unknown("worktree", "the plan's state names no working tree"),
            (false, 0) => known("worktree", format!("{} tree(s); no agent session of the lab worked in them", trees.len())),
            (false, n) => known("worktree", format!("{} tree(s), {n} session(s) joined by the tree's digest", trees.len())),
        },
        if heads.is_empty() {
            unknown("commit", "no task records the commit it started from")
        } else {
            known("commit", format!("{} starting commit(s); the commit each task produced is not recorded", heads.len()))
        },
        if integrated.is_empty() {
            unknown("integration", "the planner does not record the commit the change was integrated as")
        } else {
            known("integration", integrated.iter().copied().collect::<Vec<_>>().join(", "))
        },
        match (integrated.is_empty(), ci) {
            (true, _) => unknown("ci", "without the integrated commit no CI run can be joined"),
            (false, 0) => unknown("ci", "no CI run reported for the integrated commit (`forjen runs observe`)"),
            (false, n) => known("ci", format!("{n} run(s) for the integrated commit")),
        },
        unknown("release", "no record joins a release to this change's commits"),
        unknown("production", "no record joins a deployment to this change's commits"),
    ]
}

/// The most changes under way at once, overall and in each repository (a change spans from its first
/// task's start to its last gate).
pub fn concurrency(spans: &[(Vec<String>, f64, f64)]) -> Concurrency {
    let most = |filter: &dyn Fn(&[String]) -> bool| {
        let mut edges: Vec<(f64, i32)> = spans.iter().filter(|(r, _, _)| filter(r)).flat_map(|(_, a, b)| [(*a, 1), (*b, -1)]).collect();
        // An end before a start at the same moment: touching spans are not concurrent.
        edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let (mut now, mut top) = (0i32, 0i32);
        for (_, step) in edges {
            now += step;
            top = top.max(now);
        }
        top.max(0) as u32
    };
    let repos: BTreeSet<&String> = spans.iter().flat_map(|(r, _, _)| r.iter()).collect();
    Concurrency {
        max_changes: most(&|_| true),
        by_repo: repos.into_iter().map(|repo| RepoConcurrency { repo: repo.clone(), max_changes: most(&|r| r.contains(repo)) }).collect(),
    }
}
