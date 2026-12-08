//! Languages: a grammar registered in the binary plus a declarative definition from a pack.
//!
//! This is the only place that names grammars. Everything the analyzer does with a language comes from
//! its `LanguageDef`.

use std::collections::HashMap;

use forjen_contract::pack::LanguageDef;
use regex::Regex;

/// A grammar statically linked into the binary.
pub fn grammar(name: &str) -> Option<tree_sitter::Language> {
    match name {
        "python" => Some(tree_sitter_python::LANGUAGE.into()),
        "typescript" => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        "tsx" => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
        "rust" => Some(tree_sitter_rust::LANGUAGE.into()),
        _ => None,
    }
}

pub const GRAMMARS: &[&str] = &["python", "typescript", "tsx", "rust"];

pub mod role {
    pub const FUNCTION: u16 = 1 << 0;
    pub const CLASS: u16 = 1 << 1;
    pub const DECISION: u16 = 1 << 2;
    pub const NESTING: u16 = 1 << 3;
    pub const CHAIN_PARENT: u16 = 1 << 4;
    pub const COGNITIVE: u16 = 1 << 5;
    pub const COGNITIVE_FLAT: u16 = 1 << 6;
    pub const COMMENT: u16 = 1 << 7;
    pub const BLOCK: u16 = 1 << 8;
    pub const IMPORT: u16 = 1 << 9;
    pub const DOCSTRING_STATEMENT: u16 = 1 << 10;
    pub const STRING: u16 = 1 << 11;
    pub const IDENTIFIER: u16 = 1 << 12;
    pub const LITERAL: u16 = 1 << 13;
    pub const SUPPRESSION_HOLDER: u16 = 1 << 14;
    pub const IMPORT_CALL: u16 = 1 << 15;
}

/// A language definition compiled for the analyzer.
pub struct Lang {
    pub def: LanguageDef,
    roles: HashMap<String, u16>,
    booleans: HashMap<String, Vec<String>>,
    keep: Vec<(String, String)>,
    same_level: Vec<(String, String)>,
    pub suppressions: Vec<Regex>,
    pub justified: Option<Regex>,
    pub unjustifiable: Option<Regex>,
    pub imports: Vec<Regex>,
    pub import_calls: Vec<Regex>,
    pub type_only_under: Option<Regex>,
    pub type_only: Option<Regex>,
    embedded: Vec<(String, crate::embedded::Rule)>,
    /// Identifies this definition, and the analyzer that reads it, for the analysis cache.
    pub digest: String,
}

impl Lang {
    pub fn compile(def: LanguageDef) -> Result<Lang, String> {
        let mut roles: HashMap<String, u16> = HashMap::new();
        let n = &def.nodes;
        let lists: [(&Vec<String>, u16); 15] = [
            (&n.function, role::FUNCTION),
            (&n.class, role::CLASS),
            (&n.decision, role::DECISION),
            (&n.nesting, role::NESTING),
            (&n.chain_parents, role::CHAIN_PARENT),
            (&n.cognitive, role::COGNITIVE),
            (&n.cognitive_flat, role::COGNITIVE_FLAT),
            (&n.comment, role::COMMENT),
            (&n.block, role::BLOCK),
            (&n.import, role::IMPORT),
            (&n.import_call, role::IMPORT_CALL),
            (&n.docstring_statement, role::DOCSTRING_STATEMENT),
            (&n.string, role::STRING),
            (&def.shape.identifier, role::IDENTIFIER),
            (&def.shape.literal, role::LITERAL),
        ];
        for (kinds, flag) in lists {
            for kind in kinds {
                *roles.entry(kind.clone()).or_default() |= flag;
            }
        }
        for kind in &def.suppressions.kinds {
            *roles.entry(kind.clone()).or_default() |= role::SUPPRESSION_HOLDER;
        }
        let rx = |text: &String, what: &str| Regex::new(text).map_err(|e| format!("language {}: {what} {text:?}: {e}", def.name));
        let suppressions = def.suppressions.patterns.iter().map(|p| rx(p, "suppression")).collect::<Result<_, _>>()?;
        let justified = match def.suppressions.justified.as_str() {
            "" => None,
            text => Some(rx(&text.to_string(), "justified")?),
        };
        let mut imports = Vec::new();
        for pattern in &def.imports.patterns {
            let compiled = rx(&format!("(?m){pattern}"), "import")?;
            if !compiled.capture_names().flatten().any(|name| name == "module") {
                return Err(format!("language {}: import pattern {pattern:?} has no `module` capture", def.name));
            }
            imports.push(compiled);
        }
        let optional = |text: &String, what: &str| {
            if text.is_empty() { Ok(None) } else { rx(text, what).map(Some) }
        };
        let type_only_under = optional(&def.imports.type_only_under, "type_only_under")?;
        let type_only = optional(&def.imports.type_only, "type_only")?;
        let import_calls = def.imports.calls.iter().map(|text| rx(text, "imports.calls")).collect::<Result<Vec<_>, _>>()?;
        let unjustifiable = optional(&def.suppressions.unjustifiable, "unjustifiable")?;
        let booleans = n.boolean.iter().map(|b| (b.kind.clone(), b.operators.clone())).collect();
        let keep = def.shape.keep.iter().map(|k| (k.parent.clone(), k.field.clone())).collect();
        let same_level = def.nodes.cognitive_same_level.iter().map(|k| (k.parent.clone(), k.field.clone())).collect();
        let embedded = def.embedded.iter().map(|e| Ok((e.extension.clone(), crate::embedded::Rule::compile(e)?))).collect::<Result<_, String>>()?;
        let digest = digest(&def);
        Ok(Lang {
            embedded,
            def,
            roles,
            booleans,
            keep,
            same_level,
            suppressions,
            justified,
            unjustifiable,
            imports,
            import_calls,
            type_only_under,
            type_only,
            digest,
        })
    }

