//! `forjen lab`: what the agents of this machine did, read from their own transcripts; what that says
//! about the work and about the skills; and proposals to change the skills, judged, reviewed by a person
//! and published into a pack's source. Nothing here changes a skill an agent is using: a published change
//! reaches the repositories only through `forjen pack add` and `forjen update`, as any other version.
//!
//! Everything is kept in `$FORJEN_HOME/lab/`, on this machine. No model is called and no token spent,
//! except by an extension a person declared, under its own budget.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use forjen_contract::exit;
use forjen_contract::lab::Session;
use forjen_engine::redact::Redactor;
use forjen_lab::evaluate::suite::Suite;
use forjen_lab::opportunity::SkillInfo;
use forjen_static::safe;

use crate::context;

mod analyze;
pub(crate) mod available;
mod extend;
mod flow;
mod ingest;
mod live;
mod perf;
mod proposals;

/// Who receives a skill a proposal creates. Nobody by default: a new skill reaches the repositories a
/// person names, never every repository.
#[derive(Args, Default)]
pub struct Give {
    /// Repository names or tags that receive the new skill.
    #[arg(long, value_delimiter = ',')]
    consumers: Vec<String>,
    /// Tags a receiving repository must have.
    #[arg(long, value_delimiter = ',')]
    requires: Vec<String>,
    /// Tags a receiving repository must not have.
    #[arg(long, value_delimiter = ',')]
    excludes: Vec<String>,
    /// The agents it is written for (claude, codex); default every agent of a profile.
    #[arg(long, value_delimiter = ',')]
    agents: Vec<String>,
    /// Who answers for it.
    #[arg(long, default_value = "")]
    owner: String,
    /// Publish it kept in the pack but not distributed (`under-review`), for a person to activate.
    #[arg(long)]
    staged: bool,
}

impl Give {
    fn distribution(self) -> Option<forjen_contract::pack::Distribution> {
        use forjen_contract::pack::{Distribution, Status};
        (!self.consumers.is_empty()).then(|| Distribution {
            status: if self.staged { Status::UnderReview } else { Status::Active },
            consumers: self.consumers,
            requires: self.requires,
            excludes: self.excludes,
            agents: self.agents,
            owner: self.owner,
            origin: "engineering".into(),
            ..Distribution::default()
        })
    }
}

