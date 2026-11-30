#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_core::{
    ActorId, Chain, ChannelAddress, DataGap, DeviceId, EdgeId, GapCause, Hash32, Limit, LogId,
    LogKind, LogStore as _, MonoNs, PayloadEncoding, RawReading, RecordRef, RunId, SeqId,
    SourceChannel, TimestampMs,
    source_lifecycle::{SourceHistory, SourceLifecycle},
    testing::InMemoryLogStore,
};
use kyubi_profiler::read::Follower;

const HOUR: i64 = 3_600_000;
const NOW: i64 = 1_800_000_000_000;

fn settings() -> FlowSettings {
    FlowSettings {
        rate_window_s: 10,
        max_sources: 3,
        max_channels: 100,
    }
}

fn channel(device: &str, address: &str) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new(device).unwrap(),
        adapter: "simulator".into(),
        address: ChannelAddress::new(address).unwrap(),
        encoding: PayloadEncoding::F64Be,
    }
}

fn reading(device: &str, at: i64) -> Record {
    Record::RawPayload(RawReading {
        channel: channel(device, "D:100"),
        payload: 1.0_f64.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(at),
        t_origin: None,
        t_mono: MonoNs::new(0),
        source_id: None,
        source_quality: None,
        late: None,
    })
}

fn epoch() -> RecordRef {
    RecordRef {
        log: LogId::raw(EdgeId::new("edge-a").unwrap()),
        seq: SeqId::new(1).unwrap(),
    }
}

fn life(device: &str, at: i64, transition: SourceTransition) -> Record {
    Record::SourceLifecycle(SourceLifecycle {
        by: ActorId::new("run").unwrap(),
        device: DeviceId::new(device).unwrap(),
        origin: Hash32::from_bytes([1; 32]),
        selected: Hash32::from_bytes([2; 32]),
        history: SourceHistory::Legacy,
        at: TimestampMs::new(at),
        transition,
    })
}

fn gap(device: &str, last_seen: i64, detected_at: i64) -> Record {
    Record::DataGap(DataGap {
        channel: channel(device, "D:100").id(),
        cause: GapCause::Disconnected,
        last_seen: TimestampMs::new(last_seen),
        detected_at: TimestampMs::new(detected_at),
        lost: None,
    })
}

fn fed(records: Vec<Record>) -> Flows {
    let mut chain = Chain::new(LogId::raw(EdgeId::new("edge-a").unwrap()));
    let mut flows = Flows::new(settings());
    for record in records {
        flows.feed(&chain.append(record).unwrap());
    }
    flows
}

#[test]
fn readings_per_second_cover_the_last_whole_seconds_only() {
    // 3 readings a second for 30 s up to NOW, and 5 in the current, unfinished second.
    let mut records: Vec<_> = (0..30)
        .flat_map(|s| (0..3).map(move |i| reading("press-1", NOW - 30_000 + s * 1000 + i * 100)))
        .collect();
    records.extend((0..5).map(|i| reading("press-1", NOW + i)));
    let view = fed(records).view("press-1", NOW).unwrap();
    assert_eq!((view.window_readings, view.window_s), (30, 10));
    assert_eq!(view.last_reading_ms, Some(NOW + 4));
    // Quiet for a minute: nothing in the window, the last reading stays.
    let quiet = fed(vec![reading("press-1", NOW - 60_000)])
        .view("press-1", NOW)
        .unwrap();
    assert_eq!(quiet.window_readings, 0);
    assert_eq!(quiet.last_reading_ms, Some(NOW - 60_000));
}

#[test]
fn a_source_that_started_moments_ago_is_rated_over_the_seconds_it_has_read() {
    // Started part way through a second, then 10 readings a second: rated over the 2 whole
    // seconds after its first, 10 a second, not spread over the 10 s window (the walk saw
    // 0.0 /s while about 10 a second arrived).
    let records: Vec<_> = (0..25)
        .map(|i| reading("press-1", NOW - 2_500 + i * 100))
        .collect();
    let view = fed(records).view("press-1", NOW).unwrap();
    assert_eq!((view.window_readings, view.window_s), (20, 2));
    // In its first second there is no whole second yet: no rate.
    let first = fed(vec![reading("press-1", NOW + 10)])
        .view("press-1", NOW + 20)
        .unwrap();
    assert_eq!((first.window_readings, first.window_s), (0, 0));
}

#[test]
fn a_reopen_after_a_fault_is_a_reconnect_a_clean_restart_is_not() {
    let flows = fed(vec![
        life("press-1", NOW - 10 * HOUR, SourceTransition::Opened),
        life("press-1", NOW - 9 * HOUR, SourceTransition::Failed(epoch())),
        life("press-1", NOW - 8 * HOUR, SourceTransition::Opened),
        life("press-1", NOW - 7 * HOUR, SourceTransition::Closed(epoch())),
        life("press-1", NOW - 6 * HOUR, SourceTransition::Opened),
        life(
            "press-1",
            NOW - 5 * HOUR,
            SourceTransition::StillDown {
                cause: GapCause::Disconnected,
                since: TimestampMs::new(NOW - 5 * HOUR),
                attempts: 3,
            },
        ),
        life(
            "press-1",
            NOW - 2 * HOUR,
            SourceTransition::Recovered {
                since: TimestampMs::new(NOW - 5 * HOUR),
            },
        ),
        life("press-1", NOW - HOUR, SourceTransition::Revised),
    ]);
    let view = flows.view("press-1", NOW).unwrap();
    assert_eq!(view.reconnects_24h, 2);
    assert_eq!(view.connected_since_ms, Some(NOW - 2 * HOUR));
    // A day later the reconnects have left the 24 h window; it is still connected.
    let later = flows.view("press-1", NOW + 24 * HOUR).unwrap();
    assert_eq!(later.reconnects_24h, 0);
    assert_eq!(later.connected_since_ms, Some(NOW - 2 * HOUR));
    let down = fed(vec![
        life("press-2", NOW - HOUR, SourceTransition::Opened),
        life(
            "press-2",
            NOW - 1000,
            SourceTransition::ReadFailed {
                next_try: TimestampMs::new(NOW + 1000),
            },
        ),
    ]);
    assert_eq!(down.view("press-2", NOW).unwrap().connected_since_ms, None);
}

