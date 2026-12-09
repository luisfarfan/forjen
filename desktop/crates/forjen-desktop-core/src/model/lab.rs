//! The documents of FORJEN's improvement lab (0.4.0: `lab-report`, `perf-report`, `fleet-report`,
//! `pack-lint`, `lab-proposal`). Read only when the installed binary lists their schemas. Every insight
//! says whether it was measured or only seen together with something: an association never reads as a
//! cause.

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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// Counted from the records: a fact about what happened.
    Measured,
    /// Two things seen together: where to look, never what caused what.
    Association,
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
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PackState {
    pub name: String,
    pub installed: String,
    pub locked: String,
    pub owner: String,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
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

#[derive(Deserialize, Clone, Debug, PartialEq)]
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
