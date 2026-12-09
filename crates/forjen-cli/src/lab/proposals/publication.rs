//! A publication as a transaction. Before anything is written into the pack's source, what will be
//! written, what will be removed and what each of those paths held before are kept beside the proposal
//! (`publication.json`). The writes follow, each file whole; then the source is read back and must hold
//! exactly what was approved; only then is the proposal published and the record let go. A publication
//! that stopped half way is found by the next `forjen lab publish` of the proposal and completed, provided
//! every path it touches still holds what it held before or what it was going to hold.

use std::collections::BTreeMap;
use std::path::Path;

use forjen_contract::lab::Proposal;
use forjen_lab::proposal;
use serde::{Deserialize, Serialize};

use super::place;

const RECORD: &str = "publication.json";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Publication {
    /// The source directory written into.
    pub to: String,
    pub version: String,
    /// Digest of the candidate approved (its files, removals and entries).
    pub candidate: String,
    pub writes: BTreeMap<String, String>,
    pub removes: Vec<String>,
    /// What each path touched held before: nothing, for a file that was not there.
    pub before: BTreeMap<String, Option<String>>,
}

/// One publication at a time for this FORJEN home (another user's, or another `FORJEN_HOME`, takes its
/// own turn: the pack's digest, checked before anything is written, still refuses a source changed under
/// a publication).
pub fn turn() -> Result<std::fs::File, String> {
    let dir = crate::lab::dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    crate::harness::exclusive(&dir.join(".publish.lock"), "publishing a proposal")
}

/// A path a publication may touch: inside the pack, never above it.
fn inside(path: &str) -> bool {
    forjen_static::safe::relative(path).is_ok() && !path.split('/').any(|part| part == ".." || part.is_empty())
}

impl Publication {
    pub fn new(
        to: &Path,
        version: String,
        candidate: String,
        writes: BTreeMap<String, String>,
        removes: Vec<String>,
        source: &BTreeMap<String, String>,
    ) -> Result<Publication, String> {
        // Judged already (the scope check), and checked again where the files are written and removed.
        if let Some(outside) = removes.iter().find(|p| !p.starts_with("skills/") || !inside(p)) {
            return Err(format!("{outside} is outside the pack's skills: refused"));
        }
        if let Some(outside) = writes.keys().find(|p| !inside(p)) {
            return Err(format!("{outside} is outside the pack: refused"));
        }
        let before = writes.keys().chain(&removes).map(|path| (path.clone(), source.get(path).cloned())).collect();
        Ok(Publication { to: to.display().to_string(), version, candidate, writes, removes, before })
    }

    /// Its paths are the ones it plans, every one inside the pack, the removals in its skills, and what each
    /// held before is recorded: a record that says otherwise was not written by `begin`.
    fn holds(&self) -> Result<(), String> {
        let planned: std::collections::BTreeSet<&String> = self.writes.keys().chain(&self.removes).collect();
        let recorded: std::collections::BTreeSet<&String> = self.before.keys().collect();
        let outside = planned.iter().copied().find(|p| !inside(p)).or_else(|| self.removes.iter().find(|p| !p.starts_with("skills/")));
        if planned != recorded || outside.is_some() || !self.writes.contains_key("pack.toml") {
            return Err(format!("the record of the publication does not hold together ({}): refused", outside.map_or("its paths", |p| p.as_str())));
        }
        Ok(())
    }

    /// What a path holds once the publication is written.
    fn after(&self, path: &str) -> Option<&String> {
        if self.removes.iter().any(|p| p == path) { None } else { self.writes.get(path) }
    }

    fn now(&self, path: &str) -> Option<String> {
        crate::pack::content::read(&Path::new(&self.to).join(path), path).ok()
    }

    /// The removals, then the writes, each file whole. Doing it twice does what doing it once did.
    pub fn apply(&self) -> Result<(), String> {
        let to = Path::new(&self.to);
        for path in &self.removes {
            match std::fs::remove_file(to.join(path)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{path}: {e}")),
                _ => {}
            }
            // The directories the removal emptied go with it; one still holding a file stays.
            for dir in Path::new(path).ancestors().skip(1).filter(|d| d.starts_with("skills/") && *d != Path::new("skills")) {
                let _ = std::fs::remove_dir(to.join(dir));
            }
        }
        for (path, text) in &self.writes {
            crate::pack::content::write(&to.join(path), text)?;
        }
        Ok(())
    }

    /// The source holds what was approved: each file written as written, each removal gone, and the
    /// whole still a pack.
    pub fn check(&self) -> Result<(), String> {
        for path in self.before.keys() {
            if self.now(path).as_ref() != self.after(path) {
                return Err(format!("{}: {path} does not hold what was approved after the publication was written", self.to));
            }
        }
        let files = crate::pack::source::read(Path::new(&self.to))?;
        crate::pack::validate_pack(&files).map(|_| ())
    }

