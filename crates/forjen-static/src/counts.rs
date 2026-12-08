//! The counted rules that read one node at a time: a function with an untyped parameter, a name declared
//! twice in one scope. What each looks for comes from the language definition (`counts`).

use std::collections::HashMap;

use forjen_contract::analysis::Spot;
use forjen_contract::pack::Redefinition;
use tree_sitter::Node;

use crate::read::Reader;

/// A function (not one nested in another) with a parameter that declares no type. The receiver of a
/// method is exempt. `qualified` is the function's name inside the file.
pub(crate) fn unannotated(reader: &Reader<'_>, node: Node<'_>, qualified: &str, nested: bool) -> Option<Spot> {
    let rule = reader.lang.def.counts.unannotated.as_ref()?;
    if nested || !rule.functions.iter().any(|kind| kind == node.kind()) {
        return None;
    }
    let params = &reader.lang.def.params;
    let list = node.child_by_field_name(&params.field)?;
    let receiver = !params.skip_only_in_methods || reader.is_member(node);
    let mut cursor = list.walk();
    let declared = list.named_children(&mut cursor).filter(|p| !params.ignore_kinds.iter().any(|k| k == p.kind()));
    let untyped = declared.enumerate().any(|(index, param)| {
        let exempt = receiver && index == 0 && params.skip.iter().any(|name| name == reader.first_identifier(param));
        !exempt && !rule.typed.iter().any(|kind| kind == param.kind())
    });
    untyped.then(|| Spot { line: node.start_position().row as u32 + 1, name: qualified.to_string(), first: 0 })
}

/// The declarations of a scope that repeat a name already declared in it. Only the statements directly
/// in the scope are compared; a declaration under a condition may be one of several alternatives.
pub(crate) fn redefinitions(reader: &Reader<'_>, node: Node<'_>) -> Vec<Spot> {
    let Some(rule) = reader.lang.def.counts.redefinition.as_ref() else {
        return Vec::new();
    };
    let Some(scope) = rule.scopes.iter().find(|s| s.kind == node.kind()) else {
        return Vec::new();
    };
    let Some(body) = (if scope.body.is_empty() { Some(node) } else { node.child_by_field_name(&scope.body) }) else {
        return Vec::new();
    };
    let mut first: HashMap<&str, u32> = HashMap::new();
    let mut out = Vec::new();
    let mut cursor = body.walk();
    for statement in body.named_children(&mut cursor) {
        let Some((declaration, name)) = declaration(reader, rule, statement) else {
            continue;
        };
        let line = declaration.start_position().row as u32 + 1;
        match first.get(name) {
            Some(&before) => out.push(Spot { line, name: name.to_string(), first: before }),
            None => {
                first.insert(name, line);
            }
        }
    }
    out
}

/// The declaration a statement makes and its name, unless it is one version of many (an overload).
fn declaration<'t, 's>(reader: &Reader<'s>, rule: &Redefinition, statement: Node<'t>) -> Option<(Node<'t>, &'s str)> {
    let mut decorators = Vec::new();
    let mut declared = statement;
    if reader.lang.def.nodes.wrapper.iter().any(|kind| kind == statement.kind()) {
        declared = statement.child_by_field_name(&rule.wrapped)?;
        let mut cursor = statement.walk();
        decorators.extend(statement.named_children(&mut cursor).filter(|c| c.kind() == rule.decorator));
    }
    if !rule.declarations.iter().any(|kind| kind == declared.kind()) {
        return None;
    }
    let name = reader.lang.def.names.fields.iter().find_map(|field| declared.child_by_field_name(field)).map(|n| reader.text(n))?;
    let exempt = rule.exempt_names.iter().any(|n| n == name)
        || decorators.iter().any(|d| rule.exempt_decorators.iter().any(|e| e == decorator_name(reader, rule, *d)));
    (!exempt).then_some((declared, name))
}

/// The name a decorator is known by: `@a.b(c).register` is `register`.
fn decorator_name<'s>(reader: &Reader<'s>, rule: &Redefinition, decorator: Node<'_>) -> &'s str {
    let mut node = decorator.named_child(0).unwrap_or(decorator);
    while let Some(step) = rule.decorator_name.iter().find(|s| s.parent == node.kind()) {
        match node.child_by_field_name(&step.field) {
            Some(next) => node = next,
            None => break,
        }
    }
    reader.text(node)
}
