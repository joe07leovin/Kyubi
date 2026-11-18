//! Public request proof and issuance policy, using the shared identity implementation.

use kyubi_security::issue::{Identity, KeyUsages, Request};
use std::time::{Duration, UNIX_EPOCH};
fn request(ca: bool) -> Request<'static> {
    Request {
        subject: "CN=fixture",
        not_before: UNIX_EPOCH + Duration::from_secs(1_577_836_800),
        not_after: UNIX_EPOCH + Duration::from_secs(1_893_456_000),
        serial: 0,
        ca,
        key_usage: if ca {
            KeyUsages::KeyCertSign.into()
        } else {
            KeyUsages::DigitalSignature.into()
        },
        extended: &[],
        dns: &[],
        ips: &[],
        uris: &[],
    }
}
#[test]
fn csr_proof_key_match_issuer_lifetime_and_secret_debug_are_enforced() {
    let authority = Identity::issue(&request(true), 2048, None).unwrap();
    let box_identity = Identity::issue(&request(false), 2048, None).unwrap();
    let csr = box_identity.request_der().unwrap();
    Identity::verify_request(&csr, 2048).unwrap();
    assert!(Identity::verify_request(&csr, 4096).is_err());
    let mut changed = csr.clone();
    *changed.last_mut().unwrap() ^= 1;
    assert!(Identity::verify_request(&changed, 2048).is_err());
    assert!(Identity::verify_request(&csr[..csr.len() - 1], 2048).is_err());
    let mut leaf = request(false);
    leaf.subject = "CN=approved-box";
    leaf.extended = &["1.3.6.1.5.5.7.3.2"];
    let certificate = authority.sign_request(&csr, &leaf, 2048).unwrap();
    let pem = Identity::certificate_to_pem(&certificate).unwrap();
    let key = box_identity.private_key_pem().unwrap();
    let accepted = Identity::from_pem(pem.as_bytes(), &key).unwrap();
    assert_eq!(accepted.certificate_der(), certificate);
    assert!(Identity::from_pem(pem.as_bytes(), &authority.private_key_pem().unwrap()).is_err());
    assert!(box_identity.sign_request(&csr, &leaf, 2048).is_err());
    leaf.not_after += Duration::from_secs(1);
    assert!(authority.sign_request(&csr, &leaf, 2048).is_err());
    let debug = format!("{accepted:?}");
    assert!(debug.contains("[redacted]"));
    assert!(!debug.contains("PRIVATE KEY"));
    assert!(!debug.contains(key.lines().nth(1).unwrap()));
}
