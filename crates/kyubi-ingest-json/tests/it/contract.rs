//! Wire conformance and rejection tests.
#![allow(clippy::unwrap_used)]
use kyubi_ingest_json::{Error, decode};
fn fixture() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../../../fixtures/business/submission-v1.json"
    ))
    .unwrap()
}
fn bytes(value: &serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}
#[test]
fn independent_known_answers_and_exact_bytes() {
    let submission = decode(&bytes(&fixture())).unwrap();
    let expected: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../fixtures/business/known-answer-v1.json"
    ))
    .unwrap();
    assert_eq!(
        submission.identity.digest().to_string(),
        expected["identity_digest"]
    );
    assert_eq!(
        submission.content_digest.to_string(),
        expected["content_digest"]
    );
    assert_eq!(submission.payload, br#"{"id":"WO-1042","status":"Open"}"#);
    let mut changed = fixture();
    changed["config_digest"] = "11".repeat(32).into();
    changed["source_updated_at_ms"] = 42.into();
    let changed = decode(&bytes(&changed)).unwrap();
    assert_eq!(submission.identity.digest(), changed.identity.digest());
    assert_eq!(submission.content_digest, changed.content_digest);
}
#[test]
fn malformed_conflicting_and_ambiguous_inputs_are_rejected() {
    let mut w = fixture();
    w["unexpected"] = true.into();
    assert!(matches!(decode(&bytes(&w)), Err(Error::Json)));
    let mut w = fixture();
    w["version"] = 2.into();
    assert!(matches!(decode(&bytes(&w)), Err(Error::Vocabulary)));
    let mut w = fixture();
    w["content_digest"] = "00".repeat(32).into();
    assert!(matches!(decode(&bytes(&w)), Err(Error::DigestMismatch)));
    let mut w = fixture();
    w["payload_hex"] = "FF".into();
    assert!(matches!(decode(&bytes(&w)), Err(Error::Hex)));
    let mut w = fixture();
    w["revision"] = serde_json::json!({"strategy":"content_sha256","value":"00".repeat(32)});
    assert!(matches!(decode(&bytes(&w)), Err(Error::RevisionMismatch)));
    let mut w = fixture();
    w["scope"] = "".into();
    assert!(matches!(decode(&bytes(&w)), Err(Error::Domain(_))));
    assert!(matches!(
        decode(&vec![b' '; kyubi_ingest_json::MAX_BODY_BYTES + 1]),
        Err(Error::BodyTooLarge)
    ));
    let duplicate = bytes(&fixture());
    let text = String::from_utf8(duplicate)
        .unwrap()
        .replacen("{", "{\"version\":1,", 1);
    assert!(matches!(decode(text.as_bytes()), Err(Error::Json)));
}
