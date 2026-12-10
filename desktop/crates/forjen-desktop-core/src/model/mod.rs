//! What the desktop reads from FORJEN, in the shapes the screens use. The repository and quality reports,
//! the flow, velocity and pipeline documents are the contract's own types (closed: a new field comes in
//! a new document, docs/contracts.md); runs and machines are read through a
//! tolerant projection so that a newer state never stops the history from showing.

pub mod lab;
pub mod org;
pub mod run;
pub mod snapshot;

pub use forjen_contract::flow::{FlowReport, VelocityReport};
pub use forjen_contract::harness::{CheckoutReport, HarnessDiscovery, HarnessReport};
pub use forjen_contract::inventory::{InventoryReport, InventoryTasks};
pub use forjen_contract::pipeline::PipelineMap;
pub use forjen_contract::report::{CheckReport, VerifyReport};

/// `forjen trust --json`: whether the repository's commands are approved. Approves nothing.
#[derive(serde::Deserialize, Clone, Debug, PartialEq)]
pub struct ApprovalState {
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub approved: bool,
    #[serde(default)]
    pub how: String,
    #[serde(default)]
    pub approved_at: String,
    #[serde(default)]
    pub commands: Vec<String>,
}