#[test]
fn gaps_land_on_the_source_that_read_their_channel_over_24_hours() {
    let flows = fed(vec![
        reading("press-1", NOW - 30 * HOUR),
        gap("press-1", NOW - 30 * HOUR, NOW - 25 * HOUR),
        gap("press-1", NOW - 3 * HOUR - 4_000, NOW - 3 * HOUR),
        gap("press-1", NOW - HOUR - 500, NOW - HOUR),
        gap("press-9", NOW - HOUR, NOW),
    ]);
    let view = flows.view("press-1", NOW).unwrap();
    assert_eq!((view.gaps_24h, view.missing_ms_24h), (2, 4_500));
    assert_eq!(flows.unplaced_gaps(), 1);
    assert!(flows.view("press-9", NOW).is_none());
}

#[test]
fn sources_beyond_the_cap_are_counted_not_kept_and_memory_stays_fixed() {
    let mut records: Vec<_> = (0..5)
        .map(|i| reading(&format!("press-{i}"), NOW))
        .collect();
    records.extend((0..20_000).map(|i| reading("press-0", NOW - 86_400_000 + i * 4_000)));
    let flows = fed(records);
    assert_eq!(flows.views(NOW).len(), 3);
    assert_eq!(flows.not_tracked(), 2);
    let source = &flows.sources["press-0"];
    assert_eq!(source.seconds.len(), 11);
    assert_eq!(source.hours.len(), HOURS);
}

#[tokio::test]
async fn a_rebuild_from_the_log_equals_the_state_built_while_it_ran() {
    let mut store = InMemoryLogStore::new(LogId {
        edge: EdgeId::new("edge-a").unwrap(),
        kind: LogKind::Raw,
    });
    let mut live = Flows::new(settings());
    let mut follower = Follower::default();
    let page = Limit::new(37).unwrap();
    for chunk in 0..20_i64 {
        let mut records: Vec<_> = (0..50_i64)
            .map(|i| {
                reading(
                    &format!("line-{}", i % 2),
                    NOW - HOUR + chunk * 60_000 + i * 1000,
                )
            })
            .collect();
        records.push(life(
            "line-0",
            NOW - HOUR + chunk * 60_000,
            if chunk % 3 == 0 {
                SourceTransition::Failed(epoch())
            } else {
                SourceTransition::Opened
            },
        ));
        records.push(gap(
            "line-1",
            NOW - HOUR + chunk * 60_000 - 2_000,
            NOW - HOUR + chunk * 60_000,
        ));
        store.append(records).await.unwrap();
        while !follower
            .advance(&mut live, &store, page)
            .await
            .unwrap()
            .caught_up
        {}
        let _ = live.views(NOW);
    }
    let mut rebuilt = Flows::new(settings());
    let mut again = Follower::default();
    while !again
        .advance(&mut rebuilt, &store, Limit::new(1000).unwrap())
        .await
        .unwrap()
        .caught_up
    {}
    assert_eq!(rebuilt, live);
    assert_eq!(rebuilt.views(NOW), live.views(NOW));
    assert!(live.view("line-0", NOW).unwrap().reconnects_24h > 0);
}

#[test]
fn kept_flows_resume_to_what_reading_everything_gives() {
    // Audit N11: a start takes up the kept side and reads only what came after it.
    let records: Vec<Record> = (0..600)
        .map(|i| {
            reading(
                if i % 3 == 0 { "press-1" } else { "press-2" },
                NOW + i * 700,
            )
        })
        .collect();
    let mut chain = Chain::new(LogId::raw(EdgeId::new("edge-a").unwrap()));
    let sealed: Vec<_> = records
        .into_iter()
        .map(|r| chain.append(r).unwrap())
        .collect();
    let (before, after) = sealed.split_at(300);
    let mut whole = Flows::new(settings());
    let mut first = Flows::new(settings());
    for e in before {
        whole.feed(e);
        first.feed(e);
    }
    let mut resumed = Flows::new(settings());
    assert!(resumed.resume(&first.save()));
    for e in after {
        whole.feed(e);
        resumed.feed(e);
    }
    assert_eq!(resumed, whole);
    let mut other = Flows::new(FlowSettings {
        rate_window_s: settings().rate_window_s + 1,
        ..settings()
    });
    assert!(!other.resume(&first.save()));
}

#[test]
fn reporting_receipts_keep_input_count_and_exact_latest_receive_time() {
    let Record::RawPayload(last) = reading("press-1", NOW - 1000) else {
        panic!("fixture")
    };
    let receipt = kyubi_observation_contract::testing::receipt(last, 27);
    // The first partial second is deliberately excluded by the existing rate view.
    // Start this source before the measured window, then place all 27 received values in it.
    let view = fed(vec![
        reading("press-1", NOW - 20_000),
        Record::of(&receipt).unwrap(),
    ])
    .view("press-1", NOW)
    .unwrap();
    assert_eq!(view.window_readings, 27);
    assert_eq!(view.last_reading_ms, Some(NOW - 1000));
}
