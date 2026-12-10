//! The life cycle of binaries: FORJEN's own (`forjen self check`) and the tools a harness requires
//! (`[tools.<name>]` in `forjen.toml`, judged by `forjen tools check`). Pure data and pure judgement: no
//! process, no file, no network here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The `schema` of `forjen self check --json`, shared by the tools of the same distribution contract.
pub const SELF_CHECK_SCHEMA: &str = "forjen.self-check.v1";

/// `forjen self check --json`: whether a newer release is published and how this binary is installed.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SelfCheck {
    /// Always `forjen.self-check.v1`.
    pub schema: String,
    /// Always `forjen`.
    pub tool: String,
    /// The version of the running binary.
    pub installed: String,
    /// The latest published release, without a leading `v`.
    pub latest: String,
    pub update_available: bool,
    /// `homebrew`, `cargo`, `standalone` or `unknown`.
    pub method: String,
    /// What updates this installation: the package manager's command, or `forjen self update`.
    pub update_command: String,
    /// When the release was looked up (UTC, RFC 3339).
    pub checked_at: String,
    /// The answer came from the cache of the last hour, not from the network.
    pub cached: bool,
}

/// What a harness asks of another tool: `[tools.<name>]` in `forjen.toml`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ToolRequirement {
    /// A semantic version requirement: comparators (`>=`, `>`, `<=`, `<`, `=`, `^`, `~`, or a bare version,
    /// read as `^`) joined by commas, all of which must hold. `>=2.2.0, <3`. Absent: any version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// What to say about a newer release: `notify` (default) reports it, `pin` reports it without suggesting
    /// an update, `manual` reports it and leaves the update to a person. Nothing is ever updated by FORJEN.
    #[serde(default, skip_serializing_if = "is_default")]
    pub update: UpdatePolicy,
    /// How a person installs it, printed when it is missing: `brew install owner/tap/name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UpdatePolicy {
    #[default]
    Notify,
    Pin,
    Manual,
}

impl UpdatePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            UpdatePolicy::Notify => "notify",
            UpdatePolicy::Pin => "pin",
            UpdatePolicy::Manual => "manual",
        }
    }
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// A tool name as a command is named: `[a-z0-9][a-z0-9._-]{0,63}`.
pub fn check_tool_name(name: &str) -> Result<(), String> {
    let first = name.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest = name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if first && rest && name.len() <= 64 {
        Ok(())
    } else {
        Err(format!("[tools.{name}]: a tool is named as its command, [a-z0-9][a-z0-9._-]* (at most 64 characters)"))
    }
}

/// Validates every `[tools.<name>]` of a profile.
pub fn validate_tools(tools: &BTreeMap<String, ToolRequirement>) -> Result<(), String> {
    for (name, wanted) in tools {
        check_tool_name(name)?;
        if let Some(req) = &wanted.version {
            VersionReq::parse(req).map_err(|why| format!("[tools.{name}] version = {req:?}: {why}"))?;
        }
    }
    Ok(())
}

/// A version as `major.minor.patch`, with an optional pre-release after `-` (build metadata after `+` is
/// ignored). A missing minor or patch is zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: String,
}

impl Version {
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.trim().trim_start_matches('v');
        let text = text.split('+').next().unwrap_or("");
        let (core, pre) = text.split_once('-').unwrap_or((text, ""));
        let mut parts = core.split('.');
        let mut number = || -> Option<Option<u64>> {
            match parts.next() {
                None => Some(None),
                Some(p) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => p.parse().ok().map(Some),
                Some(_) => None,
            }
        };
        let major = number()??;
        let minor = number()?.unwrap_or(0);
        let patch = number()?.unwrap_or(0);
        if parts.next().is_some() {
            return None;
        }
        Some(Version { major, minor, patch, pre: pre.to_string() })
    }

    fn key(&self) -> (u64, u64, u64) {
        (self.major, self.minor, self.patch)
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    /// A pre-release comes before its release; two pre-releases compare as text.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key()).then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            (false, false) => self.pre.cmp(&other.pre),
        })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre)?;
        }
        Ok(())
    }
}

/// The first `x.y` or `x.y.z` (with a pre-release) in what a tool prints for `--version`.
pub fn version_in(text: &str) -> Option<Version> {
    text.split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '"' | '\''))
        .map(|word| word.trim_start_matches('v').trim_end_matches(['.', ':', ';']))
        .filter(|word| word.contains('.') && word.starts_with(|c: char| c.is_ascii_digit()))
        .find_map(Version::parse)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Ge,
    Gt,
    Le,
    Lt,
    Eq,
    Caret,
    Tilde,
}

/// A requirement: comparators that must all hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionReq {
    comparators: Vec<(Op, Version, usize)>,
}

