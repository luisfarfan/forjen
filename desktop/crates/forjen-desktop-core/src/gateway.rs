//! The port through which the desktop reaches FORJEN, and its one real adapter: the `forjen` binary.
//! Every read and every write goes through here, so a screen never touches FORJEN's files, its ledger
//! or its SQLite.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::de::DeserializeOwned;

use crate::doc;
use crate::exec::{self, CancelToken, Flow, Spec};
use crate::model::lab::{FleetReport, LabReport, PackLint, PerfReport, Proposal};
use crate::model::run::{Explanation, LogRecord, RunDetail, RunList};
use crate::model::snapshot::Snapshot;
use crate::model::{ApprovalState, CheckReport, VerifyReport};
use crate::request::{AdoptionMode, Machine, Request, RunFilter};
use crate::source::Problem;

/// What `forjen` answered: its exit code and what it printed.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Answer {
    fn message(&self) -> String {
        let text = String::from_utf8_lossy(&self.stderr);
        let text = text.trim();
        let line = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
        if line.is_empty() { "no message".into() } else { line.chars().take(400).collect() }
    }
}

/// Anything that can answer a request: the binary, or a recording in tests.
pub trait Gateway: Send + Sync {
    fn ask(&self, request: &Request, cancel: &CancelToken) -> Result<Answer, Problem>;

    /// A request that keeps answering (`runs logs --follow`): each line as it comes.
    fn follow(&self, request: &Request, cancel: &CancelToken, on_line: &mut dyn FnMut(&str) -> Flow) -> Result<Option<i32>, Problem>;
}

/// A shared gateway is a gateway: the desktop holds the binary (or a recording) behind one.
impl<G: Gateway + ?Sized> Gateway for std::sync::Arc<G> {
    fn ask(&self, request: &Request, cancel: &CancelToken) -> Result<Answer, Problem> {
        (**self).ask(request, cancel)
    }

    fn follow(&self, request: &Request, cancel: &CancelToken, on_line: &mut dyn FnMut(&str) -> Flow) -> Result<Option<i32>, Problem> {
        (**self).follow(request, cancel, on_line)
    }
}

/// The client the desktop holds: any gateway behind it.
pub type Shared = Client<std::sync::Arc<dyn Gateway>>;

/// Answers recorded from a real `forjen`, by command line: tests and demonstrations without a binary.
/// A request with no recording is refused (exit 2), as a FORJEN that does not know it would.
#[derive(Default)]
pub struct Recording {
    answers: std::collections::HashMap<String, Answer>,
    /// How many times each request was made, by its arguments.
    asked: std::sync::Mutex<std::collections::HashMap<String, usize>>,
}

impl Recording {
    /// Records `stdout` with exit `code` for the request whose arguments are `args`, joined by spaces.
    pub fn answer(mut self, args: &str, code: i32, stdout: &str) -> Self {
        self.answers.insert(args.to_owned(), Answer { code: Some(code), stdout: stdout.as_bytes().to_vec(), stderr: Vec::new() });
        self
    }

    /// How many times the request with these arguments was made.
    pub fn asked(&self, args: &str) -> usize {
        self.asked.lock().map_or(0, |asked| asked.get(args).copied().unwrap_or(0))
    }

    fn find(&self, request: &Request) -> Result<Answer, Problem> {
        let args = request.argv().map_err(Problem::Unreadable)?.join(" ");
        if let Ok(mut asked) = self.asked.lock() {
            *asked.entry(args.clone()).or_default() += 1;
        }
        Ok(self.answers.get(&args).cloned().unwrap_or_else(|| Answer {
            code: Some(2),
            stdout: Vec::new(),
            stderr: format!("not recorded: {args}").into_bytes(),
        }))
    }
}

impl Gateway for Recording {
    fn ask(&self, request: &Request, _: &CancelToken) -> Result<Answer, Problem> {
        self.find(request)
    }

    fn follow(&self, request: &Request, _: &CancelToken, on_line: &mut dyn FnMut(&str) -> Flow) -> Result<Option<i32>, Problem> {
        let answer = self.find(request)?;
        for line in String::from_utf8_lossy(&answer.stdout).lines() {
            if on_line(line) == Flow::Stop {
                break;
            }
        }
        Ok(answer.code)
    }
}

