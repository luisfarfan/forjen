//! What a caller asks the engine to run, and who is asking.
//!
//! The request travels from the client to its supervisor through a pipe and lives only in their memory:
//! the command line and its environment are never written to disk. The ledger keeps a digest of the
//! command, the names of who asked and the exact state of the code.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use forjen_contract::run::{CodeState, Requester};
use serde::{Deserialize, Serialize};

use crate::sys::{capture, sha256_hex};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Request {
    pub id: String,
    /// Where the machine's ledger and logs live.
    pub home: PathBuf,
    pub label: String,
    /// The check of the repository's profile this run is, when it is one.
    pub check: String,
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    /// Added to the environment the supervisor inherited.
    pub env: BTreeMap<String, String>,
    pub profile: String,
    pub priority: i32,
    /// Runs that name the same group never overlap.
    pub exclusive: String,
    /// What a pass of this run proves. A second run with the same key waits for the first instead of
    /// repeating it at the same time.
    pub key: String,
    pub parent: Option<String>,
    pub retry_of: Option<String>,
    pub attempt: u32,
    pub min_workers: Option<u32>,
    pub max_workers: Option<u32>,
    pub queue_timeout: Option<f64>,
    pub run_timeout: Option<f64>,
    pub stall_timeout: Option<f64>,
    /// The command is a test runner: when it fails, tests failed.
    pub test: bool,
    /// Forward the output to the supervisor's own stdout and stderr as it arrives.
    pub echo: bool,
    pub requester: Requester,
    pub code: CodeState,
}

impl Request {
    /// A digest of the command line: enough to tell two commands apart, not to read them.
    pub fn command_digest(&self) -> String {
        sha256_hex(self.argv.join("\0").as_bytes())[..16].to_string()
    }
}

/// The facts of a CI run worth keeping, each read from its variable. A closed list: nothing else of
/// the environment is recorded.
const CI_FACTS: &[(&str, &str)] = &[
    ("repository", "GITHUB_REPOSITORY"),
    ("sha", "GITHUB_SHA"),
    ("ref", "GITHUB_REF"),
    ("run", "GITHUB_RUN_ID"),
    ("attempt", "GITHUB_RUN_ATTEMPT"),
    ("job", "GITHUB_JOB"),
    ("workflow", "GITHUB_WORKFLOW"),
    ("event", "GITHUB_EVENT_NAME"),
    ("runner", "RUNNER_NAME"),
];

/// Labels any integrating tool may declare, each in its `FORJEN_<LABEL>` variable.
const LABELS: &[&str] = &["session", "agent", "task", "plan", "workflow", "deploy", "worker"];

/// Agents that announce themselves, and the variable that holds their session.
const AGENTS: &[(&str, &str, &str)] = &[("CLAUDECODE", "claude-code", "CLAUDE_CODE_SESSION_ID"), ("CODEX_THREAD_ID", "codex", "CODEX_THREAD_ID")];

fn digest(value: &str) -> String {
    sha256_hex(value.as_bytes())[..8].to_string()
}

/// True when an AI agent is driving this process, by the markers agents set themselves.
pub fn agent_marker(env: &dyn Fn(&str) -> Option<String>) -> Option<&'static str> {
    AGENTS.iter().find(|(marker, _, _)| env(marker).is_some_and(|value| !value.is_empty())).map(|(_, name, _)| *name)
}

/// Who is asking, from the environment. `correlation` maps a label to the variable an integrating
/// tool sets for it (the machine's configuration: the engine names no orchestrator).
pub fn requester(env: &dyn Fn(&str) -> Option<String>, correlation: &BTreeMap<String, String>, at_terminal: bool) -> Requester {
    let set = |name: &str| env(name).filter(|value| !value.is_empty());
    let mut who = Requester::default();
    if set("GITHUB_ACTIONS").is_some() || set("CI").is_some() {
        who.kind = "ci".into();
        who.name = if set("GITHUB_ACTIONS").is_some() { "github-actions".into() } else { "ci".into() };
        who.ci = CI_FACTS.iter().filter_map(|(fact, variable)| Some((fact.to_string(), set(variable)?))).collect();
    }
    if let Some((_, name, session)) = AGENTS.iter().find(|(marker, _, _)| set(marker).is_some()) {
        who.kind = "agent".into();
        who.name = name.to_string();
        who.session = set(session).map(|id| digest(&id)).unwrap_or_default();
    }
    if who.kind.is_empty() {
        who.kind = if at_terminal { "person".into() } else { "unknown".into() };
    }
    for label in LABELS {
        if let Some(value) = set(&format!("FORJEN_{}", label.to_uppercase())) {
            who.labels.insert(label.to_string(), value);
        }
    }
    for (label, variable) in correlation {
        if let Some(value) = set(variable) {
            who.labels.entry(label.clone()).or_insert(value);
        }
    }
    if let Some(session) = who.labels.remove("session") {
        who.session = digest(&session);
    }
    who
}

fn git(cwd: &Path, args: &[&str]) -> Option<String> {
    let mut full = vec!["-C", cwd.to_str()?];
    full.extend_from_slice(args);
    capture("git", &full, Duration::from_secs(10)).map(|text| text.trim_end().to_string())
}

