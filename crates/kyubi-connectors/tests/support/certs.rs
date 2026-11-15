//! Server and client certificates with any validity window, to test expiry
//! (ADR 0008, "Security", finding 19; ADR 0013, step 11). async-opcua's own
//! builder counts whole days from now, so it cannot make one that has
//! already expired, or one that expires within a minute.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use kyubi_security::issue::{Identity, KeyUsages, Request};

/// A certificate and its key, written as files.
pub struct ServerCertificate {
    /// The certificate, DER.
    pub cert: PathBuf,
    /// The certificate's bytes, DER.
    pub der: Vec<u8>,
    /// The private key, PKCS#8 PEM.
    pub key: PathBuf,
    /// Its thumbprint as the library shows it.
    pub thumbprint: String,
}

/// A self-signed server certificate in `dir` for `application_uri`, naming
/// `localhost` and `127.0.0.1`, valid from `not_before` to `not_after`.
pub fn server_certificate(
    dir: &Path,
    application_uri: &str,
    not_before: SystemTime,
    not_after: SystemTime,
) -> ServerCertificate {
    server_certificate_naming(dir, application_uri, &[], not_before, not_after)
}

/// A client certificate for `application_uri`, valid from `not_before` to
/// `not_after`, where the library looks for its own in the certificate store
/// `pki_dir`: `own/cert.der` and `private/private.pem`. Replaces one there.
pub fn client_certificate(
    pki_dir: &Path,
    application_uri: &str,
    not_before: SystemTime,
    not_after: SystemTime,
) -> ServerCertificate {
    let scratch = tempfile::tempdir().expect("a temporary folder");
    let made = certificate(
        scratch.path(),
        "CN=Kyubi",
        application_uri,
        &[],
        not_before,
        not_after,
    );
    let store = opcua::crypto::CertificateStore::new(pki_dir);
    store.ensure_pki_path().expect("the store's folders");
    let (cert, key) = (store.own_certificate_path(), store.own_private_key_path());
    for path in [&cert, &key] {
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("its folder");
    }
    std::fs::copy(&made.cert, &cert).expect("copy the certificate");
    std::fs::copy(&made.key, &key).expect("copy the key");
    ServerCertificate { cert, key, ..made }
}

/// Like [`server_certificate`], naming `hosts` too.
pub fn server_certificate_naming(
    dir: &Path,
    application_uri: &str,
    hosts: &[&str],
    not_before: SystemTime,
    not_after: SystemTime,
) -> ServerCertificate {
    certificate(
        dir,
        "CN=OpcPlc",
        application_uri,
        hosts,
        not_before,
        not_after,
    )
}

/// A self-signed certificate for `subject` and `application_uri`, for both
/// server and client authentication, in `dir`.
fn certificate(
    dir: &Path,
    subject: &str,
    application_uri: &str,
    hosts: &[&str],
    not_before: SystemTime,
    not_after: SystemTime,
) -> ServerCertificate {
    let mut dns = hosts.to_vec();
    dns.push("localhost");
    let identity = Identity::issue(
        &Request {
            subject,
            not_before,
            not_after,
            serial: 7,
            ca: false,
            key_usage: KeyUsages::DigitalSignature
                | KeyUsages::NonRepudiation
                | KeyUsages::KeyEncipherment
                | KeyUsages::DataEncipherment
                | KeyUsages::KeyCertSign,
            // Server and client authentication.
            extended: &["1.3.6.1.5.5.7.3.1", "1.3.6.1.5.5.7.3.2"],
            dns: &dns,
            ips: &[std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)],
            uris: &[application_uri],
        },
        2048,
        None,
    )
    .expect("a signed certificate");
    let der = identity.certificate_der().to_vec();
    let thumbprint = opcua::crypto::X509::from_der(&der)
        .expect("readable by the library")
        .thumbprint()
        .as_hex_string();

    let cert = dir.join("cert.der");
    let key_path = dir.join("key.pem");
    std::fs::write(&cert, &der).expect("write the certificate");
    let pem = identity.private_key_pem().expect("PEM");
    std::fs::write(&key_path, pem.as_bytes()).expect("write the key");
    ServerCertificate {
        cert,
        der,
        key: key_path,
        thumbprint,
    }
}
