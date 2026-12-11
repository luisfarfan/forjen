//! The history of runs of one machine, kept in memory and merged as new readings arrive: a snapshot's
//! open and recent runs update it without loading the whole history again.

use std::collections::HashMap;
use std::sync::Arc;

use crate::model::run::{Outcome, Provenance, Run};

#[derive(Default, Clone, Debug)]
pub struct History {
    runs: Vec<Arc<Run>>,
    /// Each run by identifier. Positions are found by binary search on the order, so inserting a run
    /// never renumbers the others.
    index: HashMap<String, Arc<Run>>,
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
    /// Only runs of these repositories (by name): an organization's. `None` keeps every repository.
    pub repos: Option<std::collections::BTreeSet<String>>,
}

impl Filter {
    fn matches(&self, run: &Run) -> bool {
        if self.outcome.is_some_and(|o| o != run.outcome()) || self.provenance.is_some_and(|p| p != run.provenance) {
            return false;
        }
        if self.repo.as_ref().is_some_and(|repo| *repo != run.code.repo) {
            return false;
        }
        if self.repos.as_ref().is_some_and(|repos| !repos.contains(&run.code.repo)) {
            return false;
        }
        let needle = self.text.trim().to_lowercase();
        needle.is_empty() || mentions(run, &needle)
    }
}

/// Whether `haystack` contains `needle` (already lowercase), ignoring case, without allocating for the
/// usual ASCII text.
fn contains_ci(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        let (h, n) = (haystack.as_bytes(), needle.as_bytes());
        return h.len() >= n.len() && h.windows(n.len()).any(|w| w.iter().zip(n).all(|(a, b)| a.to_ascii_lowercase() == *b));
    }
    haystack.to_lowercase().contains(needle)
}

/// Whether any of the run's searchable fields mentions `needle` (lowercase).
fn mentions(run: &Run, needle: &str) -> bool {
    let fields = [
        run.id.as_str(),
        &run.label,
        &run.check,
        &run.code.repo,
        &run.code.branch,
        &run.requester.name,
        run.state_text(),
        run.class_text().unwrap_or(""),
    ];
    fields.iter().any(|f| contains_ci(f, needle)) || run.requester.labels.values().any(|v| contains_ci(v, needle))
}

