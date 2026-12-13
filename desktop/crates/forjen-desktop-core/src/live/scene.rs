//! What is in view at each level, and what is drawn as one: the organization shows each repository as a
//! lane of counts, a repository shows its things with what ended folded, a session shows everything its
//! work reached. Folding is of the picture only: each group keeps the things it stands for.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::live::{LiveFlow, LiveKind, LiveNode, LiveRelation, LiveState};

use super::{kind_name, weight};

/// Which part of the development cycle a thing belongs to: its column, from who works to what is served.
pub const STAGES: [&str; 8] = ["Sessions", "Agents", "Work", "Offered", "Verified", "Integrated", "Released", "Served"];

/// The column of what is integrated: what a person compares with the released and the served.
const INTEGRATED: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Level {
    #[default]
    Organization,
    Repository(String),
    /// A session (or a planned change) by its node's id.
    Session(String),
}

/// What a person asked to see.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Only {
    #[default]
    Everything,
    /// Work in progress or waiting.
    UnderWay,
    /// Blocked, failed, or contradicted.
    Attention,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub level: Level,
    pub only: Only,
    pub search: String,
    /// Groups a person opened, by the group's id.
    pub open: BTreeSet<String>,
}

/// Something drawn: one thing FORJEN named, or a group of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The node's id, or the group's.
    pub id: String,
    pub kind: LiveKind,
    pub lane: usize,
    pub stage: usize,
    pub label: String,
    pub detail: String,
    pub state: LiveState,
    /// The nodes it stands for: one, unless it is a group.
    pub members: Vec<String>,
    /// Verifications of it that passed, that did not, and that run or wait.
    pub checks: [u32; 3],
    /// Whether a certification of exactly what it is at is on record.
    pub certified: bool,
}

impl Item {
    /// What is said under its name: whether its exact tree is certified, its checks, and what is its own.
    pub fn says(&self) -> String {
        let [passed, failed, open] = self.checks;
        let checks = [(passed, "passed"), (failed, "not passed"), (open, "running")];
        let checks: Vec<String> = checks.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
        let certified = self.certified.then(|| "certified".to_string());
        let checks = (!checks.is_empty()).then(|| format!("checks: {}", checks.join(", ")));
        certified.into_iter().chain(checks).chain([self.detail.clone()]).collect::<Vec<_>>().join(" · ")
    }

    pub fn is_group(&self) -> bool {
        self.members.len() > 1 || self.id.starts_with("group:")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub relation: LiveRelation,
    /// How many relations it stands for.
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub items: Vec<Item>,
    pub links: Vec<Link>,
    /// A repository each, by name; the last may be what spans several.
    pub lanes: Vec<Lane>,
    /// Repositories with nothing to show, named apart.
    pub quiet: Vec<String>,
    /// Every thing is a count and a word: each takes less room.
    pub counts: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub repo: String,
    pub state: LiveState,
    pub why: String,
}

pub fn under_way(state: LiveState) -> bool {
    matches!(state, LiveState::Active | LiveState::Waiting)
}

pub fn needs_attention(state: LiveState) -> bool {
    matches!(state, LiveState::Blocked | LiveState::Failed | LiveState::Stale)
}

fn stage(node: &LiveNode, production: &BTreeSet<&str>) -> usize {
    match node.kind {
        LiveKind::Repository | LiveKind::Session | LiveKind::Change => 0,
        LiveKind::Agent | LiveKind::Task => 1,
        LiveKind::Worktree => 2,
        LiveKind::Candidate | LiveKind::Pull => 3,
        LiveKind::Verification => 4,
        LiveKind::Branch if production.contains(node.id.as_str()) => 6,
        LiveKind::Branch => INTEGRATED,
        LiveKind::Release | LiveKind::Deployment => 6,
        LiveKind::Served => 7,
    }
}

/// Everything a thing's work came from and reached, following the relations both ways without turning
/// back: what started it and what it led to, never its siblings. A branch is where it stops: that a branch
/// is released does not say that everything in it was, only FORJEN's own relation of this thing does.
pub fn path(flow: &LiveFlow, from: &str) -> BTreeSet<String> {
    let branches: BTreeSet<&str> = flow.nodes.iter().filter(|n| n.kind == LiveKind::Branch).map(|n| n.id.as_str()).collect();
    let mut out = BTreeSet::from([from.to_string()]);
    for forward in [true, false] {
        let mut beside: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for edge in &flow.edges {
            let (here, there) = if forward { (&edge.from, &edge.to) } else { (&edge.to, &edge.from) };
            beside.entry(here).or_default().push(there);
        }
        let mut next = vec![from];
        while let Some(id) = next.pop() {
            for there in beside.get(id).into_iter().flatten() {
                if out.insert((*there).to_string()) && !branches.contains(there) {
                    next.push(there);
                }
            }
        }
    }
    out
}

struct Builder<'a> {
    flow: &'a LiveFlow,
    view: &'a View,
    nodes: BTreeMap<&'a str, &'a LiveNode>,
    /// The branches releases are made from: what an integration branch delivers to.
    production: BTreeSet<&'a str>,
    /// What each node was verified by.
    checks: BTreeMap<&'a str, [u32; 3]>,
    /// Who started each agent or task, up to its session.
    session: BTreeMap<&'a str, &'a str>,
}

