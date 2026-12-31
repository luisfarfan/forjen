//! The repositories watched: which they are, and what git says of each, asked again only when one of the
//! files git writes as it works has changed (a commit, a checkout, a fetch, a new working tree).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use forjen_contract::harness::FlowRefs;
use forjen_contract::live::{LiveCommit, LiveFlow};
use forjen_lab::live::graph::{self, Ancestry, Candidate, Stage, Tip, Tree};
use forjen_lab::live::reflog;
use forjen_static::vcs::Repo;
use forjen_static::vcs::ancestry::Ancestry as History;
use forjen_static::vcs::refs::Ref;

use super::{Stamp, stamp};
use crate::context::Ctx;

/// Working trees and candidates read of one repository.
const TREES: usize = 200;
const CANDIDATES: usize = 40;
/// Commits listed for one working tree.
const COMMITS: usize = 20;
/// Seconds after which a repository is read again though nothing was seen to change, and after which the
/// uncommitted work of a tree somebody is in is counted again: no file of git says that it changed.
const AGAIN: f64 = 300.0;
const COUNT_AGAIN: f64 = 5.0;
/// How long one question to git may take: past it the answer is not known, and the rest goes on.
const LIMIT: std::time::Duration = std::time::Duration::from_secs(20);
/// Questions git answers at once, of all the repositories together, and never more than the machine has
/// cores. More gains little (docs/evidence/live-flow.md) and takes the machine from who works on it.
const READERS: usize = 8;

pub struct Watched {
    pub root: PathBuf,
    pub common: PathBuf,
    git: Repo,
    declared: String,
    stamps: Vec<Option<Stamp>>,
    read_at: f64,
    counted: f64,
    /// What each tree held uncommitted: when git last wrote there, when it was counted, how many.
    counts: BTreeMap<String, (Option<Stamp>, f64, Option<u32>)>,
    pub facts: graph::Repo,
}

/// What the refs of a repository say.
struct Refs {
    integration: Option<Tip>,
    production: Option<Tip>,
    pending: Option<u32>,
    candidates: Vec<Candidate>,
    trees: Vec<Tree>,
}

/// What was asked for, as repositories; and those left out, with why.
pub struct Chosen {
    pub repos: Vec<Watched>,
    pub flow: FlowRefs,
    pub unknowns: Vec<String>,
}

/// The repositories of each directory: a harness root stands for itself and its fleet, any other for the
/// repository that holds it. One whose profile names another organization is left out.
pub fn choose(dirs: &[PathBuf]) -> Result<Chosen, String> {
    let active = crate::context::organization();
    let mut flow = FlowRefs::default();
    let (mut unknowns, mut others) = (Vec::new(), 0);
    let mut wanted: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        // The fleet and the refs of another organization are that one's: not even read for this one.
        if let Some(manifest) = crate::context::harness_manifest(dir)?.filter(|m| Some(m.org.as_str()) == active) {
            flow = manifest.flow;
            if dir.join("fleet.toml").is_file() {
                let (fleet, root) = crate::fleet::manifest(&dir.join("fleet.toml"))?;
                wanted.extend(fleet.repos.iter().map(|entry| root.join(&entry.path)));
            }
        }
        wanted.push(dir.clone());
    }
    let mut seen = BTreeSet::new();
    let mut repos = Vec::new();
    for dir in wanted {
        let shown = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ctx = match Ctx::locate(&dir) {
            Ok(ctx) => ctx,
            Err(why) => {
                unknowns.push(format!("{shown}: not read: {why}"));
                continue;
            }
        };
        let named = crate::context::profile_org(&ctx).or_else(|| crate::context::harness_manifest(&ctx.root).ok().flatten().map(|m| m.org));
        if named.as_deref() != active {
            others += 1;
            continue;
        }
        let declared = ctx.profile().ok().flatten().map(|p| p.project.integration_branch).unwrap_or_default();
        let (name, root) = (ctx.repo_name(), ctx.root.clone());
        let Some((mut git, common)) = ctx.repo.and_then(|git| git.common_dir().map(|common| (git, common))) else {
            unknowns.push(format!("{shown}: not a git repository"));
            continue;
        };
        if seen.insert(common.clone()) {
            git.limit = Some(LIMIT);
            let facts =
                graph::Repo { name, path: root.display().to_string(), remote: git.remote_name().unwrap_or_default(), ..graph::Repo::default() };
            repos.push(Watched {
                root,
                common,
                git,
                declared,
                stamps: Vec::new(),
                read_at: f64::MIN,
                counted: f64::MIN,
                counts: BTreeMap::new(),
                facts,
            });
        }
    }
    if others > 0 {
        // Not which, nor whose: one organization's document does not name another's repositories.
        unknowns.push(match active {
            Some(org) => format!("{others} repository(ies) left out: not of {org}, which was asked for"),
            None => format!("{others} repository(ies) left out: each is an organization's, and none was asked for"),
        });
    }
    unique_names(&mut repos);
    Ok(Chosen { repos, flow, unknowns })
}

