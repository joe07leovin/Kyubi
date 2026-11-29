//! The client's own certificate for a secured device (ADR 0008,
//! "Security"): created by an explicit command, never at startup, and
//! checked for its expiry when Kyubi starts.
//!
//! The certificate and its key live in the device's `pki_dir`, as the
//! library expects them: `own/cert.der` and `private/private.pem`. Next to
//! them, `trusted/` holds the server certificates an operator trusted and
//! `rejected/` the ones waiting for a decision.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kyubi_core::{EdgeId, TimestampMs};
use opcua::crypto::{CertificateStore, X509, X509Data};

use super::config::OpcUaDevice;

/// Compatibility default from the shared asset. CLI/TUI use captured desired policy.
pub const DEFAULT_VALIDITY_DAYS: u32 =
    kyubi_adapter_contract::configuration::DEFAULT_CERTIFICATE_VALIDITY_DAYS;

/// A client certificate that expires within this is warned about at
/// startup: 30 days.
pub const EXPIRY_WARNING: Duration = Duration::from_secs(
    super::config::read_default_limits()
        .certificate_warning_days
        .get() as u64
        * 24
        * 60
        * 60,
);

/// The RSA key size: 2048 bits, which every accepted policy allows.
const KEY_BITS: u32 = 2048;

/// Public server identity presented for an operator's trust decision.
#[derive(Debug, Clone)]
pub struct ServerCertificateDetails {
    /// Certificate subject, without terminal control characters.
    pub subject: String,
    /// SHA-1 fingerprint used by OPC UA server administration tools.
    pub thumbprint: String,
    /// Beginning of validity, RFC 3339.
    pub not_before: String,
    /// End of validity, RFC 3339.
    pub not_after: String,
}
/// Inspect a proposed trust leaf without trusting it. Full endpoint/policy/URI
/// validation still runs during the subsequent normal connection test.
pub fn inspect_server_certificate(
    device: &OpcUaDevice,
    bytes: &[u8],
    now: TimestampMs,
) -> Result<ServerCertificateDetails, super::session::SessionError> {
    use super::session::SessionError;
    let invalid = |reason: String| SessionError::ServerCertificateInvalid {
        thumbprint: "unknown".into(),
        reason,
    };
    let certificate =
        X509::from_der(bytes).map_err(|_| invalid("Unreadable certificate".into()))?;
    let thumbprint = certificate.thumbprint().as_hex_string();
    certificate
        .is_hostname_valid(device.endpoint.host())
        .map_err(|_| SessionError::ServerCertificateHostname {
            thumbprint: thumbprint.clone(),
            host: device.endpoint.host().into(),
        })?;
    let before = certificate
        .not_before()
        .map_err(|_| invalid("Invalid certificate validity".into()))?;
    let after = certificate
        .not_after()
        .map_err(|_| invalid("Invalid certificate validity".into()))?;
    if before.timestamp_millis() > now.get() || after.timestamp_millis() <= now.get() {
        return Err(SessionError::ServerCertificateExpired {
            thumbprint,
            not_before: before.to_rfc3339(),
            not_after: after.to_rfc3339(),
        });
    }
    let subject = certificate.subject_name();
    if subject.chars().any(char::is_control) {
        return Err(invalid(
            "Certificate subject contains control characters".into(),
        ));
    }
    Ok(ServerCertificateDetails {
        subject,
        thumbprint,
        not_before: before.to_rfc3339(),
        not_after: after.to_rfc3339(),
    })
}

/// A device's client certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientCertificate {
    /// The certificate, DER: the file to give to the server's owner.
    pub cert: PathBuf,
    /// The private key, PEM. Never leaves the edge.
    pub key: PathBuf,
    /// The certificate's thumbprint (SHA-1, hex), as servers show it.
    pub thumbprint: String,
    /// The end of its validity.
    pub not_after: TimestampMs,
    /// The same, as RFC 3339 text, for people.
    pub not_after_text: String,
}

impl ClientCertificate {
    /// Whether it is no longer valid at `now`, or will not be within
    /// `within`.
    pub fn expires_within(&self, now: TimestampMs, within: Duration) -> bool {
        let within_ms = i64::try_from(within.as_millis()).unwrap_or(i64::MAX);
        self.not_after.get() <= now.get().saturating_add(within_ms)
    }
}

