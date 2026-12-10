//! The checkouts of each repository `harness discover` found: what git lists (`git worktree list`, inside
//! the root or not), what each is at and holds uncommitted, how its `forjen.lock` compares with the main
//! checkout's, which `rein ship` change it belongs to (the ship state a repository of the root keeps under
//! `.rein/ship/`) and what this machine's ledger saw run in it. Everything is read; nothing is created,
//! moved, cleaned or removed, and git takes no lock (`GIT_OPTIONAL_LOCKS=0`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use forjen_contract::harness::{CheckoutState, DiscoveredRepo, HarnessDrift};

use crate::context::LOCK_FILE;

/// How many checkouts of one repository are read, and how many ship states of one repository.
const MAX_CHECKOUTS: usize = 200;
const MAX_SHIP_STATES: usize = 500;
/// The window of activity.
const WINDOW_SECONDS: f64 = 30.0 * 86_400.0;

/// What this machine's ledger saw in each worktree (by its path): runs in the window, and the last.
#[derive(Default)]
pub struct Activity(BTreeMap<String, (u32, f64)>);

impl Activity {
    /// Read-only; empty when there is no ledger.
    pub fn read() -> Activity {
        let Ok(queue) = crate::context::queue() else {
            return Activity::default();
        };
        let Ok(Some(store)) = forjen_engine::store::Store::read_only(&queue.dir) else {
            return Activity::default();
        };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        let rows = forjen_engine::ledger::worktree_activity(store.conn(), now - WINDOW_SECONDS).unwrap_or_default();
        let seen = rows.into_iter().map(|(tree, runs, last)| (tree, (runs, last))).collect();
        Activity(seen)
    }

    fn of(&self, path: &str) -> (u32, Option<i64>) {
        let real = Path::new(path).canonicalize().ok().map(|p| p.display().to_string());
        let found = self.0.get(path).or_else(|| real.as_deref().and_then(|r| self.0.get(r)));
        found.map_or((0, None), |(runs, last)| (*runs, Some(*last as i64)))
    }
}

