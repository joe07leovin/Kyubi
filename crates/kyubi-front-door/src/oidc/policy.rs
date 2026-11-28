//! Captured identity trust and operating budgets. No provider-name dispatch.
use super::Refused;
use kyubi_engine_api::Name;
use serde::Deserialize;
use std::num::{NonZeroU64, NonZeroUsize};

/// Limits owned by the site's identity policy, not by a token or identity provider.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Largest compact ID token, before any decoding.
    pub token_bytes: NonZeroUsize,
    /// Largest injected public JWKS document, before parsing.
    pub jwks_bytes: NonZeroUsize,
    /// Maximum nesting accepted by the shared JSON scanner.
    pub json_depth: NonZeroUsize,
    /// Maximum configured providers.
    pub providers: NonZeroUsize,
    /// Maximum keys in each public JWKS, including unsupported keys.
    pub keys: NonZeroUsize,
    /// Maximum decoded RSA modulus bytes. The primitive's security floor still applies.
    pub key_bytes: NonZeroUsize,
    /// Maximum exact subject mappings across providers.
    pub bindings: NonZeroUsize,
    /// Maximum issuer, client, subject and key-label bytes.
    pub text_bytes: NonZeroUsize,
    /// Maximum retained unconsumed login challenges.
    pub challenges: NonZeroUsize,
    /// Challenge lifetime in monotonic milliseconds.
    pub challenge_ms: NonZeroU64,
    /// Maximum simultaneous signature checks; excess checks are refused without queuing.
    pub checks_in_flight: NonZeroUsize,
    /// Maximum age of captured keys before refresh is required, monotonic milliseconds.
    pub keyset_ms: NonZeroU64,
    /// Accepted UTC clock difference, seconds. Zero means no tolerance.
    pub clock_skew_s: u64,
    /// Maximum age since token issue, seconds; separate from the token's expiry.
    pub token_age_s: NonZeroU64,
}
/// Algorithms supported by the current verifier. A token cannot select another algorithm.
#[derive(Clone, Copy, Debug, Deserialize)]
pub enum Algorithm {
    /// JOSE RS256: RSA PKCS#1 v1.5 with SHA-256.
    RS256,
}
/// One administrator-reviewed subject mapping. Email/display name/groups grant nothing.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    /// Exact, issuer-scoped OIDC subject; never treated as a path or local user name.
    pub subject: String,
    /// Existing stable local person identity, shared across this person's accounts.
    pub person: Name,
    /// Existing role whose grants come from front-door settings.
    pub role: Name,
}
/// A provider is deployment data. Issuer and client are exact, never wildcard matches.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    /// Local selector for this reviewed configuration.
    pub id: Name,
    /// Exact HTTPS issuer URL (no query, fragment or user information).
    pub issuer: String,
    /// This deployment's registered OIDC client identifier.
    pub client_id: String,
    /// Explicit accepted signature algorithm.
    pub algorithm: Algorithm,
    /// People admitted at this site.
    pub bindings: Vec<Binding>,
}
/// An identity policy is captured once and replaced only as reviewed configuration.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Captured operating limits.
    pub limits: Limits,
    /// No configured provider means work-account login is unavailable.
    pub providers: Vec<Provider>,
}
impl Policy {
    /// Decode the shipped inactive policy; composition must still inject reviewed key sets.
    pub fn bundled() -> Result<Self, Refused> {
        toml::from_str(include_str!("../../../../config/identity.toml"))
            .map_err(|_| Refused::Policy)
    }
}
pub(super) fn text(value: &str, most: usize) -> bool {
    !value.is_empty() && value.len() <= most && !value.chars().any(char::is_control)
}
pub(super) fn issuer(value: &str, most: usize) -> bool {
    if !text(value, most) || value.contains(['#', '?']) {
        return false;
    }
    let Ok(url) = value.parse::<axum::http::Uri>() else {
        return false;
    };
    url.scheme_str() == Some("https")
        && url
            .authority()
            .is_some_and(|a| !a.as_str().contains('@') && !a.host().is_empty())
}
