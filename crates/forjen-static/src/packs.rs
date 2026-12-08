//! The official packs, embedded in the binary, and local packs read from disk. All of it is data.

use std::collections::BTreeMap;

use forjen_contract::pack::{LanguageDef, PackManifest, Remediation, StackDef};
use forjen_contract::profile::Rule;
use serde::Deserialize;
use sha2::{Digest, Sha256};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

/// A pack as a set of files: `relative path → text`.
#[derive(Clone, Debug, Default)]
pub struct Pack {
    pub name: String,
    pub origin: String,
    pub files: BTreeMap<String, String>,
}

/// Engine-wide defaults that are data, not code.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PolicyDefaults {
    pub exclude: Vec<String>,
    pub window_min_lines: u32,
    pub window_min_nodes: u32,
    /// What a rule is before a profile says anything about it.
    #[serde(default)]
    pub rules: BTreeMap<String, Rule>,
    #[serde(default)]
    pub loosening: Loosening,
}

/// Settings that loosen a tool wherever they are written: they may not gain matches in a change.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Loosening {
    /// The configuration files they are looked for in.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub pattern: Vec<LooseningPattern>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LooseningPattern {
    pub regex: String,
    pub why: String,
}

impl Pack {
    /// A pack embedded in the binary.
    pub fn embedded(name: &str) -> Option<Pack> {
        let prefix = format!("{name}/");
        let files: BTreeMap<String, String> =
            embedded::FILES.iter().filter_map(|(path, text)| path.strip_prefix(&prefix).map(|rel| (rel.to_string(), text.to_string()))).collect();
        (!files.is_empty()).then(|| Pack { name: name.into(), origin: "embedded".into(), files })
    }

    pub fn embedded_names() -> Vec<String> {
        let mut names: Vec<String> = embedded::FILES.iter().filter_map(|(p, _)| p.split('/').next().map(str::to_string)).collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn manifest(&self) -> Result<PackManifest, String> {
        let text = self.files.get("pack.toml").ok_or_else(|| format!("pack {}: no pack.toml", self.name))?;
        toml::from_str(text).map_err(|e| format!("pack {}: pack.toml: {e}", self.name))
    }

    /// Hash of every file name and content, in order: the identity recorded in the lock.
    pub fn sha256(&self) -> String {
        let mut hasher = Sha256::new();
        for (path, text) in &self.files {
            hasher.update(path.as_bytes());
            hasher.update([0]);
            hasher.update(text.as_bytes());
            hasher.update([0]);
        }
        hex(&hasher.finalize())
    }

    fn each<T: for<'de> Deserialize<'de>>(&self, dir: &str) -> Result<Vec<T>, String> {
        let prefix = format!("{dir}/");
        self.files
            .iter()
            .filter(|(path, _)| path.starts_with(&prefix) && path.ends_with(".toml"))
            .map(|(path, text)| toml::from_str(text).map_err(|e| format!("pack {}: {path}: {e}", self.name)))
            .collect()
    }

    pub fn languages(&self) -> Result<Vec<LanguageDef>, String> {
        self.each("lang")
    }

    pub fn stacks(&self) -> Result<Vec<StackDef>, String> {
        self.each("stacks")
    }

    pub fn remediation(&self) -> Result<Remediation, String> {
        match self.files.get("remediation.toml") {
            Some(text) => toml::from_str(text).map_err(|e| format!("pack {}: remediation.toml: {e}", self.name)),
            None => Ok(Remediation::new()),
        }
    }

    pub fn policy_defaults(&self) -> Result<Option<PolicyDefaults>, String> {
        match self.files.get("policy.toml") {
            Some(text) => toml::from_str(text).map(Some).map_err(|e| format!("pack {}: policy.toml: {e}", self.name)),
            None => Ok(None),
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// The core pack. It is part of the binary: failing to read it is a build defect, caught by the tests.
pub fn core() -> Pack {
    Pack::embedded("core").expect("the core pack is embedded")
}
