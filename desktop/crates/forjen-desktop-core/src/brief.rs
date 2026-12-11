//! The Overview's answers for the organization chosen, from documents FORJEN already gave: where its
//! harness needs a decision, what its experiments led to, where its verification time goes. Each answer
//! is a count of what a document lists, never a score; a document not read gives no answer (`None`),
//! never a zero.

use forjen_contract::harness::{HarnessReport, HarnessState};

use crate::certify::CertificationSet;
use crate::model::org::{BottleneckReport, ExperimentList};
use crate::overview::{Alert, Level, Target};

/// What needs a person in the harness: repositories that are not current, by state, and conflicts.
pub fn harness_alerts(org: &str, report: &HarnessReport) -> Vec<Alert> {
    let count = |s: HarnessState| report.repos.iter().filter(|r| r.state == s).count();
    let mut alerts = Vec::new();
    let mut push = |level, title: String, detail: &str| {
        alerts.push(Alert { level, machine: org.to_owned(), title, detail: detail.to_owned(), target: Target::Harness });
    };
    if !report.conflicts.is_empty() {
        push(
            Level::Attention,
            format!("{} harness conflict(s) wait for a decision", report.conflicts.len()),
            "`forjen harness resolve` records how each is decided.",
        );
    }
    for (state, what, detail) in [
        (HarnessState::Drift, "behind the harness", "`forjen harness update` brings them up to date; Plan an update shows what it would change."),
        (HarnessState::Moved, "moved from their fleet path", "`forjen harness update` rewrites the path in fleet.toml."),
        (HarnessState::Unable, "could not be judged", "Open Harness: each says why."),
    ] {
        let n = count(state);
        if n > 0 {
            push(Level::Attention, format!("{n} repositor{} {what}", if n == 1 { "y" } else { "ies" }), detail);
        }
    }
    if !report.problems.is_empty() {
        push(Level::Attention, format!("{} harness problem(s)", report.problems.len()), report.problems[0].as_str());
    }
    alerts
}

/// Repositories FORJEN could not judge for certification.
pub fn certification_alert(org: &str, set: &CertificationSet) -> Option<Alert> {
    let blocked = set.tally().not_judged;
    (blocked > 0).then(|| Alert {
        level: Level::Attention,
        machine: org.to_owned(),
        title: format!("{blocked} repositor{} BLOCKED for certification", if blocked == 1 { "y" } else { "ies" }),
        detail: "FORJEN could not judge HEAD's tree there; Certification says why.".to_owned(),
        target: Target::Certification,
    })
}

/// What the organization's experiments led to, by the status their record gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcomes {
    pub adopted: usize,
    pub rejected: usize,
    pub rolled_back: usize,
    pub running: usize,
    pub proposed: usize,
    /// No `[record]`, or a status FORJEN may add later: counted, never guessed.
    pub unrecorded: usize,
    /// Adopted ones whose runs after adoption were compared (`after`), whatever the verdict.
    pub measured_after: usize,
}

impl Outcomes {
    pub fn total(&self) -> usize {
        self.adopted + self.rejected + self.rolled_back + self.running + self.proposed + self.unrecorded
    }
}

pub fn outcomes(list: &ExperimentList) -> Outcomes {
    let mut o = Outcomes::default();
    for e in &list.experiments {
        match e.record.as_ref().map(|r| r.status.as_str()) {
            Some("adopted") => o.adopted += 1,
            Some("rejected") => o.rejected += 1,
            Some("rolled-back") => o.rolled_back += 1,
            Some("running") => o.running += 1,
            Some("proposed") => o.proposed += 1,
            _ => o.unrecorded += 1,
        }
        if e.after.is_some() {
            o.measured_after += 1;
        }
    }
    o
}

/// The hours FORJEN measured in the bottlenecks it lists, summed by kind, in the order of the first of each.
/// Not a total of lost time: the kinds overlap (a slow check can also fail), so they are never added.
pub fn hours_by_kind(report: &BottleneckReport) -> Vec<(String, f64, usize)> {
    let mut out: Vec<(String, f64, usize)> = Vec::new();
    for b in &report.bottlenecks {
        match out.iter_mut().find(|(k, _, _)| *k == b.kind) {
            Some(entry) => {
                entry.1 += b.hours;
                entry.2 += 1;
            }
            None => out.push((b.kind.clone(), b.hours, 1)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::org::{AfterResult, Bottleneck, ExperimentRecord, ListedExperiment};
    use forjen_contract::harness::HarnessRepo;

    fn repo(path: &str, state: HarnessState) -> HarnessRepo {
        HarnessRepo { path: path.into(), id: None, state, new_path: None, changes: vec![], problems: vec![] }
    }

    #[test]
    fn a_current_harness_needs_nothing_and_drift_is_counted_by_state() {
        let mut report = HarnessReport {
            schema: 1,
            forjen: "0.11.1".into(),
            org: "acme".into(),
            state: HarnessState::Current,
            repos: vec![repo("../a", HarnessState::Current)],
            conflicts: vec![],
            problems: vec![],
        };
        assert!(harness_alerts("acme", &report).is_empty());
        report.repos.extend([repo("../b", HarnessState::Drift), repo("../c", HarnessState::Drift), repo("../d", HarnessState::Unable)]);
        let titles: Vec<String> = harness_alerts("acme", &report).into_iter().map(|a| a.title).collect();
        assert_eq!(titles, ["2 repositories behind the harness", "1 repository could not be judged"]);
        assert!(harness_alerts("acme", &report).iter().all(|a| a.target == Target::Harness));
    }

    #[test]
    fn outcomes_count_what_the_records_say_and_nothing_else() {
        let exp = |status: Option<&str>, after: bool| ListedExperiment {
            record: status.map(|s| ExperimentRecord { status: s.into(), ..Default::default() }),
            after: after.then(AfterResult::default),
            ..Default::default()
        };
        let list = ExperimentList {
            experiments: vec![exp(Some("adopted"), true), exp(Some("rejected"), false), exp(None, false), exp(Some("someday"), false)],
            ..Default::default()
        };
        let o = outcomes(&list);
        assert_eq!((o.adopted, o.rejected, o.unrecorded, o.measured_after, o.total()), (1, 1, 2, 1, 4));
    }

    #[test]
    fn hours_are_grouped_by_kind_and_never_summed_across_kinds() {
        let b = |kind: &str, hours: f64| Bottleneck { kind: kind.into(), hours, ..Default::default() };
        let report = BottleneckReport { bottlenecks: vec![b("slow", 2.0), b("failing", 1.0), b("slow", 3.0)], ..Default::default() };
        assert_eq!(hours_by_kind(&report), vec![("slow".to_owned(), 5.0, 2), ("failing".to_owned(), 1.0, 1)]);
    }
}
