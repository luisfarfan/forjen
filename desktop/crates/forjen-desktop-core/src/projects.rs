//! The projects the desktop knows: the repositories the history of runs names, and the ones a person
//! added. A project is found, never invented: each says where it was seen.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::model::run::{Outcome, Run};

#[derive(Clone, Debug, Default, PartialEq)]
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

/// An organization's repositories (name, folder on this machine), each with what the history read says of
/// it: its runs, failures and machines when a run names its folder or its repository's name (runs are
/// usually made in a worktree elsewhere, under the same repository name, matched when no other project has
/// it), none when no run does (a repository
/// the history does not name is not a project with nothing to report: its `last_activity` stays unknown).
pub fn of_repositories(projects: &[Project], repos: &[(String, PathBuf)]) -> Vec<Project> {
    repos
        .iter()
        .map(|(name, path)| {
            // By name only when one project of the history has it: two repositories of that name (two
            // organizations' `api`) are not told apart, so neither is credited with the other's runs.
            let by_name = || {
                let mut named = projects.iter().filter(|p| p.name == *name);
                named.next().filter(|_| named.next().is_none())
            };
            match projects.iter().find(|p| p.worktrees.iter().any(|w| w == path)).or_else(by_name) {
                Some(p) => Project { name: name.clone(), worktrees: vec![path.clone()], ..p.clone() },
                None => Project {
                    name: name.clone(),
                    worktrees: vec![path.clone()],
                    runs: 0,
                    failed: 0,
                    machine_failures: 0,
                    last_activity: None,
                    added_by_hand: false,
                    machines: Vec::new(),
                },
            }
        })
        .collect()
}

/// Of `repos`, the one with the most recent run on this machine: a run counts for a repository when one
/// of its working trees lies under the repository's path. Paths only, never the disk: the window's thread
/// asks it. `None` when no run names any of them.
pub fn most_recent(repos: &[&std::path::Path], projects: &[Project]) -> Option<usize> {
    let activity = |path: &std::path::Path| {
        projects
            .iter()
            .filter(|p| p.worktrees.iter().any(|w| w.starts_with(path)))
            .filter_map(|p| p.last_activity)
            .fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))))
    };
    repos.iter().enumerate().filter_map(|(i, r)| activity(r).map(|t| (t, i))).max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, i)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(repo: &str, worktree: &str, at: f64, state: &str) -> Run {
        serde_json::from_str(&format!(r#"{{"id":"ab{at}","state":"{state}","requested":{at},"code":{{"repo":"{repo}","worktree":"{worktree}"}}}}"#))
            .unwrap()
    }

    #[test]
    fn the_repository_opened_for_a_person_is_the_one_last_worked_on() {
        let project = |tree: &str, at: Option<f64>| Project { worktrees: vec![PathBuf::from(tree)], last_activity: at, ..Default::default() };
        let projects = [project("/w/api/.worktrees/a", Some(5.0)), project("/w/web", Some(9.0)), project("/w/old", None)];
        let (api, web, old) = (std::path::Path::new("/w/api"), std::path::Path::new("/w/web"), std::path::Path::new("/w/old"));
        assert_eq!(most_recent(&[api, web, old], &projects), Some(1), "the latest run wins");
        assert_eq!(most_recent(&[api, old], &projects), Some(0), "a worktree under the repository counts for it");
        assert_eq!(most_recent(&[old], &projects), None, "no run recorded: nothing to prefer");
        // `/w/web` is not under `/w/we`: a prefix of the text is not a folder above it.
        assert_eq!(most_recent(&[std::path::Path::new("/w/we")], &projects), None);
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

    #[test]
    fn an_organization_s_repositories_carry_what_the_history_says_and_nothing_else() {
        let seen = Project {
            name: "api-wt".into(),
            worktrees: vec!["/w/api".into(), "/w/api-wt".into()],
            runs: 7,
            failed: 2,
            machine_failures: 0,
            last_activity: Some(10.0),
            added_by_hand: false,
            machines: vec!["local".into()],
        };
        let other = Project { name: "rein".into(), worktrees: vec!["/w/rein".into()], ..seen.clone() };
        let list = of_repositories(&[seen, other], &[("api".into(), "/w/api".into()), ("web".into(), "/w/web".into())]);
        assert_eq!(list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["api", "web"], "only the organization's, never rein");
        assert_eq!((list[0].runs, list[0].failed), (7, 2));
        assert_eq!(list[0].worktrees, [PathBuf::from("/w/api")], "the organization's folder, not another worktree");
        assert_eq!((list[1].runs, list[1].last_activity), (0, None), "a repository no run names has no activity to show");
        // Runs made in a worktree elsewhere, under the repository's name, are the repository's.
        let elsewhere = Project { name: "api".into(), worktrees: vec!["/o/hotfix".into()], ..Project::clone(&list[0]) };
        let list = of_repositories(&[elsewhere], &[("api".into(), "/w/api".into())]);
        assert_eq!((list[0].runs, list[0].worktrees.clone()), (7, vec![PathBuf::from("/w/api")]));
    }
}
