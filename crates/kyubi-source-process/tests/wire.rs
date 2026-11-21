//! Discovery envelopes must decode identically across unified JSON features.
use kyubi_adapter_contract::adapter_source::{SourceReply, SourceResult};

fn reply(range: &str) -> String {
    format!(
        r#"{{"version":1,"request_id":1,"result":{{"kind":"browsed","channels":[],"names":[{{"channel":{{"protocol":{{"namespace":"fixture"}},"address":"sensor","encoding":"f64"}},"name":"sensor","display_name":"Sensor","hints":{{{range}}}}}],"next":null,"complete":true}}}}"#
    )
}

#[test]
fn tagged_discovery_numbers_survive_unified_json_features() {
    for (range, expected) in [
        (r#""range":[-1.5,100.0]"#, Some([-1.5, 100.0])),
        (r#""range":[-15e-1,1e2]"#, Some([-1.5, 100.0])),
        (r#""range":[-1,100]"#, Some([-1.0, 100.0])),
        (r#""range":null"#, None),
        ("", None),
    ] {
        let decoded: SourceReply = serde_json::from_str(&reply(range)).unwrap();
        let encoded = serde_json::to_vec(&decoded).unwrap();
        let SourceResult::Browsed { names, .. } = decoded.result else {
            panic!("wrong reply");
        };
        assert_eq!(names[0].hints.range, expected);
        names[0].hints.validate().unwrap();
        let roundtrip: SourceReply = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(encoded, serde_json::to_vec(&roundtrip).unwrap());
    }
}

#[test]
fn tagged_discovery_rejects_invalid_range_shapes_and_metadata() {
    for range in [
        "[]",
        "[1]",
        "[1,2,3]",
        r#"["1",2]"#,
        "[true,2]",
        "[{},2]",
        "[1e999,2]",
    ] {
        assert!(
            serde_json::from_str::<SourceReply>(&reply(&format!(r#""range":{range}"#))).is_err()
        );
    }
    let decoded: SourceReply = serde_json::from_str(&reply(r#""range":[100,-1]"#)).unwrap();
    let SourceResult::Browsed { names, .. } = decoded.result else {
        panic!("wrong reply");
    };
    assert!(names[0].hints.validate().is_err());
}
