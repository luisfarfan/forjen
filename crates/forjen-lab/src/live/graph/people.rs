//! Who is working: sessions, the agents they started, the changes a planner carries; and where.

use forjen_contract::live::{LiveKind, LiveNode, LiveRelation, LiveState};

use super::{Agent, Graph, Planned, Session, node, tree_id};
use crate::collect::rein::SHIP;

fn session_id(session: &Session) -> String {
    format!("session:{}:{}", session.source, session.id)
}

/// A session in the words of its own list: `claude-code 1b2c3d4e`. Never its title.
fn session_label(source: &str, id: &str) -> String {
    format!("{source} {}", id.get(..8).unwrap_or(id))
}

fn fact(node: &mut LiveNode, name: &str, value: &str) {
    if !value.is_empty() {
        node.facts.insert(name.into(), value.into());
    }
}

impl Graph<'_> {
    pub(super) fn sessions(&mut self) {
        let facts = self.facts;
        for session in &facts.sessions {
            let id = session_id(session);
            let place = self.tree_of(&session.cwd).map(|(repo, path)| (repo.to_string(), path.to_string()));
            let repo = place.as_ref().map(|(repo, _)| repo.clone()).unwrap_or_else(|| session.repo.clone());
            let label = session_label(&session.source, &session.id);
            let mut one =
                node(LiveKind::Session, id.clone(), &repo, label, (session.state, session.why.clone()), (&session.source, session.id.clone()));
            (one.started, one.at) = (session.started, session.at);
            fact(&mut one, "provider", &session.source);
            fact(&mut one, "kind", &session.kind);
            fact(&mut one, "model", &session.model);
            if place.is_none() {
                fact(&mut one, "working directory", "gone: placed by what was recorded as the session started");
            }
            if session.more_agents > 0 {
                fact(&mut one, "agents not listed", &session.more_agents.to_string());
            }
            self.add(one);
            if let Some((_, path)) = place {
                self.join(&id, &tree_id(&path), LiveRelation::WorksIn, format!("working directory {}", session.cwd), &session.source);
            }
            self.agents(session, &id, &repo);
            self.ran_in(session, &id);
        }
    }

    fn agents(&mut self, session: &Session, parent: &str, repo: &str) {
        let name = |agent: &str| format!("agent:{}:{}:{agent}", session.source, session.id);
        for agent in &session.agents {
            let place = self.tree_of(&agent.cwd).map(|(repo, path)| (repo.to_string(), path.to_string()));
            let repo = place.as_ref().map_or(repo, |(repo, _)| repo.as_str()).to_string();
            self.add(agent_node(agent, name(&agent.id), &repo, &session.source));
            if let Some((_, path)) = &place {
                self.join(&name(&agent.id), &tree_id(path), LiveRelation::WorksIn, format!("its own working tree {}", agent.cwd), &session.source);
            }
        }
        // After all of them: an agent may be listed before the one that started it.
        for agent in &session.agents {
            let known = session.agents.iter().any(|a| a.id == agent.parent);
            let (from, basis) = match agent.parent.as_str() {
                "" => (parent.to_string(), format!("recorded in session {}", session.id)),
                by if known => (name(by), format!("started by agent {by}")),
                by => (parent.to_string(), format!("in session {}, started by agent {by}, which is not listed", session.id)),
            };
            self.join(&from, &name(&agent.id), LiveRelation::Started, basis, &session.source);
        }
    }

    /// The working trees a session asked for runs in: where it worked besides its own directory.
    fn ran_in(&mut self, session: &Session, id: &str) {
        if session.in_runs.is_empty() {
            return;
        }
        let facts = self.facts;
        for run in facts.runs.iter().filter(|r| r.requester.session == session.in_runs && !r.code.worktree.is_empty()) {
            let Some(path) = self.tree_of(&run.code.worktree).map(|(_, path)| path.to_string()) else { continue };
            let there = self.edges.iter().any(|e| e.from == id && e.to == tree_id(&path));
            if !there {
                self.join(id, &tree_id(&path), LiveRelation::WorksIn, format!("run {} it asked for there", run.id), "ledger");
            }
        }
    }

    pub(super) fn planned(&mut self) {
        let facts = self.facts;
        for planned in &facts.changes {
            let change = &planned.change;
            let id = format!("change:{}", change.id);
            let (state, why) = standing(planned);
            let mut one = node(LiveKind::Change, id.clone(), "", change.change.clone(), (state, why), ("rein", change.id.clone()));
            one.started = Some(change.started).filter(|at| *at > 0.0);
            one.at = Some(planned.at);
            fact(&mut one, "planner", SHIP);
            fact(&mut one, "phase", &change.phase);
            fact(&mut one, "audit", &change.audit);
            fact(&mut one, "repositories", &change.repos.iter().map(|r| r.repo.as_str()).collect::<Vec<_>>().join(", "));
            self.add(one);
            for repo in change.repos.iter().filter(|r| !r.worktree.is_empty()) {
                if let Some(path) = self.by_digest.get(&repo.worktree).cloned() {
                    self.join(&id, &tree_id(&path), LiveRelation::WorksIn, format!("the working tree its state names for {}", repo.repo), "rein");
                }
            }
            for task in &change.tasks {
                let task_id = format!("task:{}:{}", change.id, task.id);
                let mut one = node(
                    LiveKind::Task,
                    task_id.clone(),
                    &task.repo,
                    task.id.clone(),
                    task_state(&task.status, state),
                    ("rein", format!("{} {}", change.id, task.id)),
                );
                one.started = Some(task.started).filter(|at| *at > 0.0);
                for (name, value) in [("agent", &task.agent), ("model", &task.model), ("status", &task.status), ("started from", &task.launch_head)] {
                    fact(&mut one, name, value);
                }
                fact(&mut one, "attempts", &task.attempts.to_string());
                self.add(one);
                self.join(&id, &task_id, LiveRelation::Started, format!("task {} of its plan", task.id), "rein");
            }
        }
    }

    /// The working tree each was made from, as Orca keeps it: how one piece of work reaches several
    /// repositories.
    pub(super) fn lineage(&mut self) {
        let facts = self.facts;
        for tree in &facts.orca {
            let id = tree_id(&tree.path);
            if let Some(one) = self.nodes.get_mut(&id) {
                let agents: Vec<String> = tree.agents.iter().map(|(what, n)| if *n > 1 { format!("{what} ×{n}") } else { what.clone() }).collect();
                fact(one, "orca terminals", &agents.join(", "));
            }
            if !tree.parent.is_empty() {
                self.join(&tree_id(&tree.parent), &id, LiveRelation::Started, "the workspace it was made from".into(), "orca");
            }
        }
    }

    /// A working tree is active while someone is seen working in it or a run is under way there.
    pub(super) fn activity(&mut self) {
        let mut busy: Vec<(String, String)> = Vec::new();
        for edge in &self.edges {
            let (who, at) = match edge.relation {
                LiveRelation::WorksIn => (&edge.from, &edge.to),
                LiveRelation::Verified => (&edge.to, &edge.from),
                _ => continue,
            };
            if let Some(found) = self.nodes.get(who).filter(|n| n.state == LiveState::Active) {
                busy.push((at.clone(), found.label.clone()));
            }
        }
        for (tree, who) in busy {
            if let Some(one) = self.nodes.get_mut(&tree).filter(|n| n.kind == LiveKind::Worktree && n.state == LiveState::Idle) {
                (one.state, one.why) = (LiveState::Active, format!("{who} is under way here"));
            }
        }
    }
}

