//! The same declaration rules govern file preflight and the shared terminal form.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::connection_setup::*;
use kyubi_config::setup::*;
use std::num::NonZeroUsize;
fn limit() -> NonZeroUsize {
    kyubi_config::bootstrap_policy()
        .unwrap()
        .runtime
        .runtime_input_max_bytes
}
const PLC: &str = include_str!("../fixtures/setup-plc.toml");
const BUSINESS: &str = include_str!("../fixtures/setup-business.toml");

#[test]
fn candidates_survive_checkout_line_endings_without_accepting_metadata_changes() {
    use sha2::{Digest, Sha256};

    for (source, required, value) in [
        (PLC, "connection", "line-a"),
        (BUSINESS, "tenant", "plant-a"),
    ] {
        let model: SetupDeclaration = toml::from_str(source).unwrap();
        for json in [false, true] {
            let lf = if json {
                serde_json::to_string_pretty(&model).unwrap()
            } else {
                source.replace("\r\n", "\n")
            };
            let crlf = lf.replace('\n', "\r\n");
            let parse = |bytes: &[u8]| {
                if json {
                    declaration_json(bytes, limit())
                } else {
                    declaration_toml(bytes, limit())
                }
            };
            let declarations = [
                parse(lf.as_bytes()).unwrap(),
                parse(crlf.as_bytes()).unwrap(),
            ];
            let mut document = DraftDocument::new(&declarations[0]).unwrap();
            document.draft.values.insert(required.into(), value.into());
            let encoded = document.encode(limit()).unwrap();
            for original in [&lf, &crlf] {
                let mut hash = Sha256::new();
                hash.update(b"kyubi/setup-declaration/v1\0");
                hash.update(original.as_bytes());
                let raw = kyubi_core::Hash32::from_bytes(hash.finalize().into()).to_string();
                let current = declarations[0].digest().to_string();
                // A digest over un-normalized line endings is an old development binding: refused.
                if raw != current {
                    let old = encoded.replace(&current, &raw);
                    for declaration in &declarations {
                        assert!(
                            DraftDocument::parse(old.as_bytes(), declaration, limit()).is_err()
                        );
                    }
                }
                let candidate = encoded.clone();
                for declaration in &declarations {
                    assert_eq!(
                        DraftDocument::parse(candidate.as_bytes(), declaration, limit())
                            .unwrap()
                            .draft,
                        document.draft
                    );
                    let registry = DeclarationRegistry::new([declaration.clone()]).unwrap();
                    assert_eq!(
                        registry.parse_draft(candidate.as_bytes(), limit()).unwrap(),
                        document.draft
                    );
                }
                let changed = if json {
                    lf.replace("declaration fixture", "changed declaration fixture")
                } else {
                    format!("{lf}\n# actual metadata revision\n")
                };
                assert_ne!(changed, lf);
                assert!(
                    DraftDocument::parse(
                        candidate.as_bytes(),
                        &parse(changed.as_bytes()).unwrap(),
                        limit()
                    )
                    .is_err()
                );
            }
            assert_eq!(
                declaration_digest(lf.as_bytes()),
                declaration_digest(crlf.as_bytes())
            );
        }
    }
}