/// Two repositories with one directory name are told apart by the directory above.
fn unique_names(repos: &mut [Watched]) {
    let mut count: BTreeMap<String, u32> = BTreeMap::new();
    repos.iter().for_each(|r| *count.entry(r.facts.name.clone()).or_default() += 1);
    for repo in repos.iter_mut().filter(|r| count[&r.facts.name] > 1) {
        repo.facts.name = repo.root.display().to_string();
    }
}

/// The directory of each tree's own git data: `.git` of the main one, `worktrees/<name>` of the others.
fn git_dir(common: &Path, tree: &Tree) -> Option<PathBuf> {
    if tree.main {
        return Some(common.to_path_buf());
    }
    let text = std::fs::read_to_string(Path::new(&tree.path).join(".git")).ok()?;
    Some(PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim()))
}

impl Watched {
    /// The files whose change says that git did something here.
    fn files(&self, flow: &FlowRefs) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = ["HEAD", "packed-refs", "FETCH_HEAD", "worktrees", "refs/heads", "refs/remotes/origin", "forjen/certified"]
            .iter()
            .map(|f| self.common.join(f))
            .collect();
        for tip in self.facts.integration.iter().chain(&self.facts.production) {
            out.push(self.common.join("logs/refs/remotes").join(&tip.name));
        }
        for pattern in [&flow.candidate, &flow.waiting, &flow.turn, &flow.rejected].into_iter().flatten() {
            let fixed = pattern.split('*').next().unwrap_or_default();
            let safe = fixed.starts_with("refs/") && !fixed.split('/').any(|part| part == "..");
            out.extend(safe.then(|| self.common.join(fixed)));
        }
        for dir in self.facts.trees.iter().filter(|t| !t.missing).filter_map(|t| git_dir(&self.common, t)) {
            out.extend(["HEAD", "logs/HEAD", "index"].map(|f| dir.join(f)));
        }
        out
    }

    fn due(&self, flow: &FlowRefs, now: f64) -> bool {
        now - self.read_at >= AGAIN || self.files(flow).iter().map(|f| stamp(f)).ne(self.stamps.iter().copied())
    }

    /// What its refs say, and the working trees git lists.
    fn refs(&self, flow: &FlowRefs, since: f64) -> Refs {
        // One question for every ref that matters, and one for those not integrated yet.
        let remote = |name: &String| format!("refs/remotes/origin/{name}");
        let named: Vec<String> = if self.declared.is_empty() { flow.integration.clone() } else { vec![self.declared.clone()] };
        let production = Some(&flow.production).filter(|p| !p.is_empty());
        let offered: Vec<String> = stages(flow).into_iter().flat_map(|(patterns, _)| patterns.iter().cloned()).collect();
        let wanted: Vec<String> = named.iter().chain(production).map(remote).chain(offered.iter().cloned()).collect();
        let listed = self.git.refs(&wanted, None);
        let tip = |name: &String| {
            let found = listed.iter().find(|r| r.name == remote(name))?;
            Some(Tip { name: format!("origin/{name}"), commit: found.commit.clone(), at: Some(found.at) })
        };
        let integration = named.iter().find_map(tip).or_else(|| self.detected());
        let production = production.and_then(tip).filter(|p| integration.as_ref().is_none_or(|i| i.name != p.name));
        let pending = match (&integration, &production) {
            (Some(from), Some(to)) => self.git.ahead(&to.commit, &from.commit),
            _ => None,
        };
        let open = self.git.refs(&offered, integration.as_ref().map(|t| t.commit.as_str()));
        let candidates = candidates(flow, &listed, &open, since);
        Refs { integration, production, pending, candidates, trees: self.listed() }
    }

    /// The working trees git lists, with nothing said yet of what is in them.
    fn listed(&self) -> Vec<Tree> {
        let records = self.git.worktree_records();
        let has_main = records.first().is_some_and(|r| !r.bare);
        let trees = records.into_iter().filter(|r| !r.bare).take(TREES).enumerate().map(|(at, record)| Tree {
            path: record.path,
            main: has_main && at == 0,
            branch: record.branch,
            head: record.head,
            missing: record.missing,
            ..Tree::default()
        });
        trees.collect()
    }

    /// The integration branch when nothing declares it, as `forjen verify` finds it.
    fn detected(&self) -> Option<Tip> {
        let name = self.git.integration_ref(&self.declared)?;
        let commit = self.git.resolve(&name)?;
        let at = self.git.refs(&[format!("refs/remotes/{name}"), format!("refs/heads/{name}")], None).first().map(|r| r.at);
        Some(Tip { name, commit, at })
    }

    /// A tree as listed, with what was made in it and what of it is certified.
    fn work(&self, listed: &Tree, since: f64) -> Tree {
        let mut tree = listed.clone();
        self.history(&mut tree, since);
        // Most repositories have none on record: git is not asked for trees nobody certified.
        if std::fs::read_dir(self.common.join("forjen/certified")).is_ok_and(|mut dir| dir.next().is_some()) {
            let store = crate::evidence::Store::new(&self.common.join("forjen"));
            let proven = |commit: &str| self.git.tree_of(commit).is_some_and(|id| store.certification(&id).is_some());
            tree.head_proven = proven(&tree.head);
            tree.earlier_proven = tree.made.iter().skip(1).take(5).any(|made| proven(&made.commit));
        }
        tree
    }

    /// Takes what is remembered of what each tree holds uncommitted, and marks the rest to be counted.
    fn settle(&mut self, flow: &FlowRefs, now: f64) {
        let mut counts = std::mem::take(&mut self.counts);
        for tree in self.facts.trees.iter_mut().filter(|t| !t.missing) {
            let written = index(&self.common, tree);
            // What is said to be the exact tree certified is counted now, never remembered.
            let fresh = |when: f64| now - when < AGAIN && !tree.head_proven;
            let known = counts.remove(&tree.path).filter(|(at, when, _)| *at == written && fresh(*when));
            (tree.changes, tree.counting) = (known.and_then(|(.., n)| n), known.is_none());
            self.counts.extend(known.map(|known| (tree.path.clone(), known)));
        }
        self.read_at = now;
        // Last: what the trees are decides which files are watched.
        self.stamps = self.files(flow).iter().map(|f| stamp(f)).collect();
    }

    /// What was made in a tree: of the commits its reflog records, those its history still holds. In the
    /// main checkout, where work never ends, only those of the window.
    fn history(&self, tree: &mut Tree, since: f64) {
        let log = git_dir(&self.common, tree)
            .and_then(|dir| std::fs::read(dir.join("logs/HEAD")).ok())
            // A subject in another encoding is shown as it can be; its commit is still a commit.
            .map(|bytes| reflog::read(&String::from_utf8_lossy(&bytes)))
            .unwrap_or_default();
        tree.touched = log.last;
        let made: Vec<_> = log.made.into_iter().rev().filter(|m| !tree.main || m.at >= since).collect();
        if !tree.main {
            tree.start = log.start;
        }
        if !made.is_empty() {
            let held: BTreeSet<String> = self.git.recent(&tree.head, 400).into_iter().collect();
            let mut seen = BTreeSet::new();
            let kept = made.into_iter().filter(|m| held.contains(&m.commit) && seen.insert(m.commit.clone())).take(COMMITS);
            tree.made = kept.map(|m| LiveCommit { commit: m.commit, at: m.at, subject: m.subject }).collect();
        }
        tree.ahead = self.facts.integration.as_ref().and_then(|tip| self.git.ahead(&tip.commit, &tree.head));
    }

    /// The trees whose uncommitted work is to be counted: those not counted yet, and now and then those
    /// somebody works in or said to be certified.
    fn uncounted(&mut self, hot: &BTreeSet<String>, now: f64) -> Vec<usize> {
        let again = now - self.counted >= COUNT_AGAIN;
        if again {
            self.counted = now;
        }
        let due = |t: &Tree| !t.missing && (t.counting || again && (t.head_proven || hot.contains(&t.path)));
        self.facts.trees.iter().enumerate().filter(|(_, tree)| due(tree)).map(|(at, _)| at).collect()
    }
}

