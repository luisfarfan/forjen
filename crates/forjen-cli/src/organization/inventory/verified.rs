//! Which tasks and suites this machine has seen pass on the content they now have, joined at reading time
//! and never recorded. This is an observed passing run, not a certification (`forjen verify` certifies:
//! effectiveness, the exact tree). A run of the engine's ledger counts for an entry when it passed, ran in
//! the entry's own directory (the repository, or a suite's `cwd` in it: a run in a member or a nested
//! repository is another project), on the commit the repository is at now, with nothing uncommitted then
//! and nothing uncommitted now (an edit after the run is content it never saw), and its command is the
//! entry's invocation or its text. The ledger
//! keeps only a digest of each command line, so the join compares digests: the line as `forjen run --
//! "<text>"` and `forjen verify` launch it (`/bin/sh -c <text>`), and as separate words (`forjen run --
//! pnpm run test`). A machine with no ledger verifies nothing; that is not an error.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use forjen_contract::inventory::RepoInventory;
use forjen_contract::run::RunState;

/// A passed run as the join reads it.
pub struct Passed {
    pub cwd: String,
    /// The digest of its command.
    pub command: String,
    /// The commit it ran on, and whether anything was uncommitted.
    pub commit: String,
    pub dirty: bool,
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
    runs.into_iter().map(|r| Passed { cwd: r.cwd, command: r.command, commit: r.code.commit, dirty: r.code.dirty }).collect()
}

/// The digests a command text is recorded under.
fn digests(text: &str) -> [String; 2] {
    let argv = |words: Vec<&str>| forjen_static::packs::sha256_hex(words.join("\0").as_bytes())[..16].to_string();
    [argv(vec!["/bin/sh", "-c", text]), argv(text.split_whitespace().collect())]
}

/// The commit the repository at `dir` is at, when nothing in it is uncommitted; read only when a run there
/// could verify something. A tree with changes, or one git cannot read, has no commit a run could prove.
fn head(dir: &Path) -> Option<String> {
    let git = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(dir).args(args).output().ok().filter(|o| o.status.success());
    let status = git(&["status", "--porcelain"])?;
    if !status.stdout.is_empty() {
        return None;
    }
    let out = git(&["rev-parse", "HEAD"])?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The tasks (`runner:name`) and suites of `inventory` that a passed run in `dir` verified, sorted.
pub fn of(inventory: &RepoInventory, dir: &Path, runs: &[Passed]) -> Vec<String> {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let candidates: Vec<&Passed> = runs.iter().filter(|r| !r.dirty && !r.commit.is_empty() && Path::new(&r.cwd).starts_with(&dir)).collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    of_commit(inventory, &dir, &candidates, head(&dir).as_deref())
}

fn of_commit(inventory: &RepoInventory, dir: &Path, runs: &[&Passed], head: Option<&str>) -> Vec<String> {
    let Some(head) = head else {
        return Vec::new();
    };
    let at = |cwd: &str| -> PathBuf { if cwd.is_empty() || cwd == "." { dir.to_path_buf() } else { dir.join(cwd) } };
    let ran = |cwd: &str, texts: &[&str]| {
        let here = at(cwd);
        let seen: BTreeSet<&str> = runs.iter().filter(|r| r.commit == head && Path::new(&r.cwd) == here).map(|r| r.command.as_str()).collect();
        texts.iter().filter(|t| !t.trim().is_empty()).flat_map(|t| digests(t)).any(|d| seen.contains(d.as_str()))
    };
    let tasks = inventory.tasks.iter().filter(|t| ran("", &[&t.invocation, &t.run])).map(|t| format!("{}:{}", t.runner, t.name));
    let suites = inventory.suites.iter().filter(|s| ran(&s.cwd, &[&s.run])).map(|s| s.name.clone());
    tasks.chain(suites).collect::<BTreeSet<_>>().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use forjen_contract::inventory::{Suite, TaskEntry};

    #[test]
    fn a_clean_passed_run_of_the_same_command_in_the_same_directory_on_this_commit_verifies() {
        let dir = std::path::PathBuf::from("/repo");
        let task = TaskEntry {
            runner: "npm".into(),
            name: "test".into(),
            run: "vitest run".into(),
            invocation: "pnpm run test".into(),
            ..Default::default()
        };
        let suite = Suite { name: "npm:test".into(), run: "pnpm run test".into(), ..Default::default() };
        let inventory = RepoInventory { tasks: vec![task], suites: vec![suite], ..Default::default() };
        let run = |cwd: &str, text: &str, commit: &str, form: usize| Passed {
            cwd: cwd.into(),
            command: digests(text)[form].clone(),
            commit: commit.into(),
            dirty: false,
        };
        let check = |r: Passed| of_commit(&inventory, &dir, &[&r], Some("c1"));
        assert_eq!(check(run("/repo", "pnpm run test", "c1", 0)), ["npm:test"], "the task and the suite, once");
        assert_eq!(check(run("/repo", "pnpm run test", "c1", 1)), ["npm:test"], "the separate-words form");
        assert!(check(run("/repo", "pnpm run test", "c0", 0)).is_empty(), "another commit may have defined the task otherwise");
        assert!(check(run("/repo/packages/a", "pnpm run test", "c1", 0)).is_empty(), "a member is another project");
        assert!(check(run("/elsewhere", "pnpm run test", "c1", 0)).is_empty(), "another repository's run");
        assert!(check(run("/repo", "pnpm run lint", "c1", 0)).is_empty(), "another command");
        assert!(of_commit(&inventory, &dir, &[], Some("c1")).is_empty(), "no ledger");
        let dirty = Passed { dirty: true, ..run("/repo", "pnpm run test", "c1", 0) };
        assert!(of(&inventory, &dir, &[dirty]).is_empty(), "uncommitted changes ran");
    }
}
