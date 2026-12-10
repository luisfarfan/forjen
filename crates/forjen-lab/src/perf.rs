//! The performance lab: the runs the engine recorded (on this machine and those imported from others,
//! CI's included) and the sessions the lab read, grouped by machine, repository, worktree, requester,
//! namespace and check; the critical path of runs that had children; and experiments written down
//! before they are read. It observes and compares: nothing here changes a limit or a pipeline, and an
//! experiment with too few runs says so instead of a result.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::lab::{CommandKind, Session, Step};
use forjen_contract::perf::{
    AfterResult, CriticalPath, Experiment, ExperimentResult, ExperimentVerdict, Group, PathStep, PerfReport, Selector, SessionGroup,
};
use forjen_contract::run::{Cleanup, FailureClass, ResourceView, RunState, RunView};

use crate::collect::digest;
use crate::stats::{fisher, quantile, rank_sum};

mod bottleneck;
mod correlate;
pub use bottleneck::bottlenecks;
pub use correlate::{confounders, correlate};

/// The runs read, by id, and the resources each registered: what a group of runs is measured against.
pub struct Ledger<'a> {
    by_id: BTreeMap<&'a str, &'a RunView>,
    resources: BTreeMap<&'a str, Vec<&'a ResourceView>>,
}

impl<'a> Ledger<'a> {
    pub fn new(runs: &'a [RunView], resources: &'a [ResourceView]) -> Ledger<'a> {
        let mut by_run: BTreeMap<&str, Vec<&ResourceView>> = BTreeMap::new();
        for resource in resources {
            by_run.entry(resource.run.as_str()).or_default().push(resource);
        }
        Ledger { by_id: runs.iter().map(|r| (r.id.as_str(), r)).collect(), resources: by_run }
    }

    /// What a reused run did not spend: the time of the run whose proof it reused, when that one was read.
    pub fn saved(&self, run: &RunView) -> f64 {
        if run.state != RunState::Reused {
            return 0.0;
        }
        run.reused_from.as_deref().and_then(|id| self.by_id.get(id)).map_or(0.0, |from| from.run_seconds)
    }

    fn resources_of(&self, run: &RunView) -> &[&'a ResourceView] {
        self.resources.get(run.id.as_str()).map_or(&[], Vec::as_slice)
    }
}

/// Whether a run ended without passing: failed or interrupted (out of memory and timeouts are failures).
pub fn failed(run: &RunView) -> bool {
    matches!(run.state, RunState::Failed | RunState::Interrupted)
}

/// Below this p an experiment says which way the candidate went.
pub const EXPERIMENT_P: f64 = 0.05;
/// Critical paths a report lists, the longest first.
const PATHS: usize = 10;

/// The machine a run came from, as the lab names machines: a digest of its name.
pub fn machine(origin: &str) -> String {
    if origin.is_empty() { String::new() } else { digest(origin) }
}

fn requester(run: &RunView) -> String {
    let r = &run.requester;
    if r.name.is_empty() { r.kind.clone() } else { format!("{}:{}", r.kind, r.name) }
}

/// What a run belongs to beyond its check: a namespace its requester declared (`namespace`, then
/// `workflow`), else the prefix of its label (`rein:verify` is `rein`).
pub fn namespace(run: &RunView) -> String {
    let labels = &run.requester.labels;
    labels
        .get("namespace")
        .or_else(|| labels.get("workflow"))
        .cloned()
        .unwrap_or_else(|| run.label.split_once(':').map(|(ns, _)| ns.to_string()).unwrap_or_default())
}

fn dimension(name: &str, run: &RunView) -> String {
    match name {
        "machine" => machine(&run.origin),
        "repo" => run.code.repo.clone(),
        "worktree" => {
            if run.code.worktree.is_empty() {
                String::new()
            } else {
                digest(&run.code.worktree)
            }
        }
        "requester" => requester(run),
        "namespace" => namespace(run),
        _ => {
            if run.check.is_empty() {
                run.label.clone()
            } else {
                run.check.clone()
            }
        }
    }
}

fn sorted(values: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut list: Vec<f64> = values.collect();
    list.sort_by(f64::total_cmp);
    list
}

/// Storage the resources of some runs took in one dimension: the larger of what each was registered to need
/// and what was measured. Absent when they registered none.
fn storage(resources: &[&ResourceView], dimension: fn(&ResourceView) -> u64) -> Option<u64> {
    (!resources.is_empty()).then(|| resources.iter().map(|r| dimension(r)).sum())
}

