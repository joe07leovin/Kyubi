//! A security key's public key: read from its COSE form (RFC 9053) at registration, kept in the
//! signed policy as hex, and used to check signatures with `ring`. Two kinds only: ES256 (EC2,
//! P-256, ECDSA with SHA-256; WebAuthn signs in ASN.1 DER) and EdDSA (OKP, Ed25519).
use super::cbor::Value;
use serde::{Deserialize, Serialize};

/// A registered key's public half.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "alg", rename_all = "lowercase", deny_unknown_fields)]
pub enum PublicKey {
    /// ECDSA P-256 with SHA-256: the point's coordinates, hex.
    Es256 {
        /// X coordinate, 32 bytes hex.
        x: String,
        /// Y coordinate, 32 bytes hex.
        y: String,
    },
    /// Ed25519: the 32-byte key, hex.
    Ed25519 {
        /// The key, 32 bytes hex.
        x: String,
    },
}

/// COSE labels and values (RFC 9052/9053), the protocol's own numbers.
mod label {
    pub const COSE_KTY: i128 = 1;
    pub const COSE_ALG: i128 = 3;
    pub const COSE_CRV: i128 = -1;
    pub const COSE_X: i128 = -2;
    pub const COSE_Y: i128 = -3;
    pub const COSE_OKP: i128 = 1;
    pub const COSE_EC2: i128 = 2;
    pub const COSE_ES256: i128 = -7;
    pub const COSE_EDDSA: i128 = -8;
    pub const COSE_P256: i128 = 1;
    pub const COSE_ED25519: i128 = 6;
}

fn coordinate(value: Option<&Value>) -> Result<[u8; 32], &'static str> {
    value
        .and_then(Value::as_bytes)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .ok_or("the key's coordinate is not 32 bytes")
}

impl PublicKey {
    /// Read a COSE key map.
    ///
    /// # Errors
    /// Not an ES256 P-256 or an EdDSA Ed25519 key, or a coordinate of the wrong length.
    pub fn from_cose(key: &Value) -> Result<Self, &'static str> {
        let kty = key.int_key(label::COSE_KTY).and_then(Value::as_int);
        let alg = key.int_key(label::COSE_ALG).and_then(Value::as_int);
        let crv = key.int_key(label::COSE_CRV).and_then(Value::as_int);
        match (kty, alg, crv) {
            (Some(label::COSE_EC2), Some(label::COSE_ES256), Some(label::COSE_P256)) => {
                Ok(Self::Es256 {
                    x: kyubi_fs::hex::encode(&coordinate(key.int_key(label::COSE_X))?),
                    y: kyubi_fs::hex::encode(&coordinate(key.int_key(label::COSE_Y))?),
                })
            }
            (Some(label::COSE_OKP), Some(label::COSE_EDDSA), Some(label::COSE_ED25519)) => {
                Ok(Self::Ed25519 {
                    x: kyubi_fs::hex::encode(&coordinate(key.int_key(label::COSE_X))?),
                })
            }
            _ => Err("the key is neither ES256 on P-256 nor Ed25519"),
        }
    }

    /// The COSE algorithm number this key signs with.
    pub fn algorithm(&self) -> i128 {
        match self {
            Self::Es256 { .. } => label::COSE_ES256,
            Self::Ed25519 { .. } => label::COSE_EDDSA,
        }
    }

    /// The key as `ring` takes it: the uncompressed point, or the Ed25519 key.
    ///
    /// # Errors
    /// The hex is not a key of the right length.
    pub fn bytes(&self) -> Result<Vec<u8>, &'static str> {
        let part = |text: &str| {
            kyubi_fs::hex::decode(text)
                .filter(|b| b.len() == 32)
                .ok_or("a key part is not 32 bytes of hex")
        };
        Ok(match self {
            Self::Es256 { x, y } => {
                let mut point = vec![0x04];
                point.extend(part(x)?);
                point.extend(part(y)?);
                point
            }
            Self::Ed25519 { x } => part(x)?,
        })
    }

    /// Whether `signature` signs `message` with this key.
    pub fn verify(&self, message: &[u8], signature: &[u8]) -> bool {
        let Ok(bytes) = self.bytes() else {
            return false;
        };
        let algorithm: &dyn ring::signature::VerificationAlgorithm = match self {
            Self::Es256 { .. } => &ring::signature::ECDSA_P256_SHA256_ASN1,
            Self::Ed25519 { .. } => &ring::signature::ED25519,
        };
        ring::signature::UnparsedPublicKey::new(algorithm, bytes)
            .verify(message, signature)
            .is_ok()
    }

    /// What a person compares on the enrolment screen: the first 16 bytes of the key's SHA-256,
    /// in groups of four hex digits.
    ///
    /// # Errors
    /// The hex is not a key.
    pub fn fingerprint(&self) -> Result<String, &'static str> {
        use sha2::Digest as _;
        let digest = sha2::Sha256::digest(self.bytes()?);
        let hex = kyubi_fs::hex::encode(&digest[..16]);
        Ok(hex
            .as_bytes()
            .chunks(4)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect::<Vec<_>>()
            .join(" "))
    }
}
