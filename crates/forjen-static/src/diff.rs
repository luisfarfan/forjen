//! How two trees of text files differ: added, deleted, modified and renamed files, and the head lines a
//! change edits. Computed here, from content, so the verdict does not depend on a git version or on its
//! configuration (rename limits, diff algorithm, filters).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use similar::{DiffTag, TextDiff};

use crate::change::Change;

pub type Tree = BTreeMap<String, String>;

/// A file is a rename of another when they share at least this share of their lines.
const RENAME_SIMILARITY: f64 = 0.5;
/// Above this many candidate pairs, only pairs with the same file name are compared.
const RENAME_PAIR_LIMIT: usize = 20_000;

pub fn compare(base: &Tree, head: &Tree) -> Change {
    let mut change = Change::default();
    let mut gone: Vec<&String> = Vec::new();
    let mut fresh: Vec<&String> = Vec::new();
    for (path, text) in head {
        match base.get(path) {
            None => fresh.push(path),
            Some(old) if old != text => {
                change.modified.insert(path.clone());
            }
            Some(_) => {}
        }
    }
    gone.extend(base.keys().filter(|p| !head.contains_key(*p)));
    for (new, old) in renames(base, head, &gone, &fresh) {
        change.renames.insert(new, old);
    }
    let renamed_from: BTreeSet<&String> = change.renames.values().collect();
    change.deleted = gone
        .into_iter()
        .filter(|p| !renamed_from.contains(p))
        .cloned()
        .collect();
    change.added = fresh
        .into_iter()
        .filter(|p| !change.renames.contains_key(*p))
        .cloned()
        .collect();
    for path in &change.modified {
        change
            .lines
            .insert(path.clone(), edited_lines(&base[path], &head[path]));
    }
    for (new, old) in &change.renames {
        change
            .lines
            .insert(new.clone(), edited_lines(&base[old], &head[new]));
    }
    change
}

/// Head path → base path. Identical files first, then the most similar pairs.
fn renames(
    base: &Tree,
    head: &Tree,
    gone: &[&String],
    fresh: &[&String],
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut taken: BTreeSet<&String> = BTreeSet::new();
    let mut by_content: HashMap<&str, Vec<&String>> = HashMap::new();
    for old in gone {
        by_content.entry(base[*old].as_str()).or_default().push(old);
    }
    for new in fresh {
        let same = by_content
            .get(head[*new].as_str())
            .and_then(|olds| olds.iter().find(|o| !taken.contains(**o)));
        if let Some(old) = same {
            taken.insert(old);
            out.insert((*new).clone(), (*old).clone());
        }
    }
    let left_new: Vec<&String> = fresh
        .iter()
        .copied()
        .filter(|n| !out.contains_key(*n))
        .collect();
    let left_old: Vec<&String> = gone
        .iter()
        .copied()
        .filter(|o| !taken.contains(*o))
        .collect();
    let narrow = left_new.len() * left_old.len() > RENAME_PAIR_LIMIT;
    let lines: HashMap<&String, HashMap<&str, u32>> = left_old
        .iter()
        .map(|p| (*p, line_counts(&base[*p])))
        .chain(left_new.iter().map(|p| (*p, line_counts(&head[*p]))))
        .collect();
    let mut scored: Vec<(f64, &String, &String)> = Vec::new();
    for new in &left_new {
        for old in &left_old {
            if narrow && file_name(new) != file_name(old) {
                continue;
            }
            let score = similarity(&lines[*old], &lines[*new]);
            if score >= RENAME_SIMILARITY {
                scored.push((score, new, old));
            }
        }
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)).then(a.2.cmp(b.2)));
    for (_, new, old) in scored {
        if !out.contains_key(new) && !taken.contains(old) {
            taken.insert(old);
            out.insert(new.clone(), old.clone());
        }
    }
    out
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn line_counts(text: &str) -> HashMap<&str, u32> {
    let mut out = HashMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        *out.entry(line).or_default() += 1;
    }
    out
}

