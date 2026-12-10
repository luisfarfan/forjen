//! Packs: declarative content. A pack never carries executable code; what it says about a language or a
//! stack is data that the engine interprets.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::profile::{CheckKind, ExecClass, LangLimits};

/// `pack.toml`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PackManifest {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// SPDX identifier of the pack's contents.
    pub license: String,
    /// Where the knowledge comes from: nothing enters a pack without provenance.
    #[serde(default)]
    pub provenance: Vec<Provenance>,
    /// Who answers for the pack's contents: a team or a person.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner: String,
    /// What the pack may make an agent read in every session of one repository.
    #[serde(default, skip_serializing_if = "Budgets::is_empty")]
    pub budgets: Budgets,
    /// Which repositories get each skill (`[skills.<name>]`), rule (`[rules.<name>]`) and command
    /// (`[commands.<name>]`), and whether it is still active. Without an entry: active, for every one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skills: BTreeMap<String, Distribution>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, Distribution>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub commands: BTreeMap<String, Distribution>,
    /// The scripts of the pack's skills that are written with their execute bits, by path
    /// (`skills/<name>/scripts/tool`). Each is text that starts with `#!`; any other executable is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub executables: Vec<String>,
}

/// Limits on what a pack makes an agent carry. Every agent session pays for them.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Budgets {
    /// Bytes of the rules one repository receives (rules are read in every session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules_bytes: Option<u64>,
    /// Characters of the descriptions of the skills one repository receives (listed in every session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_chars: Option<u64>,
}

impl Budgets {
    pub fn is_empty(&self) -> bool {
        self.rules_bytes.is_none() && self.description_chars.is_none()
    }
}

/// Where in its life an item of a pack is. Only an active one is written into repositories.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    #[default]
    Active,
    /// Being judged: kept in the pack, not distributed.
    UnderReview,
    /// No longer distributed; a copy FORJEN wrote is removed by the next `update`.
    Retired,
}

/// How one item of a pack is distributed.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Distribution {
    #[serde(default)]
    pub status: Status,
    /// Repository names or tags that receive it; `_all` for every repository.
    #[serde(default = "everyone")]
    pub consumers: Vec<String>,
    /// Tags a receiving repository must have. A repository that receives it without them is an error,
    /// never a silent skip: the tags or the entry are wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// Tags a receiving repository must not have, with the same rule.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excludes: Vec<String>,
    /// The agents it is written for (`claude`, `codex`). Empty: every agent of the profile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    /// Who answers for it, when not the pack's owner.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner: String,
    /// The decision that placed or retired it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub decision: String,
    /// Where it comes from: `engineering` (written here), `vendored` or `third-party` (changed upstream,
    /// so the lab proposes no change to it), `repo`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub origin: String,
    /// Other items of the pack, of the same kind, that rely on it: it cannot be retired while one of
    /// them is active.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<String>,
    /// A capability the team cannot go without: never retired by a proposal, whatever its use says.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub critical: bool,
}

impl Distribution {
    /// Changed upstream: a local change would be lost or would fork it.
    pub fn foreign(&self) -> bool {
        matches!(self.origin.as_str(), "vendored" | "third-party")
    }
}

impl Default for Distribution {
    fn default() -> Self {
        Distribution {
            status: Status::Active,
            consumers: everyone(),
            requires: Vec::new(),
            excludes: Vec::new(),
            agents: Vec::new(),
            owner: String::new(),
            decision: String::new(),
            origin: String::new(),
            used_by: Vec::new(),
            critical: false,
        }
    }
}

fn everyone() -> Vec<String> {
    vec!["_all".into()]
}

/// The repository an item is chosen for: its name, its identity (`git:<sha>`, empty when unknown), its tags
/// and the agent it is written for.
pub struct Receiver<'a> {
    pub repo: &'a str,
    pub id: &'a str,
    pub tags: &'a [String],
    pub agent: &'a str,
}

