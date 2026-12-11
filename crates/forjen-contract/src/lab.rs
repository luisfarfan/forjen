//! The continuous improvement lab: what agents did (sessions, normalized from whichever agent recorded
//! them), what can be read from it (insights), and the life of a change to a skill (proposal, evaluation,
//! review, publication).
//!
//! Nothing here holds a prompt, a reply, the content of a file or the arguments of a command: a session
//! is kept as numbers, names and the *shape* of the commands it ran (`cargo test`, `git rebase`), so that
//! a record can be read by more people than the one who worked.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Tokens an agent spent, as the agent reported them.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Tokens {
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    /// Read from a prompt cache: paid at a lower price.
    #[serde(default)]
    pub cache_read: u64,
    /// Written to a prompt cache.
    #[serde(default)]
    pub cache_write: u64,
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    pub fn add(&mut self, other: &Tokens) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }
}

/// One model a session used, and what it spent.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ModelUse {
    pub model: String,
    /// Replies of this model.
    pub turns: u32,
    pub tokens: Tokens,
}

/// What a command was, as far as its shape tells. Never a judgement of its result.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum CommandKind {
    /// Runs a project's verification: tests, a linter, a type check, `forjen verify`.
    Verify,
    Build,
    /// Rewrites history: `git rebase`, `git merge`, `git cherry-pick`.
    Rebase,
    /// Any other version control command.
    Vcs,
    /// Installs dependencies.
    Install,
    /// Creates, enters or removes a working tree.
    Worktree,
    /// Waits on purpose: `sleep`, a poll.
    Wait,
    Other,
}

/// One step of a session, in order. Steps are what the lab reads sequences from.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(tag = "step", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Step {
    /// A command the agent ran in a shell. `shape` is the program and its subcommands, without
    /// arguments; `signals` are what its outcome showed (`oom`, `killed`, `timeout`).
    Command {
        at: f64,
        shape: String,
        kind: CommandKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seconds: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failed: Option<bool>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        signals: Vec<String>,
    },
    /// The agent changed a file (the path is not kept).
    Edit { at: f64 },
    /// The agent invoked a skill.
    Skill {
        at: f64,
        name: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        version: String,
    },
    /// A tool call that ended in an error the agent saw.
    ToolError { at: f64, tool: String },
}

impl Step {
    pub fn at(&self) -> f64 {
        match self {
            Step::Command { at, .. } | Step::Edit { at } | Step::Skill { at, .. } | Step::ToolError { at, .. } => *at,
        }
    }
}

/// Calls of one tool in a session.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ToolStat {
    pub calls: u32,
    pub errors: u32,
    /// Time between the call and its result, summed, where both were recorded.
    pub seconds: f64,
}

/// A skill an agent could use in a session: its name, the digest of its `SKILL.md` (its version, the
/// same wherever it is copied), the pack it came from when FORJEN wrote it, and whether the repository or
/// the user gave it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct SkillRef {
    pub name: String,
    pub digest: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pack: String,
    /// `repo` or `user`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scope: String,
    /// The version of the pack it came from, as the repository's lock records it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
}

/// How a session's available skills are known.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Availability {
    /// Recorded when the session started (FORJEN's session-start hook, or `forjen lab snapshot`): what it
    /// had.
    Observed,
    /// Looked at when the session was read, near its end: what is there now, taken for what it had.
    Inferred,
}

/// The skills an agent could use when a session started, recorded then (`$FORJEN_HOME/lab/inventory/`).
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub schema: u32,
    /// The session, as the lab names it (`claude-code:<id>`).
    pub session: String,
    /// Unix seconds.
    pub at: f64,
    pub available: Vec<SkillRef>,
    /// Where the session started, as it was then: it still says where the session belongs once its working
    /// directory is gone (a worktree removed). Absent in records of FORJEN before 0.12.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

/// The organization and repository of a session, recorded as it starts.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// The organization whose lab recorded it; empty when none was active.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub org: String,
    /// The repository's directory name, the same from each of its worktrees; empty outside every repository.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repo: String,
    /// The repository's identity (`git:<root commit>`), when git could tell.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub identity: String,
}

/// How the lab knows where a session belongs, when not by looking at its working directory as it read it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Placement {
    /// Recorded when the session started (`forjen lab snapshot`).
    Recorded,
    /// Inferred from git once the working directory was gone: the session's branch was created, by its
    /// reflog, in exactly one repository of the organization's fleet, shortly before the session started.
    Reflog,
}

