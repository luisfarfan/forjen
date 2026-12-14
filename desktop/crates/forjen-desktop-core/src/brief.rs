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
            format!("{} to decide", crate::fmt::counted(report.conflicts.len(), "harness conflict")),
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
        push(Level::Attention, crate::fmt::counted(report.problems.len(), "harness problem"), report.problems[0].as_str());
    }
    alerts
}

/// Repositories FORJEN could not judge for certification.
pub fn certification_alert(org: &str, set: &CertificationSet) -> Option<Alert> {
    let blocked = set.tally().not_judged;
    (blocked > 0).then(|| Alert {
        level: Level::Attention,
        machine: org.to_owned(),
        title: format!("{blocked} repositor{} blocked for certification", if blocked == 1 { "y" } else { "ies" }),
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

/// What the summary at the top of the Overview is made from: each part only if it was read.
#[derive(Default)]
pub struct Facts<'a> {
    pub org: Option<&'a str>,
    pub status: Option<&'a HarnessReport>,
    pub certification: Option<&'a CertificationSet>,
    pub day: Option<&'a crate::overview::Day>,
    pub bottlenecks: Option<&'a BottleneckReport>,
    pub experiments: Option<&'a ExperimentList>,
}

/// The Overview in a few plain sentences, each with how much it calls for attention. A fact not read
/// gives no sentence (never a 0); a count that is a floor says "at least".
pub fn summary(f: &Facts) -> Vec<(Level, String)> {
    let mut out = Vec::new();
    if let (Some(org), Some(status)) = (f.org, f.status) {
        out.push(harness_sentence(org, status));
    }
    if let Some(set) = f.certification.filter(|s| !s.repos.is_empty()) {
        out.push(certification_sentence(set));
    }
    if let Some(day) = f.day.filter(|d| d.total > 0) {
        out.push(day_sentence(day));
    }
    if let Some(b) = f.bottlenecks.and_then(|r| r.bottlenecks.first()) {
        let what = if b.check.is_empty() { b.repo.clone() } else { format!("{} › {}", b.repo, b.check) };
        let days = f.bottlenecks.map_or(0.0, |r| ((r.to - r.from) / 86_400.0).round());
        out.push((Level::Unknown, format!("The biggest drain on verification time is {what} ({}, {:.1} h in {days} days).", b.kind, b.hours)));
    }
    if let Some(list) = f.experiments.filter(|l| !l.experiments.is_empty()) {
        let o = outcomes(list);
        out.push((
            Level::Ok,
            format!(
                "Experiments: {} adopted, {} running, {} proposed, {} rejected or rolled back.",
                o.adopted,
                o.running,
                o.proposed,
                o.rejected + o.rolled_back
            ),
        ));
    }
    out
}

fn harness_sentence(org: &str, status: &HarnessReport) -> (Level, String) {
    let here: Vec<_> = status.repos.iter().filter(|r| r.state != HarnessState::Absent).collect();
    let current = here.iter().filter(|r| r.state == HarnessState::Current).count();
    let unable = here.iter().filter(|r| r.state == HarnessState::Unable).count();
    let behind = here.len() - current - unable;
    let n = here.len();
    if n == 0 {
        return (
            Level::Unknown,
            format!("{org}: none of the harness's {} repositories is on this machine, so none could be compared.", status.repos.len()),
        );
    }
    match (behind, unable) {
        (0, 0) => (Level::Ok, format!("{org}: all {n} repositories on this machine follow the organization's harness.")),
        (b, 0) => (
            Level::Attention,
            format!("{org}: {b} of {n} repositories differ from the organization's harness; Harness says what an update would change."),
        ),
        (b, u) => {
            (Level::Attention, format!("{org}: {b} of {n} repositories differ from the harness and {u} could not be checked; Harness says why."))
        }
    }
}

fn certification_sentence(set: &CertificationSet) -> (Level, String) {
    let t = set.tally();
    let n = set.repos.len();
    let blocked = if t.not_judged > 0 { format!(" {} could not be judged.", t.not_judged) } else { String::new() };
    let text = match t.proven {
        0 => format!(
            "None of the {n} has a passing full verification of its current code recorded on this machine (not a failure: `forjen verify` records one).{blocked}"
        ),
        p if p == n => format!("All {n} have a passing full verification of their current code on this machine."),
        p => format!("{p} of {n} have a passing full verification of their current code on this machine.{blocked}"),
    };
    (if t.not_judged > 0 { Level::Attention } else { Level::Unknown }, text)
}

fn day_sentence(d: &crate::overview::Day) -> (Level, String) {
    let at_least = if d.complete { "" } else { "at least " };
    // Rounded as the Overview's figure is (`fmt::share`), so the two never disagree by a point.
    let finished = d.passed + d.failed + d.stopped;
    let share = if finished == 0 {
        String::new()
    } else {
        format!(", {} of those that finished passed", crate::fmt::share(Some(d.passed as f64 / finished as f64)))
    };
    let machine =
        if d.machine_failures > 0 { format!("; {} failed because of the machine, not the code", d.machine_failures) } else { String::new() };
    let level = if d.machine_failures > 0 { Level::Attention } else { Level::Ok };
    let observed =
        if d.observed > 0 { format!(" ({} of them only observed: started outside FORJEN, not supervised)", d.observed) } else { String::new() };
    (
        level,
        format!("In the last 24 hours {at_least}{} checks are recorded on this machine, for every organization{observed}{share}{machine}.", d.total),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_summary_says_only_what_was_read_in_plain_words() {
        use super::{Facts, summary};
        assert!(summary(&Facts::default()).is_empty(), "nothing read: nothing said, no zero");
        let day = crate::overview::Day { total: 2000, passed: 660, failed: 340, machine_failures: 61, complete: false, ..Default::default() };
        let said = summary(&Facts { day: Some(&day), ..Default::default() });
        assert_eq!(said.len(), 1);
        assert!(said[0].1.contains("at least 2000 checks are recorded"), "a floor says so: {}", said[0].1);
        assert!(said[0].1.contains("66%") && said[0].1.contains("61 failed because of the machine"));
    }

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
