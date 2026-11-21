//! Encryption at rest for the site's logs: the key ring (kyubi-security) as the log's cipher
//! (kyubi-wal). Writers given it encrypt, then seal; readers given it open records after the
//! chain is verified. Readers that verify or copy logs are built without it and see the sealed
//! ciphertext.

use kyubi_core::{LogId, Record};
use kyubi_security::keyring::KeyRing;
use kyubi_wal::config::RecordCipher;

/// The site's key ring as a log cipher.
#[derive(Debug)]
pub struct AtRest(pub KeyRing);

impl RecordCipher for AtRest {
    fn encrypt(&self, log: &LogId, record: &Record) -> Result<Record, String> {
        self.0
            .encrypt_record(log, record)
            .map_err(|e| e.to_string())
    }

    fn decrypt(&self, log: &LogId, record: &Record) -> Result<Record, String> {
        opened(&self.0, log, record)
    }
}

fn opened(ring: &KeyRing, log: &LogId, record: &Record) -> Result<Record, String> {
    ring.decrypt_record(log, record).map_err(|e| {
        format!("{e}: this log is encrypted and this computer cannot open it; restore the site's keys with its recovery key")
    })
}

#[cfg(test)]
#[path = "at_rest_tests.rs"]
mod tests;

/// The site's encryption settings (`encryption.toml` beside the configuration). Without the file
/// nothing is encrypted and logs read as before; a site with a key ring still opens encrypted
/// records.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    /// Encrypt new records.
    encrypt: bool,
    /// Make a new data key after this many days (0: only by `kyubi keys rotate`).
    rotate_days: u32,
}

/// The settings file beside `config`.
pub fn settings_file(config: &std::path::Path) -> std::path::PathBuf {
    config.with_file_name("encryption.toml")
}

/// The site's key ring file, beside the state store.
pub fn ring_file(config: &std::path::Path) -> std::path::PathBuf {
    crate::state::dir(config).join("keyring.json")
}

/// The site's key port (the secret store the first-run wizard made the master key in).
pub fn keys(config: &std::path::Path) -> kyubi_security::keys::StoreKeys {
    kyubi_security::keys::StoreKeys::new(crate::state::dir(config).join("secrets"))
}

pub(crate) const DAY_MS: i64 = 86_400_000;

