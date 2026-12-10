//! Where inventories are recorded: `$FORJEN_HOME/orgs/<org>/inventory/<repository id>/`, one
//! `<digest>.json` per version and an append-only `history.jsonl` with a line each time the digest
//! changed. Derived and rebuildable: removing the directory and recording again gives the same latest
//! file, byte for byte. Only `harness update` writes here.

use std::io::Write;
use std::path::{Path, PathBuf};

use forjen_contract::inventory::{HistoryLine, RecordState, RepoInventory};

use crate::context::{self, VERSION};

/// The inventories of the active organization; none without one.
pub fn base() -> Option<PathBuf> {
    context::organization().map(|_| context::home().join("inventory"))
}

/// A repository identity as a directory name: `git:ab12…` is `git-ab12…`.
fn repo_dir(base: &Path, id: &str) -> PathBuf {
    base.join(id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect::<String>())
}

/// The document as it is written: the same bytes for the same inventory.
pub fn to_json(inventory: &RepoInventory) -> String {
    let mut text = serde_json::to_string_pretty(inventory).expect("an inventory always serializes");
    text.push('\n');
    text
}

/// The versions recorded for a repository, oldest first. A line that cannot be read is skipped.
pub fn history(base: &Path, id: &str) -> Vec<HistoryLine> {
    let text = std::fs::read_to_string(repo_dir(base, id).join("history.jsonl")).unwrap_or_default();
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

/// How `inventory` compares with what is recorded for its repository.
pub fn compare(base: Option<&Path>, inventory: &RepoInventory) -> RecordState {
    let Some(base) = base.filter(|_| !inventory.id.is_empty()) else {
        return RecordState::Unrecorded;
    };
    let last = history(base, &inventory.id).pop();
    let file = repo_dir(base, &inventory.id).join(format!("{}.json", inventory.digest));
    match last {
        None => RecordState::New,
        Some(line) if line.digest == inventory.digest && file.is_file() => RecordState::Unchanged,
        Some(_) => RecordState::Changed,
    }
}

/// Records `inventory` when it is not the last one recorded: its document, and a history line when the
/// digest differs from the last. The caller holds the harness root's turn.
pub fn record(base: &Path, inventory: &RepoInventory) -> Result<(), String> {
    if compare(Some(base), inventory) == RecordState::Unchanged {
        return Ok(());
    }
    let dir = repo_dir(base, &inventory.id);
    crate::materialize::write_atomic(&dir.join(format!("{}.json", inventory.digest)), to_json(inventory).as_bytes())?;
    if history(base, &inventory.id).last().is_some_and(|l| l.digest == inventory.digest) {
        return Ok(());
    }
    let line = HistoryLine { digest: inventory.digest.clone(), at: context::now(), forjen: VERSION.into() };
    let path = dir.join("history.jsonl");
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = serde_json::to_string(&line).map_err(|e| e.to_string())?;
    writeln!(file, "{text}").map_err(|e| format!("{}: {e}", path.display()))
}