/// The exact code in a directory: its commit and, when the tree differs from it, a digest of the
/// difference. Outside a repository everything is empty, which is the truth.
pub fn code_state(cwd: &Path) -> CodeState {
    let Some(worktree) = git(cwd, &["rev-parse", "--show-toplevel"]) else {
        return CodeState::default();
    };
    let common = git(cwd, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).unwrap_or_default();
    let main = Path::new(&common).parent().unwrap_or(Path::new(&worktree));
    let mut code = CodeState {
        repo: main.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
        worktree,
        commit: git(cwd, &["rev-parse", "HEAD"]).unwrap_or_default(),
        branch: git(cwd, &["rev-parse", "--abbrev-ref", "HEAD"]).filter(|name| name != "HEAD").unwrap_or_default(),
        ..CodeState::default()
    };
    // No reading of the status is not a clean tree: it is a tree whose state is unknown.
    let Some(status) = git(cwd, &["status", "--porcelain=v1", "--untracked-files=all"]) else {
        code.dirty = true;
        return code;
    };
    if status.is_empty() {
        return code;
    }
    code.dirty = true;
    let changes = git(cwd, &["diff", "HEAD", "--binary"]);
    let untracked = git(cwd, &["ls-files", "--others", "--exclude-standard"]);
    if let (Some(changes), Some(untracked)) = (changes, untracked) {
        let mut state = changes;
        for file in untracked.lines() {
            let content = std::fs::read(Path::new(&code.worktree).join(file)).unwrap_or_default();
            state.push_str(&format!("\n{file}\0{}", sha256_hex(&content)));
        }
        code.snapshot = sha256_hex(state.as_bytes())[..16].to_string();
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
    }

    #[test]
    fn an_agent_is_named_and_its_session_kept_only_as_a_digest() {
        let who =
            requester(&env(&[("CLAUDECODE", "1"), ("CLAUDE_CODE_SESSION_ID", "0b1c-session-uuid"), ("FORJEN_TASK", "T-12")]), &BTreeMap::new(), true);
        assert_eq!((who.kind.as_str(), who.name.as_str()), ("agent", "claude-code"));
        assert_eq!(who.session.len(), 8);
        assert!(!serde_json::to_string(&who).unwrap().contains("0b1c-session-uuid"));
        assert_eq!(who.labels["task"], "T-12");
        assert_eq!(agent_marker(&env(&[("CODEX_THREAD_ID", "t1")])), Some("codex"));
        assert_eq!(agent_marker(&env(&[("CLAUDECODE", "")])), None);
    }

    #[test]
    fn ci_facts_are_a_closed_list() {
        let who = requester(
            &env(&[("GITHUB_ACTIONS", "true"), ("GITHUB_RUN_ID", "77"), ("GITHUB_JOB", "test"), ("GITHUB_TOKEN", "do-not-record")]),
            &BTreeMap::new(),
            false,
        );
        assert_eq!((who.kind.as_str(), who.name.as_str()), ("ci", "github-actions"));
        assert_eq!(who.ci.keys().map(String::as_str).collect::<Vec<_>>(), ["job", "run"]);
        assert!(!serde_json::to_string(&who).unwrap().contains("do-not-record"));
    }

    #[test]
    fn an_orchestrator_is_known_only_through_the_machine_configuration() {
        let map = BTreeMap::from([("terminal".to_string(), "SOME_TOOL_TERMINAL".to_string()), ("task".to_string(), "SOME_TOOL_TASK".to_string())]);
        let who = requester(&env(&[("SOME_TOOL_TERMINAL", "t-9"), ("SOME_TOOL_TASK", "from-tool"), ("FORJEN_TASK", "declared")]), &map, true);
        assert_eq!(who.kind, "person");
        assert_eq!((who.labels["terminal"].as_str(), who.labels["task"].as_str()), ("t-9", "declared"), "a declared label wins");
        assert_eq!(requester(&env(&[]), &BTreeMap::new(), false).kind, "unknown");
    }

    #[test]
    fn the_state_of_the_code_tells_a_commit_from_uncommitted_work() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(code_state(dir.path()), CodeState::default(), "not a repository");
        let run = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(dir.path()).args(args).output().unwrap().status.success());
        run(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        run(&["add", "."]);
        run(&["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "-m", "init"]);
        let clean = code_state(dir.path());
        assert!(clean.commit.len() == 40 && !clean.dirty && clean.snapshot.is_empty() && clean.branch == "main");
        std::fs::write(dir.path().join("a.txt"), "two\n").unwrap();
        let edited = code_state(dir.path());
        assert!(edited.dirty && edited.snapshot.len() == 16 && edited.commit == clean.commit);
        std::fs::write(dir.path().join("new.txt"), "x").unwrap();
        let more = code_state(dir.path());
        assert_ne!(more.snapshot, edited.snapshot, "an untracked file is part of the state");
        std::fs::write(dir.path().join("new.txt"), "y").unwrap();
        assert_ne!(code_state(dir.path()).snapshot, more.snapshot, "and so is its content");
    }
}
