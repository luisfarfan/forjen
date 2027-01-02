//! Projections for Flow, Delivery and Pipelines, from `flow-report`, `velocity-report` and
//! `pipeline-map` (FORJEN 0.6.0). Nothing is computed that FORJEN did not: the documents are ordered,
//! cut and worded. The planner's gates are kept apart from the runs the engine supervised and the runs CI
//! reported (FORJEN never adds them: they may be the same executions); a measure FORJEN left absent stays
//! absent, with its reason, never 0; a repeat is proven only when FORJEN says it was measured.

use crate::i18n::{later, tr, trn};
use crate::trf;
use forjen_contract::flow::{ChangeTrace, FlowReport, FlowTotals, Link, Measure, Verification};
use forjen_contract::pipeline::{RepoPipelines, StepKind};

/// The planner's gates (REIN, shipped or local): the executions the flow's totals count.
pub fn planned(v: &Verification) -> bool {
    v.source.starts_with("rein")
}

/// The costliest verifications, most seconds first: the planner's gates, or (`planner` false) the runs
/// counted apart (engine, CI).
pub fn costliest(report: &FlowReport, planner: bool, n: usize) -> Vec<&Verification> {
    let mut list: Vec<&Verification> = report.verifications.iter().filter(|v| planned(v) == planner).collect();
    list.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
    list.truncate(n);
    list
}

/// The share of the planner's verification time spent proving again what was proven; unknown when
/// nothing ran.
pub fn repeated_share(t: &FlowTotals) -> Option<f64> {
    (t.seconds > 0.0).then(|| t.repeated_seconds / t.seconds)
}

/// How a repeat is known, in words, and whether it is proven (the records name the same code).
pub fn repeat_basis(basis: &str) -> (&'static str, bool) {
    match basis {
        "same-code" => (tr("same code, measured"), true),
        "no-task-between" => (tr("likely the same code, not proven"), false),
        _ => (tr("basis unknown"), false),
    }
}

/// How much of a change's chain (organization → … → production) is joined by identifiers.
#[derive(Debug, PartialEq)]
pub struct Chain<'a> {
    pub known: usize,
    pub total: usize,
    /// The first link that is not known, with FORJEN's reason.
    pub gap: Option<&'a Link>,
}

pub fn chain(c: &ChangeTrace) -> Chain<'_> {
    let known = c.links.iter().filter(|l| l.state == "known").count();
    Chain { known, total: c.links.len(), gap: c.links.iter().find(|l| l.state != "known") }
}

/// One step of the process across the changes traced: in how many it is known, and the first reason
/// given where it is not.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub step: String,
    pub known: usize,
    pub traced: usize,
    pub why_not: Option<String>,
}

/// The process as the changes' records show it, step by step in FORJEN's order (plan → task → agent →
/// worktree → commit → integration → CI → release → production): counts of what the records join, never
/// a judgement of the process.
pub fn steps(report: &FlowReport) -> Vec<Step> {
    let mut list: Vec<Step> = Vec::new();
    for change in &report.changes {
        for link in &change.links {
            let at = match list.iter().position(|s| s.step == link.step) {
                Some(at) => at,
                None => {
                    list.push(Step { step: link.step.clone(), known: 0, traced: 0, why_not: None });
                    list.len() - 1
                }
            };
            let step = &mut list[at];
            step.traced += 1;
            if link.state == "known" {
                step.known += 1;
            } else if step.why_not.is_none() {
                step.why_not = Some(link.detail.clone());
            }
        }
    }
    list
}

/// The changes that spent most on gates first.
pub fn changes_by_cost(report: &FlowReport) -> Vec<&ChangeTrace> {
    let mut list: Vec<&ChangeTrace> = report.changes.iter().collect();
    list.sort_by(|a, b| b.gate_seconds.total_cmp(&a.gate_seconds));
    list
}

/// A measure's name for people. One FORJEN adds later is shown by its own name.
pub fn measure_title(name: &str) -> String {
    let known = match name {
        "lead-time" => later("Time to reach the main branch"),
        "throughput" => later("Changes landed"),
        "deployment-frequency" => later("Releases"),
        "change-failure-rate" => later("Changes undone"),
        "recovery-time" => later("Time to undo a change that broke something"),
        "verification-minutes-per-change" => later("Checking per change"),
        "tokens-per-change" => later("Tokens per change"),
        other => return other.replace('-', " "),
    };
    tr(known).to_owned()
}

/// A number as FORJEN rounded it, without a trailing `.0`.
pub fn number(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
}

/// A measure's figure with its unit; `None` when FORJEN left it absent (shown as absent, never 0).
pub fn figure(m: &Measure) -> Option<String> {
    if not_recorded(m) {
        return None;
    }
    m.value.filter(|v| v.is_finite()).map(|v| match m.unit.as_str() {
        // Hundreds of thousands are read at a glance as "245.0k", not counted digit by digit.
        "tokens" => trf!("{n} tokens", n = crate::fmt::count(v.max(0.0) as u64)),
        _ => format!("{} {}", number(v), unit(&m.unit)),
    })
}

