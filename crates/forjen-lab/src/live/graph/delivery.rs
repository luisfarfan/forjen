//! What was verified and how far it was delivered: runs here and in CI, pull requests, releases,
//! deployments and the revision each environment serves. A pipeline that passed is not a certification,
//! a merge is not a deployment, and a deployment that succeeded is not what is served until it is seen.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::live::{DeliveryKind, DeliveryObservation, DeliveryState, LiveKind, LiveNode, LiveRelation, LiveState};
use forjen_contract::run::{RunState, RunView};

use super::code::{branch_id, candidate_id};
use super::{Graph, Repo, node, short, tree_id};

/// How long what an environment was seen serving still holds.
const SERVED_FRESH: f64 = 86_400.0;
/// Verifications listed for one working tree, the newest first.
const PER_TREE: usize = 6;

fn run_state(state: RunState) -> LiveState {
    match state {
        RunState::Passed | RunState::Reused => LiveState::Passed,
        RunState::Cancelled | RunState::Expired | RunState::Interrupted => LiveState::Cancelled,
        _ if state.is_final() => LiveState::Failed,
        _ if state.is_waiting() => LiveState::Waiting,
        _ => LiveState::Active,
    }
}

/// One answer for several: what failed, else what is open, else what was stopped, else what passed.
fn worst(states: impl Iterator<Item = LiveState>) -> LiveState {
    let rank = |state: &LiveState| match state {
        LiveState::Failed => 4,
        LiveState::Active => 3,
        LiveState::Waiting => 2,
        LiveState::Cancelled => 1,
        _ => 0,
    };
    states.max_by_key(rank).unwrap_or_default()
}

/// A run a deployment made, by the label whoever reported it gave.
fn deploys(run: &RunView) -> Option<String> {
    let labels = &run.requester.labels;
    labels.get("environment").cloned().or_else(|| labels.contains_key("deploy").then(String::new))
}

fn when(run: &RunView) -> f64 {
    run.ended.or(run.started).unwrap_or(run.requested)
}

type Groups<'a> = BTreeMap<String, Vec<&'a RunView>>;