fn settings(config: &std::path::Path) -> anyhow::Result<Option<Settings>> {
    let path = settings_file(config);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(
            toml::from_str(&text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// A cipher that encrypts new records only when the settings say so, and always opens.
#[derive(Debug)]
pub struct SiteCipher {
    ring: KeyRing,
    encrypt: bool,
}

impl RecordCipher for SiteCipher {
    fn encrypt(&self, log: &LogId, record: &Record) -> Result<Record, String> {
        if self.encrypt {
            self.ring
                .encrypt_record(log, record)
                .map_err(|e| e.to_string())
        } else {
            Ok(record.clone())
        }
    }

    fn decrypt(&self, log: &LogId, record: &Record) -> Result<Record, String> {
        opened(&self.ring, log, record)
    }
}

/// The site's cipher: nothing when the site has neither settings nor a key ring. A data key
/// older than `rotate_days` is rotated first.
///
/// # Errors
/// The settings are invalid, or the site encrypts but its keys cannot be opened: the message
/// says to restore them with the recovery key.
pub fn site_cipher(config: &std::path::Path, now_ms: i64) -> anyhow::Result<Option<SiteCipher>> {
    let settings = settings(config)?;
    let path = ring_file(config);
    let encrypt = settings.as_ref().is_some_and(|s| s.encrypt);
    if !encrypt && !path.exists() {
        return Ok(None);
    }
    let limit = crate::settings::bootstrap().runtime.runtime_input_max_bytes;
    let keys = keys(config);
    let opened = if encrypt {
        KeyRing::open_or_create(&path, &keys, limit, now_ms)
    } else {
        KeyRing::existing(&path, &keys, limit)
    };
    let mut ring = opened.map_err(|e| {
        anyhow::anyhow!("{e}: this site's data is encrypted and this computer cannot open its keys; restore them with `kyubi keys restore` and the recovery key from the set-up sheet")
    })?;
    if let Some(days) = settings.map(|s| s.rotate_days).filter(|d| *d > 0)
        && encrypt
        && now_ms.saturating_sub(ring.current_since_ms()) >= i64::from(days) * DAY_MS
    {
        KeyRing::rotate(&path, &keys, limit, now_ms)?;
        ring = KeyRing::existing(&path, &keys, limit)?;
    }
    Ok(Some(SiteCipher { ring, encrypt }))
}

/// Install the site's cipher for this process, before any log is opened.
///
/// # Errors
/// As [`site_cipher`].
pub fn install(config: &std::path::Path, now_ms: i64) -> anyhow::Result<()> {
    if let Some(cipher) = site_cipher(config, now_ms)? {
        kyubi_wal::config::install_cipher(std::sync::Arc::new(cipher));
    }
    Ok(())
}

/// `kyubi keys`.
///
/// # Errors
/// The keys cannot be read, opened or written, or a copy fails; each with its reason.
pub fn command(
    config: &std::path::Path,
    command: &crate::cli::KeysCommand,
    owners: &kyubi_core::KindOwners,
    out: &mut dyn std::io::Write,
) -> anyhow::Result<()> {
    use crate::cli::KeysCommand;
    let limit = crate::settings::bootstrap().runtime.runtime_input_max_bytes;
    let keys = keys(config);
    let path = ring_file(config);
    let now = crate::log_view::now().get();
    match command {
        KeysCommand::Status => {
            let encrypt = settings(config)?.is_some_and(|s| s.encrypt);
            writeln!(
                out,
                "New records encrypted: {}",
                if encrypt { "yes" } else { "no" }
            )?;
            if !path.exists() {
                writeln!(out, "No key ring yet.")?;
                return Ok(());
            }
            let ring = KeyRing::existing(&path, &keys, limit).map_err(|e| {
                anyhow::anyhow!(
                    "{e}: restore the keys with `kyubi keys restore` and the recovery key"
                )
            })?;
            writeln!(
                out,
                "Current data key: {} ({:?}), in use since {} ms",
                ring.current(),
                ring.algorithm(),
                ring.current_since_ms()
            )?;
        }
        KeysCommand::Rotate => {
            let id = KeyRing::rotate(&path, &keys, limit, now)?;
            writeln!(
                out,
                "New records now use data key {id}; older keys stay for older records."
            )?;
        }
        KeysCommand::Restore { recovery_key } => {
            KeyRing::restore(&path, &keys, recovery_key, limit).map_err(|e| match e {
                kyubi_security::keys::KeyError::WrongKey => anyhow::anyhow!(
                    "this recovery key does not open the site's keys (or this computer holds another site's keys)"
                ),
                other => anyhow::anyhow!("{other}"),
            })?;
            KeyRing::existing(&path, &keys, limit)?;
            writeln!(out, "The site's keys open on this computer.")?;
        }
        KeysCommand::EncryptCopy { from, to } => {
            let copied = encrypt_copy(config, from, to, owners, now)?;
            writeln!(
                out,
                "Copied {copied} records, encrypted and sealed in {}.",
                to.display()
            )?;
        }
    }
    Ok(())
}

/// Copy the log in `from` into the empty folder `to`: each record opened if it is encrypted,
/// then encrypted with the current data key and sealed in a new chain, which is verified.
fn encrypt_copy(
    config: &std::path::Path,
    from: &std::path::Path,
    to: &std::path::Path,
    owners: &kyubi_core::KindOwners,
    now_ms: i64,
) -> anyhow::Result<u64> {
    use kyubi_core::LogStore as _;
    anyhow::ensure!(
        !to.exists() || std::fs::read_dir(to)?.next().is_none(),
        "{} is not empty",
        to.display()
    );
    let limit = crate::settings::bootstrap().runtime.runtime_input_max_bytes;
    let ring = KeyRing::open_or_create(&ring_file(config), &keys(config), limit, now_ms)?;
    let cipher = std::sync::Arc::new(AtRest(ring));
    let policy = crate::settings::effective(config)?.storage;
    let source = crate::log_view::open_with_policy(from, policy, owners)?;
    let log = kyubi_core::LogReplay::log(&source).clone();
    let wal = |dir: &std::path::Path| {
        kyubi_wal::WalConfig::builder(
            dir,
            log.clone(),
            kyubi_wal::LogMode::Sealing,
            std::sync::Arc::new(crate::log_view::NoAlarms),
        )
        .policy(policy)
        .owners(owners.clone())
        .cipher(cipher.clone())
        .build()
    };
    std::fs::create_dir_all(to)?;
    let page = kyubi_core::Limit::new(4096)?;
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    let mut after = None;
    let mut copied = 0_u64;
    runtime.block_on(async {
        let mut writer = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(wal(to)?).await?;
        loop {
            let rows = source.rows_since_blocking(after, page)?;
            let Some(last) = rows.last() else { break };
            after = Some(last.id());
            let records: Vec<Record> = rows
                .iter()
                .map(|e| cipher.decrypt(&log, e.record()).map_err(anyhow::Error::msg))
                .collect::<anyhow::Result<_>>()?;
            copied += records.len() as u64;
            writer.append(records).await?;
        }
        writer.close().await?;
        anyhow::Ok(())
    })?;
    // The copy reads back and verifies.
    let check = kyubi_wal::WalReader::open_detached(wal(to)?)?;
    let rows = check.rows_since_blocking(
        None,
        kyubi_core::Limit::new(u32::try_from(copied.max(1)).unwrap_or(u32::MAX))?,
    )?;
    anyhow::ensure!(
        rows.len() as u64 == copied,
        "the copy does not read back whole"
    );
    Ok(copied)
}
