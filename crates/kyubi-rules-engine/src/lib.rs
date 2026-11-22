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

/// The rules runtime as an engine on the engine core's bus.
pub mod engine;
pub mod host;

/// The rules record a sealed record holds, opened by the crate that owns it; `None` for any
/// other kind. A rules record that does not open is a format fault, and the engine refuses its
/// log where it reads it ([`readable`]), so here it can only be `None` for another kind.
pub(crate) fn rules_of(
    record: &kyubi_core::Record,
) -> Option<kyubi_rules_contract::rules::RulesRecord> {
    record.open().and_then(Result::ok)
}

/// Refuses a log holding a rules or context record that does not open, naming the record.
///
/// # Errors
/// The first such record, with the owner's reason.
pub(crate) fn readable<'a>(
    envelopes: impl IntoIterator<Item = &'a kyubi_core::Envelope>,
) -> Result<(), kyubi_core::DecodeError> {
    for envelope in envelopes {
        if let Some(Err(error)) = envelope.open::<kyubi_rules_contract::rules::RulesRecord>() {
            return Err(error);
        }
        if let Some(Err(error)) = envelope.open::<kyubi_context_contract::context_rows::Snapshot>()
        {
            return Err(error);
        }
    }
    Ok(())
}
