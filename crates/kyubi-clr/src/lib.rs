//! Immutable translation tables over existing context and sealed-log ports.
#![deny(missing_debug_implementations)]
/// Device status flags to quality as profile data.
pub mod flags;
/// The line-protocol wire language, one decoder module.
pub mod influx_line;
/// Device status text to quality as profile data.
pub mod labels;
/// Fixed-layout binary values as profile data.
pub mod layout;
/// What delivered records were written without, counted the same way by every output.
pub mod lost;
/// The measure each channel measures, as an output writes it (number, label, labels table).
pub mod measures;
/// The outbound half: output records, write profiles and the three sealed output forms.
pub mod output;
/// Language profiles and codec port.
pub mod profile;
/// The write profile an output writes under, sealed (record kind 42).
pub mod profile_record;
/// Shared adapter conformance and performance proof.
pub mod proof;
/// What identifies a sealed record to an output that keeps rows.
pub mod record;
/// Ordered sealed publication boundary.
pub mod runtime;
/// Exact device sample values shared by every binary language.
pub mod sample;
/// The one place a typed wire value becomes the sealed payload.
pub mod seal;
/// Compiled routing and company path packs.
pub mod table;
mod time;
mod validation;
/// One output's writer: the only place a transport gets what it sends.
pub mod writer;
use kyubi_core::{Hash32, LogStoreError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
/// Every allocation/expansion limit is supplied by deployment data.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Maximum reviewed profile or pack bytes.
    pub document_bytes: usize,
    /// Maximum input and encoded message bytes.
    pub message_bytes: usize,
    /// Maximum nested containers or selector segments.
    pub depth: usize,
    /// Maximum fields, rules or slots in one document.
    pub fields: usize,
    /// Maximum compiled channel entries.
    pub channels: usize,
    /// Maximum identity, cell or rendered path bytes.
    pub text_bytes: usize,
}
impl Limits {
    /// Validate the deployment policy before reading untrusted data.
    /// # Errors
    /// Any configured limit is zero.
    pub fn validate(&self) -> Result<(), Error> {
        if [
            self.document_bytes,
            self.message_bytes,
            self.depth,
            self.fields,
            self.channels,
            self.text_bytes,
        ]
        .contains(&0)
        {
            return Err(Error::Budget("zero policy limit"));
        }
        Ok(())
    }
}
/// Typed causes retained across compile, decode and durable publication.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("translation budget exceeded: {0}")]
    /// A configured resource bound was exceeded.
    Budget(&'static str),
    #[error("invalid translation document: {0}")]
    /// A profile or compiled contract is invalid.
    Document(&'static str),
    #[error("translation collision: {0}")]
    /// Two declarations claim one route.
    Collision(String),
    #[error("wire data: {0}")]
    /// A message cannot be represented by the profile.
    Wire(&'static str),
    #[error("profile does not support this direction")]
    /// This direction was not declared.
    Direction,
    #[error("translation is stopped after an uncertain append; reopen from the durable log")]
    /// Admission stopped after an uncertain durable append.
    Stopped,
    #[error("reviewed file: {0}")]
    /// Reviewed file bytes or metadata changed.
    Pin(#[source] std::io::Error),
    #[error(transparent)]
    /// Existing schema resolver failure.
    Context(#[from] kyubi_context_contract::context::ContextError),
    #[error(transparent)]
    /// JSON document or exact JSON value.
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    /// Delimited records with explicit column names.
    Csv(#[from] csv::Error),
    #[error(transparent)]
    /// Existing core identity validation failure.
    Value(#[from] kyubi_core::ValueError),
    #[error(transparent)]
    Store(#[from] LogStoreError),
}
/// Hash exact reviewed bytes; table hashes use canonical serialized input.
/// Captured content digest.
pub fn digest(bytes: &[u8]) -> Hash32 {
    Hash32::from_bytes(Sha256::digest(bytes).into())
}