/// The worktree paths each `rein ship` change of the root's repositories names, by path.
pub fn rein_changes(root: &Path, repos: &[DiscoveredRepo]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for repo in repos {
        let ship = root.join(&repo.path).join(".rein/ship");
        let Ok(entries) = std::fs::read_dir(&ship) else {
            continue;
        };
        let mut files: Vec<PathBuf> =
            entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json") && !is_link(p)).collect();
        files.sort();
        for file in files.into_iter().take(MAX_SHIP_STATES) {
            let rel = file.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            let Some(text) = forjen_static::safe::read_text(&ship, &rel, forjen_static::safe::MAX_FILE_BYTES) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            let change = value.get("change").and_then(|c| c.as_str()).unwrap_or_default();
            for path in value.get("worktree_paths").and_then(|p| p.as_object()).into_iter().flat_map(|p| p.values()) {
                if let (Some(path), false) = (path.as_str(), change.is_empty()) {
                    out.insert(path.to_string(), change.to_string());
                }
            }
        }
    }
    out
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// How many repositories are read at once: each read is git processes, so a few in parallel hide their
/// latency without crowding the machine.
const READERS: usize = 8;

/// The checkouts of every repository that could be judged, read a few repositories at a time.
pub fn fill(root: &Path, repos: &mut [DiscoveredRepo], activity: &Activity, rein: &BTreeMap<String, String>) {
    let judged: Vec<&mut DiscoveredRepo> = repos.iter_mut().filter(|r| r.state != forjen_contract::harness::DiscoveryState::Unable).collect();
    let per = judged.len().div_ceil(READERS).max(1);
    let mut groups: Vec<Vec<&mut DiscoveredRepo>> = Vec::new();
    for repo in judged {
        match groups.last_mut() {
            Some(group) if group.len() < per => group.push(repo),
            _ => groups.push(vec![repo]),
        }
    }
    std::thread::scope(|scope| {
        for group in groups {
            scope.spawn(move || {
                for repo in group {
                    repo.checkouts = of(&root.join(&repo.path), activity, rein);
                }
            });
        }
    });
}

/// The checkouts of the repository at `dir`, the main one first (git lists it first).
pub fn of(dir: &Path, activity: &Activity, rein: &BTreeMap<String, String>) -> Vec<CheckoutState> {
    let Ok(Some(repo)) = forjen_static::vcs::Repo::discover(dir) else {
        return Vec::new();
    };
    let records = repo.worktree_records();
    let lock = |path: &str| forjen_static::safe::read_text(Path::new(path), LOCK_FILE, forjen_static::safe::MAX_FILE_BYTES);
    let main_lock = records.first().and_then(|main| lock(&main.path));
    records
        .iter()
        .take(MAX_CHECKOUTS)
        .enumerate()
        .map(|(at, record)| {
            let own = if record.missing { None } else { lock(&record.path) };
            let harness = match (at == 0, &own, &main_lock) {
                (true, _, _) => HarnessDrift::Same,
                _ if record.missing => HarnessDrift::Unknown,
                (_, Some(a), Some(b)) if a == b => HarnessDrift::Same,
                (_, Some(_), Some(_)) => HarnessDrift::Differs,
                (_, None, None) => HarnessDrift::Absent,
                _ => HarnessDrift::Unknown,
            };
            let (runs, last_run) = activity.of(&record.path);
            CheckoutState {
                path: record.path.clone(),
                main: at == 0,
                branch: record.branch.clone(),
                head: record.head.clone(),
                changes: if record.missing { None } else { forjen_static::vcs::changed_paths(Path::new(&record.path)) },
                missing: record.missing,
                locked: record.locked,
                harness,
                rein_change: rein.get(&record.path).cloned().unwrap_or_default(),
                runs,
                last_run,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git").arg("-C").arg(dir).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").status().unwrap().success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn each_checkout_says_where_it_is_what_it_holds_and_whether_its_harness_differs() {
        let tmp = tempfile::tempdir().unwrap();
        let main = tmp.path().join("main");
        std::fs::create_dir(&main).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        std::fs::write(main.join(LOCK_FILE), "{\"v\":1}").unwrap();
        git(&main, &["add", "."]);
        git(&main, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "one"]);
        let linked = tmp.path().join("elsewhere/feature");
        git(&main, &["worktree", "add", "-q", "-b", "feature", linked.to_str().unwrap()]);
        std::fs::write(linked.join(LOCK_FILE), "{\"v\":2}").unwrap();
        std::fs::write(linked.join("new.txt"), "x").unwrap();
        let gone = tmp.path().join("gone");
        git(&main, &["worktree", "add", "-q", "--detach", gone.to_str().unwrap()]);
        std::fs::remove_dir_all(&gone).unwrap();

        let rein = BTreeMap::from([(linked.canonicalize().unwrap().display().to_string(), "add-feature".to_string())]);
        let found = of(&main, &Activity::default(), &rein);
        type Seen<'a> = (bool, &'a str, Option<u32>, bool, HarnessDrift, &'a str);
        let summary: Vec<Seen> = found.iter().map(|c| (c.main, c.branch.as_str(), c.changes, c.missing, c.harness, c.rein_change.as_str())).collect();
        assert_eq!(
            summary,
            [
                (true, "main", Some(0), false, HarnessDrift::Same, ""),
                (false, "feature", Some(2), false, HarnessDrift::Differs, "add-feature"),
                (false, "", None, true, HarnessDrift::Unknown, ""),
            ],
            "a checkout outside the root is found; a detached one has no branch; a gone one is said, not removed"
        );
        assert!(Path::new(&found[2].path).parent().unwrap().exists() && !Path::new(&found[2].path).exists());
        git(&main, &["worktree", "list"]);
    }
}
