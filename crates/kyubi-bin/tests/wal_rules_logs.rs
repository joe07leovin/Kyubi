//! Real filesystem proof: these logs own independent manifests and raw is unchanged.
//! On overlay storage this must fail UnsafeStorage, for the laptop reviewer to run.
use kyubi_core::testing::{RecordingAlarms, sample_log, sealed_chain};
use kyubi_core::{Hash32, Limit, LogId, LogKind, LogStore, RowReader};
use kyubi_rules_contract::rules::{
    Bytes, RuleDefinition, RuleId, RulesRecord, Tick, definition_hash, tests_digest,
};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::sync::Arc;

#[tokio::test]
async fn rules_and_definitions_roundtrip_beside_unchanged_raw()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let raw = sample_log();
    let raw_record = sealed_chain(&raw, 1)[0].record().clone();
    let records = [
        raw_record,
        RulesRecord::Tick(Tick {
            event_time: 1,
            positions: vec![],
        })
        .into_record()?,
        RulesRecord::RuleDefinition(RuleDefinition {
            rule_id: RuleId::new("rule")?,
            version: 1,
            previous: None,
            canonical: Bytes(b"canonical".to_vec()),
            def_hash: definition_hash(b"canonical"),
            tests_digest: tests_digest(b"tests"),
            author: "reviewer".into(),
            reason: "fixture".into(),
        })
        .into_record()?,
    ];
    let mut raw_hash = Hash32::from_bytes([0; 32]);
    for (kind, record) in [LogKind::Raw, LogKind::Rules, LogKind::Definitions]
        .into_iter()
        .zip(records)
    {
        let log = LogId {
            edge: raw.edge.clone(),
            kind,
        };
        let config = WalConfig::builder(
            directory.path().join(kind.as_str()),
            log.clone(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("test fixture")
        .build()?;
        let mut writer = WalWriter::<Sealing>::open(config.clone()).await?;
        let sealed = writer.append(vec![record]).await?;
        if kind == LogKind::Raw {
            raw_hash = *sealed[0].hash();
        }
        writer.close().await?;
        let reader = WalReader::open_detached(config)?;
        let rows = reader.rows_since(None, Limit::new(10)?).await?;
        assert_eq!(rows, sealed);
        kyubi_core::verify(&log, rows)?;
    }
    // The Python rollback entry point requires an explicitly supplied pre-change binary.
    // Reuse this real WAL fixture; never manufacture storage evidence or bypass policy.
    if let Some(binary) = std::env::var_os("KYUBI_ROLLBACK_BINARY") {
        let root = directory.path().to_owned();
        let edge = raw.edge.to_string();
        tokio::task::spawn_blocking(move || older_reads_raw(&binary, &root, &edge)).await??;
    }
    let site_path = directory.path().join("site.toml");
    tokio::task::spawn_blocking(move || {
        std::fs::write(site_path, "site='site'\nrules_log_dir='rules'\ndefinitions_log_dir='definitions'\nrules_pack_dir='packs'\n")
    }).await??;
    let config = WalConfig::builder(
        directory.path().join("raw"),
        raw,
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("test fixture")
    .build()?;
    let reader = WalReader::open_detached(config)?;
    let rows = reader.rows_since(None, Limit::new(10)?).await?;
    assert_eq!(rows.len(), 1);
    assert_eq!(*rows[0].hash(), raw_hash);
    Ok(())
}

fn older_reads_raw(
    binary: &std::ffi::OsStr,
    root: &std::path::Path,
    edge: &str,
) -> Result<(), std::io::Error> {
    let config = root.join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid={edge:?}\nlog_dir={:?}\nstate_dir={:?}\n",
            root.join("raw"),
            root.join("state")
        ),
    )?;
    let run = |operation: &str| -> Result<Vec<u8>, std::io::Error> {
        let mut command = std::process::Command::new(binary);
        command.arg("--config").arg(&config).arg(operation);
        if operation == "read" {
            command.args(["--json", "--last", "1"]);
        }
        let output = command.output()?;
        if !output.status.success() {
            return Err(std::io::Error::other(
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ));
        }
        Ok(output.stdout)
    };
    let before = run("read")?;
    let reading: serde_json::Value = serde_json::from_slice(&before)?;
    assert_eq!(
        reading["record"], 1,
        "older binary must read the sealed raw record"
    );
    std::fs::write(
        root.join("site.toml"),
        "site='site'\nrules_log_dir='rules'\ndefinitions_log_dir='definitions'\nrules_pack_dir='packs'\n",
    )?;
    assert_eq!(run("read")?, before, "site.toml must not change raw reads");
    assert!(!run("verify")?.is_empty(), "older binary must verify raw");
    Ok(())
}