impl VersionReq {
    pub fn parse(text: &str) -> Result<VersionReq, String> {
        let mut comparators = Vec::new();
        for part in text.split(',').map(str::trim) {
            if part.is_empty() {
                return Err("an empty comparator".into());
            }
            let (op, rest) = [(">=", Op::Ge), ("<=", Op::Le), (">", Op::Gt), ("<", Op::Lt), ("=", Op::Eq), ("^", Op::Caret), ("~", Op::Tilde)]
                .iter()
                .find_map(|(sign, op)| part.strip_prefix(sign).map(|rest| (*op, rest.trim())))
                .unwrap_or((Op::Caret, part));
            let version = Version::parse(rest).ok_or_else(|| format!("{rest:?} is not a version"))?;
            // How many of major.minor.patch were written: `^0.6` and `~1` mean less than `^0.6.0`.
            let given = rest.trim_start_matches('v').split(['-', '+']).next().unwrap_or("").split('.').count();
            comparators.push((op, version, given));
        }
        Ok(VersionReq { comparators })
    }

    pub fn matches(&self, version: &Version) -> bool {
        self.comparators.iter().all(|(op, wanted, given)| match op {
            Op::Ge => version >= wanted,
            Op::Gt => version > wanted,
            Op::Le => version <= wanted,
            Op::Lt => version < wanted,
            Op::Eq => version.key() == wanted.key() && (wanted.pre.is_empty() || version.pre == wanted.pre),
            Op::Caret => version >= wanted && version.key() < caret_ceiling(wanted, *given),
            Op::Tilde => version >= wanted && version.key() < tilde_ceiling(wanted, *given),
        })
    }
}

fn caret_ceiling(v: &Version, given: usize) -> (u64, u64, u64) {
    match (v.major, v.minor, given) {
        (0, _, 1) => (1, 0, 0),
        (0, 0, 2) => (0, 1, 0),
        (0, 0, _) => (0, 0, v.patch + 1),
        (0, minor, _) => (0, minor + 1, 0),
        (major, ..) => (major + 1, 0, 0),
    }
}

fn tilde_ceiling(v: &Version, given: usize) -> (u64, u64, u64) {
    if given <= 1 { (v.major + 1, 0, 0) } else { (v.major, v.minor + 1, 0) }
}

/// `forjen tools check --json`: each tool the harness requires and where it stands.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ToolsReport {
    pub schema: u32,
    /// The version of FORJEN that judged.
    pub forjen: String,
    /// Whether each tool was also asked for its latest release (`--online`).
    pub online: bool,
    pub tools: Vec<ToolStatus>,
    /// How many tools do not meet their requirement.
    pub problems: u32,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ToolStatus {
    pub name: String,
    /// The requirement as written, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<String>,
    /// `notify`, `pin` or `manual`.
    pub update: String,
    /// `ok`, `missing`, `outdated` (the version does not meet the requirement) or `unknown-version` (it
    /// printed no version to judge).
    pub state: String,
    /// Where it was found on `PATH`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// With `--online`, the latest release the tool's own `self check --json` reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_available: Option<bool>,
    /// What a person does next, when anything: the install hint, the tool's own update command.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub remedy: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(req: &str, version: &str) -> bool {
        VersionReq::parse(req).unwrap().matches(&Version::parse(version).unwrap())
    }

    #[test]
    fn requirements_read_as_cargo_reads_them() {
        assert!(ok(">=2.2.0, <3", "2.2.0") && ok(">=2.2.0, <3", "2.9.1") && !ok(">=2.2.0, <3", "3.0.0") && !ok(">=2.2.0, <3", "2.1.9"));
        assert!(ok(">=0.6", "0.6.0") && !ok(">=0.6", "0.5.9"));
        assert!(ok("0.6", "0.6.4") && !ok("0.6", "0.7.0") && ok("^1.2", "1.9.0") && !ok("^1.2", "2.0.0"));
        assert!(ok("~1.2.3", "1.2.9") && !ok("~1.2.3", "1.3.0") && ok("=1.2.3", "1.2.3") && !ok("=1.2.3", "1.2.4"));
        assert!(!ok(">=1.0.0", "1.0.0-rc.1") && ok(">=1.0.0-rc.1", "1.0.0"));
        for bad in ["", ">=", "x.y", ">=1.2.3.4", "1,,2"] {
            assert!(VersionReq::parse(bad).is_err(), "{bad:?} parsed");
        }
    }

    #[test]
    fn a_version_is_found_in_what_a_tool_prints() {
        assert_eq!(version_in("forjen 0.6.0").unwrap().to_string(), "0.6.0");
        assert_eq!(version_in("aegis v2.3.1 (abc1234 2026-12-01)").unwrap().to_string(), "2.3.1");
        assert_eq!(version_in("git version 2.47.1").unwrap().to_string(), "2.47.1");
        assert_eq!(version_in("rein, version 1.4.0rc1"), None);
        assert_eq!(version_in("nothing here"), None);
    }

    #[test]
    fn tool_names_are_command_names() {
        assert!(check_tool_name("aegis").is_ok() && check_tool_name("node18").is_ok() && check_tool_name("x.y-z_1").is_ok());
        for bad in ["", "Aegis", "-x", "a/b", "a b"] {
            assert!(check_tool_name(bad).is_err(), "{bad:?}");
        }
    }
}
