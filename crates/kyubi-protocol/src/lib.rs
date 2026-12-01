//! The shared protocol layer: what every protocol client needs and no protocol
//! owns. TLS options over rustls with an explicit crypto provider and logins as
//! resolved provider values. No protocol word, no connection of its own: a codec
//! or adapter builds its client from these. Built on rustls (Apache-2.0/MIT/ISC).

mod credentials;
mod http_tls;
mod tls;

pub use credentials::Credentials;
pub use http_tls::{ClientAuthPem, HttpTrust, client_config, http_client_config};
pub use tls::TlsOptions;