/// Why a client certificate could not be created or read.
#[derive(Debug, thiserror::Error)]
pub enum CertificateError {
    /// The device uses security `none`, which needs no certificate.
    #[error("device {device:?} uses security mode \"none\"; it needs no client certificate")]
    NotSecured {
        /// The device.
        device: String,
    },
    /// A certificate exists already and replacing it was not asked for.
    #[error(
        "{} exists already; pass --replace to make a new one (the server's owner must then trust the new one)",
        path.display()
    )]
    Exists {
        /// The existing certificate.
        path: PathBuf,
    },
    /// Validity of zero days.
    #[error("a certificate must be valid for at least one day")]
    ZeroValidity,
    /// Invalid public profile metadata; no PKI changes were made.
    #[error("invalid certificate subject: {0}")]
    InvalidSubject(String),
    /// The library could not create, store or read it.
    #[error("{action} {}: {reason}", path.display())]
    Store {
        /// What was being done.
        action: &'static str,
        /// Where.
        path: PathBuf,
        /// Why, as the library or the file system said.
        reason: String,
    },
}

// CN is used only to obtain a correctly escaped DirectoryString value. The SDK
// supplies the actual attribute type when consuming each X509Data field.
fn subject_value(value: &str) -> Result<String, CertificateError> {
    use x509_cert::{
        attr::AttributeTypeAndValue,
        der::{Any, Tag, asn1::ObjectIdentifier},
    };
    const COMMON_NAME: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.4.3");
    let attribute = AttributeTypeAndValue {
        oid: COMMON_NAME,
        value: Any::new(Tag::Utf8String, value.as_bytes().to_vec()).map_err(|_| {
            CertificateError::InvalidSubject("Cannot encode public subject metadata".into())
        })?,
    };
    attribute
        .to_string()
        .split_once('=')
        .map(|(_, value)| value.to_owned())
        .ok_or_else(|| {
            CertificateError::InvalidSubject("Cannot encode public subject metadata".into())
        })
}

/// Creates the client certificate and key for `device` on `edge`, valid
/// for `days` from now. Its application URI is
/// `urn:kyubi:<edge>:<device>`; it names this computer's host names and
/// addresses. Refuses to replace an existing certificate unless `replace`.
/// Also creates `trusted/` and `rejected/`. The key is readable by its
/// owner only.
pub fn create_client_certificate(
    device: &OpcUaDevice,
    edge: &EdgeId,
    days: u32,
    replace: bool,
) -> Result<ClientCertificate, CertificateError> {
    let pki_dir = pki_dir(device)?;
    if days == 0 {
        return Err(CertificateError::ZeroValidity);
    }
    device
        .certificate_subject
        .validate()
        .map_err(CertificateError::InvalidSubject)?;
    let store = CertificateStore::new(pki_dir);
    let cert_path = store.own_certificate_path();
    if cert_path.exists() && !replace {
        return Err(CertificateError::Exists { path: cert_path });
    }
    let application_uri = application_uri(device, edge);
    let name = format!("Kyubi {edge} {}", device.id);
    // The SDK concatenates DN strings without escaping. Use its certificate
    // dependency's RFC 4514 formatter so punctuation remains a single attribute.
    let data = X509Data {
        key_size: KEY_BITS,
        common_name: subject_value(device.certificate_subject.common_name(&name))?,
        organization: subject_value(&device.certificate_subject.organization)?,
        organizational_unit: subject_value(device.certificate_subject.organizational_unit(&name))?,
        country: subject_value(&device.certificate_subject.country)?,
        state: subject_value(&device.certificate_subject.state)?,
        alt_host_names: X509Data::alt_host_names(&application_uri, None, true, true, true),
        certificate_duration_days: days,
    };
    store
        .ensure_pki_path()
        .map_err(|reason| store_error("cannot create the folders of", pki_dir, reason))?;
    let key = store.own_private_key_path();
    let private_directory = key.parent().ok_or_else(|| {
        store_error(
            "invalid private directory in",
            pki_dir,
            "missing parent".into(),
        )
    })?;
    // ensure_pki_path only prepares trusted/rejected stores. Protect the key's
    // parent before certificate creation can write secret material there.
    std::fs::create_dir_all(private_directory).map_err(|error| {
        store_error(
            "cannot create private directory in",
            pki_dir,
            error.to_string(),
        )
    })?;
    kyubi_fs::private_directory(private_directory).map_err(|error| {
        store_error(
            "cannot protect private directory in",
            pki_dir,
            error.to_string(),
        )
    })?;
    store
        .create_and_store_application_instance_cert(&data, replace)
        .map_err(|reason| store_error("cannot create the certificate in", pki_dir, reason))?;
    let key = store.own_private_key_path();
    kyubi_fs::owner_only(&key)
        .map_err(|e| store_error("cannot restrict access to", &key, e.to_string()))?;
    read_client_certificate(device)
}