#[test]
fn independent_metadata_shapes_share_defaults_validation_and_file_roundtrip() {
    for (source, required, value) in [
        (PLC, "connection", "line-a"),
        (BUSINESS, "tenant", "plant-a"),
    ] {
        let declaration = declaration_toml(source.as_bytes(), limit()).unwrap();
        let mut document = DraftDocument::new(&declaration).unwrap();
        assert!(
            declaration
                .adapter()
                .validate_draft_details(&document.draft)
                .is_err()
        );
        document.draft.values.insert(required.into(), value.into());
        let encoded = document.encode(limit()).unwrap();
        let parsed = DraftDocument::parse(encoded.as_bytes(), &declaration, limit()).unwrap();
        assert_eq!(parsed.draft, document.draft);
        let mut missing = document.clone();
        missing.draft.values.remove(required);
        assert!(
            DraftDocument::parse(
                missing.encode(limit()).unwrap().as_bytes(),
                &declaration,
                limit()
            )
            .is_err()
        );
        let mut unknown = document.clone();
        unknown
            .draft
            .values
            .insert("unknown".into(), "ignored?".into());
        assert!(
            DraftDocument::parse(
                unknown.encode(limit()).unwrap().as_bytes(),
                &declaration,
                limit()
            )
            .is_err()
        );
        let changed = declaration_toml(
            format!("{source}\n# new descriptor bytes\n").as_bytes(),
            limit(),
        )
        .unwrap();
        assert!(DraftDocument::parse(encoded.as_bytes(), &changed, limit()).is_err());
    }
}
#[test]
fn types_ranges_references_and_redacted_errors_are_shared() {
    let declaration = declaration_toml(PLC.as_bytes(), limit()).unwrap();
    let adapter = declaration.adapter();
    let mut draft = adapter.initial_draft().unwrap();
    draft.values.insert("connection".into(), "line-a".into());
    assert_eq!(draft.values["poll_ms"], "250");
    assert_eq!(draft.values["enabled"], "true");
    for (name, bad) in [
        ("poll_ms", "9"),
        ("poll_ms", "60001"),
        ("poll_ms", "-1"),
        ("poll_ms", "NaN"),
        ("enabled", "yes"),
        ("mode", "invented"),
        ("credential", "secret-password-marker"),
    ] {
        let mut invalid = draft.clone();
        invalid.values.insert(name.into(), bad.into());
        let error = adapter.validate_draft_details(&invalid).unwrap_err();
        assert!(!error.to_string().contains(bad));
        assert!(!format!("{invalid:?}").contains(bad));
    }
    for reference in [
        "env:KYUBI_TOKEN",
        "vault:plant/credential",
        "file:/protected/credential",
    ] {
        draft.values.insert("credential".into(), reference.into());
        adapter.validate_draft_details(&draft).unwrap();
    }
    let declaration = declaration_toml(BUSINESS.as_bytes(), limit()).unwrap();
    let mut draft = declaration.adapter().initial_draft().unwrap();
    draft.values.insert("tenant".into(), "plant".into());
    for bad in ["NaN", "inf", "-inf", "0", "1.001"] {
        draft.values.insert("ratio".into(), bad.into());
        assert!(
            declaration
                .adapter()
                .validate_draft_details(&draft)
                .is_err()
        );
    }
}
#[test]
fn malformed_descriptors_and_unsafe_defaults_never_receive_replacements() {
    for bad in [
        PLC.replace("format_version = 1", "format_version = 2"),
        PLC.replace("default = \"250\"", "default = \"9\""),
        PLC.replace("min = 10, max = 60000", "min = 60001, max = 10"),
        PLC.replace("value = \"stream\"", "value = \"batch\""),
        PLC.replace("id = \"poll_ms\"", "id = \"connection\""),
        PLC.replace("type = \"unsigned\"", "type = \"executable\""),
        PLC.replace("max_bytes = 20", "max_bytes = 0"),
    ] {
        assert!(declaration_toml(bad.as_bytes(), limit()).is_err());
    }
    assert_eq!(
        declaration_toml(PLC.as_bytes(), NonZeroUsize::new(1).unwrap()).unwrap_err(),
        SetupDocumentError::Budget
    );
    let model: SetupDeclaration = toml::from_str(PLC).unwrap();
    let json = serde_json::to_string(&model).unwrap();
    let from_json = declaration_json(json.as_bytes(), limit()).unwrap();
    assert_eq!(from_json.adapter().id, model.adapter.id);
    let duplicate = json.replace(
        "\"format_version\":1",
        "\"format_version\":1,\"format_version\":1",
    );
    assert!(declaration_json(duplicate.as_bytes(), limit()).is_err());
    let duplicate = json.replace("\"min\":10", "\"min\":10,\"min\":10");
    assert_ne!(duplicate, json);
    assert!(declaration_json(duplicate.as_bytes(), limit()).is_err());
}

#[test]
fn registry_rejects_duplicate_implementations_and_unknown_or_changed_candidates() {
    let plc = declaration_toml(PLC.as_bytes(), limit()).unwrap();
    assert!(DeclarationRegistry::new([plc.clone(), plc.clone()]).is_err());
    let business = declaration_toml(BUSINESS.as_bytes(), limit()).unwrap();
    let registry = DeclarationRegistry::new([plc.clone(), business]).unwrap();
    assert_eq!(registry.adapters().len(), 2);
    let mut document = DraftDocument::new(&plc).unwrap();
    document
        .draft
        .values
        .insert("connection".into(), "line-a".into());
    let encoded = document.encode(limit()).unwrap();
    assert_eq!(
        registry.parse_draft(encoded.as_bytes(), limit()).unwrap(),
        document.draft
    );
    let empty = DeclarationRegistry::new([]).unwrap();
    assert!(empty.parse_draft(encoded.as_bytes(), limit()).is_err());
    let mut changed = document.clone();
    changed.draft.adapter = "unknown".into();
    assert!(
        registry
            .parse_draft(changed.encode(limit()).unwrap().as_bytes(), limit())
            .is_err()
    );
    let oversized = PLC.replace("max_bytes = 128", "max_bytes = 999999999");
    assert!(declaration_toml(oversized.as_bytes(), limit()).is_err());
}

#[test]
fn endpoint_fields_do_not_accept_inline_credentials_or_secret_query_strings() {
    let mut model: SetupDeclaration = toml::from_str(PLC).unwrap();
    model.adapter.fields[0].kind = SetupValueKind::Endpoint;
    let adapter = &model.adapter;
    let mut draft = adapter.initial_draft().unwrap();
    for endpoint in [
        "fixture.tcp://127.0.0.1:4840/path",
        "https://example.invalid/api",
        "fixture+tls://[::1]:8883",
    ] {
        draft.values.insert("connection".into(), endpoint.into());
        adapter.validate_draft_details(&draft).unwrap();
    }
    for bad in [
        "https://user:secret-marker@example.invalid",
        "https://example.invalid?token=secret-marker",
        "relative/path",
    ] {
        draft.values.insert("connection".into(), bad.into());
        let error = adapter.validate_draft_details(&draft).unwrap_err();
        assert!(!error.to_string().contains("secret-marker"));
    }
}

#[test]
fn old_draft_files_keep_their_bytes_without_a_workspace_binding() {
    let declaration = declaration_toml(PLC.as_bytes(), limit()).unwrap();
    let document = DraftDocument::new(&declaration).unwrap();
    let encoded = document.encode(limit()).unwrap();
    assert!(!encoded.contains("expected_revision"));
    let mut bound = document;
    bound.expected_revision = Some("reviewed-workspace".into());
    assert!(bound.encode(limit()).unwrap().contains("expected_revision"));
}
