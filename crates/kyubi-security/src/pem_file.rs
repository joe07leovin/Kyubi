//! An uploaded PEM file read for a person: what its first certificate names and until when, or
//! that it holds a private key. Nothing here is trusted for TLS; the package checks the chain.

use x509_cert::Certificate;
use x509_cert::der::DecodePem;

/// What an uploaded PEM file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PemFile {
    /// One or more certificates: the first one's subject and the end of its validity (ms).
    Certificate {
        /// Whom the first certificate names.
        subject: String,
        /// Until when it is valid, in Unix milliseconds.
        not_after_ms: i64,
    },
    /// A private key: kept private, never shown.
    Key,
}

/// Reads `text` as PEM.
///
/// # Errors
/// Not PEM, or a certificate block that does not decode; the reason in plain words.
pub fn read(text: &str) -> Result<PemFile, String> {
    let body = text.trim();
    if !(body.starts_with("-----BEGIN ") && body.contains("-----END ")) {
        return Err("This is not a PEM file (it does not start with -----BEGIN).".into());
    }
    let first = body.lines().next().unwrap_or_default();
    if first.contains("PRIVATE KEY") {
        return Ok(PemFile::Key);
    }
    if !first.contains("CERTIFICATE") {
        return Err("This PEM file holds neither a certificate nor a private key.".into());
    }
    let end = body
        .find("-----END CERTIFICATE-----")
        .map(|at| at + "-----END CERTIFICATE-----".len())
        .ok_or("The certificate in this file is not complete.")?;
    let certificate = Certificate::from_pem(&body.as_bytes()[..end])
        .map_err(|_| "The certificate in this file cannot be read.".to_owned())?;
    let tbs = certificate.tbs_certificate();
    let not_after = tbs.validity().not_after.to_unix_duration().as_millis();
    Ok(PemFile::Certificate {
        subject: tbs.subject().to_string(),
        not_after_ms: i64::try_from(not_after).unwrap_or(i64::MAX),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_a_key_and_text_that_is_not_pem_is_refused_in_plain_words() {
        assert_eq!(
            read("-----BEGIN PRIVATE KEY-----\nAA==\n-----END PRIVATE KEY-----\n"),
            Ok(PemFile::Key)
        );
        assert!(read("hello").unwrap_err().contains("not a PEM file"));
        assert!(
            read("-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----")
                .unwrap_err()
                .contains("cannot be read")
        );
    }
}