/// The order of a history: newest asked first, then by identifier (as `runs list` orders them).
fn before(a: &Run, b: &Run) -> std::cmp::Ordering {
    b.requested.total_cmp(&a.requested).then_with(|| a.id.cmp(&b.id))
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
        self.index.get(id).map(Arc::as_ref)
    }

    /// Where a run held is in the order (by its request time and identifier).
    fn position(&self, held: &Run) -> Option<usize> {
        let at = self.runs.partition_point(|r| before(r, held).is_lt());
        (at < self.runs.len() && self.runs[at].id == held.id).then_some(at)
    }

    /// Puts `run` where `old` is.
    fn replace_at(&mut self, old: &Run, run: Run) {
        let run = Arc::new(run);
        if let Some(i) = self.position(old) {
            self.runs[i] = run.clone();
        }
        self.index.insert(run.id.clone(), run);
    }

    fn insert_sorted(&mut self, run: Run) {
        let at = self.runs.partition_point(|held| before(held, &run).is_lt());
        let run = Arc::new(run);
        self.runs.insert(at, run.clone());
        self.index.insert(run.id.clone(), run);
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

    /// Adds an older page (`runs list --cursor`): its runs go after the ones held, a run already held is
    /// updated in place. Returns how many were new.
    pub fn append_page(&mut self, runs: Vec<Run>) -> usize {
        let mut fresh = Vec::new();
        for run in runs {
            match self.index.get(&run.id).cloned() {
                Some(old) if old.requested == run.requested => self.replace_at(&old, run),
                Some(_) => fresh.push(run), // moved: put back in order below
                None => fresh.push(run),
            }
        }
        let added = fresh.iter().filter(|r| !self.index.contains_key(&r.id)).count();
        let ordered = self.runs.last().zip(fresh.first()).is_none_or(|(last, first)| before(last, first).is_lt())
            && fresh.windows(2).all(|w| before(&w[0], &w[1]).is_lt())
            && fresh.iter().all(|r| !self.index.contains_key(&r.id));
        if ordered {
            for run in fresh {
                let run = Arc::new(run);
                self.index.insert(run.id.clone(), run.clone());
                self.runs.push(run);
            }
            self.revision += 1;
        } else {
            for run in fresh {
                if let Some(old) = self.index.get(&run.id).cloned()
                    && let Some(i) = self.position(&old)
                {
                    self.runs.remove(i);
                }
                self.insert_sorted(run);
            }
            self.revision += 1;
        }
        added
    }

    /// Keeps at most `most` runs, the newest. Returns how many were let go.
    pub fn truncate(&mut self, most: usize) -> usize {
        if self.runs.len() <= most {
            return 0;
        }
        let gone: Vec<Arc<Run>> = self.runs.split_off(most);
        for run in &gone {
            self.index.remove(&run.id);
        }
        self.revision += 1;
        gone.len()
    }

    /// Adds or updates the runs given; returns whether anything changed. A run new to the history (a
    /// snapshot's newest) is put in its place by binary search: nothing held is sorted or renumbered.
    pub fn merge(&mut self, runs: &[Run]) -> bool {
        let mut changed = false;
        for run in runs {
            match self.index.get(&run.id).cloned() {
                Some(old) if *old == *run => {}
                Some(old) if old.requested == run.requested => {
                    self.replace_at(&old, run.clone());
                    changed = true;
                }
                Some(old) => {
                    if let Some(i) = self.position(&old) {
                        self.runs.remove(i);
                    }
                    self.insert_sorted(run.clone());
                    changed = true;
                }
                None => {
                    self.insert_sorted(run.clone());
                    changed = true;
                }
            }
        }
        if changed {
            self.revision += 1;
        }
        changed
    }

    /// Newest first, by when they were asked for.
    fn reorder(&mut self) {
        self.runs.sort_by(|a, b| before(a, b));
        self.runs.dedup_by(|a, b| a.id == b.id);
        self.index = self.runs.iter().map(|r| (r.id.clone(), r.clone())).collect();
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
        let none_of_them = Filter { repos: Some(["elsewhere".to_owned()].into()), ..Default::default() };
        assert!(history.select(&none_of_them).is_empty(), "an organization's view leaves out the runs of other repositories");
        let ours = Filter { repos: Some(["forjen".to_owned()].into()), ..Default::default() };
        assert_eq!(history.select(&ours).len(), 3);
    }

    #[test]
    fn older_pages_follow_and_a_snapshot_s_runs_take_their_place() {
        let mut history = History::default();
        history.replace(vec![run("dddd", 4.0, "passed"), run("cccc", 3.0, "passed")]);
        assert_eq!(history.append_page(vec![run("cccc", 3.0, "failed"), run("bbbb", 2.0, "passed"), run("aaaa", 1.0, "passed")]), 2);
        assert!(history.merge(&[run("eeee", 5.0, "running"), run("bbbc", 2.5, "queued")]));
        let ids: Vec<&str> = history.runs().iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["eeee", "dddd", "cccc", "bbbc", "bbbb", "aaaa"]);
        assert_eq!(history.get("cccc").unwrap().state_text(), "failed");
        assert_eq!(history.get("aaaa").unwrap().id, "aaaa", "the index follows every insertion");
        assert_eq!(history.truncate(4), 2);
        assert!(history.get("aaaa").is_none() && history.get("bbbc").is_some());
    }

    #[test]
    fn a_large_history_takes_new_runs_and_pages_quickly() {
        let mut history = History::default();
        history.replace((0..200_000).map(|i| run(&format!("{:08x}", 1_000_000 - i), f64::from(1_000_000 - i), "passed")).collect());
        let started = std::time::Instant::now();
        for i in 0..50 {
            history.merge(&[run(&format!("f{i:07x}"), 2_000_000.0 + f64::from(i), "running")]);
        }
        let page: Vec<Run> = (0..5_000).map(|i| run(&format!("{i:08x}"), f64::from(500 - i % 500) - 1_000.0 - f64::from(i), "passed")).collect();
        history.append_page(page);
        assert!(started.elapsed() < std::time::Duration::from_millis(400), "{:?}", started.elapsed());
        assert_eq!(history.len(), 205_050);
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
