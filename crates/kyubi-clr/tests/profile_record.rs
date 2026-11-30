//! The sealed write profile (record kind 42, ADR 0002 amendment 17): its known-answer bytes
//! match the independent Python reference (tools/kat/kat.py), a profile at the size limit seals,
//! and a forged or oversized record is refused.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]
use kyubi_clr::profile_record::FormatProfile;
use kyubi_core::{Chain, EdgeId, Encoder, Envelope, Hash32, LogId, LogKind, Record};
use sha2::{Digest, Sha256};

fn root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn limits() -> kyubi_clr::output::OutputLimits {
    kyubi_clr::writer::shipped_limits().unwrap()
}

/// A record of `canonical` as sealed: its digest computed from it.
fn record(cite: &str, canonical: Vec<u8>) -> FormatProfile {
    FormatProfile {
        cite: cite.into(),
        digest: Hash32::from_bytes(Sha256::digest(&canonical).into()),
        canonical,
    }
}

fn fixture(name: &str) -> String {
    let fixtures =
        std::fs::read_to_string(root().join("crates/kyubi-core/tests/fixtures/kat-v1.txt"))
            .unwrap();
    fixtures
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{name} ")))
        .unwrap_or_else(|| panic!("no {name} in kat-v1.txt"))
        .to_owned()
}

fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect()
}

/// ADR 0002 amendment 17: one `FormatProfile` on its own chain in the definitions log hashes and
/// stores exactly as the independent reference computes it, and reads back as itself.
#[test]
fn a_format_profile_matches_independent_python() {
    let value = record("kat-json@1", br#"{"id":"kat-json","version":1}"#.to_vec());
    let mut chain = Chain::new(LogId {
        edge: EdgeId::new("pbg-salts-edge01").unwrap(),
        kind: LogKind::Definitions,
    });
    let envelope = chain.append(Record::of(&value).unwrap()).unwrap();
    assert_eq!(envelope.hash().to_string(), fixture("format_env1"));
    let stored = hex(&fixture("format_stored1"));
    assert_eq!(envelope.to_bytes(), stored);
    let back = Envelope::decode(&stored).unwrap();
    assert_eq!(back, envelope);
    assert_eq!(
        back.record().open::<FormatProfile>().unwrap().unwrap(),
        value
    );
}

/// A profile document at the size limit loads and seals; a canonical form at its own limit seals,
/// one byte over is refused before it is sealed.
#[test]
fn a_profile_at_the_size_limit_seals() {
    let limits = limits();
    let text = kyubi_clr::writer::shipped_profile("readable-json").unwrap();
    // Padded to exactly the document limit with a comment (no part of what the profile means).
    let pad = limits.max_profile_bytes - text.len() - 2;
    let padded = format!("{text}\n#{}", "x".repeat(pad));
    assert_eq!(padded.len(), limits.max_profile_bytes);
    let formats = kyubi_clr::writer::shipped_formats().unwrap();
    let compiled = formats.load(padded.as_bytes()).unwrap();
    let sealed = Record::of(&compiled.record()).unwrap();
    assert_eq!(
        sealed
            .open::<FormatProfile>()
            .unwrap()
            .unwrap()
            .digest_hex(),
        compiled.digest()
    );
    assert!(formats.load(format!("{padded}x").as_bytes()).is_err());
    // The canonical form at its own limit.
    let open = r#"{"id":"big","version":1,"pad":""#;
    let fill = limits.max_canonical_bytes - open.len() - 2;
    let at_limit = format!("{open}{}\"}}", "a".repeat(fill)).into_bytes();
    assert_eq!(at_limit.len(), limits.max_canonical_bytes);
    let at = record("big@1", at_limit.clone());
    let sealed = Record::of(&at).unwrap();
    assert_eq!(sealed.open::<FormatProfile>().unwrap().unwrap(), at);
    let mut over = at_limit;
    over.insert(over.len() - 2, b'a');
    assert!(Record::of(&record("big@1", over)).is_err());
}

/// A forged record (its digest, its cite or its form not holding) and one whose stated form is
/// over the limit are refused when read, never trusted; the oversized one before its bytes are
/// read.
#[test]
fn a_forged_or_oversized_profile_record_is_refused() {
    let limit = limits().max_canonical_bytes;
    let body = |cite: &str, digest: Hash32, stated: u64, form: &[u8]| {
        let mut enc = Encoder::default();
        // The kind as its code (config/kinds.toml), then the body.
        enc.u8(42);
        enc.text(cite).hash(&digest).u64(stated).raw(form);
        enc.into_bytes()
    };
    let form = br#"{"id":"kat-json","version":1}"#;
    let digest = Hash32::from_bytes(Sha256::digest(form).into());
    let opened = |bytes: Vec<u8>| {
        Record::from_bytes(&bytes)
            .unwrap()
            .open::<FormatProfile>()
            .unwrap()
    };
    // As sealed: read back.
    assert!(opened(body("kat-json@1", digest, form.len() as u64, form)).is_ok());
    // Another digest, another cite, another form under the same digest: refused by the owner.
    for forged in [
        body(
            "kat-json@1",
            Hash32::from_bytes([9; 32]),
            form.len() as u64,
            form,
        ),
        body("kat-json@2", digest, form.len() as u64, form),
        body("kat-json@1", digest, 2, b"{}"),
    ] {
        let refused = opened(forged).unwrap_err().to_string();
        assert!(!refused.is_empty());
    }
    // A form stated over the limit: refused by its length alone (the bytes are not there).
    let oversized = body("kat-json@1", digest, limit as u64 + 1, b"");
    assert!(matches!(
        opened(oversized),
        Err(kyubi_core::DecodeError::Oversized { .. })
    ));
}