/// When git last wrote what a tree holds staged.
fn index(common: &Path, tree: &Tree) -> Option<Stamp> {
    git_dir(common, tree).and_then(|dir| stamp(&dir.join("index")))
}

fn stages(flow: &FlowRefs) -> [(&Vec<String>, Stage); 4] {
    [(&flow.candidate, Stage::Offered), (&flow.waiting, Stage::Waiting), (&flow.turn, Stage::Turn), (&flow.rejected, Stage::Rejected)]
}

/// Days a commit offered and never integrated is still taken as offered: an older one was left behind,
/// unless its queue still holds it.
const OFFERED: f64 = 3.0 * 86_400.0;

/// The candidates not integrated yet, and those of the window that were. One commit is one candidate, as
/// far as its furthest ref says.
fn candidates(flow: &FlowRefs, listed: &[Ref], open: &[Ref], since: f64) -> Vec<Candidate> {
    let mut out: BTreeMap<&str, Candidate> = BTreeMap::new();
    for (patterns, stage) in stages(flow) {
        let mine = |r: &&Ref| patterns.iter().any(|p| fits(p, &r.name));
        let queued = matches!(stage, Stage::Waiting | Stage::Turn);
        let open = open.iter().filter(|r| queued || r.at >= since - OFFERED);
        for found in open.chain(listed.iter().filter(|r| r.at >= since)).filter(mine) {
            let one = out.entry(&found.commit).or_insert_with(|| Candidate {
                reference: found.name.clone(),
                name: named(&found.name, patterns),
                commit: found.commit.clone(),
                at: Some(found.at),
                stage,
            });
            one.stage = one.stage.max(stage);
        }
    }
    let mut list: Vec<Candidate> = out.into_values().collect();
    list.sort_by(|a, b| b.at.unwrap_or_default().total_cmp(&a.at.unwrap_or_default()).then_with(|| a.reference.cmp(&b.reference)));
    list.truncate(CANDIDATES);
    list
}

