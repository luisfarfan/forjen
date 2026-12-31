//! `forjen lab ingest --source rein`, `forjen lab flow` and `forjen lab velocity`: what a planner's own
//! records say about verifying changes on the way to the integration branch, and what a repository's
//! history says about delivering them. Everything is read; nothing is run, fetched or written outside the
//! lab.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use forjen_contract::exit;
use forjen_contract::flow::{Change, FlowReport, Gate, VelocityReport};
use forjen_lab::collect::rein::{self, Origin};

use crate::context::VERSION;

/// Where REIN keeps its records.
pub struct Sources {
    /// Repositories that hold plans (`<root>/.rein/ship/`).
    pub roots: Vec<PathBuf>,
    /// The log of `rein gate` and `rein quick done` (`$REIN_GATE_LOG_DIR`, else `~/.claude/rein/verify/log`).
    pub log_dir: PathBuf,
}

pub struct Budget {
    pub since_days: f64,
    pub max_files: usize,
    pub max_bytes: u64,
    pub keep_days: f64,
}

pub fn default_log_dir(claude_dir: &Path) -> PathBuf {
    std::env::var_os("REIN_GATE_LOG_DIR").map(PathBuf::from).unwrap_or_else(|| claude_dir.join("rein").join("verify").join("log"))
}

fn gates_file() -> PathBuf {
    super::dir().join("gates.jsonl")
}

fn changes_file() -> PathBuf {
    super::dir().join("changes.jsonl")
}

fn load<T: serde::de::DeserializeOwned>(path: &Path, id: impl Fn(&T) -> String) -> BTreeMap<String, T> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str::<T>(l).ok()).map(|v| (id(&v), v)).collect()
}

fn save<T: serde::Serialize>(path: &Path, all: &BTreeMap<String, T>) -> Result<(), String> {
    let text: String = all.values().filter_map(|v| serde_json::to_string(v).ok()).map(|l| l + "\n").collect();
    crate::materialize::write_atomic(path, text.as_bytes())
}

pub fn gates() -> BTreeMap<String, Gate> {
    let kept = load(&gates_file(), |g: &Gate| g.id.clone());
    kept.into_iter().map(|(id, gate)| (id, forjen_lab::collect::rein::cleaned(gate))).collect()
}

pub fn changes() -> BTreeMap<String, Change> {
    load(&changes_file(), |c: &Change| c.id.clone())
}

/// A file to read, and how it was when found: one that has not changed is not read again.
struct Found {
    path: PathBuf,
    len: u64,
    modified: u64,
}

fn found(path: PathBuf) -> Option<Found> {
    let meta = std::fs::symlink_metadata(&path).ok().filter(|m| m.is_file())?;
    let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    Some(Found { path, len: meta.len(), modified })
}

fn listed(dir: &Path, keep: &dyn Fn(&str) -> bool) -> Vec<Found> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Found> = entries.flatten().filter(|e| keep(&e.file_name().to_string_lossy())).filter_map(|e| found(e.path())).collect();
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
    out
}

#[derive(Default)]
struct Tally {
    files: usize,
    bytes: u64,
    unchanged: usize,
    left: usize,
    gates: usize,
    changes: usize,
    refused: Vec<String>,
}

struct Reader<'a> {
    budget: &'a Budget,
    seen: BTreeMap<String, (u64, u64)>,
    tally: Tally,
    redactor: forjen_engine::redact::Redactor,
    machine: String,
    gates: BTreeMap<String, Gate>,
    changes: BTreeMap<String, Change>,
}

impl Reader<'_> {
    /// The text of a file within the budget, unless it is unchanged since it was last read or too old.
    fn read(&mut self, file: &Found) -> Option<String> {
        let horizon = forjen_engine::sys::now() - self.budget.since_days * 86_400.0;
        let key = forjen_lab::collect::digest(&file.path.to_string_lossy());
        if (file.modified as f64) < horizon || self.seen.get(&key) == Some(&(file.len, file.modified)) {
            self.tally.unchanged += 1;
            return None;
        }
        if self.tally.files >= self.budget.max_files || self.tally.bytes + file.len > self.budget.max_bytes {
            self.tally.left += 1;
            return None;
        }
        let text = std::fs::read_to_string(&file.path).ok()?;
        self.tally.files += 1;
        self.tally.bytes += file.len;
        self.seen.insert(key, (file.len, file.modified));
        Some(text)
    }

    fn gates(&mut self, text: &str, origin: &Origin<'_>) {
        for line in text.lines() {
            if let Some(gate) = rein::gate(line, origin).and_then(|g| super::clean(g, &mut self.redactor)) {
                self.tally.gates += usize::from(self.gates.insert(gate.id.clone(), gate).is_none());
            }
        }
    }
}

