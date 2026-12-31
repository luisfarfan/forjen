//! The closed set of things the desktop asks `forjen`. Each request builds its own argument list from
//! checked parts: no free text from a screen reaches the command line unchecked, and nothing goes through
//! a shell.

use crate::i18n::tr;
use crate::trf;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Which machine answers. A remote is one this machine's queue declares under `[engine.remotes.NAME]`;
/// FORJEN reaches it with the command declared there, the desktop opens no connection of its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Machine {
    Local,
    Remote(String),
}

impl Machine {
    /// A remote by name: lowercase letters, digits and dashes, as FORJEN names them.
    pub fn remote(name: &str) -> Option<Machine> {
        let ok = !name.is_empty()
            && name.len() <= 64
            && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
            && !name.starts_with('-');
        ok.then(|| Machine::Remote(name.to_owned()))
    }

    pub fn name(&self) -> &str {
        match self {
            Machine::Local => "local",
            Machine::Remote(name) => name,
        }
    }

    pub(crate) fn args(&self) -> Vec<String> {
        match self {
            Machine::Local => vec![],
            Machine::Remote(name) => vec!["--remote".into(), name.clone()],
        }
    }
}

/// An organization, by the name FORJEN gives it (1 to 40 of `[a-z0-9-]`). A request made for it carries
/// `FORJEN_ORG` in its own environment: nothing global, so two organizations never share a request.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Org(String);

