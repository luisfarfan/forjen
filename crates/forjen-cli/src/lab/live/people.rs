//! The sessions of Claude Code and Codex on this machine, read again only where their files changed. Each
//! agent's own files are read and never written; a transcript is read only at its ends, for the model and
//! the state of its last turn.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use forjen_contract::live::{LiveSource, LiveState};
use forjen_lab::collect::{claude, codex};
use forjen_lab::live::agents::{self, Registered, Started};
use forjen_lab::live::graph::{Agent, Session};

use super::{Stamp, stamp};

/// Agents listed for one session, the newest first; those not finished are always listed.
const AGENTS: usize = 40;
/// Bytes read at each end of a record.
const END: u64 = 96 * 1024;
/// Seconds between looks for transcripts of sessions that are no longer open.
const LOOK: f64 = 30.0;
/// The last write of a session at work moves all the time: it is said in steps of this many seconds.
const STEP: f64 = 15.0;
const MAX_FILE: u64 = 4 * 1024 * 1024;

/// A Codex thread, how its last turn went, and its model.
type ThreadEnd = (agents::Thread, Option<agents::Turn>, String);

pub struct People {
    claude: Vec<PathBuf>,
    codex: PathBuf,
    looked: f64,
    /// The transcripts of the window: session → file.
    transcripts: BTreeMap<String, PathBuf>,
    rollouts: Vec<PathBuf>,
    /// What each file said when it was last read, by its stamp then.
    metas: BTreeMap<PathBuf, (Stamp, Option<Started>)>,
    ends: BTreeMap<PathBuf, (Stamp, f64, String, String)>,
    threads: BTreeMap<PathBuf, (Stamp, Option<ThreadEnd>)>,
    /// The agents of sessions that are closed: read once, and again only if the session is taken up.
    closed: BTreeMap<PathBuf, (Option<Stamp>, Vec<Agent>, u32)>,
    /// The processes found to be the ones that registered, by number and start: asked once each.
    same: BTreeSet<(i32, String)>,
}

/// A whole file, when it is one: a link, a device or a pipe is not followed, and what grows past the limit
/// as it is read is not kept.
pub fn read(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok().filter(|m| m.is_file() && m.len() <= MAX_FILE)?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path).ok()?.take(MAX_FILE + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_FILE).then(|| String::from_utf8(bytes).ok()).flatten()
}

/// Whether the process that registered a session still runs: a number given since to another process is not it.
fn runs(session: &Registered) -> bool {
    if !forjen_engine::procs::alive(session.pid) {
        return false;
    }
    let said = session.process.split_whitespace().collect::<Vec<_>>().join(" ");
    let now = if cfg!(target_os = "linux") {
        forjen_engine::procs::identity(session.pid)
    } else {
        // As Claude Code writes it: the same words, in UTC.
        let ask = ["/bin/ps", "-p", &session.pid.to_string(), "-o", "lstart="].map(str::to_string);
        let utc = [("TZ".to_string(), "UTC".to_string()), ("LC_ALL".to_string(), "C".to_string())];
        forjen_engine::sys::run_tool(&ask, &utc, std::time::Duration::from_secs(2))
            .map(|(_, text)| text.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    // A moment written in another shape proves nothing: only two of one shape that differ do.
    let alike = |now: &String| now.split(' ').count() == said.split(' ').count();
    said.is_empty() || now.filter(alike).is_none_or(|now| now == said)
}

fn piece(path: &Path, from: SeekFrom, most: u64) -> String {
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|mut file| {
        file.seek(from)?;
        file.take(most).read_to_end(&mut bytes)
    });
    if read.is_err() { String::new() } else { String::from_utf8_lossy(&bytes).into_owned() }
}

fn tail(path: &Path, len: u64) -> String {
    piece(path, SeekFrom::Start(len.saturating_sub(END)), END)
}

/// The first line of a record, however long: a thread's holds its instructions, which are not kept.
fn first_line(path: &Path) -> String {
    use std::io::BufRead;
    let mut line = String::new();
    let Ok(file) = std::fs::File::open(path) else { return line };
    let _ = std::io::BufReader::new(file.take(MAX_FILE)).read_line(&mut line);
    line
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    out.sort();
    out
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn step(at: f64) -> f64 {
    (at / STEP).floor() * STEP
}

/// Where Claude Code keeps its records: the directory named, else the one of this environment, the usual
/// one, and those beside it that hold sessions (`~/.claude-<name>`, one per account).
pub fn claude_dirs(named: &[PathBuf]) -> Vec<PathBuf> {
    if !named.is_empty() {
        return named.to_vec();
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let beside = entries(&home).into_iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".claude-")));
    let all = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).into_iter().chain([home.join(".claude")]).chain(beside);
    let mut seen = BTreeSet::new();
    all.filter(|dir| dir.join("sessions").is_dir() || dir.join("projects").is_dir()).filter(|dir| seen.insert(dir.canonicalize().ok())).collect()
}

