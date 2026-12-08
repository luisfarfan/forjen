//! Structural analysis of one file: what the ratchet needs to know about it, and nothing else.
//!
//! The analyzer never runs anything. It parses text with a grammar linked into the binary and reads the
//! tree following a declarative language definition. Input size, parse time and tree depth are bounded.

use std::collections::{BTreeMap, HashMap};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use forjen_contract::analysis::{Analysis, Entity, EntityKind, Import, Spot, Suppression, Window};
use sha2::{Digest, Sha256};
use tree_sitter::{Node, Parser};

use crate::cache::Cache;
use crate::lang::{Lang, Languages, extension, grammar, role};
use crate::packs::hex;
use crate::read::{Measure, Reader};
use crate::{counts, names};

/// Name of the entity that stands for control flow at module level (a script body).
pub const MODULE: &str = "<module>";

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_bytes: usize,
    pub max_depth: usize,
    pub timeout: Duration,
    pub window_min_lines: u32,
    pub window_min_nodes: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_bytes: 2 * 1024 * 1024, max_depth: 1500, timeout: Duration::from_secs(5), window_min_lines: 6, window_min_nodes: 40 }
    }
}

/// Analyzes one file. Problems are reported in `Analysis::error`, never as a panic.
pub fn analyze(lang: &Lang, path: &str, text: &str, limits: &Limits) -> Analysis {
    let mut out = Analysis { path: path.into(), lang: lang.def.name.clone(), ..Analysis::default() };
    // Code inside another format: only the code is read, where it stands.
    let split = lang.embedded(extension(path).unwrap_or("")).map(|rule| rule.split(text));
    let (text, template) = split.as_ref().map_or((text, None), |split| (split.code.as_str(), Some(&split.words)));
    match parse_and_walk(lang, &Input { path, text, template }, limits, &mut out) {
        Ok(()) => {
            if let Some(split) = split {
                (out.code_lines, out.template_lines) = (split.lines, split.template_lines);
            }
            out
        }
        Err(error) => Analysis { path: path.into(), lang: lang.def.name.clone(), error: Some(error), ..Analysis::default() },
    }
}

/// Analyzes one file, from the cache when it holds exactly this analysis.
fn analyze_cached(lang: &Lang, path: &str, text: &str, limits: &Limits, cache: &Cache) -> Analysis {
    let Some(key) = cache.key(lang, path, text, limits) else {
        return analyze(lang, path, text, limits);
    };
    if let Some(mut hit) = cache.get(&key) {
        // The same bytes under another name: the analysis is the same, the path is not.
        hit.path = path.into();
        return hit;
    }
    let found = analyze(lang, path, text, limits);
    cache.put(&key, &found);
    found
}

/// Analyzes many files in parallel. Files of unknown languages are skipped. What the cache holds is not
/// analyzed again; what is analyzed is kept.
pub fn analyze_many(langs: &Languages, files: &[(String, String)], limits: &Limits, cache: &Cache) -> BTreeMap<String, Analysis> {
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(2, usize::from).min(8).min(files.len().max(1));
    let mut out = BTreeMap::new();
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                // Deep syntax trees recurse deeply: the workers get a stack sized for `max_depth`.
                std::thread::Builder::new()
                    .stack_size(64 * 1024 * 1024)
                    .spawn_scoped(scope, || {
                        let mut done = Vec::new();
                        loop {
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            let Some((path, text)) = files.get(index) else {
                                break;
                            };
                            if let Some(lang) = langs.for_path(path) {
                                done.push(analyze_cached(lang, path, text, limits, cache));
                            }
                        }
                        done
                    })
                    .expect("spawning an analysis worker")
            })
            .collect();
        for handle in handles {
            for analysis in handle.join().expect("an analysis worker does not panic") {
                out.insert(analysis.path.clone(), analysis);
            }
        }
    });
    cache.trim();
    out
}

