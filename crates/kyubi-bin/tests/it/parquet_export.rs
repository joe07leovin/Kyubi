//! Exercise the normal export command against a rolled-over disposable WAL.
#![allow(clippy::unwrap_used)]

use kyubi_core::{
    ChannelAddress, DataGap, DeviceId, GapCause, LogStore, MonoNs, Payload, PayloadEncoding,
    QualityClass, RawReading, Record, RunId, SeqId, SourceChannel, SourceQuality, TimestampMs,
    testing::{RecordingAlarms, sample_log},
};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter, framed_len, header::SEGMENT_HEADER_LEN};
use std::{path::Path, process::Command, sync::Arc};

fn export(log: &Path, start: SeqId, destination: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .args(["export-parquet", "--log"])
        .arg(log)
        .args([
            "--from",
            &start.to_string(),
            "--batch-rows",
            &SeqId::FIRST.to_string(),
        ])
        .arg(destination)
        .output()
        .unwrap()
}

#[tokio::test]
async fn exports_only_acknowledged_sealed_segments_and_rebuilds_the_same_file() {
    // The exports role's command; a profile without it answers as tests/profiles.rs checks.
    let profiles: toml::Table = toml::from_str(include_str!("../../profiles.toml")).unwrap();
    let roles = &profiles["profiles"][env!("KYUBI_PROFILE")]["roles"];
    if !roles
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r.as_str() == Some("exports"))
    {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let log = temp.path().join("raw");
    let channel = SourceChannel {
        device: DeviceId::new("fixture").unwrap(),
        adapter: "fixture".into(),
        address: ChannelAddress::new("s=temperature").unwrap(),
        encoding: PayloadEncoding::I64Be,
    };
    let time = TimestampMs::new(i64::default());
    let gap = Record::DataGap(DataGap {
        channel: channel.id(),
        cause: GapCause::Disconnected,
        last_seen: time,
        detected_at: time,
        lost: None,
    });
    let records = vec![
        Record::RawPayload(RawReading {
            channel,
            payload: Payload::from(i64::MIN.to_be_bytes().to_vec()),
            run: RunId::new(SeqId::FIRST.get()),
            t_wall: time,
            t_mono: MonoNs::new(u64::default()),
            t_origin: Some(time),
            source_id: None,
            source_quality: Some(SourceQuality {
                class: QualityClass::Good,
                native: None,
            }),
            late: None,
        }),
        gap,
    ];
    let batch_bytes = records.iter().map(framed_len).sum();
    let cfg = WalConfig::builder(
        &log,
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .max_batch_bytes(batch_bytes)
    .max_segment_bytes(u64::try_from(SEGMENT_HEADER_LEN + batch_bytes).unwrap())
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut wal = WalWriter::<Sealing>::open(cfg).await.unwrap();
    let first = wal.append(records.clone()).await.unwrap();
    let successor = wal.append(records).await.unwrap();
    wal.close().await.unwrap();

    let one = temp.path().join("one.parquet");
    let two = temp.path().join("two.parquet");
    let active = temp.path().join("active.parquet");
    let result = export(&log, first.first().unwrap().id(), &one);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        export(&log, first.first().unwrap().id(), &two)
            .status
            .success()
    );
    assert_eq!(std::fs::read(&one).unwrap(), std::fs::read(&two).unwrap());
    assert!(
        !export(&log, successor.first().unwrap().id(), &active)
            .status
            .success()
    );
    assert!(!active.exists());
    assert!(
        !export(&log, first.first().unwrap().id(), &one)
            .status
            .success()
    );

    {
        use kyubi_security::keys::KeyProvider as _;
        let state = temp.path().join("site-state");
        let config = temp.path().join("channels.toml");
        let encrypted = temp.path().join("export.envelope");
        let opened = temp.path().join("opened.parquet");
        kyubi_security::keys::StoreKeys::new(state.join("secrets"))
            .issue_recovery()
            .unwrap();
        std::fs::write(
            temp.path().join("encryption.toml"),
            "encrypt = true\nrotate_days = 0\n",
        )
        .unwrap();
        let at_site = || {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_kyubi"));
            cmd.arg("--config").arg(&config).arg("--state").arg(&state);
            cmd
        };
        let result = at_site()
            .args(["export-parquet", "--log"])
            .arg(&log)
            .args(["--from", "1", "--batch-rows", "1"])
            .arg(&encrypted)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let said = String::from_utf8(result.stdout).unwrap();
        assert!(said.contains("Kyubi encrypted envelope") && said.contains("keys open-file"));
        assert!(
            std::fs::read(&encrypted)
                .unwrap()
                .starts_with(kyubi_collector::at_rest::STREAM_MAGIC)
        );
        let result = at_site()
            .args(["keys", "open-file"])
            .arg(&encrypted)
            .arg(&opened)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(std::fs::read(opened).unwrap(), std::fs::read(&one).unwrap());
    }

    {
        let python = std::env::var_os("KYUBI_PARQUET_DUCKDB_PYTHON").unwrap_or_else(|| {
            panic!("set KYUBI_PARQUET_DUCKDB_PYTHON to Python with duckdb installed")
        });
        let check = Command::new(python)
            .args([
                "-c",
                r#"
import duckdb, sys
rows = duckdb.connect().execute(
    'SELECT log, record, hash, value_i64, quality, gap_cause FROM read_parquet(?) ORDER BY record',
    [sys.argv[1]],
).fetchall()
log, start, reading_hash, gap_hash, value, cause = sys.argv[2:]
assert rows == [
    (log, int(start), bytes.fromhex(reading_hash), int(value), 'good', None),
    (log, int(start) + 1, bytes.fromhex(gap_hash), None, 'gap', int(cause)),
], rows
"#,
            ])
            .arg(&one)
            .args([
                sample_log().to_string(),
                first.first().unwrap().id().to_string(),
                first.first().unwrap().hash().to_string(),
                first.last().unwrap().hash().to_string(),
                i64::MIN.to_string(),
                GapCause::Disconnected.code().to_string(),
            ])
            .output()
            .unwrap();
        assert!(
            check.status.success(),
            "{}",
            String::from_utf8_lossy(&check.stderr)
        );
    }
}
