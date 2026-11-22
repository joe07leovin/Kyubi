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

fn run(config: &std::path::Path, command: crate::cli::KeysCommand) -> anyhow::Result<String> {
    let mut out = Vec::new();
    crate::commands::keys::command(config, &command, &Default::default(), &mut out)?;
    Ok(String::from_utf8(out).unwrap())
}

#[test]
fn keys_rotate_and_restore_on_another_computer_with_the_recovery_key() {
    use crate::cli::KeysCommand;
    let dir = tempfile::tempdir().unwrap();
    let config = site(dir.path(), Some("encrypt = true\nrotate_days = 0\n"));
    let recovery = keys(&config).issue_recovery().unwrap();
    assert!(
        run(&config, KeysCommand::Status)
            .unwrap()
            .contains("No key ring yet")
    );
    site_cipher(&config, 1).unwrap().unwrap();
    assert!(
        run(&config, KeysCommand::Status)
            .unwrap()
            .contains("Current data key: 1")
    );
    assert!(
        run(&config, KeysCommand::Rotate)
            .unwrap()
            .contains("data key 2")
    );
    // Another computer: the state folder's ring came with the data, the master key did not.
    let other = tempfile::tempdir().unwrap();
    let moved = site(other.path(), Some("encrypt = true\nrotate_days = 0\n"));
    std::fs::create_dir_all(crate::state::dir(&moved)).unwrap();
    std::fs::copy(ring_file(&config), ring_file(&moved)).unwrap();
    let lost = run(&moved, KeysCommand::Status).unwrap_err().to_string();
    assert!(lost.contains("kyubi keys restore"), "{lost}");
    let wrong = run(
        &moved,
        KeysCommand::Restore {
            recovery_key: "0000-0000-0000-0000-0000".into(),
        },
    )
    .unwrap_err()
    .to_string();
    assert!(wrong.contains("does not open"), "{wrong}");
    assert!(
        run(
            &moved,
            KeysCommand::Restore {
                recovery_key: recovery.grouped()
            }
        )
        .unwrap()
        .contains("open on this computer")
    );
    assert!(
        run(&moved, KeysCommand::Status)
            .unwrap()
            .contains("Current data key: 2")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_plaintext_log_is_copied_encrypted_sealed_and_verified() {
    use crate::cli::KeysCommand;
    let dir = tempfile::tempdir().unwrap();
    let site_config = site(dir.path(), Some("encrypt = true\nrotate_days = 0\n"));
    keys(&site_config).issue_recovery().unwrap();
    let from = dir.path().join("old-log");
    let mut writer = WalWriter::<Sealing>::open(config(&from, None))
        .await
        .unwrap();
    let records = kyubi_core::testing::sample_records(1..6);
    writer.append(records.clone()).await.unwrap();
    writer.close().await.unwrap();
    let to = dir.path().join("encrypted-log");
    let said = tokio::task::spawn_blocking({
        let (site_config, from, to) = (site_config.clone(), from.clone(), to.clone());
        move || run(&site_config, KeysCommand::EncryptCopy { from, to })
    })
    .await
    .unwrap()
    .unwrap();
    assert!(said.contains("Copied 5 records"), "{said}");
    let sealed = WalReader::open_detached(config(&to, None))
        .unwrap()
        .rows_since_blocking(None, Limit::new(10).unwrap())
        .unwrap();
    assert!(sealed.iter().all(|e| {
        e.record()
            .open::<kyubi_security::keyring::Encrypted>()
            .is_some()
    }));
    let cipher = std::sync::Arc::new(site_cipher(&site_config, 2).unwrap().unwrap());
    let mut opened = Vec::new();
    for envelope in &sealed {
        opened.push(
            cipher
                .decrypt(&kyubi_core::testing::sample_log(), envelope.record())
                .unwrap(),
        );
    }
    assert_eq!(opened, records);
    // A folder that is not empty is refused.
    let again = tokio::task::spawn_blocking(move || {
        run(&site_config, KeysCommand::EncryptCopy { from, to })
    })
    .await
    .unwrap();
    assert!(again.unwrap_err().to_string().contains("not empty"));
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

#[test]
fn an_export_is_encrypted_in_chunks_and_a_cut_reordered_or_extended_one_is_refused() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let (config, cipher) = ring_cipher(dir.path());
    let plain: Vec<u8> = (0..(CHUNK * 5 / 2)).map(|i| (i % 251) as u8).collect();
    let mut writer = SealingWriter::with(cipher.clone(), "export", Vec::new());
    for part in plain.chunks(70_000) {
        writer.write_all(part).unwrap();
    }
    let sealed = writer.finish().unwrap();
    let mut opened = Vec::new();
    open_stream(&cipher.ring, "export", &mut sealed.as_slice(), &mut opened).unwrap();
    assert_eq!(opened, plain);
    // Cut before the last chunk, a chunk swapped, bytes after the end: refused.
    let first = STREAM_MAGIC.len()
        + 4
        + u32::from_be_bytes(
            sealed[STREAM_MAGIC.len()..STREAM_MAGIC.len() + 4]
                .try_into()
                .unwrap(),
        ) as usize;
    let cut = &sealed[..first];
    assert!(open_stream(&cipher.ring, "export", &mut &cut[..], &mut Vec::new()).is_err());
    let mut extended = sealed.clone();
    extended.push(0);
    assert!(
        open_stream(
            &cipher.ring,
            "export",
            &mut extended.as_slice(),
            &mut Vec::new()
        )
        .is_err()
    );
    let second_len = u32::from_be_bytes(sealed[first..first + 4].try_into().unwrap()) as usize;
    let second = first + 4 + second_len;
    let mut swapped = sealed[..STREAM_MAGIC.len()].to_vec();
    swapped.extend_from_slice(&sealed[first..second]);
    swapped.extend_from_slice(&sealed[STREAM_MAGIC.len()..first]);
    swapped.extend_from_slice(&sealed[second..]);
    assert!(
        open_stream(
            &cipher.ring,
            "export",
            &mut swapped.as_slice(),
            &mut Vec::new()
        )
        .is_err()
    );
    // `kyubi keys open-file` gives a person the readable copy.
    let file = dir.path().join("export.parquet");
    std::fs::write(&file, &sealed).unwrap();
    let readable = dir.path().join("readable.parquet");
    let said = run(
        &config,
        crate::cli::KeysCommand::OpenFile {
            from: file,
            to: readable.clone(),
            purpose: "export".into(),
        },
    )
    .unwrap();
    assert!(said.contains("readable copy"), "{said}");
    assert_eq!(std::fs::read(readable).unwrap(), plain);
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
