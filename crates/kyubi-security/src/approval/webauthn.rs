//! Checking a WebAuthn assertion with `ring`, no WebAuthn crate: the client data says
//! `webauthn.get` for this site's https origin over exactly the expected challenge; the
//! authenticator data names this site, the person was present and verified (PIN), the key is not
//! a synced passkey, and the signature over the authenticator data and the client data's SHA-256
//! is the registered key's. A sign counter that was ever non-zero must go up.
use super::cose::PublicKey;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use kyubi_adapter_contract::adapter_write::KeySignature;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// Authenticator data flags (WebAuthn §6.1), the protocol's own bits.
pub(crate) mod flag {
    /// User present.
    pub const FLAG_UP: u8 = 0x01;
    /// User verified (PIN or biometric on the key).
    pub const FLAG_UV: u8 = 0x04;
    /// Backup eligible: a synced passkey.
    pub const FLAG_BE: u8 = 0x08;
    /// Attested credential data follows.
    pub const FLAG_AT: u8 = 0x40;
    /// Extensions follow.
    pub const FLAG_ED: u8 = 0x80;
}

/// The site a key is registered for: its host name (the relying party id) and https origin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    /// The front door's host name, never an IP address.
    pub hostname: String,
    /// `https://<hostname>` with an optional port.
    pub origin: String,
}

impl Site {
    /// Refuse an IP address, a name that is not a host name, or an origin that is not this
    /// host's https origin.
    ///
    /// # Errors
    /// The reason in words.
    pub fn validate(&self) -> Result<(), String> {
        let host = &self.hostname;
        if host.parse::<std::net::IpAddr>().is_ok()
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok()
        {
            return Err(format!(
                "{host} is an IP address: security keys sign only for a site's host name; set the \
                 site's host name and open the front door by that name"
            ));
        }
        let labels_ok = !host.is_empty()
            && host.len() <= 253
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            });
        if !labels_ok {
            return Err(format!("{host:?} is not a lower-case host name"));
        }
        let rest = self
            .origin
            .strip_prefix("https://")
            .ok_or_else(|| format!("{} is not an https origin", self.origin))?;
        let (named, port) = rest.split_once(':').unwrap_or((rest, ""));
        if named != host || !port.bytes().all(|b| b.is_ascii_digit()) || port.len() > 5 {
            return Err(format!("{} is not the https origin of {host}", self.origin));
        }
        Ok(())
    }
    /// SHA-256 of the host name: what the authenticator data names.
    pub fn rp_id_hash(&self) -> [u8; 32] {
        Sha256::digest(self.hostname.as_bytes()).into()
    }
}

/// Size bounds of an assertion's parts, from the signed policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssertionLimits {
    /// Longest credential id, bytes.
    pub credential_id_bytes: usize,
    /// Longest authenticator data, bytes.
    pub authenticator_data_bytes: usize,
    /// Longest client data JSON, bytes.
    pub client_data_bytes: usize,
    /// Longest signature, bytes.
    pub signature_bytes: usize,
    /// Longest name (a person, a class, a program) or reason, bytes.
    pub text_bytes: usize,
}

/// Why an assertion was refused, in words a screen shows.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssertionError {
    /// A part is not base64url or is larger than allowed.
    #[error("the signature's parts are not readable or too large")]
    Shape,
    /// The client data is not this site's `webauthn.get` over this challenge.
    #[error("the key signed something else: {0}")]
    ClientData(&'static str),
    /// The authenticator data is short or names another site.
    #[error("the key signed for another site or its data is unreadable")]
    AuthenticatorData,
    /// Presence or PIN verification missing.
    #[error("the key did not confirm the person was present and verified with a PIN")]
    NotVerified,
    /// A synced passkey (backup eligible) where a security key is required.
    #[error("a synced passkey cannot approve; use a security key")]
    Synced,
    /// The signature is not the key's.
    #[error("the signature is not this key's")]
    Signature,
    /// The counter did not go up: a copied key or a replay.
    #[error("the key's counter did not go up (a replay or a copied key)")]
    Counter,
    /// The credential is not in the policy.
    #[error("this key is not in the signed approval policy")]
    UnknownKey,
}

/// The result of a checked assertion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checked {
    /// The key's counter now.
    pub count: u32,
    /// Whether the key keeps a counter; one that always reports 0 is marked "no counter".
    pub counter: bool,
}