impl Org {
    pub fn new(name: &str) -> Result<Org, String> {
        forjen_contract::harness::check_org("organization", name)?;
        Ok(Org(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A run identifier or the beginning of one: hexadecimal only.
pub fn run_id_ok(id: &str) -> bool {
    (4..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The idempotency key of an operation: 32 hexadecimal characters, chosen by the caller.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OperationId(String);

impl OperationId {
    pub fn generate() -> OperationId {
        let mut bytes = [0u8; 16];
        if getrandom::fill(&mut bytes).is_err() {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            bytes = (nanos ^ u128::from(std::process::id())).to_le_bytes();
        }
        OperationId(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn parse(text: &str) -> Option<OperationId> {
        (text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| OperationId(text.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The operations `forjen engine operate` knows (engine-operation contract).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Cancel,
    Withdraw,
    Suspend,
    Continue,
    Priority,
    Pause,
    Resume,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Cancel => "cancel",
            Action::Withdraw => "withdraw",
            Action::Suspend => "suspend",
            Action::Continue => "continue",
            Action::Priority => "priority",
            Action::Pause => "pause",
            Action::Resume => "resume",
        }
    }

    /// Whether it names a run.
    pub fn targets_run(self) -> bool {
        !matches!(self, Action::Pause | Action::Resume)
    }
}

/// Filters of `forjen runs list`, each checked before it becomes an argument.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunFilter {
    pub repo: Option<String>,
    pub state: Option<String>,
    pub class: Option<String>,
    pub since_hours: Option<f64>,
    pub check: Option<String>,
    pub session: Option<String>,
    pub open_only: bool,
    pub limit: u32,
    /// The page after this cursor (the `next` of the page before): FORJEN 0.4.1, `runs-list-cursor`.
    pub cursor: Option<String>,
}

fn plain(text: &str) -> bool {
    !text.is_empty() && text.len() <= 200 && !text.starts_with('-') && !text.chars().any(char::is_control)
}

impl RunFilter {
    fn args(&self) -> Result<Vec<String>, String> {
        let mut args = vec!["runs".into(), "list".into(), "--json".into(), "--limit".into(), self.limit.max(1).to_string()];
        let pairs =
            [("--repo", &self.repo), ("--state", &self.state), ("--class", &self.class), ("--check", &self.check), ("--session", &self.session)];
        for (flag, value) in pairs {
            if let Some(value) = value {
                if !plain(value) {
                    return Err(trf!("{flag}: not a plain value", flag = flag));
                }
                args.extend([flag.to_owned(), value.clone()]);
            }
        }
        if let Some(hours) = self.since_hours.filter(|h| h.is_finite() && *h > 0.0) {
            args.extend(["--since".to_owned(), format!("{hours}")]);
        }
        if self.open_only {
            args.push("--open".into());
        }
        if let Some(cursor) = &self.cursor {
            let ok = !cursor.is_empty() && cursor.len() <= 128 && cursor.bytes().all(|b| b.is_ascii_hexdigit() || b == b'.');
            if !ok {
                return Err(tr("--cursor: not a cursor FORJEN gave").into());
            }
            args.extend(["--cursor".to_owned(), cursor.clone()]);
        }
        Ok(args)
    }
}

/// Where `init` keeps the profile: in the repository, or beside its git data (shadow mode, nothing in
/// the history changes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdoptionMode {
    Local,
    Versioned,
}

impl AdoptionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            AdoptionMode::Local => "local",
            AdoptionMode::Versioned => "versioned",
        }
    }
}

/// One question for `forjen`.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Version,
    Schemas,
    /// `schema --features` (`feature-list`, 0.4.1): what this FORJEN offers beyond its documents.
    Features,
    Snapshot(Machine),
    Runs(Machine, RunFilter),
    RunShow(Machine, String),
    RunExplain(Machine, String),
    /// The last bytes of a run's log, as records (`ms`, `stream`, `text`).
    RunLogs {
        machine: Machine,
        run: String,
        tail: u64,
        follow: bool,
        /// Resume after this record (`seq`): FORJEN 0.4.1, `runs-logs-after`. Replaces `tail`.
        after: Option<u64>,
    },
    Operate {
        machine: Machine,
        action: Action,
        run: Option<String>,
        id: OperationId,
        params: serde_json::Value,
    },
    /// Read-only facts about a repository (`check-report`).
    Check {
        repo: PathBuf,
        fresh: bool,
    },
    /// Quality and policy only; runs none of the project's commands (`verify-report`).
    VerifyStatic {
        repo: PathBuf,
    },
    /// The approval state of the repository's commands (`approval`); approves nothing.
    TrustState {
        repo: PathBuf,
    },
    Certified {
        repo: PathBuf,
    },
    /// What `init` would write in `mode`, without writing it.
    InitPlan {
        repo: PathBuf,
        mode: AdoptionMode,
    },
    /// Writes the profile and the agents' files (`--yes`: the person confirmed the plan in the desktop).
    Init {
        repo: PathBuf,
        mode: AdoptionMode,
    },
    /// Undoes the last change FORJEN made to that working tree.
    Rollback {
        repo: PathBuf,
    },
    /// The full verdict: runs the repository's approved commands, through the engine.
    Verify {
        repo: PathBuf,
    },
    /// Mutation testing of the critical functions the profile declares.
    Mutate {
        repo: PathBuf,
    },
    Doctor {
        repo: PathBuf,
    },
    // 0.4.0 contracts (phase 5): asked only when the binary lists their schemas.
    LabAnalyze {
        since_days: u32,
    },
    LabPerf {
        since_days: u32,
    },
    LabProposals,
    PackLint {
        pack: String,
        repo: PathBuf,
    },
    FleetStatus {
        manifest: PathBuf,
    },
    /// Brings the repositories of a fleet that only lag behind up to date (`--dry-run`: what it would do).
    FleetApply {
        manifest: PathBuf,
        dry_run: bool,
    },
    /// What another engine on this machine should count (`engine-reservations`).
    Reservations,
    /// Resources registered and not released (`resource-list`).
    Resources,
    /// `doctor --json` (FORJEN 0.4.1, `doctor-report`).
    DoctorReport {
        repo: PathBuf,
    },
    /// The packs of this machine (FORJEN 0.4.1, `pack-catalog`).
    PackCatalog,
    /// The versions of a pack kept here (FORJEN 0.4.1, `pack-history`).
    PackHistory(String),
    /// Brings back a kept version of a pack (`--to`, else the one before).
    PackRollback {
        pack: String,
        to: Option<String>,
    },
    LabOpportunities {
        since_days: u32,
        pack: String,
    },
    /// The sessions the lab keeps, one `lab-session` per line: where and when each was.
    LabSessions {
        since_days: u32,
    },
    /// Drafts a proposal from an opportunity of the last list, by its number.
    LabPropose {
        number: u32,
        pack: Option<String>,
        /// The opportunity as FORJEN printed it (`--expect`, 0.4.1): drafted only if it is still entry
        /// `number` of the last list.
        expect: Option<String>,
    },
    /// Judges a proposal by the suites of its pack.
    LabEvaluate(String),
    /// Writes an approved proposal into its pack's source directory, under a new version.
    LabPublish {
        id: String,
        to: Option<PathBuf>,
    },
    /// An experiment written down before (TOML), compared now (`perf-experiment-result`).
    LabExperiment {
        file: PathBuf,
        since_days: u32,
    },
    // 0.6.0 contracts: asked only when the binary lists their schemas.
    /// How verification is spent, from a plan to an integrated change (`flow-report`).
    LabFlow {
        since_days: u32,
    },
    /// What is being developed now in these repositories or under this harness root (`live-flow`), one
    /// document per line each time something changes, for as long as it is read.
    LabLive {
        roots: Vec<PathBuf>,
    },
    /// Delivery measured from a repository's history (`velocity-report`).
    LabVelocity {
        repo: PathBuf,
        since_days: u32,
    },
    /// What a repository's CI/CD declares, read without running it (`pipeline-map`).
    PipelineDiscover {
        repo: PathBuf,
    },
    // An organization's harness and lab (asked through `InOrg`).
    /// Where the fleet of the harness at `root` stands (`harness-report`); writes nothing.
    HarnessStatus {
        root: PathBuf,
    },
    /// What `harness update` would change in each repository (`harness-report`); writes nothing.
    HarnessPlan {
        root: PathBuf,
    },
    /// The repositories under `root`, their identity, technologies and agent files (`harness-discovery`).
    HarnessDiscover {
        root: PathBuf,
    },
    /// What each repository under `root` is made of: tasks, suites, tools (`inventory-report`). Reads its
    /// files, runs nothing and records nothing.
    HarnessInventory {
        root: PathBuf,
    },
    /// How each task under `root` is shaped and each suite identified (`harness inventory --tasks`,
    /// `inventory-tasks`). Reads files, runs nothing.
    HarnessInventoryTasks {
        root: PathBuf,
    },
    /// Every checkout git knows of each repository under `root` (`checkout-report`): what it is at, its
    /// uncommitted work, its harness against the main checkout's. Reads, never changes a worktree.
    HarnessCheckouts {
        root: PathBuf,
    },
    /// The tools a harness requires (`[tools.<name>]`), each on `PATH` and against its requirement
    /// (`tools-report`). Checked, never installed; offline.
    ToolsCheck {
        root: PathBuf,
    },
    /// Where verification time went, ranked by FORJEN (`bottleneck-report`), with the experiments of a
    /// directory that answer each when one is given.
    LabBottlenecks {
        since_days: u32,
        experiments: Option<PathBuf>,
    },
    /// Every experiment of a directory, each read from the runs (`perf-experiment-list`).
    LabExperiments {
        dir: PathBuf,
    },
    /// A read made for one organization: `FORJEN_ORG` is set for this request alone. Only reads are
    /// wrapped; a change never goes through here.
    InOrg {
        org: Org,
        request: Box<Request>,
    },
}

/// Limits per kind of answer: a snapshot is small, a history can be large.
const SMALL: usize = 4 * 1024 * 1024;
const LARGE: usize = 64 * 1024 * 1024;
/// Every session of the period with its steps: about 40 KB each, a thousand in a busy month.
const SESSIONS: usize = 256 * 1024 * 1024;

fn repo_args(repo: &Path) -> Result<Vec<String>, String> {
    if !repo.is_absolute() {
        return Err(tr("the repository must be an absolute path").into());
    }
    Ok(vec!["-C".into(), repo.to_string_lossy().into_owned()])
}

fn absolute(path: &Path) -> Result<String, String> {
    if path.is_absolute() { Ok(path.to_string_lossy().into_owned()) } else { Err(trf!("{path}: must be an absolute path", path = path.display())) }
}

/// `-C ROOT harness COMMAND --json`: these commands are run in the harness root.
fn live_args(roots: &[PathBuf]) -> Result<Vec<String>, String> {
    if roots.is_empty() {
        return Err(tr("lab live: no repository to look at").into());
    }
    let dirs = roots.iter().map(|root| absolute(root));
    ["lab", "live", "--follow"].into_iter().map(|w| Ok(w.to_owned())).chain(dirs).collect()
}

fn harness_args(root: &Path, command: &str) -> Result<Vec<String>, String> {
    Ok([repo_args(root)?, vec!["harness".into(), command.into(), "--json".into()]].concat())
}

fn checked_run(run: &str) -> Result<String, String> {
    if run_id_ok(run) { Ok(run.to_owned()) } else { Err(tr("not a run identifier").into()) }
}

fn name_ok(name: &str) -> Result<String, String> {
    let ok = plain(name) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) && !name.contains("..");
    if ok { Ok(name.to_owned()) } else { Err(tr("not a plain name").into()) }
}

impl Request {
    /// The argument list after the program name.
    pub fn argv(&self) -> Result<Vec<String>, String> {
        match self {
            Request::Operate { machine, action, run, id, params } => self.operate_args(machine, *action, run.as_deref(), id, params),
            Request::LabAnalyze { .. }
            | Request::LabPerf { .. }
            | Request::LabProposals
            | Request::LabOpportunities { .. }
            | Request::LabSessions { .. }
            | Request::LabPropose { .. }
            | Request::LabEvaluate(_)
            | Request::LabPublish { .. }
            | Request::LabExperiment { .. }
            | Request::LabFlow { .. }
            | Request::LabVelocity { .. }
            | Request::PipelineDiscover { .. } => self.lab_argv(),
            Request::HarnessStatus { .. }
            | Request::HarnessPlan { .. }
            | Request::HarnessDiscover { .. }
            | Request::HarnessInventory { .. }
            | Request::HarnessInventoryTasks { .. }
            | Request::HarnessCheckouts { .. }
            | Request::ToolsCheck { .. }
            | Request::LabBottlenecks { .. }
            | Request::LabExperiments { .. }
            | Request::LabLive { .. }
            | Request::InOrg { .. } => self.org_argv(),
            Request::PackCatalog
            | Request::PackHistory(_)
            | Request::PackRollback { .. }
            | Request::PackLint { .. }
            | Request::FleetStatus { .. }
            | Request::FleetApply { .. } => self.pack_argv(),
            Request::Reservations => Ok(vec!["engine".into(), "reservations".into()]),
            Request::Resources => Ok(vec!["resource".into(), "list".into(), "--json".into()]),
            Request::Version
            | Request::Schemas
            | Request::Features
            | Request::Snapshot(_)
            | Request::Runs(..)
            | Request::RunShow(..)
            | Request::RunExplain(..)
            | Request::RunLogs { .. } => self.engine_argv(),
            _ => self.repo_argv(),
        }
    }

    /// The engine's queue and runs.
    fn engine_argv(&self) -> Result<Vec<String>, String> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        Ok(match self {
            Request::Version => words(&["--version"]),
            Request::Schemas => words(&["schema"]),
            Request::Features => words(&["schema", "--features"]),
            Request::Snapshot(m) => [words(&["engine", "snapshot"]), m.args()].concat(),
            Request::Runs(m, filter) => [filter.args()?, m.args()].concat(),
            Request::RunShow(m, run) => [words(&["runs", "show"]), vec![checked_run(run)?], words(&["--json"]), m.args()].concat(),
            Request::RunExplain(m, run) => [words(&["runs", "explain"]), vec![checked_run(run)?], words(&["--json"]), m.args()].concat(),
            Request::RunLogs { machine, run, tail, follow, after } => {
                let follow = if *follow { words(&["--follow"]) } else { vec![] };
                let from = match after {
                    Some(seq) => vec!["--after".to_owned(), seq.to_string()],
                    None if *tail > 0 => vec!["--tail".to_owned(), tail.to_string()],
                    None => vec![],
                };
                [words(&["runs", "logs"]), vec![checked_run(run)?], words(&["--json"]), from, follow, machine.args()].concat()
            }
            _ => return Err(tr("not an engine request").into()),
        })
    }

    /// Requests about one repository: `-C REPO` and the command.
    fn repo_argv(&self) -> Result<Vec<String>, String> {
        let (repo, command): (&Path, Vec<&str>) = match self {
            Request::Check { repo, fresh: false } => (repo, vec!["check", "--json"]),
            Request::Check { repo, fresh: true } => (repo, vec!["check", "--json", "--fresh"]),
            Request::VerifyStatic { repo } => (repo, vec!["verify", "--static", "--json"]),
            Request::TrustState { repo } => (repo, vec!["trust", "--json"]),
            Request::Certified { repo } => (repo, vec!["certified", "--json"]),
            Request::InitPlan { repo, mode } => (repo, vec!["init", "--dry-run", "--mode", mode.as_str()]),
            Request::Init { repo, mode } => (repo, vec!["init", "--yes", "--mode", mode.as_str()]),
            Request::Rollback { repo } => (repo, vec!["rollback"]),
            Request::Verify { repo } => (repo, vec!["verify", "--json"]),
            Request::Mutate { repo } => (repo, vec!["mutate", "--json"]),
            Request::Doctor { repo } => (repo, vec!["doctor"]),
            Request::DoctorReport { repo } => (repo, vec!["doctor", "--json"]),
            _ => return Err(tr("not a repository request").into()),
        };
        Ok([repo_args(repo)?, command.into_iter().map(str::to_owned).collect()].concat())
    }

    /// The improvement lab and governance (FORJEN 0.4.0).
    fn lab_argv(&self) -> Result<Vec<String>, String> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        Ok(match self {
            Request::LabAnalyze { since_days } => [words(&["lab", "analyze", "--json", "--since-days"]), vec![since_days.to_string()]].concat(),
            Request::LabPerf { since_days } => [words(&["lab", "perf", "--json", "--since-days"]), vec![since_days.to_string()]].concat(),
            Request::LabProposals => words(&["lab", "proposals", "--json"]),
            // FORJEN finds opportunities in one pack at a time: `--pack` is required.
            Request::LabOpportunities { since_days, pack } => {
                [words(&["lab", "opportunities", "--json", "--since-days"]), vec![since_days.to_string(), "--pack".to_owned(), name_ok(pack)?]]
                    .concat()
            }
            Request::LabSessions { since_days } => [words(&["lab", "export", "--since-days"]), vec![since_days.to_string()]].concat(),
            Request::LabPropose { number, pack, expect } => {
                let pack = pack.as_deref().map(|p| name_ok(p).map(|p| vec!["--pack".to_owned(), p])).transpose()?.unwrap_or_default();
                let expect = expect.iter().flat_map(|e| ["--expect".to_owned(), e.clone()]).collect();
                [words(&["lab", "propose"]), vec![number.to_string()], pack, expect].concat()
            }
            Request::LabEvaluate(id) => [words(&["lab", "evaluate"]), vec![name_ok(id)?]].concat(),
            Request::LabPublish { id, to } => {
                let to = to.as_deref().map(|t| absolute(t).map(|t| vec!["--to".to_owned(), t])).transpose()?.unwrap_or_default();
                [words(&["lab", "publish"]), vec![name_ok(id)?], to].concat()
            }
            Request::LabExperiment { file, since_days } => {
                [words(&["lab", "experiment"]), vec![absolute(file)?], words(&["--json", "--since-days"]), vec![since_days.to_string()]].concat()
            }
            Request::LabFlow { since_days } => [words(&["lab", "flow", "--json", "--since-days"]), vec![since_days.to_string()]].concat(),
            // The repository is the positional directory: `-C` does not move what these commands read.
            Request::LabVelocity { repo, since_days } => {
                [words(&["lab", "velocity"]), vec![absolute(repo)?], words(&["--json", "--since-days"]), vec![since_days.to_string()]].concat()
            }
            Request::PipelineDiscover { repo } => [words(&["pipeline", "discover"]), vec![absolute(repo)?], words(&["--json"])].concat(),
            _ => return Err(tr("not a lab request").into()),
        })
    }

