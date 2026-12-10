//! `forjen lab bottlenecks`: where verification time goes, by repository and check, ranked. Five
//! measures, each a fact read from the runs (time run, time waited, time on failures, on failures of
//! code that also passed, on proofs made again); none is a cause. What a fix would cost and what it could
//! break are not measured: they are left to whoever investigates, and said so.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::perf::{Bottleneck, BottleneckKind, BottleneckReport, Confidence, ExperimentFile, Tried};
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
/// content), else its clean commit and the digest of its command. A check run with other arguments (one
/// test, then another) is another proof, not the same one again. Absent for a dirty or unnamed tree, and
/// for a run that recorded no command (as runs another system reported may not): its proofs cannot be
/// told apart, so it is never called flaky or repeated.
fn proof(run: &RunView) -> Option<String> {
    if !run.evidence_key.is_empty() {
        return Some(run.evidence_key.clone());
    }
    (!run.code.dirty && !run.code.commit.is_empty() && !run.command.is_empty()).then(|| format!("{}\0{}", run.code.commit, run.command))
}

/// One measure of one repository and check, before it is judged worth listing.
struct Measure<'a> {
    kind: BottleneckKind,
    seconds: f64,
    runs: Vec<&'a RunView>,
    sentence: String,
}

fn hours(seconds: f64) -> f64 {
    seconds / 3600.0
}

fn total(list: &[&RunView]) -> f64 {
    list.iter().map(|r| r.run_seconds).sum()
}

fn sorted(values: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut list: Vec<f64> = values.collect();
    list.sort_by(f64::total_cmp);
    list
}

fn slow<'a>(ran: &[&'a RunView]) -> Measure<'a> {
    let times = sorted(ran.iter().map(|r| r.run_seconds));
    let seconds: f64 = times.iter().sum();
    let sentence =
        format!("{} run(s) took {:.1} h; median {:.0} s, p95 {:.0} s", ran.len(), hours(seconds), quantile(&times, 0.5), quantile(&times, 0.95));
    Measure { kind: BottleneckKind::Slow, seconds, runs: ran.to_vec(), sentence }
}

fn waiting<'a>(ran: &[&'a RunView]) -> Measure<'a> {
    let waits = sorted(ran.iter().map(|r| r.queue_seconds));
    let seconds: f64 = waits.iter().sum();
    let runs: Vec<&RunView> = ran.iter().copied().filter(|r| r.queue_seconds > 0.0).collect();
    let sentence = format!("{} run(s) waited {:.1} h for room before starting; p95 wait {:.0} s", runs.len(), hours(seconds), quantile(&waits, 0.95));
    Measure { kind: BottleneckKind::Waiting, seconds, runs, sentence }
}

/// Failures of a proof that also passed are told apart from the rest: they are where to look for a
/// check that is not deterministic.
fn failures<'a>(ran: &[&'a RunView]) -> [Measure<'a>; 2] {
    let passed: BTreeSet<String> = ran.iter().filter(|r| r.state == RunState::Passed).filter_map(|r| proof(r)).collect();
    let (flaky, failing): (Vec<&RunView>, Vec<&RunView>) =
        ran.iter().copied().filter(|r| failed(r)).partition(|r| proof(r).is_some_and(|p| passed.contains(&p)));
    let proofs = flaky.iter().filter_map(|r| proof(r)).collect::<BTreeSet<_>>().len();
    let flaky_sentence =
        format!("{} failed run(s), {:.1} h: {proofs} proof(s) (same content, same command) that also passed", flaky.len(), hours(total(&flaky)));
    let failing_sentence = format!(
        "{} failed run(s), {:.1} h, of proofs that did not pass in the window, or that cannot be told apart",
        failing.len(),
        hours(total(&failing))
    );
    [
        Measure { kind: BottleneckKind::Flaky, seconds: total(&flaky), runs: flaky, sentence: flaky_sentence },
        Measure { kind: BottleneckKind::Failing, seconds: total(&failing), runs: failing, sentence: failing_sentence },
    ]
}

/// Passes after the first of one proof: made again instead of reused.
fn repeated<'a>(ran: &[&'a RunView]) -> Measure<'a> {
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
    let sentence = format!(
        "{} passing run(s), {:.1} h, proved again what an earlier pass had proven (same content, same command)",
        again.len(),
        hours(total(&again))
    );
    Measure { kind: BottleneckKind::Repeated, seconds: total(&again), runs: again, sentence }
}

fn measures<'a>(runs: &[&'a RunView]) -> Vec<Measure<'a>> {
    let ran: Vec<&RunView> = runs.iter().copied().filter(|r| r.started.is_some() && (r.state == RunState::Passed || failed(r))).collect();
    let [flaky, failing] = failures(&ran);
    vec![slow(&ran), waiting(&ran), flaky, failing, repeated(&ran)]
}

/// Whether an experiment answers a bottleneck: it names it, or its baseline selects the same
/// repository and check (or label).
fn answers(e: &ExperimentFile, b: &Bottleneck) -> bool {
    if let Some(record) = &e.record
        && !record.opportunity.is_empty()
    {
        return record.opportunity == b.id;
    }
    let s = &e.baseline;
    s.repo == b.repo && (s.check == b.check || s.label == b.check)
}

/// One measure as a bottleneck, when it is worth listing: enough hours, enough runs.
fn listed(repo: &str, check: &str, m: Measure, experiments: &[(String, ExperimentFile)]) -> Option<Bottleneck> {
    let hours = hours(m.seconds);
    if hours < MIN_HOURS || m.runs.len() < MIN_RUNS {
        return None;
    }
    let mut evidence = m.runs.clone();
    evidence.sort_by(|a, b| b.run_seconds.total_cmp(&a.run_seconds).then_with(|| a.id.cmp(&b.id)));
    let confidence = confidence(m.runs.len());
    let mut b = Bottleneck {
        id: format!("{}:{repo}:{check}", m.kind.name()),
        kind: m.kind,
        repo: repo.into(),
        check: check.into(),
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
    Some(b)
}

/// What the runs cannot say: whose some runs are, which proof others were, and what a fix would cost.
fn unknowns(all: &[RunView]) -> Vec<String> {
    let mut out = Vec::new();
    let unproven = all.iter().filter(|r| !r.code.repo.is_empty() && r.evidence_key.is_empty() && r.command.is_empty()).count();
    if unproven > 0 {
        out.push(format!(
            "{unproven} run(s) recorded neither an evidence key nor a command: which proof each was cannot be told, so none of them is counted as flaky or repeated"
        ));
    }
    let nameless = all.iter().filter(|r| r.code.repo.is_empty()).count();
    if nameless > 0 {
        out.push(format!("{nameless} run(s) name no repository: whose fix they would be cannot be told, and they are left out"));
    }
    out.push("what a fix would cost and what it could break are not measured: estimate them, and say they are estimates".into());
    out
}

/// The ranking over the runs read, with the experiments of a directory (file, experiment) marked
/// against what they answer.
pub fn bottlenecks(all: &[RunView], experiments: &[(String, ExperimentFile)], forjen: &str) -> BottleneckReport {
    let mut groups: BTreeMap<(&str, &str), Vec<&RunView>> = BTreeMap::new();
    for run in all.iter().filter(|r| !r.code.repo.is_empty()) {
        groups.entry((run.code.repo.as_str(), check(run))).or_default().push(run);
    }
    let mut list: Vec<Bottleneck> =
        groups.iter().flat_map(|((repo, name), runs)| measures(runs).into_iter().filter_map(|m| listed(repo, name, m, experiments))).collect();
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
        unknowns: unknowns(all),
    }
}