impl Graph<'_> {
    /// Which node each commit is: candidates first, then working trees, then branches.
    fn commits(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut put = |commit: &str, id: String| {
            if !commit.is_empty() {
                out.entry(commit.to_string()).or_default().insert(id);
            }
        };
        for repo in &self.facts.repos {
            repo.candidates.iter().for_each(|c| put(&c.commit, candidate_id(&repo.name, c)));
            repo.trees.iter().flat_map(|t| t.made.iter().map(move |m| (t, m))).for_each(|(t, m)| put(&m.commit, tree_id(&t.path)));
            repo.integration.iter().chain(&repo.production).for_each(|tip| put(&tip.commit, branch_id(&repo.name, &tip.name)));
        }
        for pull in self.nodes.values().filter(|n| n.kind == LiveKind::Pull) {
            put(&pull.commit, pull.id.clone());
        }
        out
    }

    /// The runs that say something of what is in the graph: those of a working tree by its path, those CI
    /// reported by their commit.
    pub(super) fn verifications(&mut self) {
        let facts = self.facts;
        let commits = self.commits();
        let mut groups: Groups = BTreeMap::new();
        for run in facts.runs.iter().filter(|r| deploys(r).is_none() && r.parent.is_none()) {
            let what = if run.check.is_empty() { &run.label } else { &run.check };
            let workflow = run.requester.ci.get("workflow");
            let key = match (workflow, commits.contains_key(&run.code.commit), self.tree_of(&run.code.worktree)) {
                (Some(workflow), true, _) => format!("verification:{}:{workflow}", run.code.commit),
                (None, _, Some((_, path))) => format!("verification:{path}:{what}"),
                _ => continue,
            };
            groups.entry(key).or_default().push(run);
        }
        let mut listed: BTreeMap<String, usize> = BTreeMap::new();
        let mut ordered: Vec<(String, Vec<&RunView>)> = groups.into_iter().collect();
        ordered.sort_by(|a, b| when(b.1[0]).total_cmp(&when(a.1[0])).then_with(|| a.0.cmp(&b.0)));
        for (id, runs) in ordered {
            match runs[0].requester.ci.is_empty() {
                true => self.ran_here(&id, &runs, &mut listed),
                false => self.ran_in_ci(&id, &runs, &commits),
            }
        }
    }

    fn ran_here(&mut self, id: &str, runs: &[&RunView], listed: &mut BTreeMap<String, usize>) {
        let last = runs[0];
        let Some((repo, path)) = self.tree_of(&last.code.worktree).map(|(r, p)| (r.to_string(), p.to_string())) else { return };
        let count = listed.entry(path.clone()).or_default();
        *count += 1;
        if last.state.is_final() && (*count > PER_TREE || when(last) < self.facts.since) {
            return;
        }
        let label = if last.check.is_empty() { last.label.clone() } else { last.check.clone() };
        let why = format!("the last of {} run(s) of it here is {}", runs.len(), last.state.as_str());
        let mut one = node(LiveKind::Verification, id.into(), &repo, label, (run_state(last.state), why), ("ledger", last.id.clone()));
        fill(&mut one, last);
        one.facts.insert("run".into(), last.id.clone());
        if last.code.dirty {
            one.facts.insert("judged".into(), "the commit and what was uncommitted then".into());
        }
        self.add(one);
        self.join(&tree_id(&path), id, LiveRelation::Verified, format!("run {} in that working tree", last.id), "ledger");
    }

    fn ran_in_ci(&mut self, id: &str, runs: &[&RunView], commits: &BTreeMap<String, BTreeSet<String>>) {
        // The last attempt of each job answers for it.
        let mut jobs: BTreeMap<&str, &RunView> = BTreeMap::new();
        for run in runs {
            jobs.entry(run.requester.ci.get("job").map_or("", String::as_str)).or_insert(run);
        }
        let last = runs[0];
        let state = worst(jobs.values().map(|r| run_state(r.state)));
        let failed: Vec<&str> = jobs.iter().filter(|(_, r)| run_state(r.state) == LiveState::Failed).map(|(job, _)| *job).collect();
        let why = if failed.is_empty() { format!("{} job(s) reported by CI", jobs.len()) } else { format!("failed: {}", failed.join(", ")) };
        let targets = commits.get(&last.code.commit).cloned().unwrap_or_default();
        let repo = targets.iter().find_map(|t| self.nodes.get(t)).map(|n| n.repo.clone()).unwrap_or_default();
        let workflow = last.requester.ci.get("workflow").cloned().unwrap_or_default();
        // A workflow runs once for each commit: its name alone would not tell them apart.
        let label = format!("{workflow} {}", short(&last.code.commit)).trim_end().to_string();
        let mut one = node(LiveKind::Verification, id.into(), &repo, label, (state, why), ("ledger", last.id.clone()));
        fill(&mut one, last);
        for (name, key) in [("ci run", "run"), ("attempt", "attempt"), ("runner", "runner"), ("event", "event")] {
            if let Some(value) = last.requester.ci.get(key) {
                one.facts.insert(name.into(), value.clone());
            }
        }
        self.add(one);
        for target in targets {
            self.join(&target, id, LiveRelation::Verified, format!("commit {}", short(&last.code.commit)), "ledger");
            self.judged.entry(target).or_default().push(state);
        }
    }

    /// A candidate is as its CI says, every workflow of it, until the queue or the branch says more.
    pub(super) fn judge(&mut self) {
        for (id, states) in std::mem::take(&mut self.judged) {
            let Some(one) = self.nodes.get_mut(&id).filter(|n| n.kind == LiveKind::Candidate && n.state == LiveState::Unknown) else { continue };
            let state = worst(states.into_iter().filter(|s| *s != LiveState::Unknown));
            let why = match state {
                LiveState::Passed => "CI passed on this commit; it is not integrated",
                LiveState::Failed => "CI failed on this commit",
                LiveState::Cancelled => "its CI was cancelled",
                LiveState::Active | LiveState::Waiting => "CI is running on this commit",
                _ => continue,
            };
            (one.state, one.why) = (state, why.into());
        }
    }

    pub(super) fn deliveries(&mut self) {
        let facts = self.facts;
        for repo in &facts.repos {
            let said: Vec<&DeliveryObservation> =
                facts.deliveries.iter().filter(|d| !repo.remote.is_empty() && d.repository.eq_ignore_ascii_case(&repo.remote)).collect();
            said.iter().filter(|d| d.kind == DeliveryKind::Pull).for_each(|d| self.pull(repo, d));
            self.linked_pulls(repo);
            if let Some(tip) = &repo.production {
                self.carries(repo, &tip.commit, &branch_id(&repo.name, &tip.name));
            }
            said.iter().filter(|d| d.kind == DeliveryKind::Release).for_each(|d| self.release(repo, d));
            let deployed = self.deployments(repo, &said);
            self.served(repo, &said, &deployed);
        }
    }

    fn pull(&mut self, repo: &Repo, said: &DeliveryObservation) {
        let open = matches!(said.state, DeliveryState::Open);
        if !open && said.at < self.facts.since {
            return;
        }
        let id = format!("pull:{}:{}", repo.name, said.name);
        let what = match said.state {
            DeliveryState::Open => (LiveState::Waiting, "open".to_string()),
            DeliveryState::Merged => (LiveState::Done, "merged".into()),
            DeliveryState::Closed => (LiveState::Cancelled, "closed without being merged".into()),
            _ => (LiveState::Unknown, "in a state a pull request does not have".into()),
        };
        let mut one = node(LiveKind::Pull, id.clone(), &repo.name, format!("#{}", said.name), what, ("delivery", said.key()));
        delivered(&mut one, said);
        self.add(one);
        self.offered(repo, &said.commit, &id, "delivery");
        let into = repo.integration.iter().chain(&repo.production).find(|tip| tip.name.trim_start_matches("origin/") == said.target);
        if let (DeliveryState::Merged, Some(tip)) = (said.state, into) {
            // The provider says what it was merged as; git, whether the branch fetched here has it.
            let here = self.git.contains(&repo.name, &tip.commit, &said.merge_commit);
            let seen = if here == Some(true) { "in its history" } else { "not in the branch as last fetched here" };
            if !said.merge_commit.is_empty() {
                self.join(
                    &id,
                    &branch_id(&repo.name, &tip.name),
                    LiveRelation::Integrated,
                    format!("merged as {}, {seen}", short(&said.merge_commit)),
                    "delivery",
                );
                self.landed_as(repo, said);
            }
        }
    }

    /// The work a merged pull request offered is in the branch under the commit the provider names.
    fn landed_as(&mut self, repo: &Repo, said: &DeliveryObservation) {
        let id = format!("pull:{}:{}", repo.name, said.name);
        let of = |edge: &&forjen_contract::live::LiveEdge| edge.relation == LiveRelation::Offered && edge.to == id;
        let trees: Vec<String> = self.edges.iter().filter(of).map(|e| e.from.clone()).filter(|from| self.landed.contains_key(from)).collect();
        for tree in trees {
            self.landed.entry(tree.clone()).or_default().push(said.merge_commit.clone());
            let unseen = |fact: &&mut String| *fact == super::code::NOT_YET;
            if let Some(fact) = self.nodes.get_mut(&tree).and_then(|one| one.facts.get_mut("integrated")).filter(unseen) {
                *fact = format!("not by commit or patch; pull request {} was merged as {}", said.name, short(&said.merge_commit));
            }
        }
    }

    /// Pull requests Orca links to a working tree, where no provider's own answer is kept.
    fn linked_pulls(&mut self, repo: &Repo) {
        let facts = self.facts;
        for orca in facts.orca.iter().filter(|o| repo.trees.iter().any(|t| t.path == o.path)) {
            let Some(pull) = &orca.pull else { continue };
            let id = format!("pull:{}:{}", repo.name, pull.number);
            if !self.nodes.contains_key(&id) {
                let (state, why) = match pull.state {
                    DeliveryState::Open => (LiveState::Waiting, "open, as Orca last saw it"),
                    DeliveryState::Merged => (LiveState::Done, "merged, as Orca last saw it"),
                    _ => (LiveState::Cancelled, "closed, as Orca last saw it"),
                };
                let mut one =
                    node(LiveKind::Pull, id.clone(), &repo.name, format!("#{}", pull.number), (state, why.into()), ("orca", pull.url.clone()));
                one.url.clone_from(&pull.url);
                if !pull.checks.is_empty() {
                    one.facts.insert("checks".into(), pull.checks.clone());
                }
                self.add(one);
            }
            self.join(&tree_id(&orca.path), &id, LiveRelation::Offered, format!("pull request {} linked to that workspace", pull.number), "orca");
        }
    }

    fn release(&mut self, repo: &Repo, said: &DeliveryObservation) {
        if said.at < self.facts.since {
            return;
        }
        let id = format!("release:{}:{}", repo.name, said.name);
        let mut one =
            node(LiveKind::Release, id.clone(), &repo.name, said.name.clone(), (LiveState::Done, "published".into()), ("delivery", said.key()));
        delivered(&mut one, said);
        self.add(one);
        self.carried(repo, &id, &said.commit, "delivery");
    }

    /// The branch that holds a commit delivers it: the one releases are made from when both do.
    fn carried(&mut self, repo: &Repo, id: &str, commit: &str, source: &str) {
        let holds = repo.production.iter().chain(&repo.integration).find(|tip| self.git.contains(&repo.name, &tip.commit, commit) == Some(true));
        if let Some(tip) = holds {
            self.join(&branch_id(&repo.name, &tip.name), id, LiveRelation::Delivered, format!("{} is in its history", short(commit)), source);
        }
    }

    /// The last deployment of each environment, and the last that succeeded when it was not that one.
    /// Returns the commit each environment was last deployed with.
    fn deployments(&mut self, repo: &Repo, said: &[&DeliveryObservation]) -> BTreeMap<String, Deployed> {
        let mut all: BTreeMap<String, Vec<Deployment>> = BTreeMap::new();
        for one in said.iter().filter(|d| d.kind == DeliveryKind::Deployment).map(|d| Deployment::said(d)) {
            all.entry(one.environment.clone()).or_default().push(one);
        }
        // The run of a deployment the provider also told of, by its address, is that deployment.
        let told: BTreeSet<&str> = said.iter().filter(|d| d.kind == DeliveryKind::Deployment && !d.url.is_empty()).map(|d| d.url.as_str()).collect();
        let facts = self.facts;
        let ours =
            |run: &&RunView| !repo.remote.is_empty() && run.requester.ci.get("repository").is_some_and(|r| r.eq_ignore_ascii_case(&repo.remote));
        let untold = |run: &&RunView| run.requester.labels.get("url").is_none_or(|url| !told.contains(url.as_str()));
        for run in facts.runs.iter().filter(ours).filter(untold) {
            if let Some(environment) = deploys(run) {
                all.entry(environment.clone()).or_default().push(Deployment::ran(run, environment));
            }
        }
        let mut out = BTreeMap::new();
        for (environment, mut list) in all {
            // One that was replaced is never the last, whatever moment its provider gives it.
            list.sort_by(|a, b| a.replaced.cmp(&b.replaced).then(b.at.total_cmp(&a.at)).then_with(|| a.id.cmp(&b.id)));
            let good = list.iter().position(|d| d.state == LiveState::Passed);
            for (at, one) in list.iter().enumerate().filter(|(at, _)| *at == 0 || Some(*at) == good) {
                let id = format!("deployment:{}:{environment}:{}", repo.name, one.id);
                let before = list[at + 1..].iter().find(|d| d.state == LiveState::Passed);
                self.add(one.node(id.clone(), repo, before.filter(|b| self.goes_back(repo, one, b))));
                self.carried(repo, &id, &one.commit, one.source);
                if one.state == LiveState::Passed {
                    self.carries(repo, &one.commit, &id);
                }
                if Some(at) == good {
                    out.insert(environment.clone(), Deployed { id, commit: one.commit.clone(), at: one.at });
                }
            }
        }
        out
    }

    /// Whether a deployment carries less than the one before it: a rollback.
    fn goes_back(&self, repo: &Repo, one: &Deployment, before: &Deployment) -> bool {
        one.commit != before.commit && self.git.contains(&repo.name, &before.commit, &one.commit) == Some(true)
    }

    fn served(&mut self, repo: &Repo, said: &[&DeliveryObservation], deployed: &BTreeMap<String, Deployed>) {
        let mut newest: BTreeMap<&str, &DeliveryObservation> = BTreeMap::new();
        for one in said.iter().filter(|d| d.kind == DeliveryKind::Served) {
            let kept = newest.entry(one.environment.as_str()).or_insert(one);
            if one.observed > kept.observed {
                *kept = one;
            }
        }
        for (environment, one) in newest {
            let id = format!("served:{}:{environment}", repo.name);
            let expected = deployed.get(environment);
            let what = match expected {
                _ if self.facts.now - one.observed > SERVED_FRESH => {
                    (LiveState::Stale, "seen more than a day ago: it may serve another revision now".to_string())
                }
                Some(last) if last.commit == one.commit => (LiveState::Passed, "it serves the last deployment that succeeded".into()),
                Some(last) if one.observed < last.at => {
                    (LiveState::Stale, format!("not asked since {} was deployed: it served {} before", short(&last.commit), short(&one.commit)))
                }
                Some(last) => (
                    LiveState::Blocked,
                    format!("it serves {}, and the last deployment that succeeded carried {}", short(&one.commit), short(&last.commit)),
                ),
                None => (LiveState::Unknown, "it answered with this revision; no deployment of it is on record here".into()),
            };
            let mut served = node(LiveKind::Served, id.clone(), &repo.name, environment.to_string(), what, ("delivery", one.key()));
            delivered(&mut served, one);
            served.at = Some(one.observed);
            self.add(served);
            if let Some(last) = expected.filter(|last| last.commit == one.commit) {
                self.join(&last.id, &id, LiveRelation::Delivered, format!("the same commit {}", short(&one.commit)), "delivery");
            }
        }
    }
}

