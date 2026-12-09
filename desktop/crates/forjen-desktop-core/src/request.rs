//! The closed set of things the desktop asks `forjen`. Each request builds its own argument list from
//! checked parts: no free text from a screen reaches the command line unchecked, and nothing goes through
//! a shell.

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

    fn args(&self) -> Vec<String> {
        match self {
            Machine::Local => vec![],
            Machine::Remote(name) => vec!["--remote".into(), name.clone()],
        }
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
                    return Err(format!("{flag}: not a plain value"));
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
    LabProposal(String),
    PackLint {
        pack: String,
        repo: PathBuf,
    },
    FleetStatus {
        manifest: PathBuf,
    },
}

/// Limits per kind of answer: a snapshot is small, a history can be large.
const SMALL: usize = 4 * 1024 * 1024;
const LARGE: usize = 64 * 1024 * 1024;

fn repo_args(repo: &Path) -> Result<Vec<String>, String> {
    if !repo.is_absolute() {
        return Err("the repository must be an absolute path".into());
    }
    Ok(vec!["-C".into(), repo.to_string_lossy().into_owned()])
}

fn checked_run(run: &str) -> Result<String, String> {
    if run_id_ok(run) { Ok(run.to_owned()) } else { Err("not a run identifier".into()) }
}

fn name_ok(name: &str) -> Result<String, String> {
    let ok = plain(name) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) && !name.contains("..");
    if ok { Ok(name.to_owned()) } else { Err("not a plain name".into()) }
}

impl Request {
    /// The argument list after the program name.
    pub fn argv(&self) -> Result<Vec<String>, String> {
        match self {
            Request::Operate { machine, action, run, id, params } => self.operate_args(machine, *action, run.as_deref(), id, params),
            Request::LabAnalyze { .. }
            | Request::LabPerf { .. }
            | Request::LabProposals
            | Request::LabProposal(_)
            | Request::PackLint { .. }
            | Request::FleetStatus { .. } => self.lab_argv(),
            Request::Version
            | Request::Schemas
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
            Request::Snapshot(m) => [words(&["engine", "snapshot"]), m.args()].concat(),
            Request::Runs(m, filter) => [filter.args()?, m.args()].concat(),
            Request::RunShow(m, run) => [words(&["runs", "show"]), vec![checked_run(run)?], words(&["--json"]), m.args()].concat(),
            Request::RunExplain(m, run) => [words(&["runs", "explain"]), vec![checked_run(run)?], words(&["--json"]), m.args()].concat(),
            Request::RunLogs { machine, run, tail, follow } => {
                let follow = if *follow { words(&["--follow"]) } else { vec![] };
                [words(&["runs", "logs"]), vec![checked_run(run)?], words(&["--json", "--tail"]), vec![tail.to_string()], follow, machine.args()]
                    .concat()
            }
            _ => return Err("not an engine request".into()),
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
            _ => return Err("not a repository request".into()),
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
            Request::LabProposal(id) => [words(&["lab", "proposals"]), vec![name_ok(id)?], words(&["--json"])].concat(),
            Request::PackLint { pack, repo } => [repo_args(repo)?, words(&["pack", "lint"]), vec![name_ok(pack)?], words(&["--json"])].concat(),
            Request::FleetStatus { manifest } if manifest.is_absolute() => {
                [words(&["fleet", "status", "--json", "--manifest"]), vec![manifest.to_string_lossy().into_owned()]].concat()
            }
            Request::FleetStatus { .. } => return Err("the manifest must be an absolute path".into()),
            _ => return Err("not a lab request".into()),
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
            (true, None) => return Err(format!("{} needs a run", action.as_str())),
            (false, Some(_)) => return Err(format!("{} takes no run", action.as_str())),
            (false, None) => {}
        }
        if !params.is_null() {
            args.extend(["--params".into(), params.to_string()]);
        }
        Ok([args, machine.args()].concat())
    }

    /// Whether the request changes anything: an operation on a queue, or files FORJEN manages in a
    /// repository. Everything else reads (a verification runs commands, but changes nothing it owns).
    pub fn writes(&self) -> bool {
        matches!(self, Request::Operate { .. } | Request::Init { .. } | Request::Rollback { .. })
    }

    /// What it acts on, for the record: a machine or a repository.
    pub fn target(&self) -> String {
        match self {
            Request::Operate { machine, .. } => machine.name().to_owned(),
            Request::Init { repo, .. } | Request::Rollback { repo } | Request::Verify { repo } | Request::Mutate { repo } => {
                repo.display().to_string()
            }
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
            _ => "read",
        }
    }

    pub fn timeout(&self) -> Duration {
        let remote = match self {
            Request::Snapshot(m) | Request::Runs(m, _) | Request::RunShow(m, _) | Request::RunExplain(m, _) => *m != Machine::Local,
            Request::Operate { machine, .. } | Request::RunLogs { machine, .. } => *machine != Machine::Local,
            _ => false,
        };
        match self {
            Request::Verify { .. } | Request::Mutate { .. } => Duration::from_secs(3 * 3600),
            Request::Check { .. } | Request::VerifyStatic { .. } | Request::LabAnalyze { .. } | Request::LabPerf { .. } => Duration::from_secs(300),
            Request::Init { .. } | Request::Rollback { .. } => Duration::from_secs(120),
            Request::FleetStatus { .. } | Request::Doctor { .. } => Duration::from_secs(120),
            _ if remote => Duration::from_secs(30),
            _ => Duration::from_secs(15),
        }
    }

    pub fn max_output(&self) -> usize {
        match self {
            Request::Runs(..) | Request::Check { .. } | Request::VerifyStatic { .. } | Request::Verify { .. } | Request::Mutate { .. } => LARGE,
            Request::LabAnalyze { .. } | Request::LabPerf { .. } => LARGE,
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
        assert!(Request::LabProposal("../x".into()).argv().is_err());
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
        assert!(!Request::Verify { repo: "/r".into() }.writes());
        let init = Request::Init { repo: "/r".into(), mode: AdoptionMode::Local };
        assert!(init.writes());
        assert_eq!(init.argv().unwrap(), ["-C", "/r", "init", "--yes", "--mode", "local"]);
    }
}