impl Distribution {
    /// Whether `receiver` gets the item. Chosen for a repository whose tags contradict `requires` or
    /// `excludes`: an error naming both.
    pub fn selects(&self, name: &str, receiver: &Receiver) -> Result<bool, String> {
        if self.status != Status::Active || !(self.agents.is_empty() || self.agents.iter().any(|a| a == receiver.agent)) {
            return Ok(false);
        }
        let chosen = self
            .consumers
            .iter()
            .any(|c| c == "_all" || c == receiver.repo || (!receiver.id.is_empty() && c == receiver.id) || receiver.tags.contains(c));
        if !chosen {
            return Ok(false);
        }
        let missing: Vec<&String> = self.requires.iter().filter(|t| !receiver.tags.contains(t)).collect();
        let forbidden: Vec<&String> = self.excludes.iter().filter(|t| receiver.tags.contains(t)).collect();
        if !missing.is_empty() || !forbidden.is_empty() {
            return Err(format!(
                "{name} is chosen for {} but it requires the tags {missing:?} and excludes {forbidden:?}: fix the repository's tags or the entry",
                receiver.repo
            ));
        }
        Ok(true)
    }
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub what: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
}

/// A format that holds code of a language among something else. Only the code is analyzed; the lines
/// around it count for the size of the file, and a name they mention is used.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Embedded {
    pub extension: String,
    /// The line that opens and closes a block of code at the top of the file (`---`).
    #[serde(default)]
    pub fence: String,
    /// Elements whose bodies are code (`script`).
    #[serde(default)]
    pub elements: Vec<String>,
    /// An opening tag this pattern matches holds data, not code.
    #[serde(default)]
    pub data_tag: String,
}

/// `lang/<name>.toml`: everything the structural analyzer knows about a language.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LanguageDef {
    pub name: String,
    /// Grammar registered in the binary under this name.
    pub grammar: String,
    pub extensions: Vec<String>,
    /// Extensions parsed with another registered grammar (`tsx = "tsx"`).
    #[serde(default)]
    pub grammars: BTreeMap<String, String>,
    /// Files of another format that hold this language's code (a component with a script block).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embedded: Vec<Embedded>,
    /// Globs of test code.
    #[serde(default)]
    pub tests: Vec<String>,
    /// Text in the first lines of a file that marks it as generated.
    #[serde(default)]
    pub generated_markers: Vec<String>,
    pub nodes: Nodes,
    #[serde(default)]
    pub names: Names,
    #[serde(default)]
    pub params: Params,
    /// Field of a function node that holds its body: where its executable lines begin.
    #[serde(default = "body")]
    pub body_field: String,
    #[serde(default)]
    pub shape: Shape,
    #[serde(default)]
    pub suppressions: Suppressions,
    #[serde(default)]
    pub imports: ImportRules,
    /// The findings counted per file besides size and complexity. A language without a section simply
    /// has none of them (a compiled language leaves them to its compiler).
    #[serde(default)]
    pub counts: Counts,
    /// What an identifier in this language is to the code around it, for the rules that follow names.
    #[serde(default)]
    pub references: References,
    /// Default limits: `limits.<source|test>.<metric>`.
    #[serde(default)]
    pub limits: LangLimits,
    /// Metrics that mean nothing in this language and are never reported.
    #[serde(default)]
    pub not_applicable: Vec<String>,
    /// Where functions routinely build and return their members (a factory returning an object of
    /// methods): what counts as built, so that it is measured on its own and not as the builder's size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built: Option<Built>,
    /// The blank lines inside a string that spans several lines are code, as the rest of the string is.
    #[serde(default)]
    pub blank_string_lines_are_code: bool,
    /// What a named function defined inside another does adds to the outer one's cognitive complexity,
    /// one level deeper, besides being measured on its own.
    #[serde(default)]
    pub nested_cognitive_counts_in_parent: bool,
    /// How the source of this language is mutated. Without it the language has no mutation testing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation: Option<MutationDef>,
}

/// `[mutation]` of a language definition: the small edits that break logic without breaking syntax, and
/// how a function is found and followed. Kinds and fields are the grammar's.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MutationDef {
    /// Field of a function node holding its body: only what is inside it is mutated.
    pub body: String,
    /// Nodes that are never entered: text, annotations, decorators, parameter lists.
    #[serde(default)]
    pub skip: Vec<String>,
    /// Names that stand for the receiver of a method (`self`, `this`): a call through one stays in the class.
    #[serde(default)]
    pub receivers: Vec<String>,
    /// Nodes that are calls, and the field holding what they call.
    #[serde(default)]
    pub calls: Vec<MutationCall>,
    /// Tried in this order on every node; a node can yield several mutants.
    #[serde(default)]
    pub operators: Vec<MutationOperator>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MutationCall {
    pub kind: String,
    pub field: String,
}

