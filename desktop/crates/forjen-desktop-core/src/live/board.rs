//! The live flow as pieces of work: who works, on which change, how far it has come and what it needs.
//! A piece is what one session (or planned change) works on, in as many repositories as it does; a change
//! nobody is on is a piece of its own. Each is put together only from FORJEN's relations.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::live::{LiveFlow, LiveKind, LiveNode, LiveRelation, LiveState};

use crate::i18n::{later, tr, trn};
use crate::trf;

/// A change is followed through these, in this order.
pub const STEPS: [&str; 5] = [later("Code"), later("Checks"), later("Proposed"), later("Merged"), later("Released")];
/// A provider's answer older than this says nothing of now, in seconds.
const RECENT: f64 = 86_400.;
const NOBODY: &str = later("Nobody on it");

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    NeedsYou,
    Working,
    /// Something was made, it is not merged and nobody is on it.
    Stopped,
    Merged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing on record says it happened.
    NotYet,
    Now,
    Done,
    Failed,
}

/// One repository's part of a piece of work.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// The node it stands for: its working tree, or what was proposed when the tree is gone.
    pub id: String,
    pub repo: String,
    /// The branch, as git names it.
    pub branch: String,
    pub steps: [Step; 5],
    /// Where it is, in a few words.
    pub says: String,
    /// What ran on it, was proposed from it and holds it: nodes, to read more of.
    pub checks: Vec<String>,
    pub proposed: Vec<String>,
    pub merged: Vec<String>,
    pub released: Vec<String>,
    pub at: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    /// Who works on it, or its only part.
    pub id: String,
    pub title: String,
    pub group: Group,
    /// Who, and what they are doing.
    pub who: String,
    /// What it asks of a person; empty when nothing.
    pub needs: String,
    pub parts: Vec<Part>,
    /// Parts of it that are merged already, when others are not.
    pub merged: usize,
    pub at: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    pub work: Vec<Work>,
    /// Stopped before the window the document covers: counted, and shown when asked for.
    pub older: Vec<Work>,
    /// What is left out, in words.
    pub left_out: Vec<String>,
}

impl Board {
    pub fn of(&self, group: Group) -> impl Iterator<Item = &Work> {
        self.work.iter().filter(move |w| w.group == group)
    }

    pub fn part(&self, id: &str) -> Option<(&Work, &Part)> {
        self.work.iter().chain(&self.older).find_map(|w| w.parts.iter().find(|p| p.id == id).map(|p| (w, p)))
    }
}

impl Work {
    /// Whether what a person looks for is in its name, its repositories, its branches or who works on it.
    pub fn matches(&self, search: &str) -> bool {
        let search = search.trim().to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&search);
        has(&self.title) || has(&self.who) || self.parts.iter().any(|p| has(&p.repo) || has(&p.branch))
    }
}

/// A branch's name as words: without whose it is, nor the mark a tool put at its end, unless a single
/// word would be left, which names many.
pub fn title(branch: &str) -> String {
    let last = branch.rsplit('/').next().unwrap_or(branch);
    let mark = |w: &&str| w.len() >= 6 && w.chars().all(|c| c.is_ascii_hexdigit()) && w.chars().any(|c| c.is_ascii_digit());
    let (marks, mut words): (Vec<&str>, Vec<&str>) = last.split(['-', '_', ' ']).filter(|w| !w.is_empty()).partition(mark);
    if words.len() < 2 {
        words.extend(marks.first().map(|m| &m[..m.len().min(8)]));
    }
    sentence(&words.join(" "))
}

fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// A check's name: without the commit it ran on, the first command of several, short enough for a line.
pub fn check_name(label: &str) -> String {
    let label = match label.rsplit_once(' ') {
        Some((name, commit)) if commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit()) => name,
        _ => label,
    };
    let first = label.split("  ").next().unwrap_or(label);
    let cut: String = first.chars().take(40).collect();
    if cut.len() < first.len() { format!("{cut}…") } else { cut }
}