/// How a session ended, as far as its record shows.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// The last turn ended normally.
    Completed,
    /// The person or the agent stopped it in the middle of a turn.
    Interrupted,
    #[default]
    Unknown,
}

/// One agent session, normalized. `id` is unique across sources (`<source>:<the agent's id>`).
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub schema: u32,
    pub id: String,
    /// The collector that read it: `claude-code`, `codex`, or an adapter's name.
    pub source: String,
    /// The agent's own version, when it says.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent_version: String,
    /// Unix seconds of the first and the last record.
    pub started: f64,
    pub ended: f64,
    /// A digest of the name of the machine it ran on: sessions of several machines are told apart without
    /// naming them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub machine: String,
    /// The repository's directory name; never the full path.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repo: String,
    /// A digest of the working directory: worktrees of one repository are told apart without naming them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worktree: String,
    /// A digest of the branch: sessions on one branch are told apart without its name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub branch: String,
    /// A task the session names in a form the adapter knows (a ticket id from the branch), else empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub task: String,
    /// Sessions a subagent ran inside this one.
    #[serde(default)]
    pub subagents: u32,
    #[serde(default)]
    pub models: Vec<ModelUse>,
    #[serde(default)]
    pub tools: BTreeMap<String, ToolStat>,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// Steps beyond the limit of one record were not kept: the counts above still include them.
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub outcome: Outcome,
    /// The skills the agent could use where the session worked, as found when it was read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub available: Vec<SkillRef>,
    /// When `available` was looked at (Unix seconds); absent when nobody looked. Far from the session's
    /// end it says little about what the session had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_at: Option<f64>,
    /// Whether `available` was recorded when the session started or inferred when it was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub availability: Option<Availability>,
    /// The repository's identity (`git:<root commit>`), when known: it survives a rename or a move.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub identity: String,
    /// How `repo` is known when its working directory was not there to look at; absent when it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
}

impl Session {
    pub fn tokens(&self) -> Tokens {
        let mut sum = Tokens::default();
        for model in &self.models {
            sum.add(&model.tokens);
        }
        sum
    }

    pub fn seconds(&self) -> f64 {
        (self.ended - self.started).max(0.0)
    }

    /// The skills invoked, each once, in the order first seen.
    pub fn skills(&self) -> Vec<(&str, &str)> {
        let mut out: Vec<(&str, &str)> = Vec::new();
        for step in &self.steps {
            if let Step::Skill { name, version, .. } = step
                && !out.iter().any(|(n, _)| *n == name.as_str())
            {
                out.push((name, version));
            }
        }
        out
    }
}

/// What the lab knows of an insight: measured, or seen together and nothing more.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Basis {
    /// Counted directly from the records (a wait, a repeated run): a fact about what happened.
    Measured,
    /// Two things seen together. It says where to look, never what caused what.
    Association,
}

/// One thing the records show that is worth a look. An insight never proposes running fewer checks.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Insight {
    /// `queue-wait`, `oom`, `redundant-verification`, `evidence-reuse`, `rebase`, `stall`, `tool-errors`,
    /// `skill-outcome`, `long-command`.
    pub kind: String,
    pub basis: Basis,
    /// What it is about: a command shape, a skill, a check, a repository.
    pub subject: String,
    pub summary: String,
    /// The number the insight is ranked by (seconds lost, occurrences).
    pub measure: f64,
    pub unit: String,
    /// Sessions and runs that show it, at most ten.
    #[serde(default)]
    pub evidence: Vec<String>,
    /// What to look at, in the lab's words. Always within the quality controls.
    pub next: String,
}

/// Totals of a report.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Totals {
    pub sessions: u32,
    pub runs: u32,
    pub seconds: f64,
    pub tokens: Tokens,
    pub commands: u32,
    pub verifications: u32,
    pub tool_errors: u32,
}

/// Use of one model, or one skill at one version, across the sessions read.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// For a skill: the pack it came from, when known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pack: String,
    pub sessions: u32,
    /// Times it was invoked, over those sessions.
    #[serde(default)]
    pub invocations: u32,
    /// Sessions where it was known to be available: a skill available and not invoked is not thereby
    /// useless (it may be read without an invocation, or be needed rarely).
    #[serde(default)]
    pub available: u32,
    /// Of those, the sessions where it was recorded as available when they started; the rest were
    /// inferred when the session was read.
    #[serde(default)]
    pub available_observed: u32,
    pub tokens: Tokens,
    /// Sessions that ended interrupted, or with a failed verification as their last.
    pub troubled: u32,
}