/// Whether a ref is one git lists for a pattern: the ref itself or what is under it, and `*` and `?` within
/// one part of its name.
fn fits(pattern: &str, name: &str) -> bool {
    let part = |p: &str, n: &str| {
        // The classic two-pointer match: on a mismatch the last `*` takes one character more.
        let (p, n): (Vec<char>, Vec<char>) = (p.chars().collect(), n.chars().collect());
        let (mut i, mut j, mut star) = (0, 0, None);
        while j < n.len() {
            match p.get(i) {
                Some('*') => (star, i) = (Some((i, j)), i + 1),
                Some(c) if *c == '?' || *c == n[j] => (i, j) = (i + 1, j + 1),
                _ => {
                    let Some((at, taken)) = star else { return false };
                    (star, i, j) = (Some((at, taken + 1)), at + 1, taken + 1);
                }
            }
        }
        p[i..].iter().all(|c| *c == '*')
    };
    let (parts, names): (Vec<&str>, Vec<&str>) = (pattern.trim_end_matches('/').split('/').collect(), name.split('/').collect());
    let whole = if pattern.contains(['*', '?']) { parts.len() == names.len() } else { parts.len() <= names.len() };
    whole && parts.iter().zip(&names).all(|(p, n)| part(p, n))
}

/// A ref without the fixed part of the pattern that found it.
fn named(reference: &str, patterns: &[String]) -> String {
    let fixed = patterns.iter().filter_map(|p| p.split('*').next()).filter(|fixed| reference.starts_with(fixed)).max_by_key(|f| f.len());
    let rest = fixed.map_or(reference, |fixed| &reference[fixed.len()..]);
    if rest.is_empty() { reference.rsplit('/').next().unwrap_or(reference).into() } else { rest.into() }
}

