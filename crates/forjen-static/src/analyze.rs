//! Structural analysis of one file: what the ratchet needs to know about it, and nothing else.
//!
//! The analyzer never runs anything. It parses text with a grammar linked into the binary and reads the
//! tree following a declarative language definition. Input size, parse time and tree depth are bounded.

use std::collections::{BTreeMap, HashMap};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use forjen_contract::analysis::{Analysis, Entity, EntityKind, Import, Suppression, Window};
use sha2::{Digest, Sha256};
use tree_sitter::{Node, Parser};

use crate::lang::{Lang, Languages, extension, grammar, role};
use crate::packs::hex;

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
        Limits {
            max_bytes: 2 * 1024 * 1024,
            max_depth: 1500,
            timeout: Duration::from_secs(5),
            window_min_lines: 6,
            window_min_nodes: 40,
        }
    }
}

/// Analyzes one file. Problems are reported in `Analysis::error`, never as a panic.
pub fn analyze(lang: &Lang, path: &str, text: &str, limits: &Limits) -> Analysis {
    let mut out = Analysis {
        path: path.into(),
        lang: lang.def.name.clone(),
        ..Analysis::default()
    };
    match parse_and_walk(lang, path, text, limits, &mut out) {
        Ok(()) => out,
        Err(error) => Analysis {
            path: path.into(),
            lang: lang.def.name.clone(),
            error: Some(error),
            ..Analysis::default()
        },
    }
}

/// Analyzes many files in parallel. Files of unknown languages are skipped.
pub fn analyze_many(
    langs: &Languages,
    files: &[(String, String)],
    limits: &Limits,
) -> BTreeMap<String, Analysis> {
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(2, usize::from)
        .min(8)
        .min(files.len().max(1));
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
                                done.push(analyze(lang, path, text, limits));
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
    out
}

