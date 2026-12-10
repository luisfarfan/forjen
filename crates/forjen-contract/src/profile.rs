//! The project profile (`forjen.toml`): the single place where a repository declares its sources, limits,
//! checks, protected settings, boundaries and exceptions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `metric → limit` for one kind of code (`source` or `test`).
pub type Limits = BTreeMap<String, f64>;
/// `kind → limits` for one language.
pub type LangLimits = BTreeMap<String, Limits>;

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub schema: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub project: Project,
    #[serde(default)]
    pub harness: Harness,
    #[serde(default, skip_serializing_if = "is_default")]
    pub sources: Sources,
    /// Overrides of the language defaults: `limits.<lang>.<source|test>.<metric>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub limits: BTreeMap<String, LangLimits>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, Rule>,
    /// Where the coverage reports are, when `--coverage` is not given.
    #[serde(default, skip_serializing_if = "is_default")]
    pub coverage: CoverageFiles,
    #[serde(default, rename = "check", skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<CheckDecl>,
    /// Linters whose findings are ratcheted: only the new ones block.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<FindingsSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<Protected>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundaries: Option<Boundaries>,
    #[serde(default, rename = "exception", skip_serializing_if = "Vec::is_empty")]
    pub exceptions: Vec<Exception>,
    #[serde(default, rename = "policy_change", skip_serializing_if = "Vec::is_empty")]
    pub policy_changes: Vec<PolicyChange>,
    /// Critical functions whose tests must kill the mutants of their code (`forjen mutate`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation: Option<Mutation>,
    /// Other tools this harness needs, by command name (`[tools.<name>]`): checked by `forjen doctor` and
    /// `forjen tools check`, never installed or updated by FORJEN.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tools: BTreeMap<String, crate::lifecycle::ToolRequirement>,
}

