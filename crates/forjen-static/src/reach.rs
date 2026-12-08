//! Where a call that leaves its file lands: the function of another file of the repository that a
//! function reaches through what its file imports.
//!
//! A mutation plan follows the critical logic, not the file it was declared in: a helper extracted to
//! another module of the same component is still part of the function that calls it. Nothing here runs
//! or resolves types. A bare call `helper()` lands in an imported file that defines `helper`; a call
//! `Q.helper()` lands in an imported file that defines `Q.helper` (a class of that file) or that is
//! named `Q` and defines `helper`. A file that only passes the name on (a package index, a re-export)
//! is walked through. A name imported under another name is not followed.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use globset::GlobSet;

use crate::diff;
use crate::graph;
use crate::mutate::Source;
use crate::policy::{Policy, globs};

/// How many files that only pass a name on are walked through.
const REEXPORTS: usize = 3;
/// File names that stand for their directory.
const INDEXES: [&str; 3] = ["__init__", "index", "mod"];

/// Reads a file of one side of the change by its path in the repository.
pub type ReadFile<'a> = &'a dyn Fn(&str) -> Option<String>;

/// A call a function makes to something its own file does not define.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foreign {
    /// `Q` of `Q.name()`.
    pub qualifier: Option<String>,
    pub name: String,
}

/// A file of the head, read for following calls: what it defines and what the change edited in it.
pub struct Seen<'l> {
    pub source: Source<'l>,
    pub edited: BTreeSet<String>,
    text: String,
}

/// The repository as a mutation plan sees it beyond the declared files.
pub struct World<'a> {
    pub policy: &'a Policy,
    head: ReadFile<'a>,
    base: ReadFile<'a>,
    components: Vec<(String, GlobSet)>,
    files: RefCell<BTreeMap<String, Option<Rc<Seen<'a>>>>>,
}

impl<'a> World<'a> {
    pub fn new(policy: &'a Policy, head: ReadFile<'a>, base: ReadFile<'a>) -> Result<World<'a>, String> {
        let declared = policy.profile.boundaries.as_ref().map(|b| b.components.as_slice()).unwrap_or_default();
        let components = declared.iter().map(|c| globs(&c.paths).map(|set| (c.name.clone(), set))).collect::<Result<_, _>>()?;
        Ok(World { policy, head, base, components, files: RefCell::default() })
    }

    /// The file at `path`, when it is of a language whose functions can be mutated.
    pub fn file(&self, path: &str) -> Option<Rc<Seen<'a>>> {
        if let Some(known) = self.files.borrow().get(path) {
            return known.clone();
        }
        let read = self.read(path);
        self.files.borrow_mut().insert(path.to_string(), read.clone());
        read
    }

    fn read(&self, path: &str) -> Option<Rc<Seen<'a>>> {
        let text = (self.head)(path)?;
        let source = Source::parse(self.policy.language(path)?, path, &text).ok()?;
        let edited = match (self.base)(path) {
            Some(before) if before == text => BTreeSet::new(),
            Some(before) => {
                let lines = diff::edited_lines(&before, &text);
                source.edited(&|from, to| lines.range(from..=to).next().is_some())
            }
            // A file the change added: everything in it is new.
            None => source.edited(&|_, _| true),
        };
        Some(Rc::new(Seen { source, edited, text }))
    }

    fn component(&self, path: &str) -> Option<&str> {
        self.components.iter().find(|(_, set)| set.is_match(path)).map(|(name, _)| name.as_str())
    }

    /// The shared code of another component (logging, configuration) is not the logic of this one.
    fn same_component(&self, a: &str, b: &str) -> bool {
        !matches!((self.component(a), self.component(b)), (Some(one), Some(other)) if one != other)
    }

    fn imported(&self, path: &str, source: &Source<'_>) -> Vec<String> {
        let exists = |candidate: &str| (self.head)(candidate).is_some();
        let mut out: Vec<String> = source.imports().iter().flat_map(|import| graph::targets(self.policy, path, import, &exists)).collect();
        out.sort();
        out.dedup();
        out
    }

    /// The functions of other files that `call`, made in `importer`, can stand for: `(path, function)`.
    pub fn land(&self, importer: &str, source: &Source<'_>, call: &Foreign) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut visited: BTreeSet<String> = [importer.to_string()].into();
        let mut frontier = self.imported(importer, source);
        for _ in 0..REEXPORTS {
            let mut next = Vec::new();
            for path in frontier {
                if !visited.insert(path.clone()) || !self.same_component(importer, &path) {
                    continue;
                }
                let Some(file) = self.file(&path) else {
                    continue;
                };
                match defined(&path, &file.source, call) {
                    Some(function) => out.push((path, function)),
                    None if passes_on(&path, &file.text, call) => next.extend(self.imported(&path, &file.source)),
                    None => {}
                }
            }
            frontier = next;
        }
        out
    }
}

/// The name a file is known by to those that import it: its own, or its directory's for an index.
fn stem(path: &str) -> &str {
    let mut parts = path.rsplit('/');
    let file = parts.next().unwrap_or_default();
    let name = file.split('.').next().unwrap_or_default();
    if INDEXES.contains(&name) { parts.next().unwrap_or_default() } else { name }
}

fn defined(path: &str, source: &Source<'_>, call: &Foreign) -> Option<String> {
    match &call.qualifier {
        None => source.has(&call.name).then(|| call.name.clone()),
        Some(qualifier) => {
            let method = format!("{qualifier}.{}", call.name);
            if source.has(&method) {
                return Some(method);
            }
            (stem(path) == qualifier && source.has(&call.name)).then(|| call.name.clone())
        }
    }
}

/// Whether a file that does not define the function may be handing it on from another file: an index
/// of its directory, or a file that names it.
fn passes_on(path: &str, text: &str, call: &Foreign) -> bool {
    let file = path.rsplit('/').next().unwrap_or_default();
    let word = call.qualifier.as_deref().unwrap_or(&call.name);
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    INDEXES.contains(&file.split('.').next().unwrap_or_default()) || text.split(|c: char| !is_word(c)).any(|found| found == word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_name_or_by_its_directory_when_it_is_an_index() {
        assert_eq!(stem("src/stock/rules.py"), "rules");
        assert_eq!(stem("src/stock/__init__.py"), "stock");
        assert_eq!(stem("src/stock/index.ts"), "stock");
        assert_eq!(stem("src/stock/mod.rs"), "stock");
        assert_eq!(stem("rules.test.ts"), "rules");
    }

    #[test]
    fn only_an_index_or_a_file_that_names_the_function_hands_it_on() {
        let bare = Foreign { qualifier: None, name: "guard".into() };
        assert!(passes_on("pkg/__init__.py", "", &bare));
        assert!(passes_on("pkg/api.py", "from .impl import guard\n", &bare));
        assert!(!passes_on("pkg/api.py", "from .impl import guardian\n", &bare));
        let qualified = Foreign { qualifier: Some("Stock".into()), name: "take".into() };
        assert!(passes_on("pkg/api.ts", "export { Stock } from './stock';\n", &qualified));
        assert!(!passes_on("pkg/api.ts", "export { take } from './stock';\n", &qualified));
    }
}