/// Where the `forjen` binary is. A desktop app does not inherit the shell's `PATH`, so the usual places
/// are looked at too.
pub fn locate_binary(configured: Option<&Path>) -> Option<PathBuf> {
    let from_env = std::env::var_os("FORJEN_DESKTOP_BIN").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path_dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let mut candidates: Vec<PathBuf> = from_env.into_iter().chain(configured.map(Path::to_path_buf)).collect();
    candidates.extend(home.iter().flat_map(|h| [h.join(".local/bin").join(binary_name()), h.join(".cargo/bin").join(binary_name())]));
    candidates.extend(path_dirs.into_iter().map(|d| d.join(binary_name())));
    candidates.extend(["/opt/homebrew/bin/forjen", "/usr/local/bin/forjen", "/usr/bin/forjen"].map(PathBuf::from));
    candidates.into_iter().find(|c| c.is_absolute() && c.is_file())
}

fn binary_name() -> &'static str {
    if cfg!(windows) { "forjen.exe" } else { "forjen" }
}

/// The `forjen` binary.
#[derive(Clone, Debug)]
pub struct Cli {
    pub binary: PathBuf,
    /// Extra environment for every call (`FORJEN_ISOLATED_ENGINE` in tests and demos).
    pub env: Vec<(String, String)>,
}

impl Cli {
    fn spec(&self, request: &Request) -> Result<Spec, Problem> {
        let args = request.argv().map_err(Problem::Unreadable)?;
        Ok(Spec { program: self.binary.clone(), args, env: self.env.clone(), timeout: request.timeout(), max_output: request.max_output() })
    }
}

fn exec_problem(error: exec::ExecError) -> Problem {
    Problem::Unreachable(error.to_string())
}

impl Gateway for Cli {
    fn ask(&self, request: &Request, cancel: &CancelToken) -> Result<Answer, Problem> {
        let out = exec::run(&self.spec(request)?, cancel).map_err(exec_problem)?;
        Ok(Answer { code: out.code, stdout: out.stdout, stderr: out.stderr })
    }

    fn follow(&self, request: &Request, cancel: &CancelToken, on_line: &mut dyn FnMut(&str) -> Flow) -> Result<Option<i32>, Problem> {
        exec::stream(&self.spec(request)?, cancel, on_line).map_err(exec_problem)
    }
}

/// What the installed FORJEN offers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Capabilities {
    pub version: String,
    pub schemas: Vec<String>,
}

impl Capabilities {
    pub fn has(&self, schema: &str) -> bool {
        self.schemas.iter().any(|s| s == schema)
    }

    /// Whether the phase 5 documents (the improvement lab, packs and fleets) are offered.
    pub fn lab(&self) -> bool {
        self.has("lab-report")
    }

    pub fn require(&self, schema: &str) -> Result<(), Problem> {
        if self.has(schema) {
            Ok(())
        } else {
            Err(Problem::Unsupported { needs: format!("FORJEN 0.4.0 or later (schema `{schema}`); installed: {}", self.version) })
        }
    }
}

/// The typed client the application layer uses: one method per contract, each checking the exit codes
/// that carry a document and the document's schema.
pub struct Client<G: Gateway> {
    pub gateway: G,
}

/// The exit codes after which stdout holds the document.
fn read_doc<T: DeserializeOwned>(answer: &Answer, codes: &[i32], name: &'static str) -> Result<T, Problem> {
    match answer.code {
        Some(code) if codes.contains(&code) => doc::read(&answer.stdout, name).map_err(|e| Problem::Unreadable(e.to_string())),
        code => Err(Problem::Refused { code, message: answer.message() }),
    }
}

impl<G: Gateway> Client<G> {
    pub fn new(gateway: G) -> Self {
        Client { gateway }
    }

    fn get<T: DeserializeOwned>(&self, request: Request, codes: &[i32], name: &'static str, cancel: &CancelToken) -> Result<T, Problem> {
        read_doc(&self.gateway.ask(&request, cancel)?, codes, name)
    }

