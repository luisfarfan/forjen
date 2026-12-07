//! How a head snapshot differs from its base.

use std::collections::{BTreeMap, BTreeSet};

/// The files a change touches and the head lines it edits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    /// Head path → base path of every renamed file.
    pub renames: BTreeMap<String, String>,
    pub added: BTreeSet<String>,
    pub deleted: BTreeSet<String>,
    pub modified: BTreeSet<String>,
    /// Edited head lines per file. A touched file without an entry is edited as a whole.
    pub lines: BTreeMap<String, BTreeSet<u32>>,
}

impl Change {
    /// The base path a head path continues: itself, or its rename source. None for an added file.
    pub fn base_path<'a>(&'a self, head_path: &'a str) -> Option<&'a str> {
        if self.added.contains(head_path) {
            return None;
        }
        Some(
            self.renames
                .get(head_path)
                .map_or(head_path, String::as_str),
        )
    }

    pub fn touched(&self) -> BTreeSet<String> {
        self.added
            .iter()
            .chain(&self.modified)
            .chain(self.renames.keys())
            .cloned()
            .collect()
    }

    /// Every path whose content differs, on either side.
    pub fn differing(&self) -> BTreeSet<String> {
        let mut out = self.touched();
        out.extend(self.deleted.iter().cloned());
        out.extend(self.renames.values().cloned());
        out
    }

    /// The change edits a line in `start..=end` of the file (or the whole file).
    pub fn edits(&self, path: &str, start: u32, end: u32) -> bool {
        match self.lines.get(path) {
            None => true,
            Some(lines) => lines.range(start..=end).next().is_some(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.renames.is_empty()
            && self.added.is_empty()
            && self.deleted.is_empty()
            && self.modified.is_empty()
    }
}
