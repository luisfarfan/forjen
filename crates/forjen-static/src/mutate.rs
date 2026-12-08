//! Mutation testing, the side that only reads: which functions to mutate and what the mutants are.
//!
//! A mutant is a byte range of the source and the text that replaces it. What can be mutated and how
//! comes from the language definition (`[mutation]` in a pack): nothing here knows a language. Running
//! the mutants is the job of the command line.
//!
//! Order of the mutants of a function: the nodes of its body in document order (a node before what it
//! contains, siblings left to right), and on each node the operators in the order the definition lists
//! them. The same file always gives the same list.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::analysis::{Entity, EntityKind, Import};
use forjen_contract::pack::{MutationDef, MutationOperator};
use regex::Regex;
use tree_sitter::{Node, Parser, Point, Tree};

use crate::analyze::{self, Limits, MODULE};
use crate::change::Change;
use crate::diff::{self, Tree as Files};
use crate::lang::{Lang, Languages, extension, grammar, role};
use crate::reach::{Foreign, World};
use crate::read::Reader;

/// How many calls away from a declared function a helper is still followed.
pub const DEPTH: usize = 3;
/// A description names at most this many characters of the callee.
const CALLEE_CHARS: usize = 60;

/// One broken version of a function: `start_byte..end_byte` of the file becomes `replacement`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mutant {
    /// Line (from 1) of the node the operator applies to.
    pub line: u32,
    pub operator: String,
    pub description: String,
    pub start_byte: usize,
    pub end_byte: usize,
    pub replacement: String,
}

impl Mutant {
    /// The file with this mutant applied.
    pub fn apply(&self, text: &str) -> String {
        format!("{}{}{}", &text[..self.start_byte], self.replacement, &text[self.end_byte..])
    }
}

/// A change of the source an operator proposes: what range becomes what.
struct Edit {
    range: std::ops::Range<usize>,
    description: String,
    replacement: String,
}

/// The mutants of a function that were worth running, and how many were left out because the file
/// would not parse with them.
#[derive(Debug, Default)]
pub struct Generated {
    pub mutants: Vec<Mutant>,
    pub skipped: u32,
}

/// One file read for mutation: its syntax tree and the functions the analyzer finds in it.
pub struct Source<'l> {
    lang: &'l Lang,
    def: &'l MutationDef,
    text: String,
    tree: Tree,
    entities: Vec<Entity>,
    imports: Vec<Import>,
}

impl<'l> Source<'l> {
    pub fn parse(lang: &'l Lang, path: &str, text: &str) -> Result<Source<'l>, String> {
        let def = lang.def.mutation.as_ref().ok_or_else(|| format!("{path}: the {} language definition has no [mutation] section", lang.def.name))?;
        let analysis = analyze::analyze(lang, path, text, &Limits::default());
        if let Some(error) = analysis.error {
            return Err(format!("{path}: {error}"));
        }
        let tree = parser(lang, path)?.parse(text, None).ok_or_else(|| format!("{path}: did not parse"))?;
        Ok(Source { lang, def, text: text.to_string(), tree, entities: analysis.entities, imports: analysis.imports })
    }

    fn functions(&self) -> impl Iterator<Item = &Entity> {
        self.entities.iter().filter(|e| e.kind == EntityKind::Function && e.name != MODULE)
    }

    pub fn has(&self, name: &str) -> bool {
        self.functions().any(|e| e.name == name)
    }

    pub fn imports(&self) -> &[Import] {
        &self.imports
    }

    /// The body of a function as it is written, without the indentation it sits at: the same text
    /// for a function that only changed its name or its place. `None` when the file has no such function.
    pub fn body(&self, name: &str) -> Option<String> {
        let function = self.node_of(name)?;
        let Some(body) = function.child_by_field_name(&self.def.body) else {
            return Some(String::new());
        };
        // The first line starts at the node; the others carry the indentation of the line the body starts on.
        let line = &self.text[self.text[..body.start_byte()].rfind('\n').map_or(0, |at| at + 1)..];
        let base = line.len() - line.trim_start_matches([' ', '\t']).len();
        let lines = self.text_of(body).lines().enumerate().map(|(index, line)| {
            let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
            line[if index == 0 { 0 } else { indent.min(base) }..].trim_end()
        });
        Some(lines.collect::<Vec<_>>().join("\n"))
    }

    /// The functions whose lines the change edits. The caller says whether the file is touched at all.
    pub fn edited(&self, edits: &dyn Fn(u32, u32) -> bool) -> BTreeSet<String> {
        self.functions().filter(|e| edits(e.line, e.end)).map(|e| e.name.clone()).collect()
    }

    fn text_of(&self, node: Node<'_>) -> &str {
        &self.text[node.byte_range()]
    }

    /// The syntax node of a function: the one that starts and ends where the analyzer says and is named
    /// like it.
    fn node_of(&self, name: &str) -> Option<Node<'_>> {
        let entity = self.functions().find(|e| e.name == name)?;
        let reader = Reader { lang: self.lang, src: self.text.as_bytes(), code: &[] };
        let mut stack = vec![self.tree.root_node()];
        while let Some(node) = stack.pop() {
            if reader.roles(node) & role::FUNCTION != 0 && self.is_entity(&reader, node, entity) {
                return Some(node);
            }
            let mut cursor = node.walk();
            let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
            stack.extend(children.into_iter().rev());
        }
        None
    }

