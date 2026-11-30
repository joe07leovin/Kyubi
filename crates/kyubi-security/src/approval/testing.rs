//! A software security key for tests on every platform (no USB, no browser): it registers and
//! signs exactly as a roaming FIDO2 key does through `navigator.credentials`, and it can be made
//! to misbehave (another site, no PIN, a synced passkey, a stuck counter) for hostile cases.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]
use super::cose::PublicKey;
use super::digest::{Purpose, challenge};
use super::policy::{ApprovalPolicy, Key, SignedPolicy};
use super::webauthn::{AssertionLimits, Site, encode};
use kyubi_adapter_contract::adapter_write::KeySignature;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, Ed25519KeyPair, KeyPair as _};
use sha2::{Digest as _, Sha256};
use std::sync::atomic::{AtomicU32, Ordering};

enum Pair {
    Es256(EcdsaKeyPair),
    Ed25519(Ed25519KeyPair),
}

/// A software key.
pub struct SoftKey {
    pair: Pair,
    id: Vec<u8>,
    count: AtomicU32,
    counter: bool,
}

/// Flags of a good assertion: present and verified.
pub const GOOD_FLAGS: u8 = 0x05;

/// The test site.
pub fn site() -> Site {
    Site {
        hostname: "kyubi.example".into(),
        origin: "https://kyubi.example".into(),
    }
}

/// An empty trust with room for the commands of a test.
pub fn trust_state() -> super::trust::TrustState {
    super::trust::TrustState::new(std::num::NonZeroUsize::new(64).unwrap())
}

/// Signature bounds for tests.
pub fn limits() -> AssertionLimits {
    AssertionLimits {
        credential_id_bytes: 255,
        authenticator_data_bytes: 1024,
        client_data_bytes: 2048,
        signature_bytes: 128,
        text_bytes: 128,
    }
}

impl SoftKey {
    /// An ES256 key with credential id `id`.
    pub fn es256(id: &str) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        Self {
            pair: Pair::Es256(
                EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng)
                    .unwrap(),
            ),
            id: id.as_bytes().to_vec(),
            count: AtomicU32::new(0),
            counter: true,
        }
    }
    /// An Ed25519 key with credential id `id`.
    pub fn ed25519(id: &str) -> Self {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Self {
            pair: Pair::Ed25519(Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap()),
            id: id.as_bytes().to_vec(),
            count: AtomicU32::new(0),
            counter: true,
        }
    }
    /// The same key reporting a counter of 0 always (some keys keep none).
    pub fn without_counter(mut self) -> Self {
        self.counter = false;
        self
    }
    /// The credential id, base64url.
    pub fn credential(&self) -> String {
        encode(&self.id)
    }
    /// The public key.
    pub fn public(&self) -> PublicKey {
        match &self.pair {
            Pair::Es256(pair) => {
                let point = pair.public_key().as_ref();
                PublicKey::Es256 {
                    x: kyubi_fs::hex::encode(&point[1..33]),
                    y: kyubi_fs::hex::encode(&point[33..65]),
                }
            }
            Pair::Ed25519(pair) => PublicKey::Ed25519 {
                x: kyubi_fs::hex::encode(pair.public_key().as_ref()),
            },
        }
    }
    /// The key as the policy names it.
    pub fn key(&self) -> Key {
        Key {
            credential: self.credential(),
            public: self.public(),
        }
    }
    fn raw_sign(&self, message: &[u8]) -> Vec<u8> {
        match &self.pair {
            Pair::Es256(pair) => pair
                .sign(&SystemRandom::new(), message)
                .unwrap()
                .as_ref()
                .to_vec(),
            Pair::Ed25519(pair) => pair.sign(message).as_ref().to_vec(),
        }
    }
    fn next(&self) -> u32 {
        if self.counter {
            self.count.fetch_add(1, Ordering::SeqCst) + 1
        } else {
            0
        }
    }
    /// The counter the next signature reports again (a copied key).
    pub fn rewind(&self, by: u32) {
        self.count.fetch_sub(by, Ordering::SeqCst);
    }
    /// A good assertion for `purpose` over `subject` at `site`.
    pub fn sign(&self, site: &Site, purpose: Purpose, subject: &[u8; 32]) -> KeySignature {
        let count = self.next();
        self.sign_with(
            &site.hostname,
            &site.origin,
            "webauthn.get",
            &challenge(purpose, subject),
            GOOD_FLAGS,
            count,
        )
    }
    /// An assertion with every part chosen, for hostile cases.
    pub fn sign_with(
        &self,
        rp_id: &str,
        origin: &str,
        kind: &str,
        challenge: &[u8; 32],
        flags: u8,
        count: u32,
    ) -> KeySignature {
        let client = serde_json::to_vec(&serde_json::json!({
            "type": kind, "challenge": encode(challenge), "origin": origin, "crossOrigin": false
        }))
        .unwrap();
        let mut data = Sha256::digest(rp_id.as_bytes()).to_vec();
        data.push(flags);
        data.extend_from_slice(&count.to_be_bytes());
        let mut message = data.clone();
        message.extend_from_slice(&Sha256::digest(&client));
        KeySignature {
            credential: self.credential(),
            authenticator_data: encode(&data),
            client_data: encode(&client),
            signature: encode(&self.raw_sign(&message)),
        }
    }
    /// A registration for `challenge` at `site`: (attestation object, client data JSON).
    pub fn register(&self, site: &Site, challenge: &[u8; 32], packed: bool) -> (Vec<u8>, Vec<u8>) {
        self.register_with(site, challenge, packed, 0x45, &[])
    }
    /// A registration with chosen flags and bytes after the key, for hostile cases.
    pub fn register_with(
        &self,
        site: &Site,
        challenge: &[u8; 32],
        packed: bool,
        flags: u8,
        after_key: &[u8],
    ) -> (Vec<u8>, Vec<u8>) {
        let client = serde_json::to_vec(&serde_json::json!({
            "type": "webauthn.create", "challenge": encode(challenge), "origin": site.origin
        }))
        .unwrap();
        let mut data = site.rp_id_hash().to_vec();
        data.push(flags);
        data.extend_from_slice(&0_u32.to_be_bytes());
        data.extend_from_slice(&[7; 16]);
        data.extend_from_slice(&u16::try_from(self.id.len()).unwrap().to_be_bytes());
        data.extend_from_slice(&self.id);
        data.extend(self.cose());
        data.extend_from_slice(after_key);
        let statement = if packed {
            let mut message = data.clone();
            message.extend_from_slice(&Sha256::digest(&client));
            let alg = self.public().algorithm();
            cbor::map(vec![
                (cbor::text("alg"), cbor::int(alg)),
                (cbor::text("sig"), cbor::bytes(&self.raw_sign(&message))),
            ])
        } else {
            cbor::map(vec![])
        };
        let object = cbor::map(vec![
            (
                cbor::text("fmt"),
                cbor::text(if packed { "packed" } else { "none" }),
            ),
            (cbor::text("attStmt"), statement),
            (cbor::text("authData"), cbor::bytes(&data)),
        ]);
        (object, client)
    }
    /// The key's COSE form.
    pub fn cose(&self) -> Vec<u8> {
        match &self.pair {
            Pair::Es256(pair) => {
                let point = pair.public_key().as_ref();
                cbor::map(vec![
                    (cbor::int(1), cbor::int(2)),
                    (cbor::int(3), cbor::int(-7)),
                    (cbor::int(-1), cbor::int(1)),
                    (cbor::int(-2), cbor::bytes(&point[1..33])),
                    (cbor::int(-3), cbor::bytes(&point[33..65])),
                ])
            }
            Pair::Ed25519(pair) => cbor::map(vec![
                (cbor::int(1), cbor::int(1)),
                (cbor::int(3), cbor::int(-8)),
                (cbor::int(-1), cbor::int(6)),
                (cbor::int(-2), cbor::bytes(pair.public_key().as_ref())),
            ]),
        }
    }
}