/// `forjen lab analyze --json`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LabReport {
    pub schema: u32,
    pub forjen: String,
    /// Unix seconds of the first and the last record read.
    pub from: f64,
    pub to: f64,
    /// Sessions read per source.
    pub sources: BTreeMap<String, u32>,
    pub totals: Totals,
    pub models: Vec<Usage>,
    pub skills: Vec<Usage>,
    pub insights: Vec<Insight>,
    /// What the report could not see, said rather than guessed.
    #[serde(default)]
    pub not_seen: Vec<String>,
}

/// What a proposal changes about the skills of a pack.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum ProposalKind {
    Create,
    Modify,
    /// Several skills become one.
    Consolidate,
    Retire,
}

/// Where a proposal is in its life. Only a person moves it to `approved`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum ProposalState {
    Draft,
    /// The last evaluation of its exact candidate passed.
    Evaluated,
    Approved,
    Rejected,
    Published,
}

/// An opportunity: what the records suggest about the skills, before anyone writes a candidate.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Opportunity {
    pub kind: ProposalKind,
    /// The skills it is about; for `create`, the name it would take.
    pub skills: Vec<String>,
    pub basis: Basis,
    pub summary: String,
    /// Sessions that support it, and how many.
    pub support: u32,
    #[serde(default)]
    pub evidence: Vec<String>,
}

/// Who wrote something: a person, an agent, the lab itself or an extension.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Author {
    /// `person`, `agent`, `forjen` or `extension`.
    pub kind: String,
    pub name: String,
}

/// A file of a candidate: its path inside the pack and the digest of its bytes.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CandidateFile {
    pub path: String,
    pub sha256: String,
}

/// `proposal.json`: one change to the skills of one pack, kept apart from every active skill until it is
/// published.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub schema: u32,
    pub id: String,
    pub kind: ProposalKind,
    /// The pack whose skills change.
    pub pack: String,
    pub skills: Vec<String>,
    pub summary: String,
    pub opportunity: Option<Opportunity>,
    pub author: Author,
    pub created: String,
    pub state: ProposalState,
    /// The files the change writes into the pack. A retirement has none; it lists `removes`.
    #[serde(default)]
    pub files: Vec<CandidateFile>,
    #[serde(default)]
    pub removes: Vec<String>,
    /// Digest of the whole candidate (files and removals): what is evaluated, reviewed and published.
    pub candidate: String,
    /// Digest of the files of its skills in the pack it was drafted against. Publishing into a pack whose
    /// skills changed since is refused: the change would undo someone else's.
    #[serde(default)]
    pub base: String,
    /// The pack's source directory it was drafted against, when not the pack installed on this machine:
    /// a pack, or a skill, need not be installed to be judged.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// The entries of `pack.toml` the publication writes for its skills: who receives a new skill, the
    /// consumers a consolidation keeps, a retirement. Part of the candidate: reviewed with its files.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries: BTreeMap<String, crate::pack::Distribution>,
    /// Digest of the review as it was written: a review changed afterwards is not the one recorded.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub review: String,
    /// While a publication is under way: the digest of its record as it was written, so that only that
    /// record can be resumed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub publication: String,
}

/// The verdict of an evaluation or of one of its checks: a failure outranks "unable", which outranks a pass.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum EvalVerdict {
    Pass,
    Fail,
    Unable,
}

impl EvalVerdict {
    /// The verdict of several: any failure fails, else anything that could not be judged is unable.
    pub fn of(verdicts: impl IntoIterator<Item = EvalVerdict>) -> EvalVerdict {
        verdicts.into_iter().fold(EvalVerdict::Pass, |worst, v| match (worst, v) {
            (EvalVerdict::Fail, _) | (_, EvalVerdict::Fail) => EvalVerdict::Fail,
            (EvalVerdict::Unable, _) | (_, EvalVerdict::Unable) => EvalVerdict::Unable,
            _ => EvalVerdict::Pass,
        })
    }
}

/// One check of an evaluation.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EvalCheck {
    pub name: String,
    pub verdict: EvalVerdict,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// `evaluation.json`: what the evaluators said about one exact candidate.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Evaluation {
    pub schema: u32,
    pub proposal: String,
    pub candidate: String,
    /// Digest of the suite of cases, and of the evaluator (the binary's version and its rules): an
    /// evaluation of a candidate made by a changed evaluator is another evaluation.
    pub suite: String,
    pub evaluator: String,
    pub at: String,
    /// Digest of every file of the pack the candidate was judged against: budgets, duplicates and routes
    /// depend on the other skills too.
    #[serde(default)]
    pub pack: String,
    /// Digest of the answers to replayed cases it judged (kept beside the proposal); empty without any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub evidence: String,
    /// Digest of the repositories of the fleet that receive the pack (name, identity, tags), which the budget
    /// is counted for; empty when no fleet was found.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fleet: String,
    pub checks: Vec<EvalCheck>,
    /// The paired comparison of baseline and candidate over the replayed cases, when there were any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison: Option<Comparison>,
    /// What the evidence shows, and what this kind of change needs it to show before it is approved.
    #[serde(default)]
    pub level: EvalLevel,
    #[serde(default)]
    pub required: EvalLevel,
    pub verdict: EvalVerdict,
}

