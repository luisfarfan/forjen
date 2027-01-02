//! The state of everything at a glance, judged only from what FORJEN reported: a machine that did not
//! answer is "unknown", not "fine".

use crate::i18n::{tr, trn};
use crate::trf;
use forjen_contract::run::FailureClass;

use crate::history::History;
use crate::model::run::{Named, Outcome};
use crate::model::snapshot::Snapshot;
use crate::request::Machine;
use crate::source::Source;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    Ok,
    Unknown,
    Attention,
    Critical,
}

/// Where an alert leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Machine(String),
    Run {
        machine: String,
        id: String,
    },
    Executions,
    /// The organization's repositories.
    Repositories,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub level: Level,
    pub machine: String,
    pub title: String,
    pub detail: String,
    pub target: Target,
}

/// The last day of the history, counted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Day {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub stopped: usize,
    pub not_run: usize,
    pub reused: usize,
    pub unknown: usize,
    pub oom: usize,
    pub machine_failures: usize,
    pub observed: usize,
    /// The history read reaches back past the window: the counts are whole. When false they are a floor.
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Overview {
    pub alerts: Vec<Alert>,
    pub day: Option<Day>,
}

fn alert(level: Level, machine: &str, title: impl Into<String>, detail: impl Into<String>, target: Target) -> Alert {
    Alert { level, machine: machine.to_owned(), title: title.into(), detail: detail.into(), target }
}

fn snapshot_alerts(name: &str, s: &Snapshot, now: f64) -> Vec<Alert> {
    let at = || Target::Machine(name.to_owned());
    let mut alerts = Vec::new();
    if s.host.pressure.is_some_and(|p| p > 0.0) {
        alerts.push(alert(
            Level::Critical,
            name,
            tr("Memory pressure"),
            tr("The machine reports critical memory pressure: new heavy work waits."),
            at(),
        ));
    }
    if s.host.memory_used_share().is_some_and(|u| u > 0.9) {
        alerts.push(alert(Level::Attention, name, tr("Memory almost full"), tr("Less than a tenth of the memory is available."), at()));
    }
    if s.is_paused(now) {
        alerts.push(alert(Level::Attention, name, tr("Queue paused"), tr("No new run is admitted until the pause ends."), at()));
    }
    for run in s.active.iter().filter(|r| r.state.known() == Some(forjen_contract::run::RunState::Orphaned)) {
        let target = Target::Run { machine: name.to_owned(), id: run.id.clone() };
        alerts.push(alert(
            Level::Critical,
            name,
            trf!("Orphaned run {name}", name = run.label),
            tr("Its supervisor is gone and its processes are still there."),
            target,
        ));
    }
    if s.pending_cleanup() > 0 {
        alerts.push(alert(
            Level::Attention,
            name,
            tr("Cleanup pending"),
            trn(
                s.pending_cleanup(),
                "{n} run left something that could not be removed or proven theirs.",
                "{n} runs left something that could not be removed or proven theirs.",
            ),
            at(),
        ));
    }
    if !s.queue.foreign.is_empty() {
        alerts.push(alert(
            Level::Attention,
            name,
            tr("Another FORJEN queue on this machine"),
            trn(
                s.queue.foreign.len(),
                "{n} run of another queue: admission does not count it.",
                "{n} runs of another queue: admission does not count them.",
            ),
            at(),
        ));
    }
    alerts
}

fn machine_alerts(name: &str, source: &Source<Snapshot>, now: f64) -> Vec<Alert> {
    let mut alerts = Vec::new();
    let Some(s) = source.value() else {
        if let Some(problem) = source.problem() {
            // FORJEN gives no reason apart from its words: a machine that is off and a program that is
            // missing here look the same, so the title says only what is known and the words follow.
            let (title, detail) = if name == Machine::Local.name() {
                (tr("FORJEN does not answer on this machine").to_owned(), problem.message())
            } else {
                (
                    trf!("FORJEN could not read {name}", name = name),
                    trf!("Its runs and its load are unknown. FORJEN said: {message}", message = problem.message()),
                )
            };
            alerts.push(alert(Level::Attention, name, title, detail, Target::Machine(name.to_owned())));
        }
        return alerts;
    };
    if let Some(problem) = source.problem() {
        let title = trf!("{name}: showing an older reading", name = name);
        alerts.push(alert(Level::Attention, name, title, problem.message(), Target::Machine(name.to_owned())));
    }
    alerts.extend(snapshot_alerts(name, s, now));
    alerts
}

