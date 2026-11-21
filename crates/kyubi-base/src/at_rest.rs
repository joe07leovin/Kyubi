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
        self.0.decrypt_record(log, record).map_err(|e| {
            format!("{e}: this log is encrypted and this computer cannot open it; restore the site's keys with its recovery key")
        })
    }
}

#[cfg(test)]
#[path = "at_rest_tests.rs"]
mod tests;
