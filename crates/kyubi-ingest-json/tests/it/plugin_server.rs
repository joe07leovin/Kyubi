//! Native packages share the existing business-v1 wire/correlation admission.
#![allow(clippy::unwrap_used)]
use kyubi_ingest_json::plugin::*;
use std::num::NonZeroUsize;
#[test]
fn one_shot_server_correlates_and_refuses_ambiguous_or_oversized_requests() {
    let limit = NonZeroUsize::new(4096).unwrap();
    let request = encode_request(
        "one",
        Operation::Describe,
        &serde_json::json!({}),
        limit.get(),
    )
    .unwrap();
    let mut output = Vec::new();
    serve_one(request.as_slice(), &mut output, limit, limit, |op, _| {
        assert_eq!(op, Operation::Describe);
        Ok(serde_json::json!({"ok":true}))
    })
    .unwrap();
    assert_eq!(
        decode_reply(&output, "one", Operation::Describe, limit.get()).unwrap(),
        serde_json::json!({"ok":true})
    );
    let tiny = NonZeroUsize::new(1).unwrap();
    assert_eq!(
        serve_one(
            request.as_slice(),
            &mut Vec::new(),
            tiny,
            limit,
            |_, _| panic!("oversized handler")
        ),
        Err(ProtocolError::Budget)
    );
    assert!(
        serve_one(
            br#"{"version":1,"version":2,"request_id":"one","operation":"describe","params":{}}"#
                .as_slice(),
            &mut Vec::new(),
            limit,
            limit,
            |_, _| panic!("ambiguous handler")
        )
        .is_err()
    );
}
