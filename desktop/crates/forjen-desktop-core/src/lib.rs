//! FORJEN Desktop's core: everything except the window.
//!
//! - [`exec`] runs the `forjen` binary (argument list, process group, limits, cancellation).
//! - [`path`] says where the programs of a person are, for an app that macOS opens without their shell.
//! - [`request`] is the closed set of questions; [`gateway`] asks them and reads the versioned documents.
//! - [`model`] holds what the screens show; [`source`] how old it is and why it may be missing.
//! - [`ops`] plans operations for confirmation; [`audit`] records what a person confirmed.
//! - [`failure`] finds in a log where a run broke, by what its tools print.
//! - [`history`], [`projects`] and [`overview`] derive views from what was read, never from FORJEN's files.
//! - [`delivery`] orders and words the flow, velocity and pipeline documents (FORJEN 0.6.0).
//! - [`discovery`] writes the brief a person hands to an agent to create or improve a skill.
//! - [`live`] lays out what is being developed now as a graph (FORJEN 0.13.0).
//! - [`org`] keeps one organization's harness, bottlenecks and experiments apart from every other's.
//! - [`certify`] and [`brief`] say what is proven and what needs a person, for the Overview; [`repositories`] lists them with what each needs.
//! - [`time`] says which checks take the most time, what is wrong with each and where its fix stands.
//! - [`workspace`] counts a workspace's checkouts and groups what each repository is made of.

pub mod audit;
pub mod brief;
pub mod cadence;
pub mod certify;
pub mod delivery;
pub mod discovery;
pub mod doc;
pub mod exec;
pub mod failure;
pub mod fmt;
pub mod gateway;
pub mod governance;
pub mod history;
pub mod i18n;
pub mod live;
pub mod model;
pub mod onboarding;
pub mod ops;
pub mod org;
pub mod overview;
pub mod path;
pub mod perf;
pub mod projects;
pub mod repositories;
pub mod request;
pub mod settings;
pub mod skills;
pub mod source;
pub mod time;
pub mod workspace;