/// Shared lines over all lines, as a multiset (the Sørensen–Dice coefficient).
fn similarity(a: &HashMap<&str, u32>, b: &HashMap<&str, u32>) -> f64 {
    let total: u32 = a.values().sum::<u32>() + b.values().sum::<u32>();
    if total == 0 {
        return 0.0;
    }
    let shared: u32 = a
        .iter()
        .map(|(line, count)| (*count).min(b.get(line).copied().unwrap_or(0)))
        .sum();
    f64::from(2 * shared) / f64::from(total)
}

/// The head lines (from 1) a change wrote. A pure deletion marks the line that follows it, so the code
/// around what was removed counts as edited.
pub fn edited_lines(base: &str, head: &str) -> BTreeSet<u32> {
    let diff = TextDiff::configure()
        .timeout(Duration::from_secs(5))
        .diff_lines(base, head);
    let last = head.lines().count().max(1) as u32;
    let mut out = BTreeSet::new();
    for op in diff.ops() {
        let (tag, _, new) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {}
            DiffTag::Delete => {
                out.insert((new.start as u32 + 1).min(last));
            }
            DiffTag::Insert | DiffTag::Replace => {
                out.extend((new.start as u32 + 1)..=(new.end as u32))
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[(&str, &str)]) -> Tree {
        files
            .iter()
            .map(|(p, t)| (p.to_string(), t.to_string()))
            .collect()
    }

    #[test]
    fn classifies_files() {
        let base = tree(&[
            ("keep.py", "a\n"),
            ("edit.py", "a\nb\nc\n"),
            ("drop.py", "x = 1\ny = 2\n"),
            ("old/name.py", "one\ntwo\nthree\nfour\n"),
        ]);
        let head = tree(&[
            ("keep.py", "a\n"),
            ("edit.py", "a\nB\nc\nd\n"),
            ("new.py", "fresh\n"),
            ("new/name.py", "one\ntwo\nthree\nFOUR\n"),
        ]);
        let change = compare(&base, &head);
        assert_eq!(change.modified, BTreeSet::from(["edit.py".to_string()]));
        assert_eq!(change.added, BTreeSet::from(["new.py".to_string()]));
        assert_eq!(change.deleted, BTreeSet::from(["drop.py".to_string()]));
        assert_eq!(
            change.renames,
            BTreeMap::from([("new/name.py".to_string(), "old/name.py".to_string())])
        );
        assert_eq!(change.lines["edit.py"], BTreeSet::from([2, 4]));
        assert_eq!(change.lines["new/name.py"], BTreeSet::from([4]));
        assert!(
            change.edits("new.py", 1, 1),
            "an added file is edited as a whole"
        );
        assert!(!change.edits("edit.py", 3, 3));
    }

    #[test]
    fn a_deletion_marks_what_follows() {
        assert_eq!(edited_lines("a\nb\nc\n", "a\nc\n"), BTreeSet::from([2]));
        assert_eq!(edited_lines("a\nb\n", "a\n"), BTreeSet::from([1]));
    }

    #[test]
    fn identical_files_pair_before_similar_ones() {
        let base = tree(&[("a.py", "1\n2\n3\n4\n"), ("b.py", "1\n2\n3\n5\n")]);
        let head = tree(&[("x.py", "1\n2\n3\n5\n"), ("y.py", "1\n2\n3\n4\n")]);
        let change = compare(&base, &head);
        assert_eq!(change.renames["x.py"], "b.py");
        assert_eq!(change.renames["y.py"], "a.py");
    }

    #[test]
    fn unrelated_files_are_not_renames() {
        let change = compare(
            &tree(&[("a.py", "1\n2\n3\n4\n")]),
            &tree(&[("b.py", "1\nx\ny\nz\nw\n")]),
        );
        assert!(change.renames.is_empty());
    }
}
