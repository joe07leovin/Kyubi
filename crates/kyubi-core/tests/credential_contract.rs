//! Credential declaration compatibility; no environment or secret provider I/O.
#![allow(clippy::unwrap_used)]
use kyubi_core::{adapter::AdapterManifest, adapter_source::SourceReply};

#[test]
fn credential_manifest_is_explicit_and_legacy_serialization_omits_new_fields() {
    let mut document = serde_json::json!({
        "format_version":1,"id":"fixture","version":"1.0.0","publisher":"fixture",
        "contract":"source-v1","protocols":["fixture"],"platforms":["portable"],"resources":"signals","capabilities":["read"],
        "setup":{"id":"fixture","label":"Fixture","description":"No device","fields":[],"actions":[]},
        "entry":{"kind":"runtime","runtime":"fixture","artifact":"fixture.py","arguments":[]},
        "files":[{"path":"fixture.py","sha256":"11".repeat(32),"bytes":1}]
    });
    let legacy: AdapterManifest = serde_json::from_value(document.clone()).unwrap();
    assert_eq!(serde_json::to_value(&legacy).unwrap(), document);
    legacy.validate_credentials().unwrap();
    document["format_version"] = 2.into();
    document["contract"] = "source-v2".into();
    assert!(
        serde_json::from_value::<AdapterManifest>(document.clone())
            .unwrap()
            .validate_credentials()
            .is_err()
    );
    document["setup"]["fields"] = serde_json::json!([{"id":"token","label":"Token","help":"Reference","required":true,"max_bytes":128,"kind":{"type":"reference"}}]);
    document["credentials"] =
        serde_json::json!([{"field":"token","purpose":"token","value_max_bytes":512}]);
    let valid: AdapterManifest = serde_json::from_value(document.clone()).unwrap();
    valid.validate_credentials().unwrap();
    document["credentials"][0]["field"] = "undeclared".into();
    assert!(
        serde_json::from_value::<AdapterManifest>(document.clone())
            .unwrap()
            .validate_credentials()
            .is_err()
    );
    document["credentials"][0]["field"] = "token".into();
    document["format_version"] = 1.into();
    assert!(
        serde_json::from_value::<AdapterManifest>(document)
            .unwrap()
            .validate_credentials()
            .is_err()
    );
    let wire = serde_json::json!({"version":1,"request_id":1,"result":{"kind":"described","id":"fixture","version":"1.0.0","capabilities":["read"],"protocols":[{"namespace":"fixture","code":4}]}});
    let reply: SourceReply = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(reply).unwrap(), wire);
}
