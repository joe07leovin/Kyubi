//! Why a package document, tool or fixture failed. The Display text is what a person
//! reads; any underlying cause stays reachable through `source()`.
use crate::session::Failure;

/// A failure of the package documents, the real-plant tools or the loopback fixtures.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A shipped or supplied package document is malformed or out of bounds.
    #[error("{0}")]
    Document(String),
    /// The translation bounds in the policy are unusable.
    #[error("{0}")]
    Limits(#[source] kyubi_clr::Error),
    /// The request is refused before anything is read, written or sent.
    #[error("{0}")]
    Refused(&'static str),
    /// A file could not be opened, read or written.
    #[error("{what}: {}", .source.kind())]
    File {
        /// What was being done.
        what: &'static str,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// A recording line does not decode.
    #[error("Malformed recording line")]
    Line(#[source] serde_json::Error),
    /// The broker refused or ended a session.
    #[error("{what}: {failure:?}")]
    Broker {
        /// What the session was for.
        what: &'static str,
        /// The failure class.
        failure: Failure,
    },
    /// The broker client refused a request.
    #[error("Broker client refused the request")]
    Client(#[source] rumqttc::ClientError),
    /// The broker acknowledged fewer messages than were sent.
    #[error("Broker acknowledged {acked} of {total}")]
    Unacknowledged {
        /// Acknowledged messages.
        acked: u64,
        /// Sent messages.
        total: u64,
    },
    /// The host exchange failed.
    #[error("{0}")]
    Exchange(#[source] kyubi_source_process::server::Error),
}
