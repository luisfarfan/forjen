//! What an agent writes about a session while it runs.
//!
//! Claude Code keeps a file per open session (`sessions/<pid>.json`: the session, its process, whether a
//! turn is in progress), a record per background session (`jobs/<id>/state.json`) and one per agent a
//! session started (`…/<session>/subagents/agent-<id>.meta.json`: its kind, the agent that started it, its
//! working tree, whether it finished). Codex writes the thread that started each thread in the first line of
//! its record, and the start and end of each turn after it.

use forjen_contract::live::LiveState;
use serde_json::Value;

use crate::time;

/// An open session of Claude Code, as its process registers it.
#[derive(Clone, Debug, PartialEq)]
pub struct Registered {
    pub session: String,
    pub pid: i32,
    /// When that process started, as it wrote it: what tells it from one given the same number later.
    pub process: String,
    pub cwd: String,
    /// `interactive`, `background`…
    pub kind: String,
    pub started: Option<f64>,
    /// `busy`, `idle`, `waiting`; empty when the version does not say.
    pub status: String,
    pub status_at: Option<f64>,
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// An identifier or a name from a vocabulary; anything that could be a sentence is dropped.
fn name(value: &Value, key: &str) -> String {
    let found = text(value, key);
    let fits = found.len() <= 80 && found.chars().all(|c| c.is_alphanumeric() || "-_.:/[]".contains(c));
    if fits { found } else { String::new() }
}

/// Seconds from a number of milliseconds.
fn millis(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64).map(|ms| ms / 1000.0)
}

/// A session's identifier is a file name in the agent's own directories: only what is safe as one.
pub fn is_session(id: &str) -> bool {
    (8..=80).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn registered(json: &str) -> Option<Registered> {
    let value: Value = serde_json::from_str(json).ok()?;
    let session = text(&value, "sessionId");
    let pid = i32::try_from(value.get("pid")?.as_i64()?).ok().filter(|pid| *pid > 1)?;
    is_session(&session).then(|| Registered {
        session,
        pid,
        process: text(&value, "procStart"),
        cwd: text(&value, "cwd"),
        kind: name(&value, "kind"),
        started: millis(&value, "startedAt"),
        status: name(&value, "status"),
        status_at: millis(&value, "statusUpdatedAt").or_else(|| millis(&value, "updatedAt")),
    })
}

impl Registered {
    /// What the registration says, given whether its process still runs. The end of a turn is not the end
    /// of the session, and a process that is gone without removing its file did not say how it ended.
    pub fn state(&self, running: bool) -> (LiveState, &'static str) {
        match (running, self.status.as_str()) {
            (false, _) => (LiveState::Unknown, "its process is gone and it did not record an end: closed abruptly"),
            (true, "busy") => (LiveState::Active, "a turn is in progress"),
            (true, "idle") => (LiveState::Idle, "open; its last turn ended"),
            (true, "waiting") => (LiveState::Blocked, "it is waiting for a person's answer"),
            (true, "") => (LiveState::Unknown, "its process runs; this version does not say whether a turn is in progress"),
            (true, _) => (LiveState::Unknown, "its process runs, in a status this FORJEN does not know"),
        }
    }
}

/// A background session of Claude Code.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub session: String,
    pub cwd: String,
    pub state: LiveState,
    pub why: &'static str,
    pub at: Option<f64>,
}

pub fn job(json: &str) -> Option<Job> {
    let value: Value = serde_json::from_str(json).ok()?;
    let session = text(&value, "sessionId");
    let (state, why) = match name(&value, "state").as_str() {
        "working" | "running" => (LiveState::Unknown, "last recorded as working, and no process of it is registered"),
        "blocked" => (LiveState::Blocked, "a background session that needs a person"),
        "done" | "completed" => (LiveState::Done, "a background session that finished"),
        "failed" => (LiveState::Failed, "a background session that failed"),
        "stopped" => (LiveState::Cancelled, "a background session that was stopped"),
        _ => (LiveState::Unknown, "a background session in a state this FORJEN does not know"),
    };
    is_session(&session).then(|| Job { session, cwd: text(&value, "cwd"), state, why, at: time::parse(&text(&value, "updatedAt")) })
}

/// An agent a session of Claude Code started.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Started {
    /// The agent that started it; empty when the session did.
    pub parent: String,
    pub role: String,
    pub model: String,
    /// The working tree made for it, when it was given one of its own.
    pub worktree: String,
    pub finished: bool,
    pub stopped: bool,
}

pub fn started(json: &str) -> Option<Started> {
    let value: Value = serde_json::from_str(json).ok()?;
    let yes = |key: &str| value.get(key).and_then(Value::as_bool).unwrap_or(false);
    Some(Started {
        parent: name(&value, "parentAgentId"),
        role: name(&value, "agentType"),
        model: name(&value, "model"),
        worktree: text(&value, "worktreePath"),
        finished: yes("finished"),
        stopped: yes("stoppedByUser"),
    })
}