fn parse_and_walk(
    lang: &Lang,
    path: &str,
    text: &str,
    limits: &Limits,
    out: &mut Analysis,
) -> Result<(), String> {
    if text.len() > limits.max_bytes {
        return Err(format!("larger than {} bytes", limits.max_bytes));
    }
    let name = lang.grammar_for(extension(path).unwrap_or(""));
    let language = grammar(name).ok_or_else(|| format!("no grammar {name:?} in this build"))?;
    let mut parser = Parser::new();
    parser
        .set_language(&language)
        .map_err(|e| format!("grammar {name}: {e}"))?;
    let bytes = text.as_bytes();
    let deadline = Instant::now() + limits.timeout;
    let mut progress = |_: &tree_sitter::ParseState| {
        if Instant::now() > deadline {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let options = tree_sitter::ParseOptions::new().progress_callback(&mut progress);
    let mut read =
        |offset: usize, _: tree_sitter::Point| -> &[u8] { bytes.get(offset..).unwrap_or(&[]) };
    let tree = parser
        .parse_with_options(&mut read, None, Some(options))
        .ok_or_else(|| format!("did not parse within {:?}", limits.timeout))?;
    let root = tree.root_node();
    if depth(root) > limits.max_depth {
        return Err(format!(
            "syntax tree deeper than {} levels",
            limits.max_depth
        ));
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
        shapes: HashMap::new(),
        generated: false,
    };
    walker.mark_code(root);
    walker.collect(root, "", false, false);
    walker.module_entity(root);
    out.code_lines = walker.code.iter().filter(|c| **c).count() as u32;
    out.entities = walker.entities;
    out.imports = walker.imports;
    out.suppressions = walker.suppressions;
    out.windows = walker.windows;
    out.generated = walker.generated;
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

struct Measure {
    cyclomatic: u32,
    cognitive: u32,
    nesting: u32,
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
    shapes: HashMap<usize, (u64, u32)>,
    generated: bool,
}

impl<'a> Walker<'a> {
    fn text(&self, node: Node<'_>) -> &'a str {
        std::str::from_utf8(&self.src[node.start_byte()..node.end_byte()]).unwrap_or("")
    }

    fn rows(node: Node<'_>) -> (usize, usize) {
        let (start, end) = (node.start_position(), node.end_position());
        let last = if end.column == 0 && end.row > start.row {
            end.row - 1
        } else {
            end.row
        };
        (start.row, last)
    }

    fn span(&self, node: Node<'_>) -> u32 {
        let (start, end) = Self::rows(node);
        self.code
            .get(start..=end.min(self.code.len() - 1))
            .map_or(0, |rows| rows.iter().filter(|c| **c).count() as u32)
    }

    // --- code lines, comments -------------------------------------------------------------------------

    fn mark_code(&mut self, node: Node<'_>) {
        let roles = self.lang.roles(node.kind());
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
        if node.child_count() == 0 {
            if node.end_byte() > node.start_byte() {
                let (start, end) = Self::rows(node);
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
            if self
                .lang
                .def
                .generated_markers
                .iter()
                .any(|marker| text.contains(marker.as_str()))
            {
                self.generated = true;
            }
        }
        self.suppression(node);
    }

    fn suppression(&mut self, node: Node<'_>) {
        let text = self.text(node);
        if self.lang.suppressions.iter().any(|rx| rx.is_match(text)) {
            let justified = self
                .lang
                .justified
                .as_ref()
                .is_some_and(|rx| rx.is_match(text))
                && !self
                    .lang
                    .unjustifiable
                    .as_ref()
                    .is_some_and(|rx| rx.is_match(text));
            let shown: String = text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(120)
                .collect();
            self.suppressions.push(Suppression {
                line: node.start_position().row as u32 + 1,
                justified,
                text: shown,
            });
        }
    }

    // --- entities --------------------------------------------------------------------------------------

    fn collect(&mut self, node: Node<'_>, scope: &str, in_function: bool, deferred: bool) {
        let roles = self.lang.roles(node.kind());
        if roles & role::COMMENT != 0 {
            return;
        }
        if roles & role::IMPORT != 0 {
            self.import(node, deferred || in_function);
        }
        let deferred =
            deferred
                || (roles & role::NESTING != 0
                    && self.lang.deferred_under.as_ref().is_some_and(|rx| {
                        rx.is_match(self.text(node).lines().next().unwrap_or(""))
                    }));
        let mut inside = in_function;
        let mut own_scope: Option<String> = None;
        let mut class_index: Option<usize> = None;
        let mut function_index: Option<usize> = None;
        if roles & role::FUNCTION != 0 {
            inside = true;
            if let Some((name, name_id)) = self.entity_name(node, in_function) {
                let qualified = qualify(scope, &name);
                function_index = Some(self.entities.len());
                self.function(node, &qualified, name_id);
                // A callback named after the call that takes it is not a namespace for what it holds.
                if name_id.is_some() || !name.ends_with(" callback") {
                    own_scope = Some(qualified);
                }
            }
        } else if roles & role::CLASS != 0
            && let Some((name, name_id)) = self.entity_name(node, in_function)
        {
            let qualified = qualify(scope, &name);
            class_index = Some(self.entities.len());
            let (start, end) = Self::rows(node);
            self.entities.push(Entity {
                kind: EntityKind::Class,
                name: qualified.clone(),
                line: start as u32 + 1,
                end: end as u32 + 1,
                code_lines: self.span(node),
                span_lines: self.span(node),
                cyclomatic: 0,
                cognitive: 0,
                nesting: 0,
                params: 0,
                methods: 0,
                hash: self.hash(&[node], name_id),
                member_hashes: Vec::new(),
            });
            own_scope = Some(qualified);
        }
        if roles & role::BLOCK != 0 && inside {
            self.block_windows(node);
        }
        let scope = own_scope.as_deref().unwrap_or(scope);
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.collect(child, scope, inside, deferred);
        }
        if let Some(index) = function_index.filter(|_| !self.lang.def.nested_lines_count_in_parent)
        {
            let (mut nested, mut reach) = (0, 0);
            for entity in &self.entities[index + 1..] {
                if entity.line > reach {
                    nested += entity.span_lines; // outermost nested entities only
                    reach = entity.end;
                }
            }
            self.entities[index].code_lines =
                self.entities[index].code_lines.saturating_sub(nested);
        }
        if let Some(index) = class_index {
            let prefix = format!("{}.", self.entities[index].name);
            let mut members: Vec<String> = self.entities[index + 1..]
                .iter()
                .filter(|e| e.kind == EntityKind::Function)
                .filter(|e| {
                    e.name
                        .strip_prefix(&prefix)
                        .is_some_and(|rest| !rest.contains('.'))
                })
                .map(|e| e.hash.clone())
                .collect();
            members.sort();
            self.entities[index].methods = members.len() as u32;
            self.entities[index].member_hashes = members;
        }
    }

    /// The name of a function or class and, when the name is part of the node, the id of its name node.
    fn entity_name(&self, node: Node<'_>, in_function: bool) -> Option<(String, Option<usize>)> {
        let names = &self.lang.def.names;
        for field in &names.fields {
            if let Some(name) = node.child_by_field_name(field) {
                return Some((clean(self.text(name)), Some(name.id())));
            }
        }
        if let Some(parent) = node.parent()
            && let Some(field) = names.from_parent.get(parent.kind())
            && let Some(name) = parent.child_by_field_name(field)
            && name.id() != node.id()
        {
            return Some((clean(self.text(name)), None));
        }
        if !in_function {
            // A callback registered at module level: named after the call that takes it.
            let call = node
                .parent()
                .into_iter()
                .chain(node.parent().and_then(|p| p.parent()))
                .find(|n| names.callback_of.contains_key(n.kind()));
            if let Some(callee) =
                call.and_then(|c| c.child_by_field_name(&names.callback_of[c.kind()]))
            {
                return Some((format!("{} callback", clean(self.text(callee))), None));
            }
        }
        names.anonymous_are_entities.then(|| {
            (
                format!("<anonymous:{}>", node.start_position().row + 1),
                None,
            )
        })
    }

    fn function(&mut self, node: Node<'_>, qualified: &str, name_id: Option<usize>) {
        let mut measure = Measure {
            cyclomatic: 1,
            cognitive: 0,
            nesting: 0,
        };
        self.visit(node, 0, 0, true, &mut measure);
        let (start, end) = Self::rows(node);
        let entity = Entity {
            kind: EntityKind::Function,
            name: qualified.into(),
            line: start as u32 + 1,
            end: end as u32 + 1,
            code_lines: self.span(node),
            span_lines: self.span(node),
            cyclomatic: measure.cyclomatic,
            cognitive: measure.cognitive,
            nesting: measure.nesting,
            params: self.params(node),
            methods: 0,
            hash: self.hash(&[node], name_id),
            member_hashes: Vec::new(),
        };
        self.entities.push(entity);
    }

    /// Complexity of the nodes that belong to one function: nested named functions and classes are
    /// entities of their own; anonymous functions belong to the function that holds them.
    fn visit(&self, node: Node<'_>, level: u32, depth: u32, in_function: bool, m: &mut Measure) {
        let chain = self.lang.is(node.kind(), role::CHAIN_PARENT);
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            let roles = self.lang.roles(child.kind());
            if roles & (role::COMMENT | role::CLASS) != 0 {
                continue;
            }
            if roles & role::FUNCTION != 0 {
                if self.entity_name(child, in_function).is_none() {
                    self.visit(child, level + 1, depth, true, m);
                }
                continue;
            }
            // `else if`: the second `if` continues the chain instead of nesting inside the first.
            let chained = chain && roles & (role::NESTING | role::COGNITIVE) != 0;
            if roles & role::DECISION != 0 {
                m.cyclomatic += 1;
            }
            if let Some(op) = self.lang.boolean_operator(child) {
                m.cyclomatic += 1;
                if self.lang.boolean_operator(node) != Some(op) {
                    m.cognitive += 1; // one per run of the same operator
                }
            }
            if roles & role::COGNITIVE != 0 {
                m.cognitive += if chained { 1 } else { 1 + level };
            }
            if roles & role::COGNITIVE_FLAT != 0 && !self.continues_chain(child) {
                m.cognitive += 1;
            }
            let deeper = u32::from(roles & role::NESTING != 0 && !chained);
            m.nesting = m.nesting.max(depth + deeper);
            self.visit(child, level + deeper, depth + deeper, in_function, m);
        }
    }

    /// An `else` that directly holds the next `if` of a chain: the `if` carries the increment.
    fn continues_chain(&self, node: Node<'_>) -> bool {
        if !self.lang.is(node.kind(), role::CHAIN_PARENT) {
            return false;
        }
        let mut cursor = node.walk();
        node.children(&mut cursor)
            .any(|c| self.lang.is(c.kind(), role::COGNITIVE))
    }

    fn params(&self, node: Node<'_>) -> u32 {
        let params = &self.lang.def.params;
        if !params.field.is_empty()
            && let Some(list) = node.child_by_field_name(&params.field)
        {
            let mut cursor = list.walk();
            return list
                .named_children(&mut cursor)
                .filter(|p| !params.ignore_kinds.iter().any(|k| k == p.kind()))
                .filter(|p| !params.skip.iter().any(|s| s == self.first_identifier(*p)))
                .count() as u32;
        }
        u32::from(
            !params.single_field.is_empty()
                && node.child_by_field_name(&params.single_field).is_some(),
        )
    }

    fn first_identifier(&self, node: Node<'_>) -> &'a str {
        let mut current = node;
        while current.child_count() > 0 {
            match current.child(0) {
                Some(child) => current = child,
                None => break,
            }
        }
        self.text(current)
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
        let roles = self.lang.roles(node.kind());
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
        let mut measure = Measure {
            cyclomatic: 1,
            cognitive: 0,
            nesting: 0,
        };
        self.visit(root, 0, 0, false, &mut measure);
        if measure.cyclomatic <= 1 {
            return;
        }
        let mut cursor = root.walk();
        let statements: Vec<Node<'_>> = root
            .named_children(&mut cursor)
            .filter(|c| self.lang.roles(c.kind()) & (role::COMMENT | role::IMPORT) == 0)
            .filter(|c| {
                let (start, end) = Self::rows(*c);
                !self
                    .entities
                    .iter()
                    .any(|e| e.line as usize > start && e.end as usize <= end + 1)
            })
            .collect();
        let (Some(first), Some(last)) = (statements.first(), statements.last()) else {
            return;
        };
        let entity = Entity {
            kind: EntityKind::Function,
            name: MODULE.into(),
            line: first.start_position().row as u32 + 1,
            end: Self::rows(*last).1 as u32 + 1,
            code_lines: statements.iter().map(|s| self.span(*s)).sum(),
            span_lines: statements.iter().map(|s| self.span(*s)).sum(),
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

    fn import(&mut self, node: Node<'_>, deferred: bool) {
        let text = self.text(node);
        let deferred = deferred
            || self
                .lang
                .deferred
                .as_ref()
                .is_some_and(|rx| rx.is_match(text));
        let line = node.start_position().row as u32 + 1;
        for rx in &self.lang.imports {
            let mut matched = false;
            for caps in rx.captures_iter(text) {
                matched = true;
                let module = caps.name("module").map_or("", |m| m.as_str()).to_string();
                if module.is_empty() {
                    continue;
                }
                let names = caps
                    .name("names")
                    .map(|m| m.as_str().split(',').filter_map(imported_name).collect())
                    .unwrap_or_default();
                self.imports.push(Import {
                    module,
                    names,
                    line,
                    deferred,
                });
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
        let statements: Vec<Node<'_>> = block
            .named_children(&mut cursor)
            .filter(|c| !self.lang.is(c.kind(), role::COMMENT))
            .collect();
        if statements.len() < 2 {
            return;
        }
        let sizes: Vec<u32> = statements.iter().map(|s| self.span(*s)).collect();
        let shapes: Vec<(u64, u32)> = statements
            .iter()
            .map(|s| self.shape(*s, Some(block)))
            .collect();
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
                            end: Self::rows(statements[j]).1 as u32 + 1,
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
        let roles = self.lang.roles(node.kind());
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
            if node.is_named() {
                (fnv(kind, self.text(node).as_bytes()), 1)
            } else {
                (kind, 0)
            }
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
    if scope.is_empty() {
        name.to_string()
    } else {
        format!("{scope}.{name}")
    }
}

/// A name on one line, without dots (they separate scopes) and of a bounded length.
fn clean(text: &str) -> String {
    let joined: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.replace('.', "·").chars().take(80).collect()
}

fn imported_name(raw: &str) -> Option<String> {
    let name = raw.split_whitespace().next()?;
    name.chars()
        .all(|c| c.is_alphanumeric() || c == '_')
        .then(|| name.to_string())
}
