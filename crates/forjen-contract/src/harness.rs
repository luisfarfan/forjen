//! The organizational harness: what an organization's harness is (`harness.toml`), what discovery finds
//! in a workspace (`harness-discovery`) and what a validation of the whole says (`harness-report`).
//!
//! `fleet.toml` stays the list of repositories, `pack.toml` the pack and `forjen.toml` the repository's
//! policy: this module adds only the three documents none of them can be.

use serde::{Deserialize, Serialize};

/// An organization name: `[a-z0-9-]{1,40}`. It names a directory under `$FORJEN_HOME/orgs/`.
pub fn valid_org(name: &str) -> bool {
    (1..=40).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `Ok` when `name` can name an organization; the error names `field`.
pub fn check_org(field: &str, name: &str) -> Result<(), String> {
    if valid_org(name) { Ok(()) } else { Err(format!("{field} {name:?} must be 1 to 40 characters of [a-z0-9-]")) }
}

/// How an adopted repository gets its harness: the two values of `adopt` in a fleet entry.
pub const ADOPT: &[&str] = &["local", "versioned"];

/// `Ok` when `value` is an `adopt` a fleet entry may carry; the error names the field.
pub fn check_adopt(value: &str) -> Result<(), String> {
    if ADOPT.contains(&value) { Ok(()) } else { Err(format!("[[repo]] adopt {value:?} must be \"local\" or \"versioned\"")) }
}

/// `harness.toml`, at the root of an organization's harness.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HarnessManifest {
    pub schema: u32,
    /// The organization: `[a-z0-9-]{1,40}`.
    pub org: String,
    /// What to write besides the harness itself; each is opt-in.
    #[serde(default, skip_serializing_if = "Integrations::is_empty")]
    pub integrations: Integrations,
    /// What every repository's profile must agree with (`[policy]`).
    #[serde(default, skip_serializing_if = "Policy::is_empty")]
    pub policy: Policy,
    /// Which refs of its repositories say how far a change has come (`[flow]`).
    #[serde(default, skip_serializing_if = "FlowRefs::is_empty")]
    pub flow: FlowRefs,
    /// How each conflict was decided, by a person.
    #[serde(default, rename = "resolution", skip_serializing_if = "Vec::is_empty")]
    pub resolutions: Vec<Resolution>,
}

/// What the organization's refs mean (`[flow]`), read by `forjen lab live`. Each is a list of patterns as
/// `git for-each-ref` takes them (`refs/remotes/origin/verification/*`). Nothing is assumed of a
/// repository whose organization declares none.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FlowRefs {
    /// The branch changes integrate into, for the repositories whose profile names none: the first of
    /// these each one has. Absent: as `forjen verify` finds it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub integration: Vec<String>,
    /// The branch releases are made from, when it is not the integration branch.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub production: String,
    /// Commits offered for integration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidate: Vec<String>,
    /// Candidates that wait for their turn, and the one whose turn it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turn: Vec<String>,
    /// Candidates that left the queue without being integrated.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected: Vec<String>,
}

impl FlowRefs {
    pub fn is_empty(&self) -> bool {
        *self == FlowRefs::default()
    }
}

/// What the organization requires of the profile of each repository of its fleet (`[policy]`). A profile
/// that says otherwise is a `policy:<repo>:<what>` conflict: the profile stays the repository's, and a
/// person decides.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// The only mode a profile may use. Absent: any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::profile::Mode>,
    /// The only agents a profile may list. Absent: any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<String>>,
    /// Packs every profile must list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packs: Vec<String>,
    /// Whether a profile may install FORJEN's agent hooks. `false`: no profile may, and the profiles
    /// `harness update` adopts are written with `hooks = false`. Absent: any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hooks: Option<bool>,
}

impl Policy {
    pub fn is_empty(&self) -> bool {
        *self == Policy::default()
    }
}

