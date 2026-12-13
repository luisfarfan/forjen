//! The repositories watched: which they are, and what git says of each, asked again only when one of the
//! files git writes as it works has changed (a commit, a checkout, a fetch, a new working tree).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use forjen_contract::harness::FlowRefs;
use forjen_contract::live::{LiveCertified, LiveCommit};
use forjen_lab::live::graph::{self, Ancestry, Candidate, Stage, Tip, Tree};
use forjen_lab::live::reflog;
use forjen_static::vcs::Repo;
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
/// Repositories read at once.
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

/// What was asked for, as repositories; and those left out, with why.
pub struct Chosen {
    pub repos: Vec<Watched>,
    pub flow: FlowRefs,
    pub unknowns: Vec<String>,
}

/// The repositories of each directory: a harness root stands for itself and its fleet, any other for the
/// repository that holds it. One whose profile names another organization is left out.
pub fn choose(dirs: &[PathBuf]) -> Result<Chosen, String> {
    let mut flow = FlowRefs::default();
    let mut unknowns = Vec::new();
    let mut wanted: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        if let Some(manifest) = crate::context::harness_manifest(dir)? {
            flow = manifest.flow;
            if dir.join("fleet.toml").is_file() {
                let (fleet, root) = crate::fleet::manifest(&dir.join("fleet.toml"))?;
                wanted.extend(fleet.repos.iter().map(|entry| root.join(&entry.path)));
            }
        }
        wanted.push(dir.clone());
    }
    let active = crate::context::organization();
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
            unknowns.push(format!(
                "{shown}: left out: it is {}, and {} was asked for",
                named.map_or("no organization's".into(), |o| format!("{o}'s")),
                active.unwrap_or("none")
            ));
            continue;
        }
        let declared = ctx.profile().ok().flatten().map(|p| p.project.integration_branch).unwrap_or_default();
        let (name, root) = (ctx.repo_name(), ctx.root.clone());
        let Some((git, common)) = ctx.repo.and_then(|git| git.common_dir().map(|common| (git, common))) else {
            unknowns.push(format!("{shown}: not a git repository"));
            continue;
        };
        if seen.insert(common.clone()) {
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

    fn read(&mut self, flow: &FlowRefs, now: f64, since: f64) {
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
        self.facts.integration = named.iter().find_map(tip).or_else(|| self.detected());
        self.facts.production = production.and_then(tip).filter(|p| self.facts.integration.as_ref().is_none_or(|i| i.name != p.name));
        self.facts.pending = match (&self.facts.integration, &self.facts.production) {
            (Some(from), Some(to)) => self.git.ahead(&to.commit, &from.commit),
            _ => None,
        };
        let open = self.git.refs(&offered, self.facts.integration.as_ref().map(|t| t.commit.as_str()));
        self.facts.candidates = candidates(flow, &listed, &open, since);
        self.facts.trees = self.trees(since, now);
        let here: BTreeSet<&str> = self.facts.trees.iter().map(|t| t.path.as_str()).collect();
        self.counts.retain(|path, _| here.contains(path.as_str()));
        self.read_at = now;
        // Last: what the trees are decides which files are watched.
        self.stamps = self.files(flow).iter().map(|f| stamp(f)).collect();
    }

    /// The integration branch when nothing declares it, as `forjen verify` finds it.
    fn detected(&self) -> Option<Tip> {
        let name = self.git.integration_ref(&self.declared)?;
        let commit = self.git.resolve(&name)?;
        let at = self.git.refs(&[format!("refs/remotes/{name}"), format!("refs/heads/{name}")], None).first().map(|r| r.at);
        Some(Tip { name, commit, at })
    }

    fn trees(&mut self, since: f64, now: f64) -> Vec<Tree> {
        let certified = self.common.join("forjen/certified");
        let store = crate::evidence::Store::new(&self.common.join("forjen"));
        // Most repositories have none on record: git is not asked for trees nobody certified.
        let any = std::fs::read_dir(certified).is_ok_and(|mut dir| dir.next().is_some());
        let records = self.git.worktree_records();
        let has_main = records.first().is_some_and(|r| !r.bare);
        let mut counts = std::mem::take(&mut self.counts);
        let each = records.into_iter().filter(|r| !r.bare).take(TREES).enumerate().map(|(at, record)| {
            let mut tree = Tree {
                path: record.path,
                main: has_main && at == 0,
                branch: record.branch,
                head: record.head,
                missing: record.missing,
                ..Tree::default()
            };
            if !tree.missing {
                self.history(&mut tree, since);
                let written = git_dir(&self.common, &tree).and_then(|dir| stamp(&dir.join("index")));
                let known = counts.get(&tree.path).filter(|(at, when, _)| *at == written && now - when < AGAIN).map(|(.., n)| *n);
                tree.changes = known.unwrap_or_else(|| forjen_static::vcs::changed_paths(Path::new(&tree.path)));
                if known.is_none() {
                    counts.insert(tree.path.clone(), (written, now, tree.changes));
                }
                let proven = |commit: &str| any && self.git.tree_of(commit).is_some_and(|id| store.certification(&id).is_some());
                let earlier = tree.made.iter().skip(1).take(5).any(|made| proven(&made.commit));
                tree.head_proven = proven(&tree.head);
                tree.certified = Some(graph::certified(tree.head_proven, earlier, tree.changes));
            }
            tree
        });
        let trees = each.collect();
        self.counts = counts;
        trees
    }

    /// What was made in a tree: of the commits its reflog records, those its history still holds. In the
    /// main checkout, where work never ends, only those of the window.
    fn history(&self, tree: &mut Tree, since: f64) {
        let log = git_dir(&self.common, tree)
            .and_then(|dir| std::fs::read_to_string(dir.join("logs/HEAD")).ok())
            .map(|t| reflog::read(&t))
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

    /// Counts again what is uncommitted in the trees somebody works in.
    fn count(&mut self, hot: &BTreeSet<String>, now: f64) -> bool {
        if now - self.counted < COUNT_AGAIN {
            return false;
        }
        self.counted = now;
        let mut changed = false;
        for tree in self.facts.trees.iter_mut().filter(|t| !t.missing && hot.contains(&t.path)) {
            let changes = forjen_static::vcs::changed_paths(Path::new(&tree.path));
            if changes != tree.changes {
                changed = true;
                // A certification is of a tree with nothing on top: what it says changes with this.
                let proven = tree.certified != Some(LiveCertified::None);
                tree.changes = changes;
                tree.certified = tree.certified.map(|_| graph::certified(proven && tree.head_proven, proven, changes));
                self.counts.insert(tree.path.clone(), (git_dir(&self.common, tree).and_then(|dir| stamp(&dir.join("index"))), now, changes));
            }
        }
        changed
    }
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
        let mine = |r: &&Ref| patterns.iter().any(|p| r.name.starts_with(p.split('*').next().unwrap_or(p)));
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

/// A ref without the fixed part of the pattern that found it.
fn named(reference: &str, patterns: &[String]) -> String {
    let fixed = patterns.iter().filter_map(|p| p.split('*').next()).filter(|fixed| reference.starts_with(fixed)).max_by_key(|f| f.len());
    let rest = fixed.map_or(reference, |fixed| &reference[fixed.len()..]);
    if rest.is_empty() { reference.rsplit('/').next().unwrap_or(reference).into() } else { rest.into() }
}

/// Reads the repositories that changed, a few at a time. Returns whether any did.
pub fn refresh(repos: &mut [Watched], flow: &FlowRefs, hot: &BTreeSet<String>, now: f64, since: f64) -> bool {
    let per = repos.len().div_ceil(READERS).max(1);
    std::thread::scope(|scope| {
        let workers: Vec<_> = repos
            .chunks_mut(per)
            .map(|group| {
                scope.spawn(move || {
                    let mut changed = false;
                    for repo in group {
                        if repo.due(flow, now) {
                            repo.read(flow, now, since);
                            changed = true;
                        }
                        changed |= repo.count(hot, now);
                    }
                    changed
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap_or(false)).fold(false, |a, b| a | b)
    })
}

type Asked = BTreeMap<(bool, String, String), Option<bool>>;

/// Git's answers about two commits, asked once each: they cannot change.
#[derive(Default)]
pub struct Answers(RefCell<Asked>);

pub struct Asking<'a> {
    pub repos: &'a [Watched],
    pub answers: &'a Answers,
}

impl Asking<'_> {
    fn ask(&self, repo: &str, patch: bool, tip: &str, commit: &str) -> Option<bool> {
        let key = (patch, tip.to_string(), commit.to_string());
        if let Some(known) = self.answers.0.borrow().get(&key) {
            return *known;
        }
        let git = &self.repos.iter().find(|r| r.facts.name == repo)?.git;
        let answer = if patch { git.equivalent(tip, commit) } else { git.contains(tip, commit) };
        // A commit not fetched yet may be here later: only an answer is kept.
        if answer.is_some() || patch {
            self.answers.0.borrow_mut().insert(key, answer);
        }
        answer
    }
}

impl Ancestry for Asking<'_> {
    fn contains(&self, repo: &str, tip: &str, commit: &str) -> Option<bool> {
        if tip == commit { Some(true) } else { self.ask(repo, false, tip, commit) }
    }

    fn equivalent(&self, repo: &str, tip: &str, commit: &str) -> Option<bool> {
        self.ask(repo, true, tip, commit)
    }
}
