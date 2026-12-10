//! `forjen harness checkouts [ROOT]`: the checkouts of each repository `harness discover` finds: what git lists (`git worktree list`, inside
//! the root or not), what each is at and holds uncommitted, how its `forjen.lock` compares with the main
//! checkout's, which `rein ship` change it belongs to (the ship state a repository of the root keeps under
//! `.rein/ship/`) and what this machine's ledger saw run in it. Everything is read; nothing is created,
//! moved, cleaned or removed, and git takes no lock (`GIT_OPTIONAL_LOCKS=0`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use forjen_contract::harness::{CheckoutRepo, CheckoutReport, CheckoutState, DiscoveredRepo, DiscoveryState, HarnessDrift};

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
/// A `.rein` or `.rein/ship` that is a link is not followed: its ship states are not read.
pub fn rein_changes(root: &Path, repos: &[DiscoveredRepo], notes: &mut Vec<String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for repo in repos {
        let (rein, ship) = (root.join(&repo.path).join(".rein"), root.join(&repo.path).join(".rein/ship"));
        if is_link(&rein) || is_link(&ship) {
            notes.push(format!("{}: .rein/ship is a link, not followed: which rein change owns each checkout is not said", repo.path));
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&ship) else {
            continue;
        };
        let mut files: Vec<PathBuf> =
            entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json") && !is_link(p)).collect();
        files.sort();
        if files.len() > MAX_SHIP_STATES {
            notes.push(format!("{}: {} ship states, the first {MAX_SHIP_STATES} read", repo.path, files.len()));
        }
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

/// What `harness checkouts` takes.
#[derive(clap::Args)]
pub struct Given {
    #[arg(default_value = ".")]
    root: PathBuf,
    #[arg(long)]
    json: bool,
}

/// `forjen harness checkouts ROOT`, run in `dir`: exit 0, or 126 when a repository could not be judged.
pub fn command(dir: &Path, given: &Given) -> Result<i32, String> {
    let (root, shown, json) = (dir.join(&given.root), given.root.display().to_string(), given.json);
    let (root, shown) = (root.as_path(), shown.as_str());
    let found = super::discover::run(root, shown)?;
    let report = report(root, shown, &found.repos);
    if json {
        print!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())? + "\n");
    } else {
        print!("{}", to_text(&report));
    }
    Ok(if found.repos.iter().any(|r| r.state == DiscoveryState::Unable) { 126 } else { 0 })
}