    fn is_entity(&self, reader: &Reader<'_>, node: Node<'_>, entity: &Entity) -> bool {
        let (start, _) = reader.extent(node);
        let (_, end) = Reader::rows(node);
        let named = reader.entity_name(node, false).is_some_and(|(own, _)| entity.name == own || entity.name.ends_with(&format!(".{own}")));
        named && start as u32 + 1 == entity.line && end as u32 + 1 == entity.end
    }

    // --- calls: the helpers of a function --------------------------------------------------------------

    /// The functions of this file that `name` calls directly: `f()`, `self.f()`, `Class.f()`. A call
    /// through anything else (a result, an index, another module) is not followed.
    pub fn callees(&self, name: &str) -> Vec<String> {
        let owner = name.rsplit_once('.').map_or("", |(owner, _)| owner);
        let mut found: Vec<String> = Vec::new();
        for text in self.called(name) {
            if let Some(target) = self.resolve(&text, owner).filter(|t| self.has(t) && !found.contains(t)) {
                found.push(target);
            }
        }
        found
    }

    /// What `name` calls that this file does not define: `f()` and `Q.f()`, where `Q` is not the
    /// function's own object. Where they land is for whoever knows the other files.
    pub fn foreign(&self, name: &str) -> Vec<Foreign> {
        let owner = name.rsplit_once('.').map_or("", |(owner, _)| owner);
        let mut found: Vec<Foreign> = Vec::new();
        for text in self.called(name) {
            if self.resolve(&text, owner).is_none_or(|target| self.has(&target)) {
                continue;
            }
            let dotted = text.replace("::", ".");
            // What was imported under another name is looked for under its own.
            let call = match dotted.split('.').collect::<Vec<_>>().as_slice() {
                [bare] => Foreign { qualifier: None, name: self.imported_as(bare) },
                [qualifier, method] if !self.def.receivers.iter().any(|r| r == qualifier) => {
                    Foreign { qualifier: Some(self.imported_as(qualifier)), name: (*method).to_string() }
                }
                _ => continue,
            };
            if !found.contains(&call) {
                found.push(call);
            }
        }
        found
    }

