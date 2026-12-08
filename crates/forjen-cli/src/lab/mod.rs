//! `forjen lab`: what the agents of this machine did, read from their own transcripts; what that says
//! about the work and about the skills; and proposals to change the skills, judged, reviewed by a person
//! and published into a pack's source. Nothing here changes a skill an agent is using: a published change
//! reaches the repositories only through `forjen pack add` and `forjen update`, as any other version.
//!
//! Everything is kept in `$FORJEN_HOME/lab/`, on this machine. No model is called and no token spent,
//! except by an extension a person declared, under its own budget.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use forjen_contract::lab::Session;
use forjen_lab::evaluate::suite::Suite;
use forjen_lab::opportunity::SkillInfo;
use forjen_static::safe;

use crate::context;

mod analyze;
mod extend;
mod ingest;
mod proposals;

#[derive(Subcommand)]
pub enum LabCommand {
    /// Read the transcripts of the agents of this machine into sessions: numbers and the shapes of
    /// commands, never prompts, answers or the values in a command.
    Ingest {
        /// Sources to read: claude, codex. Default: both.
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
    },
    /// What the sessions and the runs of this machine say: where time goes, what is repeated, what fails.
    Analyze {
        #[arg(long, default_value_t = 30.0)]
        since_days: f64,
        #[arg(long)]
        json: bool,
    },
    /// Skills of a pack worth creating, changing, merging or retiring, by what the sessions show.
    Opportunities {
        #[arg(long)]
        pack: String,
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
    },
    /// Write an approved proposal into the source directory of its pack, under a new version. Nothing
    /// installed changes.
    Publish {
        id: String,
        #[arg(long)]
        to: PathBuf,
    },
    /// Keep a suite of cases for a skill of a pack, outside every pack.
    Suite {
        file: PathBuf,
        #[arg(long)]
        pack: String,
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
    },
}

pub fn command(command: LabCommand) -> Result<i32, String> {
    match command {
        LabCommand::Ingest { source, since_days, max_files, max_mib, claude_dir, codex_dir, skill_log } => ingest::run(&ingest::Args {
            sources: source.unwrap_or_else(|| vec!["claude".into(), "codex".into()]),
            since_days,
            max_files,
            max_bytes: max_mib * 1024 * 1024,
            claude_dir: claude_dir.unwrap_or_else(|| env_dir("CLAUDE_CONFIG_DIR", ".claude")),
            codex_dir: codex_dir.unwrap_or_else(|| env_dir("CODEX_HOME", ".codex")),
            skill_log,
        }),
        LabCommand::Analyze { since_days, json } => analyze::analyze(since_days, json),
        LabCommand::Opportunities { pack, since_days, json } => analyze::opportunities(&pack, since_days, json),
        LabCommand::Propose { number, from, pack, kind, skill, summary } => match (number, from) {
            (Some(number), None) => proposals::from_opportunity(number),
            (None, Some(dir)) => proposals::from_dir(&dir, &pack.unwrap_or_default(), &kind.unwrap_or_default(), skill.unwrap_or_default(), summary),
            _ => Err("give the number of an opportunity, or --from DIR with --pack, --kind and --skill".into()),
        },
        LabCommand::Proposals { id, json } => proposals::list(id.as_deref(), json),
        LabCommand::Evaluate { id, answers } => proposals::evaluate(&id, answers.as_deref()),
        LabCommand::Review { id, approve, reject: _, reason } => proposals::review(&id, approve, &reason),
        LabCommand::Publish { id, to } => proposals::publish(&id, &to),
        LabCommand::Suite { file, pack } => add_suite(&file, &pack),
        LabCommand::Extend { name, pack, skill, input } => extend::run(&name, &pack, skill.as_deref(), input.as_deref()),
    }
}

fn env_dir(var: &str, under_home: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(under_home))
}

pub(crate) fn dir() -> PathBuf {
    context::home().join("lab")
}

/// Every session kept, by id.
pub(crate) fn sessions() -> BTreeMap<String, Session> {
    let text = std::fs::read_to_string(dir().join("sessions.jsonl")).unwrap_or_default();
    text.lines().filter_map(|line| serde_json::from_str::<Session>(line).ok()).map(|s| (s.id.clone(), s)).collect()
}

pub(crate) fn save_sessions(all: &BTreeMap<String, Session>) -> Result<(), String> {
    let text: String = all.values().filter_map(|s| serde_json::to_string(s).ok()).map(|line| line + "\n").collect();
    crate::materialize::write_atomic(&dir().join("sessions.jsonl"), text.as_bytes())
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

/// Every text file under a directory, by its path inside it.
pub(crate) fn tree(root: &Path) -> BTreeMap<String, String> {
    safe::walk(root, &|_| false).into_iter().filter_map(|path| safe::read_text(root, &path, safe::MAX_FILE_BYTES).map(|text| (path, text))).collect()
}

/// The skills of a pack as the lab knows them.
pub(crate) fn skills_of(pack: &str, files: &BTreeMap<String, String>) -> Vec<SkillInfo> {
    let version =
        files.get("pack.toml").and_then(|t| toml::from_str::<forjen_contract::pack::PackManifest>(t).ok()).map(|m| m.version).unwrap_or_default();
    files
        .iter()
        .filter_map(|(path, text)| {
            let name = path.strip_prefix("skills/")?.strip_suffix("/SKILL.md")?;
            let description = forjen_lab::evaluate::front_matter(text).map(|(_, d)| d).unwrap_or_default();
            Some(SkillInfo { pack: pack.into(), name: name.into(), version: version.clone(), description, text: text.clone() })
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

fn add_suite(file: &Path, pack: &str) -> Result<i32, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let (suite, warnings) = Suite::parse(&text).map_err(|why| format!("{}: {why}", file.display()))?;
    for warning in &warnings {
        println!("warning: {warning}");
    }
    if !crate::pack::local_pack(pack)?.contains_key(&format!("skills/{}/SKILL.md", suite.skill)) {
        return Err(format!("pack {pack} has no skill {:?}", suite.skill));
    }
    if suite.reviewed_by.is_empty() {
        println!("Nobody reviewed these cases (reviewed_by): they judge proposals, but are not handed to an extension.");
    }
    crate::materialize::write_atomic(&suites_dir(pack).join(format!("{}.toml", suite.skill)), text.as_bytes())?;
    println!("Kept {} case(s) for {pack}/{}. Proposals are judged by them from now on.", suite.cases.len(), suite.skill);
    Ok(forjen_contract::exit::PASS)
}