/// The checkouts of every repository that could be judged, read a few repositories at a time.
pub fn report(root: &Path, shown: &str, repos: &[DiscoveredRepo]) -> CheckoutReport {
    let mut unknowns =
        vec!["activity is this machine's ledger only: a checkout used on another machine, or by work not run under FORJEN, reads as idle".into()];
    let (activity, rein) = (Activity::read(), rein_changes(root, repos, &mut unknowns));
    let judged: Vec<&DiscoveredRepo> = repos.iter().filter(|r| r.state != DiscoveryState::Unable).collect();
    let per = judged.len().div_ceil(READERS).max(1);
    let read: Vec<(CheckoutRepo, Option<String>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = judged
            .chunks(per)
            .map(|group| {
                let (activity, rein) = (&activity, &rein);
                scope.spawn(move || {
                    group
                        .iter()
                        .map(|r| {
                            let (checkouts, note) = of(&root.join(&r.path), activity, rein);
                            (CheckoutRepo { path: r.path.clone(), checkouts }, note.map(|n| format!("{}: {n}", r.path)))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
    });
    let (read, notes): (Vec<CheckoutRepo>, Vec<Option<String>>) = read.into_iter().unzip();
    unknowns.extend(notes.into_iter().flatten());
    let unable = repos.iter().filter(|r| r.state == DiscoveryState::Unable).count();
    if unable > 0 {
        unknowns.push(format!("{unable} repository(ies) could not be judged: their checkouts are not listed"));
    }
    CheckoutReport { schema: forjen_contract::SCHEMA, forjen: crate::context::VERSION.into(), root: shown.into(), repos: read, unknowns }
}

fn to_text(report: &CheckoutReport) -> String {
    let all: Vec<&CheckoutState> = report.repos.iter().flat_map(|r| &r.checkouts).collect();
    let mut out = format!("{} checkouts of {} repositories under {}\n", all.len(), report.repos.len(), report.root);
    for repo in &report.repos {
        out.push_str(&format!("\n{}\n", repo.path));
        out.push_str(&checkouts_text(&repo.checkouts));
    }
    for unknown in &report.unknowns {
        out.push_str(&format!("\nunknown: {unknown}\n"));
    }
    out
}

/// One line per checkout, after a count of those that hold work, drift or were not seen running.
fn checkouts_text(checkouts: &[CheckoutState]) -> String {
    let count = |f: &dyn Fn(&&CheckoutState) -> bool| checkouts.iter().filter(f).count();
    let mut out = format!(
        "  checkouts: {} ({} with uncommitted work, {} whose harness differs from the main checkout's, {} missing, {} with no run here in 30 days)\n",
        checkouts.len(),
        count(&|c| c.changes.is_some_and(|n| n > 0)),
        count(&|c| c.harness == HarnessDrift::Differs),
        count(&|c| c.missing),
        count(&|c| c.runs == 0),
    );
    for c in checkouts {
        let mut notes = Vec::new();
        notes.push(if c.branch.is_empty() { format!("detached at {}", &c.head[..12.min(c.head.len())]) } else { c.branch.clone() });
        if c.main {
            notes.push("main".into());
        }
        match c.changes {
            Some(n) if n > 0 => notes.push(format!("{n} uncommitted")),
            None if !c.missing => notes.push("not readable".into()),
            _ => {}
        }
        if c.missing {
            notes.push("missing: git still lists it".into());
        }
        if c.harness == HarnessDrift::Differs {
            notes.push("harness differs".into());
        }
        if !c.rein_change.is_empty() {
            notes.push(format!("rein {}", c.rein_change));
        }
        notes.push(if c.runs == 0 { "no run seen".into() } else { format!("{} run(s)", c.runs) });
        out.push_str(&format!("    {}  {}\n", c.path, notes.join(", ")));
    }
    out
}

/// The checkouts of the repository at `dir`, the main one first (git lists it first).
/// With what was not read, said: git could not list them, or more than the bound.
pub fn of(dir: &Path, activity: &Activity, rein: &BTreeMap<String, String>) -> (Vec<CheckoutState>, Option<String>) {
    let Ok(Some(repo)) = forjen_static::vcs::Repo::discover(dir) else {
        return (Vec::new(), Some("git could not read the repository: its checkouts are not listed".into()));
    };
    let records = repo.worktree_records();
    // A bare repository has no main checkout: no worktree's harness is compared with another's.
    let has_main = records.first().is_some_and(|r| !r.bare);
    let records: Vec<&forjen_static::vcs::WorktreeRecord> = records.iter().filter(|r| !r.bare).collect();
    let note = (records.len() > MAX_CHECKOUTS).then(|| format!("{} checkouts, the first {MAX_CHECKOUTS} listed", records.len()));
    let lock = |path: &str| forjen_static::safe::read_text(Path::new(path), LOCK_FILE, forjen_static::safe::MAX_FILE_BYTES);
    let main_lock = records.first().filter(|_| has_main).and_then(|main| lock(&main.path));
    let checkouts = records
        .iter()
        .take(MAX_CHECKOUTS)
        .enumerate()
        .map(|(at, record)| {
            let main = has_main && at == 0;
            let own = if record.missing { None } else { lock(&record.path) };
            let harness = match (main, &own, &main_lock) {
                (true, _, _) => HarnessDrift::Same,
                _ if record.missing || !has_main => HarnessDrift::Unknown,
                (_, Some(a), Some(b)) if a == b => HarnessDrift::Same,
                (_, Some(_), Some(_)) => HarnessDrift::Differs,
                (_, None, None) => HarnessDrift::Absent,
                _ => HarnessDrift::Unknown,
            };
            let (runs, last_run) = activity.of(&record.path);
            CheckoutState {
                path: record.path.clone(),
                main,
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
        .collect();
    (checkouts, note)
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
        let (found, note) = of(&main, &Activity::default(), &rein);
        assert_eq!(note, None);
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

    #[test]
    fn a_bare_repository_has_no_main_checkout_to_compare_with() {
        let tmp = tempfile::tempdir().unwrap();
        let seed = tmp.path().join("seed");
        std::fs::create_dir(&seed).unwrap();
        git(&seed, &["init", "-q", "-b", "main"]);
        git(&seed, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "one"]);
        let bare = tmp.path().join("repo.git");
        git(tmp.path(), &["clone", "-q", "--bare", seed.to_str().unwrap(), bare.to_str().unwrap()]);
        for name in ["a", "b"] {
            git(&bare, &["worktree", "add", "-q", "--detach", tmp.path().join(name).to_str().unwrap()]);
        }
        let (found, note) = of(&tmp.path().join("a"), &Activity::default(), &BTreeMap::new());
        assert_eq!(note, None);
        assert_eq!(found.len(), 2, "the bare repository is not a checkout: {found:?}");
        assert!(found.iter().all(|c| !c.main && c.harness == HarnessDrift::Unknown), "{found:?}");
    }
}
