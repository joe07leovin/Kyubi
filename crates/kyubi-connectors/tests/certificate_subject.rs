//! Disposable identity-only regressions; no network or production trust changes.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_connectors::opcua::{
    CertificateSubject, OpcUaCertificateProfile, OpcUaDevice, SetupOptions,
    create_client_certificate,
};
use kyubi_core::EdgeId;
use kyubi_security::{Action, CertificateProfile, Context, Limits, Preparation};
use std::{
    collections::BTreeMap,
    num::{NonZeroU32, NonZeroUsize},
};
use x509_cert::{Certificate, der::Decode};

fn requested() -> BTreeMap<String, String> {
    [
        ("common_name", "Plant collector"),
        ("organization", "Example, CN=not-another-attribute"),
        ("organizational_unit", "Floor + quality"),
        ("country", "US"),
        ("state", "Ohio"),
    ]
    .into_iter()
    .map(|(key, value)| (format!("certificate_subject_{key}"), value.into()))
    .collect()
}
#[test]
fn declared_file_values_reach_der_without_subject_injection_and_existing_material_is_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let edge = EdgeId::new("subject-check").unwrap();
    let original = OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840")
        .secured_strongest(true, dir.path())
        .build()
        .unwrap();
    assert_eq!(original.certificate_subject, CertificateSubject::default());
    create_client_certificate(&original, &edge, 7, false).unwrap();
    let cert_before = std::fs::read(dir.path().join("own/cert.der")).unwrap();
    let key = dir.path().join("private/private.pem");
    let key_before = std::fs::read(&key).unwrap();
    let options = SetupOptions::from_settings(&requested()).unwrap();
    assert!(
        options
            .tuning
            .summary()
            .contains("Example, CN=not-another-attribute")
    );
    let encoded = toml::to_string(&options.tuning).unwrap();
    let restored: kyubi_connectors::opcua::SetupTuning = toml::from_str(&encoded).unwrap();
    let next = restored
        .apply(
            OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840")
                .secured_strongest(true, dir.path()),
        )
        .build()
        .unwrap();
    assert!(create_client_certificate(&next, &edge, 7, false).is_err());
    assert_eq!(
        std::fs::read(dir.path().join("own/cert.der")).unwrap(),
        cert_before
    );
    assert_eq!(std::fs::read(&key).unwrap(), key_before);
    create_client_certificate(&next, &edge, 7, true).unwrap();
    let parsed =
        Certificate::from_der(&std::fs::read(dir.path().join("own/cert.der")).unwrap()).unwrap();
    let attributes: Vec<_> = parsed
        .tbs_certificate
        .subject
        .0
        .iter()
        .flat_map(|rdn| rdn.0.iter())
        .collect();
    assert_eq!(
        attributes.len(),
        5,
        "punctuation must not add DN attributes"
    );
    for (oid, value) in [
        ("2.5.4.3", "Plant collector"),
        ("2.5.4.10", "Example, CN=not-another-attribute"),
        ("2.5.4.11", "Floor + quality"),
        ("2.5.4.6", "US"),
        ("2.5.4.8", "Ohio"),
    ] {
        let found: Vec<_> = attributes
            .iter()
            .filter(|attribute| attribute.oid.to_string() == oid)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].value.value(), value.as_bytes());
    }
}
#[test]
fn changed_subject_refuses_a_previous_shared_identity_review_before_any_pki_effect() {
    let dir = tempfile::tempdir().unwrap();
    let pki = dir.path().join("pki");
    let edge = EdgeId::new("subject-check").unwrap();
    let device = OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840")
        .secured_strongest(true, &pki)
        .build()
        .unwrap();
    let first = OpcUaCertificateProfile::new(device.clone(), edge.clone()).unwrap();
    let preparation = Preparation {
        context: Context {
            adapter: "fixture".into(),
            connection: "fixture".into(),
            endpoint: device.endpoint.as_str().into(),
            config_digest: "unchanged-host-config".into(),
            actor: "test".into(),
            now_ms: 0,
        },
        limits: Limits {
            certificate_bytes: NonZeroUsize::new(65536).unwrap(),
            validity_days: NonZeroU32::new(7).unwrap(),
        },
        receipts: dir.path().join("receipts"),
    };
    let review = preparation
        .review(&first, Action::ClientIdentity, None)
        .unwrap();
    let options = SetupOptions::from_settings(&requested()).unwrap();
    let changed = options
        .apply(
            OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840")
                .secured_strongest(true, &pki),
        )
        .build()
        .unwrap();
    let changed = OpcUaCertificateProfile::new(changed, edge).unwrap();
    assert_ne!(first.binding(), changed.binding());
    assert!(matches!(
        preparation.execute(&changed, Action::ClientIdentity, &review.digest, None),
        Err(kyubi_security::Error::Stale)
    ));
    assert!(!pki.exists());
    assert!(!preparation.receipts.exists());
}
#[test]
fn invalid_subjects_fail_native_and_form_validation_without_echoing_values() {
    for (key, value) in [
        ("certificate_subject_country", "USA"),
        ("certificate_subject_country", "1!"),
        ("certificate_subject_common_name", "secret-marker\nCN=bad"),
        ("certificate_subject_organization", ""),
    ] {
        let mut values = requested();
        values.insert(key.into(), value.into());
        let error = SetupOptions::from_settings(&values)
            .err()
            .expect("invalid subject");
        assert!(!error.contains("secret-marker"));
    }
    let subject: CertificateSubject = toml::from_str("country = '1!' ").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let pki = dir.path().join("must-not-exist");
    assert!(
        OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840")
            .secured_strongest(true, &pki)
            .certificate_subject(subject)
            .build()
            .is_err()
    );
    assert!(!pki.exists());
}
