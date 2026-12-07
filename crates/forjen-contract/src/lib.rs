//! Data contracts of FORJEN: what a project declares (`forjen.toml`), what FORJEN owns in a repository
//! (`forjen.lock`), what an analysis measures and what a verification reports.
//!
//! This crate has no side effects: no filesystem, no processes, no network. Everything else reads these
//! types, and external consumers read the JSON they serialize to.

pub mod analysis;
pub mod evidence;
pub mod exec;
pub mod finding;
pub mod lock;
pub mod pack;
pub mod profile;
pub mod report;

/// Version of the on-disk and JSON contracts. A reader refuses a newer schema instead of guessing.
pub const SCHEMA: u32 = 1;

/// Process exit codes shared by every command that judges something.
pub mod exit {
    /// Everything that was required ran and passed.
    pub const PASS: i32 = 0;
    /// The code or a required check failed.
    pub const FAIL: i32 = 1;
    /// FORJEN could not judge: missing tool, missing base, insufficient evidence, incompatible schema.
    pub const UNABLE: i32 = 126;
}