/// With an organization active, only plans of repositories whose profile names it are read; with none
/// active, a repository whose profile names one belongs to that organization's lab.
fn belongs(root: &Path) -> bool {
    let named = crate::context::Ctx::locate(root).ok().and_then(|ctx| crate::context::profile_org(&ctx));
    named.as_deref() == crate::context::organization()
}

/// The name REIN gives the local log of a checkout: its folder's name and the start of the SHA-256 of
/// its absolute path. The one identifier that ties a local log to a checkout.
fn local_log_name(checkout: &Path) -> String {
    use sha2::Digest;
    let path = checkout.to_string_lossy();
    let path = path.trim_end_matches('/');
    let hash: String = sha2::Sha256::digest(path.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    let folder = Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let base: String = folder.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' }).collect();
    format!("{}-{hash}", if base.is_empty() { "root" } else { &base })
}

/// The local logs of the checkouts of the roots given (each root and its worktrees): whether the root
/// belongs to the organization active, and the checkout's path as REIN spells it.
fn checkouts(roots: &[PathBuf]) -> BTreeMap<String, (bool, String)> {
    let mut out = BTreeMap::new();
    for root in roots {
        let mine = belongs(root);
        let mut paths = vec![root.clone()];
        if let Ok(Some(repo)) = forjen_static::vcs::Repo::discover(root) {
            paths.push(repo.root().to_path_buf());
            paths.extend(repo.worktrees());
        }
        // The working trees its plans were shipped in, as their states name them, gone or not.
        let ship = root.join(".rein").join("ship");
        for file in listed(&ship, &|n| n.ends_with(".json")).into_iter().chain(listed(&ship.join("archive"), &|n| n.ends_with(".json"))) {
            let text =
                (file.len <= forjen_static::safe::MAX_FILE_BYTES).then(|| std::fs::read_to_string(&file.path).ok()).flatten().unwrap_or_default();
            let state: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            if let Some(trees) = state.get("worktree_paths").and_then(|t| t.as_object()) {
                paths.extend(trees.values().filter_map(|p| p.as_str()).map(PathBuf::from));
            }
        }
        for path in paths {
            for spelled in [path.clone(), path.canonicalize().unwrap_or(path)] {
                let text = spelled.to_string_lossy().trim_end_matches('/').to_string();
                out.insert(local_log_name(&spelled), (mine, text));
            }
        }
    }
    out
}

pub fn ingest(sources: &Sources, budget: &Budget) -> Result<i32, String> {
    let _turn = super::turn()?;
    let index = super::dir().join("rein-ingested.json");
    let mut reader = Reader {
        budget,
        seen: super::read_json(&index).unwrap_or_default(),
        tally: Tally::default(),
        redactor: super::redactor(),
        machine: forjen_lab::perf::machine(&forjen_engine::sys::hostname()),
        gates: gates(),
        changes: changes(),
    };
    for root in &sources.roots {
        reader.root(root);
    }
    reader.local_logs(sources);
    let expired = reader.retain();
    save(&gates_file(), &reader.gates)?;
    save(&changes_file(), &reader.changes)?;
    super::write_json(&index, &reader.seen)?;
    reader.summary(expired);
    Ok(exit::PASS)
}

impl Reader<'_> {
    fn root(&mut self, root: &Path) {
        if !belongs(root) {
            self.tally.refused.push(format!("{}: its profile names another organization than the one active", root.display()));
            return;
        }
        let name = match super::ingest::repository(&root.to_string_lossy()) {
            name if name.is_empty() => root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            name => name,
        };
        let ship = root.join(".rein").join("ship");
        for dir in [ship.clone(), ship.join("archive")] {
            self.ship_dir(&dir, &name);
        }
    }

    fn ship_dir(&mut self, dir: &Path, name: &str) {
        let machine = self.machine.clone();
        for file in listed(dir, &|n| n.ends_with(".gates.jsonl")) {
            let stem = file.path.file_name().map(|n| n.to_string_lossy().trim_end_matches(".gates.jsonl").to_string()).unwrap_or_default();
            if let Some(text) = self.read(&file) {
                self.gates(&text, &Origin { source: rein::SHIP, machine: &machine, change: &stem, log: "", checkout: None });
            }
        }
        for file in listed(dir, &|n| n.ends_with(".json")) {
            let change = self.read(&file).and_then(|text| rein::change(&text, name, &machine));
            if let Some(change) = change.and_then(|c| super::clean(c, &mut self.redactor)) {
                self.tally.changes += usize::from(self.changes.insert(change.id.clone(), change).is_none());
            }
        }
    }

    /// A local log belongs to a root given when its name is that of one of the root's checkouts. With an
    /// organization active, a log of no root given cannot be placed and is left out.
    fn local_logs(&mut self, sources: &Sources) {
        let known = checkouts(&sources.roots);
        let machine = self.machine.clone();
        let (mut foreign, mut unplaced) = (0, 0);
        for file in listed(&sources.log_dir, &|n| n.ends_with(".jsonl")) {
            let log = file.path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let place = known.get(&log);
            match (place, crate::context::organization()) {
                (Some((false, _)), _) => foreign += 1,
                (None, Some(_)) => unplaced += 1,
                _ => {
                    let checkout = place.map(|(_, path)| path.as_str());
                    if let Some(text) = self.read(&file) {
                        self.gates(&text, &Origin { source: rein::LOCAL, machine: &machine, change: "", log: &log, checkout });
                    }
                }
            }
        }
        if foreign > 0 {
            self.tally.refused.push(format!("{foreign} local gate log(s) of checkouts whose profile names another organization"));
        }
        if unplaced > 0 {
            self.tally
                .refused
                .push(format!("{unplaced} local gate log(s) of no checkout of the roots given (--rein-root): their organization cannot be known"));
        }
    }

    /// Retention: records older than the window kept are let go, and so is the memory of their files.
    fn retain(&mut self) -> usize {
        let horizon = forjen_engine::sys::now() - self.budget.keep_days * 86_400.0;
        let before = self.gates.len() + self.changes.len();
        self.gates.retain(|_, g| g.at >= horizon);
        self.changes.retain(|_, c| c.started <= 0.0 || c.started >= horizon);
        self.seen.retain(|_, (_, modified)| *modified as f64 >= horizon);
        before - self.gates.len() - self.changes.len()
    }

    fn summary(&self, expired: usize) {
        let (t, budget) = (&self.tally, self.budget);
        println!(
            "Read {} REIN record file(s) ({:.1} MiB): {} new gate(s), {} new change(s); {} unchanged or older than the window. {} gate(s) and {} change(s) kept in all.",
            t.files,
            t.bytes as f64 / 1_048_576.0,
            t.gates,
            t.changes,
            t.unchanged,
            self.gates.len(),
            self.changes.len()
        );
        if expired > 0 {
            println!("{expired} record(s) older than {} day(s) were let go.", budget.keep_days);
        }
        if t.left > 0 {
            println!(
                "{} file(s) were left for the next run: over the budget of {} file(s) or {} MiB.",
                t.left,
                budget.max_files,
                budget.max_bytes / 1_048_576
            );
        }
        for why in &t.refused {
            println!("Left out: {why}.");
        }
    }
}