    /// The name `word` has where it was imported from: `guard` for `check` after `import guard as
    /// check`, the file's own name for `rules` after `import * as rules from './stock-rules'`. A word
    /// no import renames is itself.
    fn imported_as(&self, word: &str) -> String {
        let patterns = [
            format!(r"([A-Za-z_$][\w$]*)\s+as\s+{}\b", regex::escape(word)),
            format!(r#"\*\s+as\s+{}\s+from\s+['"]([^'"]+)['"]"#, regex::escape(word)),
        ];
        let [renamed, whole] = patterns.map(|pattern| Regex::new(&pattern).ok());
        let original = self.imports.iter().filter_map(|import| self.statement_at(import.line)).find_map(|statement| {
            let module = whole.as_ref().and_then(|rx| rx.captures(statement)).map(|found| {
                let file = found[1].rsplit('/').next().unwrap_or_default();
                file.split('.').next().unwrap_or(file).to_string()
            });
            module.or_else(|| renamed.as_ref().and_then(|rx| rx.captures(statement)).map(|found| found[1].to_string()))
        });
        original.unwrap_or_else(|| word.to_string())
    }

    /// The text of the statement that starts on `line`.
    fn statement_at(&self, line: u32) -> Option<&str> {
        let row = (line as usize).checked_sub(1)?;
        let column = self.text.lines().nth(row)?.chars().take_while(|c| c.is_whitespace()).count();
        let at = Point { row, column };
        let mut node = self.tree.root_node().descendant_for_point_range(at, at)?;
        while let Some(parent) = node.parent().filter(|parent| parent.parent().is_some() && parent.start_position().row == row) {
            node = parent;
        }
        Some(self.text_of(node))
    }

    /// The text of what each call inside `name` calls, in document order.
    fn called(&self, name: &str) -> Vec<String> {
        let Some(function) = self.node_of(name) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for node in descendants(function) {
            let Some(call) = self.def.calls.iter().find(|c| node.is_named() && c.kind == node.kind()) else {
                continue;
            };
            if let Some(callee) = node.child_by_field_name(&call.field) {
                found.push(compact(self.text_of(callee)));
            }
        }
        found
    }

    /// The qualified name a callee written as `text` stands for inside a function of `owner`.
    fn resolve(&self, text: &str, owner: &str) -> Option<String> {
        let dotted = text.replace("::", ".");
        if !dotted.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')) {
            return None;
        }
        match dotted.split('.').collect::<Vec<_>>().as_slice() {
            [bare] => Some((*bare).to_string()),
            [receiver, method] if self.def.receivers.iter().any(|r| r == receiver) => (!owner.is_empty()).then(|| format!("{owner}.{method}")),
            [class, method] => Some(format!("{class}.{method}")),
            _ => None,
        }
    }

    // --- mutants ---------------------------------------------------------------------------------------

    /// The mutants of a function whose result still parses.
    pub fn mutants(&self, name: &str) -> Result<Generated, String> {
        let function = self.node_of(name).ok_or_else(|| format!("{name} is not a function of this file"))?;
        let Some(body) = function.child_by_field_name(&self.def.body) else {
            return Ok(Generated::default());
        };
        let mut parser = parser(self.lang, "")?;
        let baseline = error_count(&self.tree);
        let mut out = Generated::default();
        for mutant in self.candidates(body) {
            let broken = parser.parse(mutant.apply(&self.text), None).is_none_or(|tree| error_count(&tree) > baseline);
            if broken {
                out.skipped += 1;
            } else {
                out.mutants.push(mutant);
            }
        }
        Ok(out)
    }

    fn candidates(&self, body: Node<'_>) -> Vec<Mutant> {
        let mut out = Vec::new();
        let mut stack = vec![body];
        while let Some(node) = stack.pop() {
            if node.is_error() || self.def.skip.iter().any(|kind| kind == node.kind()) {
                continue;
            }
            if node.is_named() {
                for operator in self.def.operators.iter().filter(|op| op.kind() == node.kind()) {
                    self.mutate(operator, node, &mut out);
                }
            }
            let mut cursor = node.walk();
            let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
            stack.extend(children.into_iter().rev());
        }
        out
    }

    fn mutate(&self, operator: &MutationOperator, node: Node<'_>, out: &mut Vec<Mutant>) {
        let edits = match operator {
            MutationOperator::Swap { field, pairs, .. } => self.swap(node, field, pairs),
            MutationOperator::Negate { field, index, template, description, .. } => self.negate(node, (field, *index), template, description),
            MutationOperator::Unwrap { prefix, description, .. } => self.unwrap(node, prefix, description),
            MutationOperator::Increment { suffix, .. } => self.increment(node, *suffix),
            MutationOperator::Remove { inner, callee, replacement, .. } => self.remove(node, inner, callee, replacement),
        };
        let line = node.start_position().row as u32 + 1;
        out.extend(edits.into_iter().map(|edit| Mutant {
            line,
            operator: operator.name().to_string(),
            description: edit.description,
            start_byte: edit.range.start,
            end_byte: edit.range.end,
            replacement: edit.replacement,
        }));
    }