/// One family of mutants. `name` is the operator shown in findings; `kind` is the node it applies to.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum MutationOperator {
    /// Replaces a token with its counterpart (`<` with `<=`, `and` with `or`, `true` with `false`).
    /// The token is the node's child at `field` (every such child), or the node itself without one.
    Swap {
        name: String,
        kind: String,
        #[serde(default)]
        field: String,
        /// `[from, to]`; the description is `from → to`.
        pairs: Vec<[String; 2]>,
    },
    /// Replaces a condition with its negation: `template` has `{}` where the condition goes. The
    /// condition is the node's child at `field`, or its named child number `index`.
    Negate {
        name: String,
        kind: String,
        #[serde(default)]
        field: String,
        #[serde(default)]
        index: u32,
        template: String,
        description: String,
    },
    /// Replaces a prefix operation (`not x`, `!x`) with its operand.
    Unwrap { name: String, kind: String, prefix: String, description: String },
    /// Replaces a number with the number plus one. `suffix`: the literal may end in a type (`10u32`).
    Increment {
        name: String,
        kind: String,
        #[serde(default)]
        suffix: bool,
    },
    /// Replaces a statement that only makes a call (one of `inner`) with `replacement`.
    Remove { name: String, kind: String, inner: Vec<String>, callee: String, replacement: String },
}

impl MutationOperator {
    pub fn name(&self) -> &str {
        match self {
            Self::Swap { name, .. }
            | Self::Negate { name, .. }
            | Self::Unwrap { name, .. }
            | Self::Increment { name, .. }
            | Self::Remove { name, .. } => name,
        }
    }

    pub fn kind(&self) -> &str {
        match self {
            Self::Swap { kind, .. }
            | Self::Negate { kind, .. }
            | Self::Unwrap { kind, .. }
            | Self::Increment { kind, .. }
            | Self::Remove { kind, .. } => kind,
        }
    }
}

impl MutationDef {
    /// Every node kind the definition names: each must exist in the grammar.
    pub fn kinds(&self) -> Vec<&String> {
        let mut kinds: Vec<&String> = self.skip.iter().chain(self.calls.iter().map(|c| &c.kind)).collect();
        for operator in &self.operators {
            kinds.push(match operator {
                MutationOperator::Swap { kind, .. }
                | MutationOperator::Negate { kind, .. }
                | MutationOperator::Unwrap { kind, .. }
                | MutationOperator::Increment { kind, .. }
                | MutationOperator::Remove { kind, .. } => kind,
            });
            if let MutationOperator::Remove { inner, .. } = operator {
                kinds.extend(inner);
            }
        }
        kinds
    }

    /// Every field the definition names: each must exist in the grammar.
    pub fn fields(&self) -> Vec<&String> {
        let mut fields: Vec<&String> = std::iter::once(&self.body).chain(self.calls.iter().map(|c| &c.field)).collect();
        for operator in &self.operators {
            match operator {
                MutationOperator::Swap { field, .. } | MutationOperator::Negate { field, .. } => fields.push(field),
                MutationOperator::Remove { callee, .. } => fields.push(callee),
                MutationOperator::Unwrap { .. } | MutationOperator::Increment { .. } => {}
            }
        }
        fields
    }
}

fn body() -> String {
    "body".into()
}