fn group(key: &str, runs: &[&RunView], ledger: &Ledger) -> Group {
    let ran: Vec<&&RunView> = runs.iter().filter(|r| r.started.is_some()).collect();
    let queue = sorted(ran.iter().map(|r| r.queue_seconds));
    let time = sorted(ran.iter().map(|r| r.run_seconds));
    let some = |f: &dyn Fn(&RunView) -> Option<f64>| -> Vec<f64> { runs.iter().filter_map(|r| f(r)).collect() };
    let cpu = some(&|r| r.usage.cpu_seconds);
    let pressure = some(&|r| r.usage.pressure_seconds);
    let count = |f: &dyn Fn(&RunView) -> bool| runs.iter().filter(|r| f(r)).count() as u32;
    let resources: Vec<&ResourceView> = runs.iter().flat_map(|r| ledger.resources_of(r).iter().copied()).collect();
    Group {
        key: key.to_string(),
        runs: runs.len() as u32,
        failed: count(&|r| failed(r)),
        oom: count(&|r| r.class == Some(FailureClass::OomConfirmed)),
        timed_out: count(&|r| r.class == Some(FailureClass::Timeout)),
        reused: count(&|r| r.state == RunState::Reused),
        queue_p50: quantile(&queue, 0.5),
        queue_p95: quantile(&queue, 0.95),
        run_p50: quantile(&time, 0.5),
        run_p95: quantile(&time, 0.95),
        cpu_seconds: (!cpu.is_empty()).then(|| cpu.iter().sum()),
        peak_rss_mb: runs.iter().filter_map(|r| r.usage.peak_rss_mb).max(),
        min_host_available_mb: runs.iter().filter_map(|r| r.usage.min_host_available_mb).min(),
        pressure_seconds: (!pressure.is_empty()).then(|| pressure.iter().sum()),
        min_host_disk_free_mb: runs.iter().filter_map(|r| r.usage.min_host_disk_free_mb).min(),
        resource_disk_mb: storage(&resources, |r| r.disk_mb.max(r.used.disk_mb.unwrap_or(0))),
        resource_tmpfs_mb: storage(&resources, |r| r.tmpfs_mb.max(r.used.tmpfs_mb.unwrap_or(0))),
        temp_dirs: resources.iter().filter(|r| r.kind == "tempdir").count() as u32,
        resources_pending: resources.iter().filter(|r| r.state == "pending").count() as u32,
        cleaned: count(&|r| r.cleanup == Cleanup::Cleaned),
        cleanup_pending: count(&|r| r.cleanup == Cleanup::Pending),
        reused_seconds_saved: runs.iter().map(|r| ledger.saved(r)).sum(),
    }
}

fn by(name: &str, runs: &[RunView], ledger: &Ledger) -> Vec<Group> {
    let mut groups: BTreeMap<String, Vec<&RunView>> = BTreeMap::new();
    for run in runs {
        groups.entry(dimension(name, run)).or_default().push(run);
    }
    let mut out: Vec<Group> = groups.iter().map(|(key, list)| group(key, list, ledger)).collect();
    out.sort_by(|a, b| b.runs.cmp(&a.runs).then_with(|| a.key.cmp(&b.key)));
    out
}

/// The namespaces of the skills a session invoked (`rein:ship` is `rein`); a session that invoked none
/// is in the empty one.
pub(crate) fn session_namespaces(session: &Session) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = session.skills().iter().filter_map(|(name, _)| name.split_once(':').map(|(ns, _)| ns.to_string())).collect();
    if out.is_empty() {
        out.insert(String::new());
    }
    out
}

fn session_keys(name: &str, session: &Session) -> BTreeSet<String> {
    match name {
        "repo" => BTreeSet::from([session.repo.clone()]),
        "worktree" => BTreeSet::from([session.worktree.clone()]),
        "machine" => BTreeSet::from([session.machine.clone()]),
        _ => session_namespaces(session),
    }
}

