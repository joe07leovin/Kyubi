//! Ask setup and uploads on the engine API: which provider Ask uses and why it cannot answer,
//! the reviewed change that chooses one (a Claude key goes to the engine's secret store only),
//! and a bounded text upload kept by its SHA-256 for the document store to take over.
use crate::{Digest, SecretText};
use serde::{Deserialize, Serialize};

/// The provider Ask uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskProvider {
    /// No provider: Ask is off.
    Off,
    /// Claude through the Messages API, with a key in the engine's secret store.
    Claude,
    /// A model on this computer through a local chat server.
    Local,
    /// A provider set up by hand in the site settings; shown, not changed here.
    Other,
}

/// Ask's setup as the site settings hold it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskSetupView {
    /// The site settings this view was read from; a change made on another is refused.
    pub view: Digest,
    /// The provider chosen.
    pub provider: AskProvider,
    /// Whether Ask can be asked.
    pub ready: bool,
    /// Why Ask cannot be asked, or what is still the owner's to do.
    pub reason: Option<String>,
    /// Whether a Claude key is kept in the secret store; never the key.
    pub key_stored: bool,
    /// Steps on this computer the engine does not take (starting a local model).
    pub owner_steps: Vec<String>,
    /// The largest upload, in bytes.
    pub upload_bytes: u64,
    /// The media types an upload may have.
    pub upload_types: Vec<String>,
    /// The most uploads one question may name.
    pub upload_per_question: u64,
}

/// A choice of provider, made on the setup view with this digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskSetupChange {
    /// The view it was made on.
    pub view: Digest,
    /// The provider.
    pub provider: AskProvider,
    /// The Claude key; absent keeps the key already stored. Never shown back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<SecretText>,
}

/// A text file a person attaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upload {
    /// The file's name as the person had it.
    pub name: String,
    /// Its media type (`text/plain`, `text/csv`, `text/markdown`).
    pub media_type: String,
    /// Its text.
    pub text: String,
}

/// An upload as kept: by its SHA-256, with who sent it and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadView {
    /// SHA-256 of its bytes.
    pub digest: Digest,
    /// Its name.
    pub name: String,
    /// Its media type.
    pub media_type: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// Who sent it.
    pub by: String,
    /// When, in milliseconds since 1970.
    pub at_ms: i64,
}
