//! Contract tests are pure: no WAL, wall clock, evaluator or external service.
#![expect(clippy::expect_used, reason = "test fixtures identify their failure")]
use kyubi_core::rules::{Value, definition_hash};
use kyubi_rules_lang::{
    document::{Document, Kind, Limits},
    pack::Pack,
    site::Site,
};
fn limits() -> Limits {
    Limits {
        bytes: 65536,
        depth: 32,
    }
}
fn pack() -> Pack {
    Pack::parse(
        include_bytes!("../../../rules-packs/default/pack.json"),
        65536,
    )
    .expect("shipped pack")
}
fn rule() -> String {
    include_str!("fixtures/agitator.yaml").into()
}
#[test]
fn design_examples_schema_canonical_and_text_roundtrip() {
    let p = pack();
    for (kind,text) in [(Kind::Rule,rule()),(Kind::Binding,include_str!("fixtures/binding.yaml").into()),(Kind::Settings,"schema: kyubi.settings/v1\nthreshold: {value: '20 atm', effective_from: '2026-11-17T00:00:00Z'}\n".into())] {
        let doc=Document::parse(kind,&text,limits(),&p).expect("design example");
        let bytes=doc.canonical_yaml().expect("canonical");
        let view=doc.text_view().expect("text view");
        assert_eq!(Document::from_text(kind,&view,limits(),&p).expect("text parse").canonical_yaml().expect("canonical"),bytes);
        assert_eq!(Document::parse(kind,std::str::from_utf8(&bytes).expect("UTF8"),limits(),&p).expect("canonical parse").canonical_yaml().expect("canonical"),bytes);
    }
}
#[test]
fn defaults_and_added_optional_schema_keys_do_not_change_old_hashes() {
    let p = pack();
    let original = rule();
    let absent = original
        .replace("sort: \"reading\",", "")
        .replace("act: \"final\",", "");
    let a = Document::parse(Kind::Rule, &original, limits(), &p)
        .expect("rule")
        .canonical_yaml()
        .expect("canonical");
    let b = Document::parse(Kind::Rule, &absent, limits(), &p)
        .expect("rule")
        .canonical_yaml()
        .expect("canonical");
    assert_eq!(a, b);
    assert_eq!(definition_hash(&a), definition_hash(&b));
    assert!(!String::from_utf8(a).expect("UTF8").contains("carry_over"));
}
#[test]
fn hostile_yaml_unknown_keys_and_reserved_keys_are_refused() {
    let p = pack();
    let original = rule();
    for extra in [
        "\nunknown: true",
        "\ncarry_over: false",
        "\nextends: other",
        "\nabout: duplicate",
        "\nthing: &x [*x]",
        "\n<<: {}",
        "\nthing: !tag text",
    ] {
        assert!(
            Document::parse(Kind::Rule, &(original.clone() + extra), limits(), &p).is_err(),
            "accepted {extra}"
        );
    }
    for (old, new) in [
        ("kind: \"flag\"", "kind: \"value\""),
        ("unit: \"atm\"", "unit: \"not-a-unit\""),
        ("tick 1m", "calendar day"),
        ("position:line-1-console", "binding.audience"),
    ] {
        assert!(
            Document::parse(Kind::Rule, &original.replace(old, new), limits(), &p).is_err(),
            "accepted {new}"
        );
    }
    let err = Document::parse(
        Kind::Rule,
        &(original + "\ncarry_over: false"),
        limits(),
        &p,
    )
    .expect_err("reserved");
    assert!(err.to_string().contains("not in this version"));
}
#[test]
fn budgets_refuse_before_parsing_and_repeated_checks_do_not_accumulate() {
    let p = pack();
    let original = rule();
    assert!(
        Document::parse(
            Kind::Rule,
            &original,
            Limits {
                bytes: 1,
                depth: 32
            },
            &p
        )
        .is_err()
    );
    assert!(
        Document::parse(
            Kind::Rule,
            &format!("x: {}", "[".repeat(10000)),
            limits(),
            &p
        )
        .is_err()
    );
    for _ in 0..100 {
        Document::parse(Kind::Rule, &original, limits(), &p).expect("bounded independent check");
    }
}
#[test]
fn units_are_data_and_annotations_never_implicitly_convert() {
    let p = pack();
    for (code, u) in &p.units {
        assert_eq!(p.resolve(code).expect("unit").0, code);
        for alias in &u.aliases {
            assert_eq!(p.resolve(alias).expect("alias").0, code);
        }
    }
    assert_eq!(
        p.convert(1.0, "atm", "bar").expect("pressure").get(),
        1.01325
    );
    for (a, b) in [("bar", "Cel"), ("EUR", "USD")] {
        assert!(p.convert(1.0, a, b).is_err());
    }
    for bad in ["abc atm", "NaN atm", "inf atm", "2 unknown", "2", "2  atm"] {
        assert!(p.quantity(bad).is_err(), "{bad}");
    }
    assert!(matches!(
        p.quantity("9007199254740993 1").expect("exact count"),
        Value::Integer(9007199254740993, _)
    ));
    Pack::default().validate().expect("empty pack works");
    let sealed = p
        .revision(None, kyubi_core::Hash32::from_bytes([0; 32]))
        .expect("full replay payload");
    kyubi_core::rules::RulesRecord::RulesPackRevision(sealed)
        .validate()
        .expect("core contract");
}
#[test]
fn site_is_separate_and_folders_cannot_overlap() {
    let text = "site='plant-a'\nrules_log_dir='rules-wal'\ndefinitions_log_dir='definitions-wal'\nrules_pack_dir='rules-packs'\n";
    let base = std::path::Path::new("/site");
    let raw = std::path::Path::new("raw");
    Site::parse(text, base, raw, 1024).expect("separate commissioning");
    for bad in [
        text.replace("rules-wal", "raw/child"),
        text.replace("definitions-wal", "rules-wal"),
        text.replace("plant-a", &"a".repeat(33)),
        text.replace("rules-wal", "../raw"),
    ] {
        assert!(Site::parse(&bad, base, raw, 1024).is_err());
    }
}
#[test]
fn fallback_parser_is_deterministic_bounded_and_never_executes_functions() {
    use kyubi_rules_lang::expression::parse;
    let text = "held(within(speed, binding.speed_target, settings.tolerance) and not(temp < settings.min), 5m)";
    let expected = parse(text, 4096, 32).expect("design syntax");
    for _ in 0..1000 {
        assert_eq!(
            parse(text, 4096, 32).expect("deterministic parse"),
            expected
        );
    }
    for bad in ["a +", "a b", "mean(a,)", "held(a, 5m", "a = b", "a; run()"] {
        assert!(parse(bad, 4096, 32).is_err(), "{bad}");
    }
    assert!(parse(&"(".repeat(100), 4096, 16).is_err());
    assert!(parse(text, 1, 32).is_err());
}

