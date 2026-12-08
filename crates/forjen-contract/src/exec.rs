//! The execution contract: what it means to run a command of the project. The verifier only knows this
//! trait, so it does not depend on how the machine takes turns.

use std::path::PathBuf;
use std::time::Duration;

use crate::profile::ExecClass;

#[derive(Clone, Debug)]
pub struct ExecSpec {
    /// Short name for reports and for whoever watches the machine.
    pub label: String,
    /// Command line, run through the platform shell.
    pub run: String,
    pub cwd: PathBuf,
    pub timeout: Duration,
    pub class: ExecClass,
    /// Extra environment for the command.
    pub env: Vec<(String, String)>,
    /// The repository the command belongs to and the key of what it would prove: two identical runs do
    /// not need to happen at once.
    pub repo: String,
    pub key: String,
    /// Let the command write straight to the terminal instead of capturing its output.
    pub passthrough: bool,
    /// The resource profile of the machine's engine to run under. Empty: decided by `class`.
    pub resources: String,
    /// The check of the profile this command is, when it is one.
    pub check: String,
    /// The command is a test runner: when it fails, tests failed.
    pub test: bool,
}

impl ExecSpec {
    /// A light command with nothing but its line and where it runs.
    pub fn new(label: impl Into<String>, run: impl Into<String>, cwd: PathBuf, timeout: Duration) -> ExecSpec {
        ExecSpec {
            label: label.into(),
            run: run.into(),
            cwd,
            timeout,
            class: ExecClass::Light,
            env: Vec::new(),
            repo: String::new(),
            key: String::new(),
            passthrough: false,
            resources: String::new(),
            check: String::new(),
            test: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecStatus {
    /// The command ran to the end with this exit code.
    Exited(i32),
    TimedOut,
    /// The command could not start, or was not allowed to (no room on the machine within the wait).
    NotRun(String),
}

#[derive(Clone, Debug)]
pub struct ExecOutcome {
    pub status: ExecStatus,
    /// The end of the combined output.
    pub output: String,
    pub duration: Duration,
    /// How long it waited for room on the machine before starting.
    pub waited: Duration,
    /// Why it ended as it did, when whoever ran it knows more than the status says.
    pub reason: String,
    /// The run of the machine's ledger this was, when it was recorded as one.
    pub run: String,
}

pub trait Executor {
    fn run(&self, spec: &ExecSpec) -> ExecOutcome;
}