fn sessions_by(name: &str, sessions: &[Session]) -> Vec<SessionGroup> {
    let mut groups: BTreeMap<String, SessionGroup> = BTreeMap::new();
    for session in sessions {
        for key in session_keys(name, session) {
            let g = groups.entry(key.clone()).or_insert_with(|| SessionGroup { key, ..SessionGroup::default() });
            g.sessions += 1;
            g.seconds += session.seconds();
            g.tokens += session.tokens().total();
            for step in &session.steps {
                if let Step::Command { kind, seconds, signals, .. } = step {
                    g.verifications += u32::from(*kind == CommandKind::Verify);
                    if *kind == CommandKind::Rebase {
                        g.rebases += 1;
                        g.rebase_seconds += seconds.unwrap_or(0.0);
                    }
                    g.oom += u32::from(signals.iter().any(|s| s == "oom"));
                }
            }
        }
    }
    let mut out: Vec<SessionGroup> = groups.into_values().collect();
    out.sort_by(|a, b| b.sessions.cmp(&a.sessions).then_with(|| a.key.cmp(&b.key)));
    out
}

/// For each run with children, the chain that decided its length: the child that ended last, then its
/// own child that ended last, and so on.
fn critical(runs: &[RunView]) -> Vec<CriticalPath> {
    let mut children: BTreeMap<&str, Vec<&RunView>> = BTreeMap::new();
    for run in runs {
        if let Some(parent) = &run.parent {
            children.entry(parent.as_str()).or_default().push(run);
        }
    }
    let ids: BTreeSet<&str> = runs.iter().map(|r| r.id.as_str()).collect();
    let step = |r: &RunView| PathStep { run: r.id.clone(), label: r.label.clone(), queue_seconds: r.queue_seconds, run_seconds: r.run_seconds };
    let mut out: Vec<CriticalPath> = runs
        .iter()
        .filter(|r| children.contains_key(r.id.as_str()) && r.parent.as_deref().is_none_or(|p| !ids.contains(p)))
        .map(|root| {
            let mut steps = vec![step(root)];
            let mut at = root;
            let mut seen = BTreeSet::from([root.id.as_str()]);
            while let Some(last) = children.get(at.id.as_str()).and_then(|kids| {
                kids.iter()
                    .filter(|k| k.ended.is_some() && !seen.contains(k.id.as_str()))
                    .max_by(|a, b| a.ended.total_cmp_opt(&b.ended).then_with(|| b.id.cmp(&a.id)))
            }) {
                seen.insert(last.id.as_str());
                steps.push(step(last));
                at = last;
            }
            let end = steps.iter().filter_map(|s| runs.iter().find(|r| r.id == s.run)?.ended).fold(root.ended.unwrap_or(root.requested), f64::max);
            CriticalPath {
                root: root.id.clone(),
                label: root.label.clone(),
                seconds: (end - root.requested).max(0.0),
                queued: steps.iter().map(|s| s.queue_seconds).sum(),
                steps,
            }
        })
        .collect();
    out.sort_by(|a, b| b.seconds.total_cmp(&a.seconds).then_with(|| a.root.cmp(&b.root)));
    out.truncate(PATHS);
    out
}

/// Comparing two optional times, a missing one first.
trait OptCmp {
    fn total_cmp_opt(&self, other: &Self) -> std::cmp::Ordering;
}

impl OptCmp for Option<f64> {
    fn total_cmp_opt(&self, other: &Self) -> std::cmp::Ordering {
        self.unwrap_or(f64::MIN).total_cmp(&other.unwrap_or(f64::MIN))
    }
}

pub const RUN_DIMENSIONS: &[&str] = &["machine", "repo", "worktree", "requester", "namespace", "check"];
pub const SESSION_DIMENSIONS: &[&str] = &["machine", "repo", "worktree", "namespace"];

/// The report over the runs read (and the resources they registered) and the sessions read.
pub fn report(runs: &[RunView], resources: &[ResourceView], sessions: &[Session], forjen: &str) -> PerfReport {
    let ledger = Ledger::new(runs, resources);
    let times = runs.iter().map(|r| r.requested).chain(sessions.iter().map(|s| s.started));
    let (from, to) = times.fold((f64::MAX, 0.0_f64), |(lo, hi), t| (lo.min(t), hi.max(t)));
    let machines: BTreeSet<String> =
        runs.iter().map(|r| machine(&r.origin)).chain(sessions.iter().map(|s| s.machine.clone())).filter(|m| !m.is_empty()).collect();
    PerfReport {
        schema: forjen_contract::SCHEMA,
        forjen: forjen.into(),
        from: if from == f64::MAX { 0.0 } else { from },
        to,
        machines: machines.into_iter().collect(),
        runs: RUN_DIMENSIONS.iter().map(|d| (d.to_string(), by(d, runs, &ledger))).collect(),
        sessions: SESSION_DIMENSIONS.iter().map(|d| (d.to_string(), sessions_by(d, sessions))).collect(),
        critical: critical(runs),
        correlated: correlate(runs, sessions, &ledger),
    }
}

