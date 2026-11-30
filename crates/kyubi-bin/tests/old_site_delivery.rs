#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! An old command frame whose site follows the body, kept in a WAL and read by a sink: with
//! the owners the program passes, it is delivered with its exact site, never refused; a reader
//! given no owners says the site is unknown and the row is refused, never guessed.
use std::sync::Arc;

use kyubi_adapter_contract::adapter_sink::{decode_delivery, to_delivery};
use kyubi_command_contract::command::CommandAudit;
use kyubi_core::testing::RecordingAlarms;
use kyubi_core::{EdgeId, Envelope, KindOwners, Limit, LogId, LogImport, RecordKind};
use kyubi_wal::{LogMode, WalConfig, WalReader, WalWriter, writer::Importing};

fn log() -> LogId {
    LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
}

fn old_envelopes(owners: &KindOwners) -> Vec<Envelope> {
    include_str!("../../kyubi-core/tests/fixtures/log-before-open-records.txt")
        .lines()
        .map(|line| {
            let hex = line.split_once('\t').unwrap().0;
            let bytes: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            Envelope::decode_old(&bytes, owners).unwrap()
        })
        .collect()
}

fn config(dir: &std::path::Path, mode: LogMode, owners: &KindOwners) -> WalConfig {
    WalConfig::builder(dir, log(), mode, Arc::new(RecordingAlarms::new()))
        .owners(owners.clone())
        .allow_unsafe_storage(true)
        .plaintext("test fixture")
        .build()
        .unwrap()
}

#[tokio::test]
async fn an_old_site_bearing_command_frame_reaches_a_sink_with_its_exact_site() {
    let owners: KindOwners = Arc::new(
        kyubi_command_contract::owners()
            .into_iter()
            .chain(kyubi_context_contract::owners())
            .chain(kyubi_history_contract::owners())
            .chain(kyubi_adapter_contract::owners())
            .collect(),
    );
    let dir = tempfile::tempdir().unwrap();
    let mut writer = WalWriter::<Importing>::open(config(dir.path(), LogMode::Import, &owners))
        .await
        .unwrap();
    for chunk in old_envelopes(&owners).chunks(64) {
        writer.import(chunk.to_vec()).await.unwrap();
    }
    writer.close().await.unwrap();
    let site = EdgeId::new("plant-one").unwrap();
    let limit = Limit::new(1000).unwrap();

    // The program's readers: owners passed, so the old site is read exactly and delivered.
    let reader = WalReader::open_detached(config(dir.path(), LogMode::Import, &owners)).unwrap();
    let rows = reader.rows_since_blocking(None, limit).unwrap();
    assert_eq!(rows.len(), 240);
    let (bytes, hints) = to_delivery(&rows);
    assert!(!hints.is_empty(), "old frames travel with their layout");
    let delivered = decode_delivery(&bytes, &hints).unwrap();
    let mut old_commands = 0;
    for envelope in &delivered {
        // The site every output's row is keyed by, as the record names it.
        let sealed_site = envelope.site(&log()).unwrap().to_string();
        if CommandAudit::is(&envelope.kind()) && envelope.assigned_site().is_some() {
            old_commands += 1;
            assert_eq!(sealed_site, site.as_str());
            assert!(envelope.open::<CommandAudit>().unwrap().is_ok());
        }
    }
    assert!(old_commands > 0);
    assert_eq!(delivered, rows);

    // A reader given no owners: the same frames verify, the site is unknown, the row refused.
    let blind =
        WalReader::open_detached(config(dir.path(), LogMode::Import, &KindOwners::default()))
            .unwrap();
    let blind_rows = blind.rows_since_blocking(None, limit).unwrap();
    kyubi_core::verify(&log(), &blind_rows).unwrap();
    let unknown: Vec<_> = blind_rows.iter().filter(|e| e.site_unknown()).collect();
    assert!(unknown.len() >= old_commands);
    for envelope in unknown {
        assert!(envelope.site(&log()).is_err());
    }
}