    fn swap(&self, node: Node<'_>, field: &str, pairs: &[[String; 2]]) -> Vec<Edit> {
        let mut edits = Vec::new();
        for token in self.tokens(node, field) {
            let text = compact(self.text_of(token));
            if let Some([from, to]) = pairs.iter().find(|[from, _]| *from == text) {
                edits.push(Edit { range: token.byte_range(), description: format!("{from} → {to}"), replacement: to.clone() });
            }
        }
        edits
    }

    /// `at` is the field holding the condition, or without one the number of its named child.
    fn negate(&self, node: Node<'_>, at: (&str, u32), template: &str, description: &str) -> Vec<Edit> {
        let (field, index) = at;
        let condition = if field.is_empty() { node.named_child(index) } else { node.child_by_field_name(field) };
        let edit = |condition: Node<'_>| Edit {
            range: condition.byte_range(),
            description: description.to_string(),
            replacement: template.replace("{}", self.text_of(condition)),
        };
        condition.map(edit).into_iter().collect()
    }

    fn unwrap(&self, node: Node<'_>, prefix: &str, description: &str) -> Vec<Edit> {
        let prefixed = node.child(0).is_some_and(|first| first.kind() == prefix);
        let operand = node.named_child(node.named_child_count().saturating_sub(1) as u32);
        let edit = |operand: Node<'_>| Edit {
            range: node.byte_range(),
            description: description.to_string(),
            replacement: self.text_of(operand).to_string(),
        };
        operand.filter(|_| prefixed).map(edit).into_iter().collect()
    }

    fn increment(&self, node: Node<'_>, suffix: bool) -> Vec<Edit> {
        let text = self.text_of(node);
        let edit = |next: String| Edit { range: node.byte_range(), description: format!("{text} → {next}"), replacement: next };
        bump(text, suffix).map(edit).into_iter().collect()
    }

    fn remove(&self, node: Node<'_>, inner: &[String], callee: &str, replacement: &str) -> Vec<Edit> {
        let Some(call) = self.sole_call(node, inner) else {
            return Vec::new();
        };
        let name = call.child_by_field_name(callee).map(|c| compact(self.text_of(c))).filter(|c| !c.is_empty());
        let shown: String = name.map_or_else(|| "call".to_string(), |n| n.chars().take(CALLEE_CHARS).collect());
        vec![Edit { range: node.byte_range(), description: format!("remove the call {shown}"), replacement: replacement.to_string() }]
    }

    /// The tokens a swap looks at: the node's children at `field`, or the node itself.
    fn tokens<'t>(&self, node: Node<'t>, field: &str) -> Vec<Node<'t>> {
        if field.is_empty() {
            return vec![node];
        }
        let mut cursor = node.walk();
        node.children_by_field_name(field, &mut cursor).collect()
    }

    /// The call a statement consists of, when it is nothing else.
    fn sole_call<'t>(&self, statement: Node<'t>, inner: &[String]) -> Option<Node<'t>> {
        let call = statement.named_child(0).filter(|_| statement.named_child_count() == 1)?;
        inner.iter().any(|kind| kind == call.kind()).then_some(call)
    }
}

fn parser(lang: &Lang, path: &str) -> Result<Parser, String> {
    let name = lang.grammar_for(extension(path).unwrap_or(""));
    let language = grammar(name).ok_or_else(|| format!("no grammar {name:?} in this build"))?;
    let mut parser = Parser::new();
    parser.set_language(&language).map_err(|e| format!("grammar {name}: {e}"))?;
    Ok(parser)
}

/// Every node under `root`, itself included, in document order.
fn descendants(root: Node<'_>) -> Vec<Node<'_>> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        out.push(node);
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        stack.extend(children.into_iter().rev());
    }
    out
}

/// How many places of the tree the grammar could not read.
fn error_count(tree: &Tree) -> usize {
    if !tree.root_node().has_error() {
        return 0;
    }
    descendants(tree.root_node()).iter().filter(|n| n.is_error() || n.is_missing()).count()
}

