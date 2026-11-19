//! The state of a tag's name, apart from its data: readings are kept and sealed whatever the
//! name state. A confirmation carries its evidence kind; kinds and their order are pack data.
use super::{Observed, pattern_pack::Patterns};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Where a tag's name stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NameState {
    /// Nothing is proposed.
    #[default]
    Unknown,
    /// A proposal waits for a person.
    Proposed,
    /// A person confirmed it, with an evidence kind.
    Confirmed,
    /// Confirmed before, and something since asks for a new look.
    ToReconfirm,
    /// A person rejected the proposal, with a reason.
    Rejected,
}

impl NameState {
    /// Stable code for stored cells and interfaces.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Proposed => "proposed",
            Self::Confirmed => "confirmed",
            Self::ToReconfirm => "to_reconfirm",
            Self::Rejected => "rejected",
        }
    }

    /// The state a stored cell holds; an empty or foreign cell is unknown.
    pub fn parse(cell: &str) -> Self {
        [
            Self::Proposed,
            Self::Confirmed,
            Self::ToReconfirm,
            Self::Rejected,
        ]
        .into_iter()
        .find(|s| s.code() == cell.trim())
        .unwrap_or_default()
    }
}

/// A tag's name state with what explains it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Name {
    /// The state.
    pub state: NameState,
    /// Evidence kind of the confirmation; a pack identifier.
    pub evidence: String,
    /// Why it was rejected or needs a new look.
    pub reason: String,
    /// The compared numbers as they were at confirmation, for drift.
    pub baseline: BTreeMap<String, f64>,
}

/// The weakest evidence a confirmation may carry; a setting, by machine type.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Minimum {
    /// For a machine type not listed; empty accepts any kind.
    pub any: String,
    /// By machine type.
    pub by_type: BTreeMap<String, String>,
}

/// What happened to a name.
#[derive(Debug, Clone, PartialEq)]
pub enum Change<'a> {
    /// Behaviour proposes a name.
    Propose,
    /// Behaviour no longer supports its proposal.
    Withdraw,
    /// A person confirms.
    Confirm {
        /// Evidence kind, a pack identifier; empty only when the pack lists none.
        evidence: &'a str,
        /// The tag's machine type, for the minimum.
        machine_type: &'a str,
        /// The compared numbers now, kept for drift.
        baseline: BTreeMap<String, f64>,
    },
    /// A person rejects the proposal.
    Reject {
        /// Why; required.
        reason: &'a str,
    },
    /// Work on the machine, drift, or a unit question: a confirmed name needs a new look.
    Doubt {
        /// Why, in the pack's words.
        reason: &'a str,
    },
}

/// Why a change was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// The state does not allow the change.
    #[error("the name's state does not allow this change")]
    State,
    /// The evidence kind is not in the pack.
    #[error("the evidence kind is not known")]
    Evidence,
    /// The evidence is weaker than the machine type's minimum.
    #[error("this machine type needs stronger evidence: {needed}")]
    TooWeak {
        /// The weakest kind accepted.
        needed: String,
    },
    /// A rejection needs its reason.
    #[error("a rejection needs a reason")]
    Reason,
}

/// Apply one change. Doubt on a name that is not confirmed changes nothing.
///
/// # Errors
/// The change is not allowed from this state, or the evidence does not meet the minimum.
pub fn step(
    name: &Name,
    change: Change<'_>,
    patterns: &Patterns,
    minimum: &Minimum,
) -> Result<Name, Refused> {
    use NameState::{Confirmed, Proposed, Rejected, ToReconfirm, Unknown};
    let mut next = name.clone();
    match change {
        Change::Propose => match name.state {
            Unknown | Proposed => next.state = Proposed,
            Confirmed | ToReconfirm => {}
            Rejected => return Err(Refused::State),
        },
        Change::Withdraw => {
            if name.state == Proposed {
                next.state = Unknown;
            }
        }
        Change::Confirm {
            evidence,
            machine_type,
            baseline,
        } => {
            let needed = minimum
                .by_type
                .get(machine_type)
                .unwrap_or(&minimum.any)
                .as_str();
            if !(evidence.is_empty() && patterns.data().evidence.is_empty()) {
                let have = patterns.strength(evidence).ok_or(Refused::Evidence)?;
                if !needed.is_empty() {
                    let need = patterns.strength(needed).ok_or(Refused::Evidence)?;
                    if have > need {
                        return Err(Refused::TooWeak {
                            needed: needed.to_owned(),
                        });
                    }
                }
            }
            next = Name {
                state: Confirmed,
                evidence: evidence.to_owned(),
                reason: String::new(),
                baseline,
            };
        }
        Change::Reject { reason } => {
            if reason.trim().is_empty() {
                return Err(Refused::Reason);
            }
            if name.state == Confirmed {
                return Err(Refused::State);
            }
            next.state = Rejected;
            next.reason = reason.trim().to_owned();
        }
        Change::Doubt { reason } => {
            if name.state == Confirmed {
                next.state = ToReconfirm;
                next.reason = reason.to_owned();
            }
        }
    }
    Ok(next)
}

/// The compared numbers of a tag, kept at confirmation.
pub fn baseline(patterns: &Patterns, observed: &Observed) -> BTreeMap<String, f64> {
    patterns
        .data()
        .compare
        .iter()
        .filter_map(|n| Some((n.clone(), observed.number(n)?)))
        .collect()
}

/// The pack's words when a confirmed tag no longer behaves as it did at confirmation.
pub fn drifted(patterns: &Patterns, name: &Name, observed: &Observed) -> Option<String> {
    let pack = patterns.data();
    if name.state != NameState::Confirmed || pack.thresholds.drift <= 0.0 {
        return None;
    }
    name.baseline.iter().find_map(|(number, then)| {
        let now = observed.number(number)?;
        let scale = then.abs().max(now.abs());
        (scale > 0.0 && (now - then).abs() > pack.thresholds.drift * scale)
            .then(|| pack.wording.drift.replace("{number}", number))
    })
}
