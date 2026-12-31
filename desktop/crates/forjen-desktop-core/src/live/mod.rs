//! The live flow as a person asks for it: the pieces of work under way ([`board`]) and what changed since
//! the last reading. FORJEN decides what things are and how they relate; nothing here adds a relation or
//! a cause.

pub mod board;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};

use forjen_contract::live::{LiveCertified, LiveFlow, LiveKind, LiveNode, LiveRelation, LiveState};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::doc::{self, DocError};
use crate::i18n::{tr, trn};

/// Changes kept to be shown, the newest first.
pub const KEPT: usize = 200;

pub fn state_name(state: LiveState) -> &'static str {
    match state {
        LiveState::Active => tr("active"),
        LiveState::Waiting => tr("waiting"),
        LiveState::Blocked => tr("blocked"),
        LiveState::Idle => tr("idle"),
        LiveState::Done => tr("done"),
        LiveState::Passed => tr("passed"),
        LiveState::Failed => tr("failed"),
        LiveState::Cancelled => tr("cancelled"),
        LiveState::Stale => tr("stale"),
        LiveState::Unknown => tr("unknown"),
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

/// Reads a document, of a newer FORJEN too: what is of a kind this version does not know is left out and
/// counted, and a state it does not know is unknown. One new word never hides the rest.
pub fn read(bytes: &[u8]) -> Result<LiveFlow, DocError> {
    let mut value: Value = serde_json::from_slice(bytes).map_err(|e| DocError::NotJson(e.to_string()))?;
    let mut left_out = 0;
    if let Some(nodes) = value.get_mut("nodes").and_then(Value::as_array_mut) {
        let before = nodes.len();
        nodes.iter_mut().for_each(|node| {
            forget::<LiveState>(node, "state", "unknown".into());
            forget::<Option<LiveCertified>>(node, "certified", Value::Null);
        });
        nodes.retain(|node| known::<LiveKind>(node.get("kind")));
        left_out += before - nodes.len();
    }
    if let Some(edges) = value.get_mut("edges").and_then(Value::as_array_mut) {
        let before = edges.len();
        edges.retain(|edge| known::<LiveRelation>(edge.get("relation")));
        left_out += before - edges.len();
    }
    let mut flow: LiveFlow = doc::from_value(value, "live-flow")?;
    if left_out > 0 {
        flow.unknowns.push(trn(
            left_out,
            "{n} thing of a kind this version of the desktop does not know: not shown",
            "{n} things of a kind this version of the desktop does not know: not shown",
        ));
    }
    Ok(flow)
}

/// Whether a word is one this version knows. A missing one is left for the reading to name.
fn known<T: DeserializeOwned>(word: Option<&Value>) -> bool {
    word.is_none_or(|w| T::deserialize(w).is_ok())
}

fn forget<T: DeserializeOwned>(of: &mut Value, name: &str, instead: Value) {
    if !known::<T>(of.get(name)) {
        of[name] = instead;
    }
}

/// How long before the last reading something may have happened and still be new, in seconds.
const LATE: f64 = 60.;

/// What `new` says that `old` did not, at the moment `new` was read.
pub fn changes(old: &LiveFlow, new: &LiveFlow) -> Vec<Change> {
    let before: BTreeMap<&str, &LiveNode> = old.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let read = |flow: &LiveFlow, name: &str| flow.sources.iter().find(|s| s.name == name).is_none_or(|s| s.state == "read");
    let one = |node: &LiveNode| {
        let was = before.get(node.id.as_str());
        let known = |commit: &str| was.is_some_and(|w| w.commits.iter().any(|c| c.commit == commit));
        let commits = if was.is_some() { node.commits.iter().filter(|c| !known(&c.commit)).count() } else { 0 };
        let moved = was.is_none_or(|w| w.state != node.state) || commits > 0;
        // A source that answered late tells of what was there already: that is not news.
        let old_news = was.is_none() && (!read(old, &node.source) || node.at.is_some_and(|at| at < old.at - LATE));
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