fn selects(s: &Selector, run: &RunView) -> bool {
    let is = |want: &str, have: &str| want.is_empty() || want == have;
    let who = requester(run);
    is(&s.label, &run.label)
        && is(&s.check, &run.check)
        && is(&s.profile, &run.profile)
        && is(&s.repo, &run.code.repo)
        && is(&s.machine, &machine(&run.origin))
        && (s.requester.is_empty() || s.requester == who || s.requester == run.requester.kind)
        && is(&s.namespace, &namespace(run))
        && s.from.is_none_or(|t| run.requested >= t)
        && s.until.is_none_or(|t| run.requested < t)
}

fn metric(name: &str, run: &RunView) -> Option<f64> {
    match name {
        "run_seconds" => Some(run.run_seconds),
        "queue_seconds" => Some(run.queue_seconds),
        "cpu_seconds" => run.usage.cpu_seconds,
        "peak_rss_mb" => run.usage.peak_rss_mb.map(|v| v as f64),
        _ => None,
    }
}

pub const METRICS: &[&str] = &["run_seconds", "queue_seconds", "cpu_seconds", "peak_rss_mb"];

/// How each side's failures compare: the failed runs of each side, the p of Fisher's exact test (absent
/// when a side has fewer runs than the experiment asks for), and which way the candidate went.
fn failures(e: &Experiment, baseline: &[&RunView], candidate: &[&RunView]) -> (u32, u32, Option<f64>, ExperimentVerdict) {
    let count = |list: &[&RunView]| list.iter().filter(|r| failed(r)).count() as u64;
    let (fb, fc) = (count(baseline), count(candidate));
    let (nb, nc) = (baseline.len() as u64, candidate.len() as u64);
    let least = u64::from(e.min_runs.max(1));
    let p = (nb >= least && nc >= least).then(|| fisher(nb - fb, fb, nc - fc, fc));
    // Rates compared without dividing: fb / nb against fc / nc.
    let verdict = match p {
        None => ExperimentVerdict::InsufficientEvidence,
        Some(p) if p >= EXPERIMENT_P || fb * nc == fc * nb => ExperimentVerdict::NoDifference,
        Some(_) if fc * nb < fb * nc => ExperimentVerdict::Lower,
        Some(_) => ExperimentVerdict::Higher,
    };
    (fb as u32, fc as u32, p, verdict)
}

