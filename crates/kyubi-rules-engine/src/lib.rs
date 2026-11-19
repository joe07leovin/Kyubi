//! Bounded, deterministic evaluation of sealed rules evidence.
//! The evaluator has no network, filesystem or wall-clock access. Live hosts supply
//! sealed positions and time; replay uses those same positions and time.
pub mod logic;

pub mod evaluate;

pub mod history;

pub mod plan;

pub mod model;

mod world;

pub mod runtime;

pub mod host;
