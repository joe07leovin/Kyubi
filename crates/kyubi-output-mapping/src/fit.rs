use crate::{Central, Contract, EdgeSchema, Target};
use std::collections::BTreeSet;

/// Whether an output takes what the model holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fit {
    /// Every group the model holds is accepted and mapped.
    TakesEverything {
        /// Mapped lines.
        mapped: usize,
    },
    /// Some groups the model holds don't reach the output. Sign may go ahead; the loss is
    /// recorded in the signed contract.
    Loses(BTreeSet<String>),
    /// The output can't take the model at all: a required field is unmapped.
    CantTake(String),
    /// The output's card says nothing about what it carries: never "takes everything".
    Unknown,
}

/// The fit check: at Check and sign, on every mapping apply, on every model change. `held` is
/// the set of central groups the model holds now (a site with relations holds `relationship`).
#[must_use]
pub fn fit(
    held: &BTreeSet<String>,
    target: Option<&Target>,
    schema: &EdgeSchema,
    contract: &Contract,
    central: &Central,
) -> Fit {
    let Some(target) = target else {
        return Fit::Unknown;
    };
    let mapped: BTreeSet<&str> = contract.line.iter().map(|l| l.field.as_str()).collect();
    if let Some(missing) = schema
        .field
        .iter()
        .find(|f| f.required && !mapped.contains(f.name.as_str()))
    {
        return Fit::CantTake(format!("needs {}; none mapped", missing.name));
    }
    let in_template = schema
        .template
        .as_deref()
        .and_then(|t| crate::edge::placeholders(t).ok())
        .unwrap_or_default();
    let carried: BTreeSet<&str> = in_template
        .into_iter()
        .filter_map(|p| central.part(p))
        .map(|p| p.group.as_str())
        .chain(
            contract
                .line
                .iter()
                .filter_map(|l| central.part(l.part.trim_start_matches('@')))
                .map(|p| p.group.as_str()),
        )
        .collect();
    let lost: BTreeSet<String> = held
        .iter()
        .filter(|g| !target.accepts.contains(*g) || !carried.contains(g.as_str()))
        .filter(|g| !contract.losses.contains(*g))
        .cloned()
        .collect();
    if lost.is_empty() {
        Fit::TakesEverything {
            mapped: contract.line.len(),
        }
    } else {
        Fit::Loses(lost)
    }
}
