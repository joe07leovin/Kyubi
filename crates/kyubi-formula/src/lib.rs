//! The formula engine (known hole 15): any KPI as a data formula. Packs
//! (`config/formulas/*.toml`) name the inputs, units, windows and expressions; no KPI is named
//! in code (an architecture test holds it). Expressions are the rules' bounded expression
//! language (no loops, no I/O, a work budget, units checked when a pack loads), evaluated per
//! instance (a machine, a line, a site: the engine knows no levels) and per window over the
//! sealed log: readings, their sealed gaps and business records. A figure that cannot be
//! computed is a gap with its reason, never a made-up number. Results are a named record kind
//! owned here, sealed by whoever runs the engine (the engine bus).
pub mod bus;
pub mod engine;
pub mod pack;
pub mod records;
pub mod settings;

pub use bus::{BusSettings, FormulaEngine};
pub use engine::{Budget, Formulas, Health, Instance, Look, Source, Unbound};
pub use pack::{Catalogue, Counter, Formula, Input, InputKind, Refused};
pub use records::{FormulaRecord, FormulaResult, Outcome, owners};
pub use settings::Settings;

#[cfg(test)]
mod tests;