pub fn build(flow: &LiveFlow, view: &View) -> Scene {
    let builder = Builder::new(flow, view);
    let shown = builder.shown();
    let (lanes, quiet) = builder.lanes(&shown);
    let place: BTreeMap<&str, usize> = lanes.iter().enumerate().map(|(i, l)| (l.repo.as_str(), i)).collect();
    let mut items: BTreeMap<String, Item> = BTreeMap::new();
    let mut of: BTreeMap<&str, String> = BTreeMap::new();
    let folds = builder.folds(&shown);
    for node in &shown {
        let Some(lane) = place.get(node.repo.as_str()) else { continue };
        let id = folds.get(node.id.as_str()).cloned().unwrap_or_else(|| node.id.clone());
        of.insert(&node.id, id.clone());
        match items.entry(id) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                let item = builder.item(slot.key(), node, *lane);
                slot.insert(item);
            }
            std::collections::btree_map::Entry::Occupied(mut slot) => builder.join(slot.get_mut(), node),
        }
    }
    let mut items: Vec<Item> = items.into_values().collect();
    items.iter_mut().filter(|i| i.is_group()).for_each(|i| builder.name_group(i));
    let links = builder.links(&items, &of);
    Scene { items, links, lanes, quiet, counts: view.level == Level::Organization }
}