/// What an environment was last deployed with.
struct Deployed {
    id: String,
    commit: String,
    at: f64,
}

struct Deployment<'a> {
    id: String,
    /// Another took its place since.
    replaced: bool,
    environment: String,
    commit: String,
    state: LiveState,
    at: f64,
    url: String,
    digest: String,
    source: &'a str,
    evidence: String,
}

impl Deployment<'_> {
    fn said(said: &DeliveryObservation) -> Deployment<'static> {
        let state = match said.state {
            // One another replaced had succeeded.
            DeliveryState::Succeeded | DeliveryState::Superseded => LiveState::Passed,
            DeliveryState::Failed => LiveState::Failed,
            DeliveryState::Cancelled => LiveState::Cancelled,
            DeliveryState::Pending => LiveState::Waiting,
            DeliveryState::Running => LiveState::Active,
            _ => LiveState::Unknown,
        };
        Deployment {
            id: said.source_id.clone(),
            replaced: said.state == DeliveryState::Superseded,
            environment: said.environment.clone(),
            commit: said.commit.clone(),
            state,
            at: said.at,
            url: said.url.clone(),
            digest: said.digest.clone(),
            source: "delivery",
            evidence: said.key(),
        }
    }

    fn ran(run: &RunView, environment: String) -> Deployment<'static> {
        Deployment {
            id: run.id.clone(),
            replaced: false,
            environment,
            commit: run.code.commit.clone(),
            state: run_state(run.state),
            at: when(run),
            url: run.requester.labels.get("url").cloned().unwrap_or_default(),
            digest: run.requester.labels.get("digest").cloned().unwrap_or_default(),
            source: "ledger",
            evidence: run.id.clone(),
        }
    }

    fn node(&self, id: String, repo: &Repo, rolled_back: Option<&Deployment>) -> LiveNode {
        let label = if self.environment.is_empty() { "deployment".to_string() } else { self.environment.clone() };
        let mut why = match self.state {
            LiveState::Passed => "it succeeded; what is served is seen apart".to_string(),
            LiveState::Failed => "it failed".into(),
            LiveState::Active => "it is under way".into(),
            LiveState::Waiting => "it waits to start".into(),
            LiveState::Cancelled => "it was cancelled".into(),
            _ => "its record does not say how it went".into(),
        };
        let mut one = node(LiveKind::Deployment, id, &repo.name, label, (self.state, String::new()), (self.source, self.evidence.clone()));
        if let Some(before) = rolled_back {
            why = format!("{why}; a rollback: {} is older than {}, deployed before it", short(&self.commit), short(&before.commit));
            one.facts.insert("rollback of".into(), before.commit.clone());
        }
        one.why = why;
        one.commit.clone_from(&self.commit);
        one.at = Some(self.at);
        if self.url.starts_with("https://") {
            one.url.clone_from(&self.url);
        }
        for (name, value) in [("environment", &self.environment), ("digest", &self.digest)] {
            if !value.is_empty() {
                one.facts.insert(name.into(), value.clone());
            }
        }
        one
    }
}

/// What a run and its node share.
fn fill(one: &mut LiveNode, run: &RunView) {
    one.commit.clone_from(&run.code.commit);
    (one.started, one.at) = (run.started, Some(when(run)));
    if let Some(url) = run.requester.labels.get("url").filter(|u| u.starts_with("https://")) {
        one.url.clone_from(url);
    }
    if run.run_seconds > 0.0 {
        one.facts.insert("seconds".into(), format!("{:.0}", run.run_seconds));
    }
}

fn delivered(one: &mut LiveNode, said: &DeliveryObservation) {
    one.commit.clone_from(&said.commit);
    one.at = Some(said.at);
    one.url.clone_from(&said.url);
    for (name, value) in [("merged as", &said.merge_commit), ("into", &said.target), ("environment", &said.environment), ("digest", &said.digest)] {
        if !value.is_empty() {
            one.facts.insert(name.into(), value.clone());
        }
    }
    one.facts.insert("asked at".into(), format!("{:.0}", said.observed));
}