    pub fn roles(&self, kind: &str) -> u16 {
        self.roles.get(kind).copied().unwrap_or(0)
    }

    pub fn is(&self, kind: &str, flag: u16) -> bool {
        self.roles(kind) & flag != 0
    }

    /// The operator of a boolean node (`and`, `&&`), or None when the node is not a boolean operator.
    pub fn boolean_operator<'t>(&self, node: tree_sitter::Node<'t>) -> Option<&'t str> {
        let operators = self.booleans.get(node.kind())?;
        let op = node.child_by_field_name("operator").map(|o| o.kind()).unwrap_or("");
        (operators.is_empty() || operators.iter().any(|o| o == op)).then_some(op)
    }

    /// The identifier at `field` of a `parent` node keeps its text in the duplication shape.
    pub fn keeps(&self, parent: tree_sitter::Node<'_>, child: tree_sitter::Node<'_>) -> bool {
        self.keep.iter().any(|(kind, field)| parent.kind() == kind && parent.child_by_field_name(field).is_some_and(|n| n.id() == child.id()))
    }

    /// `child` is a part of `parent` that is read before entering it: not one level deeper.
    pub fn same_level(&self, parent: tree_sitter::Node<'_>, child: tree_sitter::Node<'_>) -> bool {
        self.same_level.iter().any(|(kind, field)| {
            parent.kind() == kind && {
                let mut cursor = parent.walk();
                parent.children_by_field_name(field, &mut cursor).any(|n| n.id() == child.id())
            }
        })
    }

    /// The node whose lines are the definition's: the definition, or what wraps it with its decorators.
    pub fn outer<'t>(&self, node: tree_sitter::Node<'t>) -> tree_sitter::Node<'t> {
        match node.parent() {
            Some(parent) if self.def.nodes.wrapper.iter().any(|kind| kind == parent.kind()) => parent,
            _ => node,
        }
    }

    /// What in a path changes what the analyzer finds in the bytes of a file: the grammar its extension
    /// selects, and whether the file is one a rule skips by name. Everything the analyzer reads from a
    /// path goes through here, so that a cache keyed by these facts and the bytes is exact.
    pub fn path_facts(&self, path: &str) -> String {
        let ext = extension(path).unwrap_or("");
        format!("{}|{}|{}", self.grammar_for(ext), self.skips_unused_imports(path), self.embedded(ext).is_some())
    }

    /// How to take apart a file of this extension, when it holds the language's code among something else.
    pub(crate) fn embedded(&self, extension: &str) -> Option<&crate::embedded::Rule> {
        self.embedded.iter().find(|(ext, _)| ext == extension).map(|(_, rule)| rule)
    }

    /// The unused-import rule never judges this file (a package's `__init__.py`: it only re-exports).
    pub fn skips_unused_imports(&self, path: &str) -> bool {
        let file = path.rsplit('/').next().unwrap_or(path);
        self.def.counts.unused_import.as_ref().is_some_and(|rule| rule.skip_files.iter().any(|name| name == file))
    }

    pub fn grammar_for(&self, extension: &str) -> &str {
        self.def.grammars.get(extension).map(String::as_str).unwrap_or(&self.def.grammar)
    }

    /// The node kinds and fields the counted rules and the references name.
    fn counted_names(&self) -> (Vec<&String>, Vec<&String>) {
        let (c, r) = (&self.def.counts, &self.def.references);
        let (mut kinds, mut fields): (Vec<&String>, Vec<&String>) = (Vec::new(), Vec::new());
        if let Some(rule) = &c.unannotated {
            kinds.extend(rule.functions.iter().chain(&rule.typed));
        }
        if let Some(rule) = &c.unused_import {
            kinds.extend(rule.statements.iter().chain(&rule.containers).chain(&rule.binders).chain(&rule.aliased).chain(&rule.strings));
            fields.extend([&rule.name_field, &rule.alias_field].into_iter().chain(&rule.skip_fields));
            if let Some(exports) = &rule.exports {
                kinds.extend(exports.statements.iter().chain(&exports.containers).chain(&exports.items));
                fields.extend([&exports.target, &exports.value]);
            }
        }
        if let Some(rule) = &c.unused_variable {
            kinds.extend(rule.functions.iter().chain(&rule.skip_statements));
            for target in &rule.targets {
                kinds.extend(std::iter::once(&target.kind).chain(&target.inside));
                fields.extend([&target.name, &target.requires]);
            }
            if let Some(call) = &rule.call {
                kinds.push(&call.parent);
                fields.push(&call.field);
            }
        }
        if let Some(rule) = &c.redefinition {
            kinds.extend(rule.scopes.iter().map(|s| &s.kind).chain(&rule.declarations));
            fields.extend(rule.scopes.iter().map(|s| &s.body).chain([&rule.wrapped]));
            for step in &rule.decorator_name {
                kinds.push(&step.parent);
                fields.push(&step.field);
            }
            kinds.extend([&rule.decorator]);
        }
        for place in r.other.iter().chain(&r.stores).chain(&r.params) {
            kinds.push(&place.parent);
            fields.push(&place.field);
        }
        kinds.extend(r.identifiers.iter().chain(&r.unpack));
        kinds.retain(|kind| !kind.is_empty());
        (kinds, fields)
    }

    /// Every node kind the definition names must exist in each grammar it is used with: a typo in a
    /// definition would otherwise silently measure nothing.
    pub fn validate(&self) -> Result<(), String> {
        let mut grammars: Vec<&str> = vec![&self.def.grammar];
        grammars.extend(self.def.grammars.values().map(String::as_str));
        grammars.sort();
        grammars.dedup();
        for name in grammars {
            let language = grammar(name).ok_or_else(|| format!("language {}: unknown grammar {name:?}", self.def.name))?;
            let known = |kind: &str| language.id_for_node_kind(kind, true) != 0 || language.id_for_node_kind(kind, false) != 0;
            let mut kinds: Vec<&String> = self.roles.keys().collect();
            kinds.extend(self.booleans.keys());
            kinds.extend(self.keep.iter().map(|(parent, _)| parent));
            kinds.extend(self.same_level.iter().map(|(parent, _)| parent));
            kinds.extend(self.def.nodes.wrapper.iter());
            kinds.extend(self.def.nodes.decorators.iter());
            kinds.extend(self.def.nodes.signatures.iter());
            kinds.extend(self.def.nodes.boolean_through.iter());
            kinds.extend(self.def.nodes.boolean_displaced.iter());
            kinds.extend(self.def.names.from_parent.keys());
            kinds.extend(self.def.names.callback_of.keys());
            kinds.extend(self.def.params.ignore_kinds.iter());
            kinds.extend(self.def.mutation.iter().flat_map(|m| m.kinds()));
            let (counted_kinds, counted_fields) = self.counted_names();
            kinds.extend(counted_kinds);
            kinds.sort();
            for kind in kinds {
                if !known(kind) {
                    return Err(format!("language {}: grammar {name} has no node kind {kind:?}", self.def.name));
                }
            }
            let mut fields: Vec<&String> = self.def.names.fields.iter().collect();
            fields.extend(self.keep.iter().map(|(_, field)| field));
            fields.extend(self.same_level.iter().map(|(_, field)| field));
            fields.extend(self.def.names.from_parent.values());
            fields.extend(self.def.names.callback_of.values());
            fields.extend(self.def.mutation.iter().flat_map(|m| m.fields()));
            fields.extend(counted_fields);
            for field in fields.into_iter().chain([&self.def.params.field, &self.def.params.single_field, &self.def.body_field]) {
                if !field.is_empty() && language.field_id_for_name(field).is_none() {
                    return Err(format!("language {}: grammar {name} has no field {field:?}", self.def.name));
                }
            }
        }
        Ok(())
    }
}

