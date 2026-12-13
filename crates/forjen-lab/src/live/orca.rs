//! What Orca answers about the working trees it manages (`orca worktree ps --json`): which one another
//! was made from, the pull request linked to it, and how many of its terminals hold an agent in which
//! state. Its agents carry no identifier their own records share, so they are counted, never joined to a
//! session.

use std::collections::BTreeMap;

use forjen_contract::live::DeliveryState;
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OrcaTree {
    pub path: String,
    /// The path of the working tree it was made from.
    pub parent: String,
    /// `claude working` → how many terminals.
    pub agents: BTreeMap<String, u32>,
    pub pull: Option<Pull>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pull {
    pub number: String,
    pub state: DeliveryState,
    pub url: String,
    pub checks: String,
}

/// A word of a vocabulary, never a sentence: what is longer or holds anything else is dropped.
fn word(value: &Value, key: &str) -> String {
    let text = value.get(key).and_then(Value::as_str).unwrap_or_default();
    if text.len() <= 24 && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') { text.to_string() } else { String::new() }
}

fn pull(value: &Value) -> Option<Pull> {
    let state = match word(value, "state").as_str() {
        "open" | "draft" => DeliveryState::Open,
        "merged" => DeliveryState::Merged,
        "closed" => DeliveryState::Closed,
        _ => return None,
    };
    let url = value.get("url").and_then(Value::as_str).filter(|u| u.starts_with("https://") && u.len() < 400)?;
    Some(Pull { number: value.get("number")?.as_u64()?.to_string(), state, url: url.to_string(), checks: word(value, "checksStatus") })
}

/// The working trees of this machine; none when the answer is not one this FORJEN knows.
pub fn read(text: &str) -> Option<Vec<OrcaTree>> {
    let value: Value = serde_json::from_str(text).ok()?;
    let trees = value.get("result")?.get("worktrees")?.as_array()?;
    // `<repository id>::<path>` names a tree, here and as another's parent.
    let path_of = |id: &str| id.split_once("::").map(|(_, path)| path.to_string()).unwrap_or_default();
    let local = trees.iter().filter(|t| t.get("hostId").and_then(Value::as_str).is_none_or(|h| h == "local"));
    Some(
        local
            .filter_map(|tree| {
                let mut agents: BTreeMap<String, u32> = BTreeMap::new();
                for agent in tree.get("agents").and_then(Value::as_array).into_iter().flatten() {
                    *agents.entry(format!("{} {}", word(agent, "agentType"), word(agent, "state")).trim().to_string()).or_default() += 1;
                }
                Some(OrcaTree {
                    path: tree.get("path")?.as_str()?.to_string(),
                    parent: tree.get("parentWorktreeId").and_then(Value::as_str).map(path_of).unwrap_or_default(),
                    agents,
                    pull: ["linkedPR", "linkedGitLabMR"].iter().find_map(|key| tree.get(*key).and_then(pull)),
                })
            })
            .collect(),
    )
}
