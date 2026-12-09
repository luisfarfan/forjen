//! What ties runs and sessions together, and what keeps two sets of runs from being compared as they are.
//! A repository and a branch are what a session, a run on this machine and a CI job report alike; the
//! branch is kept as a digest, as sessions keep it.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::lab::{CommandKind, Session, Step};
use forjen_contract::perf::Correlation;
use forjen_contract::run::{RunKind, RunState, RunView};

use super::{Ledger, failed, machine, namespace, session_namespaces};
use crate::collect::digest;

/// Repositories and branches a report lists, the most touched first.
const CORRELATED: usize = 20;

/// REIN's namespace, of runs and of skills.
const REIN: &str = "rein";

type Found = BTreeMap<(String, String), (Correlation, BTreeSet<String>)>;

fn at<'a>(found: &'a mut Found, repo: &str, branch: &str) -> &'a mut (Correlation, BTreeSet<String>) {
    found
        .entry((repo.to_string(), branch.to_string()))
        .or_insert_with(|| (Correlation { repo: repo.to_string(), branch: branch.to_string(), ..Correlation::default() }, BTreeSet::new()))
}

/// The repositories and branches that runs and sessions touched, each with what touched it.
pub fn correlate(runs: &[RunView], sessions: &[Session], ledger: &Ledger) -> Vec<Correlation> {
    let mut found = Found::new();
    for run in runs.iter().filter(|r| !r.code.repo.is_empty()) {
        let branch = if run.code.branch.is_empty() { String::new() } else { digest(&run.code.branch) };
        let (c, worktrees) = at(&mut found, &run.code.repo, &branch);
        if run.kind == RunKind::Observed {
            c.ci_runs += 1;
            c.ci_failed += u32::from(failed(run));
        } else {
            c.runs += 1;
            c.failed += u32::from(failed(run));
        }
        c.rein_runs += u32::from(namespace(run) == REIN);
        c.reused += u32::from(run.state == RunState::Reused);
        c.reused_seconds_saved += ledger.saved(run);
        if !run.code.worktree.is_empty() {
            worktrees.insert(digest(&run.code.worktree));
        }
    }
    for session in sessions.iter().filter(|s| !s.repo.is_empty()) {
        let (c, worktrees) = at(&mut found, &session.repo, &session.branch);
        c.sessions += 1;
        c.session_seconds += session.seconds();
        c.rein_sessions += u32::from(session_namespaces(session).contains(REIN));
        for step in &session.steps {
            if let Step::Command { kind: CommandKind::Rebase, seconds, .. } = step {
                c.rebases += 1;
                c.rebase_seconds += seconds.unwrap_or(0.0);
            }
        }
        if !session.worktree.is_empty() {
            worktrees.insert(session.worktree.clone());
        }
    }
    let mut out: Vec<Correlation> = found
        .into_values()
        .map(|(mut c, worktrees)| {
            c.worktrees = worktrees.len() as u32;
            c
        })
        .collect();
    let touched = |c: &Correlation| c.sessions + c.runs + c.ci_runs;
    out.sort_by(|a, b| touched(b).cmp(&touched(a)).then_with(|| (&a.repo, &a.branch).cmp(&(&b.repo, &b.branch))));
    out.truncate(CORRELATED);
    out
}

fn named(values: &BTreeSet<String>) -> String {
    let shown: Vec<&str> = values.iter().take(4).map(|v| if v.is_empty() { "(none)" } else { v.as_str() }).collect();
    let more = values.len().saturating_sub(4);
    if more > 0 { format!("{} and {more} more", shown.join(", ")) } else { shown.join(", ") }
}

/// What differs between the runs of two sides besides what the experiment changed: each could explain a
/// difference as well as the change does. Machines are counted, never named.
pub fn confounders(baseline: &[&RunView], candidate: &[&RunView]) -> Vec<String> {
    let mut out = Vec::new();
    if baseline.is_empty() || candidate.is_empty() {
        return out;
    }
    let set = |side: &[&RunView], f: &dyn Fn(&RunView) -> String| -> BTreeSet<String> { side.iter().map(|r| f(r)).collect() };
    let machines = (set(baseline, &|r| machine(&r.origin)), set(candidate, &|r| machine(&r.origin)));
    if machines.0 != machines.1 {
        let shared = machines.0.intersection(&machines.1).count();
        out.push(format!(
            "machines: the baseline ran on {} machine(s), the candidate on {}, {shared} of them shared",
            machines.0.len(),
            machines.1.len()
        ));
    }
    let named_differ = |what: &str, f: &dyn Fn(&RunView) -> String, out: &mut Vec<String>| {
        let (b, c) = (set(baseline, f), set(candidate, f));
        if b != c {
            out.push(format!("{what}: the baseline {}; the candidate {}", named(&b), named(&c)));
        }
    };
    named_differ("FORJEN versions", &|r| r.forjen.clone(), &mut out);
    named_differ("repositories", &|r| r.code.repo.clone(), &mut out);
    named_differ("requesters", &|r| r.requester.kind.clone(), &mut out);
    let span = |side: &[&RunView]| side.iter().map(|r| r.requested).fold((f64::MAX, f64::MIN), |(lo, hi), t| (lo.min(t), hi.max(t)));
    let (b, c) = (span(baseline), span(candidate));
    if b.1 < c.0 || c.1 < b.0 {
        out.push("time: the sides ran at different times, one after the other; whatever else changed in between is not ruled out".into());
    }
    out
}