/// Which syntax nodes play each role. Kinds are the grammar's node kinds.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Nodes {
    pub function: Vec<String>,
    #[serde(default)]
    pub class: Vec<String>,
    /// Each occurrence adds one path (cyclomatic complexity).
    #[serde(default)]
    pub decision: Vec<String>,
    /// Boolean operators: a node kind and, when the kind is generic, the operators that count.
    #[serde(default)]
    pub boolean: Vec<Boolean>,
    /// Wrappers a boolean expression is read through: one in parentheses inside another is part of the
    /// same condition and adds nothing more to the cognitive complexity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boolean_through: Vec<String>,
    /// Postfix nodes under which the grammar puts a boolean expression that the language puts around
    /// them (`a && b()! >= 0` read as `(a && b())! >= 0`). A boolean operator found directly under one
    /// is read as standing where the comparison that holds it stands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boolean_displaced: Vec<String>,
    /// Each occurrence nests what it contains one level deeper.
    #[serde(default)]
    pub nesting: Vec<String>,
    /// A nesting node directly under one of these continues a chain (`else if`) and adds no level.
    #[serde(default)]
    pub chain_parents: Vec<String>,
    /// Adds 1 plus the current depth (cognitive complexity).
    #[serde(default)]
    pub cognitive: Vec<String>,
    /// Adds a flat 1 (cognitive complexity): `else`, `elif`.
    #[serde(default)]
    pub cognitive_flat: Vec<String>,
    /// Parts of a structure that are read before entering it (the condition of an `if`): what they hold
    /// is not one level deeper.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cognitive_same_level: Vec<Keep>,
    /// Nodes that wrap a definition with what belongs to it (decorators): the definition's size is the
    /// wrapper's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrapper: Vec<String>,
    /// Nodes written before a definition that belong to it: the definition starts at the first one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decorators: Vec<String>,
    /// Calls that may load a module: see `imports.calls`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub import_call: Vec<String>,
    /// Members of a class declared without a body (abstract methods, overloads): they count as methods.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signatures: Vec<String>,
    #[serde(default)]
    pub comment: Vec<String>,
    /// Statement containers, for the duplication windows.
    #[serde(default)]
    pub block: Vec<String>,
    #[serde(default)]
    pub import: Vec<String>,
    /// A statement that is only a string, first in a body, is documentation and not code.
    #[serde(default)]
    pub docstring_statement: Vec<String>,
    #[serde(default)]
    pub string: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Boolean {
    pub kind: String,
    /// Empty: every node of this kind is a boolean operator.
    #[serde(default)]
    pub operators: Vec<String>,
}

/// How an entity gets its name.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Names {
    /// Fields of the entity node tried in order (`name`, then `type` for a Rust `impl`).
    #[serde(default)]
    pub fields: Vec<String>,
    /// For anonymous functions: `parent kind → field` holding the name (`variable_declarator = "name"`).
    #[serde(default)]
    pub from_parent: BTreeMap<String, String>,
    /// For anonymous functions passed to a call outside any function: `call kind → field` holding the
    /// callee. Route handlers and test bodies registered at module level are entities named after the
    /// call that takes them (`app.get callback`).
    #[serde(default)]
    pub callback_of: BTreeMap<String, String>,
    /// Anonymous functions without a named parent are part of their enclosing function, not entities.
    #[serde(default)]
    pub anonymous_are_entities: bool,
    /// Kinds among `from_parent` that also name a callback anywhere under them, when no function is in
    /// between: `total = computed(() => …)` is `total`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holders: Vec<String>,
    /// Calls whose callback is not an entity and holds none: the blocks of a test framework
    /// (`describe`, `it`), which only group what is inside them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transparent_calls: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub kind: String,
    pub parent: String,
}

/// What a function builds rather than does. See `LanguageDef::built`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Built {
    /// Functions that are members of an object: a node kind directly under a parent kind.
    pub members: Vec<Member>,
    /// The object literal kind: every property of one the function returns is built, not done.
    pub object: String,
    /// The statement that returns a value.
    pub returns: String,
    /// Wrappers to look through when finding the returned object (parentheses, type assertions).
    #[serde(default)]
    pub unwrap: Vec<String>,
    /// Properties of the object that are not built here (a spread).
    #[serde(default)]
    pub except: Vec<String>,
    /// Field of the function node holding its body.
    pub body: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Params {
    /// Field of the function node holding the parameter list.
    #[serde(default)]
    pub field: String,
    /// Field holding a single parameter written without a list (`x => x + 1`).
    #[serde(default)]
    pub single_field: String,
    /// Parameter names that do not count (`self`, `cls`).
    #[serde(default)]
    pub skip: Vec<String>,
    /// The names in `skip` are the receiver of a method: in a function that is not one they count.
    #[serde(default)]
    pub skip_only_in_methods: bool,
    /// Node kinds inside the list that are not parameters (comments, type parameter lists).
    #[serde(default)]
    pub ignore_kinds: Vec<String>,
}