    pub fn capabilities(&self, cancel: &CancelToken) -> Result<Capabilities, Problem> {
        let version = self.gateway.ask(&Request::Version, cancel)?;
        if version.code != Some(0) {
            return Err(Problem::Refused { code: version.code, message: version.message() });
        }
        let version = String::from_utf8_lossy(&version.stdout).trim().trim_start_matches("forjen ").to_owned();
        let schemas = self.gateway.ask(&Request::Schemas, cancel)?;
        if schemas.code != Some(0) {
            return Err(Problem::Refused { code: schemas.code, message: schemas.message() });
        }
        let schemas = String::from_utf8_lossy(&schemas.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
        Ok(Capabilities { version, schemas })
    }

    pub fn snapshot(&self, machine: &Machine, cancel: &CancelToken) -> Result<Snapshot, Problem> {
        self.get(Request::Snapshot(machine.clone()), &[0], "engine-snapshot", cancel)
    }

    pub fn runs(&self, machine: &Machine, filter: &RunFilter, cancel: &CancelToken) -> Result<RunList, Problem> {
        self.get(Request::Runs(machine.clone(), filter.clone()), &[0], "run-list", cancel)
    }

    pub fn run_detail(&self, machine: &Machine, run: &str, cancel: &CancelToken) -> Result<RunDetail, Problem> {
        self.get(Request::RunShow(machine.clone(), run.into()), &[0], "run-detail", cancel)
    }

    pub fn explain(&self, machine: &Machine, run: &str, cancel: &CancelToken) -> Result<Explanation, Problem> {
        self.get(Request::RunExplain(machine.clone(), run.into()), &[0], "run-explanation", cancel)
    }

    /// The end of a run's log, as records. A run without a kept log is an empty list, not an error.
    pub fn log_tail(&self, machine: &Machine, run: &str, tail: u64, cancel: &CancelToken) -> Result<Vec<LogRecord>, Problem> {
        let request = Request::RunLogs { machine: machine.clone(), run: run.into(), tail, follow: false };
        let answer = self.gateway.ask(&request, cancel)?;
        if answer.code != Some(0) {
            return Err(Problem::Refused { code: answer.code, message: answer.message() });
        }
        Ok(parse_log_lines(&String::from_utf8_lossy(&answer.stdout)))
    }

    /// Follows a running run's log until it ends or `cancel` is set.
    pub fn follow_log(
        &self,
        machine: &Machine,
        run: &str,
        cancel: &CancelToken,
        on_record: &mut dyn FnMut(LogRecord) -> Flow,
    ) -> Result<Option<i32>, Problem> {
        let request = Request::RunLogs { machine: machine.clone(), run: run.into(), tail: 0, follow: true };
        self.gateway.follow(&request, cancel, &mut |line| if line.trim().is_empty() { Flow::Continue } else { on_record(log_record(line)) })
    }

    pub fn check(&self, repo: &Path, fresh: bool, cancel: &CancelToken) -> Result<CheckReport, Problem> {
        self.get(Request::Check { repo: repo.into(), fresh }, &[0], "check-report", cancel)
    }

    /// Pass, fail and unable all carry the report.
    pub fn verify_static(&self, repo: &Path, cancel: &CancelToken) -> Result<VerifyReport, Problem> {
        self.get(Request::VerifyStatic { repo: repo.into() }, &[0, 1, 126], "verify-report", cancel)
    }

    pub fn approval(&self, repo: &Path, cancel: &CancelToken) -> Result<ApprovalState, Problem> {
        self.get(Request::TrustState { repo: repo.into() }, &[0, 1], "approval", cancel)
    }

    /// What `forjen init` would write here in `mode`: its plan, as it prints it for a person.
    pub fn init_plan(&self, repo: &Path, mode: AdoptionMode, cancel: &CancelToken) -> Result<String, Problem> {
        let answer = self.gateway.ask(&Request::InitPlan { repo: repo.into(), mode }, cancel)?;
        match answer.code {
            Some(0) => Ok(format!("{}{}", String::from_utf8_lossy(&answer.stdout), String::from_utf8_lossy(&answer.stderr))),
            code => Err(Problem::Refused { code, message: answer.message() }),
        }
    }

    /// `forjen doctor`: the text for a person and whether something needs attention (exit 1).
    pub fn doctor(&self, repo: &Path, cancel: &CancelToken) -> Result<(bool, String), Problem> {
        let answer = self.gateway.ask(&Request::Doctor { repo: repo.into() }, cancel)?;
        let text = format!("{}{}", String::from_utf8_lossy(&answer.stdout), String::from_utf8_lossy(&answer.stderr));
        match answer.code {
            Some(0) => Ok((true, text)),
            Some(1) => Ok((false, text)),
            code => Err(Problem::Refused { code, message: answer.message() }),
        }
    }

    pub fn lab_report(&self, caps: &Capabilities, since_days: u32, cancel: &CancelToken) -> Result<LabReport, Problem> {
        caps.require("lab-report")?;
        self.get(Request::LabAnalyze { since_days }, &[0], "lab-report", cancel)
    }

    pub fn perf_report(&self, caps: &Capabilities, since_days: u32, cancel: &CancelToken) -> Result<PerfReport, Problem> {
        caps.require("perf-report")?;
        self.get(Request::LabPerf { since_days }, &[0], "perf-report", cancel)
    }

    pub fn proposals(&self, caps: &Capabilities, cancel: &CancelToken) -> Result<Vec<Proposal>, Problem> {
        caps.require("lab-proposal")?;
        let list: crate::model::lab::ProposalList = self.get(Request::LabProposals, &[0], "lab-proposal-list", cancel)?;
        Ok(list.into_vec())
    }

    pub fn pack_lint(&self, caps: &Capabilities, pack: &str, repo: &Path, cancel: &CancelToken) -> Result<PackLint, Problem> {
        caps.require("pack-lint")?;
        self.get(Request::PackLint { pack: pack.into(), repo: repo.into() }, &[0, 1], "pack-lint", cancel)
    }

    pub fn fleet(&self, caps: &Capabilities, manifest: &Path, cancel: &CancelToken) -> Result<FleetReport, Problem> {
        caps.require("fleet-report")?;
        self.get(Request::FleetStatus { manifest: manifest.into() }, &[0, 1], "fleet-report", cancel)
    }

    /// Sends an operation. A refusal is an answer, not an error: it comes back as `rejected`.
    pub fn operate(&self, request: &Request, cancel: &CancelToken) -> Result<OperationAnswer, Problem> {
        if !matches!(request, Request::Operate { .. }) {
            return Err(Problem::Unreadable("not an operation".into()));
        }
        self.get(request.clone(), &[0, 1], "engine-operation", cancel)
    }

    /// Carries out a confirmed plan: an operation on a queue, or a change FORJEN makes in a repository.
    pub fn execute(&self, plan: &crate::ops::Plan, cancel: &CancelToken) -> Result<OperationAnswer, Problem> {
        let request = plan.request();
        if matches!(request, Request::Operate { .. }) {
            return self.operate(&request, cancel);
        }
        if !request.writes() {
            return Err(Problem::Unreadable("not a change".into()));
        }
        let answer = self.gateway.ask(&request, cancel)?;
        let text = format!("{}{}", String::from_utf8_lossy(&answer.stdout), String::from_utf8_lossy(&answer.stderr));
        let state = if answer.code == Some(0) { "applied" } else { "rejected" };
        Ok(OperationAnswer {
            id: plan.id.as_str().into(),
            action: request.verb().into(),
            state: state.into(),
            code: answer.code.map(|c| c.to_string()).unwrap_or_default(),
            message: text.trim().chars().take(4000).collect(),
        })
    }

    /// The full verdict of a repository (runs its approved commands). Pass, fail and unable carry it.
    pub fn verify(&self, repo: &Path, cancel: &CancelToken) -> Result<VerifyReport, Problem> {
        self.get(Request::Verify { repo: repo.into() }, &[0, 1, 126], "verify-report", cancel)
    }

    pub fn mutate(&self, repo: &Path, cancel: &CancelToken) -> Result<forjen_contract::mutation::MutationReport, Problem> {
        self.get(Request::Mutate { repo: repo.into() }, &[0, 1, 126], "mutation-report", cancel)
    }
}

fn parse_log_line(line: &str) -> Option<LogRecord> {
    serde_json::from_str(line.trim()).ok()
}

/// One line of a log: the record it holds, or the line itself, shown as it is.
fn log_record(line: &str) -> LogRecord {
    parse_log_line(line).unwrap_or_else(|| LogRecord { ms: 0, stream: "raw".into(), text: line.to_owned() })
}

/// Records, one JSON object per line; a line that is not one is shown as it is, never dropped.
pub fn parse_log_lines(text: &str) -> Vec<LogRecord> {
    text.lines().filter(|l| !l.trim().is_empty()).map(log_record).collect()
}

/// `engine-operation`: what the queue did with an operation.
#[derive(serde::Deserialize, Clone, Debug, PartialEq)]
pub struct OperationAnswer {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub action: String,
    pub state: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub message: String,
}

impl OperationAnswer {
    pub fn done(&self) -> bool {
        self.state != "rejected"
    }
}

/// When something was read, for the screens.
pub fn now() -> SystemTime {
    SystemTime::now()
}