fn agent_node(agent: &Agent, id: String, repo: &str, source: &str) -> LiveNode {
    let label = if agent.role.is_empty() { "agent".to_string() } else { agent.role.clone() };
    let mut one = node(LiveKind::Agent, id, repo, label, (agent.state, agent.why.clone()), (source, agent.id.clone()));
    (one.started, one.at) = (agent.started, agent.at);
    fact(&mut one, "model", &agent.model);
    if agent.cwd.is_empty() {
        fact(&mut one, "working tree", "its session's: none of its own was recorded");
    }
    one
}

/// Where a planned change stands: its phase says, unless the process that moves it is gone.
fn standing(planned: &Planned) -> (LiveState, String) {
    let phase = planned.change.phase.as_str();
    match (phase, planned.driven) {
        ("done", _) => (LiveState::Done, "its planner finished it".into()),
        ("cancelled", _) => (LiveState::Cancelled, "its planner recorded it as cancelled".into()),
        ("failed", _) => (LiveState::Failed, "its planner recorded it as failed".into()),
        (_, Some(false)) => (LiveState::Stale, format!("recorded in phase {phase:?}, and the process that drove it is gone")),
        (_, Some(true)) => (LiveState::Active, format!("in phase {phase:?}, and its driver runs")),
        (_, None) => (LiveState::Unknown, format!("recorded in phase {phase:?}; whether anything drives it is not recorded")),
    }
}

/// A task's own status; one left open by a driver that is gone is as stale as its change.
fn task_state(status: &str, change: LiveState) -> (LiveState, String) {
    let state = match status {
        "done" | "completed" | "passed" => LiveState::Done,
        "failed" => LiveState::Failed,
        "cancelled" | "skipped" => LiveState::Cancelled,
        "blocked" => LiveState::Blocked,
        "pending" | "ready" | "queued" if change == LiveState::Active => LiveState::Waiting,
        "dispatched" | "running" | "implementing" | "gating" if change == LiveState::Active => LiveState::Active,
        _ if change == LiveState::Stale => LiveState::Stale,
        _ => LiveState::Unknown,
    };
    (state, format!("its planner records it as {status:?}"))
}