fn flow_report(since_days: f64, parallel: Option<u32>) -> Result<FlowReport, String> {
    let until = forjen_engine::sys::now();
    let since = until - since_days * 86_400.0;
    let gates: Vec<Gate> = gates().into_values().collect();
    let changes: Vec<Change> = changes().into_values().collect();
    let sessions = super::recent(since_days);
    let mut runs = crate::runs::since(since)?;
    // With an organization active, the engine's runs are its repositories' only: those its planner's
    // records name. A run that names none of them is another organization's, or cannot be placed.
    if crate::context::organization().is_some() {
        let repos: std::collections::BTreeSet<&str> = gates
            .iter()
            .map(|g| g.repo.as_str())
            .chain(changes.iter().flat_map(|c| c.repos.iter().map(|r| r.repo.as_str())))
            .filter(|r| !r.is_empty())
            .collect();
        runs.retain(|r| repos.contains(r.code.repo.as_str()));
    }
    let input = forjen_lab::flow::Input {
        gates: &gates,
        changes: &changes,
        sessions: &sessions,
        runs: &runs,
        since,
        until,
        organization: crate::context::organization(),
        parallel,
    };
    Ok(forjen_lab::flow::report(&input, VERSION))
}

fn minutes(seconds: f64) -> String {
    if seconds >= 3600.0 { format!("{:.1} h", seconds / 3600.0) } else { format!("{:.1} min", seconds / 60.0) }
}

