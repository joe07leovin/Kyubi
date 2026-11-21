//! The learning engine (docs/designs/learning.md, steps 1-4 of the known hole): normal ranges per
//! operating state, relation curves, small trained models with their training runs, and
//! approval before a rule may use a model. Packs (config/learning/*.toml) say what to learn, in
//! ontology words; the caller binds words to signals. Fed reading by reading through the shared
//! follower (`kyubi_profiler::read::Feed`); each item holds a fixed amount of state; results are
//! named record kinds owned here, sealed by whoever runs the engine (the engine bus).
pub mod curve;
pub mod engine;
pub mod model;
pub mod pack;
pub mod range;
pub mod records;

pub use engine::{Budget, Learning, PackLook, Refused};
pub use pack::{Kind, Pack};
pub use records::{LearningRecord, ModelDecision, owners};
