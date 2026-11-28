//! Captured non-secret policy. No address, grant or operating limit has a live default.
use kyubi_engine_api::{Group, Name};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    num::{NonZeroU32, NonZeroU64, NonZeroUsize},
    path::PathBuf,
};
/// Startup refusal is typed and never includes credential or key material.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// Owned TLS preparation task failed.
    #[error("TLS preparation task failed: {0}")]
    Preparation(#[from] tokio::task::JoinError),
    /// Replication cannot run without certificate-verified TLS.
    #[error("The site link requires TLS and a client certificate authority")]
    LinkEncryption,
    /// Public client trust could not be read.
    #[error("Client trust material is unavailable: {0}")]
    ClientMaterial(#[from] kyubi_security::Error),
    /// Public client CA parsing failed.
    #[error("Client trust PEM is invalid: {0}")]
    ClientPem(#[from] std::io::Error),
    /// Invalid trust anchor.
    #[error("Client trust certificate is invalid: {0}")]
    ClientCertificate(#[from] tokio_rustls::rustls::Error),
    /// Certificate verifier configuration failed.
    #[error("Client certificate verifier failed: {0}")]
    ClientVerifier(#[from] tokio_rustls::rustls::server::VerifierBuilderError),
    /// Invalid policy, reference, name or incompatible limits.
    #[error("Invalid front door settings")]
    Settings,
    /// Missing/ambiguous credentials.
    #[error("Front door credentials are missing or ambiguous")]
    Identity,
    /// Non-loopback serving needs encryption and login.
    #[error("A non-loopback address requires TLS and configured login")]
    RemoteSecurity,
    /// Invalid certificate/key; no raw parser diagnostic is retained.
    #[error("Front door TLS material is invalid or unavailable")]
    Tls,
    /// Binding, accepting or discovering the listener address failed.
    #[error("Front door listener is unavailable")]
    Listener(#[source] std::io::Error),
    /// Connection admission was closed.
    #[error("Connection admission closed: {0}")]
    Admission(#[from] tokio::sync::AcquireError),
    /// Credential lookup failed without exposing its value.
    #[error("TLS credential failed: {0}")]
    Credential(#[from] kyubi_credentials::CredentialError),
}
/// Twelve hours: a working day on one sign-in.
fn session_ms() -> NonZeroU64 {
    NonZeroU64::MIN.saturating_add(12 * 60 * 60 * 1000 - 1)
}
/// One document upload: 8 MiB, base64 included (about 6 MiB of file).
fn default_upload_bytes() -> NonZeroUsize {
    NonZeroUsize::MIN.saturating_add(8 * 1024 * 1024 - 1)
}
/// Every operational number is captured deployment data.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Maximum submitted bytes, including chunked bodies.
    pub body_bytes: NonZeroUsize,
    /// Maximum bytes of one document upload (`/v1/documents/upload`, base64 included); every
    /// other route keeps `body_bytes`.
    #[serde(default = "default_upload_bytes")]
    pub upload_bytes: NonZeroUsize,
    /// Maximum encoded response bytes.
    pub reply_bytes: NonZeroUsize,
    /// HTTP parser's bounded input buffer.
    pub header_bytes: NonZeroUsize,
    /// Maximum header fields.
    pub header_count: NonZeroUsize,
    /// Socket/TLS/HTTP lifetime admission.
    pub connections: NonZeroUsize,
    /// Concurrent engine calls; admission never queues.
    pub in_flight: NonZeroUsize,
    /// Per-person concurrent calls, shared by all their tokens.
    pub per_caller: NonZeroUsize,
    /// Complete request/body/engine deadline.
    pub call_timeout_ms: NonZeroU64,
    /// Maximum lifetime of one connection, including incomplete framing.
    pub connection_timeout_ms: NonZeroU64,
    /// TLS handshake deadline.
    pub tls_handshake_ms: NonZeroU64,
    /// Shutdown drain deadline.
    pub shutdown_ms: NonZeroU64,
    /// Calls admitted for one person in a window, across all their tokens.
    pub calls_per_window: NonZeroU32,
    /// Rate window duration.
    pub window_ms: NonZeroU64,
    /// Maximum configured distinct people, including local anonymous identity.
    pub max_people: NonZeroUsize,
    /// Maximum configured roles.
    pub max_roles: NonZeroUsize,
    /// Maximum captured token bindings, and live sessions from sign-in.
    pub max_tokens: NonZeroUsize,
    /// How long a session from the first-run wizard or sign-in lasts.
    #[serde(default = "session_ms")]
    pub session_ms: NonZeroU64,
    /// Maximum configured person/role identifier bytes.
    pub identity_bytes: NonZeroUsize,
    /// Maximum resolved token bytes.
    pub token_bytes: NonZeroUsize,
    /// Maximum collection/page values returned by an engine.
    pub page_items: NonZeroUsize,
    /// Certificate and resolved private-key byte allowance.
    pub tls_material_bytes: NonZeroUsize,
}
/// A token reference, never an inline token or a requested identity from HTTP.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    /// Authenticated person.
    pub person: Name,
    /// Existing configured role.
    pub role: Name,
    /// Scheme-dispatched credential reference.
    #[serde(deserialize_with = "kyubi_credentials::deserialize_reference")]
    pub reference: String,
}
/// TLS material stays outside the settings document.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    /// Optional client trust authority. Certificates are verified by TLS; absence is only for enrolment.
    pub client_ca: Option<PathBuf>,
    /// Public PEM chain; read using shared bounded certificate infrastructure.
    pub certificate: PathBuf,
    /// Private key reference resolved through the injected credential provider.
    #[serde(deserialize_with = "kyubi_credentials::deserialize_reference")]
    pub private_key_reference: String,
}
/// Complete captured front door configuration, independent of an engine implementation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Whether `kyubi run` opens the door; off unless a person turns it on.
    #[serde(default)]
    pub enabled: bool,
    /// Exact listening address; loopback in the shipped seed.
    pub bind: SocketAddr,
    /// Authentication is mandatory when true and always for non-loopback addresses.
    pub login_required: bool,
    /// Explicit local-only anonymous grant, if login is disabled.
    pub anonymous_role: Option<Name>,
    /// Public certificate and private-key reference.
    pub tls: Option<Tls>,
    /// Operational budgets.
    pub limits: Limits,
    /// A role is exactly a list of groups, with no hardcoded role vocabulary.
    pub roles: BTreeMap<Name, Vec<Group>>,
    /// Credential bindings captured before listening.
    pub identities: Vec<Identity>,
    /// The role the first admin gets from the first-run wizard and keeps at sign-in; the
    /// wizard and password sign-in are open only when it is set (and the program supplies them).
    #[serde(default)]
    pub admin_role: Option<Name>,
}
impl Settings {
    /// Parse the shipped seed; production composition may instead inject reviewed settings.
    pub fn bundled() -> Result<Self, StartError> {
        toml::from_str(include_str!("../../../config/front-door.toml"))
            .map_err(|_| StartError::Settings)
    }
    /// Refuse insecure bindings and inconsistent/excessive captured policy.
    pub fn validate(&self) -> Result<(), StartError> {
        if self
            .admin_role
            .as_ref()
            .is_some_and(|role| !self.roles.contains_key(role))
        {
            return Err(StartError::Settings);
        }
        let l = &self.limits;
        // Another computer reaches the door only encrypted and signed in: by a token identity,
        // or by the password sign-in the admin role opens (the program checks an admin exists).
        if !self.bind.ip().is_loopback()
            && (self.tls.is_none()
                || !self.login_required
                || (self.identities.is_empty() && self.admin_role.is_none()))
        {
            return Err(StartError::RemoteSecurity);
        }
        // 8192 is the HTTP parser API's physical minimum, not a deployment choice.
        if l.header_bytes.get() < 8192
            || l.in_flight > l.connections
            || l.per_caller > l.in_flight
            || l.connections.get() > tokio::sync::Semaphore::MAX_PERMITS
            || l.reply_bytes.get() < l.body_bytes.get()
            || l.reply_bytes.get() < crate::wire::minimum_error_bytes()?
            || self.roles.len() > l.max_roles.get()
            || self.identities.len() > l.max_tokens.get()
            || self.roles.iter().any(|(role, groups)| {
                role.as_str().len() > l.identity_bytes.get()
                    || groups
                        .iter()
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        != groups.len()
            })
            || self.identities.iter().any(|i| {
                i.person.as_str().len() > l.identity_bytes.get()
                    || !self.roles.contains_key(&i.role)
            })
            || self
                .anonymous_role
                .as_ref()
                .is_some_and(|r| !self.roles.contains_key(r))
            || (!self.login_required && self.anonymous_role.is_none())
            || [
                l.call_timeout_ms,
                l.connection_timeout_ms,
                l.tls_handshake_ms,
                l.shutdown_ms,
                l.window_ms,
            ]
            .iter()
            .any(|v| {
                std::time::Instant::now()
                    .checked_add(std::time::Duration::from_millis(v.get()))
                    .is_none()
            })
        {
            return Err(StartError::Settings);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn remote_addresses_require_both_tls_and_login_and_limits_are_not_clamped() {
        let mut s = Settings::bundled().unwrap();
        assert!(s.bind.ip().is_loopback());
        s.validate().unwrap();
        s.bind = "0.0.0.0:0".parse().unwrap();
        assert!(matches!(s.validate(), Err(StartError::RemoteSecurity)));
        s.tls = Some(Tls {
            client_ca: None,
            certificate: "fixture.pem".into(),
            private_key_reference: "env:KEY".into(),
        });
        s.validate().unwrap();
        // No one could sign in: no token identity and no admin sign-in.
        let people = std::mem::take(&mut s.identities);
        s.admin_role = None;
        assert!(matches!(s.validate(), Err(StartError::RemoteSecurity)));
        // The admin's password sign-in alone is a way in.
        s.admin_role = s.roles.keys().next().cloned();
        s.validate().unwrap();
        s.identities = people;
        s.login_required = false;
        s.anonymous_role = Some(Name::new("observer").unwrap());
        assert!(matches!(s.validate(), Err(StartError::RemoteSecurity)));
        s = Settings::bundled().unwrap();
        s.limits.header_bytes = NonZeroUsize::MIN;
        assert!(s.validate().is_err());
        assert_eq!(s.limits.header_bytes, NonZeroUsize::MIN);
    }
}
