//! Projections for Governance and Skills, from FORJEN's documents only: which repositories of a fleet
//! consume a pack and at which version, and what a proposal changes in its pack. Nothing here decides; it
//! groups what FORJEN reported.

use crate::i18n::later;
use crate::model::lab::{FleetReport, PackCatalog, Proposal};

/// One repository of the fleet that receives a pack.
#[derive(Clone, Debug, PartialEq)]
pub struct Consumer {
    pub repo: String,
    pub installed: String,
    pub locked: String,
    /// The repository's state in the fleet (`current`, `drift`, `unable`).
    pub state: String,
    /// The version the repository holds is not the one this machine holds.
    pub behind: bool,
}

/// The repositories of `fleet` that list `pack`, with the version each holds against `current`.
pub fn consumers(fleet: &FleetReport, pack: &str, current: &str) -> Vec<Consumer> {
    let mut list: Vec<Consumer> = fleet
        .repos
        .iter()
        .filter_map(|repo| {
            let held = repo.packs.iter().find(|p| p.name == pack)?;
            let version = if held.locked.is_empty() { &held.installed } else { &held.locked };
            Some(Consumer {
                repo: repo.name.clone(),
                installed: held.installed.clone(),
                locked: held.locked.clone(),
                state: repo.state.clone(),
                behind: !current.is_empty() && !version.is_empty() && version != current,
            })
        })
        .collect();
    list.sort_by(|a, b| b.behind.cmp(&a.behind).then_with(|| a.repo.cmp(&b.repo)));
    list
}

/// How a fleet stands, in counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FleetSummary {
    pub current: usize,
    pub drift: usize,
    pub unable: usize,
}

pub fn summary(fleet: &FleetReport) -> FleetSummary {
    let mut s = FleetSummary::default();
    for repo in &fleet.repos {
        match repo.state.as_str() {
            "current" | "ok" => s.current += 1,
            "unable" | "error" | "missing" => s.unable += 1,
            _ => s.drift += 1,
        }
    }
    s
}

/// What a proposal changes, file by file: added, changed (another digest) or removed, against the files
/// of its pack's skill as the catalogue lists them. The contents are not in any contract: digests only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub change: &'static str,
}

pub fn proposal_changes(p: &Proposal) -> Vec<FileChange> {
    let mut changes: Vec<FileChange> = p
        .files
        .iter()
        .filter_map(|f| f.get("path").and_then(|v| v.as_str()))
        .map(|path| FileChange { path: path.to_owned(), change: if p.kind == "create" { later("added") } else { later("written") } })
        .collect();
    changes.extend(p.removes.iter().map(|path| FileChange { path: path.clone(), change: later("removed") }));
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    changes
}

/// The skills of every pack, to search: `(pack, skill)`.
pub fn skills_of(catalog: &PackCatalog) -> Vec<(String, String)> {
    catalog.packs.iter().flat_map(|p| p.skills.iter().map(move |s| (p.name.clone(), s.clone()))).collect()
}

/// Whether a repository of the fleet is shown in a group of [`by_version`]: current (or `ok`) and with a
/// pack. Every other one is shown on its own, so none goes unnamed.
pub fn grouped(repo: &crate::model::lab::FleetRepo) -> bool {
    matches!(repo.state.as_str(), "current" | "ok") && !repo.packs.is_empty()
}

/// Repositories of a fleet that have the same pack at the same versions: one line instead of one card
/// per repository.
#[derive(Clone, Debug, PartialEq)]
pub struct Same {
    pub pack: String,
    pub installed: String,
    pub locked: String,
    pub owner: String,
    pub repos: Vec<String>,
}

/// The fleet's current repositories grouped by pack and version, most repositories first. A repository
/// that drifted or could not be judged is not grouped: it is shown on its own.
pub fn by_version(fleet: &FleetReport) -> Vec<Same> {
    let mut groups: Vec<Same> = Vec::new();
    for repo in fleet.repos.iter().filter(|r| grouped(r)) {
        for p in &repo.packs {
            match groups.iter_mut().find(|g| g.pack == p.name && g.installed == p.installed && g.locked == p.locked && g.owner == p.owner) {
                Some(g) => g.repos.push(repo.name.clone()),
                None => groups.push(Same {
                    pack: p.name.clone(),
                    installed: p.installed.clone(),
                    locked: p.locked.clone(),
                    owner: p.owner.clone(),
                    repos: vec![repo.name.clone()],
                }),
            }
        }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.repos.len()));
    groups
}

#[cfg(test)]
mod tests {
    #[test]
    fn repositories_with_the_same_pack_version_are_one_line_and_drift_stays_apart() {
        use crate::model::lab::{FleetRepo, PackState};
        let pack = |v: &str| PackState { name: "acme".into(), installed: v.into(), locked: v.into(), owner: "acme-harness".into() };
        let repo = |n: &str, state: &str, v: &str| FleetRepo { name: n.into(), state: state.into(), packs: vec![pack(v)], ..Default::default() };
        let f = FleetReport {
            repos: vec![repo("a", "current", "1.2"), repo("b", "current", "1.2"), repo("c", "current", "1.1"), repo("d", "drift", "1.0")],
            ..Default::default()
        };
        let groups = super::by_version(&f);
        assert_eq!(groups.len(), 2);
        assert_eq!((groups[0].installed.as_str(), groups[0].repos.clone()), ("1.2", vec!["a".to_owned(), "b".to_owned()]));
        assert!(groups.iter().all(|g| !g.repos.contains(&"d".to_owned())), "a drifted repository is shown on its own");
    }

    use super::*;

    fn fleet() -> FleetReport {
        serde_json::from_value(serde_json::json!({
            "forjen": "0.4.1",
            "repos": [
                {"name": "api", "state": "current", "packs": [{"name": "team", "installed": "1.2.0", "locked": "1.2.0"}]},
                {"name": "web", "state": "drift", "packs": [{"name": "team", "installed": "1.1.0", "locked": "1.1.0"}]},
                {"name": "ops", "state": "unable", "packs": []}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn consumers_say_who_is_behind_first() {
        let list = consumers(&fleet(), "team", "1.2.0");
        assert_eq!(list.iter().map(|c| (c.repo.as_str(), c.behind)).collect::<Vec<_>>(), [("web", true), ("api", false)]);
        assert!(consumers(&fleet(), "other", "1.0.0").is_empty());
        assert_eq!(summary(&fleet()), FleetSummary { current: 1, drift: 1, unable: 1 });
    }

    #[test]
    fn a_proposal_lists_what_it_writes_and_removes() {
        let p: Proposal = serde_json::from_value(serde_json::json!({
            "id": "p1", "pack": "team", "kind": "modify", "state": "draft",
            "files": [{"path": "skills/x/SKILL.md", "sha256": "ab"}], "removes": ["skills/x/old.md"]
        }))
        .unwrap();
        let changes = proposal_changes(&p);
        assert_eq!(changes.len(), 2);
        assert_eq!((changes[0].path.as_str(), changes[0].change), ("skills/x/SKILL.md", "written"));
        assert_eq!(changes[1].change, "removed");
    }
}
