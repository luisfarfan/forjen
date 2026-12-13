//! What is being developed right now, and how far each change has come (`live-flow`), and what a
//! provider said of a pull request, a release, a deployment or a served revision (`delivery-observation`).
//!
//! `live-flow` is a graph of what FORJEN could read: sessions and agents, working trees, candidates,
//! verifications, integration, delivery. Nothing in it is inferred from closeness in time or from a name
//! that looks like another: an edge exists only where two records carry the same identifier, and says
//! which. What could not be read is in `sources` and `unknowns`, never drawn as absent.
//!
//! It is open: a reader ignores a field it does not know, so a newer FORJEN can say more to an older panel.
//! It is printed, never kept. It holds what `harness checkouts` and `runs list` already print (paths,
//! branches, commits) and never a prompt, a reply, a tool's input or the title of a conversation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `forjen lab live --json`; with `--follow`, one of these per line each time something changed.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
pub struct LiveFlow {
    pub schema: u32,
    pub forjen: String,
    /// The organization it was read for; empty when none was active.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub org: String,
    /// The machine whose sessions, working trees and runs these are.
    pub machine: String,
    /// Unix seconds it was read at, and since when ended work is included.
    pub at: f64,
    pub since: f64,
    pub nodes: Vec<LiveNode>,
    pub edges: Vec<LiveEdge>,
    /// Each place looked at, whether it could be read, and when it last said something.
    pub sources: Vec<LiveSource>,
    /// What these records cannot say, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknowns: Vec<String>,
}

