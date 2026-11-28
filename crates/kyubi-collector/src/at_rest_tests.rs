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
    )
    .plaintext("test fixture");
    let builder = match cipher {
        Some(cipher) => builder.compression(Some(3)).cipher(cipher),
        None => builder,
    };
    builder.build().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn reporting_compression_precedes_encryption_and_seals_verify_without_the_key() {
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
    let mut new = kyubi_core::testing::sample_records(2..5);
    if let kyubi_core::Record::CheckResult { check, .. } = &mut new[0] {
        *check = kyubi_core::CheckId::new("compress this evidence ".repeat(1024)).unwrap();
    }
    let sealed = writer.append(new.clone()).await.unwrap();
    assert!(sealed.iter().all(|e| {
        e.record()
            .open::<kyubi_security::keyring::Encrypted>()
            .is_some()
    }));
    let before_open = cipher
        .0
        .decrypt_record(&kyubi_core::testing::sample_log(), sealed[0].record())
        .unwrap();
    assert!(
        before_open
            .open::<kyubi_wal::compression::Compressed>()
            .is_some(),
        "compression must happen before real authenticated encryption"
    );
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

fn site(dir: &std::path::Path, settings: Option<&str>) -> std::path::PathBuf {
    let config = dir.join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid = \"edge-a\"\nstate_dir = {:?}\n",
            dir.join("state")
        ),
    )
    .unwrap();
    if let Some(text) = settings {
        std::fs::write(settings_file(&config), text).unwrap();
    }
    config
}

#[test]
fn a_site_encrypts_when_its_settings_say_so_and_rotates_an_old_key() {
    let dir = tempfile::tempdir().unwrap();
    // No settings and no ring: nothing to do, logs read as before.
    let none = site(dir.path(), None);
    assert!(site_cipher(&none, 1).unwrap().is_none());
    let config = site(dir.path(), Some("encrypt = true\nrotate_days = 30\n"));
    // Encrypting without a master key: refused with what to do.
    let refused = site_cipher(&config, 1).unwrap_err().to_string();
    assert!(refused.contains("recovery key"), "{refused}");
    keys(&config).issue_recovery().unwrap();
    let cipher = site_cipher(&config, 1).unwrap().unwrap();
    let log = kyubi_core::testing::sample_log();
    let record = kyubi_core::testing::sample_records(1..2).remove(0);
    let sealed = cipher.encrypt(&log, &record).unwrap();
    assert!(
        sealed
            .open::<kyubi_security::keyring::Encrypted>()
            .is_some()
    );
    assert_eq!(cipher.decrypt(&log, &sealed).unwrap(), record);
    // 31 days later the data key is new; the old one still opens old records.
    let later = site_cipher(&config, 1 + 31 * DAY_MS).unwrap().unwrap();
    let newer = later.encrypt(&log, &record).unwrap();
    let key = |r: &Record| {
        r.open::<kyubi_security::keyring::Encrypted>()
            .unwrap()
            .unwrap()
            .0
            .key
    };
    assert_eq!((key(&sealed), key(&newer)), (1, 2));
    assert_eq!(later.decrypt(&log, &sealed).unwrap(), record);
    // Encryption turned off: new records stay plain, encrypted ones still open.
    std::fs::write(settings_file(&config), "encrypt = false\nrotate_days = 0\n").unwrap();
    let off = site_cipher(&config, 2 + 31 * DAY_MS).unwrap().unwrap();
    assert_eq!(off.encrypt(&log, &record).unwrap(), record);
    assert_eq!(off.decrypt(&log, &newer).unwrap(), record);
}

#[test]
fn an_opened_envelope_writes_its_sealed_bytes_never_the_plaintext() {
    let dir = tempfile::tempdir().unwrap();
    let config = site(dir.path(), Some("encrypt = true\nrotate_days = 0\n"));
    keys(&config).issue_recovery().unwrap();
    let cipher = site_cipher(&config, 1).unwrap().unwrap();
    let log = kyubi_core::testing::sample_log();
    let record = kyubi_core::testing::sample_records(1..2).remove(0);
    let sealed = kyubi_core::Chain::new(log.clone())
        .append(cipher.encrypt(&log, &record).unwrap())
        .unwrap();
    let opened = sealed.opened(cipher.decrypt(&log, sealed.record()).unwrap());
    assert_eq!(opened.record(), &record);
    assert_eq!(opened.to_bytes(), sealed.to_bytes());
    assert_eq!(opened.to_wire(), sealed.to_wire());
    assert_eq!(opened.stored_size(), sealed.stored_size());
}

