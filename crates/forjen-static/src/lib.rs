//! Static side of FORJEN: reads a repository and judges it without running its code, using the network
//! or writing to it.

pub mod analyze;
pub mod change;
pub mod clones;
mod counts;
pub mod diagnose;
pub mod diff;
pub mod discover;
pub mod graph;
pub mod instructions;
pub mod lang;
pub mod mutate;
mod names;
pub mod packs;
pub mod policy;
pub mod policy_delta;
pub mod quality;
pub mod ratchet;
mod read;
pub mod safe;
pub mod settings;
pub mod toolfindings;
pub mod vcs;
