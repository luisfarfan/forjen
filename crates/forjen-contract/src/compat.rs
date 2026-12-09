//! Whether a contract stayed additive: a document a released version wrote still reads as the same thing
//! now, and one written now still reads where that version reads it. Within a `schema`, a field is never
//! removed, never retyped and never newly required; a value of a closed set (a state, a class) is never
//! taken away. New fields and new values may appear: readers ignore what they do not know.

use std::collections::BTreeSet;

use serde_json::Value;

struct Pair<'a> {
    old_root: &'a Value,
    new_root: &'a Value,
    seen: BTreeSet<(String, String)>,
    broken: Vec<String>,
}

/// Follows a `$ref` into the document's `$defs` (or `definitions`); anything else is itself.
fn resolve<'a>(root: &'a Value, schema: &'a Value) -> (&'a Value, String) {
    match schema.get("$ref").and_then(Value::as_str) {
        Some(reference) => {
            let name = reference.rsplit('/').next().unwrap_or("");
            let found = root.get("$defs").or_else(|| root.get("definitions")).and_then(|d| d.get(name));
            (found.unwrap_or(schema), name.to_string())
        }
        None => (schema, String::new()),
    }
}

fn types(schema: &Value) -> BTreeSet<String> {
    match schema.get("type") {
        Some(Value::String(t)) => BTreeSet::from([t.clone()]),
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => BTreeSet::new(),
    }
}

/// The values of a closed set, however the schema writes them (`enum`, or `oneOf` of `const`).
fn values(schema: &Value) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = schema.get("enum").and_then(Value::as_array).into_iter().flatten().map(Value::to_string).collect();
    for variant in ["oneOf", "anyOf"].iter().filter_map(|k| schema.get(*k)?.as_array()).flatten() {
        out.extend(variant.get("const").map(Value::to_string));
        out.extend(variant.get("enum").and_then(Value::as_array).into_iter().flatten().map(Value::to_string));
    }
    out
}

fn names(schema: &Value, key: &str) -> BTreeSet<String> {
    match key {
        "required" => schema.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => schema.get(key).and_then(Value::as_object).into_iter().flatten().map(|(k, _)| k.clone()).collect(),
    }
}

impl Pair<'_> {
    fn check(&mut self, old: &Value, new: &Value, at: &str) {
        let (old, old_name) = resolve(self.old_root, old);
        let (new, new_name) = resolve(self.new_root, new);
        if !(old_name.is_empty() && new_name.is_empty()) && !self.seen.insert((old_name, new_name)) {
            return;
        }
        let (old_types, new_types) = (types(old), types(new));
        if !old_types.is_empty() && old_types != new_types {
            self.broken.push(format!("{at}: was {old_types:?}, is {new_types:?}"));
        }
        if let Some(gone) = values(old).difference(&values(new)).next() {
            self.broken.push(format!("{at}: the value {gone} is gone"));
        }
        let old_required = names(old, "required");
        for newly in names(new, "required").difference(&old_required) {
            self.broken.push(format!("{at}.{newly}: required now, and documents written before may lack it"));
        }
        let new_properties = new.get("properties");
        for (field, old_field) in old.get("properties").and_then(Value::as_object).into_iter().flatten() {
            match new_properties.and_then(|p| p.get(field)) {
                Some(new_field) => self.check(old_field, new_field, &format!("{at}.{field}")),
                None => self.broken.push(format!("{at}.{field}: removed")),
            }
        }
        for key in ["items", "additionalProperties"] {
            if let (Some(o), Some(n)) = (old.get(key).filter(|v| v.is_object()), new.get(key).filter(|v| v.is_object())) {
                self.check(o, n, &format!("{at}[]"));
            }
        }
        // An optional value (`anyOf` of a reference and null) is followed through its reference.
        let first_ref = |s: &Value| s.get("anyOf").and_then(Value::as_array).and_then(|l| l.iter().find(|v| v.get("$ref").is_some())).cloned();
        if let (Some(o), Some(n)) = (first_ref(old), first_ref(new)) {
            self.check(&o, &n, at);
        }
    }
}

/// What a schema broke against the one a released version published; empty when it stayed additive.
pub fn breaks(old: &Value, new: &Value) -> Vec<String> {
    let mut pair = Pair { old_root: old, new_root: new, seen: BTreeSet::new(), broken: Vec::new() };
    pair.check(old, new, "$");
    pair.broken
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_change_is_additive_only_when_nothing_is_removed_retyped_newly_required_or_taken_from_a_set() {
        let old = json!({"type": "object", "required": ["a"], "properties": {
            "a": {"type": "string"}, "b": {"type": "integer"}, "s": {"$ref": "#/$defs/State"}
        }, "$defs": {"State": {"type": "string", "enum": ["passed", "failed"]}}});
        let added = json!({"type": "object", "required": ["a"], "properties": {
            "a": {"type": "string"}, "b": {"type": "integer"}, "c": {"type": "boolean"}, "s": {"$ref": "#/$defs/State"}
        }, "$defs": {"State": {"type": "string", "enum": ["passed", "failed", "reused"]}}});
        assert!(breaks(&old, &added).is_empty(), "{:?}", breaks(&old, &added));
        let broken = json!({"type": "object", "required": ["a", "c"], "properties": {
            "a": {"type": "integer"}, "c": {"type": "boolean"}, "s": {"$ref": "#/$defs/State"}
        }, "$defs": {"State": {"type": "string", "enum": ["passed"]}}});
        let said = breaks(&old, &broken).join(" | ");
        for expected in ["$.a: was", "$.b: removed", "$.c: required now", "$.s: the value \"failed\" is gone"] {
            assert!(said.contains(expected), "{expected} in {said}");
        }
    }
}
