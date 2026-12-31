//! Projections for the Performance Lab, from `perf-report` and the run history: groups filtered and
//! ranked, the bottlenecks they show, and how a day compares with the others. A figure from too few runs
//! is marked as such, never ranked as if it were known.

use crate::i18n::tr;
use crate::model::lab::Group;
use crate::model::run::{Outcome, Run};

/// Fewer runs than this and a percentile says little: it is shown, marked, and not ranked.
pub const MIN_RUNS: u32 = 5;

/// What to rank groups by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rank {
    QueueP95,
    RunP95,
    Failures,
    Memory,
    Runs,
}

impl Rank {
    pub const ALL: [Rank; 5] = [Rank::QueueP95, Rank::RunP95, Rank::Failures, Rank::Memory, Rank::Runs];

    pub fn label(self) -> &'static str {
        match self {
            Rank::QueueP95 => tr("Waiting (p95)"),
            Rank::RunP95 => tr("Running (p95)"),
            Rank::Failures => tr("Failures"),
            Rank::Memory => tr("Peak memory"),
            Rank::Runs => tr("Runs"),
        }
    }

    fn value(self, g: &Group) -> Option<f64> {
        match self {
            Rank::QueueP95 => g.queue_p95,
            Rank::RunP95 => g.run_p95,
            Rank::Failures => (g.runs > 0).then(|| f64::from(g.failed + g.oom + g.timed_out) / f64::from(g.runs)),
            Rank::Memory => g.peak_rss_mb.map(|m| m as f64),
            Rank::Runs => Some(f64::from(g.runs)),
        }
    }
}

/// Whether a group has enough runs for its percentiles to mean something.
pub fn enough(g: &Group) -> bool {
    g.runs >= MIN_RUNS
}

/// The groups whose key contains `text` (case ignored), ranked by `rank`: groups with enough runs and a
/// known value first, highest first; then the ones with too few runs; then the unknown.
pub fn ranked<'a>(groups: &'a [Group], text: &str, rank: Rank) -> Vec<&'a Group> {
    let needle = text.trim().to_lowercase();
    let mut list: Vec<&Group> = groups.iter().filter(|g| needle.is_empty() || g.key.to_lowercase().contains(&needle)).collect();
    list.sort_by(|a, b| {
        let key = |g: &Group| (rank.value(g).is_some(), enough(g) || rank == Rank::Runs);
        key(b).cmp(&key(a)).then_with(|| rank.value(b).unwrap_or(0.0).total_cmp(&rank.value(a).unwrap_or(0.0)))
    });
    list
}

/// One day of a machine's history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Day {
    /// Days before today (0 is the last 24 hours).
    pub ago: u32,
    pub runs: u32,
    pub failed: u32,
    pub median_run: Option<f64>,
    pub median_queue: Option<f64>,
    /// Whether the history read covers the whole day. A day it does not cover is unknown: its count is
    /// what was read of it, never a total.
    pub read: bool,
}

impl Day {
    pub fn enough(&self) -> bool {
        self.read && self.runs >= MIN_RUNS
    }

    pub fn failure_share(&self) -> Option<f64> {
        (self.runs > 0).then(|| f64::from(self.failed) / f64::from(self.runs))
    }
}

fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) { (values[mid - 1] + values[mid]) / 2.0 } else { values[mid] })
}

/// The last `days` days of `runs` (newest first, as a history holds them), one bucket per 24 hours back
/// from `now`. Only finished, supervised runs count toward times; every run counts toward the total.
/// `complete`: the history read holds every run there is; else a day older than its oldest run read is
/// not read (`Day::read`).
pub fn daily(runs: &[std::sync::Arc<Run>], days: u32, now: f64, complete: bool) -> Vec<Day> {
    let oldest = runs.last().map_or(now, |r| r.requested);
    let read = |ago: u32| complete || oldest <= now - f64::from(ago + 1) * 86_400.0;
    let mut buckets: Vec<(Day, Vec<f64>, Vec<f64>)> =
        (0..days).map(|ago| (Day { ago, read: read(ago), ..Day::default() }, Vec::new(), Vec::new())).collect();
    for run in runs {
        let age = now - run.requested;
        if age < 0.0 {
            continue;
        }
        let ago = (age / 86_400.0) as u32;
        if ago >= days {
            break; // newest first: everything after is older
        }
        let (day, run_times, queue_times) = &mut buckets[ago as usize];
        day.runs += 1;
        if matches!(run.outcome(), Outcome::Failed) {
            day.failed += 1;
        }
        if run.ended.is_some() && run.provenance == crate::model::run::Provenance::Supervised {
            run_times.push(run.run_seconds);
            queue_times.push(run.queue_seconds);
        }
    }
    buckets
        .into_iter()
        .map(|(mut day, mut r, mut q)| {
            day.median_run = median(&mut r);
            day.median_queue = median(&mut q);
            day
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn group(key: &str, runs: u32, queue_p95: Option<f64>) -> Group {
        Group { key: key.into(), runs, queue_p95, ..Group::default() }
    }

    #[test]
    fn groups_with_too_few_runs_are_never_ranked_above_the_known() {
        let groups = [group("a", 50, Some(10.0)), group("b", 2, Some(500.0)), group("c", 20, Some(30.0)), group("d", 9, None)];
        let keys: Vec<&str> = ranked(&groups, "", Rank::QueueP95).iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, ["c", "a", "b", "d"]);
        assert_eq!(ranked(&groups, "C", Rank::QueueP95).len(), 1);
    }

    fn run(requested: f64, state: &str, run_seconds: f64) -> Arc<Run> {
        Arc::new(
            serde_json::from_str(&format!(
                r#"{{"id":"aaaa","kind":"supervised","state":"{state}","requested":{requested},"ended":{},"run_seconds":{run_seconds},"queue_seconds":1}}"#,
                requested + run_seconds
            ))
            .unwrap(),
        )
    }

    #[test]
    fn days_count_runs_and_say_when_they_are_too_few() {
        let now = 10.0 * 86_400.0;
        let runs: Vec<_> = (0..6)
            .map(|i| run(now - 100.0 - f64::from(i), if i == 0 { "failed" } else { "passed" }, f64::from(i)))
            .chain([run(now - 86_400.0 - 5.0, "passed", 9.0)])
            .collect();
        let days = daily(&runs, 3, now, true);
        assert_eq!((days[0].runs, days[0].failed, days[0].enough()), (6, 1, true));
        assert_eq!(days[0].median_run, Some(2.5));
        assert_eq!((days[1].runs, days[1].enough()), (1, false));
        assert_eq!((days[2].runs, days[2].median_run), (0, None), "a day without runs is unknown, not zero");
    }

    #[test]
    fn a_day_the_history_read_does_not_cover_is_unknown_not_quiet() {
        let now = 10.0 * 86_400.0;
        let runs: Vec<_> = (0..6).map(|i| run(now - 100.0 - f64::from(i), "passed", 1.0)).collect();
        let days = daily(&runs, 3, now, false);
        assert!(!days[0].read, "the history read ends inside today: today's count is a floor");
        assert!(!days[1].read && !days[1].enough(), "yesterday was not read at all");
        assert!(daily(&runs, 3, now, true)[1].read, "a history read whole covers every day");
    }
}
