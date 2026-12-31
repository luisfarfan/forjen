//! `forjen lab live [DIR]... [--follow]`: what is being developed now in some repositories, as one graph
//! (`live-flow`), from the records that exist anyway: nothing is installed in an agent, asked of it or
//! run in a repository. `lab observe` keeps what a provider said of pull requests, releases, deployments
//! and served revisions, so that the graph reaches them.
//!
//! With `--follow` it stays for as long as whoever started it reads: it looks at the files' sizes and
//! times twice a second, reads only what changed and prints only what says something new. It is a command
//! that takes long, not a service: it ends with its reader, and keeps nothing.

mod observe;
mod people;
mod repos;
mod text;

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, UNIX_EPOCH};

use forjen_contract::exit;
use forjen_contract::live::{LiveFlow, LiveSource, LiveState};
use forjen_contract::run::RunView;
use forjen_lab::collect::rein;
use forjen_lab::live::graph::{Facts, Planned, Session};
use forjen_lab::live::orca::{self, OrcaTree};

pub use observe::observe;

/// Between two looks while following, and between two questions to Orca (each starts its command).
const LOOK: Duration = Duration::from_millis(500);
const ORCA_AGAIN: f64 = 30.0;
const ORCA_LIMIT: Duration = Duration::from_secs(10);
/// Runs read, the newest first, and how far back whatever the window: what certified a candidate or
/// deployed an environment is what stands until another run says otherwise.
const RUNS: u32 = 4000;
const RUNS_BACK: f64 = 30.0 * 86_400.0;

#[derive(clap::Args)]
pub struct Given {
    /// Repositories, or a harness root (its `harness.toml` and `fleet.toml`) for an organization's.
    #[arg(default_value = ".")]
    dirs: Vec<PathBuf>,
    /// Print one document per line each time something changed, until the reader goes away.
    #[arg(long)]
    follow: bool,
    /// Include what ended in the last hours.
    #[arg(long, default_value_t = 24.0)]
    since_hours: f64,
    /// Where Claude Code keeps its records (repeatable). Without it: `CLAUDE_CONFIG_DIR`, `~/.claude` and
    /// each `~/.claude-<name>`.
    #[arg(long = "claude-dir")]
    claude_dirs: Vec<PathBuf>,
    #[arg(long)]
    codex_dir: Option<PathBuf>,
    /// Do not ask Orca about its workspaces.
    #[arg(long)]
    no_orca: bool,
    #[arg(long)]
    json: bool,
}

/// A file's size and when it was last written: what says that it changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    pub len: u64,
    nanos: u128,
}

impl Stamp {
    pub fn seconds(self) -> f64 {
        self.nanos as f64 / 1e9
    }
}

pub fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    let nanos = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    Some(Stamp { len: meta.len(), nanos })
}

/// What one source gave, and the stamps of its files when it did.
struct Kept<T> {
    stamps: Vec<Option<Stamp>>,
    value: T,
    source: LiveSource,
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// The only one: everything is waited for.
    Only,
    First,
    Again,
}

struct Watch {
    chosen: repos::Chosen,
    answers: repos::Answers,
    people: people::People,
    window: f64,
    sessions: Vec<Session>,
    runs: Kept<Vec<RunView>>,
    changes: Kept<Vec<Planned>>,
    delivery: Kept<Vec<forjen_contract::live::DeliveryObservation>>,
    orca: Orca,
}

/// Orca is asked on a thread of its own: its answer takes longer than a look.
struct Orca {
    wanted: bool,
    asked: f64,
    waiting: Option<Receiver<Option<String>>>,
    trees: Vec<OrcaTree>,
    source: LiveSource,
}

fn source(name: &str, state: &str, newest: Option<f64>, detail: String) -> LiveSource {
    LiveSource { name: name.into(), state: state.into(), newest, detail }
}

fn kept<T: Default>(name: &str) -> Kept<T> {
    // Stamps no list of files gives, so that the first look reads.
    Kept { stamps: vec![None; 9], value: T::default(), source: source(name, "absent", None, "not looked at yet".into()) }
}

