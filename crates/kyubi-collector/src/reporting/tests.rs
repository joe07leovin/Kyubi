#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_core::*;
use kyubi_observation_contract::message_count;
use kyubi_wal::{BatchPolicy, LogMode, Sealing, WalConfig, WalWriter};
use proptest::prelude::*;
use std::sync::Arc;
fn policy(text: &str) -> Policy {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join(policy::FILE), text).unwrap();
    Policy::load(
        &temp.path().join("channels.toml"),
        std::num::NonZeroUsize::new(1 << 20).unwrap(),
        Default::default(),
    )
    .unwrap()
}
fn folder(text: &str) -> Folder {
    Folder::new(policy(text))
}
fn reading(value: u64, ms: u64) -> RawReading {
    RawReading {
        channel: SourceChannel {
            device: DeviceId::new("fixture").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new("point").unwrap(),
            encoding: PayloadEncoding::U64Be,
        },
        payload: Payload::from(value.to_be_bytes().to_vec()),
        run: RunId::new(7),
        t_wall: TimestampMs::new(ms as i64),
        t_mono: MonoNs::new(ms * 1_000_000),
        t_origin: None,
        source_id: None,
        source_quality: Some(SourceQuality {
            class: QualityClass::Good,
            native: Some(0),
        }),
        late: None,
    }
}
fn budget() -> BatchPolicy {
    BatchPolicy {
        max_records: 4096,
        max_bytes: 1 << 24,
        max_wait: std::time::Duration::from_millis(50),
    }
}
fn apply(folder: &mut Folder, batch: Vec<Record>, head: &mut Option<SeqId>) -> Vec<Record> {
    let plan = folder.plan(batch, *head, budget()).unwrap();
    let records = plan.records.clone();
    *head = Some(SeqId::new(head.map_or(0, SeqId::get) + records.len() as u64).unwrap());
    folder.commit(plan);
    records
}
fn count(records: &[Record]) -> u64 {
    records.iter().map(|r| message_count(r).unwrap()).sum()
}
fn raw(records: &[Record]) -> usize {
    records
        .iter()
        .filter(|r| matches!(r, Record::RawPayload(_)))
        .count()
}
proptest! {
    #[test]
    fn reporting_deadband_heartbeat_property(values in prop::collection::vec(0u16..1000,1..128), absolute in 0u16..40, percent in 0u8..25, heartbeat in 1u64..50) {
        let text=format!("[defaults]\nabsolute={}\npercent={}\nunit='fixture-unit'\nheartbeat_ms={}\n",absolute,percent,heartbeat);
        let mut folder=folder(&text);let mut head=None;let mut baseline=None;let mut expected=0;
        let records=apply(&mut folder,values.iter().enumerate().map(|(ms,v)|Record::RawPayload(reading(u64::from(*v),ms as u64))).collect(),&mut head);
        for (ms,value) in values.iter().enumerate() {
            let value=u64::from(*value);
            let seal=baseline.is_none_or(|(old,time):(u64,usize)|ms-time>=heartbeat as usize || value.abs_diff(old) as f64 > f64::from(absolute).max(old as f64*f64::from(percent)/100.0));
            if seal {baseline=Some((value,ms));expected+=1;}
        }
        prop_assert_eq!(raw(&records),expected);prop_assert_eq!(count(&records),values.len() as u64);
    }
}
#[test]
fn reporting_quality_gap_restart_and_failed_plan_never_hide_readings() {
    let mut f = folder("");
    let mut head = None;
    let first = Record::RawPayload(reading(10, 0));
    // A prepared but failed append cannot advance a baseline or consume a count.
    let plan = f.plan(vec![first.clone()], head, budget()).unwrap();
    drop(plan);
    assert_eq!(raw(&apply(&mut f, vec![first.clone()], &mut head)), 1);
    let mut bad = reading(10, 2);
    bad.source_quality.as_mut().unwrap().native = Some(1);
    let mut restarted = bad.clone();
    restarted.run = RunId::new(8);
    let gap = DataGap {
        channel: reading(10, 0).channel.id(),
        last_seen: TimestampMs::new(2),
        detected_at: TimestampMs::new(3),
        cause: GapCause::Disconnected,
        lost: None,
    };
    let rows = apply(
        &mut f,
        vec![
            Record::RawPayload(reading(10, 1)),
            Record::RawPayload(bad.clone()),
            Record::DataGap(gap),
            Record::RawPayload(bad),
            Record::RawPayload(restarted),
        ],
        &mut head,
    );
    assert_eq!(raw(&rows), 3);
    assert_eq!(count(&rows), 4);
    assert!(rows[0].open::<FoldedReadings>().is_some());
    let mut fresh = folder("");
    assert_eq!(raw(&apply(&mut fresh, vec![first], &mut None)), 1);
}
#[test]
fn reporting_counts_ids_exact_latest_and_large_integers() {
    let mut f = folder("");
    let mut head = None;
    let mut inputs: Vec<_> = (0..20)
        .map(|ms| {
            let mut r = reading(u64::MAX, ms);
            r.source_id = Some(SourceMessageId::new(format!("message-{ms}")).unwrap());
            Record::RawPayload(r)
        })
        .collect();
    inputs.push(Record::RawPayload(reading(u64::MAX - 1, 20)));
    let records = apply(&mut f, inputs, &mut head);
    assert_eq!(raw(&records), 2);
    assert_eq!(count(&records), 21);
    let receipt = records[1].open::<FoldedReadings>().unwrap().unwrap();
    assert_eq!(receipt.count, 19);
    assert_eq!(receipt.message_ids.len(), 19);
    assert_eq!(receipt.last, reading_with_id(19));
    fn reading_with_id(ms: u64) -> RawReading {
        let mut r = reading(u64::MAX, ms);
        r.source_id = Some(SourceMessageId::new(format!("message-{ms}")).unwrap());
        r
    }
}
#[test]
fn reporting_capacity_and_expanded_batch_keep_complete_input() {
    let mut f = folder("[limits]\npoints=1\ncompare_bytes=16\n");
    let mut head = None;
    let one = Record::RawPayload(reading(5, 0));
    apply(&mut f, vec![one], &mut head);
    let next = Record::RawPayload(reading(5, 1));
    let mut tight = budget();
    tight.max_bytes = kyubi_wal::batcher::framed_len(&next);
    let plan = f.plan(vec![next.clone()], head, tight).unwrap();
    assert_eq!(plan.records, vec![next]);
    assert!(plan.reset);
    let mut other = reading(5, 2);
    other.channel.address = ChannelAddress::new("other").unwrap();
    let rows = apply(
        &mut f,
        vec![Record::RawPayload(other.clone()), Record::RawPayload(other)],
        &mut head,
    );
    assert_eq!(raw(&rows), 2);
    assert_eq!(count(&rows), 2);
}
#[test]
fn reporting_point_overrides_and_invalid_settings_fail_closed() {
    let p = policy(
        "[[point]]\ndevice='fixture'\nadapter='fixture'\naddress='point'\npercent=10\nheartbeat_ms=9\n",
    );
    assert_eq!(p.band(reading(0, 0).channel.id()).percent, 10.0);
    for input in [
        "[defaults]\nabsolute=-1",
        "[defaults]\nheartbeat_ms=0",
        "[defaults]\nabsolute=1",
        "[limits]\npoints=0",
        "[[point]]\ndevice='fixture'\nadapter='fixture'\naddress='point'\nunknown=1",
        "[defaults]\npercent=nan",
    ] {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join(policy::FILE), input).unwrap();
        assert!(
            Policy::load(
                &temp.path().join("channels.toml"),
                std::num::NonZeroUsize::new(1 << 20).unwrap(),
                Default::default()
            )
            .is_err(),
            "{input}"
        );
    }
}
#[tokio::test]
async fn reporting_million_repeats_are_counted_on_real_disk_and_old_logs_read() {
    use kyubi_core::testing::{RecordingAlarms, sample_log};
    const TOTAL: u64 = 1_000_000;
    const BATCH: u64 = 1024;
    let temp = tempfile::tempdir().unwrap();
    let mut sizes = Vec::new();
    for folded in [false, true] {
        let dir = temp.path().join(if folded { "folded" } else { "before" });
        let config = WalConfig::builder(
            &dir,
            sample_log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("disposable repeat accounting soak")
        .compression(folded.then_some(3))
        .max_batch_records(4096)
        .max_batch_bytes(1 << 24)
        .build()
        .unwrap();
        let mut w = WalWriter::<Sealing>::open(config.clone()).await.unwrap();
        let mut f = folder("[defaults]\nheartbeat_ms=2000000\n");
        if folded {
            w.append(vec![f.policy_record().unwrap()]).await.unwrap();
        }
        let mut sent = 0;
        while sent < TOTAL {
            let end = (sent + BATCH).min(TOTAL);
            let batch = (sent..end)
                .map(|n| Record::RawPayload(reading(42, n)))
                .collect();
            if folded {
                let plan = f.plan(batch, w.head().map(|h| h.id()), budget()).unwrap();
                w.append(plan.records.clone()).await.unwrap();
                f.commit(plan);
            } else {
                w.append(batch).await.unwrap();
            }
            sent = end;
        }
        w.close().await.unwrap();
        // Reopen without compression enabled: both old and compressed records read transparently.
        let reader = kyubi_wal::WalReader::open_detached(config).unwrap();
        let mut received = 0;
        let mut changes = 0;
        let mut head = None;
        reader
            .visit_since_blocking(None, |e| {
                head = Some(match head {
                    None => verify(&sample_log(), [&e]).unwrap().unwrap(),
                    Some(h) => verify_from(h, [&e]).unwrap(),
                });
                received += message_count(e.record()).unwrap();
                changes += usize::from(matches!(e.record(), Record::RawPayload(_)));
                true
            })
            .unwrap();
        assert_eq!(received, TOTAL);
        assert!(head.is_some());
        if folded {
            assert_eq!(changes, 1);
        }
        let bytes = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.file_type().unwrap().is_file())
            .map(|e| e.metadata().unwrap().len())
            .sum::<u64>();
        sizes.push(bytes);
    }
    assert!(sizes[1] < sizes[0] / 10, "{sizes:?}");
    use std::io::Write;
    writeln!(std::io::stdout(),"STORE SOAK: sent={TOTAL}, verified={TOTAL}, before={} bytes ({:.3} B/message), after={} bytes ({:.3} B/message)",sizes[0],sizes[0] as f64/TOTAL as f64,sizes[1],sizes[1] as f64/TOTAL as f64).unwrap();
}

