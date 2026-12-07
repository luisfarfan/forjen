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
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub what: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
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
    #[serde(default)]
    pub shape: Shape,
    #[serde(default)]
    pub suppressions: Suppressions,
    #[serde(default)]
    pub imports: ImportRules,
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

/// `remediation.toml`: `rule → what to do about it`, shown with each finding.
pub type Remediation = BTreeMap<String, String>;
