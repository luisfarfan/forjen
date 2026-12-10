//! An organization's lab documents that the contract crate this desktop builds against does not carry yet:
//! `bottleneck-report` (`forjen lab bottlenecks --json`) and `perf-experiment-list` (`forjen lab
//! experiments DIR --json`), from their JSON Schemas (`schemas/bottleneck-report.v1.json`,
//! `schemas/perf-experiment-list.v1.json`). Read tolerantly: a kind, a confidence or a status FORJEN adds
//! later is shown by its own word, never refused or guessed.

use serde::Deserialize;

use super::lab::ExperimentResult;

/// One place where verification time went, measured from the runs. Facts only: what a fix would cost and
/// what it could break are not in it.
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Bottleneck {
    /// Stable across reports: `<kind>:<repo>:<check>`.
    pub id: String,
    /// `slow`, `waiting`, `failing`, `flaky` or `repeated`.
    pub kind: String,
    pub repo: String,
    pub check: String,
    pub hours: f64,
    pub runs: u32,
    /// `low` (under 10 runs), `medium` (under 30) or `high`.
    pub confidence: String,
    /// FORJEN's order: hours weighted by confidence. The list comes in this order and is kept in it.
    pub score: f64,
    /// The measure, as FORJEN says it.
    pub measure: String,
    /// Some of the runs behind it (run ids), to check by hand.
    pub evidence: Vec<String>,
    /// Experiments of `--experiments DIR` that answer it.
    pub tried: Vec<Tried>,
}

/// An experiment already written down for a bottleneck.
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Tried {
    pub file: String,
    pub name: String,
    pub status: String,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct BottleneckReport {
    pub forjen: String,
    /// The window read, Unix seconds.
    pub from: f64,
    pub to: f64,
    /// Runs read in the window.
    pub runs: u32,
    pub bottlenecks: Vec<Bottleneck>,
    /// What the runs cannot say, and why.
    pub unknowns: Vec<String>,
}

/// What an experiment led to, as its file says (`[record]`).
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ExperimentRecord {
    /// `proposed`, `running`, `adopted`, `rejected` or `rolled-back`.
    pub status: String,
    pub owner: String,
    /// The bottleneck it answers (`Bottleneck::id`).
    pub opportunity: String,
    pub change: String,
    pub decision: String,
    pub rollback: String,
}

/// The runs after adoption, against the baseline.
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AfterResult {
    pub runs: u32,
    pub failed: u32,
    pub median: Option<f64>,
    pub p: Option<f64>,
    pub verdict: String,
    pub failure_verdict: String,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ListedExperiment {
    /// Relative to the directory read.
    pub file: String,
    pub result: ExperimentResult,
    pub record: Option<ExperimentRecord>,
    pub after: Option<AfterResult>,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ExperimentList {
    pub forjen: String,
    pub experiments: Vec<ListedExperiment>,
    /// Files that could not be read as an experiment, with why.
    pub problems: Vec<String>,
}
