//! Structural duplication from the statement windows of the analyzer.
//!
//! Two places share a clone when they share a window hash; overlapping windows of the same pair of places
//! are merged into one region.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::analysis::Analysis;

use crate::change::Change;

pub type Snapshot = BTreeMap<String, Analysis>;

/// Path, first line, last line.
pub type Location = (String, u32, u32);

/// Window hash → its places (one per non-overlapping place).
pub fn index(analyses: &Snapshot, counted: &BTreeSet<String>) -> BTreeMap<String, Vec<Location>> {
    let mut out: BTreeMap<String, Vec<Location>> = BTreeMap::new();
    for path in counted {
        let Some(analysis) = analyses.get(path) else {
            continue;
        };
        for window in &analysis.windows {
            let places = out.entry(window.hash.clone()).or_default();
            if !places
                .iter()
                .any(|p| &p.0 == path && p.1 <= window.end && window.start <= p.2)
            {
                places.push((path.clone(), window.start, window.end));
            }
        }
    }
    out
}

/// Number of clone groups in a whole snapshot (for the diagnosis).
pub fn groups(idx: &BTreeMap<String, Vec<Location>>) -> Vec<(Location, Location)> {
    let mut pairs: BTreeMap<(String, String), Vec<(Location, Location)>> = BTreeMap::new();
    for places in idx.values().filter(|p| p.len() >= 2) {
        let mut ordered = places.clone();
        ordered.sort();
        let first = ordered[0].clone();
        for other in &ordered[1..] {
            pairs
                .entry((first.0.clone(), other.0.clone()))
                .or_default()
                .push((first.clone(), other.clone()));
        }
    }
    let mut merged: Vec<(Location, Location)> = Vec::new();
    for (_, mut windows) in pairs {
        windows.sort();
        let start = merged.len();
        for (a, b) in windows {
            match merged[start..].last_mut() {
                Some(previous) if previous.0.2 + 1 >= a.1 && previous.1.2 + 1 >= b.1 => {
                    previous.0.2 = previous.0.2.max(a.2);
                    previous.1.2 = previous.1.2.max(b.2);
                }
                _ => merged.push((a, b)),
            }
        }
    }
    merged.sort_by_key(|(a, _)| std::cmp::Reverse(a.2 - a.1));
    merged
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clone {
    pub path: String,
    pub line: u32,
    pub end: u32,
    pub other: String,
    pub other_line: u32,
    pub other_end: u32,
}

/// Clones a change adds: a window on edited lines whose hash now has more places than at the base.
pub fn new_clones(
    head: &Snapshot,
    base: &Snapshot,
    change: &Change,
    counted: &BTreeSet<String>,
    base_counted: &BTreeSet<String>,
) -> Vec<Clone> {
    let head_idx = index(head, counted);
    let base_idx = index(base, base_counted);
    let mut found: BTreeMap<(String, String), Clone> = BTreeMap::new();
    for path in change.touched() {
        if !counted.contains(&path) {
            continue;
        }
        let Some(analysis) = head.get(&path) else {
            continue;
        };
        for window in &analysis.windows {
            if !change.edits(&path, window.start, window.end) {
                continue;
            }
            let places = head_idx.get(&window.hash).map_or(&[][..], Vec::as_slice);
            if places.len() < 2 || places.len() <= base_idx.get(&window.hash).map_or(0, Vec::len) {
                continue;
            }
            let mut others: Vec<&Location> = places
                .iter()
                .filter(|p| !(p.0 == path && p.1 == window.start))
                .collect();
            others.sort_by_key(|p| (p.0 == path, (*p).clone()));
            let Some(other) = others.first() else {
                continue;
            };
            let mut key = (path.clone(), other.0.clone());
            match found.get_mut(&key) {
                Some(hit) if hit.end + 1 >= window.start => {
                    hit.end = hit.end.max(window.end);
                    hit.other_end = hit.other_end.max(other.2);
                    continue;
                }
                Some(_) => key = (path.clone(), format!("{}:{}", other.0, window.start)),
                None => {}
            }
            found.insert(
                key,
                Clone {
                    path: path.clone(),
                    line: window.start,
                    end: window.end,
                    other: other.0.clone(),
                    other_line: other.1,
                    other_end: other.2,
                },
            );
        }
    }
    let mut out: Vec<Clone> = found.into_values().collect();
    out.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    out
}
