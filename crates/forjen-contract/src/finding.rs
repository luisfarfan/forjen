//! A finding: one identified thing a change made worse.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// New code over the limit (or a new instance of a problem).
    New,
    /// Code that met the limit and no longer does.
    NowExceeds,
    /// Code that was already over the limit and grew.
    Grew,
}

/// Why a finding does not block.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Allowed {
    /// The rule reports without blocking (`blocking = false`).
    Advisory { reason: String },
    /// A declared exception with an owner and an end covers it.
    Exception { reason: String, owner: String, expires: String },
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
pub struct Finding {
    pub rule: String,
    pub path: String,
    pub line: u32,
    /// The entity, or for relations the other end (the imported file, the cloned file).
    #[serde(default)]
    pub entity: String,
    pub state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<f64>,
    /// Where the code came from when it moved: `path` or `path:entity`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// For a split: the sum of the parts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_total: Option<f64>,
    /// Coverage rules: the share of the function's executable lines the report says ran, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<f64>,
    /// Coverage rules: the same share in the base's own report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_before: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed: Option<Allowed>,
}

impl Finding {
    pub fn new(rule: &str, path: &str, line: u32, entity: &str, state: State) -> Self {
        Finding {
            rule: rule.into(),
            path: path.into(),
            line,
            entity: entity.into(),
            state,
            value: None,
            limit: None,
            before: None,
            origin: None,
            group_total: None,
            coverage: None,
            coverage_before: None,
            detail: String::new(),
            allowed: None,
        }
    }

    pub fn blocks(&self) -> bool {
        self.allowed.is_none()
    }
}

/// A finding reported by an external tool (a linter), normalized. Its identity never includes the line
/// number, so code that moves or shifts keeps its findings.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ToolFinding {
    pub tool: String,
    pub rule: String,
    pub path: String,
    pub line: u32,
    #[serde(default)]
    pub message: String,
    /// `error`, `warning` or `note`, as the tool said.
    #[serde(default)]
    pub level: String,
}
