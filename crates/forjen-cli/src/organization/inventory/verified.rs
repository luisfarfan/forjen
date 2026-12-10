//! Which tasks and suites this machine has seen pass, joined at reading time and never recorded: a run
//! of the engine's ledger verifies an entry when it passed, ran in the repository (its working directory
//! is the repository or under it), and its command is the entry's invocation or its text. The ledger keeps
//! only a digest of each command line, so the join compares digests: the line as `forjen run -- "<text>"`
//! and `forjen verify` launch it (`/bin/sh -c <text>`), and as separate words (`forjen run -- pnpm run
//! test`). A machine with no ledger verifies nothing; that is not an error.

use std::collections::BTreeSet;
use std::path::Path;

use forjen_contract::inventory::RepoInventory;
use forjen_contract::run::RunState;

/// A passed run as the join reads it: its working directory and the digest of its command.
pub struct Passed {
    pub cwd: String,
    pub command: String,
}

/// How many passed runs are read, newest first.
const MAX_RUNS: u32 = 5_000;

/// The passed runs of this machine's ledger. Opened read-only; none when it cannot be read.
pub fn passed_runs() -> Vec<Passed> {
    let Ok(queue) = crate::context::queue() else {
        return Vec::new();
    };
    let Ok(Some(store)) = forjen_engine::store::Store::read_only(&queue.dir) else {
        return Vec::new();
    };
    let filter = forjen_engine::ledger::Filter { state: Some(RunState::Passed), limit: MAX_RUNS, ..Default::default() };
    let runs = forjen_engine::ledger::list(store.conn(), &filter).unwrap_or_default();
    runs.into_iter().map(|r| Passed { cwd: r.cwd, command: r.command }).collect()
}

/// The digests a command text is recorded under.
fn digests(text: &str) -> [String; 2] {
    let argv = |words: Vec<&str>| forjen_static::packs::sha256_hex(words.join("\0").as_bytes())[..16].to_string();
    [argv(vec!["/bin/sh", "-c", text]), argv(text.split_whitespace().collect())]
}

/// The tasks (`runner:name`) and suites of `inventory` that a passed run in `dir` verified, sorted.
pub fn of(inventory: &RepoInventory, dir: &Path, runs: &[Passed]) -> Vec<String> {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let seen: BTreeSet<&str> = runs.iter().filter(|r| !r.cwd.is_empty() && Path::new(&r.cwd).starts_with(&dir)).map(|r| r.command.as_str()).collect();
    if seen.is_empty() {
        return Vec::new();
    }
    let ran = |texts: &[&str]| texts.iter().filter(|t| !t.trim().is_empty()).flat_map(|t| digests(t)).any(|d| seen.contains(d.as_str()));
    let tasks = inventory.tasks.iter().filter(|t| ran(&[&t.invocation, &t.run])).map(|t| format!("{}:{}", t.runner, t.name));
    let suites = inventory.suites.iter().filter(|s| ran(&[&s.run])).map(|s| s.name.clone());
    tasks.chain(suites).collect::<BTreeSet<_>>().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use forjen_contract::inventory::{Suite, TaskEntry};

    #[test]
    fn a_passed_run_in_the_repository_verifies_by_its_command_digest() {
        let dir = tempfile::tempdir().unwrap();
        let task = TaskEntry {
            runner: "npm".into(),
            name: "test".into(),
            run: "vitest run".into(),
            invocation: "pnpm run test".into(),
            ..Default::default()
        };
        let suite = Suite { name: "npm:test".into(), run: "pnpm run test".into(), ..Default::default() };
        let inventory = RepoInventory { tasks: vec![task], suites: vec![suite], ..Default::default() };
        let here = dir.path().canonicalize().unwrap().join("web").to_string_lossy().into_owned();
        let run = |cwd: &str, text: &str| Passed { cwd: cwd.into(), command: digests(text)[0].clone() };
        assert_eq!(of(&inventory, dir.path(), &[run(&here, "pnpm run test")]), ["npm:test"]);
        assert!(of(&inventory, dir.path(), &[run("/elsewhere", "pnpm run test")]).is_empty(), "another repository's run");
        assert!(of(&inventory, dir.path(), &[run(&here, "pnpm run lint")]).is_empty(), "another command");
        assert!(of(&inventory, dir.path(), &[]).is_empty(), "no ledger");
    }
}
