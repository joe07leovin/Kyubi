//! Original causes remain typed until the authenticated API's fixed error vocabulary.
/// Central-role failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Refused invariant, without untrusted values or secrets.
    #[error("{0}")]
    Refused(&'static str),
    /// Configured capacity is exhausted; nothing is discarded to make room.
    #[error("{0}")]
    Budget(&'static str),
    /// Registry or copy filesystem failure.
    #[error("Storage failed: {0}")]
    Io(#[from] std::io::Error),
    /// Durable registry transaction failure.
    #[error("Registry failed: {0}")]
    Registry(#[from] rusqlite::Error),
    /// Bounded registry/protocol encoding failure.
    #[error("Document failed: {0}")]
    Json(#[from] serde_json::Error),
    /// Existing WAL configuration refusal.
    #[error("Copy settings failed: {0}")]
    Configuration(#[from] kyubi_wal::config::ConfigError),
    /// Existing WAL safety/recovery refusal.
    #[error("Copy storage failed: {0}")]
    Wal(#[from] kyubi_wal::WalError),
    /// Existing verified import refusal.
    #[error("Copy verification failed: {0}")]
    Import(#[from] kyubi_core::ImportError),
    /// Sealed bytes were malformed or changed.
    #[error("Sealed record failed: {0}")]
    Decode(#[from] kyubi_core::DecodeError),
    /// Invalid original box identity or sequence.
    #[error("Identity failed: {0}")]
    Value(#[from] kyubi_core::ValueError),
    /// CSR proof or certificate issuance failed.
    #[error("Certificate failed: {0}")]
    Certificate(#[from] kyubi_security::Error),
    /// Invalid public API identity.
    #[error("API identity failed: {0}")]
    Api(#[from] kyubi_engine_api::Error),
    /// Cryptographic entropy unavailable.
    #[error("Invitation entropy failed: {0}")]
    Random(#[from] getrandom::Error),
    /// Owned task stopped.
    #[error("Central owner is unavailable")]
    Closed,
    /// Owned task could not complete.
    #[error("Central task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
}
impl Error {
    pub(crate) fn api(&self) -> kyubi_engine_api::Error {
        use kyubi_engine_api::Error as Api;
        match self {
            Self::Budget(_) => Api::Budget,
            Self::Refused(_)
            | Self::Value(_)
            | Self::Decode(_)
            | Self::Import(_)
            | Self::Certificate(_) => Api::InvalidRequest,
            Self::Api(e) => *e,
            _ => Api::Unavailable,
        }
    }
    pub(crate) fn category(&self) -> &'static str {
        match self {
            Self::Budget(_) => "capacity",
            Self::Refused(reason) => reason,
            Self::Value(_) | Self::Api(_) => "identity",
            Self::Decode(_) | Self::Import(_) => "seal chain",
            Self::Certificate(_) => "certificate",
            _ => "storage unavailable",
        }
    }
}
