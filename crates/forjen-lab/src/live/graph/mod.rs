//! The graph of what is being developed (`live-flow`), from the facts its sources gave. An edge is made
//! only on an identifier both records carry or on what git answered about two commits.

mod code;
mod delivery;
mod people;

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::flow::Change;
use forjen_contract::live::{DeliveryObservation, LiveCommit, LiveEdge, LiveFlow, LiveKind, LiveNode, LiveRelation, LiveSource, LiveState};
use forjen_contract::run::RunView;

use super::orca::OrcaTree;
use crate::collect::digest;

/// What was read, of the repositories asked for.
#[derive(Default)]
pub struct Facts {
    pub forjen: String,
    pub org: String,
    pub machine: String,
    pub now: f64,
    pub since: f64,
    pub repos: Vec<Repo>,
    pub sessions: Vec<Session>,
    pub changes: Vec<Planned>,
    /// The runs of the window, the newest first.
    pub runs: Vec<RunView>,
    pub deliveries: Vec<DeliveryObservation>,
    pub orca: Vec<OrcaTree>,
    pub sources: Vec<LiveSource>,
    pub unknowns: Vec<String>,
}

/// What git says of two commits of a repository: asked only where an edge depends on it.
pub trait Ancestry {
    /// Whether `commit` is in the history of `tip`; none when git cannot tell (a commit not here).
    fn contains(&self, repo: &str, tip: &str, commit: &str) -> Option<bool>;
    /// Whether every change `commit` brings is already in `tip` under other commits (a rebase, a
    /// cherry-pick), by patch identity.
    fn equivalent(&self, repo: &str, tip: &str, commit: &str) -> Option<bool>;
}

#[derive(Clone, Debug, Default)]
pub struct Repo {
    pub name: String,
    pub path: String,
    /// `owner/name`, as its remote names it; empty without one.
    pub remote: String,
    pub integration: Option<Tip>,
    pub production: Option<Tip>,
    /// Commits in the integration branch that are not in the production one.
    pub pending: Option<u32>,
    pub trees: Vec<Tree>,
    pub candidates: Vec<Candidate>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tip {
    pub name: String,
    pub commit: String,
    pub at: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub path: String,
    pub main: bool,
    pub branch: String,
    pub head: String,
    pub missing: bool,
    /// Paths changed and not committed; none when git could not say, or was not asked yet (`counting`).
    pub changes: Option<u32>,
    pub counting: bool,
    /// Commits of its branch that are not in the integration branch.
    pub ahead: Option<u32>,
    pub start: String,
    /// The commits made in it that it still holds, the newest first.
    pub made: Vec<LiveCommit>,
    pub touched: Option<f64>,
    /// Whether the commit it is at is certified, whatever is uncommitted on top; and one made before it.
    pub head_proven: bool,
    pub earlier_proven: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    #[default]
    Offered,
    Waiting,
    Turn,
    Rejected,
}

#[derive(Clone, Debug, Default)]
pub struct Candidate {
    /// The ref that offers it, and what is left of it once its pattern's fixed part is taken off.
    pub reference: String,
    pub name: String,
    pub commit: String,
    pub at: Option<f64>,
    pub stage: Stage,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    /// `claude-code`, `codex`.
    pub source: String,
    pub id: String,
    /// How the runs it asked for name it (`requester.session`).
    pub in_runs: String,
    pub cwd: String,
    /// The repository it was recorded in as it started, for one whose directory is gone.
    pub repo: String,
    /// `interactive`, `background`, `exec`…
    pub kind: String,
    pub model: String,
    pub state: LiveState,
    pub why: String,
    pub started: Option<f64>,
    pub at: Option<f64>,
    pub agents: Vec<Agent>,
    /// Agents it started beyond those listed.
    pub more_agents: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Agent {
    pub id: String,
    /// The agent that started it; empty when the session did.
    pub parent: String,
    pub role: String,
    pub model: String,
    /// Its own working tree, when it was given one.
    pub cwd: String,
    pub state: LiveState,
    pub why: String,
    pub started: Option<f64>,
    pub at: Option<f64>,
}

/// A change a planner carries, and what its state file does not say by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub change: Change,
    /// Whether the process that drives it still runs; none when it names none.
    pub driven: Option<bool>,
    /// When its state was last written.
    pub at: f64,
}

struct Graph<'a> {
    facts: &'a Facts,
    git: &'a dyn Ancestry,
    nodes: BTreeMap<String, LiveNode>,
    edges: BTreeSet<LiveEdge>,
    /// What each working tree's work is called in the branches: the last commit made there, and what a
    /// provider says it was merged as.
    landed: BTreeMap<String, Vec<String>>,
    /// What CI said of each commit offered, one state for each workflow.
    judged: BTreeMap<String, Vec<LiveState>>,
    /// The working trees, by a digest of their path: what planners' records are joined on.
    by_digest: BTreeMap<String, String>,
}

/// What `uncommitted` says of a working tree nobody counted yet: it is not known to be clean.
pub const COUNTING: &str = "counting";

