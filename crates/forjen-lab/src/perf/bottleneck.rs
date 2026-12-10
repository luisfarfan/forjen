//! `forjen lab bottlenecks`: where verification time goes, by repository and check, ranked. Five
//! measures, each a fact read from the runs (time run, time waited, time on failures, on failures of
//! code that also passed, on proofs made again); none is a cause. What a fix would cost and what it could
//! break are not measured: they are left to whoever investigates, and said so.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::perf::{Bottleneck, BottleneckKind, BottleneckReport, Confidence, Experiment, Tried};
use forjen_contract::run::{RunState, RunView};

use super::failed;
use crate::stats::quantile;

/// Below this a measure is not listed: it would be noise beside the rest.
const MIN_HOURS: f64 = 0.1;
const MIN_RUNS: usize = 3;
/// The list is the head of the ranking.
const LIMIT: usize = 30;
const EVIDENCE: usize = 10;

fn confidence(runs: usize) -> Confidence {
    match runs {
        0..10 => Confidence::Low,
        10..30 => Confidence::Medium,
        _ => Confidence::High,
    }
}

fn weight(c: Confidence) -> f64 {
    match c {
        Confidence::Low => 0.3,
        Confidence::Medium => 0.6,
        Confidence::High => 1.0,
    }
}

/// The check of a run, else its label: what `lab perf` groups by.
fn check(run: &RunView) -> &str {
    if run.check.is_empty() { &run.label } else { &run.check }
}

/// What one proof is of: the run's evidence key when the engine gave one (the check and the exact
/// content), else its clean commit and its command. A check run with other arguments (one test, then
/// another) is another proof, not the same one again. Absent for a dirty or unnamed tree.
fn proof(run: &RunView) -> Option<String> {
    if !run.evidence_key.is_empty() {
        return Some(run.evidence_key.clone());
    }
    (!run.code.dirty && !run.code.commit.is_empty()).then(|| format!("{}\0{}", run.code.commit, run.command))
}

/// One measure of one repository and check, before it is judged worth listing.
struct Measure<'a> {
    kind: BottleneckKind,
    seconds: f64,
    runs: Vec<&'a RunView>,
    sentence: String,
}

fn measures<'a>(runs: &[&'a RunView]) -> Vec<Measure<'a>> {
    let ran: Vec<&RunView> = runs.iter().copied().filter(|r| r.started.is_some() && (r.state == RunState::Passed || failed(r))).collect();
    let mut out = Vec::new();
    let hours = |s: f64| s / 3600.0;

    let mut times: Vec<f64> = ran.iter().map(|r| r.run_seconds).collect();
    times.sort_by(f64::total_cmp);
    let total: f64 = times.iter().sum();
    out.push(Measure {
        kind: BottleneckKind::Slow,
        seconds: total,
        runs: ran.clone(),
        sentence: format!(
            "{} run(s) took {:.1} h; median {:.0} s, p95 {:.0} s",
            ran.len(),
            hours(total),
            quantile(&times, 0.5),
            quantile(&times, 0.95)
        ),
    });

    let mut waits: Vec<f64> = ran.iter().map(|r| r.queue_seconds).collect();
    waits.sort_by(f64::total_cmp);
    let waited: f64 = waits.iter().sum();
    let waiting: Vec<&RunView> = ran.iter().copied().filter(|r| r.queue_seconds > 0.0).collect();
    out.push(Measure {
        kind: BottleneckKind::Waiting,
        seconds: waited,
        sentence: format!("{} run(s) waited {:.1} h for room before starting; p95 wait {:.0} s", waiting.len(), hours(waited), quantile(&waits, 0.95)),
        runs: waiting,
    });

    // A failure on a clean commit that also passed this check is told apart from one on code that never
    // passed it: the first is where to look for a check that is not deterministic.
    let passed: BTreeSet<String> = ran.iter().filter(|r| r.state == RunState::Passed).filter_map(|r| proof(r)).collect();
    let (mut flaky, mut failing) = (Vec::new(), Vec::new());
    for run in ran.iter().copied().filter(|r| failed(r)) {
        if proof(run).is_some_and(|p| passed.contains(&p)) { flaky.push(run) } else { failing.push(run) }
    }
    let sum = |list: &[&RunView]| list.iter().map(|r| r.run_seconds).sum::<f64>();
    let proofs = flaky.iter().filter_map(|r| proof(r)).collect::<BTreeSet<_>>().len();
    out.push(Measure {
        kind: BottleneckKind::Flaky,
        seconds: sum(&flaky),
        sentence: format!(
            "{} failed run(s), {:.1} h: {proofs} proof(s) (same content, same command) that also passed",
            flaky.len(),
            hours(sum(&flaky))
        ),
        runs: flaky,
    });
    out.push(Measure {
        kind: BottleneckKind::Failing,
        seconds: sum(&failing),
        sentence: format!("{} failed run(s), {:.1} h, on code that did not pass this check in the window", failing.len(), hours(sum(&failing))),
        runs: failing,
    });

    // Passes after the first of one proof: made again instead of reused.
    let mut by_proof: BTreeMap<String, Vec<&RunView>> = BTreeMap::new();
    for run in ran.iter().copied().filter(|r| r.state == RunState::Passed) {
        if let Some(key) = proof(run) {
            by_proof.entry(key).or_default().push(run);
        }
    }
    let mut again = Vec::new();
    for list in by_proof.values_mut() {
        list.sort_by(|a, b| a.requested.total_cmp(&b.requested).then_with(|| a.id.cmp(&b.id)));
        again.extend(list.iter().skip(1).copied());
    }
    out.push(Measure {
        kind: BottleneckKind::Repeated,
        seconds: sum(&again),
        sentence: format!("{} passing run(s), {:.1} h, proved again what an earlier pass had proven (same content, same command)", again.len(), hours(sum(&again))),
        runs: again,
    });
    out
}