    /// An organization's harness and lab, and the wrapper that makes a read for one.
    fn org_argv(&self) -> Result<Vec<String>, String> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        Ok(match self {
            Request::HarnessStatus { root } => harness_args(root, "status")?,
            Request::HarnessPlan { root } => harness_args(root, "plan")?,
            Request::ToolsCheck { root } => [repo_args(root)?, words(&["tools", "check", "--json"])].concat(),
            Request::HarnessDiscover { root } => [words(&["harness", "discover"]), vec![absolute(root)?], words(&["--json"])].concat(),
            Request::HarnessInventory { root } => [words(&["harness", "inventory"]), vec![absolute(root)?], words(&["--json"])].concat(),
            Request::HarnessInventoryTasks { root } => {
                [words(&["harness", "inventory"]), vec![absolute(root)?], words(&["--tasks", "--json"])].concat()
            }
            Request::HarnessCheckouts { root } => [words(&["harness", "checkouts"]), vec![absolute(root)?], words(&["--json"])].concat(),
            Request::LabBottlenecks { since_days, experiments } => {
                let dir = experiments.as_deref().map(|d| absolute(d).map(|d| vec!["--experiments".to_owned(), d])).transpose()?.unwrap_or_default();
                [words(&["lab", "bottlenecks", "--json", "--since-days"]), vec![since_days.to_string()], dir].concat()
            }
            Request::LabLive { roots } => live_args(roots)?,
            Request::LabExperiments { dir } => [words(&["lab", "experiments"]), vec![absolute(dir)?], words(&["--json"])].concat(),
            Request::InOrg { request, .. } if request.writes() || matches!(**request, Request::InOrg { .. }) => {
                return Err(tr("only a read is made for an organization").into());
            }
            Request::InOrg { request, .. } => request.argv()?,
            _ => return Err(tr("not an organization's request").into()),
        })
    }

    /// The packs of this machine, and the fleet that receives them.
    fn pack_argv(&self) -> Result<Vec<String>, String> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        Ok(match self {
            Request::PackLint { pack, repo } => [repo_args(repo)?, words(&["pack", "lint"]), vec![name_ok(pack)?], words(&["--json"])].concat(),
            Request::FleetStatus { manifest } if manifest.is_absolute() => {
                [words(&["fleet", "status", "--json", "--manifest"]), vec![manifest.to_string_lossy().into_owned()]].concat()
            }
            Request::FleetStatus { .. } => return Err(tr("the manifest must be an absolute path").into()),
            Request::FleetApply { manifest, dry_run } => {
                let mode = if *dry_run { "--dry-run" } else { "--yes" };
                [words(&["fleet", "apply", mode, "--manifest"]), vec![absolute(manifest)?]].concat()
            }
            Request::PackCatalog => words(&["pack", "list", "--json"]),
            Request::PackHistory(pack) => [words(&["pack", "history"]), vec![name_ok(pack)?], words(&["--json"])].concat(),
            Request::PackRollback { pack, to } => {
                let to = to.as_deref().map(|v| name_ok(v).map(|v| vec!["--to".to_owned(), v])).transpose()?.unwrap_or_default();
                [words(&["pack", "rollback"]), vec![name_ok(pack)?], to].concat()
            }
            _ => return Err(tr("not a pack or fleet request").into()),
        })
    }

    fn operate_args(
        &self,
        machine: &Machine,
        action: Action,
        run: Option<&str>,
        id: &OperationId,
        params: &serde_json::Value,
    ) -> Result<Vec<String>, String> {
        let mut args = vec!["engine".into(), "operate".into(), action.as_str().into(), "--id".into(), id.as_str().into(), "--json".into()];
        match (action.targets_run(), run) {
            (true, Some(run)) => args.extend(["--run".into(), checked_run(run)?]),
            (true, None) => return Err(trf!("{action} needs a run", action = action.as_str())),
            (false, Some(_)) => return Err(trf!("{action} takes no run", action = action.as_str())),
            (false, None) => {}
        }
        if !params.is_null() {
            args.extend(["--params".into(), params.to_string()]);
        }
        Ok([args, machine.args()].concat())
    }

    /// The environment this request alone is made with: the organization it is made for.
    pub fn env(&self) -> Vec<(String, String)> {
        match self {
            Request::InOrg { org, .. } => vec![("FORJEN_ORG".to_owned(), org.as_str().to_owned())],
            _ => Vec::new(),
        }
    }

    /// Whether the request changes anything, or starts work on a machine: everything that goes through a
    /// confirmation and the record. A read changes nothing and starts nothing heavy.
    pub fn writes(&self) -> bool {
        matches!(
            self,
            Request::Operate { .. }
                | Request::Init { .. }
                | Request::Rollback { .. }
                | Request::Verify { .. }
                | Request::Mutate { .. }
                | Request::PackRollback { .. }
                | Request::FleetApply { dry_run: false, .. }
                | Request::LabPropose { .. }
                | Request::LabEvaluate(_)
                | Request::LabPublish { .. }
        )
    }

    /// What it acts on, for the record: a machine, a repository, a pack, a proposal.
    pub fn target(&self) -> String {
        match self {
            Request::Operate { machine, .. } => machine.name().to_owned(),
            Request::Init { repo, .. } | Request::Rollback { repo } | Request::Verify { repo } | Request::Mutate { repo } => {
                repo.display().to_string()
            }
            Request::PackRollback { pack, .. } => format!("pack {pack}"),
            Request::FleetApply { manifest, .. } => manifest.display().to_string(),
            Request::LabPropose { number, pack, .. } => {
                format!("opportunity {number}{}", pack.as_ref().map(|p| format!(" of {p}")).unwrap_or_default())
            }
            Request::LabEvaluate(id) | Request::LabPublish { id, .. } => format!("proposal {id}"),
            _ => String::new(),
        }
    }

    /// The verb, for the record.
    pub fn verb(&self) -> &'static str {
        match self {
            Request::Operate { action, .. } => action.as_str(),
            Request::Init { .. } => "init",
            Request::Rollback { .. } => "rollback",
            Request::Verify { .. } => "verify",
            Request::Mutate { .. } => "mutate",
            Request::PackRollback { .. } => "pack-rollback",
            Request::FleetApply { .. } => "fleet-apply",
            Request::LabPropose { .. } => "propose",
            Request::LabEvaluate(_) => "evaluate",
            Request::LabPublish { .. } => "publish",
            _ => "read",
        }
    }

    pub fn timeout(&self) -> Duration {
        if let Some(limit) = self.org_timeout() {
            return limit;
        }
        let remote = match self {
            Request::Snapshot(m) | Request::Runs(m, _) | Request::RunShow(m, _) | Request::RunExplain(m, _) => *m != Machine::Local,
            Request::Operate { machine, .. } | Request::RunLogs { machine, .. } => *machine != Machine::Local,
            _ => false,
        };
        match self {
            Request::Verify { .. } | Request::Mutate { .. } | Request::LabEvaluate(_) => Duration::from_secs(3 * 3600),
            Request::LabOpportunities { .. } | Request::LabExperiment { .. } | Request::FleetApply { .. } => Duration::from_secs(300),
            Request::LabFlow { .. } | Request::LabVelocity { .. } | Request::LabSessions { .. } => Duration::from_secs(300),
            Request::PipelineDiscover { .. } => Duration::from_secs(120),
            Request::Check { .. } | Request::VerifyStatic { .. } | Request::LabAnalyze { .. } | Request::LabPerf { .. } => Duration::from_secs(300),
            Request::Init { .. } | Request::Rollback { .. } => Duration::from_secs(120),
            Request::FleetStatus { .. } | Request::Doctor { .. } => Duration::from_secs(120),
            _ if remote => Duration::from_secs(30),
            _ => Duration::from_secs(15),
        }
    }

    /// The time an organization's read may take; `None` for every other request.
    fn org_timeout(&self) -> Option<Duration> {
        match self {
            Request::InOrg { request, .. } => Some(request.timeout()),
            // `harness plan` computes every repository's update: minutes on a fleet of twenty.
            Request::HarnessPlan { .. } => Some(Duration::from_secs(900)),
            Request::HarnessStatus { .. }
            | Request::HarnessDiscover { .. }
            | Request::HarnessInventory { .. }
            | Request::HarnessInventoryTasks { .. }
            | Request::HarnessCheckouts { .. } => Some(Duration::from_secs(300)),
            Request::LabBottlenecks { .. } | Request::LabExperiments { .. } => Some(Duration::from_secs(300)),
            _ => None,
        }
    }

    pub fn max_output(&self) -> usize {
        match self {
            Request::InOrg { request, .. } => request.max_output(),
            // Every agent file (or every file read) of every repository, with its digest: megabytes on a
            // large workspace.
            Request::HarnessDiscover { .. } | Request::HarnessInventory { .. } | Request::HarnessInventoryTasks { .. } => LARGE,
            Request::Runs(..) | Request::Check { .. } | Request::VerifyStatic { .. } | Request::Verify { .. } | Request::Mutate { .. } => LARGE,
            Request::LabAnalyze { .. } | Request::LabPerf { .. } | Request::LabOpportunities { .. } | Request::PackCatalog => LARGE,
            Request::LabFlow { .. } | Request::LabLive { .. } | Request::PipelineDiscover { .. } => LARGE,
            Request::LabSessions { .. } => SESSIONS,
            _ => SMALL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes_are_plain_names() {
        assert_eq!(Machine::remote("legion"), Some(Machine::Remote("legion".into())));
        assert_eq!(Machine::remote("ci-vm"), Some(Machine::Remote("ci-vm".into())));
        for bad in ["", "-x", "Legion", "a b", "a;b", "../x"] {
            assert_eq!(Machine::remote(bad), None, "{bad}");
        }
    }

    #[test]
    fn operations_carry_their_identifier_and_machine() {
        let id = OperationId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let request = Request::Operate {
            machine: Machine::Remote("legion".into()),
            action: Action::Cancel,
            run: Some("abcd1234".into()),
            id,
            params: serde_json::Value::Null,
        };
        assert_eq!(
            request.argv().unwrap(),
            ["engine", "operate", "cancel", "--id", "0123456789abcdef0123456789abcdef", "--json", "--run", "abcd1234", "--remote", "legion"]
        );
        assert!(request.writes());
    }

    #[test]
    fn an_operation_without_its_run_or_with_a_stray_one_is_refused() {
        let id = OperationId::generate();
        let cancel = Request::Operate { machine: Machine::Local, action: Action::Cancel, run: None, id: id.clone(), params: serde_json::Value::Null };
        assert!(cancel.argv().is_err());
        let pause =
            Request::Operate { machine: Machine::Local, action: Action::Pause, run: Some("abcd".into()), id, params: serde_json::Value::Null };
        assert!(pause.argv().is_err());
    }

    #[test]
    fn values_that_could_be_read_as_flags_are_refused() {
        let filter = RunFilter { repo: Some("--remote=x".into()), limit: 10, ..Default::default() };
        assert!(Request::Runs(Machine::Local, filter).argv().is_err());
        assert!(Request::RunShow(Machine::Local, "--json".into()).argv().is_err());
        assert!(Request::Check { repo: "relative/path".into(), fresh: false }.argv().is_err());
        assert!(Request::LabEvaluate("../x".into()).argv().is_err());
    }

    #[test]
    fn generated_identifiers_are_32_hex_and_differ() {
        let a = OperationId::generate();
        let b = OperationId::generate();
        assert_eq!(a.as_str().len(), 32);
        assert!(OperationId::parse(a.as_str()).is_some());
        assert_ne!(a, b);
    }

    #[test]
    fn reads_never_write() {
        assert!(!Request::Snapshot(Machine::Local).writes());
        let plan = Request::InitPlan { repo: "/r".into(), mode: AdoptionMode::Versioned };
        assert!(!plan.writes());
        assert_eq!(plan.argv().unwrap(), ["-C", "/r", "init", "--dry-run", "--mode", "versioned"]);
        // A gate and mutation testing start work on the machine: they go through a confirmation too.
        assert!(Request::Verify { repo: "/r".into() }.writes());
        assert!(Request::Mutate { repo: "/r".into() }.writes());
        assert!(!Request::FleetApply { manifest: "/f.toml".into(), dry_run: true }.writes());
        assert!(!Request::PackCatalog.writes() && !Request::LabOpportunities { since_days: 30, pack: "team".into() }.writes());
        let init = Request::Init { repo: "/r".into(), mode: AdoptionMode::Local };
        assert!(init.writes());
        assert_eq!(init.argv().unwrap(), ["-C", "/r", "init", "--yes", "--mode", "local"]);
    }

    #[test]
    fn pages_and_log_offsets_become_arguments_only_when_well_formed() {
        let filter = RunFilter { limit: 500, cursor: Some("41dac6319cd46e54.daf6894e".into()), ..Default::default() };
        assert_eq!(
            Request::Runs(Machine::Local, filter).argv().unwrap(),
            ["runs", "list", "--json", "--limit", "500", "--cursor", "41dac6319cd46e54.daf6894e"]
        );
        let bad = RunFilter { limit: 5, cursor: Some("--remote x".into()), ..Default::default() };
        assert!(Request::Runs(Machine::Local, bad).argv().is_err());
        let resume = Request::RunLogs { machine: Machine::Remote("legion".into()), run: "abcd1234".into(), tail: 0, follow: true, after: Some(7) };
        assert_eq!(resume.argv().unwrap(), ["runs", "logs", "abcd1234", "--json", "--after", "7", "--follow", "--remote", "legion"]);
        let tail = Request::RunLogs { machine: Machine::Local, run: "abcd1234".into(), tail: 4096, follow: false, after: None };
        assert_eq!(tail.argv().unwrap(), ["runs", "logs", "abcd1234", "--json", "--tail", "4096"]);
        assert!(Request::LabPublish { id: "p1".into(), to: Some("rel".into()) }.argv().is_err());
        assert_eq!(Request::PackHistory("team".into()).argv().unwrap(), ["pack", "history", "team", "--json"]);
        assert!(Request::PackRollback { pack: "../x".into(), to: None }.argv().is_err());
    }

    #[test]
    fn flow_velocity_and_pipelines_are_reads_of_an_absolute_repository() {
        assert_eq!(Request::LabFlow { since_days: 30 }.argv().unwrap(), ["lab", "flow", "--json", "--since-days", "30"]);
        let live = Request::LabLive { roots: vec!["/h".into()] };
        assert_eq!(live.argv().unwrap(), ["lab", "live", "--follow", "/h"]);
        assert!(!live.writes());
        assert!(Request::LabLive { roots: vec!["--x".into()] }.argv().is_err() && Request::LabLive { roots: vec![] }.argv().is_err());
        let velocity = Request::LabVelocity { repo: "/r".into(), since_days: 14 };
        assert_eq!(velocity.argv().unwrap(), ["lab", "velocity", "/r", "--json", "--since-days", "14"]);
        assert_eq!(Request::PipelineDiscover { repo: "/r".into() }.argv().unwrap(), ["pipeline", "discover", "/r", "--json"]);
        assert!(Request::LabVelocity { repo: "rel".into(), since_days: 1 }.argv().is_err());
        assert!(Request::PipelineDiscover { repo: "--json".into() }.argv().is_err());
        assert!(!velocity.writes() && !Request::LabFlow { since_days: 1 }.writes());
    }

    #[test]
    fn an_organization_is_a_plain_name() {
        assert_eq!(Org::new("acme-2").unwrap().as_str(), "acme-2");
        for bad in ["", "Acme", "a b", "../x", "a=b"] {
            assert!(Org::new(bad).is_err(), "{bad}");
        }
        assert!(Org::new(&"a".repeat(41)).is_err());
    }

    #[test]
    fn a_read_for_an_organization_carries_it_in_its_own_environment_only() {
        let acme = Org::new("acme").unwrap();
        let status = Request::InOrg { org: acme, request: Box::new(Request::HarnessStatus { root: "/h".into() }) };
        assert_eq!(status.argv().unwrap(), ["-C", "/h", "harness", "status", "--json"]);
        assert_eq!(status.env(), [("FORJEN_ORG".to_owned(), "acme".to_owned())]);
        assert!(Request::HarnessStatus { root: "/h".into() }.env().is_empty(), "nothing global: the same read without it carries none");
        assert_eq!(status.timeout(), Request::HarnessStatus { root: "/h".into() }.timeout());
        assert!(!status.writes());

        let plan = Request::HarnessPlan { root: "/h".into() };
        assert_eq!(plan.argv().unwrap(), ["-C", "/h", "harness", "plan", "--json"]);
        assert_eq!(Request::HarnessDiscover { root: "/w".into() }.argv().unwrap(), ["harness", "discover", "/w", "--json"]);
        assert!(Request::HarnessDiscover { root: "w".into() }.argv().is_err());
        let inventory = Request::HarnessInventory { root: "/w".into() };
        assert_eq!(inventory.argv().unwrap(), ["harness", "inventory", "/w", "--json"]);
        assert!(Request::HarnessInventory { root: "--json".into() }.argv().is_err());
        let tasks = Request::HarnessInventoryTasks { root: "/w".into() };
        assert_eq!(tasks.argv().unwrap(), ["harness", "inventory", "/w", "--tasks", "--json"]);
        let tools = Request::ToolsCheck { root: "/h".into() };
        assert_eq!(tools.argv().unwrap(), ["-C", "/h", "tools", "check", "--json"]);
        assert!(!tools.writes() && Request::ToolsCheck { root: "h".into() }.argv().is_err(), "offline, read-only, absolute roots only");
        let checkouts = Request::HarnessCheckouts { root: "/w".into() };
        assert_eq!(checkouts.argv().unwrap(), ["harness", "checkouts", "/w", "--json"]);
        assert!(!tasks.writes() && !checkouts.writes() && Request::HarnessCheckouts { root: "w".into() }.argv().is_err());
        assert!(!inventory.writes() && inventory.max_output() > Request::HarnessStatus { root: "/h".into() }.max_output());
        let ranked = Request::LabBottlenecks { since_days: 14, experiments: Some("/e".into()) };
        assert_eq!(ranked.argv().unwrap(), ["lab", "bottlenecks", "--json", "--since-days", "14", "--experiments", "/e"]);
        let plain = Request::LabBottlenecks { since_days: 30, experiments: None };
        assert_eq!(plain.argv().unwrap(), ["lab", "bottlenecks", "--json", "--since-days", "30"]);
        assert_eq!(Request::LabExperiments { dir: "/e".into() }.argv().unwrap(), ["lab", "experiments", "/e", "--json"]);
        assert!(Request::LabExperiments { dir: "e".into() }.argv().is_err());
    }

    #[test]
    fn a_change_or_a_nested_organization_is_never_made_for_one() {
        let acme = Org::new("acme").unwrap();
        let change = Request::InOrg { org: acme.clone(), request: Box::new(Request::Rollback { repo: "/r".into() }) };
        assert!(change.argv().is_err());
        assert!(!change.writes(), "and it is not a plan either");
        let inner = Request::InOrg { org: acme.clone(), request: Box::new(Request::LabFlow { since_days: 1 }) };
        assert!(Request::InOrg { org: acme, request: Box::new(inner) }.argv().is_err());
    }
}
