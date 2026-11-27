//! Storage compression preserves logical records, seeks and exact sealed evidence.
#![allow(clippy::unwrap_used)]
use kyubi_core::testing::{RecordingAlarms, replay_all, sample_log};
use kyubi_core::*;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::sync::Arc;
fn record(n: u64) -> Record {
    Record::RawPayload(RawReading {
        channel: SourceChannel {
            device: DeviceId::new("fixture").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new("repeatable".repeat(32)).unwrap(),
            encoding: PayloadEncoding::Utf8,
        },
        payload: Payload::from(format!("{}-{n}", "repeatable value ".repeat(1024)).into_bytes()),
        run: RunId::new(1),
        t_wall: TimestampMs::new(n as i64),
        t_mono: MonoNs::new(n),
        t_origin: None,
        source_id: None,
        source_quality: None,
        late: None,
    })
}
fn config(dir: &std::path::Path, level: Option<i32>) -> WalConfig {
    WalConfig::builder(
        dir,
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("disposable codec fixture")
    .compression(level)
    .max_segment_bytes(20500)
    .max_batch_bytes(20000)
    .index_stride(2)
    .build()
    .unwrap()
}
#[tokio::test]
async fn compressed_segments_rotate_seek_verify_and_read_old_uncompressed_records() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut old = WalWriter::<Sealing>::open(config(dir, None)).await.unwrap();
    old.append(vec![record(0)]).await.unwrap();
    old.close().await.unwrap();
    let mut w = WalWriter::<Sealing>::open(config(dir, Some(3)))
        .await
        .unwrap();
    let wanted: Vec<_> = (1..41).map(record).collect();
    let mut appended = Vec::new();
    for value in &wanted {
        appended.extend(w.append(vec![value.clone()]).await.unwrap());
    }
    assert!(appended.iter().all(|e| {
        e.stored()
            .open::<kyubi_wal::compression::Compressed>()
            .is_some()
    }));
    w.close().await.unwrap();
    let reader = WalReader::open_detached(config(dir, None)).unwrap();
    let rows = replay_all(&reader, SeqId::FIRST).await;
    assert_eq!(
        rows.iter().map(|e| e.record().clone()).collect::<Vec<_>>(),
        [vec![record(0)], wanted].concat()
    );
    verify(&sample_log(), &rows).unwrap();
    let page = reader
        .rows_since_blocking(Some(SeqId::new(19).unwrap()), Limit::new(2).unwrap())
        .unwrap();
    assert_eq!(page[0].id().get(), 20);
    assert_eq!(page[0].record(), &record(19));
    assert_eq!(page[0].to_bytes(), rows[19].to_bytes());
    assert!(
        std::fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "seg"))
            .count()
            > 1
    );
}
#[test]
fn compressed_malformed_bomb_nested_and_wrong_length_refuse_without_truncation() {
    use kyubi_wal::compression::{Compressed, open};
    let raw = record(1).to_bytes();
    let valid = Compressed {
        plain_bytes: raw.len() as u32,
        bytes: zstd::bulk::compress(&raw, 3).unwrap(),
    };
    assert_eq!(open(&Record::of(&valid).unwrap()).unwrap(), record(1));
    for bad in [
        Compressed {
            plain_bytes: valid.plain_bytes - 1,
            ..valid.clone()
        },
        Compressed {
            plain_bytes: valid.plain_bytes + 1,
            ..valid.clone()
        },
        Compressed {
            plain_bytes: 1,
            bytes: zstd::bulk::compress(&vec![0; 1 << 20], 3).unwrap(),
        },
        Compressed {
            plain_bytes: 10,
            bytes: vec![1, 2, 3],
        },
    ] {
        let record = Record::of(&bad).unwrap();
        assert!(open(&record).is_err());
        let envelope = Envelope::seal(SeqId::FIRST, sample_log().genesis(), record);
        let mut frame = Vec::new();
        kyubi_wal::frame::encode_frame(&envelope, &mut frame).unwrap();
        assert!(
            matches!(
                kyubi_wal::frame::read_frame(&frame),
                Err(kyubi_wal::FormatError::Envelope(_))
            ),
            "complete malformed frame is fatal, never a torn tail"
        );
    }
    let nested = Record::of(&valid).unwrap().to_bytes();
    let wrapper = Compressed {
        plain_bytes: nested.len() as u32,
        bytes: zstd::bulk::compress(&nested, 3).unwrap(),
    };
    assert!(open(&Record::of(&wrapper).unwrap()).is_err());
    let oversized = Compressed {
        plain_bytes: kyubi_wal::frame::MAX_FRAME_PAYLOAD + 1,
        bytes: vec![1],
    };
    assert!(Record::of(&oversized).is_err());
}
#[tokio::test]
async fn compression_does_not_bypass_log_kind_admission_or_byte_budget() {
    let temp = tempfile::tempdir().unwrap();
    assert!(
        WalConfig::builder(
            temp.path(),
            sample_log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new())
        )
        .plaintext("fixture")
        .compression(Some(i32::MAX))
        .build()
        .is_err()
    );
    let config = WalConfig::builder(
        temp.path(),
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("fixture")
    .compression(Some(3))
    .max_batch_bytes(1024)
    .build()
    .unwrap();
    let mut w = WalWriter::<Sealing>::open(config).await.unwrap();
    assert!(w.append(vec![record(1)]).await.is_err());
    assert!(w.head().is_none());
    let malformed = Record::of(&kyubi_wal::compression::Compressed {
        plain_bytes: 10,
        bytes: vec![1, 2, 3],
    })
    .unwrap();
    assert!(w.append(vec![malformed]).await.is_err());
    assert!(w.head().is_none());
    let raw = record(1).to_bytes();
    let packed = Record::of(&kyubi_wal::compression::Compressed {
        plain_bytes: raw.len() as u32,
        bytes: zstd::bulk::compress(&raw, 3).unwrap(),
    })
    .unwrap();
    assert!(
        w.append(vec![packed]).await.is_err(),
        "precompressed input cannot bypass the logical byte budget"
    );
    assert!(w.head().is_none());
}