    /// Every path touched holds what it held before or what it was going to hold: nothing else changed it
    /// since the publication began.
    fn untouched(&self) -> Result<(), String> {
        for (path, was) in &self.before {
            let now = self.now(path);
            if now != *was && now.as_ref() != self.after(path) {
                return Err(format!(
                    "{path} in {} changed while a publication into it was interrupted: put it back as it was, or remove {RECORD} \
                     beside the proposal and publish again",
                    self.to
                ));
            }
        }
        Ok(())
    }
}

/// Records the publication before anything is written, and binds the record to the proposal: the proposal
/// keeps its digest first, so a record that is not this one (written by hand, or by anything but `begin`)
/// is never resumed.
pub fn begin(p: &mut Proposal, plan: &Publication, save: &dyn Fn(&Proposal) -> Result<(), String>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(plan).map_err(|e| e.to_string())? + "\n";
    p.publication = proposal::sha256(&text);
    save(p)?;
    crate::materialize::write_atomic(&place(&p.id).join(RECORD), text.as_bytes())
}

pub fn end(id: &str) -> Result<(), String> {
    match std::fs::remove_file(place(id).join(RECORD)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{RECORD}: {e}")),
        _ => Ok(()),
    }
}

/// A publication of this proposal that began and did not end, when there is one: still the candidate that
/// was approved, and nothing it touches changed by anyone else.
pub fn interrupted(p: &Proposal) -> Result<Option<Publication>, String> {
    let path = place(&p.id).join(RECORD);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if p.publication.is_empty() || proposal::sha256(&text) != p.publication {
        return Err(format!("{} is not the record of a publication this proposal began: remove it and publish again", path.display()));
    }
    let plan: Publication = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    plan.holds()?;
    let mut files = plan.writes.clone();
    files.remove("pack.toml");
    if plan.candidate != p.candidate || proposal::candidate(&files, &plan.removes, &p.entries) != plan.candidate {
        return Err(format!("{} is not the publication of the candidate approved: remove it and publish again", path.display()));
    }
    plan.untouched()?;
    Ok(Some(plan))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planned(dir: &Path) -> Publication {
        let source = BTreeMap::from([
            ("pack.toml".to_string(), "name = \"p\"\nversion = \"1.0.0\"\nlicense = \"x\"\n".to_string()),
            ("skills/old/SKILL.md".to_string(), "---\nname: old\ndescription: Old.\n---\n".to_string()),
        ]);
        for (path, text) in &source {
            crate::materialize::write_atomic(&dir.join(path), text.as_bytes()).unwrap();
        }
        let writes = BTreeMap::from([
            ("pack.toml".to_string(), "name = \"p\"\nversion = \"1.1.0\"\nlicense = \"x\"\n".to_string()),
            ("skills/new/SKILL.md".to_string(), "---\nname: new\ndescription: New.\n---\n".to_string()),
        ]);
        Publication::new(dir, "1.1.0".into(), "c".into(), writes, vec!["skills/old/SKILL.md".into()], &source).unwrap()
    }

    #[test]
    fn a_publication_stopped_half_way_is_completed_and_one_meddled_with_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let plan = planned(dir.path());
        // Stopped after the removal and one write: what is there is either before or after, path by path.
        std::fs::remove_file(dir.path().join("skills/old/SKILL.md")).unwrap();
        crate::materialize::write_atomic(&dir.path().join("skills/new/SKILL.md"), plan.writes["skills/new/SKILL.md"].as_bytes()).unwrap();
        assert!(plan.check().is_err(), "half written is not published");
        assert_eq!(plan.untouched(), Ok(()));
        plan.apply().unwrap();
        plan.apply().unwrap();
        assert_eq!(plan.check(), Ok(()), "completed, and completing twice changes nothing");
        assert!(!dir.path().join("skills/old").exists(), "the emptied directory went with the removal");

        let other = tempfile::tempdir().unwrap();
        let plan = planned(other.path());
        crate::materialize::write_atomic(&other.path().join("pack.toml"), b"name = \"p\"\nversion = \"9\"\n").unwrap();
        assert!(plan.untouched().unwrap_err().contains("pack.toml"), "someone else's change is never overwritten");
    }

    #[test]
    fn a_publication_writes_only_inside_the_pack() {
        let source = BTreeMap::new();
        let up = BTreeMap::from([("skills/a/../../x".to_string(), String::new())]);
        assert!(Publication::new(Path::new("/s"), "1".into(), "c".into(), up, vec![], &source).is_err());
        assert!(Publication::new(Path::new("/s"), "1".into(), "c".into(), BTreeMap::new(), vec!["rules/a.md".into()], &source).is_err());
    }
}
