use super::*;
use kyubi_core::{Limit, LogStore as _};
use kyubi_security::keys::{KeyProvider as _, StoreKeys};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::num::{NonZeroU32, NonZeroUsize};
use std::sync::Arc;

fn config(dir: &std::path::Path, cipher: Option<Arc<AtRest>>) -> WalConfig {
    let builder = WalConfig::builder(
        dir,
        kyubi_core::testing::sample_log(),
        LogMode::Sealing,
        Arc::new(crate::log_view::NoAlarms),
    );
    let builder = match cipher {
        Some(cipher) => builder.cipher(cipher),
        None => builder,
    };
    builder.build().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_log_is_encrypted_then_sealed_verifies_without_the_key_and_reads_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let keys = StoreKeys::with_rounds(dir.path().join("store"), NonZeroU32::MIN);
    keys.issue_recovery().unwrap();
    let ring = KeyRing::open_or_create(
        &dir.path().join("keyring.json"),
        &keys,
        NonZeroUsize::new(1 << 20).unwrap(),
        1,
    )
    .unwrap();
    let cipher = Arc::new(AtRest(ring));
    let log_dir = dir.path().join("log");
    // An old plaintext record first, then encrypted ones: both read.
    let mut plain = WalWriter::<Sealing>::open(config(&log_dir, None))
        .await
        .unwrap();
    let old = kyubi_core::testing::sample_records(1..2);
    plain.append(old.clone()).await.unwrap();
    plain.close().await.unwrap();
    let mut writer = WalWriter::<Sealing>::open(config(&log_dir, Some(cipher.clone())))
        .await
        .unwrap();
    let new = kyubi_core::testing::sample_records(2..5);
    let sealed = writer.append(new.clone()).await.unwrap();
    assert!(sealed.iter().all(|e| {
        e.record()
            .open::<kyubi_security::keyring::Encrypted>()
            .is_some()
    }));
    writer.close().await.unwrap();

    let page = Limit::new(100).unwrap();
    // Without the key: the chain verifies on read; records are ciphertext.
    let sealed_rows = WalReader::open_detached(config(&log_dir, None))
        .unwrap()
        .rows_since_blocking(None, page)
        .unwrap();
    assert_eq!(sealed_rows.len(), 4);
    assert_eq!(sealed_rows[0].record(), &old[0]);
    assert!(
        sealed_rows[1]
            .record()
            .open::<kyubi_security::keyring::Encrypted>()
            .is_some()
    );
    kyubi_core::verify(&kyubi_core::testing::sample_log(), sealed_rows.iter()).unwrap();
    // With the key: every record as written, positions and hashes the sealed ones.
    let opened = WalReader::open_detached(config(&log_dir, Some(cipher)))
        .unwrap()
        .rows_since_blocking(None, page)
        .unwrap();
    let records: Vec<_> = opened.iter().map(|e| e.record().clone()).collect();
    assert_eq!(records, [old, new].concat());
    assert_eq!(
        opened.iter().map(|e| *e.hash()).collect::<Vec<_>>(),
        sealed_rows.iter().map(|e| *e.hash()).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_without_the_key_is_told_plainly_and_given_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let keys = StoreKeys::with_rounds(dir.path().join("store"), NonZeroU32::MIN);
    keys.issue_recovery().unwrap();
    let limit = NonZeroUsize::new(1 << 20).unwrap();
    let ring = KeyRing::open_or_create(&dir.path().join("keyring.json"), &keys, limit, 1).unwrap();
    let log_dir = dir.path().join("log");
    let mut writer = WalWriter::<Sealing>::open(config(&log_dir, Some(Arc::new(AtRest(ring)))))
        .await
        .unwrap();
    writer
        .append(kyubi_core::testing::sample_records(1..3))
        .await
        .unwrap();
    writer.close().await.unwrap();
    // Another site's ring (its own data keys) cannot open these records.
    let other = StoreKeys::with_rounds(dir.path().join("other"), NonZeroU32::MIN);
    other.issue_recovery().unwrap();
    let wrong = KeyRing::open_or_create(&dir.path().join("other.json"), &other, limit, 1).unwrap();
    let refused = WalReader::open_detached(config(&log_dir, Some(Arc::new(AtRest(wrong)))))
        .unwrap()
        .rows_since_blocking(None, Limit::new(100).unwrap())
        .unwrap_err();
    let refused = anyhow::Error::from(refused);
    let said = format!("{refused:#}");
    assert!(said.contains("recovery key"), "{said}");
}
