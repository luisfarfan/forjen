//! The rules that follow names through a file: an import nobody mentions, a variable nobody reads.
//!
//! One walk over the tree classifies every identifier by where it stands, following the language's
//! `references` (a read, a write, a parameter, a member name). What each rule judges, and which nodes
//! hold its names, comes from the language definition too: nothing here knows a language.

use std::collections::{HashMap, HashSet};

use forjen_contract::analysis::Spot;
use forjen_contract::pack::{Exports, Position, Target, UnusedImport, UnusedVariable};
use regex::Regex;
use tree_sitter::Node;

use crate::lang::Lang;

/// What an identifier is where it stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Use {
    Load,
    Store,
    Param,
    /// Not a reference to a variable at all.
    Other,
}

/// An assignment found in a function: judged when the function ends.
struct Found<'a> {
    name: &'a str,
    line: u32,
    /// The name node itself reads as a mention (a language that counts any identifier of that name).
    own: bool,
}

/// A function that is a scope: what it reads, what it assigns and whether it may be judged.
#[derive(Default)]
struct Scope<'a> {
    loads: HashMap<&'a str, u32>,
    skip: bool,
    found: Vec<Found<'a>>,
}

/// The occurrences of the two rules in one file.
#[derive(Default)]
pub(crate) struct Names {
    pub unused_imports: Vec<Spot>,
    pub unused_variables: Vec<Spot>,
}

/// The file the names are read in.
pub(crate) struct File<'a> {
    pub path: &'a str,
    /// Words outside the code (the markup around embedded code): a name among them is used.
    pub template: Option<&'a HashSet<String>>,
}

pub(crate) fn find(lang: &Lang, src: &[u8], root: Node<'_>, file: &File<'_>) -> Names {
    let counts = &lang.def.counts;
    let (imports, variables) = (counts.unused_import.as_ref(), counts.unused_variable.as_ref());
    if imports.is_none() && variables.is_none() {
        return Names::default();
    }
    let mut pass = Pass {
        lang,
        src,
        imports,
        variables,
        stack: Vec::new(),
        scopes: vec![Scope::default()],
        params: HashSet::new(),
        strings: String::new(),
        spots: Vec::new(),
    };
    pass.visit(root, "");
    let mut out = Names { unused_variables: std::mem::take(&mut pass.spots), ..Names::default() };
    if let Some(rule) = imports {
        out.unused_imports = pass.unused_imports(rule, root, file);
    }
    out.unused_variables.sort_by(|a, b| (a.line, &a.name).cmp(&(b.line, &b.name)));
    out
}

struct Pass<'a, 't> {
    lang: &'a Lang,
    src: &'a [u8],
    imports: Option<&'a UnusedImport>,
    variables: Option<&'a UnusedVariable>,
    /// The nodes above the one being visited: kind, and the field it sits in (empty when none).
    stack: Vec<(&'t str, &'t str)>,
    /// The file, then each function being read, innermost last.
    scopes: Vec<Scope<'a>>,
    /// Names declared as parameters anywhere in the file.
    params: HashSet<&'a str>,
    /// The text of every string literal, for the imports a string mentions.
    strings: String,
    spots: Vec<Spot>,
}

fn at(list: &[Position], kind: &str, field: &str) -> bool {
    list.iter().any(|p| p.parent == kind && (p.field.is_empty() || p.field == field))
}