/// What is read: the code of a file and, when it was embedded, the words of what surrounded it.
struct Input<'a> {
    path: &'a str,
    text: &'a str,
    template: Option<&'a std::collections::HashSet<String>>,
}

fn parse_and_walk(lang: &Lang, input: &Input<'_>, limits: &Limits, out: &mut Analysis) -> Result<(), String> {
    let (path, text) = (input.path, input.text);
    if text.len() > limits.max_bytes {
        return Err(format!("larger than {} bytes", limits.max_bytes));
    }
    let name = lang.grammar_for(extension(path).unwrap_or(""));
    let language = grammar(name).ok_or_else(|| format!("no grammar {name:?} in this build"))?;
    let mut parser = Parser::new();
    parser.set_language(&language).map_err(|e| format!("grammar {name}: {e}"))?;
    let bytes = text.as_bytes();
    let deadline = Instant::now() + limits.timeout;
    let mut progress = |_: &tree_sitter::ParseState| {
        if Instant::now() > deadline { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
    };
    let options = tree_sitter::ParseOptions::new().progress_callback(&mut progress);
    let mut read = |offset: usize, _: tree_sitter::Point| -> &[u8] { bytes.get(offset..).unwrap_or(&[]) };
    let tree = parser.parse_with_options(&mut read, None, Some(options)).ok_or_else(|| format!("did not parse within {:?}", limits.timeout))?;
    let root = tree.root_node();
    if depth(root) > limits.max_depth {
        return Err(format!("syntax tree deeper than {} levels", limits.max_depth));
    }
    let rows = text.lines().count() + 1;
    let mut walker = Walker {
        lang,
        src: bytes,
        limits,
        code: vec![false; rows + 1],
        entities: Vec::new(),
        imports: Vec::new(),
        suppressions: Vec::new(),
        windows: Vec::new(),
        counted: BTreeMap::new(),
        shapes: HashMap::new(),
        callbacks: std::collections::HashSet::new(),
        generated: false,
    };
    walker.mark_code(root);
    if !lang.def.blank_string_lines_are_code {
        for (row, line) in text.lines().enumerate().take(walker.code.len()) {
            walker.code[row] &= !line.trim().is_empty();
        }
    }
    walker.collect(root, "", false, false);
    walker.module_entity(root);
    out.code_lines = walker.code.iter().filter(|c| **c).count() as u32;
    out.entities = walker.entities;
    out.imports = walker.imports;
    out.suppressions = walker.suppressions;
    out.windows = walker.windows;
    out.generated = walker.generated;
    let found = names::find(lang, bytes, root, &names::File { path, template: input.template });
    walker.counted.entry("unused-import".into()).or_default().extend(found.unused_imports);
    walker.counted.entry("unused-variable".into()).or_default().extend(found.unused_variables);
    out.counts = walker.counted.into_iter().filter(|(_, spots)| !spots.is_empty()).collect();
    for spots in out.counts.values_mut() {
        spots.sort_by(|a, b| (a.line, &a.name).cmp(&(b.line, &b.name)));
    }
    Ok(())
}

/// Depth of the tree, computed without recursion.
fn depth(root: Node<'_>) -> usize {
    let mut cursor = root.walk();
    let (mut depth, mut max) = (0usize, 0usize);
    loop {
        if cursor.goto_first_child() {
            depth += 1;
            max = max.max(depth);
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return max;
            }
            depth -= 1;
        }
    }
}

struct Walker<'a> {
    lang: &'a Lang,
    src: &'a [u8],
    limits: &'a Limits,
    /// Per row: the row holds code (not only blanks, comments or documentation).
    code: Vec<bool>,
    entities: Vec<Entity>,
    imports: Vec<Import>,
    suppressions: Vec<Suppression>,
    windows: Vec<Window>,
    /// Occurrences of the counted rules found while walking, by rule.
    counted: BTreeMap<String, Vec<Spot>>,
    shapes: HashMap<usize, (u64, u32)>,
    /// Function entities that are not members of a class: callbacks named after what holds them,
    /// functions inside the values of its fields.
    callbacks: std::collections::HashSet<usize>,
    generated: bool,
}