impl Profile {
    /// Parses a profile; unknown keys are errors, never silently ignored.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let profile: Profile = toml::from_str(text).map_err(|e| e.to_string())?;
        crate::check_schema("profile", profile.schema)?;
        profile.validate()?;
        Ok(profile)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("a profile always serializes")
    }

    fn validate(&self) -> Result<(), String> {
        if let Some(org) = &self.harness.org {
            crate::harness::check_org("[harness] org", org)?;
        }
        let mut seen = std::collections::BTreeSet::new();
        for check in &self.checks {
            if check.id.is_empty() || !check.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err(format!("check id {:?} must be [A-Za-z0-9_-]+", check.id));
            }
            if !seen.insert(&check.id) {
                return Err(format!("check id {:?} is declared twice", check.id));
            }
            if check.run.trim().is_empty() {
                return Err(format!("check {:?} has an empty command", check.id));
            }
        }
        for exc in &self.exceptions {
            exc.validate()?;
        }
        crate::lifecycle::validate_tools(&self.tools)?;
        self.mutation.as_ref().map_or(Ok(()), Mutation::validate)
    }

    pub fn rule(&self, name: &str) -> Rule {
        self.rules.get(name).cloned().unwrap_or_default()
    }
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Project {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Branch whose tip (through the merge-base) is the base of a change. Detected when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub integration_branch: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Managed files are committed: they travel with clones, worktrees and CI.
    #[default]
    Versioned,
    /// Managed files are kept out of version control (`.git/info/exclude`), for adopters whose team does
    /// not use FORJEN and for organizations that change their harness often.
    Local,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Harness {
    #[serde(default)]
    pub mode: Mode,
    #[serde(default = "default_agents")]
    pub agents: Vec<String>,
    #[serde(default = "default_packs")]
    pub packs: Vec<String>,
    /// Install the agents' hooks (a reminder when a session starts, a quality check when a turn ends).
    #[serde(default = "yes")]
    pub hooks: bool,
    /// What this repository is (`backend`, `angular`): the skills and rules of the packs are chosen by it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The organization this repository belongs to (`[a-z0-9-]{1,40}`): its packs, approvals and lab data
    /// live under that organization's namespace. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
}

impl Default for Harness {
    fn default() -> Self {
        Harness { mode: Mode::default(), agents: default_agents(), packs: default_packs(), hooks: true, tags: Vec::new(), org: None }
    }
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn default_agents() -> Vec<String> {
    vec!["claude".into(), "codex".into()]
}

fn default_packs() -> Vec<String> {
    vec!["core".into()]
}

/// The coverage reports of a project, relative to the repository root. The flags of `forjen verify`
/// take precedence.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CoverageFiles {
    /// The report of the head: coverage.py JSON or LCOV.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub report: String,
    /// The report the base's own run produced, to ratchet coverage that fell.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base_report: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    /// Globs of the measured code. Empty means every file of a known language.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    /// Globs of test code, judged with the `test` limits. Empty means the language defaults.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<String>,
    /// Globs of generated code, left out of the limits. Marking measured code as generated is a scope escape.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// A rule that does not block still reports: used while a rule is being calibrated.
    #[serde(default = "yes")]
    pub blocking: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_lines: Option<u32>,
    /// The lowest share a rule about shares accepts (`diff-coverage`), from 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    /// The most a rule about a size accepts (`session-load`: bytes). Such a rule judges nothing until
    /// the profile gives it one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tests: Option<bool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

impl Default for Rule {
    fn default() -> Self {
        Rule { enabled: true, blocking: true, min_lines: None, min: None, max: None, tests: None, why: String::new() }
    }
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum CheckKind {
    Build,
    Format,
    Lint,
    Types,
    Test,
    Security,
    Custom,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExecClass {
    #[default]
    Light,
    Heavy,
}

/// A command of the project that verifies something.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CheckDecl {
    pub id: String,
    pub kind: CheckKind,
    /// The command line, run through `sh -c` in `cwd`.
    pub run: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    /// A required check blocks; it must be `effective` to do so.
    #[serde(default = "yes")]
    pub required: bool,
    #[serde(default)]
    pub class: ExecClass,
    /// The resource profile of the machine's engine this command runs under (`test-suite`, `build`,
    /// `compile`, `container`, or one the machine defines). Empty: `heavy` or `light`, by `class`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub resources: String,
    /// Globs whose changes make this check relevant and whose contents key its evidence. Empty: whole repo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    /// Only deterministic checks have their passing evidence reused.
    #[serde(default = "yes")]
    pub deterministic: bool,
    /// Environment variable names whose values are part of the evidence key (never stored in clear).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<Signature>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canary: Option<Canary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quarantine: Option<Quarantine>,
    /// A person accepts that this command is judged by its exit code alone, and says why. Without it,
    /// and without a signature or a canary, a pass proves nothing and counts as insufficient evidence.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub accept_exit_code: String,
    /// Where the proposal came from (`pack:python`, `script:package.json#test`, `ci:.github/workflows/ci.yml`,
    /// `agent:<url>`). Informative.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

/// How FORJEN recognizes that the command did its work: a count greater than zero in its output.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Signature {
    /// Regular expression with one capture group holding a number (tests run, files checked).
    pub pattern: String,
    #[serde(default = "one")]
    pub min: u64,
}

fn one() -> u64 {
    1
}

/// A sentinel that must make the command fail: the proof that the command can fail when it should.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Canary {
    /// Repository-relative path of the sentinel file, written only in a disposable copy.
    pub path: String,
    pub content: String,
    /// Text the failing output must contain (normally the sentinel's name).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub expect: String,
}

/// A check that is known to fail and is kept visible instead of blocking, until `expires`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Quarantine {
    pub reason: String,
    pub owner: String,
    pub expires: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum FindingsFormat {
    #[default]
    Sarif,
    EslintJson,
    CargoJson,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FindingsBase {
    /// A finding is new when it sits on a line the change wrote. No second run; a finding the change
    /// causes on a line it did not write is not attributed.
    #[default]
    Lines,
    /// The tool also runs on the base, in a disposable checkout: exact, and it needs the tool to work
    /// there without the working tree's installed dependencies.
    Run,
}

/// A linter that reports findings in a known format.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FindingsSource {
    /// Name used in rule ids (`ruff:F401`) and in exceptions.
    pub tool: String,
    /// Command that prints the report on standard output. Its exit status is ignored: linters exit
    /// non-zero when they find something.
    pub run: String,
    #[serde(default)]
    pub format: FindingsFormat,
    #[serde(default)]
    pub base: FindingsBase,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    #[serde(default = "yes")]
    pub blocking: bool,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Direction {
    /// The captured number may not go down.
    Min,
    /// The captured number may not go up.
    Max,
    /// The pattern must keep matching.
    Present,
    /// The pattern may not start matching.
    Absent,
    /// The step of a pipeline or hook file that the pattern hits keeps its text, apart from a pinned
    /// revision; neither it nor its job becomes optional or conditional.
    Step,
    /// The items of the captured block may not grow.
    NoAdditions,
    /// The items of the captured block may not shrink.
    NoRemovals,
}

/// A setting outside the profile that a change may not loosen (a coverage floor, a strict flag, a CI step).
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Protected {
    pub path: String,
    pub regex: String,
    pub direction: Direction,
    /// For `no-additions` / `no-removals`: the expression that extracts each item of the captured block.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub items: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Boundaries {
    /// Import roots per language (`python = ["src"]`): where absolute module paths start.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub roots: BTreeMap<String, Vec<String>>,
    /// Import prefixes that stand for a directory (`"@core/" = "src/core/"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub aliases: BTreeMap<String, String>,
    #[serde(default, rename = "component", skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
    #[serde(default, rename = "forbidden", skip_serializing_if = "Vec::is_empty")]
    pub forbidden: Vec<Forbidden>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub name: String,
    pub paths: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Forbidden {
    /// Component names; `*` matches any run of characters (`*-domain`).
    pub from: String,
    pub to: String,
    /// Components that match `from` and are still allowed (composition roots).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// Selective mutation testing: the functions that hold critical logic and the tests that must notice
/// when that logic is broken.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mutation {
    /// Share of the mutants of each function that its tests must kill (from 0 to 1).
    #[serde(default = "default_min_score")]
    pub min_score: f64,
    #[serde(default, rename = "targets", skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<MutationTarget>,
}

impl Default for Mutation {
    fn default() -> Self {
        Mutation { min_score: default_min_score(), targets: Vec::new() }
    }
}

fn default_min_score() -> f64 {
    0.8
}

/// The critical functions of one file and the command that proves their tests.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MutationTarget {
    /// Repository-relative path of the source file.
    pub path: String,
    /// Qualified names as `forjen measure` shows them: `round_half_up`, `Money.__add__`.
    pub functions: Vec<String>,
    /// The command line, run through `sh -c` at the repository root of a disposable copy, that has to
    /// fail for a mutant to count as killed.
    pub test: String,
    /// What the functions protect (`money`, `stock`): a label shown with every finding.
    pub invariant: String,
}

impl Mutation {
    fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.min_score) {
            return Err(format!("mutation.min_score must be between 0 and 1, not {}", self.min_score));
        }
        let mut seen = std::collections::BTreeSet::new();
        for target in &self.targets {
            target.validate()?;
            for function in &target.functions {
                if !seen.insert((&target.path, function)) {
                    return Err(format!("mutation target {:?} declares {function:?} twice", target.path));
                }
            }
        }
        Ok(())
    }
}

impl MutationTarget {
    fn validate(&self) -> Result<(), String> {
        let name = format!("mutation target {:?}", self.path);
        let clean = !self.path.is_empty()
            && !self.path.starts_with('/')
            && !self.path.contains(['\\', '\0', '*', '?', '[', '{'])
            && self.path.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
        if !clean {
            return Err(format!("{name} must be a repository-relative path to one file"));
        }
        if self.functions.is_empty() || self.functions.iter().any(|f| f.trim().is_empty()) {
            return Err(format!("{name} must name the functions that hold the logic"));
        }
        if self.test.trim().is_empty() {
            return Err(format!("{name} needs the test command that must fail for a mutant to count as killed"));
        }
        if self.invariant.trim().is_empty() {
            return Err(format!("{name} needs an invariant: a label for what its functions protect"));
        }
        Ok(())
    }
}

/// A finding the project accepts for a while. It has an owner and an end.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Exception {
    pub rule: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub entity: String,
    pub reason: String,
    pub owner: String,
    /// ISO date the exception was written on. One dated after today does not apply yet.
    pub added: String,
    /// ISO date (`YYYY-MM-DD`), at most 120 days after `added`. An expired exception no longer allows
    /// anything.
    pub expires: String,
    /// The exception stops applying if the value goes above this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

/// Rules whose findings are about one function or class.
const ENTITY_RULES: [&str; 8] = ["function_code_lines", "class_code_lines", "class_methods", "cyclomatic", "cognitive", "nesting", "params", "crap"];
/// Rules whose findings carry a number an exception must cap.
const MEASURED_RULES: [&str; 7] =
    ["file_code_lines", "data_file_code_lines", "suppression", "unannotated", "unused-import", "unused-variable", "redefinition"];
/// Fewer words than this do not explain why a rule should not apply.
const REASON_WORDS: usize = 6;
/// The longest an exception lives. Past it the code is looked at again, and renewing is a decision.
pub const EXCEPTION_DAYS: i64 = 120;

/// The day number of an ISO date (`YYYY-MM-DD`), for telling how far apart two dates are.
pub fn day_number(date: &str) -> Option<i64> {
    let bytes = date.as_bytes();
    let iso = bytes.len() == 10 && bytes.iter().enumerate().all(|(i, b)| if i == 4 || i == 7 { *b == b'-' } else { b.is_ascii_digit() });
    if !iso {
        return None;
    }
    let (year, month, day): (i64, i64, i64) = (date[..4].parse().ok()?, date[5..7].parse().ok()?, date[8..].parse().ok()?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days from the civil calendar, with the year starting in March so that the leap day comes last.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Some(era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year)
}

impl Exception {
    /// An exception is the way around every rule, so it is narrow by construction: one file, one entity
    /// where the rule is about entities, a ceiling where the rule measures something, an owner, an end
    /// and a reason that says something.
    fn validate(&self) -> Result<(), String> {
        let name = format!("exception for {:?} on {:?}", self.rule, self.path);
        if self.owner.trim().is_empty() || self.expires.trim().is_empty() {
            return Err(format!("{name} needs an owner and an expiry date"));
        }
        let (Some(added), Some(expires)) = (day_number(&self.added), day_number(&self.expires)) else {
            return Err(format!("{name}: added and expires must be dates like 2026-12-31"));
        };
        if !(1..=EXCEPTION_DAYS).contains(&(expires - added)) {
            return Err(format!("{name} must expire within {EXCEPTION_DAYS} days of the day it was added"));
        }
        if self.reason.split_whitespace().count() < REASON_WORDS {
            return Err(format!("{name} needs a reason of at least {REASON_WORDS} words"));
        }
        if self.path.contains(['*', '?', '[', '{']) {
            return Err(format!("{name} must name one file, not a pattern"));
        }
        let entity_rule = ENTITY_RULES.contains(&self.rule.as_str());
        if entity_rule && self.entity.trim().is_empty() {
            return Err(format!("{name} must name the function or class it is for"));
        }
        if (entity_rule || MEASURED_RULES.contains(&self.rule.as_str())) && self.max.is_none() {
            return Err(format!("{name} must state the highest value it allows (max)"));
        }
        Ok(())
    }
}

/// The audit trail of a loosened policy: a loosening without an entry is rejected.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PolicyChange {
    pub date: String,
    pub owner: String,
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_profile_gets_defaults() {
        let p = Profile::from_toml("schema = 1\n").unwrap();
        assert_eq!(p.harness.mode, Mode::Versioned);
        assert_eq!(p.harness.agents, ["claude", "codex"]);
        assert!(p.rule("duplication").blocking);
    }

    #[test]
    fn unknown_keys_are_errors() {
        assert!(Profile::from_toml("schema = 1\nsurprise = true\n").is_err());
        assert!(Profile::from_toml("schema = 1\n[project]\nnmae = \"x\"\n").is_err());
    }

    #[test]
    fn the_organization_is_optional_bounded_and_adds_no_bytes_when_absent() {
        let without = Profile::from_toml("schema = 1\n").unwrap();
        assert!(!without.to_toml().contains("org"));
        assert_eq!(Profile::from_toml(&without.to_toml()).unwrap(), without);
        let with = Profile::from_toml("schema = 1\n[harness]\norg = \"acme\"\n").unwrap();
        assert_eq!(with.harness.org.as_deref(), Some("acme"));
        for bad in ["Acme", "", "a_b"] {
            let err = Profile::from_toml(&format!("schema = 1\n[harness]\norg = \"{bad}\"\n")).unwrap_err();
            assert!(err.contains("[harness] org"), "{err}");
        }
    }

    #[test]
    fn newer_schema_is_refused() {
        let err = Profile::from_toml("schema = 99\n").unwrap_err();
        assert!(err.contains("newer"), "{err}");
    }

    #[test]
    fn checks_round_trip_and_validate() {
        let text = r#"
schema = 1

[[check]]
id = "test"
kind = "test"
run = "pytest -q"
paths = ["src/**"]

[check.canary]
path = "tests/test_forjen_canary.py"
content = "def test_forjen_canary():\n    assert False\n"
expect = "test_forjen_canary"
"#;
        let p = Profile::from_toml(text).unwrap();
        assert!(p.checks[0].required);
        assert_eq!(p.checks[0].canary.as_ref().unwrap().expect, "test_forjen_canary");
        assert_eq!(Profile::from_toml(&p.to_toml()).unwrap(), p);
        let twice = format!("{text}\n[[check]]\nid = \"test\"\nkind = \"lint\"\nrun = \"ruff check\"\n");
        assert!(Profile::from_toml(&twice).unwrap_err().contains("twice"));
    }

    #[test]
    fn mutation_targets_are_checked_when_the_profile_is_read() {
        let good = "schema = 1\n[mutation]\nmin_score = 0.9\n[[mutation.targets]]\npath = \"src/money.py\"\nfunctions = [\"round\", \"Money.add\"]\ntest = \"pytest -q\"\ninvariant = \"money\"\n";
        let profile = Profile::from_toml(good).unwrap();
        assert_eq!(profile.mutation.as_ref().unwrap().min_score, 0.9);
        assert_eq!(Profile::from_toml(&profile.to_toml()).unwrap(), profile);
        assert_eq!(Profile::from_toml("schema = 1\n[mutation]\n").unwrap().mutation.unwrap().min_score, 0.8);
        for (from, to) in [
            ("min_score = 0.9", "min_score = 1.5"),
            ("src/money.py", "../money.py"),
            ("src/money.py", "src/*.py"),
            ("[\"round\", \"Money.add\"]", "[]"),
            ("[\"round\", \"Money.add\"]", "[\"round\", \"round\"]"),
            ("test = \"pytest -q\"", "test = \" \""),
            ("invariant = \"money\"", "invariant = \"\""),
            ("invariant = \"money\"", ""),
        ] {
            assert!(good.contains(from));
            assert!(Profile::from_toml(&good.replace(from, to)).is_err(), "{to:?} must be rejected");
        }
    }

    #[test]
    fn exceptions_need_owner_reason_and_end() {
        let good = "schema = 1\n[[exception]]\nrule = \"cyclomatic\"\npath = \"a.py\"\nentity = \"run\"\nmax = 30\nreason = \"state machine pending its planned redesign\"\nowner = \"me\"\nadded = \"2029-10-01\"\nexpires = \"2030-01-01\"\n";
        Profile::from_toml(good).unwrap();
        for (from, to) in [
            ("state machine pending its planned redesign", "later"),
            ("path = \"a.py\"", "path = \"src/*.py\""),
            ("entity = \"run\"\n", ""),
            ("max = 30\n", ""),
            ("owner = \"me\"", "owner = \"\""),
            ("2030-01-01", "soon"),
            ("2030-01-01", "2030-02-30"),
            // An exception lives 120 days at most, and ends after it begins.
            ("2030-01-01", "2030-01-30"),
            ("2030-01-01", "2029-10-01"),
            ("2030-01-01", "2029-09-30"),
            ("added = \"2029-10-01\"\n", ""),
        ] {
            assert!(good.contains(from));
            assert!(Profile::from_toml(&good.replace(from, to)).is_err(), "{to:?} must be rejected");
        }
        Profile::from_toml(&good.replace("2030-01-01", "2030-01-29")).expect("120 days is within the limit");
        assert_eq!(day_number("2028-03-01").unwrap() - day_number("2028-02-28").unwrap(), 2, "a leap year");
        assert_eq!(day_number("2027-03-01").unwrap() - day_number("2027-02-28").unwrap(), 1);
        assert_eq!(day_number("2027-01-01").unwrap() - day_number("2026-01-01").unwrap(), 365);
        let relation = "schema = 1\n[[exception]]\nrule = \"new-cycle\"\npath = \"a.py\"\nreason = \"the two modules merge in the next release\"\nowner = \"me\"\nadded = \"2029-10-01\"\nexpires = \"2030-01-01\"\n";
        Profile::from_toml(relation).unwrap();
    }
}