/// Orca's answer, from the command on the path or the one inside its application. The command asks the
/// application that is open; with none open it says so and starts none.
fn ask_orca() -> Option<String> {
    let asked = ["orca", "/Applications/Orca.app/Contents/Resources/bin/orca"].into_iter().find_map(|program| {
        let command: Vec<String> = [program, "worktree", "ps", "--json"].map(String::from).into();
        forjen_engine::sys::run_tool(&command, &[], ORCA_LIMIT)
    });
    asked.filter(|(code, _)| *code == 0).map(|(_, text)| text)
}

impl Orca {
    fn new(wanted: bool) -> Orca {
        let why = if wanted { "not asked yet" } else { "not asked: --no-orca" };
        Orca { wanted, asked: f64::MIN, waiting: None, trees: Vec::new(), source: source("orca", "absent", None, why.into()) }
    }

    /// Asks again when it is time, and takes the answer when there is one. `wait`: for the only reading.
    fn look(&mut self, now: f64, wait: bool) -> bool {
        if self.wanted && self.waiting.is_none() && now - self.asked >= ORCA_AGAIN {
            let (send, receive) = channel();
            std::thread::spawn(move || send.send(ask_orca()));
            (self.asked, self.waiting) = (now, Some(receive));
        }
        let Some(waiting) = &self.waiting else { return false };
        let answer = match if wait { waiting.recv().map_err(|_| TryRecvError::Disconnected) } else { waiting.try_recv() } {
            Err(TryRecvError::Empty) => return false,
            answer => answer.ok().flatten(),
        };
        self.waiting = None;
        let (trees, said) = match answer.as_deref().map(orca::read) {
            None => (Vec::new(), source("orca", "absent", None, "Orca did not answer: it is not installed, or not open".into())),
            Some(None) => (Vec::new(), source("orca", "unreadable", None, "Orca answered in a shape this FORJEN does not know".into())),
            Some(Some(trees)) => {
                let detail = format!(
                    "{} workspace(s): which was made from which, the pull requests linked to them, the agents in their terminals",
                    trees.len()
                );
                (trees, source("orca", "read", None, detail))
            }
        };
        let changed = trees != self.trees || said != self.source;
        (self.trees, self.source) = (trees, said);
        changed
    }
}

impl Watch {
    fn new(given: &Given) -> Result<Watch, String> {
        let homes = super::available::homes();
        Ok(Watch {
            chosen: repos::choose(&given.dirs)?,
            answers: repos::Answers::default(),
            people: people::People::new(people::claude_dirs(&given.claude_dirs), given.codex_dir.clone().unwrap_or(homes.codex)),
            window: given.since_hours.clamp(0.0, 24.0 * 90.0) * 3600.0,
            sessions: Vec::new(),
            runs: kept("ledger"),
            changes: kept("rein"),
            delivery: kept("delivery"),
            orca: Orca::new(!given.no_orca),
        })
    }

    /// Reads what changed since the last look. Returns whether anything did. The first of a follow leaves
    /// what is uncommitted for the second: it takes longest, and the rest is of use without it.
    fn look(&mut self, now: f64, which: Look) -> bool {
        let later = which == Look::First;
        let since = now - self.window;
        let sessions = self.people.read(now, since);
        let mut changed = sessions != self.sessions;
        self.sessions = sessions;
        let hot = self.hot();
        changed |= repos::refresh(&mut self.chosen.repos, &self.chosen.flow, &hot, (now, since), later);
        changed |= self.ledger(now, since);
        changed |= self.planned(since);
        changed |= self.observed();
        changed | self.orca.look(now, which == Look::Only)
    }

    /// The working trees where a session or an agent is at work.
    fn hot(&self) -> BTreeSet<String> {
        let working = self.sessions.iter().filter(|s| s.state == LiveState::Active || s.agents.iter().any(|a| a.state == LiveState::Active));
        let dirs: Vec<&str> =
            working.flat_map(|s| s.agents.iter().map(|a| a.cwd.as_str()).chain([s.cwd.as_str()])).filter(|d| !d.is_empty()).collect();
        let trees = self.chosen.repos.iter().flat_map(|r| &r.facts.trees).map(|t| t.path.as_str());
        trees.filter(|path| dirs.iter().any(|dir| Path::new(dir).starts_with(path))).map(str::to_string).collect()
    }

