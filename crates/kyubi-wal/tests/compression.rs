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