#[derive(Deserialize)]
struct ClientData {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    #[serde(default, rename = "crossOrigin")]
    cross_origin: Option<bool>,
}

pub(crate) fn decode(part: &str, limit: usize) -> Result<Vec<u8>, AssertionError> {
    // Base64 is 4 characters per 3 bytes: a longer text is refused before it is decoded.
    if part.len() > limit.saturating_mul(4) / 3 + 4 {
        return Err(AssertionError::Shape);
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(part)
        .map_err(|_| AssertionError::Shape)?;
    if bytes.len() > limit {
        return Err(AssertionError::Shape);
    }
    Ok(bytes)
}

/// Base64url without padding, as WebAuthn writes it.
pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Check the client data for `kind` over `challenge` at `site`.
pub(crate) fn client_data(
    bytes: &[u8],
    kind: &str,
    site: &Site,
    challenge: &[u8; 32],
) -> Result<(), AssertionError> {
    let data: ClientData = serde_json::from_slice(bytes)
        .map_err(|_| AssertionError::ClientData("its client data is not JSON"))?;
    if data.kind != kind {
        return Err(AssertionError::ClientData("not a signing ceremony"));
    }
    if data.origin != site.origin {
        return Err(AssertionError::ClientData("another origin"));
    }
    if data.cross_origin == Some(true) {
        return Err(AssertionError::ClientData("a cross-origin frame"));
    }
    let signed = URL_SAFE_NO_PAD
        .decode(data.challenge.as_bytes())
        .map_err(|_| AssertionError::ClientData("an unreadable challenge"))?;
    if signed.as_slice() != challenge.as_slice() {
        return Err(AssertionError::ClientData("another challenge"));
    }
    Ok(())
}

/// The fixed head of authenticator data: rpIdHash, flags, counter.
pub(crate) struct Head {
    pub flags: u8,
    pub count: u32,
}

/// Read and check the authenticator data's head for `site`, requiring presence and PIN, and
/// refusing a synced passkey.
pub(crate) fn head(bytes: &[u8], site: &Site) -> Result<Head, AssertionError> {
    let (rp, rest) = bytes
        .split_first_chunk::<32>()
        .ok_or(AssertionError::AuthenticatorData)?;
    let (&[flags], rest) = rest
        .split_first_chunk::<1>()
        .ok_or(AssertionError::AuthenticatorData)?;
    let (count, _) = rest
        .split_first_chunk::<4>()
        .ok_or(AssertionError::AuthenticatorData)?;
    if *rp != site.rp_id_hash() {
        return Err(AssertionError::AuthenticatorData);
    }
    if flags & flag::FLAG_UP == 0 || flags & flag::FLAG_UV == 0 {
        return Err(AssertionError::NotVerified);
    }
    if flags & flag::FLAG_BE != 0 {
        return Err(AssertionError::Synced);
    }
    Ok(Head {
        flags,
        count: u32::from_be_bytes(*count),
    })
}

/// Check one assertion by `key` over `challenge`, against the counter seen last (`seen`).
///
/// # Errors
/// Any check above fails; the reason says which.
pub fn verify(
    assertion: &KeySignature,
    key: &PublicKey,
    seen: u32,
    site: &Site,
    challenge: &[u8; 32],
    limits: &AssertionLimits,
) -> Result<Checked, AssertionError> {
    let data = decode(
        &assertion.authenticator_data,
        limits.authenticator_data_bytes,
    )?;
    let client = decode(&assertion.client_data, limits.client_data_bytes)?;
    let signature = decode(&assertion.signature, limits.signature_bytes)?;
    client_data(&client, "webauthn.get", site, challenge)?;
    let head = head(&data, site)?;
    // An assertion carries no attested key; extension data is not read.
    if head.flags & flag::FLAG_AT != 0 {
        return Err(AssertionError::AuthenticatorData);
    }
    let mut message = data.clone();
    message.extend_from_slice(&Sha256::digest(&client));
    if !key.verify(&message, &signature) {
        return Err(AssertionError::Signature);
    }
    let counter = head.count != 0 || seen != 0;
    if counter && head.count <= seen {
        return Err(AssertionError::Counter);
    }
    Ok(Checked {
        count: head.count,
        counter,
    })
}
