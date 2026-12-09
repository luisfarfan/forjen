//! Whether a contract stayed additive: a document a released version wrote still reads as the same thing
//! now, and one written now still reads where that version reads it. Within a `schema`, a field is never
//! removed, never retyped and never newly required; a value of a closed set (a state, a class) is never
//! taken away. New fields and new values may appear where readers ignore what they do not know; never in
//! an object that version reads closed.

use std::collections::BTreeSet;

use serde_json::Value;

struct Pair<'a> {
    old_root: &'a Value,
    new_root: &'a Value,
    seen: BTreeSet<(String, String)>,
    broken: Vec<String>,
    /// The document is printed for other programs: an object they read closed takes no new field. A
    /// file FORJEN reads (a pack, a profile) may take new fields; the older FORJEN refusing them is said.
    printed: bool,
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

/// The variants of a choice (`oneOf`, `anyOf`), without the bare `null` of an optional value.
fn variants(schema: &Value) -> Vec<&Value> {
    ["oneOf", "anyOf"]
        .iter()
        .filter_map(|k| schema.get(*k)?.as_array())
        .flatten()
        .filter(|v| v.get("type").and_then(Value::as_str) != Some("null"))
        .collect()
}

/// Whether a value may be null: in its type, or as a variant of its choice.
fn nullable(schema: &Value) -> bool {
    let null_variant = ["oneOf", "anyOf"].iter().filter_map(|k| schema.get(*k)?.as_array()).flatten().any(|v| types(v).contains("null"));
    types(schema).contains("null") || null_variant
}

/// What tells a variant apart: the constant of its tag (`kind = "edit"`), the one property an externally
/// tagged variant has, its `const`, or the definition it refers to.
fn tag(root: &Value, variant: &Value) -> Option<String> {
    let (variant, name) = resolve(root, variant);
    let properties = variant.get("properties").and_then(Value::as_object);
    let by_const = properties.and_then(|p| p.iter().find_map(|(k, v)| v.get("const").map(|c| format!("{k}={c}"))));
    let single = properties.filter(|p| p.len() == 1).and_then(|p| p.keys().next().cloned());
    by_const.or(single).or_else(|| variant.get("const").map(Value::to_string)).or((!name.is_empty()).then_some(name))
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
        if nullable(old) != nullable(new) {
            self.broken.push(format!("{at}: {} null", if nullable(old) { "no longer takes" } else { "now takes" }));
        }
        self.choices(old, new, at);
        let old_required = names(old, "required");
        for newly in names(new, "required").difference(&old_required) {
            self.broken.push(format!("{at}.{newly}: required now, and documents written before may lack it"));
        }
        self.closed(old, new, at);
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
    }

    /// A closed object (`deny_unknown_fields`) of a released version refuses any field it did not have: a
    /// document printed now must not carry one.
    fn closed(&mut self, old: &Value, new: &Value, at: &str) {
        if self.printed && old.get("additionalProperties") == Some(&Value::Bool(false)) {
            for added in names(new, "properties").difference(&names(old, "properties")) {
                self.broken.push(format!("{at}.{added}: added to an object that version reads closed"));
            }
        }
    }

    /// Each variant of a choice is still there, found by its tag, and still reads the same. An optional
    /// value (a reference or null) is a choice of one, followed as the value itself.
    fn choices(&mut self, old: &Value, new: &Value, at: &str) {
        let (old_variants, new_variants) = (variants(old), variants(new));
        if old_variants.len() <= 1 && new_variants.len() <= 1 {
            if !old_variants.is_empty() || !new_variants.is_empty() {
                self.check(old_variants.first().copied().unwrap_or(old), new_variants.first().copied().unwrap_or(new), at);
            }
            return;
        }
        for (i, variant) in old_variants.iter().enumerate() {
            let wanted = tag(self.old_root, variant);
            let found = match &wanted {
                Some(t) => new_variants.iter().find(|v| tag(self.new_root, v).as_ref() == Some(t)),
                None => new_variants.get(i),
            };
            match found {
                Some(n) => self.check(variant, n, &format!("{at}<{}>", wanted.as_deref().unwrap_or("variant"))),
                None => self.broken.push(format!("{at}: the variant {} is gone", wanted.unwrap_or_else(|| i.to_string()))),
            }
        }
    }
}