/// How long an agent may write nothing and still be taken as working: a long command writes nothing.
pub const QUIET: f64 = 300.0;

impl Started {
    /// `running`: whether its session's process runs; none when the session was closed and is no longer
    /// registered. `written`: seconds since its transcript last grew.
    pub fn state(&self, running: Option<bool>, written: Option<f64>) -> (LiveState, &'static str) {
        match (self.stopped, self.finished, running, written) {
            (true, ..) => (LiveState::Cancelled, "a person stopped it"),
            (_, true, ..) => (LiveState::Done, "it finished"),
            (_, _, None, _) => (LiveState::Done, "its session is closed; no end of its own was recorded"),
            (_, _, Some(false), _) => (LiveState::Unknown, "its session was cut short and no end was recorded for it"),
            (_, _, Some(true), Some(quiet)) if quiet <= QUIET => (LiveState::Active, "not finished, and writing its record"),
            (_, _, Some(true), _) => (LiveState::Unknown, "not recorded as finished, and silent for more than five minutes"),
        }
    }
}

/// The last model a transcript names in the piece of it given (its end), and the directory its records
/// name first. Lines cut by the piece are skipped.
pub fn model_in(tail: &str) -> String {
    let model = |line: &str| {
        let value: Value = serde_json::from_str(line).ok()?;
        Some(name(value.get("message")?, "model")).filter(|m| !m.is_empty())
    };
    tail.lines().rev().filter(|line| line.contains("\"model\"")).find_map(model).unwrap_or_default()
}

pub fn cwd_in(head: &str) -> String {
    head.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).map(|v| text(&v, "cwd")).find(|cwd| !cwd.is_empty()).unwrap_or_default()
}

/// A thread of Codex, from the first line of its record.
#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub id: String,
    /// The thread that started it, as Codex records it; empty for one a person started.
    pub parent: String,
    pub cwd: String,
    /// `cli`, `exec`, `vscode`; `subagent` when another thread started it.
    pub origin: String,
    pub role: String,
    pub started: Option<f64>,
}

pub fn thread(first_line: &str) -> Option<Thread> {
    let value: Value = serde_json::from_str(first_line).ok()?;
    let meta = value.get("payload").filter(|_| value.get("type").and_then(Value::as_str) == Some("session_meta"))?;
    let id = text(meta, "id");
    let spawn = meta.get("source").and_then(|s| s.get("subagent"));
    let parent = Some(name(meta, "parent_thread_id"))
        .filter(|p| !p.is_empty())
        .or_else(|| spawn.and_then(|s| s.get("thread_spawn")).map(|s| name(s, "parent_thread_id")))
        .unwrap_or_default();
    let origin = if spawn.is_some() { "subagent".into() } else { name(meta, "source") };
    is_session(&id).then(|| Thread {
        id,
        parent,
        cwd: text(meta, "cwd"),
        origin,
        role: name(meta, "agent_role"),
        started: time::parse(&text(meta, "timestamp")),
    })
}

/// How a turn of Codex went, by the event that says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Started,
    Ended,
    Interrupted,
}

/// The last turn event in a piece of a record; what is written in a turn is never taken for one.
pub fn turn_event(piece: &str) -> Option<Turn> {
    let event = |line: &str| {
        let value: Value = serde_json::from_str(line).ok()?;
        let payload = value.get("payload").filter(|_| value.get("type").and_then(Value::as_str) == Some("event_msg"))?;
        match payload.get("type").and_then(Value::as_str)? {
            "task_started" => Some(Turn::Started),
            "task_complete" => Some(Turn::Ended),
            "turn_aborted" => Some(Turn::Interrupted),
            _ => None,
        }
    };
    piece.lines().rev().filter(|l| l.contains("\"task_") || l.contains("\"turn_aborted\"")).find_map(event)
}

/// Where a Codex thread stands. Codex keeps no list of its open processes: a turn that started and has not
/// ended is taken as working only while the record grows.
pub fn turn(last: Option<Turn>, written: f64) -> (LiveState, &'static str) {
    match last {
        Some(Turn::Ended) => (LiveState::Idle, "its last turn ended; Codex does not record whether the session is still open"),
        Some(Turn::Interrupted) => (LiveState::Cancelled, "its last turn was interrupted"),
        Some(Turn::Started) if written <= QUIET => (LiveState::Active, "a turn started and has not ended, and it is writing its record"),
        Some(Turn::Started) => (LiveState::Unknown, "a turn started and never ended, and nothing was written for more than five minutes"),
        None => (LiveState::Unknown, "its record does not say how its last turn went"),
    }
}

/// The model of the last turn of a Codex record.
pub fn codex_model(tail: &str) -> String {
    let model = |line: &str| {
        let value: Value = serde_json::from_str(line).ok()?;
        let context = value.get("type").and_then(Value::as_str) == Some("turn_context");
        Some(name(value.get("payload")?, "model")).filter(|m| context && !m.is_empty())
    };
    tail.lines().rev().filter(|line| line.contains("\"turn_context\"")).find_map(model).unwrap_or_default()
}
