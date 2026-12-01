//! List shape comes from the package, never help text or samples.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::connection_setup::SetupField;

fn field(element: &str, unique: bool, default: &str) -> SetupField {
    serde_json::from_value(serde_json::json!({
        "id":"renamed", "label":"Messwerte", "help":"Une valeur par ligne", "required":true,
        "max_bytes":256, "kind":{"type":"list","element":element,"unique":unique},
        "default":default,
    }))
    .unwrap()
}

#[test]
fn empty_string_and_object_lists_are_explicit_even_with_localized_prose() {
    for element in ["string", "object"] {
        let declared = field(element, false, "[]");
        declared.validate_declaration().unwrap();
        declared.validate_value("[]").unwrap();
        assert!(declared.constraints().contains("256"));
    }
    field("string", true, "[]")
        .validate_value("[\r\n\"a\",\r\n\"b\"\r\n]")
        .unwrap();
    field("object", false, "[]")
        .validate_value(r#"[{"every_ms":100,"points":["A"]}]"#)
        .unwrap();
}

#[test]
fn mixed_shapes_controls_duplicates_and_oversize_refuse_without_echoing_values() {
    let strings = field("string", true, "[]");
    for value in [
        r#"["a",{}]"#,
        r#"["a",1]"#,
        "[null]",
        "[true]",
        "[[1]]",
        "{\"a\":1}",
        r#"["a","a"]"#,
        r#"["a\nb"]"#,
    ] {
        let why = strings.validate_value(value).unwrap_err();
        assert!(!why.contains(value));
    }
    assert!(
        strings
            .validate_value(&format!("[\"{}\"]", "x".repeat(256)))
            .is_err()
    );
    let objects = field("object", true, "[]");
    for value in [
        r#"[{"a":1},"text"]"#,
        "[null]",
        "[[1]]",
        "[false]",
        r#"[{"a":1},{"a":1}]"#,
    ] {
        assert!(objects.validate_value(value).is_err());
    }
    field("string", false, "[]")
        .validate_value(r#"["a","a"]"#)
        .unwrap();
    assert!(
        field("string", true, r#"[{"a":1}]"#)
            .validate_declaration()
            .is_err()
    );
    assert!(
        field("object", true, r#"["a"]"#)
            .validate_declaration()
            .is_err()
    );
}
