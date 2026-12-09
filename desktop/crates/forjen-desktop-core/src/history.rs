//! The history of runs of one machine, kept in memory and merged as new readings arrive: a snapshot's
//! open and recent runs update it without loading the whole history again.

use std::collections::HashMap;
use std::sync::Arc;

use crate::model::run::{Outcome, Provenance, Run};

#[derive(Default, Clone, Debug)]
pub struct History {
    runs: Vec<Arc<Run>>,
    index: HashMap<String, usize>,
    /// Bumped on every change, so a screen knows when to rebuild its rows.
    revision: u64,
}

/// What the Executions screen filters by.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub text: String,
    pub outcome: Option<Outcome>,
    pub provenance: Option<Provenance>,
    pub repo: Option<String>,
}

impl Filter {
    fn matches(&self, run: &Run) -> bool {
        if self.outcome.is_some_and(|o| o != run.outcome()) || self.provenance.is_some_and(|p| p != run.provenance) {
            return false;
        }
        if self.repo.as_ref().is_some_and(|repo| *repo != run.code.repo) {
            return false;
        }
        let needle = self.text.trim().to_lowercase();
        needle.is_empty() || haystack(run).contains(&needle)
    }
}

fn haystack(run: &Run) -> String {
    let labels: Vec<&str> = run.requester.labels.values().map(String::as_str).collect();
    [
        run.id.as_str(),
        &run.label,
        &run.check,
        &run.code.repo,
        &run.code.branch,
        &run.requester.name,
        run.state_text(),
        run.class_text().unwrap_or(""),
        &labels.join(" "),
    ]
    .join(" ")
    .to_lowercase()
}

impl History {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn len(&self) -> usize {
        self.runs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&Run> {
        self.index.get(id).map(|&i| self.runs[i].as_ref())
    }

    /// Newest first. Shared, so a screen can hold its rows without copying them.
    pub fn runs(&self) -> &[Arc<Run>] {
        &self.runs
    }

    /// Replaces everything with a full reading.
    pub fn replace(&mut self, runs: Vec<Run>) {
        self.runs = runs.into_iter().map(Arc::new).collect();
        self.reorder();
    }

    /// Adds or updates the runs given; returns whether anything changed.
    pub fn merge(&mut self, runs: &[Run]) -> bool {
        let mut changed = false;
        let mut added = false;
        for run in runs {
            match self.index.get(&run.id) {
                Some(&i) if *self.runs[i] == *run => {}
                Some(&i) => {
                    self.runs[i] = Arc::new(run.clone());
                    changed = true;
                }
                None => {
                    self.runs.push(Arc::new(run.clone()));
                    added = true;
                }
            }
        }
        if added {
            self.reorder();
        } else if changed {
            self.revision += 1;
        }
        changed || added
    }

    /// Newest first, by when they were asked for.
    fn reorder(&mut self) {
        self.runs.sort_by(|a, b| b.requested.total_cmp(&a.requested).then_with(|| a.id.cmp(&b.id)));
        self.index = self.runs.iter().enumerate().map(|(i, r)| (r.id.clone(), i)).collect();
        self.revision += 1;
    }

    /// The positions of the runs that pass the filter, newest first.
    pub fn select(&self, filter: &Filter) -> Vec<usize> {
        self.runs.iter().enumerate().filter(|(_, r)| filter.matches(r)).map(|(i, _)| i).collect()
    }

    /// Counts by outcome over the runs asked for since `since` (epoch seconds).
    pub fn outcomes_since(&self, since: f64) -> HashMap<Outcome, usize> {
        let mut counts = HashMap::new();
        for run in self.runs.iter().take_while(|r| r.requested >= since) {
            *counts.entry(run.outcome()).or_insert(0) += 1;
        }
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, requested: f64, state: &str) -> Run {
        serde_json::from_str(&format!(r#"{{"id":"{id}","state":"{state}","requested":{requested},"label":"test","code":{{"repo":"forjen"}}}}"#))
            .unwrap()
    }

    #[test]
    fn merging_updates_in_place_and_keeps_order() {
        let mut history = History::default();
        history.replace(vec![run("aaaa", 1.0, "passed"), run("bbbb", 2.0, "running")]);
        let first = history.revision();
        assert!(!history.merge(&[run("bbbb", 2.0, "running")]), "an identical reading changes nothing");
        assert_eq!(history.revision(), first);
        assert!(history.merge(&[run("bbbb", 2.0, "passed"), run("cccc", 3.0, "queued")]));
        let ids: Vec<&str> = history.runs().iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["cccc", "bbbb", "aaaa"]);
        assert_eq!(history.get("bbbb").unwrap().state_text(), "passed");
    }

    #[test]
    fn filters_combine_text_and_outcome() {
        let mut history = History::default();
        history.replace(vec![run("aaaa", 1.0, "passed"), run("bbbb", 2.0, "failed"), run("cccc", 3.0, "failed")]);
        let failed = Filter { outcome: Some(Outcome::Failed), ..Default::default() };
        assert_eq!(history.select(&failed).len(), 2);
        let text = Filter { text: "CCCC".into(), ..Default::default() };
        assert_eq!(history.select(&text), [0]);
        assert_eq!(history.outcomes_since(2.0).get(&Outcome::Failed), Some(&2));
    }

    #[test]
    fn selecting_from_a_large_history_is_fast() {
        let mut history = History::default();
        history.replace((0..20_000).map(|i| run(&format!("{i:08x}"), f64::from(i), if i % 7 == 0 { "failed" } else { "passed" })).collect());
        let started = std::time::Instant::now();
        let hits = history.select(&Filter { text: "fail".into(), ..Default::default() });
        assert_eq!(hits.len(), 20_000usize.div_ceil(7));
        assert!(started.elapsed() < std::time::Duration::from_millis(500), "{:?}", started.elapsed());
    }
}