#[test]
fn reporting_units_from_packs_and_json_time_are_compared_without_protocol_rules() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("units")).unwrap();
    std::fs::write(temp.path().join("units/fixture.toml"),"id='fixture'\n[[units]]\ncode='base'\nmeasures='heat'\nfactor=1.0\noffset=0.0\n[[units]]\ncode='scaled'\nmeasures='heat'\nfactor=2.0\noffset=10.0\n").unwrap();
    std::fs::write(temp.path().join(policy::FILE),"[defaults]\nabsolute=4.0\nunit='base'\nmeasure='heat'\n[units]\ndirectory='units'\npacks=['fixture']\n").unwrap();
    let p = Policy::load(
        &temp.path().join("channels.toml"),
        std::num::NonZeroUsize::new(1 << 20).unwrap(),
        Default::default(),
    )
    .unwrap();
    let mut f = Folder::new(p);
    let mut head = None;
    let inputs=[(10,0),(11,1),(12,2),(13,3)].into_iter().map(|(value,ms)|{
        let mut r=reading(value,ms);r.channel.encoding=PayloadEncoding::Json;
        r.payload=serde_json::to_vec(&serde_json::json!({"key":"point","value":value,"unit":"scaled","time_ms":ms,"topic":"fixture/point"})).unwrap().into();Record::RawPayload(r)
    }).collect();
    let rows = apply(&mut f, inputs, &mut head);
    assert_eq!(raw(&rows), 2);
    assert_eq!(count(&rows), 4);
}
#[test]
fn reporting_late_values_clock_regression_and_opaque_values_are_never_invented() {
    let mut f = folder("");
    let mut head = None;
    let mut a = reading(10, 2);
    a.channel.encoding = PayloadEncoding::Bytes;
    a.payload = vec![0, 255, 0].into();
    let mut b = a.clone();
    b.t_mono = MonoNs::new(1);
    b.t_wall = TimestampMs::new(0);
    let mut late = a.clone();
    late.late = Some(LateDelivery::Operator {
        operator: ActorId::new("fixture").unwrap(),
        reason: LateReason::new("fixture").unwrap(),
    });
    let rows = apply(
        &mut f,
        vec![
            Record::RawPayload(a.clone()),
            Record::RawPayload(a.clone()),
            Record::RawPayload(b),
            Record::RawPayload(late.clone()),
            Record::RawPayload(late),
            Record::RawPayload(a),
        ],
        &mut head,
    );
    assert_eq!(raw(&rows), 5);
    assert_eq!(count(&rows), 6);
}