/// Text on one line with its words one space apart: `not   in` is `not in`.
fn compact(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A number literal plus one, written like the literal (a type suffix stays), or None when the literal
/// is not a plain number.
fn bump(text: &str, suffix: bool) -> Option<String> {
    let clean: String = text.chars().filter(|c| *c != '_').collect();
    let (radix, body) = match clean.get(..2) {
        Some("0x" | "0X") => (16, &clean[2..]),
        Some("0o" | "0O") => (8, &clean[2..]),
        Some("0b" | "0B") => (2, &clean[2..]),
        _ => (10, &clean[..]),
    };
    let digits_end = body.find(|c: char| !c.is_digit(radix)).unwrap_or(body.len());
    let (digits, rest) = body.split_at(digits_end);
    if radix == 10 && rest.starts_with(['.', 'e', 'E']) || body.starts_with('.') {
        return bump_float(body, suffix);
    }
    let value = u128::from_str_radix(digits, radix).ok()?.checked_add(1)?;
    (rest.is_empty() || suffix && rest.chars().all(|c| c.is_ascii_alphanumeric())).then(|| format!("{value}{rest}"))
}

fn bump_float(body: &str, suffix: bool) -> Option<String> {
    let end = number_end(body);
    let value: f64 = body[..end].parse().ok()?;
    let rest = &body[end..];
    let wanted = rest.is_empty() || suffix && rest.chars().all(|c| c.is_ascii_alphanumeric());
    (wanted && value.is_finite()).then(|| format!("{:?}{rest}", value + 1.0))
}

/// Where the digits of a decimal number with a fraction or an exponent end.
fn number_end(body: &str) -> usize {
    let bytes = body.as_bytes();
    let mut end = 0;
    let mut seen_exponent = false;
    while end < bytes.len() {
        let byte = bytes[end];
        let exponent = matches!(byte, b'e' | b'E') && !seen_exponent && end > 0;
        let sign = matches!(byte, b'+' | b'-') && end > 0 && matches!(bytes[end - 1], b'e' | b'E');
        if !(byte.is_ascii_digit() || byte == b'.' || exponent || sign) {
            break;
        }
        seen_exponent |= exponent;
        end += 1;
    }
    end
}

// --- planning ------------------------------------------------------------------------------------------

/// A critical function a profile declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    pub path: String,
    pub function: String,
    pub invariant: String,
    pub test: String,
}

/// A function to mutate: a declared one, or a helper it calls (`via` names the declared function).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub path: String,
    pub entity: String,
    pub invariant: String,
    pub test: String,
    pub via: Option<String>,
}

/// A declared function that the base had and the head no longer has at its path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub path: String,
    pub entity: String,
    pub invariant: String,
    pub message: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub run: Vec<Planned>,
    pub missing: Vec<Missing>,
}

fn planned(declared: &Declared, via: Option<&str>, entity: &str) -> Planned {
    Planned {
        path: declared.path.clone(),
        entity: entity.to_string(),
        invariant: declared.invariant.clone(),
        test: declared.test.clone(),
        via: via.map(str::to_string),
    }
}

/// Which functions to mutate. Without a base: every declared one. With one (`head` and `base` hold the
/// declared files on each side): the declared functions the change edits, the ones that left their
/// path, and the functions of the same file that a declared one calls, up to `DEPTH` calls away, when
/// the change edits them. A declared function that exists on neither side stays in the plan: running
/// it reports that it names nothing.
pub fn plan(langs: &Languages, declared: &[Declared], head: &Files, base: Option<&Files>) -> Plan {
    let Some(base) = base else {
        return Plan { run: declared.iter().map(|d| planned(d, None, &d.function)).collect(), missing: Vec::new() };
    };
    planner(langs, declared, head, base).rows(None)
}

/// The plan of a change, following the calls of the declared functions into the other files of the
/// repository as well (`reach`): a helper that the change edited is mutated wherever it lives.
pub fn plan_across(world: &World<'_>, declared: &[Declared], head: &Files, base: &Files) -> Plan {
    planner(&world.policy.languages, declared, head, base).rows(Some(world))
}

fn planner<'a, 'l>(langs: &'l Languages, declared: &'a [Declared], head: &Files, base: &'a Files) -> Planner<'a, 'l> {
    let heads = declared.iter().map(|d| (d.path.as_str(), read(langs, head, &d.path))).collect();
    Planner { langs, declared, base, change: diff::compare(base, head), heads }
}

fn read<'l>(langs: &'l Languages, files: &Files, path: &str) -> Option<Source<'l>> {
    Source::parse(langs.for_path(path)?, path, files.get(path)?).ok()
}

