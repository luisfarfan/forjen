//! Certification (`forjen certified -C REPO --json`): whether the exact tree at a repository's HEAD has a
//! full passing verification on record. Three answers, kept apart: proven (PASS, with the record), not on
//! record (no full pass of this tree was recorded: not a failure, and not a pass), and not judged (FORJEN
//! could not tell: BLOCKED, with its reason). Nothing is inferred from runs or from other trees.

use std::path::{Component, Path, PathBuf};

use forjen_contract::evidence::Certification;

/// What `forjen certified` said about one repository.
#[derive(Clone, Debug, PartialEq)]
pub enum Certified {
    /// Exit 0: the record of the full verification of this tree.
    Proven(Box<Certification>),
    /// Exit 1 (`null`): no full passing verification of this exact tree is on record.
    NotOnRecord,
    /// Exit 126 or a refusal: FORJEN could not judge it, with what it said.
    NotJudged(String),
}

impl Certified {
    /// The word the certification vocabulary gives it.
    pub fn word(&self) -> &'static str {
        match self {
            Certified::Proven(_) => "PASS",
            Certified::NotOnRecord => "not on record",
            Certified::NotJudged(_) => "BLOCKED",
        }
    }
}

/// One repository and its answer.
#[derive(Clone, Debug, PartialEq)]
pub struct RepoCertification {
    pub name: String,
    pub path: PathBuf,
    pub state: Certified,
}

/// The repositories read, with the organization they were listed from (`None`: this machine's projects).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CertificationSet {
    pub org: Option<String>,
    pub repos: Vec<RepoCertification>,
    /// The repositories listed, of which at most a bound were asked (`repos`).
    pub listed: usize,
}

/// The counts of a set, one per answer. Never a share of "health": three facts, side by side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub proven: usize,
    pub not_on_record: usize,
    pub not_judged: usize,
}

impl CertificationSet {
    pub fn tally(&self) -> Tally {
        let mut t = Tally::default();
        for r in &self.repos {
            match r.state {
                Certified::Proven(_) => t.proven += 1,
                Certified::NotOnRecord => t.not_on_record += 1,
                Certified::NotJudged(_) => t.not_judged += 1,
            }
        }
        t
    }

    /// Blocked first, then not on record, then proven; by name within each.
    pub fn ordered(&self) -> Vec<&RepoCertification> {
        let rank = |c: &Certified| match c {
            Certified::NotJudged(_) => 0,
            Certified::NotOnRecord => 1,
            Certified::Proven(_) => 2,
        };
        let mut list: Vec<&RepoCertification> = self.repos.iter().collect();
        list.sort_by(|a, b| rank(&a.state).cmp(&rank(&b.state)).then_with(|| a.name.cmp(&b.name)));
        list
    }
}

/// A fleet path (relative to the harness root, `../api`) made absolute without touching the disk.
pub fn under(root: &Path, path: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for part in root.join(path).components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cert() -> Certification {
        Certification {
            schema: 1,
            tree: "t".into(),
            commit: "c".into(),
            base: "b".into(),
            checks: vec![],
            forjen: "0.11.1".into(),
            certified_at: "2026-12-11T01:35:44Z".into(),
        }
    }

    fn repo(name: &str, state: Certified) -> RepoCertification {
        RepoCertification { name: name.into(), path: PathBuf::from("/x").join(name), state }
    }

    #[test]
    fn three_answers_are_counted_apart_and_never_merged() {
        let set = CertificationSet {
            org: Some("acme".into()),
            repos: vec![
                repo("b", Certified::NotOnRecord),
                repo("a", Certified::Proven(Box::new(cert()))),
                repo("c", Certified::NotJudged("not a git repository".into())),
                repo("d", Certified::NotOnRecord),
            ],
            listed: 4,
        };
        assert_eq!(set.tally(), Tally { proven: 1, not_on_record: 2, not_judged: 1 });
        let names: Vec<&str> = set.ordered().iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["c", "b", "d", "a"], "blocked first, proven last");
        assert_eq!(Certified::NotOnRecord.word(), "not on record", "absence of a record is not a failure");
    }

    #[test]
    fn fleet_paths_resolve_against_the_harness_root_lexically() {
        assert_eq!(under(Path::new("/w/org/harness"), "../api"), PathBuf::from("/w/org/api"));
        assert_eq!(under(Path::new("/w/h"), "./svc/a"), PathBuf::from("/w/h/svc/a"));
        assert_eq!(under(Path::new("/w/h"), "/abs/repo"), PathBuf::from("/abs/repo"));
    }
}