/// The measured overhead of encryption at rest on this computer: the same records appended,
/// then read back, with and without the cipher. Run in release:
/// `cargo test --release -p kyubi-base at_rest_overhead -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, run on purpose in release"]
async fn at_rest_overhead() {
    let dir = tempfile::tempdir().unwrap();
    let site_config = site(dir.path(), Some("encrypt = true\nrotate_days = 0\n"));
    keys(&site_config).issue_recovery().unwrap();
    let cipher = std::sync::Arc::new(AtRest(
        KeyRing::open_or_create(
            &ring_file(&site_config),
            &keys(&site_config),
            NonZeroUsize::new(1 << 20).unwrap(),
            1,
        )
        .unwrap(),
    ));
    let records = kyubi_core::testing::sample_records(1..20_001);
    let mut times = Vec::new();
    for (name, with) in [
        ("plain", None),
        ("encrypted", Some(cipher.clone())),
        ("plain", None),
        ("encrypted", Some(cipher)),
    ] {
        let log_dir = dir.path().join(format!("{name}-{}", times.len()));
        let started = std::time::Instant::now();
        let mut writer = WalWriter::<Sealing>::open(config(&log_dir, with.clone()))
            .await
            .unwrap();
        for batch in records.chunks(500) {
            writer.append(batch.to_vec()).await.unwrap();
        }
        writer.close().await.unwrap();
        let wrote = started.elapsed();
        let started = std::time::Instant::now();
        let reader = WalReader::open_detached(config(&log_dir, with)).unwrap();
        let mut after = None;
        let mut read = 0;
        loop {
            let rows = reader
                .rows_since_blocking(after, Limit::new(4096).unwrap())
                .unwrap();
            let Some(last) = rows.last() else { break };
            after = Some(last.id());
            read += rows.len();
        }
        assert_eq!(read, records.len());
        times.push((name, wrote, started.elapsed()));
    }
    for (name, wrote, read) in &times {
        println!(
            "{name}: 20000 records appended in {} ms, read back in {} ms",
            wrote.as_millis(),
            read.as_millis()
        );
    }
    let total = |n: &str| {
        times
            .iter()
            .filter(|t| t.0 == n)
            .map(|t| (t.1 + t.2).as_secs_f64())
            .sum::<f64>()
    };
    println!(
        "encryption overhead: {:.1} %",
        (total("encrypted") / total("plain") - 1.0) * 100.0
    );
    println!(
        "algorithm: {:?}",
        kyubi_security::keyring::Algorithm::preferred()
    );
}

