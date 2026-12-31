//! The port through which the desktop reaches FORJEN, and its one real adapter: the `forjen` binary.
//! Every read and every write goes through here, so a screen never touches FORJEN's files, its ledger
//! or its SQLite.

use crate::i18n::tr;
use crate::trf;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::de::DeserializeOwned;

use crate::doc;
use crate::exec::{self, CancelToken, Flow, Spec};
use crate::model::lab::{ExperimentResult, FleetReport, LabReport, Opportunities, PackCatalog, PackHistory, PackLint, PerfReport, Proposal};
use crate::model::org::{BottleneckReport, ExperimentList};
use crate::model::run::{Explanation, LogRecord, RunDetail, RunList};
use crate::model::snapshot::Snapshot;
use crate::model::snapshot::{DoctorCheck, DoctorReport, Reservations};
use crate::model::{
    ApprovalState, CheckReport, CheckoutReport, FlowReport, HarnessDiscovery, HarnessReport, InventoryReport, InventoryTasks, PipelineMap,
    VelocityReport, VerifyReport,
};
use crate::request::{AdoptionMode, Machine, Org, Request, RunFilter};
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
        if line.is_empty() { tr("no message").into() } else { line.chars().take(400).collect() }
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

    /// Records a refusal: exit `code`, nothing on stdout, `stderr` as FORJEN wrote it.
    pub fn refuse(mut self, args: &str, code: i32, stderr: &str) -> Self {
        self.answers.insert(args.to_owned(), Answer { code: Some(code), stdout: Vec::new(), stderr: stderr.as_bytes().to_vec() });
        self
    }

    /// How many times the request with these arguments was made.
    pub fn asked(&self, args: &str) -> usize {
        self.asked.lock().map_or(0, |asked| asked.get(args).copied().unwrap_or(0))
    }

    fn find(&self, request: &Request) -> Result<Answer, Problem> {
        let args = recorded_as(request).map_err(Problem::Unreadable)?;
        if let Ok(mut asked) = self.asked.lock() {
            *asked.entry(args.clone()).or_default() += 1;
        }
        Ok(self.answers.get(&args).cloned().unwrap_or_else(|| Answer {
            code: Some(2),
            stdout: Vec::new(),
            stderr: trf!("not recorded: {args}", args = args).into_bytes(),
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

/// How a request is recorded: its environment (`FORJEN_ORG=acme `) then its arguments, joined by spaces.
/// The same arguments for two organizations are two recordings.
pub fn recorded_as(request: &Request) -> Result<String, String> {
    let env: Vec<String> = request.env().into_iter().map(|(k, v)| format!("{k}={v}")).collect();
    Ok(env.into_iter().chain(request.argv()?).collect::<Vec<_>>().join(" "))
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
        // The request's own environment (the organization it is made for) after the gateway's: it wins.
        let env = self.env.iter().cloned().chain(request.env()).collect();
        Ok(Spec { program: self.binary.clone(), args, env, timeout: request.timeout(), max_output: request.max_output() })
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
    /// The options beyond the documents (`schema-index.features`, FORJEN 0.4.1): cursors, log offsets.
    pub features: Vec<String>,
}

/// The newest FORJEN this desktop was built against, and what it calls it.
pub const BUILT_FOR: &str = "0.7.1";

impl Capabilities {
    pub fn has(&self, schema: &str) -> bool {
        self.schemas.iter().any(|s| s == schema)
    }

    pub fn feature(&self, name: &str) -> bool {
        self.features.iter().any(|f| f == name)
    }

    /// `runs list --cursor` and `next`.
    pub fn cursors(&self) -> bool {
        self.feature("runs-list-cursor")
    }

    /// `runs logs --after SEQ` and `seq`.
    pub fn log_offsets(&self) -> bool {
        self.feature("runs-logs-after")
    }

    /// Whether the phase 5 documents (the improvement lab, packs and fleets) are offered.
    pub fn lab(&self) -> bool {
        self.has("lab-report")
    }

    pub fn require(&self, schema: &str) -> Result<(), Problem> {
        if self.has(schema) {
            Ok(())
        } else {
            let since = match schema {
                "pack-catalog" | "pack-history" | "doctor-report" => "0.4.1",
                "harness-report" | "harness-discovery" => "0.5.0",
                "flow-report" | "velocity-report" | "pipeline-map" => "0.6.0",
                "bottleneck-report" | "perf-experiment-list" | "inventory-report" => "0.8.0",
                "checkout-report" | "inventory-tasks" => "0.9.0",
                "live-flow" => "0.13.0",
                _ => "0.4.0",
            };
            // A newer engine that lacks the document is not told to update to an older one.
            let needs = if version_of(&self.version) < version_of(since) {
                trf!("FORJEN {since} or later; this one is {version}", since = since, version = self.version)
            } else {
                trf!("the document `{schema}`, which this FORJEN ({version}) does not offer", schema = schema, version = self.version)
            };
            Err(Problem::Unsupported { needs })
        }
    }
}

/// The numbers of a version, to compare two of them.
fn version_of(version: &str) -> Vec<u32> {
    version.split(['.', '-']).map_while(|part| part.parse().ok()).collect()
}

/// The typed client the application layer uses: one method per contract, each checking the exit codes
/// that carry a document and the document's schema.
pub struct Client<G: Gateway> {
    pub gateway: G,
}

/// The features document (`feature-list`, FORJEN 0.4.1).
#[derive(serde::Deserialize)]
struct FeatureList {
    #[serde(default)]
    features: Vec<String>,
}

fn schemas_listed(schemas: &[String], name: &str) -> bool {
    schemas.iter().any(|s| s == name)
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

    /// The improvement lab, the packs and the fleet: the documents of FORJEN 0.4.
    pub fn lab(&self) -> Lab<'_, G> {
        Lab { client: self, org: None }
    }

    /// The lab, its organization-wide reads made as `org` when one is chosen.
    pub fn lab_as<'a>(&'a self, org: Option<&'a Org>) -> Lab<'a, G> {
        Lab { client: self, org }
    }

    /// What one organization's harness and lab say: every request made with `FORJEN_ORG` set to it.
    pub fn org<'a>(&'a self, org: &'a Org) -> Organization<'a, G> {
        Organization { client: self, org }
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
        let schemas: Vec<String> =
            String::from_utf8_lossy(&schemas.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
        // What it offers beyond its documents; a FORJEN without `schema --features` (before 0.4.1) offers none.
        let features = match schemas_listed(&schemas, "feature-list") {
            true => self.get::<FeatureList>(Request::Features, &[0], "feature-list", cancel).map(|f| f.features).unwrap_or_default(),
            false => Vec::new(),
        };
        Ok(Capabilities { version, schemas, features })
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
        let request = Request::RunLogs { machine: machine.clone(), run: run.into(), tail, follow: false, after: None };
        let answer = self.gateway.ask(&request, cancel)?;
        if answer.code != Some(0) {
            return Err(Problem::Refused { code: answer.code, message: answer.message() });
        }
        Ok(parse_log_lines(&String::from_utf8_lossy(&answer.stdout)))
    }

    /// Follows a running run's log until it ends or `cancel` is set: after record `after` when FORJEN
    /// offers positions, else from the beginning (nothing written between a tail and a follow is lost).
    pub fn follow_log(
        &self,
        machine: &Machine,
        run: &str,
        after: Option<u64>,
        cancel: &CancelToken,
        on_record: &mut dyn FnMut(LogRecord) -> Flow,
    ) -> Result<Option<i32>, Problem> {
        let request = Request::RunLogs { machine: machine.clone(), run: run.into(), tail: 0, follow: true, after };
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

    /// Whether HEAD's exact tree has a full passing verification on record: 0 with the record, 1 with
    /// `null` (none on record), 126 when FORJEN could not judge the repository.
    pub fn certified(&self, caps: &Capabilities, repo: &Path, cancel: &CancelToken) -> Result<crate::certify::Certified, Problem> {
        use crate::certify::Certified;
        caps.require("certification")?;
        let answer = self.gateway.ask(&Request::Certified { repo: repo.into() }, cancel)?;
        match answer.code {
            Some(0) => {
                doc::read(&answer.stdout, "certification").map(|c| Certified::Proven(Box::new(c))).map_err(|e| Problem::Unreadable(e.to_string()))
            }
            Some(1) if String::from_utf8_lossy(&answer.stdout).trim() == "null" => Ok(Certified::NotOnRecord),
            Some(126) => Ok(Certified::NotJudged(answer.message())),
            code => Err(Problem::Refused { code, message: answer.message() }),
        }
    }

    /// Which organization `root` is the harness of, as `forjen harness status` there says (its
    /// `harness.toml` names it, so nothing is asked as an organization): `None` when FORJEN finds no
    /// harness there and prints no report. Writes nothing.
    pub fn harness_org(&self, caps: &Capabilities, root: &Path, cancel: &CancelToken) -> Result<Option<String>, Problem> {
        caps.require("harness-report")?;
        let answer = self.gateway.ask(&Request::HarnessStatus { root: root.into() }, cancel)?;
        if answer.stdout.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        let report: HarnessReport = read_doc(&answer, &[0, 1, 126], "harness-report")?;
        Ok(Some(report.org))
    }

    /// What `forjen init` would write here in `mode`: its plan, as it prints it for a person.
    pub fn init_plan(&self, repo: &Path, mode: AdoptionMode, cancel: &CancelToken) -> Result<String, Problem> {
        let answer = self.gateway.ask(&Request::InitPlan { repo: repo.into(), mode }, cancel)?;
        match answer.code {
            Some(0) => Ok(format!("{}{}", String::from_utf8_lossy(&answer.stdout), String::from_utf8_lossy(&answer.stderr))),
            code => Err(Problem::Refused { code, message: answer.message() }),
        }
    }

    /// `forjen doctor`: each check with its state (`doctor --json`, FORJEN 0.4.1), else its text read as
    /// lines `ok …` / `!! …`, the form it prints for a person.
    pub fn doctor(&self, caps: &Capabilities, repo: &Path, cancel: &CancelToken) -> Result<DoctorReport, Problem> {
        if caps.has("doctor-report") {
            return self.get(Request::DoctorReport { repo: repo.into() }, &[0, 1], "doctor-report", cancel);
        }
        let answer = self.gateway.ask(&Request::Doctor { repo: repo.into() }, cancel)?;
        if !matches!(answer.code, Some(0 | 1)) {
            return Err(Problem::Refused { code: answer.code, message: answer.message() });
        }
        Ok(doctor_from_text(&String::from_utf8_lossy(&answer.stdout)))
    }

    pub fn reservations(&self, caps: &Capabilities, cancel: &CancelToken) -> Result<Reservations, Problem> {
        caps.require("engine-reservations")?;
        self.get(Request::Reservations, &[0], "engine-reservations", cancel)
    }

    /// Resources registered and not released. The document is an array (as in 0.3.0).
    pub fn resources(&self, cancel: &CancelToken) -> Result<Vec<crate::model::run::Resource>, Problem> {
        let answer = self.gateway.ask(&Request::Resources, cancel)?;
        if answer.code != Some(0) {
            return Err(Problem::Refused { code: answer.code, message: answer.message() });
        }
        serde_json::from_slice(&answer.stdout).map_err(|e| Problem::Unreadable(format!("resource-list: {e}")))
    }

    /// Sends an operation. A refusal is an answer, not an error: it comes back as `rejected`.
    pub fn operate(&self, request: &Request, cancel: &CancelToken) -> Result<OperationAnswer, Problem> {
        if !matches!(request, Request::Operate { .. }) {
            return Err(Problem::Unreadable(tr("not an operation").into()));
        }
        self.get(request.clone(), &[0, 1], "engine-operation", cancel)
    }

    /// Carries out a confirmed plan: an operation on a queue, a quality gate, mutation testing, or a
    /// change FORJEN makes in a repository, a pack or the lab. Reads are never plans.
    pub fn execute(&self, plan: &crate::ops::Plan, cancel: &CancelToken) -> Result<Executed, Problem> {
        let request = plan.request();
        if !request.writes() {
            return Err(Problem::Unreadable(tr("not a change").into()));
        }
        let answer_of = |state: &str, code: Option<i32>, message: String| OperationAnswer {
            id: plan.id.as_str().into(),
            action: request.verb().into(),
            state: state.into(),
            code: code.map(|c| c.to_string()).unwrap_or_default(),
            message,
        };
        match &request {
            Request::Operate { .. } => Ok(Executed::plain(self.operate(&request, cancel)?)),
            Request::Verify { repo } => {
                let report = self.verify(repo, cancel)?;
                let state = verdict_state(&format!("{:?}", report.verdict));
                Ok(Executed {
                    answer: answer_of(state, None, format!("verdict: {:?}", report.verdict).to_lowercase()),
                    verdict: Some(report),
                    mutation: None,
                })
            }
            Request::Mutate { repo } => {
                let report = self.mutate(repo, cancel)?;
                let state = verdict_state(&format!("{:?}", report.verdict));
                Ok(Executed {
                    answer: answer_of(state, None, format!("verdict: {:?}", report.verdict).to_lowercase()),
                    verdict: None,
                    mutation: Some(report),
                })
            }
            _ => {
                let answer = self.gateway.ask(&request, cancel)?;
                let text = format!("{}{}", String::from_utf8_lossy(&answer.stdout), String::from_utf8_lossy(&answer.stderr));
                let state = if answer.code == Some(0) { "applied" } else { "rejected" };
                Ok(Executed::plain(answer_of(state, answer.code, text.trim().chars().take(4000).collect())))
            }
        }
    }

    /// The full verdict of a repository (runs its approved commands). Pass, fail and unable carry it.
    pub fn verify(&self, repo: &Path, cancel: &CancelToken) -> Result<VerifyReport, Problem> {
        self.get(Request::Verify { repo: repo.into() }, &[0, 1, 126], "verify-report", cancel)
    }

    pub fn mutate(&self, repo: &Path, cancel: &CancelToken) -> Result<forjen_contract::mutation::MutationReport, Problem> {
        self.get(Request::Mutate { repo: repo.into() }, &[0, 1, 126], "mutation-report", cancel)
    }
}

/// The improvement lab, the packs of the machine and the fleet, read through a [`Client`].
pub struct Lab<'a, G: Gateway> {
    client: &'a Client<G>,
    /// The organization the lab's organization-wide reads are made as (`lab analyze`, `lab opportunities`,
    /// `lab flow` answer for the organization `FORJEN_ORG` names, all of them without it).
    org: Option<&'a Org>,
}

impl<G: Gateway> Lab<'_, G> {
    /// `request` as the organization chosen, when one is.
    fn scoped(&self, request: Request) -> Request {
        match self.org {
            Some(org) => Request::InOrg { org: org.clone(), request: Box::new(request) },
            None => request,
        }
    }

    /// Follows what is being developed under `roots`: each document as FORJEN prints it, until it ends or
    /// `cancel` is set. A line that cannot be read is handed over as the problem it is.
    pub fn live(
        &self,
        caps: &Capabilities,
        roots: Vec<PathBuf>,
        cancel: &CancelToken,
        on_flow: &mut dyn FnMut(Result<forjen_contract::live::LiveFlow, Problem>) -> Flow,
    ) -> Result<Option<i32>, Problem> {
        caps.require("live-flow")?;
        let request = self.scoped(Request::LabLive { roots });
        self.client
            .gateway
            .follow(&request, cancel, &mut |line| on_flow(crate::live::read(line.as_bytes()).map_err(|e| Problem::Unreadable(e.to_string()))))
    }

    pub fn pack_catalog(&self, caps: &Capabilities, cancel: &CancelToken) -> Result<PackCatalog, Problem> {
        caps.require("pack-catalog")?;
        // Pack names are the organization's (its namespace): read as it, so they are the names its
        // opportunities, history and lint answer to.
        self.client.get(self.scoped(Request::PackCatalog), &[0], "pack-catalog", cancel)
    }

    pub fn pack_history(&self, caps: &Capabilities, pack: &str, cancel: &CancelToken) -> Result<PackHistory, Problem> {
        caps.require("pack-history")?;
        self.client.get(self.scoped(Request::PackHistory(pack.into())), &[0], "pack-history", cancel)
    }

    pub fn opportunities(&self, caps: &Capabilities, since_days: u32, pack: &str, cancel: &CancelToken) -> Result<Opportunities, Problem> {
        caps.require("lab-opportunities")?;
        let raw: serde_json::Value =
            self.client.get(self.scoped(Request::LabOpportunities { since_days, pack: pack.to_owned() }), &[0], "lab-opportunities", cancel)?;
        let mut found: Opportunities = serde_json::from_value(raw.clone()).map_err(|e| Problem::Unreadable(format!("lab-opportunities: {e}")))?;
        let printed = raw.get("opportunities").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
        for (o, p) in found.opportunities.iter_mut().zip(printed) {
            o.printed = p.to_string();
        }
        found.seen = self.sessions_seen(since_days, &found.opportunities, cancel);
        Ok(found)
    }

    /// Where and when the sessions these opportunities name were. It adds to the list and never stands in its
    /// way: without an answer the sessions are shown by their ids.
    fn sessions_seen(
        &self,
        since_days: u32,
        list: &[crate::model::lab::Opportunity],
        cancel: &CancelToken,
    ) -> BTreeMap<String, crate::discovery::Seen> {
        let wanted: BTreeSet<&str> = list.iter().flat_map(|o| o.evidence.iter().map(String::as_str)).collect();
        if wanted.is_empty() {
            return BTreeMap::new();
        }
        match self.client.gateway.ask(&self.scoped(Request::LabSessions { since_days }), cancel) {
            Ok(answer) if answer.code == Some(0) => crate::discovery::seen(&answer.stdout, &wanted),
            _ => BTreeMap::new(),
        }
    }

    /// An experiment compared now. Too few runs exits 126 with the result saying so: a verdict, not an error.
    pub fn experiment(&self, caps: &Capabilities, file: &Path, since_days: u32, cancel: &CancelToken) -> Result<ExperimentResult, Problem> {
        caps.require("perf-experiment-result")?;
        self.client.get(Request::LabExperiment { file: file.into(), since_days }, &[0, 1, 126], "perf-experiment-result", cancel)
    }

    /// What `fleet apply` would do, without doing it.
    pub fn fleet_dry_run(&self, manifest: &Path, cancel: &CancelToken) -> Result<String, Problem> {
        let answer = self.client.gateway.ask(&Request::FleetApply { manifest: manifest.into(), dry_run: true }, cancel)?;
        match answer.code {
            Some(0 | 1) => Ok(format!("{}{}", String::from_utf8_lossy(&answer.stdout), String::from_utf8_lossy(&answer.stderr))),
            code => Err(Problem::Refused { code, message: answer.message() }),
        }
    }

    pub fn lab_report(&self, caps: &Capabilities, since_days: u32, cancel: &CancelToken) -> Result<LabReport, Problem> {
        caps.require("lab-report")?;
        self.client.get(self.scoped(Request::LabAnalyze { since_days }), &[0], "lab-report", cancel)
    }

    pub fn perf_report(&self, caps: &Capabilities, since_days: u32, cancel: &CancelToken) -> Result<PerfReport, Problem> {
        caps.require("perf-report")?;
        self.client.get(Request::LabPerf { since_days }, &[0], "perf-report", cancel)
    }

    pub fn proposals(&self, caps: &Capabilities, cancel: &CancelToken) -> Result<Vec<Proposal>, Problem> {
        caps.require("lab-proposal")?;
        let list: crate::model::lab::ProposalList = self.client.get(self.scoped(Request::LabProposals), &[0], "lab-proposal-list", cancel)?;
        Ok(list.into_vec())
    }

    pub fn pack_lint(&self, caps: &Capabilities, pack: &str, repo: &Path, cancel: &CancelToken) -> Result<PackLint, Problem> {
        caps.require("pack-lint")?;
        self.client.get(self.scoped(Request::PackLint { pack: pack.into(), repo: repo.into() }), &[0, 1], "pack-lint", cancel)
    }

    pub fn fleet(&self, caps: &Capabilities, manifest: &Path, cancel: &CancelToken) -> Result<FleetReport, Problem> {
        caps.require("fleet-report")?;
        // 126: a repository could not be read, said in the report beside the others.
        self.client.get(Request::FleetStatus { manifest: manifest.into() }, &[0, 1, 126], "fleet-report", cancel)
    }

    /// How verification is spent on this machine, from a plan to an integrated change (0.6.0).
    pub fn flow(&self, caps: &Capabilities, since_days: u32, cancel: &CancelToken) -> Result<FlowReport, Problem> {
        caps.require("flow-report")?;
        self.client.get(self.scoped(Request::LabFlow { since_days }), &[0], "flow-report", cancel)
    }

    /// Delivery measured from a repository's history: a measure without evidence is absent, with why.
    pub fn velocity(&self, caps: &Capabilities, repo: &Path, since_days: u32, cancel: &CancelToken) -> Result<VelocityReport, Problem> {
        caps.require("velocity-report")?;
        self.client.get(Request::LabVelocity { repo: repo.into(), since_days }, &[0], "velocity-report", cancel)
    }

    /// What a repository's CI/CD declares, read without running anything.
    pub fn pipelines(&self, caps: &Capabilities, repo: &Path, cancel: &CancelToken) -> Result<PipelineMap, Problem> {
        caps.require("pipeline-map")?;
        self.client.get(Request::PipelineDiscover { repo: repo.into() }, &[0], "pipeline-map", cancel)
    }
}

/// One organization's documents, read through a [`Client`]. Every request carries the organization in its
/// own environment; none is made without one.
pub struct Organization<'a, G: Gateway> {
    client: &'a Client<G>,
    org: &'a Org,
}

impl<G: Gateway> Organization<'_, G> {
    /// Asks `request` for this organization. A document is read after one of `codes`; a FORJEN that does
    /// not know the command (`unrecognized subcommand`) is said to not offer `what`, not to have failed.
    fn get<T: DeserializeOwned>(&self, request: Request, codes: &[i32], name: &'static str, what: &str, cancel: &CancelToken) -> Result<T, Problem> {
        let request = Request::InOrg { org: self.org.clone(), request: Box::new(request) };
        let answer = self.client.gateway.ask(&request, cancel)?;
        if let Some(problem) = not_offered(&answer, what) {
            return Err(problem);
        }
        if answer.stdout.iter().all(u8::is_ascii_whitespace) {
            return Err(Problem::Refused { code: answer.code, message: answer.message() });
        }
        read_doc(&answer, codes, name)
    }

    /// The tools the harness requires and where each stands: 0 all met, 1 one missing or behind, both
    /// with the report. Offline; installs nothing.
    pub fn tools(&self, caps: &Capabilities, root: &Path, cancel: &CancelToken) -> Result<forjen_contract::lifecycle::ToolsReport, Problem> {
        caps.require("tools-report")?;
        self.get(Request::ToolsCheck { root: root.into() }, &[0, 1], "tools-report", "tools check", cancel)
    }

    /// Where each repository of the fleet the harness declares stands, read as this organization (its
    /// repositories' profiles name it): 0 all current, 1 one drifts, 126 one could not be read.
    pub fn fleet(&self, caps: &Capabilities, manifest: &Path, cancel: &CancelToken) -> Result<FleetReport, Problem> {
        caps.require("fleet-report")?;
        self.get(Request::FleetStatus { manifest: manifest.into() }, &[0, 1, 126], "fleet-report", "fleet status", cancel)
    }

    /// Where the harness's repositories stand and the conflicts waiting for a decision. Writes nothing.
    pub fn harness_status(&self, caps: &Capabilities, root: &Path, cancel: &CancelToken) -> Result<HarnessReport, Problem> {
        caps.require("harness-report")?;
        self.get(Request::HarnessStatus { root: root.into() }, &[0, 1, 126], "harness-report", "harness status", cancel)
    }

    /// What `harness update` would change in each repository. Writes nothing, but takes minutes.
    pub fn harness_plan(&self, caps: &Capabilities, root: &Path, cancel: &CancelToken) -> Result<HarnessReport, Problem> {
        caps.require("harness-report")?;
        self.get(Request::HarnessPlan { root: root.into() }, &[0, 1, 126], "harness-report", "harness plan", cancel)
    }

    /// The repositories under `root`: identity, technologies, agent files and their class. Runs nothing.
    pub fn discover(&self, caps: &Capabilities, root: &Path, cancel: &CancelToken) -> Result<HarnessDiscovery, Problem> {
        caps.require("harness-discovery")?;
        self.get(Request::HarnessDiscover { root: root.into() }, &[0, 1, 126], "harness-discovery", "harness discover", cancel)
    }

    /// What each repository under `root` is made of (tasks, suites, tools) and which of its tasks and suites
    /// a passed run of this machine verified. Runs nothing; a repository that could not be judged exits 126
    /// with the report saying which.
    pub fn inventory(&self, caps: &Capabilities, root: &Path, cancel: &CancelToken) -> Result<InventoryReport, Problem> {
        caps.require("inventory-report")?;
        self.get(Request::HarnessInventory { root: root.into() }, &[0, 126], "inventory-report", "harness inventory", cancel)
    }

    /// How each task under `root` is shaped and each suite identified (FORJEN 0.9.0). Runs nothing.
    pub fn inventory_tasks(&self, caps: &Capabilities, root: &Path, cancel: &CancelToken) -> Result<InventoryTasks, Problem> {
        caps.require("inventory-tasks")?;
        let request = Request::HarnessInventoryTasks { root: root.into() };
        self.get(request, &[0, 126], "inventory-tasks", "harness inventory --tasks", cancel)
    }

    /// Every checkout of each repository under `root` (FORJEN 0.9.0). Reads; never changes a worktree.
    pub fn checkouts(&self, caps: &Capabilities, root: &Path, cancel: &CancelToken) -> Result<CheckoutReport, Problem> {
        caps.require("checkout-report")?;
        self.get(Request::HarnessCheckouts { root: root.into() }, &[0, 126], "checkout-report", "harness checkouts", cancel)
    }

    /// Where verification time went in this organization's lab, as FORJEN ranked it.
    pub fn bottlenecks(
        &self,
        caps: &Capabilities,
        since_days: u32,
        experiments: Option<&Path>,
        cancel: &CancelToken,
    ) -> Result<BottleneckReport, Problem> {
        caps.require("bottleneck-report")?;
        let request = Request::LabBottlenecks { since_days, experiments: experiments.map(Path::to_path_buf) };
        self.get(request, &[0], "bottleneck-report", "lab bottlenecks", cancel)
    }

    /// Every experiment of `dir`; a file that is not one exits 126 with the list saying why.
    pub fn experiments(&self, caps: &Capabilities, dir: &Path, cancel: &CancelToken) -> Result<ExperimentList, Problem> {
        caps.require("perf-experiment-list")?;
        self.get(Request::LabExperiments { dir: dir.into() }, &[0, 126], "perf-experiment-list", "lab experiments", cancel)
    }
}

/// A refusal that means this FORJEN does not have the command (clap's usage error, exit 2) is said as such.
fn not_offered(answer: &Answer, what: &str) -> Option<Problem> {
    let text = String::from_utf8_lossy(&answer.stderr);
    let usage = text.lines().find(|l| l.contains("unrecognized subcommand") || l.contains("unexpected argument"))?;
    (answer.code == Some(2))
        .then(|| Problem::Unsupported { needs: trf!("a FORJEN that offers `forjen {what}` ({usage})", what = what, usage = usage.trim()) })
}

fn parse_log_line(line: &str) -> Option<LogRecord> {
    serde_json::from_str(line.trim()).ok()
}

/// One line of a log: the record it holds, or the line itself, shown as it is.
fn log_record(line: &str) -> LogRecord {
    parse_log_line(line).unwrap_or_else(|| LogRecord { seq: None, ms: 0, stream: "raw".into(), text: line.to_owned() })
}

/// Records, one JSON object per line; a line that is not one is shown as it is, never dropped.
pub fn parse_log_lines(text: &str) -> Vec<LogRecord> {
    text.lines().filter(|l| !l.trim().is_empty()).map(log_record).collect()
}

/// What a confirmed plan came to: the answer for the record, and the report a gate or mutation run wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Executed {
    pub answer: OperationAnswer,
    pub verdict: Option<crate::model::VerifyReport>,
    pub mutation: Option<forjen_contract::mutation::MutationReport>,
}

