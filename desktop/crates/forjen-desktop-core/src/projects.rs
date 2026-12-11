//! The projects the desktop knows: the repositories the history of runs names, and the ones a person
//! added. A project is found, never invented: each says where it was seen.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::model::run::{Outcome, Run};

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub name: String,
    /// Working trees seen, newest activity first.
    pub worktrees: Vec<PathBuf>,
    pub runs: usize,
    pub failed: usize,
    pub machine_failures: usize,
    pub last_activity: Option<f64>,
    pub added_by_hand: bool,
    /// Machines whose history names it.
    pub machines: Vec<String>,
}

impl Project {
    /// The directory to ask about it: a working tree that still exists.
    pub fn root(&self) -> Option<&PathBuf> {
        self.worktrees.iter().find(|p| p.is_dir())
    }
}

#[derive(Default)]
struct Seen {
    worktrees: Vec<(PathBuf, f64)>,
    runs: usize,
    failed: usize,
    machine_failures: usize,
    last: Option<f64>,
    machines: Vec<String>,
    by_hand: bool,
}

fn name_of(path: &std::path::Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// Builds the list from histories (machine name, runs) and the folders added by hand.
pub fn discover(histories: &[(&str, &[Arc<Run>])], added: &[PathBuf]) -> Vec<Project> {
    let mut seen: BTreeMap<String, Seen> = BTreeMap::new();
    for (machine, runs) in histories {
        for run in runs.iter().filter(|r| !r.code.repo.is_empty()) {
            let entry = seen.entry(run.code.repo.clone()).or_default();
            entry.runs += 1;
            entry.failed += usize::from(run.outcome() == Outcome::Failed);
            entry.machine_failures += usize::from(run.machine_failure());
            entry.last = Some(entry.last.map_or(run.requested, |l| l.max(run.requested)));
            if !entry.machines.iter().any(|m| m == machine) {
                entry.machines.push((*machine).to_owned());
            }
            if !run.code.worktree.is_empty() && *machine == "local" {
                let path = PathBuf::from(&run.code.worktree);
                match entry.worktrees.iter_mut().find(|(p, _)| *p == path) {
                    Some((_, at)) => *at = at.max(run.requested),
                    None => entry.worktrees.push((path, run.requested)),
                }
            }
        }
    }
    for path in added {
        // A folder the history already names under its repository's name is that project, not a second one.
        if let Some(entry) = seen.values_mut().find(|e| e.worktrees.iter().any(|(p, _)| p == path)) {
            entry.by_hand = true;
            continue;
        }
        let entry = seen.entry(name_of(path)).or_default();
        entry.by_hand = true;
        if !entry.worktrees.iter().any(|(p, _)| p == path) {
            entry.worktrees.insert(0, (path.clone(), f64::MAX));
        }
    }
    let mut projects: Vec<Project> = seen
        .into_iter()
        .map(|(name, mut s)| {
            s.worktrees.sort_by(|a, b| b.1.total_cmp(&a.1));
            Project {
                name,
                worktrees: s.worktrees.into_iter().map(|(p, _)| p).collect(),
                runs: s.runs,
                failed: s.failed,
                machine_failures: s.machine_failures,
                last_activity: s.last,
                added_by_hand: s.by_hand,
                machines: s.machines,
            }
        })
        .collect();
    projects.sort_by(|a, b| b.last_activity.unwrap_or(0.0).total_cmp(&a.last_activity.unwrap_or(0.0)).then_with(|| a.name.cmp(&b.name)));
    projects
}

/// The name the history gives the repository at `path` (one of its working trees), else the folder's.
pub fn project_name(projects: &[Project], path: &std::path::Path) -> String {
    projects
        .iter()
        .find(|p| p.worktrees.iter().any(|w| w == path))
        .map(|p| p.name.clone())
        .unwrap_or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(repo: &str, worktree: &str, at: f64, state: &str) -> Run {
        serde_json::from_str(&format!(r#"{{"id":"ab{at}","state":"{state}","requested":{at},"code":{{"repo":"{repo}","worktree":"{worktree}"}}}}"#))
            .unwrap()
    }

    #[test]
    fn a_folder_added_by_hand_that_the_history_names_is_one_project() {
        let local: Vec<Arc<Run>> = vec![Arc::new(run("forjen", "/w/periwinkle", 10.0, "passed"))];
        let projects = discover(&[("local", &local)], &[PathBuf::from("/w/periwinkle")]);
        assert_eq!(projects.len(), 1, "one path, one project");
        assert_eq!(projects[0].name, "forjen");
        assert!(projects[0].added_by_hand);
    }

    #[test]
    fn projects_come_from_the_history_and_from_hand() {
        let local: Vec<Arc<Run>> =
            [run("forjen", "/w/forjen", 10.0, "passed"), run("forjen", "/w/forjen-b", 20.0, "failed"), run("api", "/w/api", 5.0, "passed")]
                .map(Arc::new)
                .into();
        let legion = vec![Arc::new(run("api", "/l/api", 30.0, "passed"))];
        let projects = discover(&[("local", &local), ("legion", &legion)], &[PathBuf::from("/w/new-thing")]);
        let names: Vec<&str> = projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["api", "forjen", "new-thing"]);
        let forjen = &projects[1];
        assert_eq!(forjen.worktrees, [PathBuf::from("/w/forjen-b"), PathBuf::from("/w/forjen")]);
        assert_eq!((forjen.runs, forjen.failed), (2, 1));
        assert_eq!(projects[0].machines, ["local", "legion"]);
        assert_eq!(projects[0].worktrees, [PathBuf::from("/w/api")], "a remote's paths are not this machine's");
        assert!(projects[2].added_by_hand && projects[2].runs == 0);
    }
}