/// Reads an experiment from its runs: those that passed, of each side, with the measure. A run both
/// sides select is refused: the sides must not overlap.
pub fn experiment(e: &Experiment, runs: &[RunView], forjen: &str, digest: &str) -> Result<ExperimentResult, String> {
    if !METRICS.contains(&e.metric.as_str()) {
        return Err(format!("metric {:?}: one of {}", e.metric, METRICS.join(", ")));
    }
    if let Some(unknown) = e.same.iter().find(|d| !SAME.contains(&d.as_str())) {
        return Err(format!("same {unknown:?}: one of {}", SAME.join(", ")));
    }
    let read: Vec<&RunView> = runs.iter().filter(|r| r.state == RunState::Passed || failed(r)).collect();
    if let Some(both) = read.iter().find(|r| selects(&e.baseline, r) && selects(&e.candidate, r)) {
        return Err(format!("run {} is in both sides: the selectors overlap", both.id));
    }
    let chosen = |s: &Selector| -> Vec<&RunView> { read.iter().copied().filter(|r| selects(s, r)).collect() };
    let comparable = comparable(&e.same, &chosen(&e.baseline), &chosen(&e.candidate));
    let not_comparable = read.iter().filter(|r| (selects(&e.baseline, r) || selects(&e.candidate, r)) && !comparable(r)).count() as u32;
    let read: Vec<&RunView> = read.into_iter().filter(|r| comparable(r)).collect();
    let passed: Vec<&RunView> = read.iter().copied().filter(|r| r.state == RunState::Passed).collect();
    let selected = |s: &Selector| -> Vec<&RunView> { read.iter().copied().filter(|r| selects(s, r)).collect() };
    let (all_base, all_cand) = (selected(&e.baseline), selected(&e.candidate));
    let side = |s: &Selector| -> Vec<(&RunView, f64)> {
        let mut list: Vec<(&RunView, f64)> = passed.iter().filter(|r| selects(s, r)).filter_map(|r| Some((*r, metric(&e.metric, r)?))).collect();
        list.sort_by(|a, b| a.0.requested.total_cmp(&b.0.requested).then_with(|| a.0.id.cmp(&b.0.id)));
        list
    };
    let (base, cand) = (side(&e.baseline), side(&e.candidate));
    let values = |list: &[(&RunView, f64)]| sorted(list.iter().map(|(_, v)| *v));
    let (bv, cv) = (values(&base), values(&cand));
    let enough = bv.len() as u32 >= e.min_runs.max(1) && cv.len() as u32 >= e.min_runs.max(1);
    let (median_b, median_c) = (quantile(&bv, 0.5), quantile(&cv, 0.5));
    let test = enough.then(|| rank_sum(&bv, &cv));
    let p = test.map(|t| t.p);
    let verdict = match test {
        None => ExperimentVerdict::InsufficientEvidence,
        Some(t) if t.p >= EXPERIMENT_P || t.shift == 0.0 => ExperimentVerdict::NoDifference,
        Some(t) if t.shift < 0.0 => ExperimentVerdict::Lower,
        Some(_) => ExperimentVerdict::Higher,
    };
    let evidence = base.iter().take(10).chain(cand.iter().take(10)).map(|(r, _)| r.id.clone()).collect();
    let (baseline_failed, candidate_failed, failure_p, failure_verdict) = failures(e, &all_base, &all_cand);
    Ok(ExperimentResult {
        schema: forjen_contract::SCHEMA,
        forjen: forjen.into(),
        experiment: e.clone(),
        digest: digest.into(),
        baseline_runs: bv.len() as u32,
        candidate_runs: cv.len() as u32,
        baseline_median: (!bv.is_empty()).then_some(median_b),
        candidate_median: (!cv.is_empty()).then_some(median_c),
        p,
        verdict,
        baseline_failed,
        candidate_failed,
        failure_p,
        failure_verdict,
        confounders: {
            let mut found = confounders(&all_base, &all_cand);
            if not_comparable > 0 {
                found.push(format!("{not_comparable} selected run(s) left out, not compared: their {} is not on the other side", e.same.join(", ")));
            }
            found
        },
        not_comparable,
        evidence,
    })
}

/// What an experiment can require both sides to share (`Experiment::same`).
pub const SAME: &[&str] = &["command", "machine", "requester"];

fn shared_value(dimension: &str, run: &RunView) -> String {
    match dimension {
        "command" => run.command.clone(),
        "machine" => machine(&run.origin),
        "requester" => run.requester.kind.clone(),
        _ => String::new(),
    }
}

/// Whether a run is comparable: its values of the dimensions the experiment names, taken together, are
/// a combination both sides had (the same command on the same machine, not the command on one machine
/// and the machine for another command). A run without a value (an observed run records no command)
/// cannot be paired.
fn comparable<'a>(same: &'a [String], baseline: &[&RunView], candidate: &[&RunView]) -> impl Fn(&RunView) -> bool + 'a {
    let key = move |run: &RunView| -> Option<Vec<String>> { same.iter().map(|d| Some(shared_value(d, run)).filter(|v| !v.is_empty())).collect() };
    let keys = |list: &[&RunView]| -> BTreeSet<Vec<String>> { list.iter().filter_map(|r| key(r)).collect() };
    let both: BTreeSet<Vec<String>> = keys(baseline).intersection(&keys(candidate)).cloned().collect();
    move |run: &RunView| key(run).is_some_and(|k| both.contains(&k))
}

/// After adoption: the runs `after` selects, read against the baseline as the candidate was.
pub fn after(e: &Experiment, after: &Selector, runs: &[RunView], forjen: &str, digest: &str) -> Result<AfterResult, String> {
    let again = Experiment { candidate: after.clone(), ..e.clone() };
    let r = experiment(&again, runs, forjen, digest).map_err(|why| format!("after: {why}"))?;
    Ok(AfterResult {
        runs: r.candidate_runs,
        median: r.candidate_median,
        p: r.p,
        verdict: r.verdict,
        failed: r.candidate_failed,
        failure_verdict: r.failure_verdict,
    })
}

#[cfg(test)]
mod tests;