/// How the checks of what a change is at now stand.
#[derive(Clone, Copy)]
enum Checked<'a> {
    Not,
    Waiting(&'a LiveNode),
    Running(&'a LiveNode),
    /// By the check that failed, when it is known which.
    Failed(Option<&'a LiveNode>),
    Passed,
}

/// What FORJEN relates to a tree, or to a proposal whose tree is gone.
struct Evidence<'a> {
    of: &'a LiveNode,
    checks: Vec<&'a LiveNode>,
    proposed: Vec<&'a LiveNode>,
    merged: Vec<&'a LiveNode>,
    released: Vec<&'a LiveNode>,
}

impl<'a> Evidence<'a> {
    fn last_commit(&self) -> f64 {
        self.of.commits.iter().map(|c| c.at).fold(0., f64::max)
    }

    /// Whether something is of the commit it is at now: a check of an earlier one says nothing of this one.
    /// Without a commit on both sides, the moments are compared.
    fn current(&self, one: &LiveNode) -> bool {
        if self.of.commit.is_empty() || one.commit.is_empty() {
            return one.at.unwrap_or(0.) >= self.last_commit();
        }
        self.of.commit == one.commit
    }

    fn checked(&self) -> Checked<'a> {
        let find = |state: LiveState| self.checks.iter().copied().find(|c| c.state == state && self.current(c));
        let refused = || self.proposed.iter().any(|p| p.state == LiveState::Failed && self.current(p));
        let running = find(LiveState::Active).map(Checked::Running).or_else(|| find(LiveState::Waiting).map(Checked::Waiting));
        let failed = || find(LiveState::Failed).map(|c| Checked::Failed(Some(c))).or_else(|| refused().then_some(Checked::Failed(None)));
        let passed = || find(LiveState::Passed).map(|_| Checked::Passed);
        running.or_else(failed).or_else(passed).unwrap_or(Checked::Not)
    }

    fn is_merged(&self) -> bool {
        let closed = |p: &&LiveNode| p.kind == LiveKind::Pull && p.state == LiveState::Done;
        !self.merged.is_empty() || !self.released.is_empty() || self.proposed.iter().any(closed)
    }

    fn being_written(&self) -> bool {
        self.of.kind == LiveKind::Worktree && (uncommitted(self.of) > 0 || !made(self.of))
    }

    fn steps(&self) -> [Step; 5] {
        let done = |yes: bool| if yes { Step::Done } else { Step::NotYet };
        // Until its files are counted it is not known whether the code is all committed.
        let code = if uncounted(self.of) {
            Step::NotYet
        } else if self.being_written() {
            Step::Now
        } else {
            Step::Done
        };
        let check = match self.checked() {
            Checked::Not => Step::NotYet,
            Checked::Waiting(_) | Checked::Running(_) => Step::Now,
            Checked::Failed(_) => Step::Failed,
            Checked::Passed => Step::Done,
        };
        let awaited = !self.proposed.is_empty() && !self.is_merged() && check != Step::Failed;
        let offer = if awaited { Step::Now } else { done(!self.proposed.is_empty()) };
        [code, check, offer, done(self.is_merged()), done(!self.released.is_empty())]
    }

    /// Where it is, by the furthest that is known of it.
    fn says(&self) -> String {
        self.arrived().or_else(|| self.checking()).or_else(|| self.offered()).unwrap_or_else(|| self.written())
    }

    fn arrived(&self) -> Option<String> {
        if !self.released.is_empty() {
            return Some(tr("Released").into());
        }
        let into = self.merged.first().map(|b| short_branch(&b.label));
        let merged = || into.map_or_else(|| tr("Merged").to_string(), |branch| trf!("Merged into {branch}", branch = branch));
        let merged = (self.is_merged() && uncommitted(self.of) == 0).then(merged)?;
        Some(if uncounted(self.of) { trf!("{merged}; counting files not committed", merged = merged) } else { merged })
    }

    fn checking(&self) -> Option<String> {
        match self.checked() {
            Checked::Waiting(c) => Some(trf!("Waiting to run {check}", check = check_name(&c.label))),
            Checked::Running(c) => Some(trf!("Running {check}", check = check_name(&c.label))),
            Checked::Failed(Some(c)) => Some(sentence(&trf!("{check} failed", check = check_name(&c.label)))),
            Checked::Failed(None) => Some(tr("Its checks failed").into()),
            Checked::Not | Checked::Passed => None,
        }
    }

    fn offered(&self) -> Option<String> {
        let blocked = self.proposed.iter().find(|p| p.state == LiveState::Blocked);
        blocked.map(|p| sentence(&p.why)).or_else(|| (!self.proposed.is_empty()).then(|| tr("Proposed, not merged yet").into()))
    }

    fn written(&self) -> String {
        let dirty = uncommitted(self.of) as usize;
        if dirty > 0 {
            return trn(dirty, "{n} file not committed", "{n} files not committed");
        }
        if uncounted(self.of) {
            return tr("Counting files not committed").into();
        }
        if !made(self.of) {
            return tr("Nothing written yet").into();
        }
        match self.checked() {
            Checked::Passed => tr("Checked, not proposed yet"),
            _ if self.checks.is_empty() => tr("Not checked yet"),
            _ => tr("Changed since its last check"),
        }
        .into()
    }
}