#[derive(Subcommand)]
pub enum LabCommand {
    /// Read the transcripts of the agents of this machine into sessions: numbers and the shapes of
    /// commands, never prompts, answers or the values in a command.
    Ingest {
        /// Sources to read: claude, codex, rein. Default: claude and codex.
        #[arg(long, value_delimiter = ',')]
        source: Option<Vec<String>>,
        /// Only files changed in the last days.
        #[arg(long, default_value_t = 30.0)]
        since_days: f64,
        /// At most this many files per run, the newest first.
        #[arg(long, default_value_t = 2000)]
        max_files: usize,
        /// At most this many MiB read per run.
        #[arg(long, default_value_t = 512)]
        max_mib: u64,
        /// Claude Code's directory (default: $CLAUDE_CONFIG_DIR or ~/.claude).
        #[arg(long)]
        claude_dir: Option<PathBuf>,
        /// Codex's directory (default: $CODEX_HOME or ~/.codex).
        #[arg(long)]
        codex_dir: Option<PathBuf>,
        /// A log of skill uses, one JSON object per line (`ts`, `skill`, `session`, `repo`, `via`).
        #[arg(long)]
        skill_log: Option<PathBuf>,
        /// Sessions that ended longer ago than this are no longer kept.
        #[arg(long, default_value_t = 180.0)]
        keep_days: f64,
        /// With `--source rein`: a repository holding plans (`.rein/ship/`), repeatable.
        #[arg(long)]
        rein_root: Vec<PathBuf>,
        /// With `--source rein`: the log of `rein gate` (default: $REIN_GATE_LOG_DIR or
        /// ~/.claude/rein/verify/log).
        #[arg(long)]
        rein_log_dir: Option<PathBuf>,
        /// Read again every transcript in the window, those an earlier run took for processed included: a
        /// session it left out may be placed now. Sessions already kept are not duplicated.
        #[arg(long)]
        recover: bool,
    },
    /// How verification is spent from a plan to an integrated change: each check's executions, why they
    /// ran, what they took, which proved again what was proven; each change traced by identifiers.
    Flow {
        #[arg(long, default_value_t = 30.0)]
        since_days: f64,
        /// Estimate N changes at once in each repository: as recorded, and certifying the integrated
        /// candidate once.
        #[arg(long)]
        parallel: Option<u32>,
        #[arg(long)]
        json: bool,
    },
    /// What is being developed now in some repositories: the sessions of Claude Code and Codex and the
    /// agents they started, working trees, candidates, verifications, and how far each change has been
    /// integrated and delivered. Read from the records each tool keeps anyway; with `--follow`, as it happens.
    Live(live::Given),
    /// Keep what a provider said of pull requests, releases, deployments and served revisions, for `lab
    /// live`: one `delivery-observation` per line. FORJEN asks no provider: whoever does writes the lines.
    Observe {
        /// A file, or `-` for what is piped in.
        #[arg(default_value = "-")]
        file: String,
    },
    /// Delivery measured from a repository's history: lead time, throughput, releases, reverts, and what
    /// verification and agents spent per change. A measure without evidence is absent, with its reason.
    Velocity {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// The branch changes land on (default: the integration branch).
        #[arg(long)]
        branch: Option<String>,
        #[arg(long, default_value_t = 30.0)]
        since_days: f64,
        /// Tags that mark a release (`v*`); without it, deployment frequency is absent.
        #[arg(long)]
        release_tags: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// What the sessions and the runs of this machine say: where time goes, what is repeated, what fails.
    Analyze {
        #[arg(long, default_value_t = 30.0)]
        since_days: f64,
        #[arg(long)]
        json: bool,
    },
    /// How the work uses the machines: runs and sessions by machine, repository, worktree, requester,
    /// namespace and check, and the critical paths. It observes; it changes nothing.
    Perf {
        #[arg(long, default_value_t = 30.0)]
        since_days: f64,
        #[arg(long)]
        json: bool,
    },
    /// Read an experiment written down before (TOML): two sides of runs compared by one measure. Too few
    /// runs is said, and exits 126.
    Experiment {
        file: PathBuf,
        #[arg(long, default_value_t = 90.0)]
        since_days: f64,
        #[arg(long)]
        json: bool,
    },
    /// Every experiment of a directory (`*.toml`, as `lab experiment` reads one), worked or not, with
    /// where each stands (`[record]` in its file): what was tried, so it is not tried again without new
    /// evidence. Exit 126 when a file could not be read as an experiment.
    Experiments {
        dir: PathBuf,
        #[arg(long, default_value_t = 90.0)]
        since_days: f64,
        #[arg(long)]
        json: bool,
    },
    /// Where verification time goes, by repository and check, ranked: time run, time waited, failures,
    /// failures of code that also passed, proofs made again. Facts from the runs, with the runs behind
    /// each; what a fix would cost is not measured. With `--experiments DIR`, what was already tried.
    Bottlenecks {
        #[arg(long, default_value_t = 30.0)]
        since_days: f64,
        /// A directory of experiments (`lab experiments`): each bottleneck lists those that answer it.
        #[arg(long)]
        experiments: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Record what an agent can use as a session starts, from the JSON a session-start hook is given on
    /// stdin (`session_id`, `cwd`). FORJEN's own session-start hook does it already; this is for a hook of
    /// your own. Only where the lab is in use; never fails.
    Snapshot {
        /// `claude` or `codex`.
        #[arg(long, default_value = "claude")]
        agent: String,
    },
    /// The sessions kept here, to read on another machine (`forjen lab import`). Runs travel with
    /// `forjen runs export`.
    Export {
        #[arg(long, default_value_t = 90.0)]
        since_days: f64,
        #[arg(long)]
        out: Option<PathBuf>,
        /// Only the sessions of this repository (its directory name, exactly); repeatable. Sessions that
        /// name no repository are left out when any is given.
        #[arg(long = "repo")]
        repos: Vec<String>,
    },
    /// Another machine's sessions, merged; importing twice adds nothing.
    Import { file: PathBuf },
    /// Skills of a pack worth creating, changing, merging or retiring, by what the sessions show.
    Opportunities {
        #[arg(long)]
        pack: String,
        /// The pack's source directory, when it is not installed here.
        #[arg(long)]
        source: Option<PathBuf>,
        #[arg(long, default_value_t = 90.0)]
        since_days: f64,
        #[arg(long)]
        json: bool,
    },
    /// Draft a proposal from an opportunity (its number in the last list), or take one written by hand
    /// (`--from DIR` holding `skills/<name>/…`).
    Propose {
        /// The number of the opportunity, from `forjen lab opportunities`.
        number: Option<usize>,
        #[arg(long, requires_all = ["kind", "skill", "pack"])]
        from: Option<PathBuf>,
        #[arg(long)]
        pack: Option<String>,
        /// create, modify, consolidate or retire.
        #[arg(long)]
        kind: Option<String>,
        #[arg(long, value_delimiter = ',')]
        skill: Option<Vec<String>>,
        #[arg(long)]
        summary: Option<String>,
        /// Draft it against the pack's source directory instead of the pack installed here.
        #[arg(long)]
        source: Option<PathBuf>,
        /// The opportunity as `lab opportunities --json` printed it: drafted only if entry NUMBER of the
        /// last list is still that one (a later list may have renumbered them).
        #[arg(long, requires = "number", conflicts_with = "from")]
        expect: Option<String>,
        #[command(flatten)]
        give: Give,
    },
    /// The proposals, or one of them.
    Proposals {
        id: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Judge a proposal by the suites of its pack: its form, its cases, and the answers replayed with
    /// the skill as it is and as proposed (`--answers DIR`, `baseline/` and `candidate/`).
    Evaluate {
        id: String,
        #[arg(long)]
        answers: Option<PathBuf>,
    },
    /// A person's decision on an evaluated proposal. An agent cannot review, nor can the author.
    Review {
        id: String,
        #[arg(long, conflicts_with = "reject", required_unless_present = "reject")]
        approve: bool,
        #[arg(long)]
        reject: bool,
        #[arg(long)]
        reason: String,
        /// Without a terminal: the fingerprint of the evaluation a person read, pinned where this runs.
        #[arg(long)]
        fingerprint: Option<String>,
    },
    /// Write an approved proposal into the source directory of its pack, under a new version. Nothing
    /// installed changes.
    Publish {
        id: String,
        /// The pack's source directory; default the one the proposal was drafted against.
        #[arg(long)]
        to: Option<PathBuf>,
    },
    /// Keep a suite of cases for a skill of a pack, outside every pack.
    Suite {
        file: PathBuf,
        #[arg(long)]
        pack: String,
        /// The pack's source directory, when it is not installed here.
        #[arg(long)]
        source: Option<PathBuf>,
        /// For a skill a proposal would create: the pack does not have it yet.
        #[arg(long)]
        new: bool,
    },
    /// Run an extension declared in `$FORJEN_HOME/lab/extensions.toml` (SkillOpt-Sleep, SkillLens), under
    /// the engine, its timeout and its budget; what it proposes becomes proposals.
    Extend {
        name: String,
        #[arg(long)]
        pack: String,
        /// The skill to work on (stage `modify`).
        #[arg(long)]
        skill: Option<String>,
        /// What the extension reads (stage `create`/`consolidate`): a directory of its input.
        #[arg(long)]
        input: Option<PathBuf>,
        /// Who receives the skills it proposes to create.
        #[command(flatten)]
        give: Give,
        /// Go on with a run that waits for answers (SkillOpt-Sleep's `handoff`): the directory it named.
        #[arg(long)]
        resume: Option<PathBuf>,
    },
}

pub fn command(command: LabCommand) -> Result<i32, String> {
    match command {
        ingest @ LabCommand::Ingest { .. } => ingest_sources(ingest),
        LabCommand::Flow { since_days, parallel, json } => flow::flow(since_days, parallel, json),
        LabCommand::Live(given) => live::command(given),
        LabCommand::Velocity { dir, branch, since_days, release_tags, json } => {
            flow::velocity(&flow::VelocityArgs { dir, branch, since_days, release_tags, json })
        }
        LabCommand::Analyze { since_days, json } => analyze::analyze(since_days, json),
        LabCommand::Export { since_days, out, repos } => perf::export(since_days, &repos, out.as_deref()),
        LabCommand::Snapshot { agent } => snapshot(&agent),
        LabCommand::Observe { file } => live::observe(&file),
        LabCommand::Import { file } => perf::import(&file),
        LabCommand::Opportunities { pack, source, since_days, json } => analyze::opportunities(&pack, source.as_deref(), since_days, json),
        other => measured(other),
    }
}

/// What was measured of sessions and runs, and the experiments that compare it.
fn measured(asked: LabCommand) -> Result<i32, String> {
    match asked {
        LabCommand::Perf { since_days, json } => perf::report(since_days, json),
        LabCommand::Experiment { file, since_days, json } => perf::experiment(&file, since_days, json),
        LabCommand::Experiments { dir, since_days, json } => perf::experiments(&dir, since_days, json),
        LabCommand::Bottlenecks { since_days, experiments, json } => perf::bottlenecks(since_days, experiments.as_deref(), json),
        change => life(change),
    }
}

/// `lab snapshot`: what a session can use, from what its agent gives a session-start hook. Never fails.
fn snapshot(agent: &str) -> Result<i32, String> {
    use std::io::Read;
    let mut input = String::new();
    let _ = std::io::stdin().take(1024 * 1024).read_to_string(&mut input);
    let payload = serde_json::from_str(&input).unwrap_or_default();
    if let Some(file) = available::record(agent, &payload, &available::homes()) {
        eprintln!("forjen: recorded what the session can use ({})", file.display());
    }
    Ok(exit::PASS)
}

/// `lab ingest`: the agents' transcripts, and a planner's records when `rein` is among the sources.
fn ingest_sources(asked: LabCommand) -> Result<i32, String> {
    let LabCommand::Ingest { source, since_days, max_files, max_mib, claude_dir, codex_dir, skill_log, keep_days, rein_root, rein_log_dir, recover } =
        asked
    else {
        return Err("not lab ingest".into());
    };
    let sources = source.unwrap_or_else(|| vec!["claude".into(), "codex".into()]);
    let claude_dir = claude_dir.unwrap_or_else(|| env_dir("CLAUDE_CONFIG_DIR", ".claude"));
    let mut code = exit::PASS;
    if sources.iter().any(|s| s != "rein") || skill_log.is_some() {
        code = ingest::run(&ingest::Args {
            sources: sources.clone(),
            since_days,
            max_files,
            max_bytes: max_mib * 1024 * 1024,
            claude_dir: claude_dir.clone(),
            codex_dir: codex_dir.unwrap_or_else(|| env_dir("CODEX_HOME", ".codex")),
            skill_log,
            keep_days,
            recover,
        })?;
    }
    if sources.iter().any(|s| s == "rein") {
        let found = flow::Sources { roots: rein_root, log_dir: rein_log_dir.unwrap_or_else(|| flow::default_log_dir(&claude_dir)) };
        let budget = flow::Budget { since_days, max_files, max_bytes: max_mib * 1024 * 1024, keep_days };
        code = code.max(flow::ingest(&found, &budget)?);
    }
    Ok(code)
}

/// The commands of a proposal's life: proposed, judged, reviewed, published; and what feeds them.
fn life(asked: LabCommand) -> Result<i32, String> {
    match asked {
        LabCommand::Propose { number, from, pack, kind, skill, summary, source, expect, give } => {
            let origin = proposals::Origin { pack: pack.unwrap_or_default(), source, given: give.distribution() };
            match (number, from) {
                (Some(number), None) => proposals::from_opportunity(number, origin, expect.as_deref()),
                (None, Some(dir)) => proposals::from_dir(&dir, &kind.unwrap_or_default(), skill.unwrap_or_default(), summary, origin),
                _ => Err("give the number of an opportunity, or --from DIR with --pack, --kind and --skill".into()),
            }
        }
        LabCommand::Proposals { id, json } => proposals::list(id.as_deref(), json),
        LabCommand::Evaluate { id, answers } => proposals::evaluate(&id, answers.as_deref()),
        LabCommand::Review { id, approve, reject: _, reason, fingerprint } => proposals::review(&id, approve, &reason, fingerprint.as_deref()),
        LabCommand::Publish { id, to } => proposals::publish(&id, to.as_deref()),
        LabCommand::Suite { file, pack, source, new } => add_suite(&file, &pack, source.as_deref(), new),
        LabCommand::Extend { name, pack, skill, input, give, resume } => {
            extend::run(&name, &pack, skill.as_deref(), input.as_deref(), give.distribution(), resume.as_deref())
        }
        // Every other command is read by `command`, which hands only these on.
        _ => Err("not a command of a proposal's life".into()),
    }
}

fn env_dir(var: &str, under_home: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(under_home))
}

pub(crate) fn dir() -> PathBuf {
    context::home().join("lab")
}

/// The organization's harness root: the nearest directory above the current one whose `harness.toml` names
/// the active organization (any organization when none is active). Where its fleet is, and so which
/// repositories are the organization's: run the lab from there. None when there is no such directory.
pub(crate) fn harness_root() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    let active = context::organization();
    cwd.ancestors()
        .find(|dir| context::harness_manifest(dir).ok().flatten().is_some_and(|m| active.is_none_or(|org| m.org == org)))
        .map(Path::to_path_buf)
}

/// Every session kept, by id. What an older FORJEN kept of a command and is no longer kept is left out here,
/// so that nothing shows it and the next `ingest` or `import` writes the file without it.
pub(crate) fn sessions() -> BTreeMap<String, Session> {
    let text = std::fs::read_to_string(dir().join("sessions.jsonl")).unwrap_or_default();
    text.lines().filter_map(|line| serde_json::from_str::<Session>(line).ok()).map(|s| (s.id.clone(), forjen_lab::collect::cleaned(s))).collect()
}

/// The one redaction of the lab: the engine's patterns, and the values of the environment that are
/// secrets. Everything the lab keeps or shows from outside (transcripts, a skill log, what an extension
/// wrote or printed, a proposal's files) passes through it.
pub(crate) fn redactor() -> Redactor {
    Redactor::new(&[], std::env::vars())
}

/// A value as it will be kept, redacted; none when redaction would break it.
pub(crate) fn clean<T: serde::Serialize + serde::de::DeserializeOwned>(value: T, redactor: &mut Redactor) -> Option<T> {
    let text = serde_json::to_string(&value).ok()?;
    let clean = redactor.line(0, &text);
    if clean == text { Some(value) } else { serde_json::from_str(&clean).ok() }
}

/// The sessions kept, written whole. Each came in through the redaction (`clean`) where it entered:
/// a transcript, the skill log, another machine's export; nothing kept is redacted again, so a session
/// kept once is never lost to a later environment.
pub(crate) fn save_sessions(all: &BTreeMap<String, Session>) -> Result<(), String> {
    let text: String = all.values().filter_map(|s| serde_json::to_string(s).ok()).map(|line| line + "\n").collect();
    crate::materialize::write_atomic(&dir().join("sessions.jsonl"), text.as_bytes())
}

/// The lab's turn: what reads the sessions, changes them and writes them back (ingest, import) waits for
/// the other, so that neither loses what the other added.
pub(crate) fn turn() -> Result<std::fs::File, String> {
    std::fs::create_dir_all(dir()).map_err(|e| format!("{}: {e}", dir().display()))?;
    crate::harness::exclusive(&dir().join(".lock"), "changing the lab's sessions")
}

/// The sessions that started within the last days.
pub(crate) fn recent(since_days: f64) -> Vec<Session> {
    let since = forjen_engine::sys::now() - since_days * 86_400.0;
    sessions().into_values().filter(|s| s.started >= since).collect()
}

pub(crate) fn write_json(path: &Path, value: &impl serde::Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())? + "\n";
    crate::materialize::write_atomic(path, text.as_bytes())
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Every file under a directory a pack may hold (text, a declared script, a skill's image), by its path
/// inside it, in the form a pack keeps it.
pub(crate) fn tree(root: &Path) -> BTreeMap<String, String> {
    let fits = |path: &str| std::fs::metadata(root.join(path)).is_ok_and(|m| m.len() <= safe::MAX_FILE_BYTES);
    safe::walk(root, &|_| false)
        .into_iter()
        .filter(|path| fits(path))
        .filter_map(|path| crate::pack::content::read(&root.join(&path), &path).ok().map(|text| (path, text)))
        .collect()
}

/// The skills of a pack as the lab knows them.
pub(crate) fn skills_of(pack: &str, files: &BTreeMap<String, String>) -> Vec<SkillInfo> {
    let manifest = files.get("pack.toml").and_then(|t| toml::from_str::<forjen_contract::pack::PackManifest>(t).ok());
    let version = manifest.as_ref().map(|m| m.version.clone()).unwrap_or_default();
    let entry = |name: &str| manifest.as_ref().and_then(|m| m.skills.get(name)).cloned().unwrap_or_default();
    files
        .iter()
        .filter_map(|(path, text)| {
            let name = path.strip_prefix("skills/")?.strip_suffix("/SKILL.md")?;
            let description = forjen_lab::evaluate::front_matter(text).map(|(_, d)| d).unwrap_or_default();
            let critical = entry(name).critical;
            Some(SkillInfo { pack: pack.into(), name: name.into(), version: version.clone(), description, text: text.clone(), critical })
        })
        .collect()
}

fn suites_dir(pack: &str) -> PathBuf {
    dir().join("suites").join(pack)
}

/// The suites kept for a pack, and the digest of their texts: an evaluation names the cases it used.
pub(crate) fn suites(pack: &str) -> Result<(Vec<Suite>, String), String> {
    let texts = tree(&suites_dir(pack));
    let mut out = Vec::new();
    for (path, text) in texts.iter().filter(|(p, _)| p.ends_with(".toml")) {
        let (suite, _) = Suite::parse(text).map_err(|why| format!("suite {path}: {why}"))?;
        out.push(suite);
    }
    let digest = forjen_lab::proposal::digest(&texts, &[]);
    Ok((out, digest))
}

fn add_suite(file: &Path, pack: &str, source: Option<&Path>, new: bool) -> Result<i32, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let (suite, warnings) = Suite::parse(&text).map_err(|why| format!("{}: {why}", file.display()))?;
    for warning in &warnings {
        println!("warning: {warning}");
    }
    let files = match source {
        Some(dir) => crate::pack::source::read(dir)?,
        None => crate::pack::local_pack(pack)?,
    };
    let has = files.contains_key(&format!("skills/{}/SKILL.md", suite.skill));
    if has == new {
        return Err(if new {
            format!("pack {pack} already has a skill {:?}: its cases are kept without --new", suite.skill)
        } else {
            format!("pack {pack} has no skill {:?} (for a skill a proposal would create, pass --new)", suite.skill)
        });
    }
    if suite.reviewed_by.is_empty() {
        println!("Nobody reviewed these cases (reviewed_by): they judge proposals, but are not handed to an extension.");
    }
    crate::materialize::write_atomic(&suites_dir(pack).join(format!("{}.toml", suite.skill)), text.as_bytes())?;
    println!("Kept {} case(s) for {pack}/{}. Proposals are judged by them from now on.", suite.cases.len(), suite.skill);
    Ok(forjen_contract::exit::PASS)
}