/// Reads `device`'s client certificate.
pub fn read_client_certificate(
    device: &OpcUaDevice,
) -> Result<ClientCertificate, CertificateError> {
    let store = CertificateStore::new(pki_dir(device)?);
    let cert_path = store.own_certificate_path();
    let cert = store
        .read_own_cert()
        .map_err(|reason| store_error("cannot read", &cert_path, reason))?;
    describe(&cert, cert_path, store.own_private_key_path())
}

/// The application URI of `device`'s client on `edge`.
pub fn application_uri(device: &OpcUaDevice, edge: &EdgeId) -> String {
    format!("urn:kyubi:{edge}:{}", device.id)
}

fn pki_dir(device: &OpcUaDevice) -> Result<&Path, CertificateError> {
    device
        .security
        .pki_dir()
        .ok_or_else(|| CertificateError::NotSecured {
            device: device.id.to_string(),
        })
}

/// The certificate `cert`, read from `path`, with its key at `key`.
pub(super) fn describe(
    cert: &X509,
    path: PathBuf,
    key: PathBuf,
) -> Result<ClientCertificate, CertificateError> {
    let not_after = cert
        .not_after()
        .map_err(|e| store_error("cannot read the validity of", &path, e.to_string()))?;
    Ok(ClientCertificate {
        thumbprint: cert.thumbprint().as_hex_string(),
        not_after: TimestampMs::new(not_after.timestamp_millis()),
        not_after_text: not_after.to_rfc3339(),
        cert: path,
        key,
    })
}

fn store_error(action: &'static str, path: &Path, reason: String) -> CertificateError {
    CertificateError::Store {
        action,
        path: path.to_owned(),
        reason,
    }
}

/// Inspect the adapter-owned identity layout without creating or replacing it.
pub fn client_identity_ready(directory: &std::path::Path) -> std::io::Result<bool> {
    let identity = opcua::crypto::CertificateStore::new(directory);
    Ok(identity.own_certificate_path().try_exists()?
        && identity.own_private_key_path().try_exists()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_opcua_common::secure::Policy;

    fn certificate(not_after: i64) -> ClientCertificate {
        ClientCertificate {
            cert: PathBuf::from("own/cert.der"),
            key: PathBuf::from("private/private.pem"),
            thumbprint: "AB".to_owned(),
            not_after: TimestampMs::new(not_after),
            not_after_text: String::new(),
        }
    }

    #[test]
    fn expiry_is_compared_with_now_plus_the_warning_window() {
        let day = 24 * 60 * 60 * 1000;
        let now = TimestampMs::new(100 * day);
        assert!(certificate(100 * day + 29 * day).expires_within(now, EXPIRY_WARNING));
        assert!(certificate(100 * day + 30 * day).expires_within(now, EXPIRY_WARNING));
        assert!(!certificate(100 * day + 31 * day).expires_within(now, EXPIRY_WARNING));
        // Already expired.
        assert!(certificate(99 * day).expires_within(now, EXPIRY_WARNING));
    }

    #[test]
    fn an_insecure_device_has_no_certificate() {
        let device = OpcUaDevice::builder("plc-1", "opc.tcp://plc:4840")
            .build()
            .unwrap();
        let edge = EdgeId::new("edge-1").unwrap();
        assert!(matches!(
            create_client_certificate(&device, &edge, 30, false),
            Err(CertificateError::NotSecured { .. })
        ));
        // Secured, but zero days.
        let secured = OpcUaDevice::builder("plc-1", "opc.tcp://plc:4840")
            .secured(true, Policy::Aes256Sha256RsaPss, "/nonexistent/pki")
            .build()
            .unwrap();
        assert!(matches!(
            create_client_certificate(&secured, &edge, 0, false),
            Err(CertificateError::ZeroValidity)
        ));
    }
}