    fn ledger(&mut self, now: f64, since: f64) -> bool {
        let Ok(queue) = crate::context::queue() else { return false };
        let file = forjen_engine::store::ledger_file(&queue.dir);
        let wal = file.with_file_name(format!("{}-wal", file.file_name().unwrap_or_default().to_string_lossy()));
        let stamps = vec![stamp(&file), stamp(&wal)];
        if stamps == self.runs.stamps {
            return false;
        }
        let filter = forjen_engine::ledger::Filter { since: Some(since.min(now - RUNS_BACK)), limit: RUNS, ..Default::default() };
        let read = forjen_engine::store::Store::read_only(&queue.dir)
            .and_then(|store| store.map(|s| forjen_engine::ledger::list(s.conn(), &filter)).transpose());
        let (runs, said) = match read {
            Ok(Some(runs)) => {
                let newest =
                    runs.iter().map(|r| r.ended.or(r.started).unwrap_or(r.requested)).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
                (runs, source("ledger", "read", newest, "the runs of this machine's history, and those CI or a deployment was reported with".into()))
            }
            Ok(None) => (Vec::new(), source("ledger", "absent", None, "no run was recorded on this machine".into())),
            Err(why) => (Vec::new(), source("ledger", "unreadable", None, why)),
        };
        let changed = runs != self.runs.value || said.state != self.runs.source.state;
        self.runs = Kept { stamps, value: runs, source: said };
        changed
    }

    /// The changes a planner carries, from the states it keeps in the main checkout of each repository.
    fn planned(&mut self, since: f64) -> bool {
        let mut files: Vec<(PathBuf, String)> = Vec::new();
        for repo in &self.chosen.repos {
            let ship = repo.root.join(".rein/ship");
            let plain = [repo.root.join(".rein"), ship.clone()].iter().all(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()));
            let listed = if plain { std::fs::read_dir(&ship).ok() } else { None };
            let states = listed.into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json"));
            files.extend(states.map(|p| (p, repo.facts.name.clone())));
        }
        files.sort();
        let stamps: Vec<Option<Stamp>> = files.iter().map(|(file, _)| stamp(file)).collect();
        let alive: Vec<Option<bool>> = self.changes.value.iter().map(|c| c.driven).collect();
        let machine = forjen_lab::perf::machine(&forjen_engine::sys::hostname());
        let read = |((file, root), at): (&(PathBuf, String), &Option<Stamp>)| {
            let at = at.filter(|s| s.seconds() >= since)?.seconds();
            let text = people::read(file)?;
            let driver = serde_json::from_str::<serde_json::Value>(&text).ok()?.get("driver_pid").and_then(serde_json::Value::as_i64);
            let driven = driver.and_then(|pid| i32::try_from(pid).ok()).filter(|pid| *pid > 1).map(forjen_engine::procs::alive);
            Some(Planned { change: rein::change(&text, root, &machine)?, driven, at })
        };
        // A driver that dies writes nothing: the states of those still driven are read again each time.
        if stamps == self.changes.stamps && !alive.contains(&Some(true)) {
            return false;
        }
        let value: Vec<Planned> = files.iter().zip(&stamps).filter_map(read).collect();
        let newest = value.iter().map(|c| c.at).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
        let state = if files.is_empty() { "absent" } else { "read" };
        let said = source("rein", state, newest, "the state of each change it ships; work without REIN has none, and needs none".into());
        let changed = value != self.changes.value || said != self.changes.source;
        self.changes = Kept { stamps, value, source: said };
        changed
    }

    fn observed(&mut self) -> bool {
        let stamps = vec![stamp(&observe::file())];
        if stamps == self.delivery.stamps {
            return false;
        }
        let value: Vec<_> = observe::kept().into_values().collect();
        let newest = value.iter().map(|d| d.observed).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
        let (state, detail) = if value.is_empty() {
            (
                "absent",
                "nothing was observed of pull requests, releases, deployments or what is served: `forjen lab observe` keeps what a provider said",
            )
        } else {
            ("read", "what `forjen lab observe` was given; a provider is never asked from here")
        };
        self.delivery = Kept { stamps, value, source: source("delivery", state, newest, detail.into()) };
        true
    }

    fn flow(&mut self, now: f64) -> LiveFlow {
        let mut unknowns = self.chosen.unknowns.clone();
        let sessions = self.ours(&mut unknowns);
        let git = source(
            "git",
            "read",
            None,
            format!("{} repository(ies); branches are as last fetched, nothing is fetched here", self.chosen.repos.len()),
        );
        let mut sources = self.people.sources(&sessions);
        sources.extend([git, self.runs.source.clone(), self.changes.source.clone(), self.orca.source.clone(), self.delivery.source.clone()]);
        unknowns.push("sessions and working trees are this machine's: what is open on another machine is not seen here".into());
        unknowns.push("a commit belongs to the working tree it was made in: no record says which of the sessions there made it".into());
        let facts = Facts {
            forjen: crate::context::VERSION.into(),
            org: crate::context::organization().unwrap_or_default().into(),
            machine: forjen_engine::sys::hostname(),
            now,
            since: now - self.window,
            repos: self.chosen.repos.iter().map(|r| r.facts.clone()).collect(),
            sessions,
            changes: self.changes.value.clone(),
            runs: self.runs.value.clone(),
            deliveries: self.delivery.value.clone(),
            orca: self.orca.trees.clone(),
            sources,
            unknowns,
        };
        self.answers.assemble(&facts, &self.chosen.repos)
    }

    /// The sessions of these repositories: by their directory, or, once it is gone, by what was recorded
    /// as they started. The rest are counted and not named.
    fn ours(&self, unknowns: &mut Vec<String>) -> Vec<Session> {
        let org = crate::context::organization().unwrap_or_default();
        let trees: Vec<&str> = self.chosen.repos.iter().flat_map(|r| &r.facts.trees).map(|t| t.path.as_str()).collect();
        let (mut ours, mut elsewhere) = (Vec::new(), 0u32);
        for session in &self.sessions {
            if trees.iter().any(|tree| Path::new(&session.cwd).starts_with(tree)) {
                ours.push(session.clone());
                continue;
            }
            let place = super::available::recorded_place(&format!("{}:{}", session.source, session.id))
                .filter(|p| p.org == org && !Path::new(&session.cwd).is_dir());
            match place.filter(|p| self.chosen.repos.iter().any(|r| r.facts.name == p.repo)) {
                Some(place) => ours.push(Session { repo: place.repo, ..session.clone() }),
                None => elsewhere += 1,
            }
        }
        if elsewhere > 0 {
            unknowns.push(format!("{elsewhere} session(s) of the window worked outside these repositories, or in a directory that is gone and was not recorded: not shown"));
        }
        ours
    }
}