/// Normalization for the duplication check: renamed locals and changed literals still match.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    #[serde(default)]
    pub identifier: Vec<String>,
    #[serde(default)]
    pub literal: Vec<String>,
    /// Identifiers that keep their text: the callee of a call, the name of an attribute.
    #[serde(default)]
    pub keep: Vec<Keep>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Keep {
    pub parent: String,
    pub field: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Suppressions {
    /// Node kinds, besides comments, that may hold a suppression (attributes).
    #[serde(default)]
    pub kinds: Vec<String>,
    /// Expressions that find a suppression inside a comment or one of `kinds`.
    #[serde(default)]
    pub patterns: Vec<String>,
    /// A suppression that matches this is never justified, whatever it says (file-wide switches).
    #[serde(default)]
    pub unjustifiable: String,
    /// A suppression is justified when the comment also matches this (names its codes and gives a reason).
    #[serde(default)]
    pub justified: String,
}

/// `[counts.<rule>]`: how a language says what each counted rule looks for. Each rule is judged per file
/// by the ratchet: the count may not grow.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    /// Functions with a parameter that declares no type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unannotated: Option<Unannotated>,
    #[serde(default, rename = "unused-import", skip_serializing_if = "Option::is_none")]
    pub unused_import: Option<UnusedImport>,
    #[serde(default, rename = "unused-variable", skip_serializing_if = "Option::is_none")]
    pub unused_variable: Option<UnusedVariable>,
    /// A function or class declared again in the same scope: the first one can never run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redefinition: Option<Redefinition>,
}

/// A node kind and, when it matters, the field of the parent the node sits in.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub parent: String,
    /// Empty: any child of `parent`.
    #[serde(default)]
    pub field: String,
}

/// Every parameter of a function declares its type (the return type is not required, the receiver of a
/// method is exempt: `params.skip`). Only functions that are not nested in another are judged.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Unannotated {
    /// Kinds of the functions judged (a lambda is not).
    pub functions: Vec<String>,
    /// Kinds of parameters that declare a type.
    pub typed: Vec<String>,
}

/// A name imported at the top of a file and never mentioned.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UnusedImport {
    /// Statements directly under the root that import names.
    pub statements: Vec<String>,
    /// Nodes inside a statement that group the names (`import_clause`, `named_imports`).
    #[serde(default)]
    pub containers: Vec<String>,
    /// Nodes that bind a name by themselves: the name is their text up to the first dot.
    pub binders: Vec<String>,
    /// Nodes that bind a name and may rename it: `name` and, when renamed, `alias`.
    #[serde(default)]
    pub aliased: Vec<String>,
    #[serde(default = "name_field")]
    pub name_field: String,
    #[serde(default = "alias_field")]
    pub alias_field: String,
    /// Fields of a statement that name where the import comes from, not what it brings.
    #[serde(default)]
    pub skip_fields: Vec<String>,
    /// File names (without directory) never judged: a module that exists to re-export.
    #[serde(default)]
    pub skip_files: Vec<String>,
    /// `import x as x` says it re-exports: it is not judged.
    #[serde(default)]
    pub explicit_reexport: bool,
    /// The finding sits on the line of the name, not of the statement.
    #[serde(default)]
    pub line_of_name: bool,
    /// A parameter named like the import counts as a mention (a test fixture imported to be injected).
    #[serde(default)]
    pub params_count: bool,
    /// Nodes holding the text of a string literal. A word of any string that is the imported name counts
    /// as a mention: string annotations, patched targets, documentation.
    #[serde(default)]
    pub strings: Vec<String>,
    /// The names a module lists as its interface count as mentioned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exports: Option<Exports>,
}

fn name_field() -> String {
    "name".into()
}

fn alias_field() -> String {
    "alias".into()
}

/// A module-level list of names (`__all__ = ["a", "b"]`).
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Exports {
    pub name: String,
    pub statements: Vec<String>,
    pub target: String,
    pub value: String,
    /// Kinds of the list literal that may hold the names.
    pub containers: Vec<String>,
    /// Kinds of the string literals inside it.
    pub items: Vec<String>,
}

