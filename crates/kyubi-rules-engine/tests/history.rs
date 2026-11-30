//! Gap, quality, event-time and retention cases using actual sealed raw records.
#![expect(clippy::expect_used, reason = "test fixtures name failures")]
use kyubi_core::{
    Chain, ChannelAddress, DataGap, DeviceId, EdgeId, GapCause, LateDelivery, LogId, LogKind,
    MonoNs, PayloadEncoding, QualityClass, RawReading, Record, RecordRef, RunId, SourceChannel,
    SourceQuality, TimestampMs,
};
use kyubi_expr::history::History;
use kyubi_rules_contract::rules::{Quality, TimeSource, Value};
fn raw(origin: Option<i64>, wall: i64) -> Record {
    Record::RawPayload(RawReading {
        channel: SourceChannel {
            device: DeviceId::new("device").expect("id"),
            adapter: "fixture".into(),
            address: ChannelAddress::new("value").expect("address"),
            encoding: PayloadEncoding::I64Be,
        },
        payload: 1i64.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(wall),
        t_origin: origin.map(TimestampMs::new),
        t_mono: MonoNs::new(0),
        source_id: None,
        source_quality: None,
        late: None,
    })
}
fn log() -> LogId {
    LogId {
        edge: EdgeId::new("edge").expect("edge"),
        kind: LogKind::Raw,
    }
}
#[test]
fn origin_wall_skew_quality_and_hold_are_explicit() {
    let log = log();
    let mut chain = Chain::new(log.clone());
    let mut history = History::default();
    for (i, (origin, wall, source)) in [
        (Some(1000), 1100, TimeSource::Origin),
        (Some(-10000), 2000, TimeSource::Wall),
        (None, 3000, TimeSource::Wall),
    ]
    .into_iter()
    .enumerate()
    {
        let envelope = chain.append(raw(origin, wall)).expect("seal");
        history
            .push(
                &log,
                &envelope,
                Value::Integer(i as i64, "1".into()),
                200,
                i as u64,
                100,
            )
            .expect("history");
        assert_eq!(
            history.readings().last().expect("reading").time_source,
            source
        );
    }
    assert_eq!(
        history.value(3500, 500, false).value,
        Value::Integer(2, "1".into())
    );
    assert_eq!(history.value(3501, 500, false).value, Value::Unknown);
    let mut uncertain = raw(Some(4000), 4000);
    if let Record::RawPayload(r) = &mut uncertain {
        r.source_quality = Some(SourceQuality {
            class: QualityClass::Uncertain,
            native: None,
        });
    }
    history
        .push(
            &log,
            &chain.append(uncertain).expect("seal"),
            Value::Integer(3, "1".into()),
            200,
            4,
            100,
        )
        .expect("history");
    assert_eq!(history.value(4000, 500, false).value, Value::Unknown);
    assert_eq!(history.value(4000, 500, true).quality, Quality::Uncertain);
    let mut bad = raw(Some(5000), 5000);
    if let Record::RawPayload(r) = &mut bad {
        r.source_quality = Some(SourceQuality {
            class: QualityClass::Bad,
            native: None,
        });
    }
    history
        .push(
            &log,
            &chain.append(bad).expect("seal"),
            Value::Integer(4, "1".into()),
            200,
            5,
            100,
        )
        .expect("history");
    assert_eq!(history.value(5000, 500, true).value, Value::Unknown);
}
#[test]
fn gap_uses_log_neighbors_and_backfill_origin_is_bounded() {
    let log = log();
    let mut chain = Chain::new(log.clone());
    let mut history = History::default();
    let first = chain.append(raw(Some(1000), 1000)).expect("seal");
    let Record::RawPayload(r) = first.record() else {
        panic!("raw")
    };
    let channel = r.channel.id();
    history
        .push(&log, &first, Value::Integer(1, "1".into()), 100, 1, 100)
        .expect("history");
    let gap = chain
        .append(Record::DataGap(DataGap {
            channel,
            cause: GapCause::Disconnected,
            last_seen: TimestampMs::new(1000),
            detected_at: TimestampMs::new(3000),
            lost: None,
        }))
        .expect("gap");
    history
        .push(&log, &gap, Value::Unknown, 100, 2, 100)
        .expect("gap");
    assert_eq!(history.value(1500, 5000, false).value, Value::Unknown);
    let next = chain.append(raw(Some(4000), 4000)).expect("seal");
    history
        .push(&log, &next, Value::Integer(4, "1".into()), 100, 3, 100)
        .expect("next");
    assert_eq!(history.value(3500, 5000, false).value, Value::Unknown);
    assert_eq!(
        history.value(4000, 5000, false).value,
        Value::Integer(4, "1".into())
    );
    let mut backfill = raw(Some(2000), 5000);
    if let Record::RawPayload(r) = &mut backfill {
        r.late = Some(LateDelivery::Backfill {
            gap: RecordRef {
                log: log.clone(),
                seq: gap.id(),
            },
        });
    }
    let envelope = chain.append(backfill.clone()).expect("seal");
    history
        .push(&log, &envelope, Value::Integer(2, "1".into()), 100, 4, 100)
        .expect("backfill");
    assert_eq!(
        history.readings().last().expect("reading").time_source,
        TimeSource::BackfillOrigin
    );
    assert_eq!(
        history.value(2500, 5000, false).value,
        Value::Integer(2, "1".into())
    );
    if let Record::RawPayload(r) = &mut backfill {
        r.t_origin = Some(TimestampMs::new(500));
    }
    history
        .push(
            &log,
            &chain.append(backfill).expect("seal"),
            Value::Integer(2, "1".into()),
            100,
            5,
            100,
        )
        .expect("out-of-bounds origin is clamped");
    assert_eq!(history.readings().last().expect("clamped").at, 1000);
    history.retain_since(3500);
    assert_eq!(
        history.readings().len(),
        3,
        "both gap neighbours and the backfill predecessor remain"
    );
    assert_eq!(history.gaps()[0].start, 1000);
    assert_eq!(history.gaps()[0].end, Some(4000));
    assert_eq!(
        history.value(4000, 5000, false).value,
        Value::Integer(4, "1".into())
    );
}
