//! Insights read from the engine's history of runs (`forjen runs export`): waits in the queue, kills the
//! kernel confirmed, identical passes that ran again, and failures that are not the code's.

use std::collections::BTreeMap;

use forjen_contract::lab::{Basis, Insight};
use forjen_contract::run::{FailureClass, RunState, RunView};

use super::{evidence, next};

/// What a run is about, for grouping: its check, its label, or the first words of its command.
fn subject(run: &RunView) -> String {
    if !run.check.is_empty() {
        return run.check.clone();
    }
    if !run.label.is_empty() {
        return run.label.clone();
    }
    crate::shape::shapes(&run.command).into_iter().next().map(|(shape, _)| shape).unwrap_or_else(|| "(command)".into())
}

fn insight(kind: &str, subject: &str, summary: String, measure: f64, unit: &str, ids: Vec<String>) -> Insight {
    Insight {
        kind: kind.into(),
        basis: Basis::Measured,
        subject: subject.into(),
        summary,
        measure,
        unit: unit.into(),
        evidence: ids,
        next: next(kind),
    }
}

fn waits_and_kills(runs: &[RunView]) -> Vec<Insight> {
    let mut waits: BTreeMap<String, (f64, u32, Vec<&str>)> = BTreeMap::new();
    let mut kills: BTreeMap<String, (u32, Vec<&str>)> = BTreeMap::new();
    for run in runs {
        let key = subject(run);
        if run.queue_seconds > 0.0 {
            let entry = waits.entry(key.clone()).or_default();
            entry.0 += run.queue_seconds;
            entry.1 += 1;
            entry.2.push(&run.id);
        }
        if run.class == Some(FailureClass::OomConfirmed) {
            let entry = kills.entry(key).or_default();
            entry.0 += 1;
            entry.1.push(&run.id);
        }
    }
    let mut out: Vec<Insight> = waits
        .into_iter()
        .filter(|(_, (seconds, ..))| *seconds >= 120.0)
        .map(|(key, (seconds, count, ids))| {
            let summary = format!("{count} run(s) of `{key}` waited {seconds:.0} s in the queue before starting");
            insight("queue-wait", &key, summary, seconds, "seconds", evidence(ids.into_iter()))
        })
        .collect();
    out.extend(kills.into_iter().map(|(key, (count, ids))| {
        let summary = format!("the kernel killed {count} run(s) of `{key}` for memory");
        insight("oom", &key, summary, f64::from(count) * 60.0, "occurrences×60s", evidence(ids.into_iter()))
    }));
    out
}

/// Passes of exactly the same thing that ran again instead of being reused: the same evidence key, or
/// the same command on the same clean commit.
fn repeated_passes(runs: &[RunView]) -> Vec<Insight> {
    let mut groups: BTreeMap<(String, String), Vec<&RunView>> = BTreeMap::new();
    for run in runs.iter().filter(|r| r.state == RunState::Passed) {
        let identity = if !run.evidence_key.is_empty() {
            format!("key:{}", run.evidence_key)
        } else if !run.code.commit.is_empty() && !run.code.dirty {
            format!("commit:{}:{}", run.code.commit, run.command)
        } else {
            continue;
        };
        groups.entry((subject(run), identity)).or_default().push(run);
    }
    let mut by_subject: BTreeMap<String, (u32, f64, Vec<&str>)> = BTreeMap::new();
    for ((key, _), mut group) in groups.into_iter().filter(|(_, g)| g.len() > 1) {
        group.sort_by(|a, b| a.requested.total_cmp(&b.requested));
        let entry = by_subject.entry(key).or_default();
        for again in &group[1..] {
            entry.0 += 1;
            entry.1 += again.run_seconds;
            entry.2.push(&again.id);
        }
    }
    by_subject
        .into_iter()
        .map(|(key, (count, seconds, ids))| {
            let summary = format!("`{key}` passed {count} more time(s) on code it had already passed on ({seconds:.0} s)");
            insight("evidence-reuse", &key, summary, seconds.max(f64::from(count)), "seconds", evidence(ids.into_iter()))
        })
        .collect()
}

/// Failures the engine classified as the machine's or the tooling's, not the code's.
fn not_the_code(runs: &[RunView]) -> Vec<Insight> {
    let mut by_class: BTreeMap<&str, (u32, Vec<&str>)> = BTreeMap::new();
    for run in runs {
        if let Some(class @ (FailureClass::Infrastructure | FailureClass::KilledUnknown | FailureClass::Timeout | FailureClass::Stalled)) = run.class
        {
            let entry = by_class.entry(class.as_str()).or_default();
            entry.0 += 1;
            entry.1.push(&run.id);
        }
    }
    by_class
        .into_iter()
        .filter(|(_, (count, _))| *count >= 2)
        .map(|(class, (count, ids))| {
            let summary = format!("{count} run(s) ended as `{class}`");
            insight("failure-class", class, summary, f64::from(count) * 30.0, "occurrences×30s", evidence(ids.into_iter()))
        })
        .collect()
}

pub fn insights(runs: &[RunView]) -> Vec<Insight> {
    let mut out = waits_and_kills(runs);
    out.extend(repeated_passes(runs));
    out.extend(not_the_code(runs));
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn run(id: &str, check: &str, state: RunState) -> RunView {
        let mut view: RunView = serde_json::from_value(serde_json::json!({
            "id": id, "origin": "m", "kind": "supervised", "state": state.as_str(), "reason": "", "cleanup": "none", "label": "",
            "check": check, "profile": "", "attempt": 1, "requested": 1.0, "queue_seconds": 0.0, "run_seconds": 10.0, "priority": 0,
            "exclusive": "", "cancel_requested": false, "cwd": "/r", "code": {"repo": "r", "worktree": "/r", "commit": "c1", "branch": "b", "dirty": false},
            "requester": {"kind": "agent", "name": "x"}, "command": "cargo test", "evidence_key": "", "usage": {}, "log": "", "log_bytes": 0, "forjen": "0.3.0"
        }))
        .expect("a run view");
        view.check = check.into();
        view
    }

    pub fn sample() -> Vec<RunView> {
        let mut waited = run("r1", "test", RunState::Passed);
        waited.queue_seconds = 300.0;
        let mut killed = run("r3", "test", RunState::Failed);
        killed.class = Some(FailureClass::OomConfirmed);
        vec![waited, run("r2", "test", RunState::Passed), killed]
    }

    #[test]
    fn reads_waits_kills_and_passes_that_ran_again() {
        let found = insights(&sample());
        let kinds: Vec<(&str, f64)> = found.iter().map(|i| (i.kind.as_str(), i.measure)).collect();
        assert_eq!(kinds, [("queue-wait", 300.0), ("oom", 60.0), ("evidence-reuse", 10.0)]);
        assert_eq!(found[2].evidence, ["r2"], "the second pass is the one that could have been reused");
    }

    #[test]
    fn a_pass_on_uncommitted_work_without_a_key_is_not_comparable() {
        let mut a = run("a", "test", RunState::Passed);
        let mut b = run("b", "test", RunState::Passed);
        a.code.dirty = true;
        b.code.dirty = true;
        assert!(repeated_passes(&[a, b]).is_empty());
    }
}
