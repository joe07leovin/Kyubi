//! A box does not start writing with lease settings that break the margin rule for its
//! longest write, or with a witness on either box (audit N02).
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use kyubi_lease::keeper::{KubernetesSettings, LeaseSettings};

fn settings(server: &str) -> LeaseSettings {
    LeaseSettings {
        me: "box-a".into(),
        boxes: vec!["box-a.example".into(), "box-b.example".into()],
        here: vec!["box-a.example".into()],
        ttl_ms: 9_000,
        margin_ms: 2_000,
        drift_ms: 500,
        take_file: "/nonexistent/example/take".into(),
        take_at_start: false,
        kubernetes: Some(KubernetesSettings {
            server: server.into(),
            namespace: "example-site".into(),
            name: "example-writer".into(),
            token: "env:EXAMPLE_TOKEN".into(),
            ca_file: None,
            call_ms: 1_000,
            answer_bytes: 65_536,
            plaintext_fixture: false,
        }),
        broker: None,
    }
}

fn token(_: &str) -> Result<String, String> {
    Ok("example-token".into())
}

#[test]
fn the_margin_rule_and_the_witness_place_are_checked_before_any_write() {
    let good = settings("https://witness.example:6443");
    let witness = good.witness(&token).unwrap();
    good.keeper(witness.clone(), Duration::from_millis(1_500))
        .unwrap();
    // A write longer than the margin allows: refused, saying the rule.
    let refused = good
        .keeper(witness, Duration::from_millis(1_600))
        .unwrap_err();
    assert!(refused.contains("longest write (1600 ms)"), "{refused}");
    // The witness on either box: refused, whichever way it is named.
    for server in [
        "https://box-b.example:6443",
        "https://BOX-A.example",
        "https://127.0.0.1:6443",
    ] {
        let on_a_box = settings(server);
        let witness = on_a_box.witness(&token).unwrap();
        let refused = on_a_box
            .keeper(witness, Duration::from_millis(100))
            .unwrap_err();
        assert!(refused.contains("third machine"), "{server}: {refused}");
    }
    // No witness named, or plain http to a real server: refused.
    let mut none = settings("https://witness.example");
    none.kubernetes = None;
    assert!(none.witness(&token).is_err());
    assert!(settings("http://witness.example").witness(&token).is_err());
    // A token that cannot be had: refused, its reason kept.
    let missing = settings("https://witness.example")
        .witness(&|_| Err("EXAMPLE_TOKEN is not set".into()))
        .err()
        .unwrap();
    assert!(missing.contains("EXAMPLE_TOKEN"), "{missing}");
}

#[tokio::test]
async fn a_box_the_witness_does_not_confirm_cannot_re_seed() {
    // The witness cannot be reached: no confirmation, so no re-seed and no write.
    let unreachable = settings("https://witness.invalid:6443");
    let witness = unreachable.witness(&token).unwrap();
    let keeper = unreachable
        .keeper(witness, Duration::from_millis(100))
        .unwrap();
    keeper.set_floor(9);
    assert_eq!(keeper.confirm().await, None);
    assert_eq!(keeper.may_write(), None);
}