impl<'a> Walker<'a> {
    /// The members a class declares without a body.
    fn signatures(&self, class: Node<'_>) -> u32 {
        let kinds = &self.lang.def.nodes.signatures;
        let Some(body) = class.child_by_field_name("body").filter(|_| !kinds.is_empty()) else {
            return 0;
        };
        let mut cursor = body.walk();
        body.children(&mut cursor).filter(|member| kinds.iter().any(|kind| kind == member.kind())).count() as u32
    }

    fn reader(&self) -> Reader<'_> {
        Reader { lang: self.lang, src: self.src, code: &self.code }
    }

    /// The text of a node, for as long as the source lives.
    fn text(&self, node: Node<'_>) -> &'a str {
        std::str::from_utf8(&self.src[node.byte_range()]).unwrap_or("")
    }

    // --- code lines, comments -------------------------------------------------------------------------

    fn mark_code(&mut self, node: Node<'_>) {
        let roles = self.reader().roles(node);
        if roles & role::COMMENT != 0 {
            self.comment(node);
            return;
        }
        if roles & role::SUPPRESSION_HOLDER != 0 {
            self.suppression(node);
        }
        if roles & role::DOCSTRING_STATEMENT != 0 && self.is_docstring(node) {
            return;
        }
        // Every line of a string that spans several is code, the blank ones too: it is one value.
        // Strings written one after another are several: a comment between two of them is a comment.
        let one_value = roles & role::STRING != 0 && !self.joins_strings(node);
        if node.child_count() == 0 || one_value {
            if node.end_byte() > node.start_byte() {
                let (start, end) = Reader::rows(node);
                for row in start..=end.min(self.code.len() - 1) {
                    self.code[row] = true;
                }
            }
            return;
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.mark_code(child);
        }
    }

    fn joins_strings(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        node.children(&mut cursor).any(|child| self.reader().roles(child) & role::STRING != 0)
    }

    /// A statement that is only a string and comes first in its body documents it.
    fn is_docstring(&self, node: Node<'_>) -> bool {
        if node.named_child_count() != 1 {
            return false;
        }
        let Some(only) = node.named_child(0) else {
            return false;
        };
        if !self.lang.is(only.kind(), role::STRING) {
            return false;
        }
        let mut previous = node.prev_named_sibling();
        while let Some(sibling) = previous {
            if !self.lang.is(sibling.kind(), role::COMMENT) {
                return false;
            }
            previous = sibling.prev_named_sibling();
        }
        true
    }

    fn comment(&mut self, node: Node<'_>) {
        if node.start_position().row < 10 {
            let text = self.text(node);
            if self.lang.def.generated_markers.iter().any(|marker| text.contains(marker.as_str())) {
                self.generated = true;
            }
        }
        self.suppression(node);
    }

    fn suppression(&mut self, node: Node<'_>) {
        let text = self.text(node);
        if self.lang.suppressions.iter().any(|rx| rx.is_match(text)) {
            let justified = self.lang.justified.as_ref().is_some_and(|rx| rx.is_match(text))
                && !self.lang.unjustifiable.as_ref().is_some_and(|rx| rx.is_match(text));
            let shown: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
            self.suppressions.push(Suppression { line: node.start_position().row as u32 + 1, justified, text: shown });
        }
    }

    // --- entities --------------------------------------------------------------------------------------

    fn collect(&mut self, node: Node<'_>, scope: &str, in_function: bool, type_only: bool) {
        let roles = self.reader().roles(node);
        if roles & role::COMMENT != 0 {
            return;
        }
        self.record_redefinitions(node);
        if roles & role::IMPORT != 0 {
            self.import(node, type_only);
        }
        if roles & role::IMPORT_CALL != 0 {
            self.import_call(node);
        }
        let type_only = type_only
            || (roles & role::NESTING != 0
                && self.lang.type_only_under.as_ref().is_some_and(|rx| rx.is_match(self.text(node).lines().next().unwrap_or(""))));
        let mut inside = in_function;
        let mut own_scope: Option<String> = None;
        let mut class_index: Option<usize> = None;
        if roles & role::FUNCTION != 0 {
            inside = true;
            if let Some((name, name_id)) = self.reader().entity_name(node, in_function) {
                let qualified = qualify(scope, &name);
                let direct = name_id.is_some() || node.parent().is_some_and(|p| self.lang.def.names.from_parent.contains_key(p.kind()));
                if !(direct && self.reader().is_member(node)) {
                    self.callbacks.insert(self.entities.len());
                }
                self.function(node, &qualified, name_id, in_function);
                // A callback named after the call that takes it is not a namespace for what it holds.
                if name_id.is_some() || !name.ends_with(" callback") {
                    own_scope = Some(qualified);
                }
            }
        } else if roles & role::CLASS != 0
            && let Some((name, name_id)) = self.reader().entity_name(node, in_function)
        {
            let qualified = qualify(scope, &name);
            class_index = Some(self.entities.len());
            self.class_entity(node, &qualified, name_id);
            own_scope = Some(qualified);
        }
        if roles & role::BLOCK != 0 && inside {
            self.block_windows(node);
        }
        let scope = own_scope.as_deref().unwrap_or(scope);
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.collect(child, scope, inside, type_only);
        }
        if let Some(index) = class_index {
            self.close_class(index, node);
        }
    }

    /// The class entity, before what it holds is known.
    fn class_entity(&mut self, node: Node<'_>, qualified: &str, name_id: Option<usize>) {
        let (start, end) = self.reader().extent(node);
        self.entities.push(Entity {
            kind: EntityKind::Class,
            name: qualified.into(),
            line: start as u32 + 1,
            end: end as u32 + 1,
            body_line: 0,
            code_lines: self.reader().size(self.lang.outer(node)),
            span_lines: self.reader().size(self.lang.outer(node)),
            cyclomatic: 0,
            cognitive: 0,
            nesting: 0,
            params: 0,
            methods: 0,
            hash: self.hash(&[node], name_id),
            member_hashes: Vec::new(),
        });
    }

    /// What the class holds, once its members have been read: how many methods and which.
    fn close_class(&mut self, index: usize, node: Node<'_>) {
        let prefix = format!("{}.", self.entities[index].name);
        let mut members: Vec<String> = self.entities[index + 1..]
            .iter()
            .enumerate()
            .filter(|(offset, _)| !self.callbacks.contains(&(index + 1 + offset)))
            .map(|(_, e)| e)
            .filter(|e| e.kind == EntityKind::Function)
            .filter(|e| e.name.strip_prefix(&prefix).is_some_and(|rest| !rest.contains('.')))
            .map(|e| e.hash.clone())
            .collect();
        members.sort();
        self.entities[index].methods = members.len() as u32 + self.signatures(node);
        self.entities[index].member_hashes = members;
    }

    fn record_redefinitions(&mut self, node: Node<'_>) {
        let found = counts::redefinitions(&self.reader(), node);
        if !found.is_empty() {
            self.counted.entry("redefinition".into()).or_default().extend(found);
        }
    }

    fn function(&mut self, node: Node<'_>, qualified: &str, name_id: Option<usize>, nested: bool) {
        if let Some(spot) = counts::unannotated(&self.reader(), node, qualified, nested) {
            self.counted.entry("unannotated".into()).or_default().push(spot);
        }
        let mut measure = Measure { cyclomatic: 1, cognitive: 0, nesting: 0 };
        self.reader().visit(node, 0, 0, true, &mut measure);
        let (start, end) = self.reader().extent(node);
        let entity = Entity {
            kind: EntityKind::Function,
            name: qualified.into(),
            line: start as u32 + 1,
            end: end as u32 + 1,
            body_line: node.child_by_field_name(&self.lang.def.body_field).map_or(0, |body| body.start_position().row as u32 + 1),
            code_lines: self.reader().own_lines(node),
            span_lines: self.reader().size(self.lang.outer(node)),
            cyclomatic: measure.cyclomatic,
            cognitive: measure.cognitive,
            nesting: measure.nesting,
            params: self.reader().params(node),
            methods: 0,
            hash: self.hash(&[node], name_id),
            member_hashes: Vec::new(),
        };
        self.entities.push(entity);
    }

    /// Structural hash: the tokens of the nodes without comments, documentation, layout or the entity's
    /// own name. The same code keeps its hash when it is moved, re-indented or renamed.
    fn hash(&self, nodes: &[Node<'_>], skip: Option<usize>) -> String {
        let mut hasher = Sha256::new();
        for node in nodes {
            self.tokens(*node, skip, &mut hasher);
        }
        hex(&hasher.finalize()[..8])
    }

    fn tokens(&self, node: Node<'_>, skip: Option<usize>, hasher: &mut Sha256) {
        let roles = self.reader().roles(node);
        if Some(node.id()) == skip || roles & role::COMMENT != 0 {
            return;
        }
        if roles & role::DOCSTRING_STATEMENT != 0 && self.is_docstring(node) {
            return;
        }
        if node.child_count() == 0 {
            hasher.update(&self.src[node.start_byte()..node.end_byte()]);
            hasher.update(b" ");
            return;
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.tokens(child, skip, hasher);
        }
    }

    /// Control flow outside any function or class: a script's body is judged as one function.
    fn module_entity(&mut self, root: Node<'_>) {
        // Only the statements that hold control flow: constants, tables and calls at module level are
        // not a function body.
        let mut cursor = root.walk();
        let statements: Vec<Node<'_>> = root.named_children(&mut cursor).filter(|c| self.reader().roles(*c) & role::NESTING != 0).collect();
        let (Some(first), Some(last)) = (statements.first(), statements.last()) else {
            return;
        };
        let mut measure = Measure { cyclomatic: 1, cognitive: 0, nesting: 0 };
        for statement in &statements {
            self.reader().step(root, *statement, 0, 0, false, &mut measure);
        }
        let entity = Entity {
            kind: EntityKind::Function,
            name: MODULE.into(),
            line: first.start_position().row as u32 + 1,
            end: Reader::rows(*last).1 as u32 + 1,
            body_line: 0,
            code_lines: statements.iter().map(|s| self.reader().span(*s)).sum(),
            span_lines: statements.iter().map(|s| self.reader().span(*s)).sum(),
            cyclomatic: measure.cyclomatic,
            cognitive: measure.cognitive,
            nesting: measure.nesting,
            params: 0,
            methods: 0,
            hash: self.hash(&statements, None),
            member_hashes: Vec::new(),
        };
        self.entities.push(entity);
    }

    // --- imports ---------------------------------------------------------------------------------------

    /// A call that loads a module when it runs: a dependency like any other import.
    fn import_call(&mut self, node: Node<'_>) {
        let text = self.text(node);
        let module =
            self.lang.import_calls.iter().find_map(|rx| rx.captures(text)).and_then(|caps| caps.name("module").map(|m| m.as_str().to_string()));
        if let Some(module) = module.filter(|module| !module.is_empty()) {
            self.imports.push(Import { module, names: Vec::new(), line: node.start_position().row as u32 + 1, type_only: false });
        }
    }

    fn import(&mut self, node: Node<'_>, type_only: bool) {
        let text = self.text(node);
        let type_only = type_only || self.lang.type_only.as_ref().is_some_and(|rx| rx.is_match(text));
        let line = node.start_position().row as u32 + 1;
        for rx in &self.lang.imports {
            let mut matched = false;
            for caps in rx.captures_iter(text) {
                matched = true;
                let module = caps.name("module").map_or("", |m| m.as_str()).to_string();
                if module.is_empty() {
                    continue;
                }
                let names = caps.name("names").map(|m| m.as_str().split(',').filter_map(imported_name).collect()).unwrap_or_default();
                self.imports.push(Import { module, names, line, type_only });
            }
            if matched {
                break;
            }
        }
    }

    // --- duplication windows ---------------------------------------------------------------------------

    /// The shortest runs of consecutive statements of one block that reach the minimum size.
    fn block_windows(&mut self, block: Node<'_>) {
        let mut cursor = block.walk();
        let statements: Vec<Node<'_>> = block.named_children(&mut cursor).filter(|c| !self.lang.is(c.kind(), role::COMMENT)).collect();
        if statements.len() < 2 {
            return;
        }
        let sizes: Vec<u32> = statements.iter().map(|s| self.reader().span(*s)).collect();
        let shapes: Vec<(u64, u32)> = statements.iter().map(|s| self.shape(*s, Some(block))).collect();
        for i in 0..statements.len() {
            let (mut lines, mut weight) = (0u32, 0u32);
            for j in i..statements.len() {
                lines += sizes[j];
                weight += shapes[j].1;
                if lines >= self.limits.window_min_lines && weight >= self.limits.window_min_nodes {
                    if j > i {
                        let mut hasher = Sha256::new();
                        for (shape, _) in &shapes[i..=j] {
                            hasher.update(shape.to_le_bytes());
                        }
                        self.windows.push(Window {
                            hash: hex(&hasher.finalize()[..8]),
                            start: statements[i].start_position().row as u32 + 1,
                            end: Reader::rows(statements[j]).1 as u32 + 1,
                        });
                    }
                    break;
                }
            }
        }
    }

    /// Normalized shape of a node and its weight in named nodes: local names and literal values are
    /// dropped, so renamed variables and changed constants still match; called names are kept.
    fn shape(&mut self, node: Node<'_>, parent: Option<Node<'_>>) -> (u64, u32) {
        if let Some(hit) = self.shapes.get(&node.id()) {
            return *hit;
        }
        let roles = self.reader().roles(node);
        let result = if roles & role::LITERAL != 0 {
            (fnv(FNV_START, b"L"), 1)
        } else if roles & role::IDENTIFIER != 0 {
            if parent.is_some_and(|p| self.lang.keeps(p, node)) {
                (fnv(fnv(FNV_START, b"K"), self.text(node).as_bytes()), 1)
            } else {
                (fnv(FNV_START, b"N"), 1)
            }
        } else if node.child_count() == 0 {
            let kind = fnv(FNV_START, node.kind().as_bytes());
            if node.is_named() { (fnv(kind, self.text(node).as_bytes()), 1) } else { (kind, 0) }
        } else {
            let mut hash = fnv(FNV_START, node.kind().as_bytes());
            let mut weight = u32::from(node.is_named());
            let mut cursor = node.walk();
            let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
            for child in children {
                if self.lang.is(child.kind(), role::COMMENT) {
                    continue;
                }
                let (child_hash, child_weight) = self.shape(child, Some(node));
                hash = fnv(hash, &child_hash.to_le_bytes());
                weight += child_weight;
            }
            (fnv(hash, b")"), weight)
        };
        self.shapes.insert(node.id(), result);
        result
    }
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash ^= 0xff;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

fn qualify(scope: &str, name: &str) -> String {
    if scope.is_empty() { name.to_string() } else { format!("{scope}.{name}") }
}

fn imported_name(raw: &str) -> Option<String> {
    let name = raw.split_whitespace().next()?;
    name.chars().all(|c| c.is_alphanumeric() || c == '_').then(|| name.to_string())
}
