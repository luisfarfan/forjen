//! Projections for Governance and Skills, from FORJEN's documents only: which repositories of a fleet
//! consume a pack and at which version, and what a proposal changes in its pack. Nothing here decides; it
//! groups what FORJEN reported.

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
        .map(|path| FileChange { path: path.to_owned(), change: if p.kind == "create" { "added" } else { "written" } })
        .collect();
    changes.extend(p.removes.iter().map(|path| FileChange { path: path.clone(), change: "removed" }));
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    changes
}

/// The skills of every pack, to search: `(pack, skill)`.
pub fn skills_of(catalog: &PackCatalog) -> Vec<(String, String)> {
    catalog.packs.iter().flat_map(|p| p.skills.iter().map(move |s| (p.name.clone(), s.clone()))).collect()
}

#[cfg(test)]
mod tests {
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