/// Prints the flow, and says whether anybody still reads.
fn print(flow: &LiveFlow, given: &Given) -> Result<bool, String> {
    let written = write(flow, given, &mut std::io::stdout().lock());
    forjen_engine::say::still_read(written).map_err(|e| format!("the flow could not be printed whole: {e}"))
}

fn write(flow: &LiveFlow, given: &Given, out: &mut impl Write) -> std::io::Result<()> {
    if given.follow {
        serde_json::to_writer(&mut *out, flow)?;
        writeln!(out)?;
    } else if given.json {
        writeln!(out, "{}", serde_json::to_string_pretty(flow)?)?;
    } else {
        write!(out, "{}", text::of(flow))?;
    }
    out.flush()
}

pub fn command(given: Given) -> Result<i32, String> {
    let mut watch = Watch::new(&given)?;
    if watch.chosen.repos.is_empty() {
        return Err(format!("no repository to look at: {}", watch.chosen.unknowns.join("; ")));
    }
    let now = forjen_engine::sys::now();
    watch.look(now, if given.follow { Look::First } else { Look::Only });
    let last = watch.flow(now);
    if print(&last, &given)? && given.follow {
        follow(&mut watch, last, &given)?;
    }
    Ok(exit::PASS)
}

/// Looks until whoever reads goes away: its pipe closed, or the process that started this one gone.
fn follow(watch: &mut Watch, mut last: LiveFlow, given: &Given) -> Result<(), String> {
    let reader = std::os::unix::process::parent_id();
    let mut pause = Duration::ZERO;
    loop {
        std::thread::sleep(std::mem::replace(&mut pause, LOOK));
        if std::os::unix::process::parent_id() != reader {
            return Ok(());
        }
        let now = forjen_engine::sys::now();
        if !watch.look(now, Look::Again) {
            continue;
        }
        let flow = watch.flow(now);
        if !flow.says_the_same(&last) {
            if !print(&flow, given)? {
                return Ok(());
            }
            last = flow;
        }
    }
}
