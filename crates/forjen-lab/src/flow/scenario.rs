//! What N changes at once in one repository would spend on verification: as the records show it done
//! (each change its task gates and its own full gates), and with one full certification of the integrated
//! candidate. An estimate from measured medians, with the conditions under which it is as safe.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::flow::{Change, Gate, Scenario};

use super::round;
use crate::collect::rein::SHIP;
use crate::stats::quantile;

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    quantile(&values, 0.5)
}

fn ran(gate: &Gate) -> f64 {
    gate.slots.iter().filter(|s| s.ran()).map(|s| s.seconds).sum()
}

pub fn all(gates: &[&Gate], changes: &[Change], n: u32) -> Vec<Scenario> {
    let names: BTreeSet<&str> = changes.iter().map(|c| c.change.as_str()).collect();
    // Per repository, per change: seconds of its task gates, and the seconds of each of its full gates.
    let mut per: BTreeMap<&str, BTreeMap<&str, (f64, Vec<f64>)>> = BTreeMap::new();
    for gate in gates.iter().filter(|g| g.source == SHIP && names.contains(g.change.as_str())) {
        let entry = per.entry(gate.repo.as_str()).or_default().entry(gate.change.as_str()).or_default();
        match gate.kind.as_str() {
            "task" => entry.0 += ran(gate),
            "repo" if ran(gate) > 0.0 => entry.1.push(ran(gate)),
            _ => {}
        }
    }
    per.into_iter()
        .filter(|(_, changes)| changes.values().any(|(_, fulls)| !fulls.is_empty()))
        .map(|(repo, changes)| {
            let task = median(changes.values().map(|c| c.0).collect());
            let fulls = median(changes.values().map(|c| c.1.len() as f64).collect());
            let full = median(changes.values().flat_map(|c| c.1.iter().copied()).collect());
            let k = f64::from(n);
            let halving = (k.log2().ceil()).max(0.0);
            Scenario {
                repo: repo.into(),
                changes: n,
                sample: changes.len() as u32,
                task_seconds: round(task),
                full_gates: fulls,
                full_seconds: round(full),
                recorded_seconds: round(k * (task + fulls * full)),
                candidate_seconds: round(k * task + full),
                candidate_with_failure_seconds: round(k * task + full * (2.0 + halving)),
                conditions: vec![
                    "each task gate still runs what its task can reach (the selection the planner records)".into(),
                    "the integrated candidate is certified once, in full, on the exact commit that is merged".into(),
                    "a pass is reused only on the same commit, tree, policy and environment; anything else runs again".into(),
                    "a failing candidate is split in halves until the change at fault is found; it never merges unproven".into(),
                    "an estimate from medians of the window: real runs vary, and contention for the machine is not modelled".into(),
                ],
            }
        })
        .collect()
}
