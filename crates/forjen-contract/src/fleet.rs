//! A fleet: the repositories one team distributes its packs to, and what each should have. The manifest
//! is the team's view; each repository's profile stays the policy that decides there.

use serde::{Deserialize, Serialize};

/// `fleet.toml`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Fleet {
    pub schema: u32,
    #[serde(default, rename = "repo")]
    pub repos: Vec<FleetRepo>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FleetRepo {
    /// The repository's directory, relative to the manifest.
    pub path: String,
    /// The tags its profile should declare. Absent: not checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The packs its profile should list. Absent: not checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packs: Option<Vec<String>>,
}

impl Fleet {
    pub fn from_toml(text: &str) -> Result<Fleet, String> {
        let fleet: Fleet = toml::from_str(text).map_err(|e| e.to_string())?;
        if fleet.schema > crate::SCHEMA {
            return Err(format!("fleet schema {} is newer than this FORJEN ({})", fleet.schema, crate::SCHEMA));
        }
        Ok(fleet)
    }
}

/// Where a repository stands against what the fleet and its packs say it should have.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum FleetState {
    /// It has what its profile and the packs installed on this machine give it.
    Current,
    /// Files to write or remove, a pack of another version, or a profile that says otherwise than the fleet.
    Drift,
    /// It could not be read: not there, no profile, a pack missing.
    Unable,
}

/// A pack a repository uses: the version its lock records and the one this machine has.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackState {
    pub name: String,
    pub locked: String,
    pub installed: String,
    pub owner: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RepoReport {
    pub path: String,
    pub name: String,
    pub state: FleetState,
    #[serde(default)]
    pub packs: Vec<PackState>,
    /// What `update` would do: `create .claude/skills/x/SKILL.md`, `remove …`.
    #[serde(default)]
    pub changes: Vec<String>,
    /// Files a person changed: kept as they are, and no longer updated.
    #[serde(default)]
    pub kept: Vec<String>,
    #[serde(default)]
    pub problems: Vec<String>,
}

/// `forjen fleet status --json`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FleetReport {
    pub schema: u32,
    pub forjen: String,
    pub repos: Vec<RepoReport>,
}