/// How much an evaluation shows, each level including the ones before it.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum EvalLevel {
    /// Not even its form holds.
    #[default]
    None,
    /// It is well formed, in scope, within budget and hides nothing: no case judged its behaviour.
    Structural,
    /// Cases of its skills were judged and none got worse, nor did any case of the other skills.
    NoRegression,
    /// Besides, it does better: more cases hold than before, or replayed answers score higher with an
    /// interval above zero and a sign test under 0.05.
    Improvement,
}

impl EvalLevel {
    pub fn name(self) -> &'static str {
        match self {
            EvalLevel::None => "none",
            EvalLevel::Structural => "structural",
            EvalLevel::NoRegression => "no-regression",
            EvalLevel::Improvement => "improvement",
        }
    }
}

/// Each replayed case scored with the baseline and with the candidate. Descriptive: the interval is a
/// percentile bootstrap with a fixed seed and nothing corrects for many comparisons.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    pub cases: u32,
    pub baseline: f64,
    pub candidate: f64,
    pub delta: f64,
    /// 95% interval of the mean difference.
    pub low: f64,
    pub high: f64,
    pub better: u32,
    pub worse: u32,
    /// Two-sided exact sign test over the cases that changed.
    pub sign_p: f64,
}

/// A person's decision on a proposal.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Decision {
    Approve,
    Reject,
}

/// `review.json`: who decided, on which candidate and with which evaluation in front of them.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub schema: u32,
    pub proposal: String,
    pub candidate: String,
    /// Digest of the evaluation the reviewer saw.
    pub evaluation: String,
    /// What that evaluation showed.
    #[serde(default)]
    pub level: EvalLevel,
    pub decision: Decision,
    pub reviewer: String,
    /// How the reviewer was known to be a person: at a terminal of their own, or by the fingerprint of
    /// the evaluation they pinned where the command runs.
    #[serde(default)]
    pub how: String,
    pub at: String,
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_counts_each_skill_once_in_order() {
        let session = Session {
            steps: vec![
                Step::Skill { at: 1.0, name: "b".into(), version: "1".into() },
                Step::Edit { at: 2.0 },
                Step::Skill { at: 3.0, name: "a".into(), version: String::new() },
                Step::Skill { at: 4.0, name: "b".into(), version: "1".into() },
            ],
            ..Session::default()
        };
        assert_eq!(session.skills(), [("b", "1"), ("a", "")]);
    }

    #[test]
    fn tokens_add_up_across_models() {
        let model = |input| ModelUse { model: "m".into(), turns: 1, tokens: Tokens { input, output: 1, cache_read: 2, cache_write: 3 } };
        let session = Session { models: vec![model(10), model(5)], ..Session::default() };
        assert_eq!(session.tokens().total(), 10 + 5 + 2 * 6);
    }

    #[test]
    fn a_failure_outranks_unable_which_outranks_a_pass() {
        use EvalVerdict::*;
        assert_eq!(EvalVerdict::of([Pass, Unable, Pass]), Unable);
        assert_eq!(EvalVerdict::of([Unable, Fail]), Fail);
        assert_eq!(EvalVerdict::of([]), Pass);
    }

    #[test]
    fn a_step_says_its_kind_in_the_record() {
        let text = serde_json::to_string(&Step::ToolError { at: 1.5, tool: "Bash".into() }).unwrap();
        assert_eq!(text, r#"{"step":"tool-error","at":1.5,"tool":"Bash"}"#);
    }
}

/// `forjen lab opportunities --json`, and what `forjen lab propose` reads back: the opportunities found
/// for one pack.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OpportunityList {
    #[serde(default = "crate::schema_version")]
    pub schema: u32,
    pub pack: String,
    pub opportunities: Vec<Opportunity>,
}

/// `forjen lab proposals --json`: the proposals kept here, oldest first.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProposalList {
    pub schema: u32,
    pub proposals: Vec<Proposal>,
}
