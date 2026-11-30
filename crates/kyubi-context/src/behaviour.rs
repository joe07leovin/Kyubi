//! Naming from behaviour: pack rules turn a read side's numbers into clues, the evidence engine
//! weighs them, and the answer is a proposal with its reason or an honest "unknown".
//!
//! Nothing here knows a measure, a machine type, a unit, a shape or an event order: those are
//! pack data ([`pattern_pack`], [`unit_pack`]). With no pack every answer is unknown.
pub mod clues;
pub mod name_state;
pub mod pattern_pack;
pub mod unit_pack;
pub mod weigh;

use std::collections::BTreeMap;

/// One moment a tag's level shifted, as a read side saw it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Onset {
    /// When, in milliseconds.
    pub at_ms: i64,
    pub rise: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Observed {
    /// Finite numbers by name; a rule naming a number that is absent does not match.
    pub numbers: BTreeMap<String, f64>,
    /// Recent shifts, oldest first; bounded by the read side.
    pub onsets: Vec<Onset>,
}

impl Observed {
    pub fn number(&self, name: &str) -> Option<f64> {
        self.numbers.get(name).copied()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Subject {
    /// Stable identity, shown in reasons that name another tag.
    pub id: String,
    /// Candidate-group key from [`pattern_pack::Patterns::group_key`]; empty stands alone.
    pub group: String,
    /// Cells a person has confirmed for this tag, by column.
    pub known: BTreeMap<String, String>,
    /// Measurements; `None` when the read side holds nothing for the tag.
    pub observed: Option<Observed>,
}