/// Whether an experiment answers a bottleneck: it names it, or its baseline selects the same
/// repository and check (or label).
fn answers(e: &Experiment, b: &Bottleneck) -> bool {
    if let Some(record) = &e.record
        && !record.opportunity.is_empty()
    {
        return record.opportunity == b.id;
    }
    let s = &e.baseline;
    s.repo == b.repo && (s.check == b.check || s.label == b.check)
}

/// The ranking over the runs read, with the experiments of a directory (file, experiment) marked
/// against what they answer.
pub fn bottlenecks(all: &[RunView], experiments: &[(String, Experiment)], forjen: &str) -> BottleneckReport {
    let mut groups: BTreeMap<(&str, &str), Vec<&RunView>> = BTreeMap::new();
    let mut unknowns = Vec::new();
    let mut nameless = 0usize;
    for run in all {
        if run.code.repo.is_empty() {
            nameless += 1;
            continue;
        }
        groups.entry((run.code.repo.as_str(), check(run))).or_default().push(run);
    }
    if nameless > 0 {
        unknowns.push(format!("{nameless} run(s) name no repository: whose fix they would be cannot be told, and they are left out"));
    }
    unknowns.push("what a fix would cost and what it could break are not measured: estimate them, and say they are estimates".into());
    let mut list = Vec::new();
    for ((repo, name), runs) in &groups {
        for m in measures(runs) {
            let hours = m.seconds / 3600.0;
            if hours < MIN_HOURS || m.runs.len() < MIN_RUNS {
                continue;
            }
            let mut evidence: Vec<&RunView> = m.runs.clone();
            evidence.sort_by(|a, b| b.run_seconds.total_cmp(&a.run_seconds).then_with(|| a.id.cmp(&b.id)));
            let confidence = confidence(m.runs.len());
            let mut b = Bottleneck {
                id: format!("{}:{repo}:{name}", m.kind.name()),
                kind: m.kind,
                repo: (*repo).into(),
                check: (*name).into(),
                hours: (hours * 100.0).round() / 100.0,
                runs: m.runs.len() as u32,
                confidence,
                score: (hours * weight(confidence) * 100.0).round() / 100.0,
                measure: m.sentence,
                evidence: evidence.iter().take(EVIDENCE).map(|r| r.id.clone()).collect(),
                tried: Vec::new(),
            };
            b.tried = experiments
                .iter()
                .filter(|(_, e)| answers(e, &b))
                .map(|(file, e)| Tried { file: file.clone(), name: e.name.clone(), status: e.record.as_ref().map(|r| r.status).unwrap_or_default() })
                .collect();
            list.push(b);
        }
    }
    list.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    list.truncate(LIMIT);
    let (from, to) = all.iter().map(|r| r.requested).fold((f64::MAX, 0.0_f64), |(lo, hi), t| (lo.min(t), hi.max(t)));
    BottleneckReport {
        schema: forjen_contract::SCHEMA,
        forjen: forjen.into(),
        from: if from == f64::MAX { 0.0 } else { from },
        to,
        runs: all.len() as u32,
        bottlenecks: list,
        unknowns,
    }
}
