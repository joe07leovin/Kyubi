//! Path keys, plain-text values, record lists, member keys, RFC 3339 times and optional
//! slots: each is profile data run by the one interpreter, both directions.
#![allow(clippy::unwrap_used)]
use kyubi_clr::{
    Error, Limits,
    profile::{Language, Profile, Wire},
};
fn limits() -> Limits {
    serde_json::from_str(include_str!("../../../../config/translation/limits.json")).unwrap()
}
fn load(text: &str) -> Profile {
    Profile::load(text.as_bytes(), limits()).unwrap()
}
fn wire(path: &str, bytes: &str) -> Wire {
    Wire {
        path: path.into(),
        bytes: bytes.as_bytes().to_vec(),
    }
}
fn round_trip(p: &Profile, w: &Wire) -> Vec<kyubi_clr::profile::Model> {
    let models = p.decode_all(w).unwrap();
    let again = p.decode_all(&p.encode_all(&models).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_string(&models).unwrap(),
        serde_json::to_string(&again).unwrap()
    );
    models
}
#[test]
fn a_path_key_with_a_plain_value_round_trips_and_refuses_wildcards() {
    let p = load(
        r#"{"capability":"both","format":{"kind":"text"},"path":["plant","{key*}"],"fields":{},"value_type":"json","time_format":"unix_ms","quality":{}}"#,
    );
    let m = round_trip(&p, &wire("plant/line1/pump3/speed", "1480"));
    assert_eq!(m[0].key, "line1/pump3/speed");
    assert_eq!(m[0].value.get(), "1480");
    let encoded = p.encode(&m[0]).unwrap();
    assert_eq!(encoded, wire("plant/line1/pump3/speed", "1480"));
    for (path, body) in [
        ("other/line1", "1"),
        ("plant", "1"),
        ("plant//x", "1"),
        ("plant/a/+", "1"),
        ("plant/a", "not json"),
    ] {
        assert!(p.decode(&wire(path, body)).is_err(), "{path} {body}");
    }
    let null = p.decode(&wire("plant/a", "null")).unwrap();
    assert_eq!(
        null.value.get(),
        "null",
        "an unknown value is null, never 0"
    );
    let text = load(
        r#"{"capability":"both","format":{"kind":"text"},"path":["{key}","state"],"fields":{},"value_type":"string","time_format":"unix_ms","quality":{}}"#,
    );
    let m = round_trip(&text, &wire("pump3/state", "running '; DROP TABLE t"));
    assert_eq!(m[0].key, "pump3");
    assert_eq!(
        text.encode(&m[0]).unwrap().bytes,
        b"running '; DROP TABLE t".to_vec()
    );
}
#[test]
fn record_lists_and_member_keys_decode_every_record_in_wire_order() {
    let list = load(
        r#"{"capability":"both","format":{"kind":"json"},"path":["gateway"],"records":["values","[]"],"fields":{"key":["id"],"value":["v"],"time":["t"],"quality":["q"]},"value_type":"json","time_format":"unix_ms","quality":{"true":1,"false":3}}"#,
    );
    let m = round_trip(
        &list,
        &wire(
            "gateway",
            r#"{"timestamp":5,"values":[{"id":"b.x","v":2,"q":false,"t":10},{"id":"a.y","v":"on","q":true,"t":11}]}"#,
        ),
    );
    assert_eq!(
        m.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(),
        ["b.x", "a.y"]
    );
    assert_eq!((m[0].quality, m[1].quality), (Some(3), Some(1)));
    let encoded = list.encode_all(&m).unwrap();
    assert!(
        String::from_utf8(encoded.bytes)
            .unwrap()
            .contains("\"q\":false")
    );
    let members = load(
        r#"{"capability":"both","format":{"kind":"json"},"path":["ua","data"],"records":["Messages","[]","Payload","{}"],"fields":{"value":["Value"],"time":["SourceTimestamp"],"quality":["StatusCode"]},"value_type":"json","time_format":"rfc3339","quality":{"0":1,"1073741824":2,"2147483648":3},"optional":["time","quality"],"quality_absent":1}"#,
    );
    let m = round_trip(
        &members,
        &wire(
            "ua/data",
            r#"{"MessageId":"1","Messages":[{"Payload":{"Temp":{"Value":21.5,"SourceTimestamp":"2024-02-29T12:00:00.5+01:00"},"Flow":{"Value":null,"StatusCode":2147483648}}}]}"#,
        ),
    );
    assert_eq!(m[0].key, "Temp");
    assert_eq!(m[0].time_ms, Some(1_709_204_400_500));
    assert_eq!(m[0].quality, Some(1), "an omitted status is good");
    assert_eq!((m[1].key.as_str(), m[1].value.get()), ("Flow", "null"));
    assert_eq!(m[1].quality, Some(3));
    for bad in [
        r#"{"Messages":[{"Payload":{"Temp":{"Value":1,"StatusCode":7}}}]}"#,
        r#"{"Messages":[{"Payload":{"Temp":{"Value":1},"Temp":{"Value":2}}}]}"#,
        r#"{"Messages":{"Payload":{}}}"#,
        r#"{"Messages":[{"Payload":{"Temp":{"Value":1,"SourceTimestamp":"yesterday"}}}]}"#,
    ] {
        assert!(members.decode_all(&wire("ua/data", bad)).is_err(), "{bad}");
    }
}
#[test]
fn ambiguous_or_unsafe_profiles_are_refused_at_load() {
    for text in [
        // key from two places
        r#"{"capability":"both","format":{"kind":"json"},"path":["g"],"records":["{}"],"fields":{"key":["id"],"value":["v"]},"value_type":"json","time_format":"unix_ms","quality":{}}"#,
        // no key at all
        r#"{"capability":"both","format":{"kind":"json"},"path":["fixed"],"fields":{"value":["v"]},"value_type":"json","time_format":"unix_ms","quality":{}}"#,
        // rest-of-path key not last
        r#"{"capability":"both","format":{"kind":"text"},"path":["{key*}","x"],"fields":{},"value_type":"json","time_format":"unix_ms","quality":{}}"#,
        // wildcard in a profile path
        r##"{"capability":"both","format":{"kind":"text"},"path":["#","{key}"],"fields":{},"value_type":"json","time_format":"unix_ms","quality":{}}"##,
        // text format with selectors
        r#"{"capability":"both","format":{"kind":"text"},"path":["{key}"],"fields":{"value":["v"]},"value_type":"json","time_format":"unix_ms","quality":{}}"#,
        // records need a literal path
        r#"{"capability":"both","format":{"kind":"json"},"path":["{key}"],"records":["[]"],"fields":{"value":["v"]},"value_type":"json","time_format":"unix_ms","quality":{}}"#,
        // optional slot never declared
        r#"{"capability":"both","format":{"kind":"json"},"path":["{key}"],"fields":{"value":["v"]},"value_type":"json","time_format":"unix_ms","quality":{},"optional":["time"]}"#,
        // absent quality without an optional quality
        r#"{"capability":"both","format":{"kind":"json"},"path":["{key}"],"fields":{"value":["v"],"quality":["q"]},"value_type":"json","time_format":"unix_ms","quality":{"g":1},"quality_absent":1}"#,
    ] {
        assert!(Profile::load(text.as_bytes(), limits()).is_err(), "{text}");
    }
}
#[test]
fn record_count_is_bounded_by_policy() {
    let mut small = limits();
    small.channels = 2;
    let p = Profile::load(
        br#"{"capability":"read","format":{"kind":"json"},"path":["g"],"records":["[]"],"fields":{"key":["id"],"value":["v"]},"value_type":"json","time_format":"unix_ms","quality":{}}"#,
        small,
    )
    .unwrap();
    let three = r#"[{"id":"a","v":1},{"id":"b","v":2},{"id":"c","v":3}]"#;
    assert!(matches!(
        p.decode_all(&wire("g", three)),
        Err(Error::Budget(_))
    ));
    assert_eq!(
        p.decode_all(&wire("g", r#"[{"id":"a","v":1}]"#))
            .unwrap()
            .len(),
        1
    );
}
