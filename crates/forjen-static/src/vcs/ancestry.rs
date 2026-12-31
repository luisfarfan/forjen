//! A repository's history held in memory, for whoever has many questions about which commit is in which:
//! one run of git instead of one for each.

use std::collections::HashMap;

use super::Repo;

/// Commits held of one repository: some 10 MB. Of a longer history nothing is held, and git is asked.
const MOST: usize = 100_000;

/// The number of an object, in 40 or 64 hexadecimal digits.
type Id = [u8; 32];

/// Which commits are the parents of which. A parent always comes after its children.
pub struct Ancestry {
    places: HashMap<Id, u32>,
    parents: Vec<Vec<u32>>,
}

fn id(hex: &str) -> Option<Id> {
    let mut out = [0; 32];
    if !matches!(hex.len(), 40 | 64) || !hex.is_ascii() {
        return None;
    }
    for (at, byte) in out.iter_mut().enumerate().take(hex.len() / 2) {
        *byte = u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(out)
}

impl Ancestry {
    fn read(text: &str, most: usize) -> Option<Ancestry> {
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() > most {
            return None;
        }
        let first = |line: &&str| id(line.split(' ').next()?);
        let places: HashMap<Id, u32> = lines.iter().zip(0..).map(|(line, at)| Some((first(line)?, at))).collect::<Option<_>>()?;
        let parents = lines.iter().map(|line| line.split(' ').skip(1).map(|p| places.get(&id(p)?).copied()).collect::<Option<Vec<u32>>>());
        Some(Ancestry { parents: parents.collect::<Option<_>>()?, places })
    }

    /// Whether `commit` is in the history of `tip`; none when either is not held here: git may still know.
    pub fn contains(&self, tip: &str, commit: &str) -> Option<bool> {
        let (tip, wanted) = (*self.places.get(&id(tip)?)?, *self.places.get(&id(commit)?)?);
        let (mut seen, mut next) = (vec![false; self.parents.len()], vec![tip]);
        while let Some(at) = next.pop() {
            if at == wanted {
                return Some(true);
            }
            // What comes after the commit cannot descend from it.
            if at < wanted && !std::mem::replace(&mut seen[at as usize], true) {
                next.extend(&self.parents[at as usize]);
            }
        }
        Some(false)
    }
}

impl Repo {
    /// The history of every ref and of what each working tree is at. None when it is longer than is held,
    /// or git could not give it.
    pub fn ancestry(&self) -> Option<Ancestry> {
        let out = self.run(&["rev-list", "--all", "--topo-order", "--parents", &format!("--max-count={}", MOST + 1)])?;
        Ancestry::read(std::str::from_utf8(&out).ok()?, MOST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use super::super::refs::tests::{commit, git};

    /// Asks both of each pair and compares; returns how many the memory could answer.
    fn alike(dir: &Path, commits: &[String]) -> usize {
        let repo = Repo::discover(dir).unwrap().unwrap();
        let held = repo.ancestry().unwrap();
        let mut answered = 0;
        for tip in commits {
            for one in commits {
                if let Some(said) = held.contains(tip, one) {
                    assert_eq!(Some(said), repo.contains(tip, one), "{one} in {tip}");
                    answered += 1;
                }
            }
        }
        answered
    }

    #[test]
    fn memory_answers_as_git_does_across_merges_unrelated_histories_and_shallow_clones() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = &tmp.path().join("whole");
        std::fs::create_dir(dir).unwrap();
        git(dir, &["init", "-q", "-b", "main"]);
        let mut all = vec![commit(dir, "one"), commit(dir, "two")];
        git(dir, &["checkout", "-qb", "side", &all[0]]);
        all.push(commit(dir, "side"));
        git(dir, &["checkout", "-q", "main"]);
        git(dir, &["merge", "-q", "--no-ff", "-m", "both", "side"]);
        all.push(git(dir, &["rev-parse", "HEAD"]));
        git(dir, &["checkout", "-q", "side"]);
        git(dir, &["merge", "-q", "--no-ff", "-m", "criss-cross", &all[1]]);
        all.push(git(dir, &["rev-parse", "HEAD"]));
        git(dir, &["checkout", "-q", "--orphan", "apart"]);
        all.push(commit(dir, "apart"));
        // What only a working tree is at, under no branch.
        let tree = tmp.path().join("tree");
        git(dir, &["worktree", "add", "-q", "--detach", &tree.display().to_string(), "main"]);
        all.push(commit(&tree, "detached"));
        assert_eq!(alike(dir, &all), all.len() * all.len(), "every commit of a ref or a working tree is held");

        // Under no ref: only git knows it, and one that is not here nobody does.
        git(dir, &["checkout", "-q", "--detach", "main"]);
        let loose = commit(dir, "loose");
        git(dir, &["checkout", "-q", "main"]);
        let repo = Repo::discover(dir).unwrap().unwrap();
        let held = repo.ancestry().unwrap();
        assert_eq!((held.contains(&loose, &all[0]), repo.contains(&loose, &all[0])), (None, Some(true)));
        let absent = "0".repeat(40);
        assert_eq!((held.contains(&all[3], &absent), repo.contains(&all[3], &absent)), (None, None));
        assert_eq!(held.contains("main", &all[0]), None, "a name is not a commit");

        let shallow = tmp.path().join("shallow");
        git(tmp.path(), &["clone", "-q", "--depth=2", "--no-single-branch", &format!("file://{}", dir.display()), "shallow"]);
        let answered = alike(&shallow, &all);
        assert!(answered > 0 && answered < all.len() * all.len(), "what was cut off is not held: {answered}");
    }

    #[test]
    fn a_history_too_long_or_unreadable_is_not_held() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        let text = format!("{a} {b}\n{b}\n");
        assert_eq!(Ancestry::read(&text, 2).unwrap().contains(&a, &b), Some(true));
        assert!(Ancestry::read(&text, 1).is_none(), "a part of a history would say no where git says yes");
        assert!(Ancestry::read(&format!("{a} {b}\n"), 2).is_none(), "nor is one with a parent that is not there");
    }
}
