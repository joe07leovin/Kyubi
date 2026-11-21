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
