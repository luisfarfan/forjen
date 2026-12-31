//! `forjen lab live` for a person at a terminal: what is under way and what needs someone, by repository.

use forjen_contract::live::{LiveCertified, LiveFlow, LiveKind, LiveNode, LiveState};
use forjen_lab::live::graph::COUNTING;

fn word(state: LiveState) -> String {
    serde_json::to_value(state).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// Whether a node is worth a line when nobody asked for everything.
fn notable(node: &LiveNode) -> bool {
    match node.kind {
        LiveKind::Repository => false,
        LiveKind::Branch | LiveKind::Served | LiveKind::Deployment => true,
        LiveKind::Worktree => node.state != LiveState::Idle || node.facts.get("integrated").is_some_and(|i| i == "not yet"),
        _ => !matches!(node.state, LiveState::Done | LiveState::Passed),
    }
}

fn line(node: &LiveNode) -> String {
    let mut notes = vec![node.why.clone()];
    for name in ["uncommitted", "ahead", "integrated", "model"] {
        if let Some(value) = node.facts.get(name).filter(|v| *v != "0" && *v != COUNTING) {
            notes.push(format!("{name} {value}"));
        }
    }
    if node.facts.get("uncommitted").is_some_and(|v| v == COUNTING) {
        notes.push("what is uncommitted is still being counted".into());
    }
    match node.certified {
        Some(LiveCertified::Exact) => notes.push("certified".into()),
        Some(LiveCertified::Outdated) => notes.push("certified before its last changes".into()),
        _ => {}
    }
    let kind = serde_json::to_value(node.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    format!("  {:<9} {kind:<12} {}: {}\n", word(node.state), node.label, notes.join("; "))
}

pub fn of(flow: &LiveFlow) -> String {
    let whose = if flow.org.is_empty() { "no organization".to_string() } else { flow.org.clone() };
    let mut out = format!("{} on {}: {} things and {} relations between them\n", whose, flow.machine, flow.nodes.len(), flow.edges.len());
    for repo in flow.nodes.iter().filter(|n| n.kind == LiveKind::Repository) {
        let mine: Vec<&LiveNode> = flow.nodes.iter().filter(|n| n.repo == repo.repo && notable(n)).collect();
        out.push_str(&format!("\n{}: {} ({})\n", repo.label, word(repo.state), repo.why));
        mine.into_iter().for_each(|n| out.push_str(&line(n)));
    }
    let spanning: Vec<&LiveNode> = flow.nodes.iter().filter(|n| n.repo.is_empty() && notable(n)).collect();
    if !spanning.is_empty() {
        out.push_str("\nAcross repositories\n");
        spanning.into_iter().for_each(|n| out.push_str(&line(n)));
    }
    out.push('\n');
    for source in &flow.sources {
        out.push_str(&format!("{}: {}. {}\n", source.name, source.state, source.detail));
    }
    flow.unknowns.iter().for_each(|u| out.push_str(&format!("unknown: {u}\n")));
    out
}
