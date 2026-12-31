//! The documents of FORJEN's improvement lab (0.4.0: `lab-report`, `perf-report`, `fleet-report`,
//! `pack-lint`, `lab-proposal`). Read only when the installed binary lists their schemas. Every insight
//! says whether it was measured or only seen together with something: an association never reads as a
//! cause.

use crate::i18n::tr;
use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Deserialize, Default, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    /// What was written and generated: every token but the cache reads, which are most of a long
    /// session's tokens and cost a fraction of the rest. The basis every token figure on screen uses.
    pub fn without_cache_reads(&self) -> u64 {
        self.input + self.output + self.cache_write
    }
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Totals {
    pub sessions: u32,
    pub runs: u32,
    pub commands: u32,
    pub verifications: u32,
    pub tool_errors: u32,
    pub seconds: f64,
    pub tokens: Tokens,
}

/// How the lab knows an insight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Basis {
    /// Counted from the records: a fact about what happened.
    Measured,
    /// Two things seen together: where to look, never what caused what.
    Association,
    #[default]
    Other,
}

impl<'de> Deserialize<'de> for Basis {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "measured" => Basis::Measured,
            "association" => Basis::Association,
            _ => Basis::Other,
        })
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Insight {
    pub kind: String,
    pub basis: Basis,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub measure: f64,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub next: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

/// Use of a skill or a model.
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Usage {
    pub name: String,
    pub version: String,
    /// For a skill: the pack it came from, when the lab knows it.
    pub pack: String,
    pub sessions: u32,
    pub invocations: u32,
    /// Sessions where it was available: available and not invoked is not thereby useless.
    pub available: u32,
    pub troubled: u32,
    pub tokens: Tokens,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct LabReport {
    #[serde(default)]
    pub forjen: String,
    #[serde(default)]
    pub from: f64,
    #[serde(default)]
    pub to: f64,
    #[serde(default)]
    pub sources: BTreeMap<String, u32>,
    #[serde(default)]
    pub totals: Totals,
    #[serde(default)]
    pub models: Vec<Usage>,
    #[serde(default)]
    pub skills: Vec<Usage>,
    #[serde(default)]
    pub insights: Vec<Insight>,
    /// What the report could not see, said rather than guessed.
    #[serde(default)]
    pub not_seen: Vec<String>,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Group {
    pub key: String,
    pub runs: u32,
    pub failed: u32,
    pub oom: u32,
    pub timed_out: u32,
    pub reused: u32,
    pub queue_p50: Option<f64>,
    pub queue_p95: Option<f64>,
    pub run_p50: Option<f64>,
    pub run_p95: Option<f64>,
    pub cpu_seconds: Option<f64>,
    pub peak_rss_mb: Option<u64>,
    pub min_host_available_mb: Option<u64>,
    pub pressure_seconds: Option<f64>,
    // 0.4.0: disk, temporary resources, clean-up and evidence reused.
    pub min_host_disk_free_mb: Option<u64>,
    pub resource_disk_mb: Option<u64>,
    pub resource_tmpfs_mb: Option<u64>,
    pub temp_dirs: Option<u32>,
    pub resources_pending: Option<u32>,
    pub cleaned: Option<u32>,
    pub cleanup_pending: Option<u32>,
    pub reused_seconds_saved: Option<f64>,
}

/// One repository and branch, with what machines, agents, REIN and CI did on it (`perf-report.correlated`).
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Correlation {
    pub repo: String,
    pub branch: String,
    pub worktrees: u32,
    pub runs: u32,
    pub failed: u32,
    pub reused: u32,
    pub reused_seconds_saved: Option<f64>,
    pub sessions: u32,
    pub session_seconds: Option<f64>,
    pub rebases: u32,
    pub rebase_seconds: Option<f64>,
    pub rein_runs: u32,
    pub rein_sessions: u32,
    pub ci_runs: u32,
    pub ci_failed: u32,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SessionGroup {
    pub key: String,
    pub sessions: u32,
    pub seconds: f64,
    pub tokens: u64,
    pub verifications: u32,
    pub rebases: u32,
    pub rebase_seconds: f64,
    pub oom: u32,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct PathStep {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub run: String,
    #[serde(default)]
    pub queue_seconds: f64,
    #[serde(default)]
    pub run_seconds: f64,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct CriticalPath {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub root: String,
    #[serde(default)]
    pub seconds: f64,
    #[serde(default)]
    pub queued: f64,
    #[serde(default)]
    pub steps: Vec<PathStep>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct PerfReport {
    #[serde(default)]
    pub from: f64,
    #[serde(default)]
    pub to: f64,
    #[serde(default)]
    pub machines: Vec<String>,
    #[serde(default)]
    pub runs: BTreeMap<String, Vec<Group>>,
    #[serde(default)]
    pub sessions: BTreeMap<String, Vec<SessionGroup>>,
    #[serde(default)]
    pub critical: Vec<CriticalPath>,
    #[serde(default)]
    pub correlated: Vec<Correlation>,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PackState {
    pub name: String,
    pub installed: String,
    pub locked: String,
    pub owner: String,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
pub struct FleetRepo {
    pub name: String,
    #[serde(default)]
    pub path: String,
    /// `current`, `drift` or `unable`.
    pub state: String,
    #[serde(default)]
    pub packs: Vec<PackState>,
    #[serde(default)]
    pub changes: Vec<String>,
    #[serde(default)]
    pub kept: Vec<String>,
    #[serde(default)]
    pub problems: Vec<String>,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
pub struct FleetReport {
    #[serde(default)]
    pub forjen: String,
    #[serde(default)]
    pub repos: Vec<FleetRepo>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct LintFinding {
    pub level: String,
    #[serde(default)]
    pub path: String,
    pub message: String,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct PackLint {
    pub pack: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub selected: serde_json::Value,
    #[serde(default)]
    pub findings: Vec<LintFinding>,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Author {
    pub kind: String,
    pub name: String,
}

/// A proposal to change a pack's skills. Its review is a person's, at a terminal: the desktop shows it
/// and never approves it (docs/lab.md).
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Proposal {
    pub id: String,
    pub pack: String,
    pub kind: String,
    pub state: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub author: Author,
    #[serde(default)]
    pub created: serde_json::Value,
    #[serde(default)]
    pub files: Vec<serde_json::Value>,
    #[serde(default)]
    pub removes: Vec<String>,
    /// The digest of the review, once a person reviewed it (empty before).
    #[serde(default)]
    pub review: String,
    #[serde(default)]
    pub publication: serde_json::Value,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub opportunity: Option<Opportunity>,
}

impl Proposal {
    /// What a person does next with it, in FORJEN's own order: evaluate, review (a person, at a terminal),
    /// publish. `None` once it is published or rejected.
    pub fn next_step(&self) -> Option<NextStep> {
        match self.state.as_str() {
            "draft" => Some(NextStep::Evaluate),
            "evaluated" => Some(NextStep::Review),
            "approved" => Some(NextStep::Publish),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextStep {
    Evaluate,
    Review,
    Publish,
}

/// A skill worth creating, changing, merging or retiring, by what the sessions show (`lab-opportunities`).
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Opportunity {
    pub kind: String,
    pub skills: Vec<String>,
    pub summary: String,
    pub basis: Basis,
    pub support: u32,
    pub evidence: Vec<String>,
    /// The entry as FORJEN printed it, given back to `lab propose --expect`.
    #[serde(skip)]
    pub printed: String,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Opportunities {
    pub pack: String,
    pub opportunities: Vec<Opportunity>,
    /// The sessions they name that FORJEN could place, by id (read apart: `lab export`).
    #[serde(skip)]
    pub seen: std::collections::BTreeMap<String, crate::discovery::Seen>,
}

/// `forjen lab experiment FILE --json` (`perf-experiment-result`). Too few runs is a verdict of its own.
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ExperimentResult {
    pub experiment: serde_json::Value,
    pub digest: String,
    pub verdict: String,
    /// The runs read, each side (a list since FORJEN 0.4.0's contract; it was read as text before).
    pub evidence: Vec<String>,
    pub p: Option<f64>,
    pub baseline_runs: u32,
    pub candidate_runs: u32,
    pub baseline_median: Option<f64>,
    pub candidate_median: Option<f64>,
    pub baseline_failed: u32,
    pub candidate_failed: u32,
    pub failure_p: Option<f64>,
    pub failure_verdict: String,
    pub confounders: Vec<String>,
}

impl ExperimentResult {
    pub fn name(&self) -> String {
        self.experiment.get("name").and_then(|v| v.as_str()).unwrap_or(tr("experiment")).to_owned()
    }

    pub fn metric(&self) -> String {
        self.experiment.get("metric").and_then(|v| v.as_str()).unwrap_or("").to_owned()
    }

    /// The metric as a person says it: "run time", not `run_seconds`.
    pub fn metric_label(&self) -> String {
        match self.metric().as_str() {
            "run_seconds" => tr("run time").to_owned(),
            "queue_seconds" => tr("time in queue").to_owned(),
            "" => tr("the metric").to_owned(),
            other => other.replace('_', " "),
        }
    }

    /// FORJEN said the runs were too few to say anything: never shown as "no difference".
    pub fn insufficient(&self) -> bool {
        self.verdict == "insufficient-evidence"
    }
}

/// One pack of the machine (`pack-catalog`, FORJEN 0.4.1).
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PackEntry {
    pub name: String,
    pub version: String,
    pub origin: String,
    pub description: String,
    pub owner: String,
    pub sha256: String,
    pub valid: bool,
    pub skills: Vec<String>,
    pub rules: Vec<String>,
    pub commands: Vec<String>,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PackCatalog {
    pub packs: Vec<PackEntry>,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PackVersion {
    pub version: String,
    pub sha256: String,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PackHistoryEntry {
    pub at: String,
    pub version: String,
    pub sha256: String,
    pub event: String,
    pub restorable: bool,
}

/// The versions of a pack kept here (`pack-history`, FORJEN 0.4.1).
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PackHistory {
    pub name: String,
    pub installed: PackVersion,
    pub entries: Vec<PackHistoryEntry>,
}

impl PackHistory {
    /// The versions a rollback could bring back: kept whole, and not the one installed.
    pub fn restorable(&self) -> Vec<&PackHistoryEntry> {
        let mut seen = std::collections::HashSet::new();
        self.entries.iter().filter(|e| e.restorable && e.sha256 != self.installed.sha256 && seen.insert(e.version.as_str())).collect()
    }
}

/// `forjen lab proposals --json`: a bare array in early 0.4.0 builds, `{"schema":1,"proposals":[…]}`
/// (schema `lab-proposal-list`) since. Both are read.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum ProposalList {
    Bare(Vec<Proposal>),
    Listed { proposals: Vec<Proposal> },
}

impl ProposalList {
    pub fn into_vec(self) -> Vec<Proposal> {
        match self {
            ProposalList::Bare(list) | ProposalList::Listed { proposals: list } => list,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposals_are_read_bare_or_listed() {
        let one = r#"{"id":"p1","pack":"core","kind":"modify","state":"proposed"}"#;
        let bare: ProposalList = serde_json::from_str(&format!("[{one}]")).unwrap();
        let listed: ProposalList = serde_json::from_str(&format!(r#"{{"schema":1,"proposals":[{one}]}}"#)).unwrap();
        assert_eq!(bare.into_vec(), listed.into_vec());
    }

    #[test]
    fn an_association_is_never_read_as_measured() {
        let i: Insight = serde_json::from_str(r#"{"kind":"skill-outcome","basis":"association","subject":"s"}"#).unwrap();
        assert_eq!(i.basis, Basis::Association);
        let j: Insight = serde_json::from_str(r#"{"kind":"oom","basis":"guess"}"#).unwrap();
        assert_eq!(j.basis, Basis::Other);
    }

    #[test]
    fn perf_groups_keep_unknown_figures_absent() {
        let g: Group = serde_json::from_str(r#"{"key":"m","runs":3,"queue_p50":null}"#).unwrap();
        assert_eq!((g.runs, g.queue_p50, g.peak_rss_mb), (3, None, None));
    }
}
