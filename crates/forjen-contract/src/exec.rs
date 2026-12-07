//! The execution contract: what it means to run a command of the project. The verifier only knows this
//! trait, so it works the same with or without resource admission.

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
}

pub trait Executor {
    fn run(&self, spec: &ExecSpec) -> ExecOutcome;
}
