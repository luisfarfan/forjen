//! The live flow as a picture: which of what FORJEN said is in view ([`scene`]), where each thing goes
//! ([`layout`]) and what changed since the last reading. FORJEN decides what things are and how they
//! relate; nothing here adds a relation, a state or a cause.

pub mod layout;
pub mod scene;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};

use forjen_contract::live::{LiveFlow, LiveKind, LiveNode, LiveState};

/// Changes kept to be shown, the newest first.
pub const KEPT: usize = 200;

/// What a kind is called, and in plural.
pub fn kind_name(kind: LiveKind) -> (&'static str, &'static str) {
    match kind {
        LiveKind::Repository => ("repository", "repositories"),
        LiveKind::Change => ("planned change", "planned changes"),
        LiveKind::Task => ("task", "tasks"),
        LiveKind::Session => ("session", "sessions"),
        LiveKind::Agent => ("agent", "agents"),
        LiveKind::Worktree => ("working tree", "working trees"),
        LiveKind::Candidate => ("candidate", "candidates"),
        LiveKind::Verification => ("verification", "verifications"),
        LiveKind::Branch => ("branch", "branches"),
        LiveKind::Pull => ("pull request", "pull requests"),
        LiveKind::Release => ("release", "releases"),
        LiveKind::Deployment => ("deployment", "deployments"),
        LiveKind::Served => ("served revision", "served revisions"),
    }
}

pub fn state_name(state: LiveState) -> &'static str {
    match state {
        LiveState::Active => "active",
        LiveState::Waiting => "waiting",
        LiveState::Blocked => "blocked",
        LiveState::Idle => "idle",
        LiveState::Done => "done",
        LiveState::Passed => "passed",
        LiveState::Failed => "failed",
        LiveState::Cancelled => "cancelled",
        LiveState::Stale => "stale",
        LiveState::Unknown => "unknown",
    }
}

/// How much a state asks to be looked at: what a group of things is said to be is its most pressing.
pub fn weight(state: LiveState) -> u8 {
    match state {
        LiveState::Blocked => 9,
        LiveState::Failed => 8,
        LiveState::Active => 7,
        LiveState::Waiting => 6,
        LiveState::Unknown => 5,
        LiveState::Stale => 4,
        LiveState::Cancelled => 3,
        LiveState::Idle => 2,
        LiveState::Passed => 1,
        LiveState::Done => 0,
    }
}

/// One thing that is new, or that is in another state than in the reading before.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub at: f64,
    pub id: String,
    pub kind: LiveKind,
    pub repo: String,
    pub label: String,
    /// The state before; none when it was not there.
    pub before: Option<LiveState>,
    pub now: LiveState,
    /// Commits made since.
    pub commits: usize,
}

/// How long before the last reading something may have happened and still be new, in seconds.
const LATE: f64 = 60.;

/// What `new` says that `old` did not, at the moment `new` was read.
pub fn changes(old: &LiveFlow, new: &LiveFlow) -> Vec<Change> {
    let before: BTreeMap<&str, &LiveNode> = old.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let one = |node: &LiveNode| {
        let was = before.get(node.id.as_str());
        let known = |commit: &str| was.is_some_and(|w| w.commits.iter().any(|c| c.commit == commit));
        let commits = if was.is_some() { node.commits.iter().filter(|c| !known(&c.commit)).count() } else { 0 };
        let moved = was.is_none_or(|w| w.state != node.state) || commits > 0;
        // A source that answered late tells of what was there already: that is not news.
        let old_news = was.is_none() && node.at.is_some_and(|at| at < old.at - LATE);
        (moved && !old_news && node.kind != LiveKind::Repository).then(|| Change {
            at: new.at,
            id: node.id.clone(),
            kind: node.kind,
            repo: node.repo.clone(),
            label: node.label.clone(),
            before: was.map(|w| w.state),
            now: node.state,
            commits,
        })
    };
    new.nodes.iter().filter_map(one).collect()
}

/// Puts the changes of a reading before the ones already kept.
pub fn remember(kept: &mut VecDeque<Change>, new: Vec<Change>) {
    new.into_iter().rev().for_each(|c| kept.push_front(c));
    kept.truncate(KEPT);
}

/// One moment of the time line: something that happened in the window the document covers.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub at: f64,
    pub id: String,
    pub kind: LiveKind,
    pub repo: String,
    pub text: String,
    /// None for a commit, which has no state.
    pub state: Option<LiveState>,
}

/// What happened, the newest first: each commit when it was made, and the last record of everything else.
/// A repository and what only exists (an idle tree, a branch) are not events.
pub fn moments(flow: &LiveFlow, visible: impl Fn(&LiveNode) -> bool) -> Vec<Moment> {
    let mut out = Vec::new();
    for node in flow.nodes.iter().filter(|n| visible(n)) {
        let moment = |at: f64, text: String, state| Moment { at, id: node.id.clone(), kind: node.kind, repo: node.repo.clone(), text, state };
        out.extend(node.commits.iter().map(|c| moment(c.at, format!("{} committed in {}", c.subject, node.label), None)));
        if !matches!(node.kind, LiveKind::Repository | LiveKind::Worktree | LiveKind::Branch)
            && let Some(at) = node.at
        {
            out.push(moment(at, format!("{} {}: {}", kind_name(node.kind).0, node.label, node.why), Some(node.state)));
        }
    }
    out.retain(|m| m.at >= flow.since);
    out.sort_by(|a, b| b.at.total_cmp(&a.at).then_with(|| (&a.id, &a.text).cmp(&(&b.id, &b.text))));
    out
}