struct Read<'a> {
    flow: &'a LiveFlow,
    nodes: BTreeMap<&'a str, &'a LiveNode>,
    from: BTreeMap<&'a str, Vec<(LiveRelation, &'a LiveNode)>>,
    to: BTreeMap<&'a str, Vec<(LiveRelation, &'a LiveNode)>>,
}

pub fn build(flow: &LiveFlow) -> Board {
    let read = Read::new(flow);
    let (mut mine, mut alone, unsaved) = read.trees();
    let (proposals, unread) = read.proposals();
    alone.extend(proposals);
    let owners = flow.nodes.iter().filter(|n| matches!(n.kind, LiveKind::Session | LiveKind::Change));
    let mut work: Vec<Work> = owners.filter_map(|o| read.owned(o, mine.remove(o.id.as_str()).unwrap_or_default())).collect();
    work.extend(alone.into_iter().map(|p| read.unowned(p)));
    let mut work = together(work);
    work.extend(read.broken());
    work.retain(|w| w.group != Group::Merged || w.at >= flow.since);
    work.sort_by(|a, b| a.group.cmp(&b.group).then(b.at.total_cmp(&a.at)).then_with(|| a.id.cmp(&b.id)));
    let (older, work) = work.into_iter().partition(|w| w.group == Group::Stopped && w.at < flow.since);
    let trees = || {
        trn(
            unsaved,
            "{n} older working tree with files not committed, untouched in this window",
            "{n} older working trees with files not committed, untouched in this window",
        )
    };
    let pulls = || {
        trn(
            unread,
            "{n} open pull request last read more than a day ago: they may be closed by now",
            "{n} open pull requests last read more than a day ago: they may be closed by now",
        )
    };
    let counting = flow.nodes.iter().filter(|n| n.kind == LiveKind::Worktree && uncounted(n)).count();
    let counted = || trn(counting, "Counting files not committed in {n} working tree", "Counting files not committed in {n} working trees");
    let left_out = (counting > 0).then(counted).into_iter().chain((unsaved > 0).then(trees)).chain((unread > 0).then(pulls)).collect();
    Board { work, older, left_out }
}

/// What several cards would say the same of is one: a change made on branches of one name (but for the mark
/// a tool put on each) once nobody has to act on it, and a repository several sessions only look into.
fn same(work: &Work) -> Option<String> {
    let one = match work.group {
        Group::Working => work.parts.is_empty(),
        Group::Stopped | Group::Merged => work.parts.iter().all(|p| title(&p.branch) == work.title),
        Group::NeedsYou => false,
    };
    one.then(|| format!("{:?} {}", work.group, work.title))
}

