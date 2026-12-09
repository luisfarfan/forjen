//! What the records show: totals, the use of each model and skill, and insights ranked by what they cost.
//!
//! An insight is either *measured* (counted from the records: a wait, a repeated run) or an *association*
//! (two things seen together). An association says where to look; it is never read as a cause, and no
//! insight proposes running fewer checks or weaker ones: the remedies are fixed texts, kept within the
//! quality controls, and a test holds them there.

mod runs;
mod sessions;

#[cfg(test)]
pub(crate) use sessions::tests as sessions_tests;

use std::collections::BTreeMap;

use forjen_contract::lab::{Insight, LabReport, Session, Step, Totals, Usage};
use forjen_contract::run::RunView;

/// What to look at for each kind of insight. Each keeps every control in place.
pub const NEXT: &[(&str, &str)] = &[
    ("queue-wait", "Give the queue room when this command waits (slots, memory floor, a profile for it), or run it when the machine is idle."),
    ("oom", "Size the command's memory: declare a profile for it so admission reserves what it uses, or split its work into smaller runs."),
    (
        "redundant-verification",
        "Let the first pass stand: the same verification passed and nothing changed before it ran again. Run it through `forjen verify` so an identical pass is reused.",
    ),
    (
        "evidence-reuse",
        "Identical runs on the same code passed more than once: declare the command as a check so its proof is kept by content and reused.",
    ),
    ("rebase", "Integrate earlier and in smaller steps; a branch rebased again and again re-runs its verification each time."),
    ("long-command", "Look at what this command spends its time on; keep its scope, and make the time it takes visible to the queue."),
    (
        "wait",
        "Replace fixed waits with a notification or a condition (`forjen runs logs --follow`, a watcher), so a turn does not sleep past the event.",
    ),
    ("tool-errors", "Read the errors of this tool: a wrong path, a missing permission or an unclear instruction repeats itself across sessions."),
    (
        "skill-outcome",
        "Sessions with this skill ended in trouble more often. Read some of them before changing the skill: the skill may be used for harder work.",
    ),
    ("failure-class", "Runs failed for reasons that are not the code: look at the machine and the tooling before the tests."),
];

pub fn next(kind: &str) -> String {
    NEXT.iter().find(|(k, _)| *k == kind).map(|(_, text)| text.to_string()).unwrap_or_default()
}

/// The sessions and runs ids that support an insight: at most ten, in order.
pub fn evidence<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = ids.map(str::to_string).collect();
    out.sort();
    out.dedup();
    out.truncate(10);
    out
}

/// A session ended in trouble: interrupted, or its last verification failed.
pub fn troubled(session: &Session) -> bool {
    if session.outcome == forjen_contract::lab::Outcome::Interrupted {
        return true;
    }
    let last = session.steps.iter().rev().find_map(|step| match step {
        Step::Command { kind, failed, .. } if crate::collect::verifies(*kind) => Some(*failed),
        _ => None,
    });
    last.flatten() == Some(true)
}

fn totals(sessions: &[Session], runs: &[RunView]) -> Totals {
    let mut totals = Totals { sessions: sessions.len() as u32, runs: runs.len() as u32, ..Totals::default() };
    for session in sessions {
        totals.seconds += session.seconds();
        totals.tokens.add(&session.tokens());
        totals.tool_errors += session.tools.values().map(|t| t.errors).sum::<u32>();
        for step in &session.steps {
            if let Step::Command { kind, .. } = step {
                totals.commands += 1;
                totals.verifications += u32::from(crate::collect::verifies(*kind));
            }
        }
    }
    totals
}

fn usage(sessions: &[Session]) -> (Vec<Usage>, Vec<Usage>) {
    let mut models: BTreeMap<String, Usage> = BTreeMap::new();
    let mut skills: BTreeMap<(String, String), Usage> = BTreeMap::new();
    for session in sessions {
        let trouble = u32::from(troubled(session));
        for model in &session.models {
            let entry = models.entry(model.model.clone()).or_insert_with(|| Usage { name: model.model.clone(), ..Usage::default() });
            entry.sessions += 1;
            entry.tokens.add(&model.tokens);
            entry.troubled += trouble;
        }
        let invoked = session.skills();
        for (name, version) in &invoked {
            let key = (name.to_string(), version.to_string());
            let entry = skills.entry(key).or_insert_with(|| Usage { name: name.to_string(), version: version.to_string(), ..Usage::default() });
            entry.sessions += 1;
            entry.invocations += session.steps.iter().filter(|s| matches!(s, Step::Skill { name: n, .. } if n == name)).count() as u32;
            entry.tokens.add(&session.tokens());
            entry.troubled += trouble;
        }
        // What was there and not invoked is counted too: absence of use is shown, never hidden, and
        // never read as uselessness.
        for skill in &session.available {
            // An invocation as `plugin:name` is of the skill `name`.
            let as_invoked = invoked.iter().find(|(name, _)| name.rsplit(':').next() == Some(skill.name.as_str()));
            let (name, version) = as_invoked.map_or((skill.name.as_str(), skill.digest.as_str()), |(n, v)| (*n, *v));
            let entry = skills.entry((name.to_string(), version.to_string()));
            let entry = entry.or_insert_with(|| Usage { name: name.to_string(), version: version.to_string(), ..Usage::default() });
            entry.available += 1;
            entry.available_observed += u32::from(session.availability == Some(forjen_contract::lab::Availability::Observed));
            if entry.pack.is_empty() {
                entry.pack.clone_from(&skill.pack);
            }
        }
    }
    let ranked = |mut list: Vec<Usage>| {
        list.sort_by(|a, b| b.sessions.cmp(&a.sessions).then_with(|| a.name.cmp(&b.name)).then_with(|| a.version.cmp(&b.version)));
        list
    };
    (ranked(models.into_values().collect()), ranked(skills.into_values().collect()))
}

