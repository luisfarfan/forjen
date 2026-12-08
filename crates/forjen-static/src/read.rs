//! Reading one syntax tree: what a node is, what it is called, how big and how complex it is.
//!
//! Everything here only reads: the tree, the source text and which rows hold code.

use forjen_contract::pack::Built;
use tree_sitter::Node;

use crate::lang::{Lang, role};

/// What an anonymous function is to the code around it.
pub(crate) enum Orphan {
    /// A function holds it: it is part of that function.
    Held,
    /// Nothing holds it and it has a name of its own.
    Named(String),
    /// It only groups what is inside it (a test block).
    Transparent,
}

pub(crate) struct Measure {
    pub cyclomatic: u32,
    pub cognitive: u32,
    pub nesting: u32,
}

pub(crate) struct Reader<'a> {
    pub lang: &'a Lang,
    pub src: &'a [u8],
    /// Per row: the row holds code (not only blanks, comments or documentation).
    pub code: &'a [bool],
}

/// Sizes: rows, code lines, what belongs to a definition.
impl<'a> Reader<'a> {
    /// The roles of a node of the tree. Keywords share their text with node kinds (`class`) and have none.
    pub(crate) fn roles(&self, node: Node<'_>) -> u16 {
        if node.is_named() { self.lang.roles(node.kind()) } else { 0 }
    }

    pub(crate) fn text(&self, node: Node<'_>) -> &'a str {
        std::str::from_utf8(&self.src[node.start_byte()..node.end_byte()]).unwrap_or("")
    }

    pub(crate) fn rows(node: Node<'_>) -> (usize, usize) {
        let (start, end) = (node.start_position(), node.end_position());
        let last = if end.column == 0 && end.row > start.row { end.row - 1 } else { end.row };
        (start.row, last)
    }

    pub(crate) fn span(&self, node: Node<'_>) -> u32 {
        let (start, end) = Self::rows(node);
        self.lines(start, end)
    }

    /// The code lines of a definition, with what is written before it and belongs to it.
    pub(crate) fn size(&self, node: Node<'_>) -> u32 {
        let (start, end) = self.extent(node);
        self.lines(start, end)
    }

    fn lines(&self, start: usize, end: usize) -> u32 {
        self.code.get(start..=end.min(self.code.len() - 1)).map_or(0, |rows| rows.iter().filter(|c| **c).count() as u32)
    }

    /// The rows of a definition with what is written before it and belongs to it (its decorators).
    pub(crate) fn extent(&self, node: Node<'_>) -> (usize, usize) {
        let (mut start, end) = Self::rows(node);
        let decorators = &self.lang.def.nodes.decorators;
        if decorators.is_empty() {
            return (start, end);
        }
        let mut previous = node.prev_sibling();
        while let Some(sibling) = previous {
            if decorators.iter().any(|kind| kind == sibling.kind()) {
                start = sibling.start_position().row;
            } else if sibling.is_named() && self.roles(sibling) & role::COMMENT == 0 {
                // A comment between a decorator and what it decorates does not separate them.
                break;
            }
            previous = sibling.prev_sibling();
        }
        (start, end)
    }

    /// The code lines that are the function's own: all of them, less what it builds where the language
    /// says what that is (the members of the objects it makes and returns).
    pub(crate) fn own_lines(&self, node: Node<'_>) -> u32 {
        let outer = self.lang.outer(node);
        let Some(built) = &self.lang.def.built else {
            return self.size(outer);
        };
        let returned = self.returned_objects(node, built);
        let (start, end) = self.extent(outer);
        let mut skip = vec![false; end + 1];
        // The parent travels with the node: asking the tree for it costs a walk from the root.
        let mut stack: Vec<(Node<'_>, Node<'_>)> = Vec::new();
        let mut cursor = node.walk();
        stack.extend(node.children(&mut cursor).map(|child| (node, child)));
        while let Some((parent, child)) = stack.pop() {
            let member = self.roles(child) & role::CLASS != 0 || built.members.iter().any(|m| m.kind == child.kind() && parent.kind() == m.parent);
            let property = child.is_named()
                && returned.contains(&parent.id())
                && !built.except.iter().any(|kind| kind == child.kind())
                && self.roles(child) & role::COMMENT == 0;
            if member || property {
                let (from, to) = Self::rows(child);
                let (from, to) = (from.max(start + 1), to.min(end));
                skip.iter_mut().take(to + 1).skip(from).for_each(|row| *row = true);
                continue;
            }
            let mut cursor = child.walk();
            stack.extend(child.children(&mut cursor).map(|inner| (child, inner)));
        }
        (start..=end.min(self.code.len() - 1)).filter(|row| self.code[*row] && !skip[*row]).count() as u32
    }

    /// The object literals a function returns: `() => ({ … })`, `return { … }`.
    pub(crate) fn returned_objects(&self, node: Node<'_>, built: &Built) -> Vec<usize> {
        let mut out = Vec::new();
        let mut add = |mut expr: Node<'_>| {
            while built.unwrap.iter().any(|kind| kind == expr.kind()) {
                match expr.named_child(0) {
                    Some(inner) => expr = inner,
                    None => break,
                }
            }
            if expr.kind() == built.object {
                out.push(expr.id());
            }
        };
        let Some(body) = node.child_by_field_name(&built.body) else {
            return out;
        };
        if self.roles(body) & role::BLOCK == 0 {
            add(body);
            return out;
        }
        let mut stack = vec![body];
        while let Some(current) = stack.pop() {
            let mut cursor = current.walk();
            for child in current.children(&mut cursor) {
                if self.roles(child) & (role::FUNCTION | role::CLASS) != 0 {
                    continue;
                }
                if child.kind() == built.returns
                    && let Some(value) = child.named_child(0)
                {
                    add(value);
                }
                stack.push(child);
            }
        }
        out
    }
}

