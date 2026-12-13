//! The continuous improvement lab: what agents did, read from the records they keep, and what can be
//! learned from it, without a model, a network or a token spent.
//!
//! - [`collect`] normalizes the sessions of each agent into one contract ([`forjen_contract::lab`]).
//! - [`analyze`] reads them, with the runs of the engine, into measured facts and associations.
//! - [`opportunity`] finds skills to create, change, merge or retire, and [`evaluate`] judges a candidate.
//!
//! Everything here is a pure function of its input: the same records give the same report.

pub mod analyze;
pub mod collect;
pub mod evaluate;
pub mod extension;
pub mod flow;
pub mod governance;
pub mod live;
pub mod opportunity;
pub mod perf;
pub mod proposal;
pub mod shape;
pub mod similarity;
pub mod stats;
pub mod time;
pub mod velocity;