/// `policy` signed by each of `keys`.
pub fn sign_policy(policy: ApprovalPolicy, keys: &[&SoftKey]) -> SignedPolicy {
    let digest = policy.digest().unwrap();
    let signatures = keys
        .iter()
        .map(|k| k.sign(&policy.site, Purpose::Policy, &digest))
        .collect();
    SignedPolicy {
        policy,
        signatures,
        recovery: None,
    }
}

/// The front door's countersignature (hex) by `pair` for `purpose` over `subject`.
pub fn countersign(pair: &Ed25519KeyPair, purpose: Purpose, subject: &[u8; 32]) -> String {
    kyubi_fs::hex::encode(pair.sign(&challenge(purpose, subject)).as_ref())
}

/// A tiny CBOR writer for building test inputs.
pub mod cbor {
    fn head(major: u8, n: u64) -> Vec<u8> {
        let m = major << 5;
        match n {
            0..=23 => vec![m | u8::try_from(n).unwrap()],
            24..=0xff => vec![m | 24, u8::try_from(n).unwrap()],
            0x100..=0xffff => {
                let mut v = vec![m | 25];
                v.extend_from_slice(&u16::try_from(n).unwrap().to_be_bytes());
                v
            }
            0x1_0000..=0xffff_ffff => {
                let mut v = vec![m | 26];
                v.extend_from_slice(&u32::try_from(n).unwrap().to_be_bytes());
                v
            }
            _ => {
                let mut v = vec![m | 27];
                v.extend_from_slice(&n.to_be_bytes());
                v
            }
        }
    }
    pub fn int(n: i128) -> Vec<u8> {
        if n >= 0 {
            head(0, u64::try_from(n).unwrap())
        } else {
            head(1, u64::try_from(-1 - n).unwrap())
        }
    }
    pub fn bytes(b: &[u8]) -> Vec<u8> {
        let mut v = head(2, b.len() as u64);
        v.extend_from_slice(b);
        v
    }
    pub fn text(t: &str) -> Vec<u8> {
        let mut v = head(3, t.len() as u64);
        v.extend_from_slice(t.as_bytes());
        v
    }
    pub fn array(items: Vec<Vec<u8>>) -> Vec<u8> {
        let mut v = head(4, items.len() as u64);
        for item in items {
            v.extend(item);
        }
        v
    }
    pub fn map(pairs: Vec<(Vec<u8>, Vec<u8>)>) -> Vec<u8> {
        let mut v = head(5, pairs.len() as u64);
        for (k, val) in pairs {
            v.extend(k);
            v.extend(val);
        }
        v
    }
    /// A raw header, for lying about lengths.
    pub fn raw_head(major: u8, n: u64) -> Vec<u8> {
        head(major, n)
    }
}