/// Names: what an entity is called and whose it is.
impl<'a> Reader<'a> {
    /// The name of a function or class and, when the name is part of the node, the id of its name node.
    pub(crate) fn entity_name(&self, node: Node<'_>, in_function: bool) -> Option<(String, Option<usize>)> {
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
        let _ = in_function;
        if !names.callback_of.is_empty() || !names.holders.is_empty() {
            match self.orphan_name(node) {
                Orphan::Named(name) => return Some((name, None)),
                Orphan::Transparent => return None,
                Orphan::Held => {}
            }
        }
        names.anonymous_are_entities.then(|| (format!("<anonymous:{}>", node.start_position().row + 1), None))
    }

    /// The name of a callback that no function holds: the field or variable it initializes, else the
    /// call it is passed to.
    pub(crate) fn orphan_name(&self, node: Node<'_>) -> Orphan {
        let names = &self.lang.def.names;
        let mut call: Option<Node<'_>> = None;
        let mut up = node.parent();
        while let Some(parent) = up {
            let roles = self.roles(parent);
            if roles & role::FUNCTION != 0 {
                return Orphan::Held;
            }
            if names.holders.iter().any(|kind| kind == parent.kind())
                && let Some(name) = names.from_parent.get(parent.kind()).and_then(|field| parent.child_by_field_name(field))
            {
                return Orphan::Named(clean(self.text(name)));
            }
            if call.is_none() && names.callback_of.contains_key(parent.kind()) {
                call = Some(parent);
            }
            if roles & role::CLASS != 0 {
                break;
            }
            up = parent.parent();
        }
        let Some(callee) = call.and_then(|c| c.child_by_field_name(&names.callback_of[c.kind()])) else {
            return Orphan::Named("callback".into());
        };
        // A function called where it is written is named by its position, not by its whole text.
        let mut called = callee;
        while called.named_child_count() == 1 && self.roles(called) & role::FUNCTION == 0 {
            match called.named_child(0) {
                Some(inner) if inner.start_byte() > called.start_byte() => called = inner,
                _ => break,
            }
        }
        if self.roles(called) & role::FUNCTION != 0 {
            return Orphan::Named("iife callback".into());
        }
        // `describe.each(cases)("…", fn)` is still a test block: what matters is how the callee starts.
        let head = self.text(callee).split(['.', '(', '<']).next().unwrap_or("").trim();
        if names.transparent_calls.iter().any(|name| name == head) {
            return Orphan::Transparent;
        }
        Orphan::Named(format!("{} callback", clean(self.text(callee))))
    }

    /// The function is a member of a class: written in its body, or the value of one of its fields.
    pub(crate) fn is_member(&self, node: Node<'_>) -> bool {
        let def = &self.lang.def;
        let holder = node.parent().filter(|p| def.nodes.wrapper.iter().any(|k| k == p.kind()) || def.names.from_parent.contains_key(p.kind()));
        let body = holder.unwrap_or(node).parent();
        body.and_then(|b| b.parent()).is_some_and(|class| self.roles(class) & role::CLASS != 0)
    }

    /// The function is defined directly in a class body.
    pub(crate) fn is_method(&self, node: Node<'_>) -> bool {
        let mut up = node.parent();
        while let Some(parent) = up {
            let roles = self.roles(parent);
            if roles & (role::CLASS | role::FUNCTION) != 0 {
                return roles & role::CLASS != 0;
            }
            up = parent.parent();
        }
        false
    }

    pub(crate) fn params(&self, node: Node<'_>) -> u32 {
        let params = &self.lang.def.params;
        if !params.field.is_empty()
            && let Some(list) = node.child_by_field_name(&params.field)
        {
            let receiver = !params.skip_only_in_methods || self.is_method(node);
            let mut cursor = list.walk();
            return list
                .named_children(&mut cursor)
                .filter(|p| !params.ignore_kinds.iter().any(|k| k == p.kind()))
                .enumerate()
                .filter(|(index, p)| {
                    !(receiver && (*index == 0 || !params.skip_only_in_methods) && params.skip.iter().any(|s| s == self.first_identifier(*p)))
                })
                .count() as u32;
        }
        u32::from(!params.single_field.is_empty() && node.child_by_field_name(&params.single_field).is_some())
    }