/// What a schema broke against the one a released version published; empty when it stayed additive.
pub fn breaks(old: &Value, new: &Value) -> Vec<String> {
    let mut pair = Pair { old_root: old, new_root: new, seen: BTreeSet::new(), broken: Vec::new(), printed: false };
    pair.check(old, new, "$");
    pair.broken
}

/// As [`breaks`], for a document FORJEN prints for other programs: a field added to an object a released
/// reader reads closed breaks that reader too.
pub fn breaks_printed(old: &Value, new: &Value) -> Vec<String> {
    let mut pair = Pair { old_root: old, new_root: new, seen: BTreeSet::new(), broken: Vec::new(), printed: true };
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

    #[test]
    fn a_field_added_to_an_object_read_closed_breaks_its_readers() {
        let closed = json!({"type": "object", "additionalProperties": false, "properties": {"a": {"type": "string"}}});
        let added = json!({"type": "object", "additionalProperties": false, "properties": {"a": {"type": "string"}, "b": {"type": "string"}}});
        assert_eq!(breaks_printed(&closed, &added), ["$.b: added to an object that version reads closed"]);
        assert!(breaks(&closed, &added).is_empty(), "a file FORJEN reads may take new fields");
        let open = json!({"type": "object", "properties": {"a": {"type": "string"}}});
        assert!(breaks_printed(&open, &added).is_empty(), "an open object takes new fields");
    }

    #[test]
    fn a_variant_of_a_choice_and_an_optional_value_are_held_too() {
        // A released choice, as 0.3.0 published it: `Allowed` of the verify report.
        let released: Value = serde_json::from_str(include_str!("../../../schemas/baseline/0.3.0/verify-report.v1.json")).unwrap();
        assert!(breaks(&released, &released).is_empty());
        let change = |f: &dyn Fn(&mut Value)| {
            let mut new = released.clone();
            f(&mut new["$defs"]["Allowed"]["oneOf"]);
            breaks(&released, &new).join(" | ")
        };
        let gone = change(&|variants| {
            variants.as_array_mut().unwrap().remove(1);
        });
        assert!(gone.contains("the variant kind=\"exception\" is gone"), "{gone}");
        let retyped = change(&|variants| variants[1]["properties"]["expires"] = json!({"type": "integer"}));
        assert!(retyped.contains("<kind=\"exception\">.expires: was"), "{retyped}");
        let required = change(&|variants| variants[0]["required"] = json!(["kind", "reason", "owner"]));
        assert!(required.contains(".owner: required now"), "{required}");
        let added = change(&|variants| variants.as_array_mut().unwrap().push(json!({"type": "object", "properties": {"kind": {"const": "waived"}}})));
        assert!(added.is_empty(), "a new variant is additive: {added}");

        let optional = json!({"type": "object", "properties": {"x": {"anyOf": [{"$ref": "#/$defs/X"}, {"type": "null"}]}},
            "$defs": {"X": {"type": "object", "properties": {"n": {"type": "integer"}}}}});
        let mut not_null = optional.clone();
        not_null["properties"]["x"] = json!({"$ref": "#/$defs/X"});
        assert!(breaks(&optional, &not_null).join(" | ").contains("$.x: no longer takes null"));
        let mut inner = optional.clone();
        inner["$defs"]["X"]["properties"]["n"] = json!({"type": "string"});
        assert!(breaks(&optional, &inner).join(" | ").contains("$.x.n: was"), "{:?}", breaks(&optional, &inner));
    }
}