/// A node with what every node has; the rest is filled in by whoever makes it.
fn node(kind: LiveKind, id: String, repo: &str, label: String, (state, why): (LiveState, String), (source, evidence): (&str, String)) -> LiveNode {
    LiveNode {
        id,
        kind,
        repo: repo.into(),
        label,
        state,
        why,
        started: None,
        at: None,
        commit: String::new(),
        certified: None,
        commits: Vec::new(),
        facts: BTreeMap::new(),
        url: String::new(),
        source: source.into(),
        evidence,
    }
}

pub(crate) fn short(commit: &str) -> &str {
    commit.get(..9).unwrap_or(commit)
}

fn tree_id(path: &str) -> String {
    format!("worktree:{path}")
}

impl Graph<'_> {
    fn add(&mut self, node: LiveNode) {
        self.nodes.insert(node.id.clone(), node);
    }

    fn join(&mut self, from: &str, to: &str, relation: LiveRelation, basis: String, source: &str) {
        if from != to && self.nodes.contains_key(from) && self.nodes.contains_key(to) {
            self.edges.insert(LiveEdge { from: from.into(), to: to.into(), relation, basis, source: source.into() });
        }
    }

    /// The working tree a directory is in: the deepest one that holds it.
    fn tree_of(&self, dir: &str) -> Option<(&str, &str)> {
        let holds = |path: &str| dir == path || dir.strip_prefix(path).is_some_and(|rest| rest.starts_with('/'));
        let all = self.facts.repos.iter().flat_map(|r| r.trees.iter().map(move |t| (r.name.as_str(), t.path.as_str())));
        all.filter(|(_, path)| holds(path)).max_by_key(|(_, path)| path.len())
    }

    /// What its repositories add up to, once everything in them is placed.
    fn repositories(&mut self) {
        for repo in &self.facts.repos {
            let mine: Vec<&LiveNode> = self.nodes.values().filter(|n| n.repo == repo.name).collect();
            let count =
                |kind: LiveKind, state: Option<LiveState>| mine.iter().filter(|n| n.kind == kind && state.is_none_or(|s| n.state == s)).count();
            let any = |state: LiveState| mine.iter().any(|n| n.state == state && n.kind != LiveKind::Worktree);
            let working = count(LiveKind::Session, Some(LiveState::Active)) + count(LiveKind::Agent, Some(LiveState::Active));
            let recent = |n: &&&LiveNode| n.at.is_some_and(|at| at >= self.facts.since);
            let failed = mine
                .iter()
                .filter(|n| matches!(n.kind, LiveKind::Deployment | LiveKind::Candidate) && n.state == LiveState::Failed)
                .filter(recent)
                .count();
            let (state, why) = if any(LiveState::Blocked) || failed > 0 {
                let blocked = mine.iter().filter(|n| n.state == LiveState::Blocked).count();
                let said = [(blocked, "thing(s) wait for someone"), (failed, "candidate(s) or deployment(s) failed")];
                let said: Vec<String> = said.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
                (LiveState::Blocked, said.join(" and "))
            } else if any(LiveState::Active) {
                (LiveState::Active, format!("{working} session(s) or agent(s) working"))
            } else if any(LiveState::Waiting) {
                (LiveState::Waiting, "something waits for its turn".into())
            } else {
                (LiveState::Idle, "nothing seen under way".into())
            };
            let mut one = node(
                LiveKind::Repository,
                format!("repository:{}", repo.name),
                &repo.name,
                repo.name.clone(),
                (state, why),
                ("git", repo.path.clone()),
            );
            one.at = mine.iter().filter_map(|n| n.at).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
            for (name, n) in [
                ("working", working),
                ("sessions", count(LiveKind::Session, None)),
                ("worktrees", count(LiveKind::Worktree, None)),
                ("candidates", count(LiveKind::Candidate, None)),
            ] {
                one.facts.insert(name.into(), n.to_string());
            }
            let held = repo.trees.iter().filter(|t| t.changes.is_some_and(|n| n > 0)).count();
            let counting = repo.trees.iter().any(|t| t.counting);
            one.facts.insert("uncommitted".into(), if counting { COUNTING.into() } else { held.to_string() });
            if let Some(pending) = repo.pending {
                one.facts.insert("pending".into(), pending.to_string());
            }
            self.add(one);
        }
    }
}

pub fn assemble(facts: &Facts, git: &dyn Ancestry) -> LiveFlow {
    let by_digest = facts.repos.iter().flat_map(|r| &r.trees).map(|t| (digest(&t.path), t.path.clone())).collect();
    let mut graph = Graph { facts, git, nodes: BTreeMap::new(), edges: BTreeSet::new(), landed: BTreeMap::new(), judged: BTreeMap::new(), by_digest };
    graph.trees();
    graph.branches();
    graph.candidates();
    graph.integrated();
    graph.deliveries();
    graph.verifications();
    graph.judge();
    graph.sessions();
    graph.planned();
    graph.lineage();
    graph.activity();
    graph.repositories();
    LiveFlow {
        schema: forjen_contract::SCHEMA,
        forjen: facts.forjen.clone(),
        org: facts.org.clone(),
        machine: facts.machine.clone(),
        at: facts.now,
        since: facts.since,
        nodes: graph.nodes.into_values().collect(),
        edges: graph.edges.into_iter().collect(),
        sources: facts.sources.clone(),
        unknowns: facts.unknowns.clone(),
    }
}