impl Executed {
    fn plain(answer: OperationAnswer) -> Executed {
        Executed { answer, verdict: None, mutation: None }
    }
}

/// A verdict as the record's state: a judgement is an answer either way; only "could not judge" is
/// marked apart.
fn verdict_state(verdict: &str) -> &'static str {
    match verdict.to_ascii_lowercase().as_str() {
        "pass" => "passed",
        "fail" => "failed",
        _ => "unable",
    }
}

/// `doctor`'s text, read as checks: `ok …` and `!! …` lines (FORJEN before 0.4.1).
pub fn doctor_from_text(text: &str) -> DoctorReport {
    let mut lines = text.lines();
    let header = lines.next().unwrap_or("").trim().trim_start_matches("forjen ").to_owned();
    let checks: Vec<DoctorCheck> = lines
        .filter_map(|line| {
            let line = line.trim();
            line.strip_prefix("ok ").map(|t| (true, t)).or_else(|| line.strip_prefix("!! ").map(|t| (false, t)))
        })
        .map(|(ok, text)| DoctorCheck { ok, text: text.to_owned() })
        .collect();
    let problems = checks.iter().filter(|c| !c.ok).count() as u32;
    DoctorReport { forjen: header, checks, problems, ..Default::default() }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_organization_is_in_the_environment_of_its_request_alone() {
        let cli = Cli { binary: "/bin/forjen".into(), env: vec![("FORJEN_ISOLATED_ENGINE".into(), "/q".into())] };
        let root = PathBuf::from("/h");
        let for_acme = Request::InOrg { org: Org::new("acme").unwrap(), request: Box::new(Request::HarnessStatus { root: root.clone() }) };
        let spec = cli.spec(&for_acme).unwrap();
        assert_eq!(spec.env, [("FORJEN_ISOLATED_ENGINE".to_owned(), "/q".to_owned()), ("FORJEN_ORG".to_owned(), "acme".to_owned())]);
        assert_eq!(cli.spec(&Request::HarnessStatus { root }).unwrap().env, cli.env, "the next request carries none");
    }

    #[test]
    fn an_organization_s_fleet_is_read_as_it_and_a_repository_it_cannot_read_is_in_the_report() {
        let caps = Capabilities { version: "0.11.1".into(), schemas: vec!["fleet-report".into()], features: vec![] };
        let doc = r#"{"schema":1,"forjen":"0.11.1","repos":[{"path":"../a","name":"a","state":"unable","packs":[],"changes":[],"kept":[],"problems":["not a git repository"]}]}"#;
        let acme = Org::new("acme").unwrap();
        let status = Request::FleetStatus { manifest: "/h/fleet.toml".into() };
        let asked = recorded_as(&Request::InOrg { org: acme.clone(), request: Box::new(status) }).unwrap();
        let client = Client::new(Recording::default().answer(&asked, 126, doc));
        let fleet = client.org(&acme).fleet(&caps, Path::new("/h/fleet.toml"), &CancelToken::new()).expect("exit 126 carries the report");
        assert_eq!(fleet.repos.len(), 1, "the repository it could not read is said, not the whole fleet refused");
    }

    #[test]
    fn the_lab_s_organization_wide_reads_are_made_as_the_organization_chosen() {
        let acme = Org::new("acme").unwrap();
        let lab = Client::new(Recording::default());
        let scoped = lab.lab_as(Some(&acme)).scoped(Request::LabFlow { since_days: 30 });
        assert_eq!(scoped, Request::InOrg { org: acme, request: Box::new(Request::LabFlow { since_days: 30 }) });
        assert_eq!(lab.lab_as(None).scoped(Request::LabFlow { since_days: 30 }), Request::LabFlow { since_days: 30 }, "this machine: as before");
    }

    #[test]
    fn a_harness_names_its_organization_and_any_other_folder_none() {
        let caps = Capabilities { version: "0.11.1".into(), schemas: vec!["harness-report".into()], features: vec![] };
        let doc = r#"{"schema":1,"forjen":"0.11.1","org":"acme","state":"current","repos":[]}"#;
        let rec = Recording::default().answer("-C /w/acme-harness harness status --json", 0, doc).refuse(
            "-C /w/api harness status --json",
            126,
            "forjen: no readable harness.toml in /w/api: run this in the harness root",
        );
        let client = Client::new(rec);
        let k = CancelToken::default();
        assert_eq!(client.harness_org(&caps, Path::new("/w/acme-harness"), &k), Ok(Some("acme".into())));
        assert_eq!(client.harness_org(&caps, Path::new("/w/api"), &k), Ok(None), "a repository is not a harness: no organization, no error");
    }

    #[test]
    fn certified_keeps_pass_absence_and_blocked_apart() {
        use crate::certify::Certified;
        let caps = Capabilities { version: "0.11.1".into(), schemas: vec!["certification".into()], features: vec![] };
        let doc = r#"{"schema":1,"tree":"t","commit":"c","base":"b","checks":[],"forjen":"0.11.1","certified_at":"2026-12-11T01:35:44Z"}"#;
        let rec = Recording::default().answer("-C /r/a certified --json", 0, doc).answer("-C /r/b certified --json", 1, "null\n").refuse(
            "-C /r/c certified --json",
            126,
            "forjen: not a git repository",
        );
        let client = Client::new(rec);
        let k = CancelToken::default();
        assert!(matches!(client.certified(&caps, Path::new("/r/a"), &k), Ok(Certified::Proven(_))));
        assert_eq!(client.certified(&caps, Path::new("/r/b"), &k), Ok(Certified::NotOnRecord));
        assert_eq!(client.certified(&caps, Path::new("/r/c"), &k), Ok(Certified::NotJudged("forjen: not a git repository".into())));
        let old = Capabilities { schemas: vec![], ..caps };
        assert!(matches!(client.certified(&old, Path::new("/r/a"), &k), Err(Problem::Unsupported { .. })));
    }
}