/// FORJEN 0.12.0 writes 0 gate minutes per change when no planner gate is recorded in the repository
/// (its basis reads gates, and none were read): that is "not recorded", never a measured zero. The
/// contract says a measure is never zero for "unknown" (`docs/engine-gaps.md` 13).
/// A measure's unit in words; one this desktop does not know stays as FORJEN wrote it.
fn unit(name: &str) -> &str {
    match name {
        "hours" => tr("hours"),
        "minutes" => tr("minutes"),
        "percent" => tr("percent"),
        "releases per week" => tr("releases per week"),
        "changes per week" => tr("changes per week"),
        other => other,
    }
}

pub fn not_recorded(m: &Measure) -> bool {
    m.name.starts_with("verification-") && m.value == Some(0.0)
}

/// Why a measure has no figure: FORJEN's reason, or the desktop's for a zero that is not a measurement
/// (FORJEN's definition of the measure is then shown apart).
pub fn why_absent(m: &Measure) -> String {
    if not_recorded(m) {
        trf!("No planner gate is recorded in this repository: 0 was written for {n} changes, which is not a measurement.", n = m.count)
    } else {
        m.basis.clone()
    }
}

/// What a measure's `count` counts, in its own words: a rate's count is of its events, not of the
/// changes it is a rate of.
pub fn observed(m: &Measure) -> String {
    let n = m.count;
    let n = n as usize;
    match m.name.as_str() {
        "lead-time" => trn(n, "{n} merge", "{n} merges"),
        "change-failure-rate" => trn(n, "{n} landed change undone", "{n} landed changes undone"),
        "recovery-time" => trn(n, "{n} recovery", "{n} recoveries"),
        "deployment-frequency" => trn(n, "{n} release", "{n} releases"),
        "throughput" | "tokens-per-change" | "verification-minutes-per-change" => trn(n, "{n} change landed", "{n} changes landed"),
        _ => trf!("{n} observed", n = n),
    }
}

/// How much it varies, when it has more than one value to vary.
pub fn spread(m: &Measure) -> Option<String> {
    match (m.p50, m.p90) {
        _ if m.count == 1 => None,
        (Some(p50), Some(p90)) => {
            Some(trf!("half under {half}, nine in ten under {most} {unit}", half = number(p50), most = number(p90), unit = unit(&m.unit)))
        }
        _ => None,
    }
}

/// The steps of a repository's pipelines by what they do, most first, then by kind.
pub fn step_kinds(repo: &RepoPipelines) -> Vec<(StepKind, u32)> {
    let mut counts = std::collections::BTreeMap::<StepKind, u32>::new();
    for step in repo.pipelines.iter().flat_map(|p| &p.jobs).flat_map(|j| &j.steps) {
        *counts.entry(step.kind).or_default() += 1;
    }
    let mut list: Vec<(StepKind, u32)> = counts.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    list
}

/// Whether any planner's gates were read into the report (`rein-…` records). Without them, the gate
/// totals are not "none": they were never recorded, and `forjen lab ingest --source rein` records them.
pub fn planner_recorded(r: &FlowReport) -> bool {
    r.sources.iter().any(|s| s.source.starts_with("rein") && s.records > 0) || r.verifications.iter().any(|v| v.source.starts_with("rein"))
}

/// The command that records a planner's gates for the flow.
pub const INGEST_PLANNER: &str = "forjen lab ingest --source rein";

#[cfg(test)]
mod tests {
    use super::*;
    use forjen_contract::flow::Repeat;
    use forjen_contract::pipeline::{Job, Pipeline, Step};

    fn verification(source: &str, seconds: f64) -> Verification {
        Verification { repo: "api".into(), source: source.into(), seconds, ..Default::default() }
    }

    #[test]
    fn gates_never_read_are_not_recorded_rather_than_zero() {
        use forjen_contract::flow::SourceCount;
        let engine_only = FlowReport { sources: vec![SourceCount { source: "engine".into(), records: 20752, duplicates: 0 }], ..Default::default() };
        assert!(!planner_recorded(&engine_only), "an engine-only report has no planner record: its 0 gates are unknown");
        let with_rein = FlowReport { sources: vec![SourceCount { source: "rein-local".into(), records: 3, duplicates: 0 }], ..Default::default() };
        assert!(planner_recorded(&with_rein));
    }

    #[test]
    fn the_planners_gates_are_ranked_apart_from_runs_counted_elsewhere() {
        let report = FlowReport {
            verifications: vec![
                verification("rein-ship", 10.0),
                verification("engine", 900.0),
                verification("rein-local", 30.0),
                verification("ci", 50.0),
            ],
            ..Default::default()
        };
        let planner: Vec<f64> = costliest(&report, true, 5).iter().map(|v| v.seconds).collect();
        assert_eq!(planner, [30.0, 10.0], "an engine run, however long, is not a gate");
        let apart: Vec<&str> = costliest(&report, false, 1).iter().map(|v| v.source.as_str()).collect();
        assert_eq!(apart, ["engine"]);
    }

