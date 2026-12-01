//! What identifies a sealed record to an output that keeps rows (the SQL tables): read from the
//! record here, once, so the output never opens the model itself. The values of a reading are not
//! here: they are the typed rows the writer builds ([`crate::writer::Writer::rows`]).
use kyubi_core::{Envelope, LogId};

/// Why a record cannot be given an identity: its site is unknown, or its context does not open.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    /// The record's site is unknown to this reader.
    #[error(transparent)]
    Site(#[from] kyubi_core::SiteUnknown),
    /// The record's context snapshot does not open.
    #[error("context snapshot does not open: {0}")]
    Context(#[from] kyubi_core::DecodeError),
}

/// A sealed record's identity: where it sits in its log and what it must be stored with.
#[derive(Debug)]
pub struct Identity {
    /// The record accounts input (a fold receipt) and must not become a history sample.
    pub folded: bool,
    /// Immutable site identity, sealed or the original box for older evidence.
    pub site: String,
    /// Complete log name from the host header.
    pub log_name: String,
    /// Full log identity, independent of the destination session.
    pub log: String,
    /// The record's position in its log.
    pub position: String,
    /// Lossless hexadecimal sealed-envelope bytes.
    pub evidence: String,
    /// The sealed context set, when the record changes confirmed meaning.
    pub context: Option<kyubi_context_contract::context_rows::Snapshot>,
}

impl Identity {
    /// The identity of `envelope` in `log`.
    ///
    /// # Errors
    /// The record's site is unknown to this reader, or its context does not open; the record is
    /// refused, never guessed.
    pub fn of(log: &LogId, envelope: &Envelope) -> Result<Self, Refused> {
        kyubi_observation_contract::validate(envelope.record())?;
        Ok(Self {
            folded: envelope
                .open::<kyubi_observation_contract::FoldedReadings>()
                .is_some(),
            site: envelope.site(log)?.to_string(),
            log_name: log.to_string(),
            log: log.genesis().to_string(),
            position: envelope.id().get().to_string(),
            evidence: kyubi_fs::hex::encode(&envelope.to_bytes()),
            context: envelope
                .open::<kyubi_context_contract::context_rows::Snapshot>()
                .transpose()?,
        })
    }
}