/// Reads the repositories that changed. Returns whether any did. `later`: what is uncommitted, which takes
/// longest, is left to be counted by the next call.
pub fn refresh(repos: &mut [Watched], flow: &FlowRefs, hot: &BTreeSet<String>, (now, since): (f64, f64), later: bool) -> bool {
    let due: Vec<usize> = (0..repos.len()).filter(|at| repos[*at].due(flow, now)).collect();
    let refs = each(&due, |at| repos[*at].refs(flow, since));
    for (at, refs) in due.iter().zip(refs) {
        let facts = &mut repos[*at].facts;
        (facts.integration, facts.production, facts.pending) = (refs.integration, refs.production, refs.pending);
        (facts.candidates, facts.trees) = (refs.candidates, refs.trees);
    }
    let there = |at: &usize| repos[*at].facts.trees.iter().enumerate().filter(|(_, t)| !t.missing).map(|(tree, _)| (*at, tree)).collect::<Vec<_>>();
    let trees: Vec<(usize, usize)> = due.iter().flat_map(there).collect();
    let read = each(&trees, |(at, tree)| repos[*at].work(&repos[*at].facts.trees[*tree], since));
    trees.iter().zip(read).for_each(|((at, tree), read)| repos[*at].facts.trees[*tree] = read);
    due.iter().for_each(|at| repos[*at].settle(flow, now));
    let counted = !later && count(repos, hot, now);
    !due.is_empty() || counted
}

/// Counts what is uncommitted where it is not known, or may have changed. Returns whether it says something new.
fn count(repos: &mut [Watched], hot: &BTreeSet<String>, now: f64) -> bool {
    let wanted: Vec<(usize, usize)> =
        repos.iter_mut().enumerate().flat_map(|(at, repo)| repo.uncounted(hot, now).into_iter().map(move |tree| (at, tree))).collect();
    let counts = each(&wanted, |(at, tree)| {
        let (common, tree) = (&repos[*at].common, &repos[*at].facts.trees[*tree]);
        (index(common, tree), now, forjen_static::vcs::changed_paths(Path::new(&tree.path)))
    });
    let mut changed = false;
    for ((at, tree), count) in wanted.into_iter().zip(counts) {
        let repo = &mut repos[at];
        let tree = &mut repo.facts.trees[tree];
        changed |= tree.counting || tree.changes != count.2;
        (tree.changes, tree.counting) = (count.2, false);
        repo.counts.insert(tree.path.clone(), count);
    }
    changed
}

/// Does `job` for each item, at most `READERS` at once, whatever repository each is of. In their order.
fn each<T: Sync, R: Send>(items: &[T], job: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let readers = std::thread::available_parallelism().map_or(2, usize::from).min(READERS).min(items.len());
    let work = || {
        let mine = || Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|at| Some((at, items.get(at)?)));
        std::iter::from_fn(mine).map(|(at, item)| (at, job(item))).collect::<Vec<_>>()
    };
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..readers).map(|_| scope.spawn(work)).collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_else(|why| std::panic::resume_unwind(why))).collect()
    });
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, made)| made).collect()
}

/// A question about two commits: by patch or by history, the tip, the commit.
type Question = (bool, String, String);

