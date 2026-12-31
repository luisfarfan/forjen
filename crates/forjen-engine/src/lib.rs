//! The execution engine: every command FORJEN runs is admitted against what the machine really has,
//! supervised with its whole process tree, recorded in a ledger that outlives the session and the
//! worktree, and cleaned up after.
//!
//! There is no daemon. Each run has a supervisor process of its own; the state they share is one SQLite
//! file per machine and a directory of logs beside it. Where that file is, and why a process cannot
//! choose another one by accident, is in [`authority`].

// The standard macros abort when the reader leaves: `say` has the ones to print with.
#![warn(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro)]

// First, and with its macros: what the other modules print goes through it.
#[macro_use]
pub mod say;

pub mod admit;
pub mod authority;
pub mod classify;
pub mod client;
pub mod config;
pub mod control;
pub mod host;
pub mod ledger;
pub mod logs;
pub mod maintain;
pub mod payload;
pub mod procs;
pub mod queue;
pub mod reconcile;
pub mod redact;
pub mod request;
pub mod resources;
pub mod retention;
pub mod store;
pub mod supervise;
pub mod sys;
