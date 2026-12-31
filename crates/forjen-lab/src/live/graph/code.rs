//! What is being changed and how far it has come in git: working trees, candidates, branches.

use forjen_contract::live::{LiveCertified, LiveKind, LiveNode, LiveRelation, LiveState};

use super::{Candidate, Graph, Repo, Stage, Tip, Tree, node, short, tree_id};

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
    one.certified = if tree.missing { None } else { certified(tree) };
    one.at = tree.touched;
    let facts = [
        ("path", Some(tree.path.clone())),
        ("main checkout", tree.main.then(|| "yes".into())),
        ("uncommitted", if tree.counting { Some(super::COUNTING.into()) } else { tree.changes.map(|n| n.to_string()) }),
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
                if let Reached::By(basis) = self.reached(repo, &tip.commit, &candidate.commit) {
                    if let Some(one) = self.nodes.get_mut(&id) {
                        (one.state, one.why) = (LiveState::Done, format!("in {}: {basis}", tip.name));
                    }
                    self.join(&id, &branch, LiveRelation::Integrated, basis, "git");
                }
            }
            repo.trees.iter().filter(|t| !t.main).for_each(|tree| self.work_integrated(repo, tip, &branch, tree));
        }
    }

    fn work_integrated(&mut self, repo: &Repo, tip: &Tip, branch: &str, tree: &Tree) {
        let Some(last) = produced(tree) else { return };
        let id = tree_id(&tree.path);
        self.landed.insert(id.clone(), vec![last.to_string()]);
        let reached = self.reached(repo, &tip.commit, last);
        let said = match &reached {
            Reached::By(basis) => format!("{}: {basis}", tip.name),
            Reached::Not => NOT_YET.to_string(),
            Reached::Unsaid => "git could not say".into(),
        };
        if let Some(one) = self.nodes.get_mut(&id) {
            one.facts.insert("integrated".into(), said);
        }
        if let Reached::By(basis) = reached {
            self.join(&id, branch, LiveRelation::Integrated, basis, "git");
        }
    }

    /// Joins the working trees whose work a commit holds to what that commit is: the production branch, a
    /// release, a deployment. That a branch was delivered does not say that all that is in it was.
    pub(super) fn carries(&mut self, repo: &Repo, commit: &str, id: &str) {
        for tree in repo.trees.iter().filter(|t| !t.main) {
            let from = tree_id(&tree.path);
            let names = self.landed.get(&from).cloned().unwrap_or_default();
            if let Some(held) = names.iter().find(|name| self.git.contains(&repo.name, commit, name) == Some(true)) {
                self.join(&from, id, LiveRelation::Delivered, format!("{} is in {}", short(held), short(commit)), "git");
            }
        }
    }

    fn reached(&self, repo: &Repo, tip: &str, commit: &str) -> Reached {
        match self.git.contains(&repo.name, tip, commit) {
            None => return Reached::Unsaid,
            Some(true) => return Reached::By(format!("{} is in its history", short(commit))),
            Some(false) => {}
        }
        match self.git.equivalent(&repo.name, tip, commit) {
            None => Reached::Unsaid,
            Some(false) => Reached::Not,
            Some(true) => Reached::By(format!("the changes of {} are in it under other commits (rebase or cherry-pick)", short(commit))),
        }
    }
}

/// What is said of work that git finds nowhere in the integration branch.
pub(super) const NOT_YET: &str = "not yet";

/// Whether a commit is in a branch: git not knowing is not a no.
enum Reached {
    By(String),
    Not,
    Unsaid,
}

/// What a certification of some of a working tree's commits says of it as it is now; nothing while it is not
/// known what is uncommitted on top.
fn certified(tree: &Tree) -> Option<LiveCertified> {
    match (tree.head_proven, tree.earlier_proven) {
        (false, false) => Some(LiveCertified::None),
        _ if tree.counting => None,
        (true, _) if tree.changes == Some(0) => Some(LiveCertified::Exact),
        _ => Some(LiveCertified::Outdated),
    }
}
