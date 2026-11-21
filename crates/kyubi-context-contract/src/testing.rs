//! Shared confirmed/unsure/remap evidence used by destination contract tests.
#![expect(
    clippy::unwrap_used,
    reason = "Test fixtures and contract assertions deliberately panic on failure"
)]
use crate::context::{Knowledge, Level, Path, PointMeaning, ResolvedContext};
use crate::context_rows::Snapshot;
use kyubi_core::*;
/// One source identity, also the join key in every context row.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn channel() -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("fixture").unwrap(),
        adapter: "fixture".into(),
        address: ChannelAddress::new("temperature").unwrap(),
        encoding: PayloadEncoding::I64Be,
    }
}
/// A changed measure closes exactly one meaning; hierarchy membership is unchanged.
pub fn snapshot(version: &str, at: i64, measure: &str) -> Snapshot {
    let context = ResolvedContext {
        path: Path::Levels(vec![
            Level {
                id: "line".into(),
                segment: "2".into(),
            },
            Level {
                id: "asset".into(),
                segment: "tank".into(),
            },
            Level {
                id: "member".into(),
                segment: "temperature".into(),
            },
        ]),
        topic: "2/tank/temperature".into(),
        owner: Some("2/tank".into()),
        name: Some("temperature".into()),
        role: None,
        edition: None,
    };
    let meaning = PointMeaning {
        kind: Knowledge::Sure("vessel".into()),
        measure: Knowledge::Sure(measure.into()),
        sort: Knowledge::Unsure,
    };
    use crate::context_rows::{Definition, Thing, identity};
    use std::collections::BTreeMap;
    let mut snapshot = Snapshot::new(version.into(), at);
    for (name, attributes, references, endpoints, acyclic) in [
        (
            "asset",
            vec![("label", "text"), ("level", "text"), ("kind", "text")],
            vec![],
            vec![],
            false,
        ),
        (
            "part",
            vec![("parent", "short_text"), ("child", "short_text")],
            vec![("parent", "asset"), ("child", "asset")],
            vec!["parent", "child"],
            true,
        ),
        (
            "point",
            vec![
                ("asset", "short_text"),
                ("label", "text"),
                ("measure", "text"),
                ("unit", "text"),
                ("sort", "text"),
            ],
            vec![("asset", "asset")],
            vec![],
            false,
        ),
    ] {
        snapshot.schema.insert(
            name.into(),
            Definition {
                attributes: attributes
                    .into_iter()
                    .map(|(k, v)| (k.into(), v.into()))
                    .collect(),
                references: references
                    .into_iter()
                    .map(|(k, v)| (k.into(), v.into()))
                    .collect(),
                endpoints: endpoints.into_iter().map(str::to_owned).collect(),
                acyclic,
            },
        );
    }
    let outer = identity(["line", "2"]);
    let owner = identity(["line", "2", "asset", "tank"]);
    let thing = |entity: &str, id: String, fields: Vec<(&str, Option<String>)>| Thing {
        entity: entity.into(),
        id,
        fields: fields
            .into_iter()
            .map(|(k, v)| (k.into(), v))
            .collect::<BTreeMap<_, _>>(),
    };
    snapshot.things = vec![
        thing(
            "asset",
            outer.clone(),
            vec![
                ("label", Some("2".into())),
                ("level", Some("line".into())),
                ("kind", None),
            ],
        ),
        thing(
            "asset",
            owner.clone(),
            vec![
                ("label", Some("tank".into())),
                ("level", Some("asset".into())),
                ("kind", meaning.kind.value().cloned()),
            ],
        ),
        thing(
            "part",
            identity([&outer, &owner]),
            vec![("parent", Some(outer)), ("child", Some(owner.clone()))],
        ),
        thing(
            "point",
            channel().id().to_string(),
            vec![
                ("asset", Some(owner)),
                ("label", context.name.clone()),
                ("measure", meaning.measure.value().cloned()),
                ("unit", Some("Cel".into())),
                ("sort", None),
            ],
        ),
    ];
    snapshot
        .things
        .sort_by(|a, b| (&a.entity, &a.id).cmp(&(&b.entity, &b.id)));
    snapshot
}
/// One ordinary reading of a point, without inventing any context on the record.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn reading(at: i64, value: i64, known: bool) -> Record {
    let mut channel = channel();
    if !known {
        channel.address = ChannelAddress::new("unconfirmed").unwrap();
    }
    Record::RawPayload(RawReading {
        channel,
        payload: value.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(at),
        t_mono: MonoNs::new(0),
        t_origin: Some(TimestampMs::new(at)),
        source_id: None,
        source_quality: None,
        late: None,
    })
}
/// Approved set, known and unsure readings, changed set, then a reading after change.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn evidence() -> Vec<Envelope> {
    let mut chain = Chain::new(kyubi_core::testing::sample_log());
    let mut first = snapshot("approved-a", 1000, "temperature");
    first.transition(None).unwrap();
    let mut second = snapshot("approved-b", 2000, "pressure");
    second.transition(Some(&first)).unwrap();
    vec![
        Record::of(&first).unwrap(),
        reading(1500, 21, true),
        reading(1600, 99, false),
        Record::of(&second).unwrap(),
        reading(2500, 22, true),
    ]
    .into_iter()
    .map(|r| chain.append(r).unwrap())
    .collect()
}

/// Any mapping history entry.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn mapping_change()
-> impl proptest::strategy::Strategy<Value = crate::context_audit::MappingChange> {
    use crate::context_audit::{ApprovedBy, MappingChange, Provenance};
    use kyubi_core::testing::strategies::{text, timestamp};
    use proptest::prelude::*;
    (
        text(),
        timestamp(),
        ".{0,24}",
        proptest::array::uniform6(any::<u32>()),
        proptest::option::of((text(), text(), text())),
    )
        .prop_map(|(by, at, file, n, provenance)| MappingChange {
            by: kyubi_core::ActorId::new(by).unwrap(),
            at,
            file,
            added: n[0],
            changed: n[1],
            removed: n[2],
            approved: ApprovedBy {
                row: n[3],
                equipment_summary: n[4],
                site_rule: n[5],
            },
            provenance: provenance.map(|(transaction, bundle, digest)| Provenance {
                transaction,
                bundle,
                digest,
            }),
        })
}