impl<'a, 't> Pass<'a, 't> {
    fn text(&self, node: Node<'_>) -> &'a str {
        std::str::from_utf8(&self.src[node.byte_range()]).unwrap_or("")
    }

    fn visit(&mut self, node: Node<'t>, field: &'t str) {
        let kind = node.kind();
        let function = self.variables.is_some_and(|v| v.functions.iter().any(|k| k == kind));
        if function {
            self.scopes.push(Scope::default());
        }
        self.enter(node, kind, field);
        self.stack.push((kind, field));
        let mut cursor = node.walk();
        if cursor.goto_first_child() {
            loop {
                self.visit(cursor.node(), cursor.field_name().unwrap_or(""));
                if !cursor.goto_next_sibling() {
                    break;
                }
            }
        }
        self.stack.pop();
        if function {
            self.leave();
        }
    }

    fn enter(&mut self, node: Node<'t>, kind: &'t str, field: &'t str) {
        if node.child_count() == 0 && self.lang.def.references.identifiers.iter().any(|k| k == kind) {
            self.identifier(node, field);
        }
        if self.imports.is_some_and(|rule| rule.strings.iter().any(|k| k == kind)) {
            let text = self.literal(node);
            self.strings.push_str(&text);
            self.strings.push(' ');
        }
        if let Some(rule) = self.variables {
            self.variable(node, kind, field, rule);
        }
    }

    /// What the identifier at `field` of the node on top of the stack is, climbing out of the nodes that
    /// unpack (`a, *b = …`) to the place that decides.
    fn classify(&self, field: &str) -> Use {
        let refs = &self.lang.def.references;
        let mut field = field;
        for (kind, own_field) in self.stack.iter().rev() {
            if at(&refs.other, kind, field) {
                return Use::Other;
            }
            if at(&refs.stores, kind, field) {
                return Use::Store;
            }
            if at(&refs.params, kind, field) {
                return Use::Param;
            }
            if !refs.unpack.iter().any(|k| k == kind) {
                break;
            }
            field = own_field;
        }
        Use::Load
    }

    fn identifier(&mut self, node: Node<'_>, field: &str) {
        let name = self.text(node);
        match self.classify(field) {
            Use::Load => *self.scopes.last_mut().expect("the file scope").loads.entry(name).or_default() += 1,
            Use::Param if self.imports.is_some_and(|rule| rule.params_count) => {
                self.params.insert(name);
            }
            _ => {}
        }
    }

    /// The text of a string literal with what is inside it that is not text (an escape) as a space.
    fn literal(&self, node: Node<'_>) -> String {
        let mut out = String::new();
        let mut at = node.start_byte();
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            out.push_str(std::str::from_utf8(&self.src[at..child.start_byte()]).unwrap_or(""));
            out.push(' ');
            at = child.end_byte();
        }
        out.push_str(std::str::from_utf8(&self.src[at..node.end_byte()]).unwrap_or(""));
        out
    }

    // --- variables ------------------------------------------------------------------------------------

    fn variable(&mut self, node: Node<'t>, kind: &'t str, field: &'t str, rule: &UnusedVariable) {
        if rule.skip_statements.iter().any(|k| k == kind) || self.calls_a_reflective(node, kind, rule) {
            self.scopes.last_mut().expect("the file scope").skip = true;
        }
        if self.scopes.len() < 2 {
            return;
        }
        for target in rule.targets.iter().filter(|t| t.kind == kind) {
            if let Some(found) = self.target(node, kind, field, target, &rule.exempt_prefix) {
                self.scopes.last_mut().expect("a function scope").found.push(found);
            }
        }
    }

    /// A call to one of the functions that read names by their text (`locals()`).
    fn calls_a_reflective(&self, node: Node<'_>, kind: &str, rule: &UnusedVariable) -> bool {
        let Some(call) = rule.call.as_ref().filter(|call| call.parent == kind) else {
            return false;
        };
        node.child_by_field_name(&call.field).is_some_and(|callee| rule.skip_calls.iter().any(|name| name == self.text(callee)))
    }

