//! The state of everything at a glance, judged only from what FORJEN reported: a machine that did not
//! answer is "unknown", not "fine".

use forjen_contract::run::FailureClass;

use crate::history::History;
use crate::model::run::{Named, Outcome};
use crate::model::snapshot::Snapshot;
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
    /// The organization's harness (Foundation).
    Harness,
    /// Certification (Assurance).
    Certification,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub level: Level,
    pub machine: String,
    pub title: String,
    pub detail: String,
    pub target: Target,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MachineHealth {
    pub name: String,
    pub level: Level,
    pub running: Option<usize>,
    pub waiting: Option<usize>,
    pub memory_used: Option<f64>,
    pub slots: Option<(u32, u32)>,
    pub paused: Option<bool>,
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
    pub level: Level,
    pub alerts: Vec<Alert>,
    pub machines: Vec<MachineHealth>,
    pub day: Option<Day>,
}

fn alert(level: Level, machine: &str, title: impl Into<String>, detail: impl Into<String>, target: Target) -> Alert {
    Alert { level, machine: machine.to_owned(), title: title.into(), detail: detail.into(), target }
}

fn snapshot_alerts(name: &str, s: &Snapshot, now: f64) -> Vec<Alert> {
    let at = || Target::Machine(name.to_owned());
    let mut alerts = Vec::new();
    if s.host.pressure.is_some_and(|p| p > 0.0) {
        alerts.push(alert(Level::Critical, name, "Memory pressure", "The machine reports critical memory pressure: new heavy work waits.", at()));
    }
    if s.host.memory_used_share().is_some_and(|u| u > 0.9) {
        alerts.push(alert(Level::Attention, name, "Memory almost full", "Less than a tenth of the memory is available.", at()));
    }
    if s.is_paused(now) {
        alerts.push(alert(Level::Attention, name, "Queue paused", "No new run is admitted until the pause ends.", at()));
    }
    for run in s.active.iter().filter(|r| r.state.known() == Some(forjen_contract::run::RunState::Orphaned)) {
        let target = Target::Run { machine: name.to_owned(), id: run.id.clone() };
        alerts.push(alert(
            Level::Critical,
            name,
            format!("Orphaned run {}", run.label),
            "Its supervisor is gone and its processes are still there.",
            target,
        ));
    }
    if s.pending_cleanup() > 0 {
        alerts.push(alert(
            Level::Attention,
            name,
            "Cleanup pending",
            format!("{} left something that could not be removed or proven theirs.", crate::fmt::counted(s.pending_cleanup(), "run")),
            at(),
        ));
    }
    if !s.queue.foreign.is_empty() {
        alerts.push(alert(
            Level::Attention,
            name,
            "Another FORJEN queue on this machine",
            format!("{} of another queue: admission does not count them.", crate::fmt::counted(s.queue.foreign.len(), "run")),
            at(),
        ));
    }
    alerts
}

fn machine_health(name: &str, source: &Source<Snapshot>, now: f64, alerts: &mut Vec<Alert>) -> MachineHealth {
    let Some(s) = source.value() else {
        let detail = source.problem().map(|p| p.message()).unwrap_or_else(|| "Not read yet.".into());
        if source.problem().is_some() {
            alerts.push(alert(Level::Attention, name, format!("No answer from {name}"), detail, Target::Machine(name.to_owned())));
        }
        return MachineHealth {
            name: name.to_owned(),
            level: Level::Unknown,
            running: None,
            waiting: None,
            memory_used: None,
            slots: None,
            paused: None,
        };
    };
    let mine = snapshot_alerts(name, s, now);
    let mut level = mine.iter().map(|a| a.level).max().unwrap_or(Level::Ok);
    if let Some(problem) = source.problem() {
        level = level.max(Level::Unknown);
        alerts.push(alert(Level::Attention, name, format!("{name}: showing an older reading"), problem.message(), Target::Machine(name.to_owned())));
    }
    alerts.extend(mine);
    MachineHealth {
        name: name.to_owned(),
        level,
        running: Some(s.running().count()),
        waiting: Some(s.waiting().count()),
        memory_used: s.host.memory_used_share(),
        slots: Some((s.capacity.slots_used, s.capacity.slots_total)),
        paused: Some(s.is_paused(now)),
    }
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
    let mut alerts = Vec::new();
    let healths: Vec<MachineHealth> = machines.iter().map(|(name, source)| machine_health(name, source, now, &mut alerts)).collect();
    let day = local_history.map(|h| day(h, now));
    if let Some(d) = &day {
        if d.oom > 0 {
            alerts.push(alert(
                Level::Critical,
                "local",
                format!("{} killed for memory in the last 24 h", crate::fmt::counted(d.oom, "run")),
                "The kernel reported killing them (class oom-confirmed).",
                Target::Executions,
            ));
        }
        let other = d.machine_failures.saturating_sub(d.oom);
        if other > 0 {
            alerts.push(alert(
                Level::Attention,
                "local",
                format!("{} in the last 24 h", crate::fmt::counted(other, "machine failure")),
                "Infrastructure, admission or an unexplained kill: worth retrying.",
                Target::Executions,
            ));
        }
    }
    alerts.sort_by_key(|a| std::cmp::Reverse(a.level));
    let level = healths.iter().map(|h| h.level).chain(alerts.iter().map(|a| a.level)).max().unwrap_or(Level::Unknown);
    Overview { level, alerts, machines: healths, day }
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
    fn a_machine_that_did_not_answer_is_unknown_not_fine() {
        let mut down = Source::default();
        down.settle(Err(Problem::Unreachable("ssh: timeout".into())), SystemTime::now());
        let o = assess(&[("legion".into(), &down)], None, 100.0);
        assert_eq!(o.machines[0].level, Level::Unknown);
        assert_eq!(o.machines[0].running, None);
        assert_eq!(o.alerts.len(), 1);
        assert_eq!(o.day, None);
    }

    #[test]
    fn pressure_and_orphans_are_critical() {
        let s = snapshot(r#"{"host":{"pressure":1.0,"total_mb":100,"available_mb":50},"active":[{"id":"abcd","state":"orphaned","label":"x"}]}"#);
        let o = assess(&[("local".into(), &s)], None, 100.0);
        assert_eq!(o.level, Level::Critical);
        assert_eq!(o.alerts.iter().filter(|a| a.level == Level::Critical).count(), 2);
    }

    #[test]
    fn a_quiet_machine_is_ok() {
        let s = snapshot(r#"{"ledger":true,"host":{"total_mb":100,"available_mb":60},"capacity":{"slots_total":2}}"#);
        let mut history = History::default();
        history.replace(vec![serde_json::from_str(r#"{"id":"abcd","state":"passed","requested":99}"#).unwrap()]);
        let o = assess(&[("local".into(), &s)], Some(&history), 100.0);
        assert_eq!(o.level, Level::Ok);
        assert_eq!(o.day.unwrap().passed, 1);
    }
}
