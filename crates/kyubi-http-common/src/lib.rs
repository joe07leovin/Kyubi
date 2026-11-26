//! Generic HTTP mechanics shared by every HTTP-family package (REST/JSON, GraphQL, gRPC
//! gateways, WebSocket upgrades): nothing here knows a request or answer format, a vendor
//! or an API style. What a package gets:
//!
//! - [`secret`]: secrets by reference only (`env:NAME`), resolved through an injected
//!   provider; never inline in settings and never in a log line, error or `Debug`.
//! - [`auth`]: Basic, Bearer, API key (header or query), OAuth2 client credentials with a
//!   token cache and expiry, and a client certificate (mTLS).
//! - [`template`]: `{name}` templates rendered for one position (path segment, query,
//!   header, body) so that a hostile value cannot leave its position.
//! - [`paging`]: cursor, offset, page and `Link` header paging as one bounded walk.
//! - [`settings`]: every limit (timeouts, byte budgets, in-flight, pages, retry, rate) as
//!   data read from a settings TOML.
//! - [`poll`]: a schedule around any reader that passes on only changed records (key and
//!   digest), with bounded state.
//! - [`client`]: one fixed-origin client that applies all of the above. Retries are a
//!   protocol feature for transient failures only (no connection, or 429/503 with
//!   `Retry-After`), bounded by settings; they are never a fix for a race.
//!
//! Stable API: [`client::Client`], [`client::Request`], [`client::Response`],
//! [`settings::HttpSettings`], [`auth::Auth`], [`template::Template`], [`paging::Paging`],
//! [`Error`]. Everything else is detail.
pub mod auth;
pub mod client;
pub mod paging;
pub mod poll;
pub mod retry;
pub mod secret;
pub mod settings;
pub mod template;
#[cfg(feature = "test-support")]
pub mod test_support;

/// Every failure, as fixed text: never a URL, header, body, secret value or far-side text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// Settings or configuration are not usable; names the setting, never its value.
    #[error("invalid HTTP configuration: {0}")]
    Config(&'static str),
    /// A secret reference could not be resolved (the reference identity, never a value).
    #[error("secret {0} could not be resolved")]
    Secret(String),
    /// A template is malformed or a value cannot be placed in its position.
    #[error("template refused: {0}")]
    Template(&'static str),
    /// The request would leave the configured origin or directory.
    #[error("HTTP target leaves the configured endpoint")]
    Target,
    /// A byte, page or count budget from settings was exceeded.
    #[error("HTTP budget exceeded: {0}")]
    Budget(&'static str),
    /// No connection could be made (refused, unreachable, connect timeout).
    #[error("HTTP connection failed")]
    Connect,
    /// TLS failed (untrusted, expired or wrong-name certificate, handshake, client cert).
    #[error("HTTP TLS failed")]
    Tls,
    /// Connected, but no complete answer in time; the request may have been processed.
    #[error("HTTP answer timed out")]
    Timeout,
    /// The connection broke or the answer was not valid HTTP.
    #[error("HTTP transport failed")]
    Transport,
    /// A redirect to another origin, or more redirects than settings allow.
    #[error("HTTP redirect refused")]
    Redirect,
    /// The answer used a content encoding this byte-exact client does not accept.
    #[error("HTTP content encoding refused")]
    Encoding,
    /// The answer has a non-success status (after any allowed retry).
    #[error("HTTP status {0}")]
    Status(u16),
    /// The configured rate limit left no slot within the allowed wait.
    #[error("HTTP rate limit: no slot within the allowed wait")]
    RateLimited,
    /// Getting or using an access token failed.
    #[error("HTTP authentication failed: {0}")]
    Auth(&'static str),
    /// A paging answer cannot be followed.
    #[error("HTTP paging refused: {0}")]
    Paging(&'static str),
}

#[cfg(feature = "package")]
pub mod package;