    fn target(&mut self, node: Node<'t>, kind: &'t str, field: &'t str, spec: &Target, prefix: &str) -> Option<Found<'a>> {
        if !spec.requires.is_empty() && node.child_by_field_name(&spec.requires).is_none() {
            return None;
        }
        let nearest = self.stack.iter().rev().map(|(kind, _)| *kind);
        if !nearest.take(spec.inside.len()).eq(spec.inside.iter().map(String::as_str)) {
            return None;
        }
        let leaf = if spec.name.is_empty() { node.named_child(0) } else { node.child_by_field_name(&spec.name) }?;
        if !self.lang.def.references.identifiers.iter().any(|k| k == leaf.kind()) {
            return None;
        }
        let name = self.text(leaf);
        if !prefix.is_empty() && name.starts_with(prefix) {
            return None;
        }
        self.stack.push((kind, field));
        let own = self.classify(&spec.name) == Use::Load;
        self.stack.pop();
        Some(Found { name, line: node.start_position().row as u32 + 1, own })
    }

    /// The function ends: its assignments are judged against everything read inside it, and what it read
    /// is also read by the function around it.
    fn leave(&mut self) {
        let scope = self.scopes.pop().expect("a function scope");
        if !scope.skip {
            for found in &scope.found {
                if scope.loads.get(found.name).copied().unwrap_or(0) == u32::from(found.own) {
                    self.spots.push(Spot { line: found.line, name: found.name.to_string(), first: 0 });
                }
            }
        }
        let outer = self.scopes.last_mut().expect("the file scope");
        outer.skip |= scope.skip;
        for (name, count) in scope.loads {
            *outer.loads.entry(name).or_default() += count;
        }
    }

    // --- imports --------------------------------------------------------------------------------------

    fn unused_imports(&self, rule: &UnusedImport, root: Node<'_>, file: &File<'_>) -> Vec<Spot> {
        if self.lang.skips_unused_imports(file.path) {
            return Vec::new();
        }
        let exported = self.exports(rule, root);
        let loads = &self.scopes[0].loads;
        let mut cursor = root.walk();
        let mut bound = Vec::new();
        for statement in root.named_children(&mut cursor).filter(|s| rule.statements.iter().any(|k| k == s.kind())) {
            self.bound(rule, statement, statement, &mut bound);
        }
        let mut out: Vec<Spot> = bound
            .into_iter()
            .filter(|(name, _)| !(loads.contains_key(name) || self.params.contains(name) || exported.contains(*name) || self.in_a_string(name)))
            .filter(|(name, _)| !file.template.is_some_and(|words| words.contains(*name)))
            .map(|(name, line)| Spot { line, name: name.to_string(), first: 0 })
            .collect();
        out.sort_by(|a, b| (a.line, &a.name).cmp(&(b.line, &b.name)));
        out
    }

    /// The names an import statement binds, with the line to report them on.
    fn bound(&self, rule: &UnusedImport, statement: Node<'_>, node: Node<'_>, out: &mut Vec<(&'a str, u32)>) {
        let line = |at: Node<'_>| (if rule.line_of_name { at } else { statement }).start_position().row as u32 + 1;
        let mut cursor = node.walk();
        if !cursor.goto_first_child() {
            return;
        }
        loop {
            let (child, kind) = (cursor.node(), cursor.node().kind());
            if rule.skip_fields.iter().any(|f| cursor.field_name() == Some(f.as_str())) {
                // Where the import comes from, not what it brings.
            } else if rule.aliased.iter().any(|k| k == kind) {
                self.aliased(rule, child, line(child), out);
            } else if rule.binders.iter().any(|k| k == kind) {
                out.push((first_component(self.text(child)), line(child)));
            } else if rule.containers.iter().any(|k| k == kind) {
                self.bound(rule, statement, child, out);
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }

    fn aliased(&self, rule: &UnusedImport, node: Node<'_>, line: u32, out: &mut Vec<(&'a str, u32)>) {
        let Some(name) = node.child_by_field_name(&rule.name_field).map(|n| self.text(n)) else {
            return;
        };
        match node.child_by_field_name(&rule.alias_field).map(|n| self.text(n)) {
            Some(alias) if rule.explicit_reexport && name.rsplit('.').next() == Some(alias) => {}
            Some(alias) => out.push((alias, line)),
            None => out.push((first_component(name), line)),
        }
    }

    /// The names the module lists as its interface (`__all__ = ["a", "b"]`).
    fn exports(&self, rule: &UnusedImport, root: Node<'_>) -> HashSet<String> {
        let mut out = HashSet::new();
        let Some(exports) = &rule.exports else {
            return out;
        };
        let mut cursor = root.walk();
        for statement in root.named_children(&mut cursor) {
            for node in std::iter::once(statement).chain(statement.named_child(0)).filter(|n| exports.statements.iter().any(|k| k == n.kind())) {
                out.extend(self.listed(rule, exports, node));
            }
        }
        out
    }

    /// The strings of the list `node` assigns to the exports name, if it does.
    fn listed(&self, rule: &UnusedImport, exports: &Exports, node: Node<'_>) -> Vec<String> {
        let named = node.child_by_field_name(&exports.target).is_some_and(|t| self.text(t) == exports.name);
        let list = node.child_by_field_name(&exports.value).filter(|v| named && exports.containers.iter().any(|k| k == v.kind()));
        let Some(list) = list else {
            return Vec::new();
        };
        let mut cursor = list.walk();
        let items: Vec<Node<'_>> = list.named_children(&mut cursor).filter(|i| exports.items.iter().any(|k| k == i.kind())).collect();
        items.into_iter().map(|item| self.content(rule, item)).collect()
    }

    /// The text inside a string literal, without its quotes.
    fn content(&self, rule: &UnusedImport, string: Node<'_>) -> String {
        let mut cursor = string.walk();
        let parts: Vec<String> =
            string.children(&mut cursor).filter(|c| rule.strings.iter().any(|k| k == c.kind())).map(|c| self.literal(c)).collect();
        parts.concat().trim().to_string()
    }

    /// Any string of the file mentions the name as a word.
    fn in_a_string(&self, name: &str) -> bool {
        Regex::new(&format!(r"\b{}\b", regex::escape(name))).is_ok_and(|rx| rx.is_match(&self.strings))
    }
}

/// `a.b.c` binds `a`.
fn first_component(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}