impl<'a> Builder<'a> {
    fn new(flow: &'a LiveFlow, view: &'a View) -> Self {
        let kinds: BTreeMap<&str, &LiveNode> = flow.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let is = |id: &str, kind: LiveKind| kinds.get(id).is_some_and(|n| n.kind == kind);
        let production = flow
            .edges
            .iter()
            .filter(|e| e.relation == LiveRelation::Delivered && is(&e.from, LiveKind::Branch) && is(&e.to, LiveKind::Branch))
            .map(|e| e.to.as_str())
            .collect();
        let mut checks: BTreeMap<&str, [u32; 3]> = BTreeMap::new();
        for edge in flow.edges.iter().filter(|e| e.relation == LiveRelation::Verified) {
            let Some(run) = kinds.get(edge.to.as_str()) else { continue };
            let at = match run.state {
                LiveState::Passed => 0,
                LiveState::Active | LiveState::Waiting => 2,
                _ => 1,
            };
            checks.entry(&edge.from).or_default()[at] += 1;
        }
        let started: BTreeMap<&str, &str> =
            flow.edges.iter().filter(|e| e.relation == LiveRelation::Started).map(|e| (e.to.as_str(), e.from.as_str())).collect();
        let session = flow
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, LiveKind::Agent | LiveKind::Task))
            .filter_map(|n| {
                let mut top = *started.get(n.id.as_str())?;
                for _ in 0..16 {
                    let Some(above) = started.get(top) else { break };
                    top = above;
                }
                Some((n.id.as_str(), top))
            })
            .collect();
        Builder { flow, view, nodes: kinds, production, checks, session }
    }

    /// The nodes of the level that pass the filters.
    fn shown(&self) -> Vec<&'a LiveNode> {
        let level = self.level();
        let search = self.view.search.trim().to_lowercase();
        let nodes = self.flow.nodes.iter().filter(|n| n.kind != LiveKind::Repository && level.as_ref().is_none_or(|l| l.contains(&n.id)));
        nodes.filter(|n| self.asked(n) && (search.is_empty() || matches(n, &search))).collect()
    }

    /// The nodes the level is about; none said means all of them.
    fn level(&self) -> Option<BTreeSet<String>> {
        match &self.view.level {
            Level::Organization => None,
            Level::Repository(name) => {
                let mine = self.flow.nodes.iter().filter(|n| n.repo == *name).map(|n| n.id.clone());
                Some(mine.chain(self.reaching(name).into_iter().map(str::to_owned)).collect())
            }
            Level::Session(id) => Some(path(self.flow, id)),
        }
    }

    fn asked(&self, node: &LiveNode) -> bool {
        match self.view.only {
            Only::Everything => true,
            Only::UnderWay => under_way(node.state),
            Only::Attention => needs_attention(node.state) || self.checks.get(node.id.as_str()).is_some_and(|c| c[1] > 0),
        }
    }

    /// What is of no repository, or of another one, and works in this one.
    fn reaching(&self, repo: &str) -> BTreeSet<&'a str> {
        let mine: BTreeSet<&str> = self.flow.nodes.iter().filter(|n| n.repo == repo).map(|n| n.id.as_str()).collect();
        self.flow
            .edges
            .iter()
            .filter(|e| matches!(e.relation, LiveRelation::WorksIn | LiveRelation::Started) && mine.contains(e.to.as_str()))
            .map(|e| e.from.as_str())
            .collect()
    }

    fn lanes(&self, shown: &[&LiveNode]) -> (Vec<Lane>, Vec<String>) {
        let used: BTreeSet<&str> = shown.iter().filter(|n| self.speaks(n)).map(|n| n.repo.as_str()).collect();
        let mut lanes = Vec::new();
        let mut quiet = Vec::new();
        let mut repos: Vec<&LiveNode> = self.flow.nodes.iter().filter(|n| n.kind == LiveKind::Repository).collect();
        repos.sort_by(|a, b| a.repo.cmp(&b.repo));
        for repo in repos {
            if used.contains(repo.repo.as_str()) {
                lanes.push(Lane { repo: repo.repo.clone(), state: repo.state, why: repo.why.clone() });
            } else if self.view.level == Level::Organization && !self.narrowed() {
                quiet.push(repo.repo.clone());
            }
        }
        if used.contains("") {
            lanes.push(Lane { repo: String::new(), state: LiveState::Idle, why: "what works in more than one repository".into() });
        }
        (lanes, quiet)
    }

    /// Whether something else than everything was asked for: a repository left out then has nothing that
    /// matches, which is not to have nothing pending.
    fn narrowed(&self) -> bool {
        self.view.only != Only::Everything || !self.view.search.trim().is_empty()
    }

    /// Whether a thing is reason enough to give its repository a lane in the organization's view: a branch
    /// and a working tree with nothing pending are in every repository.
    fn speaks(&self, node: &LiveNode) -> bool {
        if self.view.level != Level::Organization || self.narrowed() {
            return true;
        }
        match node.kind {
            // One with nothing going on is in every repository; one that runs or failed is news.
            LiveKind::Branch | LiveKind::Verification => under_way(node.state) || needs_attention(node.state),
            LiveKind::Worktree => node.state != LiveState::Idle || pending(node),
            _ => true,
        }
    }

    /// Which nodes are drawn as one, and as which group.
    fn folds(&self, shown: &[&'a LiveNode]) -> BTreeMap<&'a str, String> {
        let mut groups: BTreeMap<String, Vec<&'a str>> = BTreeMap::new();
        for node in shown {
            if let Some(group) = self.fold(node) {
                groups.entry(group).or_default().push(&node.id);
            }
        }
        let searching = !self.view.search.trim().is_empty() && self.view.level != Level::Organization;
        let folded = groups.into_iter().filter(|(id, of)| of.len() > 1 && !searching && !self.view.open.contains(id));
        folded.flat_map(|(id, of)| of.into_iter().map(move |node| (node, id.clone()))).collect()
    }

    fn fold(&self, node: &LiveNode) -> Option<String> {
        let name = kind_name(node.kind).0;
        if self.view.level == Level::Organization {
            return Some(format!("group:{}:{}:{name}", node.repo, stage(node, &self.production)));
        }
        let ended = !under_way(node.state) && !needs_attention(node.state);
        match node.kind {
            LiveKind::Agent | LiveKind::Task if ended => {
                Some(format!("group:{}:{name}:{}", node.repo, self.session.get(node.id.as_str()).unwrap_or(&"")))
            }
            LiveKind::Worktree if ended && !pending(node) => Some(format!("group:{}:{name}", node.repo)),
            LiveKind::Session if node.state == LiveState::Done => Some(format!("group:{}:{name}", node.repo)),
            LiveKind::Pull | LiveKind::Candidate | LiveKind::Release if ended => Some(format!("group:{}:{name}", node.repo)),
            LiveKind::Verification if ended => {
                let of = self.flow.edges.iter().find(|e| e.relation == LiveRelation::Verified && e.to == node.id);
                Some(format!("group:{}:{name}:{}", node.repo, of.map_or("", |e| e.from.as_str())))
            }
            _ => None,
        }
    }

    fn item(&self, id: &str, node: &LiveNode, lane: usize) -> Item {
        Item {
            id: id.to_string(),
            kind: node.kind,
            lane,
            stage: stage(node, &self.production),
            label: match node.label.split_once('/') {
                // Which remote a branch is of takes the room of its name.
                Some((_, name)) if node.kind == LiveKind::Branch && self.view.level == Level::Organization => name.to_string(),
                _ => node.label.clone(),
            },
            detail: detail(node),
            state: node.state,
            members: vec![node.id.clone()],
            checks: self.checks.get(node.id.as_str()).copied().unwrap_or_default(),
            certified: node.certified == Some(forjen_contract::live::LiveCertified::Exact),
        }
    }

    fn join(&self, item: &mut Item, node: &LiveNode) {
        item.members.push(node.id.clone());
        if weight(node.state) > weight(item.state) {
            item.state = node.state;
        }
        for (sum, n) in item.checks.iter_mut().zip(self.checks.get(node.id.as_str()).copied().unwrap_or_default()) {
            *sum += n;
        }
        item.certified = false;
    }

    /// A group says how many things it holds and how many of them are as the group is drawn.
    fn name_group(&self, item: &mut Item) {
        let mut states: BTreeMap<LiveState, usize> = BTreeMap::new();
        for node in item.members.iter().filter_map(|id| self.nodes.get(id.as_str())) {
            *states.entry(node.state).or_default() += 1;
        }
        let mut states: Vec<(LiveState, usize)> = states.into_iter().collect();
        states.sort_by_key(|(state, _)| std::cmp::Reverse(weight(*state)));
        // A count among many has room for a short word.
        let what = match item.kind {
            LiveKind::Worktree if self.view.level == Level::Organization => "trees",
            LiveKind::Verification if self.view.level == Level::Organization => "checks",
            LiveKind::Pull if self.view.level == Level::Organization => "requests",
            kind => kind_name(kind).1,
        };
        item.label = format!("{} {what}", item.members.len());
        item.detail = states.iter().take(3).map(|(s, n)| format!("{n} {}", super::state_name(*s))).collect::<Vec<_>>().join(" · ");
    }

    fn links(&self, items: &[Item], of: &BTreeMap<&str, String>) -> Vec<Link> {
        let index: BTreeMap<&str, usize> = items.iter().enumerate().map(|(i, item)| (item.id.as_str(), i)).collect();
        let mut links: BTreeMap<(usize, usize), Link> = BTreeMap::new();
        for edge in &self.flow.edges {
            let at = |id: &str| of.get(id).and_then(|item| index.get(item.as_str())).copied();
            let (Some(from), Some(to)) = (at(&edge.from), at(&edge.to)) else { continue };
            // A branch's own checks are said on the branch: an arrow back would cross everything.
            let back = edge.relation == LiveRelation::Verified && items[from].stage > items[to].stage;
            // What a tree's work reached past its branch lights on its path; its arrow would run along the branch's.
            let along = edge.relation == LiveRelation::Delivered && items[from].stage < INTEGRATED;
            if from != to && !back && !along {
                links.entry((from, to)).and_modify(|l| l.count += 1).or_insert(Link { from, to, relation: edge.relation, count: 1 });
            }
        }
        links.into_values().collect()
    }
}

/// A working tree with something in it that is not integrated.
pub fn pending(node: &LiveNode) -> bool {
    node.facts.get("uncommitted").is_some_and(|n| n != "0") || node.facts.get("integrated").is_some_and(|i| i == "not yet")
}

fn matches(node: &LiveNode, search: &str) -> bool {
    let commit = search.len() >= 4 && (node.commit.starts_with(search) || node.commits.iter().any(|c| c.commit.starts_with(search)));
    commit || [&node.label, &node.repo, &node.why, &node.evidence].iter().any(|text| text.to_lowercase().contains(search))
}

/// The line under a thing's name: what is most its own.
fn detail(node: &LiveNode) -> String {
    let fact = |name: &str| node.facts.get(name).filter(|v| !v.is_empty() && *v != "0");
    let short = |commit: &str| commit.get(..9).unwrap_or(commit).to_string();
    match node.kind {
        LiveKind::Worktree => {
            let made = (!node.commits.is_empty()).then(|| format!("{} commit{}", node.commits.len(), if node.commits.len() == 1 { "" } else { "s" }));
            let parts = [made, fact("uncommitted").map(|n| format!("{n} uncommitted"))];
            let said = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
            if said.is_empty() { node.why.clone() } else { said }
        }
        LiveKind::Session | LiveKind::Agent | LiveKind::Task => fact("model").map_or_else(|| node.why.clone(), |m| format!("{m} · {}", node.why)),
        LiveKind::Branch | LiveKind::Deployment | LiveKind::Served | LiveKind::Release if !node.commit.is_empty() => {
            format!("{} · {}", short(&node.commit), node.why)
        }
        _ => node.why.clone(),
    }
}