#[test]
fn every_reserved_shape_validates_but_is_unavailable() {
    use serde_json::json;
    let p = pack();
    let original: serde_json::Value = serde_saphyr::from_str(&rule()).expect("example");
    let schema: serde_json::Value = serde_json::from_str(Kind::Rule.schema()).expect("schema");
    let validator = jsonschema::validator_for(&schema).expect("schema compiles");
    let cases = [
        ("/carry_over", json!(false)),
        ("/extends", json!("base")),
        ("/audience", json!("binding.console")),
        ("/scope/path", json!(["supplies"])),
        (
            "/inputs/speed/counter",
            json!({"max":"100 /min","reset_threshold":"5 /min"}),
        ),
        (
            "/inputs/speed/of",
            json!({"lookup":{"kind":"order","key":"x","at":"event_time"}}),
        ),
        (
            "/when",
            json!([{"on_change":["speed"],"deadband":{"speed":"1 /min"}}]),
        ),
        ("/when", json!([{"on_rise":"speed > 0"}])),
        ("/when", json!([{"on_fall":"speed > 0"}])),
        ("/when", json!([{"at":"06:00"}])),
        (
            "/when",
            json!([{"every":"1m","hysteresis":{"on":"a","off":"b"}}]),
        ),
        (
            "/when",
            json!([{"sequence":{"then":["a","b"],"within":"1m"}}]),
        ),
        (
            "/when",
            json!([{"sequence":{"times":2,"of":"a","within":"1m"}}]),
        ),
        (
            "/when",
            json!([{"sequence":{"absent":"b","after":"a","within":"1m"}}]),
        ),
        ("/windows/check/ends_at", json!("trigger")),
        ("/windows/check/ends_at", json!("calendar day")),
        ("/windows/check/ends_at", json!("batch")),
        ("/windows/check/ends_at", json!("event finish")),
        ("/windows/check/ends_at", json!("count 5")),
        ("/result/hysteresis", json!({"on":"a","off":"b"})),
        (
            "/result",
            json!({"name":"alarm","kind":"alarm","condition":"a","alarm":{"priority":"high","on_delay":"1s","off_delay":"1s","suppress_when":"false","shelve_max":"1h"}}),
        ),
        (
            "/result",
            json!({"name":"expected","kind":"expectation","expect":"a","within":"1m"}),
        ),
        (
            "/actions/0/escalate",
            json!([{"after":"1h","unless":"acknowledged","do":{"notify":{"target":"x"}}}]),
        ),
    ];
    for (path, replacement) in cases {
        let mut value = original.clone();
        let (parent, key) = path.rsplit_once('/').expect("path");
        value.pointer_mut(parent).expect("parent")[key] = replacement;
        assert!(validator.is_valid(&value), "reserved shape {path}");
        let error =
            Document::parse(Kind::Rule, &value.to_string(), limits(), &p).expect_err("reserved");
        assert!(
            error.to_string().contains("not in this version"),
            "{path}: {error}"
        );
    }
}

#[test]
fn canonical_rule_matches_independently_assembled_bytes() {
    assert_eq!(
        Document::parse(Kind::Rule, &rule(), limits(), &pack())
            .expect("rule")
            .canonical_yaml()
            .expect("canonical"),
        include_bytes!("fixtures/agitator.canonical.yaml")
    );
}

#[test]
fn text_view_quotes_setting_names_and_all_entry_points_refuse_duplicates() {
    let p = pack();
    let settings = "schema: kyubi.settings/v1\noutput floor: {value: '20 atm', effective_from: '2026-11-17T00:00:00Z'}\n";
    let doc = Document::parse(Kind::Settings, settings, limits(), &p).expect("setting with spaces");
    let rendered = doc.text_view().expect("text");
    assert_eq!(
        Document::from_text(Kind::Settings, &rendered, limits(), &p)
            .expect("round trip")
            .canonical_yaml()
            .expect("canonical"),
        doc.canonical_yaml().expect("canonical")
    );
    assert!(Document::from_text(Kind::Settings,"schema \"kyubi.settings/v1\"\nsetting [\"name\",{\"value\":\"a\",\"value\":\"b\",\"effective_from\":\"2026-11-17T00:00:00Z\"}]\n",limits(),&p).is_err());
    assert!(Pack::parse(br#"{"edition":"a","edition":"b","units":{},"attribute_units":{},"kind_values":{},"state_maps":{}}"#,4096).is_err());
    assert!(p.quantity("9223372036854775808 1").is_err());
}