/// Opt-in files of the harness root (`[integrations]`).
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Integrations {
    #[serde(default)]
    pub github: bool,
    #[serde(default)]
    pub gitlab: bool,
    #[serde(default)]
    pub claude: bool,
    #[serde(default)]
    pub codex: bool,
    #[serde(default)]
    pub rein: bool,
}

impl Integrations {
    pub fn is_empty(&self) -> bool {
        *self == Integrations::default()
    }
}

/// A decision about one conflict (`[[resolution]]`).
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Resolution {
    /// The stable id of the conflict: `skill:<n>`, `rule:<n>`, `command:<n>`, `identity:<id>`,
    /// `policy:<repo>:<what>`.
    pub conflict: String,
    /// What was decided: the path or the repository that wins, or `skip`.
    pub choose: String,
    /// Why, in a sentence.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

impl HarnessManifest {
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let manifest: HarnessManifest = toml::from_str(text).map_err(|e| e.to_string())?;
        crate::check_schema("harness", manifest.schema)?;
        check_org("org", &manifest.org)?;
        let mut seen = std::collections::BTreeSet::new();
        for resolution in &manifest.resolutions {
            if resolution.conflict.trim().is_empty() || resolution.choose.trim().is_empty() {
                return Err("[[resolution]] needs a conflict and a choose".into());
            }
            if !seen.insert(&resolution.conflict) {
                return Err(format!("[[resolution]] conflict {:?} is decided twice", resolution.conflict));
            }
        }
        Ok(manifest)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("a harness always serializes")
    }
}

/// What discovery could say about a repository.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DiscoveryState {
    /// Read, with an identity.
    Found,
    /// Not judged: no commits, unreadable. Never guessed.
    Unable,
}

/// The class of one agent file. Exactly one each; only `portable` can be imported.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum KnowledgeClass {
    ForjenOwned,
    Portable,
    RepoSpecific,
    /// Hooks, MCP, settings, scripts, executables: never imported.
    Adapter,
    /// Holds a credential-shaped value: refused by path and line, the value never shown.
    SecretBearing,
}

/// A file of an agent's configuration found in a repository.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AgentFile {
    /// Relative to the repository.
    pub path: String,
    pub class: KnowledgeClass,
    /// sha256 of the contents; absent for a `secret-bearing` file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// For `secret-bearing`: the line that holds the value (never the value).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DiscoveredRepo {
    /// Relative to the root that was read.
    pub path: String,
    /// `git:<root commit sha>`; absent when the repository has no commits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    pub state: DiscoveryState,
    /// Linked worktrees of this repository, relative to the root.
    #[serde(default)]
    pub worktrees: Vec<String>,
    /// From the stacks of the core pack and the organization's packs.
    #[serde(default)]
    pub technologies: Vec<String>,
    #[serde(default)]
    pub files: Vec<AgentFile>,
    #[serde(default)]
    pub problems: Vec<String>,
}

/// Every checkout git knows of each repository under a root (`harness checkouts ROOT --json`), inside the
/// root or not, the main one first. Read, never changed.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CheckoutReport {
    pub schema: u32,
    pub forjen: String,
    pub root: String,
    pub repos: Vec<CheckoutRepo>,
    /// What could not be read, and what is not known by construction.
    pub unknowns: Vec<String>,
}

/// One repository and its checkouts.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CheckoutRepo {
    /// As `harness discover` names it: relative to the root.
    pub path: String,
    pub checkouts: Vec<CheckoutState>,
}

/// One checkout of a repository, as git and this machine's ledger know it. Read, never changed: FORJEN
/// does not create, move, clean or remove a worktree.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CheckoutState {
    /// As git lists it: absolute.
    pub path: String,
    /// The repository's main checkout (the one that holds its git directory).
    pub main: bool,
    /// The branch it is on; empty when its HEAD is detached.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub branch: String,
    pub head: String,
    /// Paths with uncommitted changes (`git status --porcelain`, untracked included); absent when the
    /// checkout could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<u32>,
    /// git still lists it, but its directory is gone (`git worktree prune` would forget it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// Its `forjen.lock` against the main checkout's.
    pub harness: HarnessDrift,
    /// The `rein ship` change whose worktree it is, by the ship state a repository of the root keeps.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rein_change: String,
    /// Runs this machine's ledger saw start in it in the last 30 days, and when the last was asked for
    /// (Unix seconds).
    pub runs: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<i64>,
}