/// A name assigned inside a function and never read there (nor in what it contains).
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UnusedVariable {
    /// Kinds of the functions that are scopes.
    pub functions: Vec<String>,
    pub targets: Vec<Target>,
    /// Names that start like this are meant to be unused.
    #[serde(default)]
    pub exempt_prefix: String,
    /// A function holding one of these statements is not judged: it rebinds names it does not own.
    #[serde(default)]
    pub skip_statements: Vec<String>,
    /// A function that calls one of these is not judged: it reads its names by their text.
    #[serde(default)]
    pub skip_calls: Vec<String>,
    /// The call node and the field holding the callee, for `skip_calls`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<Position>,
}

/// A node that binds a name to a value inside a function.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub kind: String,
    /// Field of the node holding the name (an identifier, not a pattern). Empty: its first named child.
    #[serde(default)]
    pub name: String,
    /// Field that must be present: a declaration without a value binds nothing yet.
    #[serde(default)]
    pub requires: String,
    /// Kinds the node must sit in, nearest first (`except … as e` is a target inside a handler).
    #[serde(default)]
    pub inside: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Redefinition {
    /// Nodes whose direct statements are compared, and the field holding them (empty: the node itself).
    pub scopes: Vec<Scope>,
    /// Kinds of the declarations compared.
    pub declarations: Vec<String>,
    /// Field of a decorated definition (`nodes.wrapper`) that holds the declaration.
    #[serde(default)]
    pub wrapped: String,
    /// Kind of a decorator, and how to reach its name: each step follows `field` of a node of that kind
    /// until none applies, the text then is the name (`@a.b(c).register` is `register`).
    #[serde(default)]
    pub decorator: String,
    #[serde(default)]
    pub decorator_name: Vec<Position>,
    /// A declaration with one of these decorators is another version of the same name (an overload, a
    /// property setter), not a redefinition.
    #[serde(default)]
    pub exempt_decorators: Vec<String>,
    #[serde(default)]
    pub exempt_names: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub kind: String,
    #[serde(default)]
    pub body: String,
}

/// What an identifier is where it stands. Anything not listed is a read.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct References {
    /// Leaf kinds that are an identifier.
    #[serde(default)]
    pub identifiers: Vec<String>,
    /// Places that are not a reference to a variable: member names, keywords, what a definition names,
    /// the names an import brings.
    #[serde(default)]
    pub other: Vec<Position>,
    /// Places that assign: a write, not a read.
    #[serde(default)]
    pub stores: Vec<Position>,
    /// Places that declare a parameter.
    #[serde(default)]
    pub params: Vec<Position>,
    /// Nodes that unpack: an identifier inside one stands where the node stands (`a, *b = …`).
    #[serde(default)]
    pub unpack: Vec<String>,
}

/// How import text maps to files, for cycles and boundaries.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ImportRules {
    /// Expressions with a `module` capture (and optionally `names`) applied to the text of each import
    /// node. The first that matches is used, for every match it has in the node.
    #[serde(default)]
    pub patterns: Vec<String>,
    /// `dotted` (`a.b.c` → `a/b/c`), `path` (`./a/b`) or `rust` (`crate::a::b`).
    #[serde(default)]
    pub style: String,
    /// Suffixes tried to turn a module path into a file (`.py`, `/__init__.py`, `.ts`, `/index.ts`).
    #[serde(default)]
    pub suffixes: Vec<String>,
    /// Directories where absolute module paths start, when the project declares none.
    #[serde(default)]
    pub roots: Vec<String>,
    /// An import under a statement whose first line matches this only exists for the type checker
    /// (`if TYPE_CHECKING:`).
    #[serde(default)]
    pub type_only_under: String,
    /// An import whose own text matches this only exists for the type checker (`import type`).
    #[serde(default)]
    pub type_only: String,
    /// Calls that load a module (`import("x")`, `require("x")`), tried at the start of the text of the
    /// nodes listed in `nodes.import_call`. The group `module` is what they load.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<String>,
    /// New import cycles between files of this language are findings. Off where cycles inside a
    /// compilation unit are ordinary.
    #[serde(default = "yes")]
    pub cycles: bool,
}

fn yes() -> bool {
    true
}

