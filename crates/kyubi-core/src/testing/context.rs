//! Shared confirmed/unsure/remap evidence used by destination contract tests.
#![allow(clippy::unwrap_used)]
use crate::context::{Knowledge, Level, Path, PointMeaning, ResolvedContext};
use crate::context_rows::Snapshot;
use crate::*;
/// One source identity, also the join key in every context row.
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
    let mut snapshot = Snapshot::new(version.into(), at);
    snapshot
        .add(
            channel().id().to_string(),
            &context,
            &meaning,
            Some("Cel".into()),
        )
        .unwrap();
    snapshot
}
/// One ordinary reading of a point, without inventing any context on the record.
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
pub fn evidence() -> Vec<Envelope> {
    let mut chain = Chain::new(super::sample_log());
    let mut first = snapshot("approved-a", 1000, "temperature");
    first.transition(None).unwrap();
    let mut second = snapshot("approved-b", 2000, "pressure");
    second.transition(Some(&first)).unwrap();
    vec![
        Record::ContextSnapshot(first),
        reading(1500, 21, true),
        reading(1600, 99, false),
        Record::ContextSnapshot(second),
        reading(2500, 22, true),
    ]
    .into_iter()
    .map(|r| chain.append(r).unwrap())
    .collect()
}