pub fn flow(since_days: f64, parallel: Option<u32>, json: bool) -> Result<i32, String> {
    let report = flow_report(since_days, parallel)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
        return Ok(exit::PASS);
    }
    let t = &report.totals;
    println!(
        "{} gate(s), {} change(s): {} execution(s) of checks ran for {} ({} failed, {} served from the planner's cache); {} of passes made again.",
        t.gates,
        t.changes,
        t.executions,
        minutes(t.seconds),
        t.failed,
        t.cached,
        minutes(t.repeated_seconds)
    );
    let planner = |v: &forjen_contract::flow::Verification| v.source.starts_with("rein");
    let mut costly: Vec<_> = report.verifications.iter().collect();
    costly.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
    for v in costly.iter().filter(|v| planner(v)).take(12) {
        let why: Vec<String> = v.reasons.iter().map(|r| format!("{} {}×", r.reason, r.executions)).collect();
        println!(
            "  {} {} [{} · {}]: {}× {} (p50 {:.0}s, p95 {:.0}s) — {}",
            v.repo,
            v.slot,
            v.tier,
            v.source,
            v.executions,
            minutes(v.seconds),
            v.p50,
            v.p95,
            why.join(", ")
        );
    }
    if t.supervised + t.ci > 0 {
        println!(
            "Counted apart, never added to the above: {} run(s) the engine supervised ({}), {} run(s) CI reported ({}). The costliest:",
            t.supervised,
            minutes(t.supervised_seconds),
            t.ci,
            minutes(t.ci_seconds)
        );
        for v in costly.iter().filter(|v| !planner(v)).take(5) {
            let repo = if v.repo.is_empty() { "-" } else { &v.repo };
            println!("  {repo} {} [{}]: {}× {} (p50 {:.0}s, p95 {:.0}s)", v.tier, v.source, v.executions, minutes(v.seconds), v.p50, v.p95);
        }
    }
    for r in &report.repeats {
        println!("  repeat ({}) {} {} {}: {}× {} — {}", r.basis, r.repo, r.change, r.slot, r.executions, minutes(r.seconds), r.next_step);
    }
    println!("At most {} change(s) under way at once.", report.concurrency.max_changes);
    for s in &report.scenarios {
        println!(
            "Scenario {} × {} (from {} change(s)): {} as recorded; {} certifying the integrated candidate once; {} if it fails once.",
            s.changes,
            s.repo,
            s.sample,
            minutes(s.recorded_seconds),
            minutes(s.candidate_seconds),
            minutes(s.candidate_with_failure_seconds)
        );
    }
    for u in &report.unknowns {
        println!("Unknown: {u}");
    }
    Ok(exit::PASS)
}

pub struct VelocityArgs {
    pub dir: PathBuf,
    pub branch: Option<String>,
    pub since_days: f64,
    pub release_tags: Option<String>,
    pub json: bool,
}

pub fn velocity(args: &VelocityArgs) -> Result<i32, String> {
    let repo = forjen_static::vcs::Repo::discover(&args.dir)?.ok_or_else(|| format!("{}: not in a git repository", args.dir.display()))?;
    let branch = match &args.branch {
        Some(b) => b.clone(),
        None => repo.integration_ref("").ok_or("no integration branch found: name one with --branch")?,
    };
    let until = forjen_engine::sys::now();
    let since = until - args.since_days * 86_400.0;
    let landed: Vec<forjen_lab::velocity::Landed> = repo
        .delivery()
        .landed(&branch, since, 5000)
        .into_iter()
        .map(|l| forjen_lab::velocity::Landed {
            sha: l.sha,
            at: l.at,
            first_authored: l.first_authored,
            merged: l.merged,
            reverts: l.reverts,
            reverted_landed: l.reverted_landed,
        })
        .collect();
    let releases: Option<Vec<forjen_lab::velocity::Release>> = args
        .release_tags
        .as_deref()
        .map(|glob| repo.delivery().tags(glob).into_iter().map(|(name, at)| forjen_lab::velocity::Release { name, at }).collect());
    let flow = flow_report(args.since_days, None)?;
    let sessions = super::recent(args.since_days);
    let name = super::ingest::repository(&repo.root().to_string_lossy());
    let input = forjen_lab::velocity::Input {
        repo: &name,
        branch: &branch,
        since,
        until,
        landed: &landed,
        releases: releases.as_deref(),
        flow: Some(&flow),
        sessions: &sessions,
    };
    let report: VelocityReport = forjen_lab::velocity::report(&input, VERSION);
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
        return Ok(exit::PASS);
    }
    println!("{} on {} over {:.0} day(s):", report.repo, report.branch, args.since_days);
    for m in &report.measures {
        match m.value {
            Some(v) => {
                let spread = match (m.p50, m.p90) {
                    (Some(p50), Some(p90)) => format!(" (p50 {p50}, p90 {p90})"),
                    _ => String::new(),
                };
                println!("  {}: {v} {}{spread}, n={} — {}", m.name, m.unit, m.count, m.basis);
            }
            None => println!("  {}: absent — {}", m.name, m.basis),
        }
    }
    Ok(exit::PASS)
}