/// The site's first run, as the wizard drives it, with encryption at rest turned on as it goes.
fn wizard(config: &std::path::Path) -> kyubi_security::first_run::FirstRun {
    let state = crate::state::dir(config);
    kyubi_security::first_run::FirstRun::with_rounds(
        &state,
        Arc::new(keys(config)),
        NonZeroU32::MIN,
    )
    .with_at_rest(Arc::new(Wizard::new(config)))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wizard_makes_one_ring_shows_its_real_key_and_turns_encryption_on() {
    use kyubi_security::first_run::FirstRunError;
    let dir = tempfile::tempdir().unwrap();
    let config = site(dir.path(), None);
    let limit = NonZeroUsize::new(1 << 20).unwrap();
    // A plaintext log from before the wizard.
    let log_dir = dir.path().join("log");
    let mut plain = WalWriter::<Sealing>::open(config_plain(&log_dir))
        .await
        .unwrap();
    let old = kyubi_core::testing::sample_records(1..3);
    plain.append(old.clone()).await.unwrap();
    plain.close().await.unwrap();

    let run = wizard(&config);
    let code = run.new_code(1).unwrap();
    run.create_admin(&code, "anna", "correct horse battery", 2)
        .unwrap();
    // The recovery step makes the ring; asked again before finish (a second browser), the same
    // key is handed out again (first run keeps it until finish, 83c61cb5): one ring, one copy.
    let first = run.issue_recovery().unwrap().grouped();
    let ring = ring_file(&config);
    let made = std::fs::read(&ring).unwrap();
    let second = run.issue_recovery().unwrap().grouped();
    let after: serde_json::Value = serde_json::from_slice(&std::fs::read(&ring).unwrap()).unwrap();
    let before: serde_json::Value = serde_json::from_slice(&made).unwrap();
    assert_eq!(after["keys"], before["keys"], "a second ring was made");
    assert_eq!(
        after["recovery"], before["recovery"],
        "the ring's copy changed"
    );
    assert_eq!(first, second, "a second key was issued before finish");
    let elsewhere = |key: &str| {
        let other = tempfile::tempdir().unwrap();
        let keys = StoreKeys::new(other.path().join("store"));
        KeyRing::restore(&ring, &keys, key, limit)
            .and_then(|()| KeyRing::existing(&ring, &keys, limit))
            .map(|r| r.current())
    };
    assert_eq!(
        elsewhere(&first).unwrap(),
        1,
        "the shown key does not restore the ring"
    );
    // Not stored: first run does not finish and nothing is turned on.
    assert!(matches!(run.finish(false), Err(FirstRunError::NotStored)));
    assert!(!settings_file(&config).exists());
    // Finished: new records are encrypted, the old plaintext log still reads.
    run.finish(true).unwrap();
    let text = std::fs::read_to_string(settings_file(&config)).unwrap();
    assert!(text.contains("encrypt = true"), "{text}");
    let cipher = Arc::new(site_cipher(&config, 3).unwrap().unwrap());
    let log = kyubi_core::testing::sample_log();
    let sealed = cipher.encrypt(&log, &old[0]).unwrap();
    assert!(
        sealed
            .open::<kyubi_security::keyring::Encrypted>()
            .is_some()
    );
    let builder = |c: Option<Arc<SiteCipher>>| {
        let b = WalConfig::builder(
            &log_dir,
            log.clone(),
            LogMode::Sealing,
            Arc::new(crate::log_view::NoAlarms),
        )
        .plaintext("test fixture");
        match c {
            Some(c) => b.cipher(c),
            None => b,
        }
        .build()
        .unwrap()
    };
    let mut writer = WalWriter::<Sealing>::open(builder(Some(cipher.clone())))
        .await
        .unwrap();
    let new = kyubi_core::testing::sample_records(3..5);
    writer.append(new.clone()).await.unwrap();
    writer.close().await.unwrap();
    let read: Vec<_> = WalReader::open_detached(builder(Some(cipher)))
        .unwrap()
        .rows_since_blocking(None, Limit::new(100).unwrap())
        .unwrap()
        .iter()
        .map(|e| e.record().clone())
        .collect();
    assert_eq!(read, [old, new].concat());
}

#[test]
fn a_site_with_its_own_settings_keeps_them_and_a_failed_ring_shows_no_key() {
    let dir = tempfile::tempdir().unwrap();
    let config = site(dir.path(), Some("encrypt = false\nrotate_days = 0\n"));
    let run = wizard(&config);
    let code = run.new_code(1).unwrap();
    run.create_admin(&code, "anna", "correct horse battery", 2)
        .unwrap();
    run.issue_recovery().unwrap();
    run.finish(true).unwrap();
    assert_eq!(
        std::fs::read_to_string(settings_file(&config)).unwrap(),
        "encrypt = false\nrotate_days = 0\n"
    );
    // A ring the master key does not open (another site's): the recovery step is refused, so
    // no key is shown that would restore nothing.
    let other = tempfile::tempdir().unwrap();
    let config = site(other.path(), None);
    let foreign = StoreKeys::with_rounds(other.path().join("foreign"), NonZeroU32::MIN);
    foreign.issue_recovery().unwrap();
    std::fs::create_dir_all(ring_file(&config).parent().unwrap()).unwrap();
    KeyRing::open_or_create(
        &ring_file(&config),
        &foreign,
        NonZeroUsize::new(1 << 20).unwrap(),
        1,
    )
    .unwrap();
    let run = wizard(&config);
    let code = run.new_code(1).unwrap();
    run.create_admin(&code, "anna", "correct horse battery", 2)
        .unwrap();
    assert!(matches!(
        run.issue_recovery(),
        Err(kyubi_security::first_run::FirstRunError::Unavailable)
    ));
}

fn config_plain(dir: &std::path::Path) -> WalConfig {
    WalConfig::builder(
        dir,
        kyubi_core::testing::sample_log(),
        LogMode::Sealing,
        Arc::new(crate::log_view::NoAlarms),
    )
    .plaintext("test fixture")
    .build()
    .unwrap()
}

fn ring_cipher(dir: &std::path::Path) -> (std::path::PathBuf, std::sync::Arc<SiteCipher>) {
    let config = site(dir, Some("encrypt = true\nrotate_days = 0\n"));
    keys(&config).issue_recovery().unwrap();
    let cipher = std::sync::Arc::new(site_cipher(&config, 1).unwrap().unwrap());
    (config, cipher)
}

#[test]
fn a_file_at_rest_opens_only_for_its_purpose_and_a_plain_one_reads_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let (_config, cipher) = ring_cipher(dir.path());
    let sealed = seal_with(&cipher.ring, "setup-draft", b"{\"site\":\"Cork\"}").unwrap();
    assert!(sealed.starts_with(FILE_MAGIC));
    assert!(!sealed.windows(4).any(|w| w == b"Cork"));
    assert_eq!(
        open_with(&cipher.ring, "setup-draft", &sealed).unwrap(),
        b"{\"site\":\"Cork\"}"
    );
    assert!(open_with(&cipher.ring, "operations.json", &sealed).is_err());
    let mut changed = sealed.clone();
    *changed.last_mut().unwrap() ^= 1;
    assert!(open_with(&cipher.ring, "setup-draft", &changed).is_err());
    assert_eq!(
        open_file("setup-draft", b"plain".to_vec()).unwrap(),
        b"plain"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_rules_log_stays_sealed_whatever_the_cipher() {
    let dir = tempfile::tempdir().unwrap();
    let (_config, cipher) = ring_cipher(dir.path());
    let log = kyubi_core::LogId {
        edge: kyubi_core::EdgeId::new("edge-a").unwrap(),
        kind: kyubi_core::LogKind::Rules,
    };
    let wal = WalConfig::builder(
        dir.path().join("rules"),
        log,
        LogMode::Sealing,
        Arc::new(crate::log_view::NoAlarms),
    )
    .cipher(cipher)
    .build()
    .unwrap();
    let mut writer = WalWriter::<Sealing>::open(wal).await.unwrap();
    let record = kyubi_core::Record::of(&kyubi_rules_contract::rules::RulesRecord::Tick(
        kyubi_rules_contract::rules::Tick {
            event_time: 1,
            positions: vec![],
        },
    ))
    .unwrap();
    let sealed = writer.append(vec![record.clone()]).await.unwrap();
    writer.close().await.unwrap();
    assert_eq!(sealed[0].record(), &record);
}

/// Encryption on: what the sink host replays is opened with the site's key, and passed to an
/// output with its inner record beside the sealed (encrypted) bytes; off, nothing is added.
#[tokio::test(flavor = "multi_thread")]
async fn an_output_is_given_the_opened_record_beside_its_encrypted_evidence() {
    use kyubi_adapter_contract::adapter_sink::{
        decode_chain, decode_delivery, host_wire, opened_of, to_delivery, with_opened,
    };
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
    let mut writer = WalWriter::<Sealing>::open(config(&log_dir, Some(cipher.clone())))
        .await
        .unwrap();
    let written = kyubi_core::testing::sample_records(1..4);
    writer.append(written.clone()).await.unwrap();
    writer.close().await.unwrap();
    let page = Limit::new(100).unwrap();
    let replayed = WalReader::open_detached(config(&log_dir, Some(cipher)))
        .unwrap()
        .rows_since_blocking(None, page)
        .unwrap();
    let inside = decode_chain(&replayed.iter().map(host_wire).collect::<Vec<_>>()).unwrap();
    let (bytes, old) = to_delivery(&inside);
    let package = with_opened(decode_delivery(&bytes, &old).unwrap(), &opened_of(&inside)).unwrap();
    let sealed = WalReader::open_detached(config(&log_dir, None))
        .unwrap()
        .rows_since_blocking(None, page)
        .unwrap();
    for ((got, record), sealed) in package.iter().zip(&written).zip(&sealed) {
        assert_eq!(
            got.record(),
            record,
            "the output reads the record as written"
        );
        assert_eq!(
            got.to_bytes(),
            sealed.to_bytes(),
            "its evidence is the encrypted original"
        );
        assert!(
            sealed
                .record()
                .open::<kyubi_security::keyring::Encrypted>()
                .is_some()
        );
    }
    // Encryption off: the replay is the stored records, nothing opened.
    let plain_dir = dir.path().join("plain");
    let mut plain = WalWriter::<Sealing>::open(config(&plain_dir, None))
        .await
        .unwrap();
    plain.append(written.clone()).await.unwrap();
    plain.close().await.unwrap();
    let rows = WalReader::open_detached(config(&plain_dir, None))
        .unwrap()
        .rows_since_blocking(None, page)
        .unwrap();
    assert!(opened_of(&rows).is_empty());
    assert_eq!(host_wire(&rows[0]), rows[0].to_wire());
}