/// `stacks/<name>.toml`: how to recognize a stack, which commands it usually verifies itself with and how
/// to tell that those commands did their work.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StackDef {
    pub name: String,
    /// Language definitions this stack is analyzed with. Empty: findings only.
    #[serde(default)]
    pub languages: Vec<String>,
    /// Files whose presence means the stack is there.
    pub markers: Vec<String>,
    /// Files that pin the dependencies: when they change, what was proven about a command is stale.
    #[serde(default)]
    pub lockfiles: Vec<String>,
    #[serde(default, rename = "runner")]
    pub runners: Vec<Runner>,
    #[serde(default, rename = "command")]
    pub commands: Vec<CommandTemplate>,
    #[serde(default, rename = "tool")]
    pub tools: Vec<ToolDef>,
    /// Kinds of verification the stack's other commands already give (a compiled language's build
    /// checks its types): their absence is not a gap.
    #[serde(default)]
    pub implied: Vec<crate::profile::CheckKind>,
}

/// How commands are launched in a project that uses a given package manager.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Runner {
    /// File that reveals the package manager (`pnpm-lock.yaml`). Empty: the fallback.
    #[serde(default)]
    pub when: String,
    /// Prefix that runs a tool of the project (`pnpm exec `, `uv run `). Replaces `{exec}` in templates.
    #[serde(default)]
    pub exec: String,
    /// Prefix that runs a declared script (`pnpm run `).
    #[serde(default)]
    pub scripts: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CommandTemplate {
    pub id: String,
    pub kind: CheckKind,
    pub run: String,
    /// The command applies when any of these holds: a file exists (`pytest.ini`) or contains a text
    /// (`pyproject.toml~pytest`). Empty: whenever the stack is detected.
    #[serde(default)]
    pub when_any: Vec<String>,
    #[serde(default)]
    pub class: ExecClass,
}

/// What is known about a tool: how to recognize it in a command and how to tell it worked.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ToolDef {
    pub name: String,
    /// Expression that recognizes the tool in a command line or a script body.
    #[serde(rename = "match")]
    pub pattern: String,
    /// Expression whose capture is a count of work done (tests run, files checked).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature: String,
    /// Command that prints the tool's version, part of the evidence key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canary: Option<CanaryTemplate>,
    /// The kind of command it runs when no `[[command]]` of a stack says so: a test runner a stack does
    /// not propose as a check (an end-to-end runner that needs services) is still what makes a task a
    /// suite in `harness inventory`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::profile::CheckKind>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CanaryTemplate {
    /// File name of the sentinel.
    pub file: String,
    /// Directories tried in order; the first that exists holds the sentinel. `.` is the project root.
    pub dirs: Vec<String>,
    pub content: String,
    pub expect: String,
}

/// How much a finding of `forjen pack lint` weighs.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// Something a reader should know: nothing to fix.
    Info,
    /// Worth fixing; fails the lint with `--strict`.
    Warning,
    /// The pack cannot be distributed as it is.
    Error,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LintFinding {
    pub level: Level,
    /// The file of the pack, or `pack.toml`.
    pub path: String,
    pub message: String,
}

/// `forjen pack lint --json`.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LintReport {
    pub schema: u32,
    pub pack: String,
    pub version: String,
    /// The repository the selection and the budgets were judged for: its name and tags.
    pub repo: String,
    pub tags: Vec<String>,
    /// What that repository would carry in every session: bytes of rules, characters of descriptions.
    pub rules_bytes: u64,
    pub description_chars: u64,
    /// The files of the pack that repository would receive (for Claude Code, which reads every kind),
    /// by their path in the pack.
    #[serde(default)]
    pub selected: Vec<String>,
    pub findings: Vec<LintFinding>,
}

/// `remediation.toml`: `rule → what to do about it`, shown with each finding.
pub type Remediation = BTreeMap<String, String>;

#[cfg(test)]
mod tests {
    use super::*;