impl People {
    pub fn new(claude: Vec<PathBuf>, codex: PathBuf) -> People {
        People {
            claude,
            codex,
            looked: f64::MIN,
            transcripts: BTreeMap::new(),
            rollouts: Vec::new(),
            metas: BTreeMap::new(),
            ends: BTreeMap::new(),
            threads: BTreeMap::new(),
            closed: BTreeMap::new(),
            same: BTreeSet::new(),
        }
    }

    /// Every session of the window, whatever repository it is in.
    pub fn read(&mut self, now: f64, since: f64) -> Vec<Session> {
        let registered = self.registered();
        let unseen = registered.iter().any(|r| !self.transcripts.contains_key(&r.session));
        if now - self.looked >= LOOK || (unseen && now - self.looked >= 2.0) {
            self.look(since);
            self.looked = now;
        }
        let mut out = self.claude_sessions(&registered, now);
        out.extend(self.codex_sessions(now, since));
        out
    }

    pub fn sources(&self, sessions: &[Session]) -> Vec<LiveSource> {
        let source = |name: &str, there: bool, detail: String| {
            let newest =
                sessions.iter().filter(|s| s.source == name).filter_map(|s| s.at).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
            LiveSource { name: name.into(), state: if there { "read" } else { "absent" }.into(), newest, detail }
        };
        vec![
            source(
                claude::SOURCE,
                !self.claude.is_empty(),
                format!("the open sessions it registers, and what each records of its agents, in {} directory(ies)", self.claude.len()),
            ),
            source(
                codex::SOURCE,
                self.codex.join("sessions").is_dir(),
                "the records of its threads; it keeps no list of the sessions that are open".into(),
            ),
        ]
    }

