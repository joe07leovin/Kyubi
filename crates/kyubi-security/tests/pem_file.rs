//! An uploaded PEM file is read for a person: whom its certificate names and until when.
use kyubi_security::issue::{Identity, KeyUsages, Request};
use kyubi_security::pem_file::{PemFile, read};
use std::time::{Duration, UNIX_EPOCH};

#[test]
fn an_uploaded_certificate_says_whom_it_names_and_until_when() {
    let not_after = 1_893_456_000;
    let identity = Identity::issue(
        &Request {
            subject: "CN=broker.example",
            not_before: UNIX_EPOCH + Duration::from_secs(1_577_836_800),
            not_after: UNIX_EPOCH + Duration::from_secs(not_after),
            serial: 0,
            ca: true,
            key_usage: KeyUsages::KeyCertSign.into(),
            extended: &[],
            dns: &[],
            ips: &[],
            uris: &[],
        },
        2048,
        None,
    )
    .unwrap();
    let pem = identity.certificate_pem().unwrap();
    let PemFile::Certificate {
        subject,
        not_after_ms,
    } = read(&pem).unwrap()
    else {
        panic!("not read as a certificate");
    };
    assert_eq!(subject, "CN=broker.example");
    assert_eq!(not_after_ms, i64::try_from(not_after).unwrap() * 1000);
}