impl LiveFlow {
    /// Whether two readings say the same, whenever each was made.
    pub fn says_the_same(&self, other: &LiveFlow) -> bool {
        (&self.org, &self.machine, &self.nodes, &self.edges, &self.sources, &self.unknowns)
            == (&other.org, &other.machine, &other.nodes, &other.edges, &other.sources, &other.unknowns)
    }
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum LiveKind {
    Repository,
    /// A change a planner is carrying (REIN), and its tasks.
    Change,
    Task,
    /// An agent's main conversation, and the agents it started.
    Session,
    Agent,
    /// A checkout: its branch, what it holds uncommitted, the commits made in it.
    Worktree,
    /// A commit offered for integration, as the organization's declared refs name it.
    Candidate,
    /// Executions of one verification on one commit or working tree, here or reported by CI.
    Verification,
    /// The branch changes integrate into, and the one releases are made from.
    Branch,
    Pull,
    Release,
    Deployment,
    /// The revision an environment was seen answering with.
    Served,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum LiveState {
    /// Work seen happening: a turn in progress, a run started.
    Active,
    /// Waiting its turn: a queue, a runner.
    Waiting,
    /// Stopped until a person or another system acts.
    Blocked,
    /// Open, with nothing under way: an agent that ended its turn, a working tree nobody is in.
    Idle,
    /// Ended, with no verdict of its own.
    Done,
    Passed,
    Failed,
    Cancelled,
    /// Said once, and since contradicted or too old to hold.
    Stale,
    /// Its record does not say. `why` does.
    #[default]
    Unknown,
}

/// Whether FORJEN holds a full passing verification (`forjen certified`) of what a node is at.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum LiveCertified {
    /// Of this exact tree, with nothing uncommitted on top.
    Exact,
    /// Of an earlier commit, or of this one without what is uncommitted.
    Outdated,
    /// None on record on this machine.
    None,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct LiveNode {
    /// Stable between readings: made of the kind and the identifier its source gives.
    pub id: String,
    pub kind: LiveKind,
    /// The repository it belongs to, as `nodes` names it; empty for what spans several.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repo: String,
    pub label: String,
    pub state: LiveState,
    /// What makes the state that one.
    pub why: String,
    /// Unix seconds it began, and of the last record about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    /// The commit it is at, has tried or delivered.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub commit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certified: Option<LiveCertified>,
    /// The commits made in a working tree, as its own reflog records them, the newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commits: Vec<LiveCommit>,
    /// What else its source says, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// Which of `sources` said it, and the identifier it has there.
    pub source: String,
    pub evidence: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct LiveCommit {
    pub commit: String,
    pub at: f64,
    /// Its first line.
    pub subject: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum LiveRelation {
    /// A session started an agent, an agent another, a change its tasks, a working tree another.
    Started,
    /// A session, an agent or a change works in a working tree.
    WorksIn,
    /// A working tree's commits were offered as a candidate or in a pull request.
    Offered,
    /// A run verified a working tree, a candidate or a commit.
    Verified,
    /// The commits are in the branch.
    Integrated,
    /// The branch, release or deployment carries the commit on.
    Delivered,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LiveEdge {
    pub from: String,
    pub to: String,
    pub relation: LiveRelation,
    /// The identifier both records carry, or what git answered: why this is known.
    pub basis: String,
    pub source: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct LiveSource {
    /// `claude-code`, `codex`, `git`, `ledger`, `rein`, `orca`, `delivery`.
    pub name: String,
    /// `read`, `absent` (this machine has none) or `unreadable`.
    pub state: String,
    /// Unix seconds of the newest thing it said; absent when it said nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newest: Option<f64>,
    pub detail: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum DeliveryKind {
    Pull,
    Release,
    Deployment,
    Served,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DeliveryState {
    Open,
    Merged,
    Closed,
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    /// A deployment another one replaced.
    Superseded,
    /// A release that exists, or a revision that was seen being served.
    Observed,
}

/// What a provider said of one pull request, release or deployment, or what an environment answered
/// when asked which revision it serves. `forjen lab observe` reads one per line; whoever asks the
/// provider writes them, so FORJEN reaches no network and holds no credential for it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DeliveryObservation {
    pub schema: u32,
    /// Who said it: `github`, `gitlab`, or an adopter's own name for its probe.
    pub source: String,
    /// Stable there: saying it again replaces what was said before.
    pub source_id: String,
    pub kind: DeliveryKind,
    /// The repository as its remote names it (`owner/name`, any depth of groups).
    pub repository: String,
    pub state: DeliveryState,
    /// A pull request's number, a release's tag, a deployment's identifier.
    pub name: String,
    /// The full commit: a pull request's head, what a release or deployment carries, what is served.
    pub commit: String,
    /// The commit a pull request was merged as.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub merge_commit: String,
    /// The branch a pull request goes to.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub environment: String,
    /// The digest of the artifact released, deployed or served.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub digest: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// Unix seconds it happened, and it was asked.
    pub at: f64,
    pub observed: f64,
}

impl DeliveryObservation {
    /// What identifies it across readings.
    pub fn key(&self) -> String {
        format!("{}:{}:{}", self.source, self.repository, self.source_id)
    }

    /// `Ok` when it can be kept: identifiers that are identifiers, an address that is one.
    pub fn check(&self) -> Result<(), String> {
        whole_commit("commit", &self.commit)?;
        if !self.merge_commit.is_empty() {
            whole_commit("merge_commit", &self.merge_commit)?;
        }
        for (name, text, required) in [
            ("source", &self.source, true),
            ("source_id", &self.source_id, true),
            ("repository", &self.repository, true),
            ("name", &self.name, true),
            ("target", &self.target, false),
            ("environment", &self.environment, matches!(self.kind, DeliveryKind::Deployment | DeliveryKind::Served)),
            ("digest", &self.digest, false),
            ("url", &self.url, false),
        ] {
            plain(name, text, required)?;
        }
        // What is refused is not repeated: it may be the very secret it is refused for.
        let host = self.url.strip_prefix("https://").map(|rest| rest.split(['/', '?', '#']).next().unwrap_or_default());
        if host.is_some_and(|host| host.contains('@')) {
            return Err("url carries a user or a password".into());
        }
        if !self.url.is_empty() && host.is_none_or(str::is_empty) {
            return Err("url is not an https address".into());
        }
        let seconds = |at: f64| at.is_finite() && at > 0.0;
        if seconds(self.at) && seconds(self.observed) { Ok(()) } else { Err("at and observed are Unix seconds".into()) }
    }
}

fn whole_commit(name: &str, sha: &str) -> Result<(), String> {
    let hex = matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if hex { Ok(()) } else { Err(format!("{name} is not a full commit id")) }
}

fn plain(name: &str, text: &str, required: bool) -> Result<(), String> {
    if text.is_empty() && required {
        return Err(format!("{name} is missing"));
    }
    if text.len() > 400 || text.chars().any(char::is_control) {
        return Err(format!("{name} is longer than 400 bytes or holds control characters"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull() -> DeliveryObservation {
        DeliveryObservation {
            schema: crate::SCHEMA,
            source: "github".into(),
            source_id: "pull/12".into(),
            kind: DeliveryKind::Pull,
            repository: "acme/api".into(),
            state: DeliveryState::Open,
            name: "12".into(),
            commit: "a".repeat(40),
            merge_commit: String::new(),
            target: "main".into(),
            environment: String::new(),
            digest: String::new(),
            url: "https://example.com/acme/api/pull/12".into(),
            at: 1.0,
            observed: 2.0,
        }
    }

    #[test]
    fn an_observation_is_kept_only_with_exact_identifiers() {
        assert_eq!(pull().check(), Ok(()));
        assert!(DeliveryObservation { commit: "abc1234".into(), ..pull() }.check().is_err(), "a short commit names nothing exactly");
        assert!(DeliveryObservation { merge_commit: "HEAD".into(), ..pull() }.check().is_err());
        assert!(DeliveryObservation { url: "javascript:x".into(), ..pull() }.check().is_err());
        assert!(DeliveryObservation { kind: DeliveryKind::Deployment, ..pull() }.check().is_err(), "a deployment names its environment");
        assert!(DeliveryObservation { at: f64::NAN, ..pull() }.check().is_err());
    }

    #[test]
    fn two_readings_that_differ_only_in_when_say_the_same() {
        let a = LiveFlow { at: 1.0, since: 0.0, ..LiveFlow::default() };
        assert!(a.says_the_same(&LiveFlow { at: 9.0, since: 3.0, ..LiveFlow::default() }));
        assert!(!a.says_the_same(&LiveFlow { unknowns: vec!["x".into()], ..LiveFlow::default() }));
    }
}