fn together(all: Vec<Work>) -> Vec<Work> {
    let mut out: BTreeMap<String, Vec<Work>> = BTreeMap::new();
    for one in all {
        out.entry(same(&one).unwrap_or_else(|| one.id.clone())).or_default().push(one);
    }
    out.into_values().filter_map(joined).collect()
}

/// Several cards as one, named by the last that moved.
fn joined(mut all: Vec<Work>) -> Option<Work> {
    if all.len() < 2 {
        return all.pop();
    }
    all.sort_by(|a, b| b.at.total_cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
    let who = people(&all);
    let mut rest = all.into_iter();
    let mut work = rest.next()?;
    work.who = who;
    for one in rest {
        work.merged += one.merged;
        work.parts.extend(one.parts);
    }
    work.parts.sort_by(|a, b| b.at.total_cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
    Some(work)
}

/// Who is on them: the only one, or how many and with what.
fn people(all: &[Work]) -> String {
    let on: Vec<&str> = all.iter().map(|w| w.who.as_str()).filter(|w| !w.starts_with(tr(NOBODY))).collect();
    match on.as_slice() {
        [] => all.first().map_or_else(String::new, |w| w.who.clone()),
        [one] => (*one).to_owned(),
        several => {
            let names: BTreeSet<&str> = several.iter().map(|w| w.split(',').next().unwrap_or(w)).collect();
            let sessions = trn(several.len(), "{n} session", "{n} sessions");
            trf!("{sessions} of {names}", sessions = sessions, names = names.into_iter().collect::<Vec<_>>().join(tr(" and ")))
        }
    }
}

/// Whether FORJEN has yet to count what a tree holds uncommitted: it is not known to be clean.
pub fn uncounted(tree: &LiveNode) -> bool {
    tree.facts.get("uncommitted").is_some_and(|n| n == "counting")
}

fn uncommitted(tree: &LiveNode) -> u32 {
    number(tree, "uncommitted")
}

fn number(node: &LiveNode, fact: &str) -> u32 {
    node.facts.get(fact).and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// Whether commits were made in a tree.
fn made(tree: &LiveNode) -> bool {
    !tree.commits.is_empty() || number(tree, "ahead") > 0
}

fn asked_at(node: &LiveNode) -> Option<f64> {
    node.facts.get("asked at")?.parse().ok()
}

fn ids(nodes: &[&LiveNode]) -> Vec<String> {
    nodes.iter().map(|n| n.id.clone()).collect()
}

fn short_branch(label: &str) -> &str {
    label.strip_prefix("origin/").unwrap_or(label)
}

impl<'a> Read<'a> {
    fn new(flow: &'a LiveFlow) -> Self {
        let nodes: BTreeMap<&str, &LiveNode> = flow.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let (mut from, mut to): (BTreeMap<&str, Vec<_>>, BTreeMap<&str, Vec<_>>) = Default::default();
        for edge in &flow.edges {
            if let (Some(a), Some(b)) = (nodes.get(edge.from.as_str()), nodes.get(edge.to.as_str())) {
                from.entry(a.id.as_str()).or_default().push((edge.relation, *b));
                to.entry(b.id.as_str()).or_default().push((edge.relation, *a));
            }
        }
        Read { flow, nodes, from, to }
    }

    fn ahead(&self, id: &str, relation: LiveRelation) -> impl Iterator<Item = &'a LiveNode> {
        self.from.get(id).into_iter().flatten().filter(move |(r, _)| *r == relation).map(|(_, n)| *n)
    }

    fn behind(&self, id: &str, relation: LiveRelation) -> impl Iterator<Item = &'a LiveNode> {
        self.to.get(id).into_iter().flatten().filter(move |(r, _)| *r == relation).map(|(_, n)| *n)
    }

    /// Who started what works somewhere: a session, or the planned change that started it.
    fn top(&self, mut one: &'a LiveNode) -> &'a LiveNode {
        for _ in 0..16 {
            let Some(above) = self.behind(&one.id, LiveRelation::Started).next() else { break };
            one = above;
        }
        one
    }

    /// Whose a tree is: of several that worked in it, who works now, else the last one.
    fn owner(&self, tree: &LiveNode) -> Option<&'a LiveNode> {
        let all = self.behind(&tree.id, LiveRelation::WorksIn).map(|w| self.top(w));
        let owners = all.filter(|o| matches!(o.kind, LiveKind::Session | LiveKind::Change));
        owners.max_by(|a, b| {
            let rank = |n: &LiveNode| (n.state == LiveState::Active, n.at.unwrap_or(0.));
            let ((x, s), (y, t)) = (rank(a), rank(b));
            x.cmp(&y).then(s.total_cmp(&t)).then_with(|| a.id.cmp(&b.id))
        })
    }

    /// The parts of who works on them, the ones nobody is on, and how many trees are left out.
    fn trees(&self) -> (BTreeMap<&'a str, Vec<Part>>, Vec<Part>, usize) {
        let (mut mine, mut alone, mut unsaved) = (BTreeMap::<&str, Vec<Part>>::new(), Vec::new(), 0);
        for tree in self.flow.nodes.iter().filter(|n| n.kind == LiveKind::Worktree && n.state != LiveState::Stale) {
            let part = self.part(tree);
            let dirty = uncommitted(tree) > 0;
            match self.owner(tree) {
                Some(owner) => mine.entry(owner.id.as_str()).or_default().push(part),
                None if made(tree) || part.steps[1] == Step::Now => alone.push(part),
                None if dirty && part.at >= self.flow.since => alone.push(part),
                None => unsaved += usize::from(dirty),
            }
        }
        (mine, alone, unsaved)
    }

    /// What was proposed from a tree that is no longer here stands by itself; and how many a provider was
    /// asked about too long ago to say so now.
    fn proposals(&self) -> (Vec<Part>, usize) {
        let proposed = self.flow.nodes.iter().filter(|n| matches!(n.kind, LiveKind::Candidate | LiveKind::Pull));
        let alone = proposed.filter(|n| self.behind(&n.id, LiveRelation::Offered).next().is_none());
        let (old, recent): (Vec<&LiveNode>, Vec<&LiveNode>) = alone.partition(|n| asked_at(n).is_some_and(|at| at < self.flow.at - RECENT));
        (recent.into_iter().map(|n| self.part(n)).collect(), old.iter().filter(|n| n.state != LiveState::Done).count())
    }

    fn evidence(&self, of: &'a LiveNode) -> Evidence<'a> {
        let proposed: Vec<&LiveNode> = if of.kind == LiveKind::Worktree { self.ahead(&of.id, LiveRelation::Offered).collect() } else { vec![of] };
        let mut holders = vec![of];
        holders.extend(proposed.iter().filter(|p| p.id != of.id));
        let reached = |relation| {
            let mut seen = BTreeSet::new();
            holders.iter().flat_map(|n| self.ahead(&n.id, relation)).filter(|n| seen.insert(n.id.as_str())).collect::<Vec<_>>()
        };
        let mut checks = reached(LiveRelation::Verified);
        checks.sort_by(|a, b| b.at.unwrap_or(0.).total_cmp(&a.at.unwrap_or(0.)).then_with(|| a.id.cmp(&b.id)));
        Evidence { of, checks, merged: reached(LiveRelation::Integrated), released: reached(LiveRelation::Delivered), proposed }
    }

    fn part(&self, of: &'a LiveNode) -> Part {
        let seen = self.evidence(of);
        Part {
            id: of.id.clone(),
            repo: of.repo.clone(),
            branch: short_branch(&of.label).to_string(),
            steps: seen.steps(),
            says: seen.says(),
            checks: ids(&seen.checks),
            proposed: ids(&seen.proposed),
            merged: ids(&seen.merged),
            released: ids(&seen.released),
            at: seen.checks.iter().chain([&of]).filter_map(|n| n.at).chain([seen.last_commit()]).fold(0., f64::max),
        }
    }

    /// Whether a part has nothing left to do before it is merged.
    fn settled(&self, part: &Part) -> bool {
        let tree = self.nodes.get(part.id.as_str());
        part.steps[3] == Step::Done && tree.is_none_or(|t| uncommitted(t) == 0)
    }

    fn owned(&self, owner: &'a LiveNode, parts: Vec<Part>) -> Option<Work> {
        // A checkout somebody only read in is not work, unless they are in it now.
        let has_work = |p: &Part| self.nodes.get(p.id.as_str()).is_some_and(|t| made(t) || uncommitted(t) > 0);
        let (worked, empty): (Vec<Part>, Vec<Part>) = parts.into_iter().partition(has_work);
        let asks = self.asks(owner);
        let parts = match asks {
            Some((Group::Working, _)) if worked.is_empty() => empty,
            _ => worked,
        };
        if parts.is_empty() && asks.is_none() {
            return None;
        }
        let at = parts.iter().map(|p| p.at).chain(owner.at).fold(0., f64::max);
        let (settled, open): (Vec<Part>, Vec<Part>) = parts.into_iter().partition(|p| self.settled(p));
        let (group, needs) = asks.unwrap_or_else(|| self.standing(&open));
        let (mut parts, merged) = if open.is_empty() { (settled, 0) } else { (open, settled.len()) };
        let title = self.name(owner, &parts);
        let rank = |p: &Part| (p.steps[1] != Step::Failed, p.steps[1] != Step::Now);
        parts.sort_by(|a, b| rank(a).cmp(&rank(b)).then(b.at.total_cmp(&a.at)).then_with(|| a.id.cmp(&b.id)));
        Some(Work { id: owner.id.clone(), title, group, who: self.who(owner), needs, parts, merged, at })
    }

    /// What who works on it says by itself, whatever its parts say; nothing once it stopped.
    fn asks(&self, owner: &LiveNode) -> Option<(Group, String)> {
        match owner.state {
            LiveState::Blocked => Some((Group::NeedsYou, trf!("{who} is waiting for your answer", who = self.provider(owner)))),
            LiveState::Failed => Some((Group::NeedsYou, sentence(&owner.why))),
            LiveState::Active | LiveState::Waiting => Some((Group::Working, String::new())),
            _ => None,
        }
    }

    /// How the parts that are not settled stand when nobody is on them.
    fn standing(&self, open: &[Part]) -> (Group, String) {
        if open.is_empty() {
            return (Group::Merged, String::new());
        }
        if let Some(p) = open.iter().find(|p| p.steps[1] == Step::Failed) {
            return (Group::NeedsYou, trf!("{what} in {repo}, and nobody is on it", what = p.says, repo = p.repo));
        }
        if let Some(p) = open.iter().find(|p| self.waits(p)) {
            return (Group::NeedsYou, trf!("{what} in {repo}", what = p.says, repo = p.repo));
        }
        let running = open.iter().any(|p| p.steps[1] == Step::Now);
        (if running { Group::Working } else { Group::Stopped }, String::new())
    }

    /// Whether it was proposed and waits for someone.
    fn waits(&self, part: &Part) -> bool {
        part.steps[3] != Step::Done && part.proposed.iter().any(|id| self.nodes.get(id.as_str()).is_some_and(|n| n.state == LiveState::Blocked))
    }

    fn unowned(&self, part: Part) -> Work {
        let open = if self.settled(&part) { &[][..] } else { std::slice::from_ref(&part) };
        let (group, needs) = self.standing(open);
        let who = if group == Group::Working { trf!("{nobody}, a check is running", nobody = tr(NOBODY)) } else { tr(NOBODY).into() };
        Work { id: part.id.clone(), title: self.called(&part), group, who, needs, at: part.at, parts: vec![part], merged: 0 }
    }

    /// A planned change has a name; a session's work is called as the branch most of it is on.
    fn name(&self, owner: &LiveNode, parts: &[Part]) -> String {
        if owner.kind == LiveKind::Change {
            return title(&owner.label);
        }
        let mut names: BTreeMap<&str, (usize, f64)> = BTreeMap::new();
        // The repository's own checkout names no work: it names a piece only when there is nothing else.
        let own: Vec<&Part> = parts.iter().filter(|p| !self.is_main(p)).collect();
        let named = if own.is_empty() { parts.iter().collect() } else { own };
        for part in named {
            let one = names.entry(part.branch.as_str()).or_insert((0, 0.));
            *one = (one.0 + 1, one.1.max(part.at));
        }
        let most = names.into_iter().max_by(|(_, a), (_, b)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))).map(|(name, _)| name);
        match most.and_then(|name| parts.iter().find(|p| p.branch == name)) {
            Some(part) => self.called(part),
            None if owner.repo.is_empty() => tr("Outside the repositories").to_string(),
            None => trf!("Looking into {repo}", repo = owner.repo),
        }
    }

    /// What a part is called by itself: the repository's own checkout is on a branch that names no work.
    fn called(&self, part: &Part) -> String {
        if self.is_main(part) { trf!("Directly on {branch} of {repo}", branch = part.branch, repo = part.repo) } else { title(&part.branch) }
    }

    fn is_main(&self, part: &Part) -> bool {
        self.nodes.get(part.id.as_str()).is_some_and(|t| t.facts.contains_key("main checkout"))
    }

    fn provider(&self, owner: &LiveNode) -> String {
        let provider = owner.facts.get("provider").unwrap_or(&owner.source);
        match provider.as_str() {
            "claude-code" => "Claude Code",
            "codex" => "Codex",
            "rein" => "REIN",
            other => other,
        }
        .to_string()
    }

    fn who(&self, owner: &LiveNode) -> String {
        let name = self.provider(owner);
        let mut helpers = 0;
        let mut next = vec![owner.id.as_str()];
        let mut seen = BTreeSet::new();
        while let Some(id) = next.pop() {
            for one in self.ahead(id, LiveRelation::Started).filter(|n| seen.insert(n.id.as_str())) {
                helpers += usize::from(one.kind == LiveKind::Agent && one.state == LiveState::Active);
                next.push(one.id.as_str());
            }
        }
        let doing = match owner.state {
            LiveState::Active if helpers > 0 => trn(helpers, "working with {n} helper", "working with {n} helpers"),
            LiveState::Active => tr("working now").into(),
            LiveState::Waiting => tr("waiting its turn").into(),
            LiveState::Blocked => tr("stopped, waiting for you").into(),
            LiveState::Idle => tr("finished its turn, still open").into(),
            LiveState::Done | LiveState::Passed => tr("closed").into(),
            LiveState::Failed => tr("failed").into(),
            LiveState::Cancelled => tr("stopped").into(),
            LiveState::Stale | LiveState::Unknown => tr("not known if it is still on it").into(),
        };
        format!("{name}, {doing}")
    }

    /// Branches everybody shares whose last checks failed, and deliveries that did.
    fn broken(&self) -> Vec<Work> {
        let of = self.flow.nodes.iter().filter(|n| n.state == LiveState::Failed && n.at.is_some_and(|at| at >= self.flow.since));
        let one = |n: &LiveNode| {
            let title = match n.kind {
                LiveKind::Verification => {
                    let branch = self.behind(&n.id, LiveRelation::Verified).find(|b| b.kind == LiveKind::Branch)?;
                    sentence(&trf!("{check} is failing on {branch}", check = check_name(&n.label), branch = short_branch(&branch.label)))
                }
                LiveKind::Deployment => trf!("The delivery to {place} failed", place = n.label),
                _ => return None,
            };
            let (id, at) = (n.id.clone(), n.at.unwrap_or(0.));
            Some(Work { id, title, group: Group::NeedsYou, who: n.repo.clone(), needs: sentence(&n.why), parts: vec![], merged: 0, at })
        };
        of.filter_map(one).collect()
    }
}
