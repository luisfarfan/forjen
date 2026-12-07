//! The project profile (`forjen.toml`): the single place where a repository declares its sources, limits,
//! checks, protected settings, boundaries and exceptions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `metric → limit` for one kind of code (`source` or `test`).
pub type Limits = BTreeMap<String, f64>;
/// `kind → limits` for one language.
pub type LangLimits = BTreeMap<String, Limits>;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub schema: u32,
    #[serde(default)]
    pub project: Project,
    #[serde(default)]
    pub harness: Harness,
    #[serde(default)]
    pub sources: Sources,
    /// Overrides of the language defaults: `limits.<lang>.<source|test>.<metric>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub limits: BTreeMap<String, LangLimits>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, Rule>,
    #[serde(default, rename = "check", skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<CheckDecl>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<Protected>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundaries: Option<Boundaries>,
    #[serde(default, rename = "exception", skip_serializing_if = "Vec::is_empty")]
    pub exceptions: Vec<Exception>,
    #[serde(default, rename = "policy_change", skip_serializing_if = "Vec::is_empty")]
    pub policy_changes: Vec<PolicyChange>,
}

impl Profile {
    /// Parses a profile; unknown keys are errors, never silently ignored.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let profile: Profile = toml::from_str(text).map_err(|e| e.to_string())?;
        if profile.schema > crate::SCHEMA {
            return Err(format!("profile schema {} is newer than this FORJEN ({})", profile.schema, crate::SCHEMA));
        }
        if profile.schema == 0 {
            return Err("profile schema must be 1 or greater".into());
        }
        profile.validate()?;
        Ok(profile)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("a profile always serializes")
    }

    fn validate(&self) -> Result<(), String> {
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
            if exc.reason.trim().is_empty() || exc.owner.trim().is_empty() || exc.expires.trim().is_empty() {
                return Err(format!("exception for {:?} on {:?} needs reason, owner and expires", exc.rule, exc.path));
            }
        }
        Ok(())
    }

    pub fn rule(&self, name: &str) -> Rule {
        self.rules.get(name).cloned().unwrap_or_default()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Project {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Branch whose tip (through the merge-base) is the base of a change. Detected when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub integration_branch: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Managed files are committed: they travel with clones, worktrees and CI.
    #[default]
    Versioned,
    /// Managed files are kept out of version control (`.git/info/exclude`), for adopters whose team does
    /// not use FORJEN and for organizations that change their harness often.
    Local,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Harness {
    #[serde(default)]
    pub mode: Mode,
    #[serde(default = "default_agents")]
    pub agents: Vec<String>,
    #[serde(default = "default_packs")]
    pub packs: Vec<String>,
}

impl Default for Harness {
    fn default() -> Self {
        Harness { mode: Mode::default(), agents: default_agents(), packs: default_packs() }
    }
}

fn default_agents() -> Vec<String> {
    vec!["claude".into(), "codex".into()]
}

fn default_packs() -> Vec<String> {
    vec!["core".into()]
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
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

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// A rule that does not block still reports: used while a rule is being calibrated.
    #[serde(default = "yes")]
    pub blocking: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_lines: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tests: Option<bool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

impl Default for Rule {
    fn default() -> Self {
        Rule { enabled: true, blocking: true, min_lines: None, tests: None, why: String::new() }
    }
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExecClass {
    #[default]
    Light,
    Heavy,
}

/// A command of the project that verifies something.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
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
    /// Where the proposal came from (`pack:python`, `script:package.json#test`, `ci:.github/workflows/ci.yml`,
    /// `agent:<url>`). Informative.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

/// How FORJEN recognizes that the command did its work: a count greater than zero in its output.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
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
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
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
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Quarantine {
    pub reason: String,
    pub owner: String,
    pub expires: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Direction {
    /// The captured number may not go down.
    Min,
    /// The captured number may not go up.
    Max,
    /// The pattern must keep matching.
    Present,
    /// The matched text must stay exactly as it is.
    Step,
    /// The items of the captured block may not grow.
    NoAdditions,
    /// The items of the captured block may not shrink.
    NoRemovals,
}

/// A setting outside the profile that a change may not loosen (a coverage floor, a strict flag, a CI step).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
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

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Boundaries {
    /// Import roots per language (`python = ["src"]`): where absolute module paths start.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub roots: BTreeMap<String, Vec<String>>,
    #[serde(default, rename = "component", skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
    #[serde(default, rename = "forbidden", skip_serializing_if = "Vec::is_empty")]
    pub forbidden: Vec<Forbidden>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub name: String,
    pub paths: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Forbidden {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// A finding the project accepts for a while. It has an owner and an end.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Exception {
    pub rule: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub entity: String,
    pub reason: String,
    pub owner: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub added: String,
    /// ISO date (`YYYY-MM-DD`). An expired exception no longer allows anything.
    pub expires: String,
    /// The exception stops applying if the value goes above this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

/// The audit trail of a loosened policy: a loosening without an entry is rejected.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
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
    fn exceptions_need_owner_reason_and_end() {
        let text = "schema = 1\n[[exception]]\nrule = \"cyclomatic\"\npath = \"a.py\"\nreason = \"\"\nowner = \"me\"\nexpires = \"2030-01-01\"\n";
        assert!(Profile::from_toml(text).is_err());
    }
}