    fn registered(&self) -> Vec<Registered> {
        let files = self.claude.iter().flat_map(|dir| entries(&dir.join("sessions")));
        files.filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| agents::registered(&read(&p)?)).collect()
    }

    fn look(&mut self, since: f64) {
        let recent = |path: &PathBuf| stamp(path).is_some_and(|s| s.seconds() >= since);
        let mut projects = BTreeSet::new();
        self.transcripts.clear();
        for dir in self.claude.iter().filter_map(|d| d.join("projects").canonicalize().ok()) {
            if projects.insert(dir.clone()) {
                let files = entries(&dir).into_iter().flat_map(|project| entries(&project)).filter(|p| p.extension().is_some_and(|e| e == "jsonl"));
                self.transcripts.extend(files.filter(recent).map(|p| (stem(&p), p)));
            }
        }
        let days = |dir: PathBuf| entries(&dir);
        let all = days(self.codex.join("sessions")).into_iter().flat_map(days).flat_map(days).flat_map(days);
        self.rollouts = all.filter(|p| stem(p).starts_with("rollout-")).filter(recent).collect();
        let kept: BTreeSet<&PathBuf> = self.transcripts.values().collect();
        self.ends.retain(|path, _| kept.contains(path));
        let open: BTreeSet<PathBuf> = self.transcripts.values().map(|t| t.with_extension("").join("subagents")).collect();
        self.closed.retain(|dir, _| open.contains(dir));
        self.metas.retain(|path, _| path.is_file());
        self.threads.retain(|path, _| path.is_file());
    }

    fn claude_sessions(&mut self, registered: &[Registered], now: f64) -> Vec<Session> {
        let jobs: BTreeMap<String, agents::Job> = self
            .claude
            .iter()
            .flat_map(|dir| entries(&dir.join("jobs")))
            .filter_map(|job| agents::job(&read(&job.join("state.json"))?))
            .map(|job| (job.session.clone(), job))
            .collect();
        // One session registered twice was cut short and taken up again: the process that runs is it.
        let mut open: BTreeMap<&str, (&Registered, bool)> = BTreeMap::new();
        for one in registered {
            let runs = self.runs(one);
            if runs || open.get(one.session.as_str()).is_none_or(|(_, other)| !other) {
                open.insert(&one.session, (one, runs));
            }
        }
        let ids: BTreeSet<String> = self.transcripts.keys().cloned().chain(open.keys().map(|s| (*s).to_string())).collect();
        ids.into_iter()
            .filter(|id| agents::is_session(id))
            .map(|id| self.claude_session(&id, open.get(id.as_str()).copied(), jobs.get(&id), now))
            .collect()
    }

    fn runs(&mut self, session: &Registered) -> bool {
        let who = (session.pid, session.process.clone());
        if self.same.contains(&who) {
            return forjen_engine::procs::alive(session.pid);
        }
        let runs = runs(session);
        if runs {
            self.same.insert(who);
        }
        runs
    }

    fn claude_session(&mut self, id: &str, open: Option<(&Registered, bool)>, job: Option<&agents::Job>, now: f64) -> Session {
        let transcript = self.transcripts.get(id).cloned();
        let written = transcript.as_deref().and_then(stamp);
        let (cwd, model) = transcript.as_deref().zip(written).map(|(path, at)| self.ends_of(path, at, now)).unwrap_or_default();
        let (open, running) = (open.map(|(r, _)| r), open.map(|(_, runs)| runs));
        let (state, why) = match (open, job) {
            (Some(registered), _) => registered.state(running == Some(true)),
            (None, Some(job)) => (job.state, job.why),
            (None, None) => (LiveState::Done, "it is no longer open"),
        };
        let last = written.map(|s| s.seconds()).or(open.and_then(|r| r.status_at)).or(job.and_then(|j| j.at));
        let (agents, more_agents) =
            transcript.as_deref().map(|path| self.agents_of(&path.with_extension("").join("subagents"), running, now)).unwrap_or_default();
        Session {
            source: claude::SOURCE.into(),
            id: id.into(),
            in_runs: forjen_engine::ledger::session_digest(id),
            cwd: open.map(|r| r.cwd.clone()).or(job.map(|j| j.cwd.clone())).unwrap_or(cwd),
            repo: String::new(),
            kind: open.map(|r| r.kind.clone()).or(job.map(|_| "background".into())).unwrap_or_default(),
            model,
            state,
            why: why.into(),
            started: open.and_then(|r| r.started),
            at: last.map(step),
            agents,
            more_agents,
        }
    }

    /// The directory a transcript names first and the model it names last, read again at most every step.
    fn ends_of(&mut self, path: &Path, at: Stamp, now: f64) -> (String, String) {
        if let Some((seen, read, cwd, model)) = self.ends.get(path)
            && (*seen == at || now - read < STEP)
        {
            return (cwd.clone(), model.clone());
        }
        let before = self.ends.get(path).map(|(_, _, cwd, model)| (cwd.clone(), model.clone())).unwrap_or_default();
        let cwd = if before.0.is_empty() { agents::cwd_in(&piece(path, SeekFrom::Start(0), END)) } else { before.0 };
        let model = Some(agents::model_in(&tail(path, at.len))).filter(|m| !m.is_empty()).unwrap_or(before.1);
        self.ends.insert(path.into(), (at, now, cwd.clone(), model.clone()));
        (cwd, model)
    }

    fn agents_of(&mut self, dir: &Path, running: Option<bool>, now: f64) -> (Vec<Agent>, u32) {
        if running.is_some() {
            self.closed.remove(dir);
            return self.read_agents(dir, running, now);
        }
        let at = stamp(dir);
        if let Some((_, agents, more)) = self.closed.get(dir).filter(|(seen, ..)| *seen == at) {
            return (agents.clone(), *more);
        }
        let (agents, more) = self.read_agents(dir, running, now);
        self.closed.insert(dir.into(), (at, agents.clone(), more));
        (agents, more)
    }

    fn read_agents(&mut self, dir: &Path, running: Option<bool>, now: f64) -> (Vec<Agent>, u32) {
        let mut found: Vec<(f64, Agent)> = Vec::new();
        // One level more for the agents a workflow started.
        let files = entries(dir).into_iter().flat_map(|p| if p.is_dir() { entries(&p) } else { vec![p] });
        let files = files.flat_map(|p| if p.is_dir() { entries(&p) } else { vec![p] });
        for path in files.filter(|p| p.to_string_lossy().ends_with(".meta.json")) {
            let Some(at) = stamp(&path) else { continue };
            let known = self.metas.get(&path).filter(|(seen, _)| *seen == at).map(|(_, meta)| meta.clone());
            let Some(meta) = known.unwrap_or_else(|| {
                let meta = read(&path).and_then(|text| agents::started(&text));
                self.metas.insert(path.clone(), (at, meta.clone()));
                meta
            }) else {
                continue;
            };
            let id = stem(&path).trim_end_matches(".meta").trim_start_matches("agent-").to_string();
            let transcript = stamp(&path.with_file_name(format!("agent-{id}.jsonl")));
            let last = transcript.map_or(at.seconds(), |t| t.seconds().max(at.seconds()));
            let (state, why) = meta.state(running, Some(now - last));
            found.push((
                last,
                Agent {
                    id,
                    parent: meta.parent,
                    role: meta.role,
                    model: meta.model,
                    cwd: meta.worktree,
                    state,
                    why: why.into(),
                    started: None,
                    at: Some(step(last)),
                },
            ));
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
        let total = found.len();
        let kept: Vec<Agent> =
            found.into_iter().enumerate().filter(|(i, (_, a))| *i < AGENTS || a.state == LiveState::Active).map(|(_, (_, a))| a).collect();
        let more = (total - kept.len()) as u32;
        (kept, more)
    }

    fn codex_sessions(&mut self, now: f64, since: f64) -> Vec<Session> {
        let mut sessions: BTreeMap<String, Session> = BTreeMap::new();
        let mut started: Vec<(String, Agent)> = Vec::new();
        for path in self.rollouts.clone() {
            let Some(at) = stamp(&path).filter(|s| s.seconds() >= since) else { continue };
            let known = self.threads.get(&path).filter(|(seen, _)| *seen == at).map(|(_, read)| read.clone());
            let read = known.unwrap_or_else(|| {
                let head = self.threads.get(&path).and_then(|(_, read)| read.as_ref()).map(|(thread, ..)| thread.clone());
                let read = head.or_else(|| agents::thread(&first_line(&path))).map(|thread| {
                    let end = tail(&path, at.len);
                    // Only how the last turn went is held, never what was written in it. A long turn began
                    // before the end of its record: what was known of it stands, or it is looked for once.
                    let before = self.threads.get(&path).and_then(|(_, read)| read.as_ref()).map(|(_, turn, _)| *turn);
                    let further = || agents::turn_event(&piece(&path, SeekFrom::Start(at.len.saturating_sub(MAX_FILE)), MAX_FILE));
                    let turn = agents::turn_event(&end).or_else(|| before.unwrap_or_else(further));
                    (thread, turn, agents::codex_model(&end))
                });
                self.threads.insert(path.clone(), (at, read.clone()));
                read
            });
            let Some((thread, turn, model)) = read else { continue };
            let (state, why) = agents::turn(turn, now - at.seconds());
            let last = Some(step(at.seconds()));
            if thread.parent.is_empty() {
                let session = Session {
                    source: codex::SOURCE.into(),
                    in_runs: forjen_engine::ledger::session_digest(&thread.id),
                    cwd: thread.cwd,
                    kind: thread.origin,
                    model,
                    state,
                    why: why.into(),
                    started: thread.started,
                    at: last,
                    id: thread.id.clone(),
                    ..Session::default()
                };
                sessions.insert(thread.id, session);
            } else {
                let agent = Agent {
                    id: thread.id,
                    parent: String::new(),
                    role: thread.role,
                    model,
                    cwd: String::new(),
                    state,
                    why: why.into(),
                    started: thread.started,
                    at: last,
                };
                started.push((thread.parent, agent));
            }
        }
        // A thread another thread started is that one's agent; so is the one it started in turn.
        let parents: BTreeMap<String, String> = started.iter().map(|(parent, agent)| (agent.id.clone(), parent.clone())).collect();
        for (parent, mut agent) in started {
            let mut root = parent.clone();
            for _ in 0..16 {
                let Some(above) = parents.get(&root) else { break };
                root.clone_from(above);
            }
            if root != parent {
                agent.parent = parent;
            }
            if let Some(session) = sessions.get_mut(&root) {
                session.agents.push(agent);
            }
        }
        sessions.into_values().collect()
    }
}
