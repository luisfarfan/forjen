//! What has been proven, kept per repository: the passing runs of each command (by the key of what they
//! proved), the proof that each command really checks something, and the certified trees.

use std::fs;
use std::path::{Path, PathBuf};

use forjen_contract::evidence::{Certification, CheckResult, Effectiveness};

use crate::materialize::write_atomic;

/// Passing runs kept per check.
const KEPT: usize = 30;

pub struct Store {
    dir: PathBuf,
}

fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn save<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    write_atomic(
        path,
        serde_json::to_string_pretty(value)
            .map_err(|e| e.to_string())?
            .as_bytes(),
    )
}

/// Ids and keys become file names: only what is safe in one.
fn name(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

impl Store {
    pub fn new(repo_state: &Path) -> Store {
        Store {
            dir: repo_state.to_path_buf(),
        }
    }

    fn pass_file(&self, check: &str, key: &str) -> PathBuf {
        self.dir
            .join("evidence")
            .join(name(check))
            .join(format!("{}.json", name(key)))
    }

    /// A passing run of this check for exactly this key.
    pub fn passed(&self, check: &str, key: &str) -> Option<CheckResult> {
        load::<CheckResult>(&self.pass_file(check, key))
            .filter(|r| r.key == key && r.status.is_green())
    }

    pub fn record_pass(&self, result: &CheckResult) -> Result<(), String> {
        let file = self.pass_file(&result.id, &result.key);
        save(&file, result)?;
        // Old passes are of no use once the content they proved is gone.
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut all: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        all.sort();
        for (_, old) in all.iter().rev().skip(KEPT) {
            let _ = fs::remove_file(old);
        }
        Ok(())
    }

    pub fn effectiveness(&self, check: &str) -> Option<Effectiveness> {
        load(
            &self
                .dir
                .join("effective")
                .join(format!("{}.json", name(check))),
        )
    }

    pub fn record_effectiveness(&self, value: &Effectiveness) -> Result<(), String> {
        save(
            &self
                .dir
                .join("effective")
                .join(format!("{}.json", name(&value.check))),
            value,
        )
    }

    pub fn certification(&self, tree: &str) -> Option<Certification> {
        load::<Certification>(
            &self
                .dir
                .join("certified")
                .join(format!("{}.json", name(tree))),
        )
        .filter(|c| c.tree == tree)
    }

    pub fn certify(&self, value: &Certification) -> Result<(), String> {
        save(
            &self
                .dir
                .join("certified")
                .join(format!("{}.json", name(&value.tree))),
            value,
        )
    }

    /// Versions of tools, remembered for a day so that asking does not slow every run.
    pub fn tool_version(&self, probe: &str, now: u64) -> Option<String> {
        let all: std::collections::BTreeMap<String, (String, u64)> =
            load(&self.dir.join("tools.json"))?;
        all.get(probe)
            .filter(|(_, at)| now.saturating_sub(*at) < 86_400)
            .map(|(version, _)| version.clone())
    }

    pub fn remember_tool_version(&self, probe: &str, version: &str, now: u64) {
        let file = self.dir.join("tools.json");
        let mut all: std::collections::BTreeMap<String, (String, u64)> =
            load(&file).unwrap_or_default();
        all.retain(|_, (_, at)| now.saturating_sub(*at) < 86_400);
        all.insert(probe.to_string(), (version.to_string(), now));
        let _ = save(&file, &all);
    }
}