#[test]
fn reporting_clock_backwards_between_batches_starts_a_new_baseline() {
    let mut f = folder("");
    let mut head = None;
    apply(&mut f, vec![Record::RawPayload(reading(5, 0))], &mut head);
    apply(&mut f, vec![Record::RawPayload(reading(5, 100))], &mut head);
    assert_eq!(
        raw(&apply(
            &mut f,
            vec![Record::RawPayload(reading(5, 50))],
            &mut head
        )),
        1
    );
}
#[tokio::test]
async fn reporting_failed_disk_write_keeps_count_pending_and_position_unacknowledged() {
    use kyubi_core::testing::{RecordingAlarms, replay_all, sample_log};
    use kyubi_wal::testing::{Fault, FaultyStorage};
    let temp = tempfile::tempdir().unwrap();
    let faults = FaultyStorage::new();
    faults.set_filesystem("ext4");
    let config = WalConfig::builder(
        temp.path(),
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("disposable failed batch")
    .storage(Arc::new(faults.clone()))
    .build()
    .unwrap();
    let mut w = WalWriter::<Sealing>::open(config).await.unwrap();
    let mut f = folder("");
    let first = f
        .plan(vec![Record::RawPayload(reading(5, 0))], None, budget())
        .unwrap();
    w.append(first.records.clone()).await.unwrap();
    f.commit(first);
    let position = Record::SourcePosition(kyubi_core::source_position::SourcePosition {
        device: DeviceId::new("fixture").unwrap(),
        origin: Hash32::from_bytes([0; 32]),
        token: "batch-2".into(),
        at: TimestampMs::new(5),
    });
    let batch = vec![
        Record::RawPayload(reading(5, 1)),
        Record::RawPayload(reading(5, 2)),
        position.clone(),
    ];
    let head = w.head();
    let failed = f
        .plan(batch.clone(), head.map(|h| h.id()), budget())
        .unwrap();
    faults.inject(Fault::PartialWrite { written: 1 });
    assert!(w.append(failed.records).await.is_err());
    assert_eq!(w.head(), head);
    let retry = f.plan(batch, w.head().map(|h| h.id()), budget()).unwrap();
    assert_eq!(count(&retry.records), 2);
    assert_eq!(retry.records.last(), Some(&position));
    w.append(retry.records.clone()).await.unwrap();
    f.commit(retry);
    let reader = w.reader();
    w.close().await.unwrap();
    let rows = replay_all(&reader, SeqId::FIRST).await;
    verify(&sample_log(), &rows).unwrap();
    assert_eq!(
        rows.iter()
            .map(|e| message_count(e.record()).unwrap())
            .sum::<u64>(),
        3
    );
    assert_eq!(
        rows.iter()
            .filter(|e| matches!(e.record(), Record::SourcePosition(_)))
            .count(),
        1
    );
}

#[tokio::test]
async fn reporting_runtime_counts_received_inputs_instead_of_physical_frames() {
    use kyubi_core::testing::{RecordingAlarms, sample_log};
    let temp = tempfile::tempdir().unwrap();
    let config = WalConfig::builder(
        temp.path(),
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("disposable runtime counter fixture")
    .build()
    .unwrap();
    let mut w = WalWriter::<Sealing>::open(config).await.unwrap();
    let receipt = kyubi_observation_contract::testing::receipt(reading(5, 1), 27);
    let counters = crate::run::Counters::default();
    crate::run::append(
        &mut w,
        vec![
            Record::RawPayload(reading(5, 0)),
            Record::of(&receipt).unwrap(),
        ],
        &crate::run_backfill::Recent::default(),
        &counters,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        counters.values.load(std::sync::atomic::Ordering::Relaxed),
        28
    );
    assert_eq!(w.head().unwrap().id().get(), 2);
    w.close().await.unwrap();
}