/// How a checkout's harness compares with its main checkout's, by the bytes of `forjen.lock`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessDrift {
    /// The same bytes (or this is the main checkout).
    Same,
    /// Other bytes: another FORJEN or another pack wrote it, or a person edited it.
    Differs,
    /// Neither has a `forjen.lock`.
    Absent,
    /// One has a lock and the other none, or it could not be read.
    Unknown,
}

/// Two things that cannot both be the organization's.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Conflict {
    /// Stable: `skill:<n>`, `rule:<n>`, `command:<n>`, `identity:<id>`, `policy:<repo>:<what>`.
    pub id: String,
    /// The repositories or files in conflict, sorted.
    pub between: Vec<String>,
    /// A `[[resolution]]` decided it.
    #[serde(default)]
    pub resolved: bool,
}

/// `forjen harness discover --json`: sorted, so one tree gives one document.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HarnessDiscovery {
    #[serde(default = "crate::schema_version")]
    pub schema: u32,
    pub forjen: String,
    /// The root as given.
    pub root: String,
    pub repos: Vec<DiscoveredRepo>,
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
}

/// Where the harness stands.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessState {
    Current,
    Drift,
    /// Not where the fleet lists it, but found by its `id`: `new_path` says where.
    Moved,
    Unable,
    /// Not on this machine: nothing at its fleet path, and nothing under the workspace roots has its `id`.
    /// Reported, never a failure: a machine need not hold every repository of the fleet.
    Absent,
}

/// One repository of the fleet against the harness.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HarnessRepo {
    pub path: String,
    /// The fleet's `id`, or the discovered identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub state: HarnessState,
    /// For `moved`: where it is, relative to the harness root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_path: Option<String>,
    /// What `update` would do there, as `fleet status` words it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
    #[serde(default)]
    pub problems: Vec<String>,
}

/// `forjen harness plan|validate|status --json`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HarnessReport {
    #[serde(default = "crate::schema_version")]
    pub schema: u32,
    pub forjen: String,
    pub org: String,
    pub state: HarnessState,
    #[serde(default)]
    pub repos: Vec<HarnessRepo>,
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
    #[serde(default)]
    pub problems: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organization_names_are_bounded() {
        assert!(valid_org("acme-2") && valid_org(&"a".repeat(40)));
        for bad in ["", "Acme", "a_b", "a b", "../x", &"a".repeat(41)] {
            assert!(check_org("org", bad).unwrap_err().starts_with("org "), "{bad:?}");
        }
    }

    #[test]
    fn a_manifest_round_trips_and_refuses_what_it_does_not_know() {
        let text = "schema = 1\norg = \"acme\"\n\n[integrations]\ngithub = true\n\n[[resolution]]\nconflict = \"skill:review\"\nchoose = \"a\"\n";
        let manifest = HarnessManifest::from_toml(text).unwrap();
        assert_eq!(HarnessManifest::from_toml(&manifest.to_toml()).unwrap(), manifest);
        assert!(HarnessManifest::from_toml("schema = 1\norg = \"Acme\"\n").unwrap_err().contains("org"));
        assert!(HarnessManifest::from_toml("schema = 1\norg = \"a\"\nextra = 1\n").is_err());
        let twice = format!("{text}\n[[resolution]]\nconflict = \"skill:review\"\nchoose = \"b\"\n");
        assert!(HarnessManifest::from_toml(&twice).unwrap_err().contains("twice"));
    }

    #[test]
    fn adopt_is_local_or_versioned() {
        assert!(check_adopt("local").is_ok() && check_adopt("versioned").is_ok());
        assert!(check_adopt("auto").unwrap_err().contains("adopt"));
    }
}