    pub(crate) fn first_identifier(&self, node: Node<'_>) -> &'a str {
        let mut current = node;
        while current.child_count() > 0 {
            match current.child(0) {
                Some(child) => current = child,
                None => break,
            }
        }
        self.text(current)
    }
}

/// Complexity of the nodes that belong to one function.
impl Reader<'_> {
    /// Complexity of the nodes that belong to one function: nested named functions and classes are
    /// entities of their own; anonymous functions belong to the function that holds them.
    ///
    /// `level` is the cognitive nesting level: it grows inside the structures that break the flow (a
    /// branch, a loop, a handler, an anonymous function). `depth` is the block depth the nesting limit
    /// is about, which also counts the blocks that do not branch (`try`, `with`).
    pub(crate) fn visit(&self, node: Node<'_>, level: u32, depth: u32, in_function: bool, m: &mut Measure) {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            let level = if level > 0 && self.lang.same_level(node, child) { level - 1 } else { level };
            self.step(node, child, level, depth, in_function, m);
        }
    }

    pub(crate) fn step(&self, node: Node<'_>, child: Node<'_>, level: u32, depth: u32, in_function: bool, m: &mut Measure) {
        let roles = self.roles(child);
        if roles & (role::COMMENT | role::CLASS) != 0 {
            return;
        }
        if roles & role::FUNCTION != 0 {
            return self.nested_function(child, level, depth, in_function, m);
        }
        // `else if`: the second `if` continues the chain instead of nesting inside the first. Any other
        // statement under the `else` (`else for …`) is one level deeper, like the block it stands for.
        let chained = self.links_chain(node, child);
        m.cyclomatic += u32::from(roles & role::DECISION != 0);
        if let Some(op) = self.lang.boolean_operator(child) {
            m.cyclomatic += 1;
            m.cognitive += u32::from(self.starts_condition(node, op));
        }
        if roles & role::COGNITIVE != 0 {
            m.cognitive += if chained { 1 } else { 1 + level };
        }
        m.cognitive += u32::from(self.breaks_flat(node, child, roles));
        let deeper = u32::from(roles & role::NESTING != 0 && !chained);
        let harder = u32::from(roles & role::COGNITIVE != 0 && !chained);
        m.nesting = m.nesting.max(depth + deeper);
        self.visit(child, level + harder, depth + deeper, in_function, m);
    }

    /// A function inside the one being measured: an anonymous one is part of it, a level deeper; a named
    /// one is measured on its own and, where the language says so, also adds what it does.
    fn nested_function(&self, child: Node<'_>, level: u32, depth: u32, in_function: bool, m: &mut Measure) {
        if self.entity_name(child, in_function).is_none() {
            self.visit(child, level + 1, depth, true, m);
        } else if self.lang.def.nested_cognitive_counts_in_parent {
            let mut inner = Measure { cyclomatic: 0, cognitive: 0, nesting: 0 };
            self.visit(child, level + 1, 0, true, &mut inner);
            m.cognitive += inner.cognitive;
        }
    }

    /// A boolean operator under `node` opens a new run: its operator differs from the one around it,
    /// and it is not a condition in parentheses inside another.
    fn starts_condition(&self, node: Node<'_>, op: &str) -> bool {
        let through = &self.lang.def.nodes.boolean_through;
        let mut holder = node;
        // Where the grammar put the operator under a postfix node of its last operand, it stands
        // where the expression that holds that node stands.
        if self.lang.def.nodes.boolean_displaced.iter().any(|kind| kind == node.kind()) {
            holder = node.parent().and_then(|comparison| comparison.parent()).unwrap_or(node);
        }
        while through.iter().any(|kind| kind == holder.kind()) {
            match holder.parent() {
                Some(parent) => holder = parent,
                None => break,
            }
        }
        let outer = self.lang.boolean_operator(holder);
        let same_condition = holder.id() != node.id() && outer.is_some();
        !same_condition && outer != Some(op)
    }

    /// An `else` or `elif` that costs a flat one. The `else` of a block that does not branch
    /// (`try … else`) is not a break in the flow.
    fn breaks_flat(&self, node: Node<'_>, child: Node<'_>, roles: u16) -> bool {
        let parent = self.roles(node);
        let of_plain_block = parent & role::NESTING != 0 && parent & role::COGNITIVE == 0;
        roles & role::COGNITIVE_FLAT != 0 && !of_plain_block && !self.continues_chain(child)
    }

    /// `child` is the next link of the chain `node` continues: the same kind of statement as the one
    /// the `else` belongs to.
    fn links_chain(&self, node: Node<'_>, child: Node<'_>) -> bool {
        self.lang.is(node.kind(), role::CHAIN_PARENT) && node.parent().is_some_and(|owner| owner.kind() == child.kind())
    }

    /// An `else` that directly holds the next `if` of a chain: the `if` carries the increment.
    pub(crate) fn continues_chain(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        node.children(&mut cursor).any(|child| self.links_chain(node, child))
    }
}

/// A name as it is written, on one line and without the separator of qualified names.
pub(crate) fn clean(text: &str) -> String {
    let joined: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.replace('.', "·").chars().take(80).collect()
}
