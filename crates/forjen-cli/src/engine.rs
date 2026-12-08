//! The machine's engine as the commands use it. Every command of a project is a supervised run: it
//! waits for room, is recorded in the ledger with its output, and is stopped with everything it started.

use std::io::IsTerminal;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use forjen_contract::evidence::CheckResult;
use forjen_contract::exec::{ExecOutcome, ExecSpec, ExecStatus, Executor};
use forjen_contract::profile::{CheckDecl, ExecClass};
use forjen_contract::run::{CodeState, FailureClass, Requester, RunState, RunView};
use forjen_engine::client::{Engine, Finished};
use forjen_engine::config::Config;
use forjen_engine::request::{self, Request};
use forjen_engine::store::{RunRow, Store};
use forjen_engine::{ledger, sys};

use crate::context::{self, Ctx};
use crate::verify::Coordinator;

/// How much of a command's output the verifier reads.
const TAIL_BYTES: usize = 64 * 1024;

/// Set when FORJEN is asked to end: the runs it waits for are cancelled and it starts no other.
pub static STOP: AtomicBool = AtomicBool::new(false);
/// When it was first asked.
static ASKED_AT: OnceLock<Instant> = OnceLock::new();
/// Runs this process is waiting for.
static WAITING_FOR: AtomicUsize = AtomicUsize::new(0);
/// One request to end can arrive more than once: a signal sent to the whole process group reaches
/// FORJEN directly and again through a parent that hands on what it receives. Within this long of the
/// first it is the same request, not somebody insisting.
const SAME_REQUEST: Duration = Duration::from_secs(1);

/// Notes an interrupt. True when the process may end at once: the first request with nothing running,
/// or one that insists, later than an echo of the first would come. Otherwise the runs in flight are
/// being cancelled and the command ends when they have cleaned up and it has reported; an echo of the
/// first request changes nothing, also when it arrives after the last run ended and before the report.
pub fn interrupted() -> bool {
    let mut first = false;
    let asked = *ASKED_AT.get_or_init(|| {
        first = true;
        Instant::now()
    });
    STOP.store(true, Ordering::Relaxed);
    if first {
        return WAITING_FOR.load(Ordering::Relaxed) == 0;
    }
    asked.elapsed() >= SAME_REQUEST
}

pub fn stopping() -> bool {
    STOP.load(Ordering::Relaxed)
}

/// Where requests of this process come from: the machine, the code and whoever asked.
pub struct Origin {
    pub engine: Engine,
    repo: String,
    code: CodeState,
    requester: Requester,
    /// The run this process is itself part of, when FORJEN was started from inside one.
    parent: Option<String>,
}

impl Origin {
    pub fn locate(ctx: &Ctx) -> Result<Origin, String> {
        let queue = context::queue()?;
        queue.announce();
        let (home, scope) = (queue.dir, queue.scope);
        let config = Config::load(&home)?;
        let exe = std::env::current_exe().map_err(|e| format!("cannot find the forjen binary to supervise with: {e}"))?;
        let env = |name: &str| std::env::var(name).ok();
        Ok(Origin {
            requester: request::requester(&env, &config.correlation, std::io::stdin().is_terminal()),
            parent: env("FORJEN_RUN_ID").filter(|id| sys::is_id(id)),
            code: request::code_state(&ctx.root),
            repo: ctx.repo_id(),
            engine: Engine { home, scope, exe },
        })
    }

    /// A request with everything but the command.
    pub fn request(&self, label: &str, profile: &str) -> Request {
        Request {
            id: sys::new_id(),
            home: self.engine.home.clone(),
            label: label.to_string(),
            profile: profile.to_string(),
            parent: self.parent.clone(),
            attempt: 1,
            requester: self.requester.clone(),
            code: self.code.clone(),
            ..Request::default()
        }
    }

    /// Who is asking, in a few words, for the record of an operator's request.
    pub fn actor(&self) -> String {
        if self.requester.name.is_empty() { self.requester.kind.clone() } else { format!("{}:{}", self.requester.kind, self.requester.name) }
    }

    /// Runs a request and waits for it. An interrupt cancels it.
    pub fn run(&self, request: &Request) -> Finished {
        WAITING_FOR.fetch_add(1, Ordering::Relaxed);
        let finished = self.engine.run(request, &STOP);
        WAITING_FOR.fetch_sub(1, Ordering::Relaxed);
        finished
    }

    /// What a pass proves is the same only within one repository.
    fn proof_key(&self, key: &str) -> String {
        if key.is_empty() { String::new() } else { format!("{}:{key}", &sys::sha256_hex(self.repo.as_bytes())[..12]) }
    }
}

