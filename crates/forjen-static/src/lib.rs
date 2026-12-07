//! Static side of FORJEN: reads a repository and judges it without running its code, using the network
//! or writing to it.

pub mod analyze;
pub mod lang;
pub mod packs;
pub mod change;
pub mod clones;
pub mod policy;
pub mod graph;
pub mod ratchet;
pub mod diff;
pub mod quality;
