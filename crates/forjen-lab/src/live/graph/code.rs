//! What is being changed and how far it has come in git: working trees, candidates, branches.

use forjen_contract::live::{LiveCertified, LiveKind, LiveNode, LiveRelation, LiveState};

use super::{Candidate, Graph, Repo, Stage, Tree, node, short, tree_id};

pub(super) fn branch_id(repo: &str, name: &str) -> String {
    format!("branch:{repo}:{name}")
}

pub(super) fn candidate_id(repo: &str, candidate: &Candidate) -> String {
    format!("candidate:{repo}:{}", candidate.reference)
}

/// The commit a working tree produced last: its head when it was made there. A tree still at the commit
/// it started from produced nothing.
pub(super) fn produced(tree: &Tree) -> Option<&str> {
    tree.made.first().map(|c| c.commit.as_str())
}

fn worktree(repo: &Repo, tree: &Tree) -> LiveNode {
    let folder = tree.path.rsplit('/').next().unwrap_or(&tree.path);
    let label = if tree.branch.is_empty() { folder } else { &tree.branch };
    let (state, why) = if tree.missing {
        (LiveState::Stale, "git still lists it and its directory is gone")
    } else {
        (LiveState::Idle, "nothing seen under way here")
    };
    let mut one = node(LiveKind::Worktree, tree_id(&tree.path), &repo.name, label.to_string(), (state, why.to_string()), ("git", tree.path.clone()));
    one.commit.clone_from(&tree.head);
    one.commits.clone_from(&tree.made);
    one.certified = tree.certified;
    one.at = tree.touched;
    let facts = [
        ("path", Some(tree.path.clone())),
        ("main checkout", tree.main.then(|| "yes".into())),
        ("uncommitted", tree.changes.map(|n| n.to_string())),
        ("ahead", tree.ahead.map(|n| n.to_string())),
        ("started from", Some(tree.start.clone()).filter(|s| !s.is_empty())),
    ];
    one.facts.extend(facts.into_iter().filter_map(|(name, value)| Some((name.to_string(), value?))));
    one
}

impl Graph<'_> {
    pub(super) fn trees(&mut self) {
        let facts = self.facts;
        for repo in &facts.repos {
            repo.trees.iter().for_each(|tree| self.add(worktree(repo, tree)));
        }
    }

    pub(super) fn branches(&mut self) {
        let facts = self.facts;
        for repo in &facts.repos {
            for (tip, role) in [(&repo.integration, "changes integrate here"), (&repo.production, "releases are made from here")] {
                let Some(tip) = tip else { continue };
                let what = (LiveState::Done, format!("{role}, as last fetched"));
                let mut one =
                    node(LiveKind::Branch, branch_id(&repo.name, &tip.name), &repo.name, tip.name.clone(), what, ("git", tip.commit.clone()));
                one.commit.clone_from(&tip.commit);
                one.at = tip.at;
                one.facts.insert("role".into(), role.into());
                self.add(one);
            }
            if let (Some(from), Some(to), Some(pending)) = (&repo.integration, &repo.production, repo.pending) {
                let basis = if pending == 0 { "nothing is left to carry".to_string() } else { format!("{pending} commit(s) not there yet") };
                self.join(&branch_id(&repo.name, &from.name), &branch_id(&repo.name, &to.name), LiveRelation::Delivered, basis, "git");
            }
        }
    }

    pub(super) fn candidates(&mut self) {
        let facts = self.facts;
        for repo in &facts.repos {
            for candidate in &repo.candidates {
                let id = candidate_id(&repo.name, candidate);
                let what = match candidate.stage {
                    Stage::Offered => (LiveState::Unknown, "offered; no verification of this commit is on record here".to_string()),
                    Stage::Waiting => (LiveState::Waiting, "waiting for its turn".into()),
                    Stage::Turn => (LiveState::Active, "its turn: it is being certified".into()),
                    Stage::Rejected => (LiveState::Failed, "it left the queue without being integrated".into()),
                };
                let mut one = node(LiveKind::Candidate, id.clone(), &repo.name, candidate.name.clone(), what, ("git", candidate.reference.clone()));
                one.commit.clone_from(&candidate.commit);
                one.at = candidate.at;
                self.add(one);
                self.offered(repo, &candidate.commit, &id, "git");
            }
        }
    }

    /// Joins the working trees whose work a commit offers to what offers it.
    pub(super) fn offered(&mut self, repo: &Repo, commit: &str, id: &str, source: &str) {
        for tree in &repo.trees {
            if let Some(basis) = self.offers(repo, tree, commit) {
                self.join(&tree_id(&tree.path), id, LiveRelation::Offered, basis, source);
            }
        }
    }

    /// Why a commit offers what a working tree produced; none when it does not, or git cannot tell.
    fn offers(&self, repo: &Repo, tree: &Tree, commit: &str) -> Option<String> {
        let last = produced(tree)?;
        if last == commit || tree.head == commit {
            return Some(format!("the same commit {}", short(commit)));
        }
        if tree.made.iter().any(|made| made.commit == commit) {
            return Some(format!("{} was made there; newer commits were not offered", short(commit)));
        }
        // What is already integrated is in every later candidate: containing it offers nothing.
        let integrated = repo.integration.as_ref().and_then(|tip| self.git.contains(&repo.name, &tip.commit, last));
        (integrated == Some(false) && self.git.contains(&repo.name, commit, last)?).then(|| format!("it contains {}", short(last)))
    }

    /// What has reached the integration branch: by the commit itself, or by the same patches under
    /// other commits.
    pub(super) fn integrated(&mut self) {
        let facts = self.facts;
        for repo in &facts.repos {
            let Some(tip) = &repo.integration else { continue };
            let branch = branch_id(&repo.name, &tip.name);
            for candidate in &repo.candidates {
                let id = candidate_id(&repo.name, candidate);
                if let Some(basis) = self.reached(repo, &tip.commit, &candidate.commit) {
                    if let Some(one) = self.nodes.get_mut(&id) {
                        (one.state, one.why) = (LiveState::Done, format!("in {}: {basis}", tip.name));
                    }
                    self.join(&id, &branch, LiveRelation::Integrated, basis, "git");
                }
            }
            for tree in repo.trees.iter().filter(|t| !t.main) {
                let Some(last) = produced(tree) else { continue };
                let basis = self.reached(repo, &tip.commit, last);
                let said = basis.as_ref().map_or_else(|| "not yet".to_string(), |b| format!("{}: {b}", tip.name));
                if let Some(one) = self.nodes.get_mut(&tree_id(&tree.path)) {
                    one.facts.insert("integrated".into(), said);
                }
                if let Some(basis) = basis {
                    self.join(&tree_id(&tree.path), &branch, LiveRelation::Integrated, basis, "git");
                }
            }
        }
    }

    fn reached(&self, repo: &Repo, tip: &str, commit: &str) -> Option<String> {
        if self.git.contains(&repo.name, tip, commit)? {
            return Some(format!("{} is in its history", short(commit)));
        }
        self.git
            .equivalent(&repo.name, tip, commit)?
            .then(|| format!("the changes of {} are in it under other commits (rebase or cherry-pick)", short(commit)))
    }
}

/// What a certification of some of a working tree's commits says of it as it is now.
pub fn certified(head: bool, earlier: bool, changes: Option<u32>) -> LiveCertified {
    match (head, earlier, changes) {
        (true, _, Some(0)) => LiveCertified::Exact,
        (true, ..) | (_, true, _) => LiveCertified::Outdated,
        _ => LiveCertified::None,
    }
}
