//! The shared protocol layer: what every protocol client needs and no protocol
//! owns. TLS options over rustls with an explicit crypto provider, logins as
//! resolved provider values, and the core's reconnect waits. No protocol word, no
//! connection of its own: a codec or adapter builds its client from these.
//! Built on rustls (Apache-2.0/MIT/ISC) and the core infrastructure crates.

mod credentials;
mod http_tls;
mod tls;

pub use credentials::Credentials;
/// Reconnect waits are the core's one retry scheduler, re-exported so every
/// protocol client takes TLS, logins and backoff from one import path.
pub use http_tls::{ClientAuthPem, HttpTrust, client_config, http_client_config};
pub use tls::TlsOptions;
