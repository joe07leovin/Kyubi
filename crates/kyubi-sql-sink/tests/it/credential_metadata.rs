//! Credential use is declared data, independent of setup field spelling.
#![allow(clippy::unwrap_used)]
use kyubi_credentials::CredentialPurpose;
use kyubi_sql_sink::Documents;

fn documents<'a>(setup: &'a str, credentials: &'a str) -> Documents<'a> {
    Documents {
        sql: None,
        setup,
        credentials,
        delivery: include_str!("../../../../connectors/native-postgres/delivery.toml"),
        versions: include_str!("../../../../connectors/native-postgres/versions.toml"),
        rating: include_str!("../../../../connectors/native-postgres/rating.toml"),
        namespace: "fixture",
        describes: false,
        writes_lines: true,
    }
}
fn declaration(name: &str, reference: bool) -> String {
    format!(
        r#"id="fixture"
label="Fixture"
description="Declared credentials"
actions=[]
[[fields]]
id="{name}"
label="Credential reference"
help="Reference only"
required=true
max_bytes=128
[fields.kind]
type="{}"
"#,
        if reference { "reference" } else { "text" }
    )
}
fn credentials(name: &str, purpose: &str, bytes: usize) -> String {
    format!(
        r#"[[credentials]]
field="{name}"
purpose="{purpose}"
value_max_bytes={bytes}
"#
    )
}

#[test]
fn renamed_fields_with_equivalent_declarations_produce_equivalent_purposes_and_limits() {
    for (purpose, expected) in [
        ("username", CredentialPurpose::Username),
        ("password", CredentialPurpose::Password),
        ("token", CredentialPurpose::Token),
    ] {
        for name in [
            "username",
            "token",
            "company_identity",
            "authorization_material",
        ] {
            let (setup, data) = (declaration(name, true), credentials(name, purpose, 257));
            let docs = documents(&setup, &data);
            let manifest = docs
                .manifest("fixture.bin".into(), "11".repeat(32), 1)
                .unwrap();
            assert_eq!(manifest.credentials.len(), 1);
            assert_eq!(manifest.credentials[0].field, name);
            assert_eq!(manifest.credentials[0].purpose, expected);
            assert_eq!(manifest.credentials[0].value_max_bytes.get(), 257);
            manifest.validate_credentials().unwrap();
        }
    }
}

#[test]
fn missing_duplicate_unknown_nonreference_zero_and_hostile_declarations_refuse() {
    let setup = declaration("login", true);
    for data in [
        "credentials=[]".to_owned(),
        credentials("missing", "token", 128),
        credentials("login", "unknown", 128),
        credentials("login", "token", 0),
        format!(
            "{}{}",
            credentials("login", "token", 128),
            credentials("login", "token", 128)
        ),
        format!(
            "{}unexpected='ignored?'\n",
            credentials("login", "token", 128)
        ),
    ] {
        assert!(documents(&setup, &data).credential_requirements().is_err());
    }
    assert!(
        documents(
            &declaration("login", false),
            &credentials("login", "token", 128)
        )
        .credential_requirements()
        .is_err()
    );
    let hostile = "credentials = 'fixture-secret-must-not-be-echoed'";
    let error = documents(&setup, hostile)
        .credential_requirements()
        .unwrap_err();
    assert!(!error.contains("fixture-secret-must-not-be-echoed"));
}

#[test]
fn explicit_empty_credentials_preserve_unauthenticated_declarations() {
    let setup = r#"id="fixture"
label="Fixture"
description="No authentication"
actions=[]
fields=[]
"#;
    assert!(
        documents(setup, "credentials=[]")
            .credential_requirements()
            .unwrap()
            .is_empty()
    );
}
