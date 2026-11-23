//! The `kyubi keys` command, end to end over a site's keys and logs.
use kyubi_collector::at_rest::*;
use kyubi_core::{Limit, LogStore as _};
use kyubi_security::keys::KeyProvider as _;
use kyubi_wal::config::RecordCipher as _;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::sync::Arc;

fn config(dir: &std::path::Path, cipher: Option<Arc<AtRest>>) -> WalConfig {
    let builder = WalConfig::builder(
        dir,
        kyubi_core::testing::sample_log(),
        LogMode::Sealing,
        Arc::new(kyubi_collector::log_view::NoAlarms),
    )
    .plaintext("test fixture");
    let builder = match cipher {
        Some(cipher) => builder.cipher(cipher),
        None => builder,
    };
    builder.build().unwrap()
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

fn ring_cipher(dir: &std::path::Path) -> (std::path::PathBuf, std::sync::Arc<SiteCipher>) {
    let config = site(dir, Some("encrypt = true\nrotate_days = 0\n"));
    keys(&config).issue_recovery().unwrap();
    let cipher = std::sync::Arc::new(site_cipher(&config, 1).unwrap().unwrap());
    (config, cipher)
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
    std::fs::create_dir_all(kyubi_collector::state::dir(&moved)).unwrap();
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
