//! Primitive and identity contracts, independent of runtime semantics.
use super::{
    BindingId, Episode, Finite, InstanceKey, Position, RuleId, RulesRecord, SiteId, Tick, Value,
    WindowKey, action_id, binding_hash, definition_hash, wire::Wire,
};
use crate::{
    Chain, EdgeId, Hash32, LogId, LogKind, RecordRef, SeqId,
    encoding::{Decoder, Encoder},
};
fn bytes<T: Wire>(value: &T) -> Vec<u8> {
    let mut e = Encoder::default();
    value.put(&mut e);
    e.into_bytes()
}
#[test]
fn floats_and_values_have_fixed_tags_and_zero() {
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(Finite::new(v).is_err());
        assert!(<Finite as Wire>::get(&mut Decoder::new(&v.to_bits().to_be_bytes())).is_err());
    }
    assert_eq!(bytes(&Finite::new(-0.0).expect("zero")), [0; 8]);
    assert_eq!(bytes(&Value::Unknown), [1]);
    assert_eq!(bytes(&Value::Bool(false)), [2, 0]);
    assert_eq!(bytes(&Value::Bool(true)), [2, 1]);
    let values = [
        Value::Unknown,
        Value::Bool(true),
        Value::Quantity(Finite::new(-0.0).expect("zero"), "1".into()),
        Value::Integer(i64::MAX, "1".into()),
        Value::Text("x".into()),
        Value::Thing("*".into()),
    ];
    for (i, v) in values.iter().enumerate() {
        let encoded = bytes(v);
        assert_eq!(encoded[0], i as u8 + 1);
        assert_eq!(
            Value::get(&mut Decoder::new(&encoded)).expect("round trip"),
            *v
        );
    }
    for b in [0, 7, 255] {
        assert!(Value::get(&mut Decoder::new(&[b])).is_err());
    }
    assert!(Value::get(&mut Decoder::new(&[2, 2])).is_err());
}
#[test]
fn identifiers_and_window_tags_are_frozen() {
    assert!(SiteId::new("a".repeat(32)).is_ok());
    assert!(SiteId::new("a".repeat(33)).is_err());
    assert!(RuleId::new("a".repeat(48)).is_ok());
    assert!(RuleId::new("a".repeat(49)).is_err());
    for bad in ["", "-a", "a-", "A", "a_b", "a/b"] {
        assert!(SiteId::new(bad).is_err());
    }
    let reference = RecordRef {
        log: LogId::raw(EdgeId::new("box").expect("edge")),
        seq: SeqId::FIRST,
    };
    for (i, window) in [
        WindowKey::Span(0, 1),
        WindowKey::Trigger(reference),
        WindowKey::Batch {
            system: "x".into(),
            kind: "k".into(),
            id: "b".into(),
            step: Some("s".into()),
        },
        WindowKey::Calendar("c".into(), "p".into()),
    ]
    .into_iter()
    .enumerate()
    {
        let encoded = bytes(&window);
        assert_eq!(encoded[0], i as u8 + 1);
        assert_eq!(
            WindowKey::get(&mut Decoder::new(&encoded)).expect("window round trip"),
            window
        );
    }
    assert_ne!(
        bytes(&InstanceKey::Thing("*".into())),
        bytes(&InstanceKey::Across)
    );
}
#[test]
fn definitions_split_results_but_not_incidents_and_boxes_share_site_identity() {
    let episode = Episode {
        binding: BindingId {
            site: SiteId::new("site").expect("site"),
            rule: RuleId::new("rule").expect("rule"),
        },
        instance: InstanceKey::Thing("*".into()),
        window: WindowKey::Span(0, 1000),
    };
    let a = definition_hash(b"a");
    let b = definition_hash(b"b");
    let binding = binding_hash(b"binding");
    let key = episode.result_key(&a, &binding);
    assert_ne!(key, episode.result_key(&b, &binding));
    assert_ne!(key, episode.result_key(&a, &binding_hash(b"edited")));
    assert_eq!(episode.incident_key(), episode.clone().incident_key());
    assert_eq!(
        episode.incident_key().to_string(),
        "6955d7ed26c509b5e85ac1f405bedccc7410bd85c5e8a5e1e001e05b2b84167c"
    );
    assert_eq!(
        key.to_string(),
        "4f64a3779487aeb0d48f2fcae71743c3db29aa0c7fe537989c1aba61d870c87d"
    );
    assert_ne!(
        action_id(&episode.incident_key(), "ticket", 0),
        action_id(&episode.incident_key(), "ticket", 1)
    );
    let mut across = episode.clone();
    across.instance = InstanceKey::Across;
    assert_ne!(key, across.result_key(&a, &binding));
    for kind in [LogKind::Rules, LogKind::Definitions] {
        let one = LogId {
            edge: EdgeId::new("one").expect("edge"),
            kind,
        };
        let two = LogId {
            edge: EdgeId::new("two").expect("edge"),
            kind,
        };
        assert_ne!(one.genesis(), two.genesis());
        assert_eq!(one.to_string().parse::<LogId>().expect("log text"), one);
        // Collector identities are absent from span results; the commissioned site owns them.
        assert_eq!(key, episode.result_key(&a, &binding));
    }
    // Drafts have definition hashes of their own and no path to a log writer in the language crate.
    assert_ne!(
        key,
        episode.result_key(&definition_hash(b"draft"), &binding)
    );
}
#[test]
fn list_duplicates_and_hostile_counts_refused_without_raw_append() {
    let log = LogId::raw(EdgeId::new("box").expect("edge"));
    let duplicate = RulesRecord::Tick(Tick {
        event_time: 0,
        positions: vec![
            Position {
                log: log.clone(),
                seq: 0,
            },
            Position {
                log: log.clone(),
                seq: 1,
            },
        ],
    });
    assert!(duplicate.validate().is_err());
    let valid = RulesRecord::Tick(Tick {
        event_time: 0,
        positions: vec![],
    })
    .into_record()
    .expect("valid tick");
    let mut raw = Chain::new(log);
    assert!(raw.append(valid).is_err());
    assert!(raw.head().is_none());
    let hostile = [0xff; 8];
    assert!(Vec::<Position>::get(&mut Decoder::new(&hostile)).is_err());
    assert_ne!(Hash32::from_bytes([0; 32]), definition_hash(b""));
}

#[test]
fn lineage_hashes_count_the_list_and_keep_merged_order() {
    let first = Hash32::from_bytes([1; 32]);
    let second = Hash32::from_bytes([2; 32]);
    assert_eq!(
        super::lineage_digest(&[first, second]).to_string(),
        "ac60027a63a17bfdc208194b2e662fbc0133ec4ac2b82c15e5f3c2eeb44e9132"
    );
    assert_ne!(
        super::lineage_digest(&[first, second]),
        super::lineage_digest(&[second, first])
    );
    assert_eq!(LogKind::Rules.code(), 5);
    assert_eq!(LogKind::Definitions.code(), 6);
}