struct Planner<'a, 'l> {
    langs: &'l Languages,
    declared: &'a [Declared],
    base: &'a Files,
    change: Change,
    heads: BTreeMap<&'a str, Option<Source<'l>>>,
}

impl Planner<'_, '_> {
    fn rows(&self, world: Option<&World<'_>>) -> Plan {
        let mut plan = Plan::default();
        self.declared_rows(&mut plan);
        self.helper_rows(world, &mut plan);
        plan
    }

    /// The head file of a declared function, when it still has the function.
    fn source(&self, declared: &Declared) -> Option<&Source<'_>> {
        self.heads.get(declared.path.as_str())?.as_ref().filter(|s| s.has(&declared.function))
    }

    fn edited(&self, path: &str, source: &Source<'_>) -> BTreeSet<String> {
        if !self.change.touched().contains(path) {
            return BTreeSet::new();
        }
        source.edited(&|from, to| self.change.edits(path, from, to))
    }

    fn declared_rows(&self, plan: &mut Plan) {
        for d in self.declared {
            match self.source(d) {
                Some(source) if self.edited(&d.path, source).contains(&d.function) => plan.run.push(planned(d, None, &d.function)),
                Some(_) => {}
                None if read(self.langs, self.base, &d.path).is_some_and(|s| s.has(&d.function)) => plan.missing.push(left(d)),
                None => plan.run.push(planned(d, None, &d.function)),
            }
        }
    }

    /// The functions a declared one reaches, up to `DEPTH` calls away, that no other declared one
    /// reached first. Unchanged ones are walked through, so a changed one behind them is found.
    fn helper_rows(&self, world: Option<&World<'_>>, plan: &mut Plan) {
        let mut seen: BTreeSet<Place> = self.declared.iter().map(|d| (d.path.clone(), d.function.clone())).collect();
        for d in self.declared {
            let Some(source) = self.source(d) else {
                continue;
            };
            let home = Home { declared: d, source, changed: self.edited(&d.path, source), world };
            let mut frontier = vec![(d.path.clone(), d.function.clone())];
            for _ in 0..DEPTH {
                let reached: Vec<Place> = frontier.iter().flat_map(|place| home.calls(place)).collect();
                frontier = reached.into_iter().filter(|place| seen.insert(place.clone())).collect();
                for (path, entity) in frontier.iter().filter(|place| home.edited(place)) {
                    plan.run.push(Planned { path: path.clone(), ..planned(d, Some(&d.function), entity) });
                }
            }
        }
    }
}

/// A function and the file it is in.
type Place = (String, String);

/// A declared function, its file, and the rest of the repository when calls are followed into it.
struct Home<'p, 'l, 'w> {
    declared: &'p Declared,
    source: &'p Source<'l>,
    changed: BTreeSet<String>,
    world: Option<&'p World<'w>>,
}

impl Home<'_, '_, '_> {
    /// What the function at `place` calls: in its own file, and in the files that one imports.
    fn calls(&self, (path, function): &Place) -> Vec<Place> {
        let elsewhere = (*path != self.declared.path).then(|| self.world.and_then(|world| world.file(path)));
        let source = match &elsewhere {
            None => self.source,
            Some(Some(seen)) => &seen.source,
            Some(None) => return Vec::new(),
        };
        let mut out: Vec<Place> = source.callees(function).into_iter().map(|callee| (path.clone(), callee)).collect();
        if let Some(world) = self.world {
            out.extend(source.foreign(function).iter().flat_map(|call| world.land(path, source, call)));
        }
        out
    }

    fn edited(&self, (path, function): &Place) -> bool {
        if *path == self.declared.path {
            return self.changed.contains(function);
        }
        self.world.and_then(|world| world.file(path)).is_some_and(|seen| seen.edited.contains(function))
    }
}

fn left(declared: &Declared) -> Missing {
    Missing {
        path: declared.path.clone(),
        entity: declared.function.clone(),
        invariant: declared.invariant.clone(),
        message: format!(
            "critical function {} left {} (moved or renamed: update mutation.targets in the same change; deleted: stop declaring it first, in a change of its own)",
            declared.function, declared.path
        ),
    }
}
