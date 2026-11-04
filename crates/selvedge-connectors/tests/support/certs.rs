//! Server and client certificates with any validity window, to test expiry
//! (ADR 0008, "Security", finding 19; ADR 0013, step 11). async-opcua's own
//! builder counts whole days from now, so it cannot make one that has
//! already expired, or one that expires within a minute.

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::SystemTime;

use rsa::RsaPrivateKey;
use rsa::pkcs1v15::{Signature, SigningKey};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
use rsa::sha2::Sha256;
use x509_cert::builder::{Builder, CertificateBuilder, Profile};
use x509_cert::der::asn1::{Ia5String, ObjectIdentifier, OctetString};
use x509_cert::der::{Decode, Encode};
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{
    BasicConstraints, ExtendedKeyUsage, KeyUsage, KeyUsages, SubjectAltName,
};
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::SubjectPublicKeyInfoOwned;
use x509_cert::time::{Time, Validity};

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
        "CN=Selvedge",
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
    let key = RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).expect("an RSA key");
    let public = key
        .to_public_key()
        .to_public_key_der()
        .expect("the public key");
    let spki = SubjectPublicKeyInfoOwned::from_der(public.as_bytes()).expect("its key info");
    let validity = Validity {
        not_before: Time::try_from(not_before).expect("a time"),
        not_after: Time::try_from(not_after).expect("a time"),
    };
    let subject = Name::from_str(subject).expect("a name");
    let signer = SigningKey::<Sha256>::new(key.clone());
    let mut builder = CertificateBuilder::new(
        Profile::Manual {
            issuer: Some(subject.clone()),
        },
        SerialNumber::from(7u32),
        validity,
        subject,
        spki,
        &signer,
    )
    .expect("a certificate builder");
    builder
        .add_extension(&BasicConstraints {
            ca: false,
            path_len_constraint: None,
        })
        .expect("basic constraints");
    builder
        .add_extension(&KeyUsage(
            KeyUsages::DigitalSignature
                | KeyUsages::NonRepudiation
                | KeyUsages::KeyEncipherment
                | KeyUsages::DataEncipherment
                | KeyUsages::KeyCertSign,
        ))
        .expect("key usage");
    builder
        .add_extension(&ExtendedKeyUsage(vec![
            // Server and client authentication.
            ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.1"),
            ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.2"),
        ]))
        .expect("extended key usage");
    let mut names = vec![GeneralName::UniformResourceIdentifier(
        Ia5String::new(application_uri).expect("a URI"),
    )];
    for host in hosts.iter().chain(&["localhost"]) {
        names.push(GeneralName::DnsName(Ia5String::new(*host).expect("a name")));
    }
    names.push(GeneralName::IpAddress(
        OctetString::new([127u8, 0, 0, 1]).expect("an address"),
    ));
    builder
        .add_extension(&SubjectAltName(names))
        .expect("alternative names");
    let certificate = builder.build::<Signature>().expect("a signed certificate");
    let der = certificate.to_der().expect("DER");
    let thumbprint = opcua::crypto::X509::from_der(&der)
        .expect("readable by the library")
        .thumbprint()
        .as_hex_string();

    let cert = dir.join("cert.der");
    let key_path = dir.join("key.pem");
    std::fs::write(&cert, &der).expect("write the certificate");
    let pem = key.to_pkcs8_pem(LineEnding::LF).expect("PEM");
    std::fs::write(&key_path, pem.as_bytes()).expect("write the key");
    ServerCertificate {
        cert,
        der,
        key: key_path,
        thumbprint,
    }
}
