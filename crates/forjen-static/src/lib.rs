//! Static side of FORJEN: reads a repository and judges it without running its code, using the network
//! or writing to it.

pub mod analyze;
pub mod cache;
pub mod change;
mod change_coverage;
pub mod clones;
mod counts;
pub mod coverage;
pub mod diagnose;
pub mod diff;
pub mod discover;
mod embedded;
pub mod graph;
pub mod instructions;
pub mod lang;
pub mod mutate;
mod names;
pub mod packs;
pub mod pipeline;
pub mod policy;
pub mod policy_delta;
pub mod quality;
pub mod ratchet;
pub mod reach;
mod read;
pub mod safe;
pub mod settings;
pub mod toolfindings;
pub mod vcs;
pub mod yaml;