    fn receiver<'a>(repo: &'a str, tags: &'a [String], agent: &'a str) -> Receiver<'a> {
        Receiver { repo, id: "", tags, agent }
    }

    #[test]
    fn an_item_without_an_entry_goes_everywhere() {
        let tags = vec![];
        assert_eq!(Distribution::default().selects("x", &receiver("app", &tags, "codex")), Ok(true));
    }

    #[test]
    fn consumers_choose_by_name_or_tag_and_constraints_are_errors() {
        let entry = Distribution { consumers: vec!["angular".into(), "admin".into()], requires: vec!["frontend".into()], ..Distribution::default() };
        let angular_front = vec!["angular".to_string(), "frontend".to_string()];
        let backend = vec!["python".to_string()];
        let angular_only = vec!["angular".to_string()];
        assert_eq!(entry.selects("x", &receiver("web", &angular_front, "claude")), Ok(true));
        assert_eq!(entry.selects("x", &receiver("api", &backend, "claude")), Ok(false));
        assert!(entry.selects("x", &receiver("admin", &[], "claude")).unwrap_err().contains("requires"));
        assert!(entry.selects("x", &receiver("web", &angular_only, "claude")).is_err());
        let excluded = Distribution { excludes: vec!["qa".into()], ..Distribution::default() };
        assert!(excluded.selects("x", &receiver("qa-repo", &["qa".to_string()], "claude")).is_err());
    }

    #[test]
    fn a_consumer_can_be_the_identity_which_survives_a_rename() {
        let entry = Distribution { consumers: vec!["git:abc".into()], ..Distribution::default() };
        let known = Receiver { repo: "svc-renamed", id: "git:abc", tags: &[], agent: "claude" };
        assert_eq!(entry.selects("x", &known), Ok(true));
        assert_eq!(entry.selects("x", &receiver("svc", &[], "claude")), Ok(false), "no identity, no match");
        let other = Receiver { repo: "svc", id: "git:def", tags: &[], agent: "claude" };
        assert_eq!(entry.selects("x", &other), Ok(false));
    }

    #[test]
    fn retired_items_and_other_agents_get_nothing() {
        let tags = vec![];
        let retired = Distribution { status: Status::Retired, ..Distribution::default() };
        assert_eq!(retired.selects("x", &receiver("app", &tags, "claude")), Ok(false));
        let claude_only = Distribution { agents: vec!["claude".into()], ..Distribution::default() };
        assert_eq!(claude_only.selects("x", &receiver("app", &tags, "codex")), Ok(false));
    }

    #[test]
    fn a_manifest_of_before_still_parses() {
        let old = "name = \"house\"\nversion = \"1.0.0\"\nlicense = \"private\"\n";
        let manifest: PackManifest = toml::from_str(old).unwrap();
        assert!(manifest.skills.is_empty() && manifest.budgets.is_empty() && manifest.owner.is_empty());
        let new = format!(
            "{old}owner = \"platform\"\n[budgets]\nrules_bytes = 20000\n[skills.release]\nconsumers = [\"backend\"]\nstatus = \"under-review\"\n"
        );
        let manifest: PackManifest = toml::from_str(&new).unwrap();
        assert_eq!(manifest.skills["release"].status, Status::UnderReview);
        assert_eq!(manifest.budgets.rules_bytes, Some(20000));
    }
}

/// `forjen pack list --json`: the packs this machine holds.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct PackCatalog {
    pub schema: u32,
    pub packs: Vec<PackEntry>,
}

/// One pack of the catalogue.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PackEntry {
    pub name: String,
    /// Empty when its `pack.toml` cannot be read (`valid` is false then).
    pub version: String,
    /// `embedded` (in this binary) or `local` (added or saved on this machine).
    pub origin: String,
    pub description: String,
    pub owner: String,
    /// The identity of its files, as a lock records it.
    pub sha256: String,
    pub valid: bool,
    /// Its skills, rules and commands, by name.
    pub skills: Vec<String>,
    pub rules: Vec<String>,
    pub commands: Vec<String>,
}

/// `forjen pack history NAME --json`: the versions of a pack this machine has held.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct PackHistory {
    pub schema: u32,
    pub name: String,
    pub installed: PackVersion,
    /// Newest first.
    pub entries: Vec<PackHistoryEntry>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PackVersion {
    pub version: String,
    pub sha256: String,
}

/// A version put aside or brought back.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PackHistoryEntry {
    pub at: String,
    pub version: String,
    pub sha256: String,
    /// `replaced`, `rolled back from` or `restored`.
    pub event: String,
    /// Whether its kept copy is whole: only then can `pack rollback --to` bring it back.
    pub restorable: bool,
}
