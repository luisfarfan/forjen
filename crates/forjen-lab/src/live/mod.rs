//! What is being developed now: the records agents, git, the engine and a planner keep anyway, read into
//! the graph `forjen lab live` prints (`live-flow`).
//!
//! - [`agents`] reads what Claude Code and Codex write about a session while it runs, and [`orca`] what
//!   Orca answers about its working trees;
//! - [`reflog`] tells the commits made in a working tree from the one it started at;
//! - [`graph`] joins them by the identifiers they share.
//!
//! Where the records are, and when to read them again, is the caller's business. Every reader takes only
//! the fields it names: a prompt, a reply or the title of a conversation is never read into a value.

pub mod agents;
pub mod graph;
pub mod orca;
pub mod reflog;

#[cfg(test)]
mod tests;
