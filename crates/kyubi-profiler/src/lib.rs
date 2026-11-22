//! The profiler: a read side over the sealed log. Per tag it keeps a fixed amount of state and
//! turns readings into numbers; it knows no measure, unit, shape, vendor or protocol. Which tags
//! get the costlier rungs is the pattern pack's choice.
pub mod maths;
pub mod profile;
pub mod propose;
pub mod read;
pub mod spectrum;

pub use profile::{Checks, Findings, Health, Outcome, Profiler, Settings, Swept};
