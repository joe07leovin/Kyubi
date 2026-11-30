//! Registering a security key: the browser's attestation object (CBOR) and client data, read
//! with the bounded reader. Taken: attestation `none`, and `packed` self-attestation (the new
//! key signs its own registration). Refused: any certificate chain, other formats, a synced
//! passkey, a missing PIN, another site or another challenge.
use super::cbor::{self, CborLimits, Value};
use super::cose::PublicKey;
use super::webauthn::{self, AssertionError, Site, flag};
use sha2::{Digest as _, Sha256};

/// A registered key, ready to be named in the policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    /// The credential id, base64url.
    pub credential: String,
    /// Its public key.
    pub key: PublicKey,
    /// The counter at registration.
    pub count: u32,
    /// The authenticator's model id (AAGUID), hex; all zeros when it does not say.
    pub aaguid: String,
    /// `none` or `packed-self`.
    pub attestation: &'static str,
}

/// Why a registration was refused, in words a screen shows.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistrationError {
    /// The attestation object is not readable CBOR within the limits.
    #[error("the key's answer is not readable: {0}")]
    Cbor(#[from] cbor::CborError),
    /// The client data or authenticator data failed a check.
    #[error("{0}")]
    Check(#[from] AssertionError),
    /// A part is missing or of the wrong shape.
    #[error("the key's answer is missing {0}")]
    Missing(&'static str),
    /// An attestation this site does not take.
    #[error("the key's attestation {0:?} is not taken (only none and self attestation)")]
    Attestation(String),
    /// The self-attestation signature is not the new key's.
    #[error("the key's self-attestation does not verify")]
    SelfSignature,
    /// The key is not a kind this site takes.
    #[error("{0}")]
    Key(&'static str),
}

/// Check a registration answered for `challenge` at `site`.
///
/// # Errors
/// The reason in words; nothing is registered.
pub fn verify(
    attestation_object: &[u8],
    client_data: &[u8],
    site: &Site,
    challenge: &[u8; 32],
    limits: CborLimits,
    credential_id_bytes: usize,
) -> Result<Registered, RegistrationError> {
    webauthn::client_data(client_data, "webauthn.create", site, challenge)?;
    let object = cbor::decode(attestation_object, limits)?;
    let format = object
        .text_key("fmt")
        .and_then(Value::as_text)
        .ok_or(RegistrationError::Missing("its format"))?;
    let statement = object
        .text_key("attStmt")
        .ok_or(RegistrationError::Missing("its statement"))?;
    let data = object
        .text_key("authData")
        .and_then(Value::as_bytes)
        .ok_or(RegistrationError::Missing("its authenticator data"))?;
    let head = webauthn::head(data, site)?;
    if head.flags & flag::FLAG_AT == 0 {
        return Err(RegistrationError::Missing("its new key"));
    }
    // rpIdHash 32, flags 1, counter 4; then AAGUID 16 and the id's length 2.
    let rest = data
        .get(37..)
        .ok_or(RegistrationError::Missing("its new key"))?;
    let (aaguid, rest) = rest
        .split_first_chunk::<16>()
        .ok_or(RegistrationError::Missing("its model id"))?;
    let (length, rest) = rest
        .split_first_chunk::<2>()
        .ok_or(RegistrationError::Missing("its credential id"))?;
    let length = usize::from(u16::from_be_bytes(*length));
    if length == 0 || length > credential_id_bytes || length > rest.len() {
        return Err(RegistrationError::Missing("a credential id within bounds"));
    }
    let (id, rest) = rest.split_at(length);
    let (cose, used) = cbor::decode_prefix(rest, limits)?;
    let key = PublicKey::from_cose(&cose).map_err(RegistrationError::Key)?;
    let after = &rest[used..];
    if head.flags & flag::FLAG_ED != 0 {
        // Extensions: one map, then nothing.
        match cbor::decode(after, limits)? {
            Value::Map(_) => {}
            _ => return Err(RegistrationError::Missing("readable extensions")),
        }
    } else if !after.is_empty() {
        return Err(cbor::CborError::Trailing.into());
    }
    let attestation = match format {
        "none" => {
            if *statement != Value::Map(Vec::new()) {
                return Err(RegistrationError::Attestation(
                    "none with a statement".into(),
                ));
            }
            "none"
        }
        "packed" => {
            if statement.text_key("x5c").is_some() || statement.text_key("ecdaaKeyId").is_some() {
                return Err(RegistrationError::Attestation(
                    "packed with a certificate".into(),
                ));
            }
            let Value::Map(parts) = statement else {
                return Err(RegistrationError::Missing("its statement"));
            };
            if parts.len() != 2 {
                return Err(RegistrationError::Attestation(
                    "packed with other parts".into(),
                ));
            }
            let alg = statement.text_key("alg").and_then(Value::as_int);
            let sig = statement
                .text_key("sig")
                .and_then(Value::as_bytes)
                .ok_or(RegistrationError::Missing("its self-signature"))?;
            if alg != Some(key.algorithm()) {
                return Err(RegistrationError::SelfSignature);
            }
            let mut message = data.to_vec();
            message.extend_from_slice(&Sha256::digest(client_data));
            if !key.verify(&message, sig) {
                return Err(RegistrationError::SelfSignature);
            }
            "packed-self"
        }
        other => return Err(RegistrationError::Attestation(other.into())),
    };
    Ok(Registered {
        credential: webauthn::encode(id),
        key,
        count: head.count,
        aaguid: kyubi_fs::hex::encode(aaguid),
        attestation,
    })
}