    #[test]
    fn a_repeat_is_proven_only_when_measured() {
        assert!(repeat_basis("same-code").1);
        assert!(!repeat_basis("no-task-between").1);
        assert!(!repeat_basis("later-basis").1);
        let r = Repeat { basis: "no-task-between".into(), ..Default::default() };
        assert_eq!(repeat_basis(&r.basis).0, "likely the same code, not proven");
    }

    #[test]
    fn nothing_ran_is_unknown_not_zero() {
        assert_eq!(repeated_share(&FlowTotals::default()), None);
        let t = FlowTotals { seconds: 200.0, repeated_seconds: 50.0, ..Default::default() };
        assert_eq!(repeated_share(&t), Some(0.25));
    }

    #[test]
    fn a_chain_says_where_it_stops_being_known() {
        let link = |step: &str, state: &str| Link { step: step.into(), state: state.into(), detail: format!("{step} detail") };
        let c = ChangeTrace {
            links: vec![link("plan", "known"), link("commit", "known"), link("integration", "unknown"), link("ci", "unknown")],
            ..Default::default()
        };
        let chain = chain(&c);
        assert_eq!((chain.known, chain.total), (2, 4));
        assert_eq!(chain.gap.map(|l| l.step.as_str()), Some("integration"));
    }

    #[test]
    fn the_process_counts_where_each_step_is_known_across_changes() {
        let link = |step: &str, state: &str| Link { step: step.into(), state: state.into(), detail: format!("{step} not joined") };
        let change = |links: Vec<Link>| ChangeTrace { links, ..ChangeTrace::default() };
        let report = FlowReport {
            changes: vec![
                change(vec![link("plan", "known"), link("integration", "unknown")]),
                change(vec![link("plan", "known"), link("integration", "known")]),
            ],
            ..FlowReport::default()
        };
        let steps = steps(&report);
        assert_eq!(steps.iter().map(|s| s.step.as_str()).collect::<Vec<_>>(), ["plan", "integration"], "FORJEN's order kept");
        assert_eq!((steps[1].known, steps[1].traced), (1, 2));
        assert_eq!(steps[1].why_not.as_deref(), Some("integration not joined"), "the reason is FORJEN's");
        assert!(super::steps(&FlowReport::default()).is_empty(), "no change traced: no process drawn, nothing assumed");
    }

    #[test]
    fn an_absent_measure_has_no_figure() {
        let absent = Measure { name: "recovery-time".into(), unit: "hours".into(), basis: "no revert".into(), ..Default::default() };
        assert_eq!(figure(&absent), None);
        assert_eq!(spread(&absent), None);
        let zero = Measure { value: Some(0.0), unit: "percent".into(), ..Default::default() };
        assert_eq!(figure(&zero).as_deref(), Some("0 percent"), "a measured zero is a figure");
        let lead = Measure { value: Some(15.3), p50: Some(10.2), p90: Some(31.7), unit: "hours".into(), ..Default::default() };
        assert_eq!(figure(&lead).as_deref(), Some("15.3 hours"));
        let failures = Measure { name: "change-failure-rate".into(), count: 1, ..Default::default() };
        assert_eq!(observed(&failures), "1 landed change undone", "a rate's count is of its events");
        let gates =
            Measure { name: "verification-minutes-per-change".into(), value: Some(0.0), unit: "minutes".into(), count: 169, ..Default::default() };
        assert_eq!(figure(&gates), None, "no gate recorded is not 0 minutes");
        assert!(why_absent(&gates).starts_with("No planner gate is recorded"));
        let tokens = Measure { name: "tokens-per-change".into(), value: Some(245_025.0), unit: "tokens".into(), ..Default::default() };
        assert_eq!(figure(&tokens).as_deref(), Some("245.0k tokens"));
        assert_eq!(spread(&lead).as_deref(), Some("half under 10.2, nine in ten under 31.7 hours"));
        assert_eq!(spread(&Measure { count: 1, ..lead }), None, "one value does not vary");
        assert_eq!(measure_title("lead-time"), "Time to reach the main branch");
        assert_eq!(measure_title("queue-depth"), "queue depth");
    }

    #[test]
    fn steps_are_counted_by_what_they_do() {
        let step = |kind| Step { kind, ..Default::default() };
        let job =
            Job { id: "verify".into(), steps: vec![step(StepKind::Checkout), step(StepKind::Test), step(StepKind::Test)], ..Default::default() };
        let pipeline = Pipeline { jobs: vec![job], ..Default::default() };
        let repo = RepoPipelines { pipelines: vec![pipeline], ..Default::default() };
        assert_eq!(step_kinds(&repo), [(StepKind::Test, 2), (StepKind::Checkout, 1)]);
    }
}