/// The report over the sessions and runs given. `forjen` is the version that made it.
/// Findings of one kind a report lists, the largest first: past these, a list is no longer read.
const PER_KIND: u32 = 10;

pub fn report(sessions: &[Session], runs: &[RunView], forjen: &str) -> LabReport {
    let (models, skills) = usage(sessions);
    let mut insights: Vec<Insight> = Vec::new();
    insights.extend(sessions::insights(sessions));
    insights.extend(runs::insights(runs));
    // Measures of different kinds are in different units: kinds keep the order of `NEXT` (what weighs on
    // the controls and the machine first), and within a kind the largest measure leads.
    let rank = |kind: &str| NEXT.iter().position(|(k, _)| *k == kind).unwrap_or(NEXT.len());
    insights.sort_by(|a, b| rank(&a.kind).cmp(&rank(&b.kind)).then_with(|| b.measure.total_cmp(&a.measure)).then_with(|| a.subject.cmp(&b.subject)));
    let mut listed: BTreeMap<String, u32> = BTreeMap::new();
    insights.retain(|i| {
        let n = listed.entry(i.kind.clone()).or_default();
        *n += 1;
        *n <= PER_KIND
    });
    let mut sources: BTreeMap<String, u32> = BTreeMap::new();
    for session in sessions {
        *sources.entry(session.source.clone()).or_default() += 1;
    }
    let moments = sessions.iter().flat_map(|s| [s.started, s.ended]).chain(runs.iter().map(|r| r.requested));
    let (from, to) = moments.fold((f64::MAX, 0.0_f64), |(lo, hi), at| (lo.min(at), hi.max(at)));
    let mut not_seen = Vec::new();
    if runs.is_empty() {
        not_seen.push(
            "no runs of the engine: waits in its queue, kills for memory the kernel confirmed and the reuse of evidence are not measured".into(),
        );
    }
    if sessions.is_empty() {
        not_seen.push("no agent sessions: models, skills, tokens and the steps of the work are not measured".into());
    }
    for (kind, n) in listed.iter().filter(|(_, n)| **n > PER_KIND) {
        not_seen.push(format!("{} smaller finding(s) of {kind} are not listed: the {PER_KIND} largest are", n - PER_KIND));
    }
    if sessions.iter().any(|s| s.truncated) {
        not_seen.push("some sessions were longer than the steps kept per session: their sequences are cut, their counts are whole".into());
    }
    LabReport {
        schema: forjen_contract::SCHEMA,
        forjen: forjen.into(),
        from: if from == f64::MAX { 0.0 } else { from },
        to,
        sources,
        totals: totals(sessions, runs),
        models,
        skills,
        insights,
        not_seen,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_lists_the_largest_findings_of_a_kind_and_counts_the_rest() {
        use forjen_contract::lab::ToolStat;
        let session = |id: &str| {
            let mut s = Session { id: id.into(), source: "t".into(), started: 0.0, ended: 1.0, ..Session::default() };
            for n in 0..12 {
                s.tools.insert(format!("tool{n:02}"), ToolStat { calls: 10, errors: 3 + n, seconds: 0.0 });
            }
            s
        };
        let found = report(&[session("t:a"), session("t:b")], &[], "test");
        let errors: Vec<&str> = found.insights.iter().filter(|i| i.kind == "tool-errors").map(|i| i.subject.as_str()).collect();
        assert_eq!(errors.len(), 10);
        assert_eq!(errors[0], "tool11", "the largest first");
        assert!(found.not_seen.iter().any(|n| n.starts_with("2 smaller finding(s) of tool-errors")), "{:?}", found.not_seen);
    }

    /// The lab looks for time to save, and it must never find it in the controls themselves.
    #[test]
    fn no_remedy_weakens_a_control() {
        let weakening =
            ["skip", "disable", "fewer test", "less test", "remove the check", "turn off", "lower the", "ignore", "--no-verify", "exclude"];
        for (kind, text) in NEXT {
            let lower = text.to_lowercase();
            for word in weakening {
                assert!(!lower.contains(word), "{kind}: {text:?} says {word:?}");
            }
        }
    }

    #[test]
    fn every_kind_of_insight_has_its_remedy() {
        let report = report(&sessions::tests::sample(), &runs::tests::sample(), "test");
        assert!(!report.insights.is_empty());
        for insight in &report.insights {
            assert!(!insight.next.is_empty(), "{} has no remedy", insight.kind);
        }
    }

    #[test]
    fn the_same_records_give_the_same_report() {
        let a = serde_json::to_string(&report(&sessions::tests::sample(), &runs::tests::sample(), "t")).unwrap();
        let b = serde_json::to_string(&report(&sessions::tests::sample(), &runs::tests::sample(), "t")).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn says_what_it_could_not_see() {
        let empty = report(&[], &[], "t");
        assert_eq!(empty.not_seen.len(), 2);
        assert_eq!((empty.from, empty.to), (0.0, 0.0));
    }
}