#[tokio::test]
async fn near_limit_incompressible_records_fall_back_and_round_trip_in_both_modes() {
    use kyubi_wal::frame::{FRAME_HEADER_LEN, MAX_FRAME_PAYLOAD};
    let mut reading = record(0).open::<RawReading>().unwrap().unwrap();
    reading.channel.address = ChannelAddress::new("entropy").unwrap();
    reading.channel.encoding = PayloadEncoding::Bytes;
    reading.payload = Payload::from(Vec::new());
    let log = sample_log();
    let empty = Envelope::seal(
        SeqId::FIRST,
        log.genesis(),
        Record::RawPayload(reading.clone()),
    );
    let mut payload = vec![0; MAX_FRAME_PAYLOAD as usize - empty.to_bytes().len()];
    // Deterministic xorshift64 fixture entropy, not keys or an operating policy.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for chunk in payload.chunks_mut(std::mem::size_of::<u64>()) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        chunk.copy_from_slice(&state.to_le_bytes()[..chunk.len()]);
    }
    reading.payload = Payload::from(payload);
    let wanted = Record::RawPayload(reading);
    let envelope = Envelope::seal(SeqId::FIRST, log.genesis(), wanted.clone());
    assert_eq!(envelope.to_bytes().len(), MAX_FRAME_PAYLOAD as usize);
    let plain = wanted.to_bytes();
    let packed = zstd::bulk::compress(&plain, 3).unwrap();
    assert!(
        packed.len() > MAX_FRAME_PAYLOAD as usize,
        "fixture must exercise expansion beyond the compressed-record bound"
    );
    let budget = MAX_FRAME_PAYLOAD as usize + FRAME_HEADER_LEN;
    for level in [None, Some(3)] {
        let temp = tempfile::tempdir().unwrap();
        let config = WalConfig::builder(
            temp.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("disposable near-limit codec fixture")
        .compression(level)
        .max_batch_bytes(budget)
        .max_segment_bytes((budget as u64) * 2)
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(config.clone()).await.unwrap();
        let sealed = writer
            .append(vec![wanted.clone()])
            .await
            .unwrap_or_else(|e| {
                panic!("valid raw frame must append with compression {level:?}: {e}")
            });
        assert_eq!(sealed.len(), 1);
        assert_eq!(sealed[0].record(), &wanted);
        assert_eq!(
            sealed[0].stored().to_bytes(),
            plain,
            "non-saving compression stays raw"
        );
        writer.close().await.unwrap();
        let reader = WalReader::open_detached(config).unwrap();
        let read = replay_all(&reader, SeqId::FIRST).await;
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].record(), &wanted);
        assert_eq!(read[0].to_bytes(), sealed[0].to_bytes());
        verify(&log, &read).unwrap();
    }
}
