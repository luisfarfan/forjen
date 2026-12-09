//! The lock (`forjen.lock`): exactly what FORJEN owns in a repository. Nothing outside it is ever
//! overwritten or removed.

use serde::{Deserialize, Serialize};

use crate::profile::Mode;

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub schema: u32,
    /// Version of FORJEN that wrote the lock. A binary older than this refuses to judge.
    pub forjen: String,
    pub mode: Mode,
    /// Version of the embedded templates that wrote the files of an organization's harness root
    /// (`harness.lock`). Absent in a repository's lock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<u32>,
    #[serde(default)]
    pub packs: Vec<LockedPack>,
    #[serde(default)]
    pub files: Vec<Managed>,
}

impl Lock {
    pub fn new(forjen: &str, mode: Mode) -> Self {
        Lock { schema: crate::SCHEMA, forjen: forjen.into(), mode, template: None, packs: Vec::new(), files: Vec::new() }
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let lock: Lock = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if lock.schema > crate::SCHEMA {
            return Err(format!("lock schema {} is newer than this FORJEN ({})", lock.schema, crate::SCHEMA));
        }
        Ok(lock)
    }

    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("a lock always serializes");
        text.push('\n');
        text
    }

    pub fn entry(&self, path: &str) -> Option<&Managed> {
        self.files.iter().find(|m| m.path == path)
    }
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LockedPack {
    pub name: String,
    pub version: String,
    /// Hash of the pack's contents: what was installed is what is recorded.
    pub sha256: String,
    /// `embedded` for packs shipped inside the binary, else where it was read from.
    pub origin: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ManagedKind {
    /// FORJEN owns the whole file.
    File,
    /// FORJEN owns one marked block inside a file that belongs to the user.
    Block,
    /// FORJEN owns one entry of a JSON document that belongs to the user (an agent hook).
    JsonEntry,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Managed {
    /// Repository-relative path, with `/`.
    pub path: String,
    pub kind: ManagedKind,
    /// Hash of what FORJEN wrote (the file, the block body or the entry). If the current content differs,
    /// the user edited it and FORJEN keeps their version.
    pub sha256: String,
    /// Where the content comes from: `pack/item`.
    pub source: String,
    /// Which entry of the document, for kinds that own one of several (the hook's event).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
}