fn profile_of(resources: &str, class: ExecClass) -> &str {
    match (resources, class) {
        ("", ExecClass::Heavy) => "heavy",
        ("", ExecClass::Light) => "light",
        (named, _) => named,
    }
}

/// The executor of the verifier: each command is a run of the machine's engine.
pub struct Supervised(pub Origin);

impl Supervised {
    fn request(&self, spec: &ExecSpec) -> Request {
        let mut request = self.0.request(&spec.label, profile_of(&spec.resources, spec.class));
        request.check = spec.check.clone();
        request.argv = vec!["/bin/sh".into(), "-c".into(), spec.run.clone()];
        request.cwd = spec.cwd.clone();
        request.env = spec.env.iter().cloned().collect();
        request.key = self.0.proof_key(&spec.key);
        request.run_timeout = Some(spec.timeout.as_secs_f64());
        request.test = spec.test;
        request.echo = spec.passthrough;
        request
    }

    fn outcome(&self, spec: &ExecSpec, finished: Finished) -> ExecOutcome {
        let Some(run) = finished.run else {
            return not_run(format!("the run could not be recorded on this machine (exit {})", finished.exit_code));
        };
        // A run that waited for an identical one and did not repeat it is judged by that one's output.
        let printed_by = run.reused_from.as_deref().unwrap_or(&run.id);
        let output = if spec.passthrough { String::new() } else { self.0.engine.tail(printed_by, TAIL_BYTES) };
        ExecOutcome {
            status: status(&run, &output),
            output,
            duration: Duration::from_secs_f64(run.run_seconds.max(0.0)),
            waited: Duration::from_secs_f64(run.queue_seconds.max(0.0)),
            reason: run.reason,
            run: run.id,
        }
    }
}

fn not_run(reason: String) -> ExecOutcome {
    ExecOutcome {
        status: ExecStatus::NotRun(reason),
        output: String::new(),
        duration: Duration::ZERO,
        waited: Duration::ZERO,
        reason: String::new(),
        run: String::new(),
    }
}

/// What a run's end means to the verifier: a verdict of the command, a time limit, or no verdict at all.
fn status(run: &RunView, output: &str) -> ExecStatus {
    match (run.state, run.class) {
        (RunState::Passed | RunState::Reused, _) => ExecStatus::Exited(0),
        (_, Some(FailureClass::Timeout | FailureClass::Stalled)) => ExecStatus::TimedOut,
        (RunState::Failed, Some(FailureClass::Code | FailureClass::Test)) => ExecStatus::Exited(run.exit_code.unwrap_or(1)),
        // The shell could not find or start the program: the environment is missing something.
        (RunState::Failed, Some(FailureClass::Infrastructure)) => {
            ExecStatus::NotRun(format!("{}: {}", run.reason, output.lines().last().unwrap_or("").trim()).trim_end_matches([':', ' ']).to_string())
        }
        (state, _) if run.reason.is_empty() => ExecStatus::NotRun(format!("the run ended as {state}")),
        (state, _) => ExecStatus::NotRun(format!("{state}: {}", run.reason)),
    }
}

impl Executor for Supervised {
    fn run(&self, spec: &ExecSpec) -> ExecOutcome {
        if stopping() {
            return not_run("forjen was interrupted".into());
        }
        let request = self.request(spec);
        let finished = self.0.run(&request);
        self.outcome(spec, finished)
    }
}

impl Coordinator for Supervised {
    fn reused(&self, check: &CheckDecl, earlier: &CheckResult) {
        // Best effort: a ledger that cannot be written must not turn a proven check into a failure.
        let Ok(store) = Store::open(&self.0.engine.home) else {
            return;
        };
        let origin = sys::hostname();
        let mut row = RunRow::new("", &origin, &check.id, profile_of(&check.resources, check.class));
        row.view.check = check.id.clone();
        row.view.parent = self.0.parent.clone();
        row.view.code = self.0.code.clone();
        row.view.requester = self.0.requester.clone();
        row.view.evidence_key = self.0.proof_key(&earlier.key);
        let from = Some(earlier.run.as_str()).filter(|run| !run.is_empty());
        let _ = ledger::record_reused(store.conn(), &origin, &row, from);
    }
}

/// The executor of a verification that runs no command.
pub struct Never;

impl Executor for Never {
    fn run(&self, _spec: &ExecSpec) -> ExecOutcome {
        not_run("this verification runs no command".into())
    }
}

/// Writes a file whole or not at all, for a report another tool will read.
pub fn write_report(path: &Path, text: &str) -> Result<(), String> {
    crate::materialize::write_atomic(path, text.as_bytes())
}