/// Git's answers about two commits, asked once each: they cannot change.
#[derive(Default)]
pub struct Answers {
    known: BTreeMap<Question, Option<bool>>,
    /// The repositories whose history is too long to be held: git is asked each question about them.
    long: BTreeSet<String>,
}

/// What is known while a document is put together, and what it lacked.
struct Asking<'a> {
    known: &'a BTreeMap<Question, Option<bool>>,
    wanted: RefCell<BTreeSet<(String, Question)>>,
}

impl Asking<'_> {
    fn ask(&self, repo: &str, question: Question) -> Option<bool> {
        let known = self.known.get(&question).copied();
        known.unwrap_or_else(|| {
            self.wanted.borrow_mut().insert((repo.to_string(), question));
            None
        })
    }
}

impl Ancestry for Asking<'_> {
    fn contains(&self, repo: &str, tip: &str, commit: &str) -> Option<bool> {
        if tip == commit { Some(true) } else { self.ask(repo, (false, tip.into(), commit.into())) }
    }

    fn equivalent(&self, repo: &str, tip: &str, commit: &str) -> Option<bool> {
        self.ask(repo, (true, tip.into(), commit.into()))
    }
}

impl Answers {
    /// The document. It is put together with what is known; what it lacked is asked, all at once, and it is
    /// put together again, until it lacks nothing.
    pub fn assemble(&mut self, facts: &graph::Facts, repos: &[Watched]) -> LiveFlow {
        let git: BTreeMap<&str, &Repo> = repos.iter().map(|r| (r.facts.name.as_str(), &r.git)).collect();
        // Held only while the document is made.
        let mut held: BTreeMap<String, Option<History>> = BTreeMap::new();
        let flow = loop {
            let asking = Asking { known: &self.known, wanted: RefCell::default() };
            let flow = graph::assemble(facts, &asking);
            let wanted: Vec<(String, Question)> = asking.wanted.into_inner().into_iter().collect();
            if wanted.is_empty() {
                break flow;
            }
            let of_history = wanted.iter().filter(|(_, (patch, ..))| !patch).map(|(repo, _)| repo);
            let unread: BTreeSet<&String> = of_history.filter(|repo| !held.contains_key(*repo) && !self.long.contains(*repo)).collect();
            let unread: Vec<&String> = unread.into_iter().collect();
            let read = each(&unread, |repo| git.get(repo.as_str()).and_then(|git| git.ancestry()));
            self.long.extend(unread.iter().zip(&read).filter(|(_, history)| history.is_none()).map(|(repo, _)| (*repo).clone()));
            held.extend(unread.into_iter().cloned().zip(read));
            let said = each(&wanted, |(repo, (patch, tip, commit))| {
                let git = git.get(repo.as_str())?;
                if *patch {
                    return git.equivalent(tip, commit);
                }
                let history = held.get(repo).and_then(Option::as_ref);
                history.and_then(|h| h.contains(tip, commit)).or_else(|| git.contains(tip, commit))
            });
            self.known.extend(wanted.into_iter().map(|(_, question)| question).zip(said));
        };
        // A commit not fetched yet may be here later: only an answer is kept.
        self.known.retain(|(patch, ..), answer| *patch || answer.is_some());
        flow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ref_fits_a_pattern_as_git_lists_it() {
        for (pattern, name, fits_it) in [
            ("refs/q/waiting/*", "refs/q/waiting/a", true),
            ("refs/q/waiting/*", "refs/q/waiting-old/a", false),
            ("refs/q/wait*", "refs/q/waiting", true),
            ("refs/q/wait*", "refs/q/waiting/a", false),
            ("refs/q/turn", "refs/q/turn", true),
            ("refs/q/turn", "refs/q/turns", false),
            ("refs/q/turn", "refs/q/turn/a", true),
            ("refs/*/b-*-c", "refs/x/b-1-c-2-c", true),
            ("refs/*/b-?", "refs/x/b-12", false),
        ] {
            assert_eq!(fits(pattern, name), fits_it, "{pattern} {name}");
        }
    }
}