/// A fingerprint of a language definition and of what reads it: the definition with its keys in a fixed
/// order, the version of this crate, and the shape of each grammar it is used with.
fn digest(def: &LanguageDef) -> String {
    fn canonical(value: &serde_json::Value, out: &mut String) {
        use serde_json::Value;
        match value {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for key in keys {
                    out.push_str(&format!("{key:?}:"));
                    canonical(&map[key], out);
                    out.push(',');
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for item in items {
                    canonical(item, out);
                    out.push(',');
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut text = format!("{}\0", env!("CARGO_PKG_VERSION"));
    let mut grammars: Vec<&str> = std::iter::once(def.grammar.as_str()).chain(def.grammars.values().map(String::as_str)).collect();
    grammars.sort_unstable();
    grammars.dedup();
    for name in grammars {
        match grammar(name) {
            Some(language) => {
                text.push_str(&format!("{name}:{}:{}:{}\0", language.abi_version(), language.node_kind_count(), language.field_count()))
            }
            None => text.push_str(&format!("{name}:none\0")),
        }
    }
    canonical(&serde_json::to_value(def).unwrap_or_default(), &mut text);
    crate::packs::sha256_hex(text.as_bytes())
}

/// The languages FORJEN can analyze structurally, by file extension.
pub struct Languages {
    langs: Vec<Lang>,
    by_extension: HashMap<String, usize>,
}

impl Languages {
    pub fn compile(defs: Vec<LanguageDef>) -> Result<Languages, String> {
        let mut langs = Vec::new();
        let mut by_extension = HashMap::new();
        for def in defs {
            for ext in def.extensions.iter().chain(def.embedded.iter().map(|e| &e.extension)) {
                by_extension.insert(ext.clone(), langs.len());
            }
            langs.push(Lang::compile(def)?);
        }
        Ok(Languages { langs, by_extension })
    }

    /// The languages of the core pack.
    pub fn core() -> Languages {
        let defs = crate::packs::core().languages().expect("core language definitions parse");
        Languages::compile(defs).expect("core language definitions compile")
    }

    pub fn for_path(&self, path: &str) -> Option<&Lang> {
        let ext = extension(path)?;
        self.by_extension.get(ext).map(|i| &self.langs[*i])
    }

    pub fn by_name(&self, name: &str) -> Option<&Lang> {
        self.langs.iter().find(|l| l.def.name == name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Lang> {
        self.langs.iter()
    }
}

pub fn extension(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty()).then_some(ext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_definitions_match_their_grammars() {
        for lang in Languages::core().iter() {
            lang.validate().unwrap();
        }
    }

    #[test]
    fn a_misspelled_kind_is_caught() {
        let mut def = Languages::core().by_name("python").unwrap().def.clone();
        def.nodes.decision.push("if_statment".into());
        let err = Lang::compile(def).unwrap().validate().unwrap_err();
        assert!(err.contains("if_statment"), "{err}");
    }

    #[test]
    fn extensions_resolve() {
        let langs = Languages::core();
        assert_eq!(langs.for_path("a/b.py").unwrap().def.name, "python");
        assert_eq!(langs.for_path("a/b.tsx").unwrap().grammar_for("tsx"), "tsx");
        assert_eq!(langs.for_path("x.mjs").unwrap().def.name, "typescript");
        assert!(langs.for_path("Makefile").is_none());
        assert!(langs.for_path(".py").is_none());
    }
}