/// Counts the last day of a history.
pub fn day(history: &History, now: f64) -> Day {
    let mut d = Day::default();
    for run in history.runs().iter().take_while(|r| r.requested >= now - 86_400.0) {
        d.total += 1;
        match run.outcome() {
            Outcome::Passed => d.passed += 1,
            Outcome::Failed => d.failed += 1,
            Outcome::Stopped => d.stopped += 1,
            Outcome::NotRun => d.not_run += 1,
            Outcome::Reused => d.reused += 1,
            Outcome::Unknown => d.unknown += 1,
            Outcome::Waiting | Outcome::Active => {}
        }
        d.oom += usize::from(run.class.as_ref() == Some(&Named::Known(FailureClass::OomConfirmed)));
        d.machine_failures += usize::from(run.machine_failure());
        d.observed += usize::from(run.provenance == crate::model::run::Provenance::Observed);
    }
    // Only a run older than the window proves that none in it was left out of the reading.
    d.complete = d.total < history.len();
    d
}

/// Judges everything. `local_history` is `None` while the history is not loaded: no count is shown then.
pub fn assess(machines: &[(String, &Source<Snapshot>)], local_history: Option<&History>, now: f64) -> Overview {
    let mut alerts: Vec<Alert> = machines.iter().flat_map(|(name, source)| machine_alerts(name, source, now)).collect();
    let day = local_history.map(|h| day(h, now));
    if let Some(d) = &day {
        if d.oom > 0 {
            alerts.push(alert(
                Level::Critical,
                "local",
                trn(d.oom, "{n} run ran out of memory in the last 24 hours", "{n} runs ran out of memory in the last 24 hours"),
                tr("The system ended them: they say nothing about the code."),
                Target::Executions,
            ));
        }
        let other = d.machine_failures.saturating_sub(d.oom);
        if other > 0 {
            alerts.push(alert(
                Level::Attention,
                "local",
                trn(
                    other,
                    "{n} run failed because of the machine in the last 24 hours",
                    "{n} runs failed because of the machine in the last 24 hours",
                ),
                tr("The code was not the cause: they are worth running again."),
                Target::Executions,
            ));
        }
    }
    alerts.sort_by_key(|a| std::cmp::Reverse(a.level));
    Overview { alerts, day }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_that_ends_inside_the_day_is_a_floor() {
        let now = 1_000_000.0;
        let run = |id: &str, at: f64| -> crate::model::run::Run {
            serde_json::from_value(serde_json::json!({"id": id, "state": "passed", "requested": at})).unwrap()
        };
        let mut h = History::default();
        h.replace(vec![run("a", now - 10.0), run("b", now - 20.0)]);
        assert!(!day(&h, now).complete);
        h.replace(vec![run("a", now - 10.0), run("b", now - 100_000.0)]);
        let d = day(&h, now);
        assert!(d.complete);
        assert_eq!(d.total, 1);
    }
    use crate::source::Problem;
    use std::time::SystemTime;

    fn snapshot(json: &str) -> Source<Snapshot> {
        let mut source = Source::default();
        source.settle(Ok(serde_json::from_str(json).unwrap()), SystemTime::now());
        source
    }

    #[test]
    fn a_machine_that_could_not_be_read_is_said_with_forjen_s_words_and_no_guess() {
        let mut down = Source::default();
        let message = "forjen: machine `builder`: cannot start vmctl: No such file or directory (os error 2)";
        down.settle(Err(Problem::Refused { code: Some(126), message: message.into() }), SystemTime::now());
        let o = assess(&[("builder".into(), &down)], None, 100.0);
        assert_eq!(o.alerts.len(), 1);
        assert_eq!(o.alerts[0].title, "FORJEN could not read builder", "it is not said that the machine does not answer");
        assert!(o.alerts[0].detail.contains(message), "{}", o.alerts[0].detail);
        assert_eq!(o.day, None);
    }

    #[test]
    fn pressure_and_orphans_are_critical() {
        let s = snapshot(r#"{"host":{"pressure":1.0,"total_mb":100,"available_mb":50},"active":[{"id":"abcd","state":"orphaned","label":"x"}]}"#);
        let o = assess(&[("local".into(), &s)], None, 100.0);
        assert_eq!(o.alerts.iter().filter(|a| a.level == Level::Critical).count(), 2);
    }

    #[test]
    fn a_quiet_machine_is_ok() {
        let s = snapshot(r#"{"ledger":true,"host":{"total_mb":100,"available_mb":60},"capacity":{"slots_total":2}}"#);
        let mut history = History::default();
        history.replace(vec![serde_json::from_str(r#"{"id":"abcd","state":"passed","requested":99}"#).unwrap()]);
        let o = assess(&[("local".into(), &s)], Some(&history), 100.0);
        assert_eq!(o.alerts, vec![]);
        assert_eq!(o.day.unwrap().passed, 1);
    }
}
