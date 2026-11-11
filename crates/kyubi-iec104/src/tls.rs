use crate::settings::Settings;
use kyubi_core::{
    adapter_source::{SourceFailure, SourceNotice},
    configuration::SecurityPolicy,
};
use kyubi_security::{CertificateProfile, Encoding, IdentityPaths, Material};
use std::{
    io::Write,
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::{
    TlsConnector,
    rustls::{
        self,
        client::{
            WebPkiServerVerifier,
            danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        },
        pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
    },
};
use zeroize::Zeroizing;

fn invalid<E>(_: E) -> kyubi_security::Error {
    kyubi_security::Error::Material
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
pub(crate) trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}
pub(crate) type Socket = Box<dyn Stream>;
pub(crate) struct Failure {
    pub reason: SourceFailure,
    pub gap: kyubi_core::GapCause,
    pub notices: Vec<SourceNotice>,
}
impl From<SourceFailure> for Failure {
    fn from(reason: SourceFailure) -> Self {
        Self {
            gap: kyubi_core::GapCause::Disconnected,
            reason,
            notices: Vec::new(),
        }
    }
}
pub(crate) struct Profile {
    pub directory: PathBuf,
    pub binding: String,
}
const CERTIFICATE: &str = "own/cert.der";
const PRIVATE_KEY: &str = "own/private/key.der";
impl CertificateProfile for Profile {
    fn binding(&self) -> String {
        self.binding.clone()
    }
    fn directory(&self) -> &Path {
        &self.directory
    }
    fn identity(&self) -> Option<IdentityPaths> {
        Some(IdentityPaths {
            certificate: self.directory.join(CERTIFICATE),
            private_key: self.directory.join(PRIVATE_KEY),
            encoding: Encoding::Der,
        })
    }
    fn peer_encoding(&self) -> Encoding {
        Encoding::Der
    }
    fn generate_identity(&self, days: NonZeroU32) -> Result<(), kyubi_security::Error> {
        use rsa::{
            RsaPrivateKey,
            pkcs1v15::{Signature, SigningKey},
            pkcs8::{EncodePrivateKey, EncodePublicKey},
            sha2::Sha256,
        };
        use x509_cert::{
            builder::{Builder, CertificateBuilder, Profile as XProfile},
            der::{Decode, Encode, asn1::ObjectIdentifier},
            ext::pkix::{BasicConstraints, ExtendedKeyUsage, KeyUsage, KeyUsages},
            name::Name,
            serial_number::SerialNumber,
            spki::SubjectPublicKeyInfoOwned,
            time::{Time, Validity},
        };
        const RSA_BITS: usize = 2048; // Cryptographic profile invariant, not a deployment knob.
        const SECONDS_PER_DAY: u64 = 86400;
        let key = RsaPrivateKey::new(&mut rand::rngs::OsRng, RSA_BITS).map_err(invalid)?;
        let public = key.to_public_key().to_public_key_der().map_err(invalid)?;
        let spki = SubjectPublicKeyInfoOwned::from_der(public.as_bytes()).map_err(invalid)?;
        let subject: Name = "CN=Kyubi IEC 104 client".parse().map_err(invalid)?;
        let start = SystemTime::now();
        let end = start
            .checked_add(Duration::from_secs(u64::from(days.get()) * SECONDS_PER_DAY))
            .ok_or(kyubi_security::Error::Material)?;
        let validity = Validity {
            not_before: Time::try_from(start).map_err(invalid)?,
            not_after: Time::try_from(end).map_err(invalid)?,
        };
        let signer = SigningKey::<Sha256>::new(key.clone());
        let serial: u64 = rand::random();
        let mut builder = CertificateBuilder::new(
            XProfile::Manual {
                issuer: Some(subject.clone()),
            },
            SerialNumber::from(serial.max(1)),
            validity,
            subject,
            spki,
            &signer,
        )
        .map_err(invalid)?;
        builder
            .add_extension(&BasicConstraints {
                ca: false,
                path_len_constraint: None,
            })
            .map_err(invalid)?;
        builder
            .add_extension(&KeyUsage(
                KeyUsages::DigitalSignature | KeyUsages::KeyEncipherment,
            ))
            .map_err(invalid)?;
        builder
            .add_extension(&ExtendedKeyUsage(vec![
                ObjectIdentifier::new("1.3.6.1.5.5.7.3.2").map_err(invalid)?,
            ]))
            .map_err(invalid)?;
        let der = builder
            .build::<Signature>()
            .map_err(invalid)?
            .to_der()
            .map_err(invalid)?;
        let encoded_key = key.to_pkcs8_der().map_err(invalid)?;
        let paths = self.identity().ok_or(kyubi_security::Error::Unsupported)?;
        for (path, bytes) in [
            (&paths.private_key, encoded_key.as_bytes()),
            (&paths.certificate, der.as_slice()),
        ] {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?;
            if path == &paths.private_key {
                kyubi_fs::owner_only(path)?;
            }
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        Ok(())
    }
    fn validate_identity(&self, material: &Material) -> Result<(), kyubi_security::Error> {
        for info in material.inspect(Encoding::Der)? {
            info.require_current(now())?;
            if info.is_ca {
                return Err(kyubi_security::Error::Material);
            }
        }
        Ok(())
    }
    fn peer_target(
        &self,
        material: &Material,
        time: i64,
    ) -> Result<PathBuf, kyubi_security::Error> {
        let certificates = material.inspect(Encoding::Der)?;
        if certificates.len() != 1 || !certificates[0].is_ca {
            return Err(kyubi_security::Error::Profile(
                "Import the verified issuing CA, not a leaf certificate".into(),
            ));
        }
        certificates[0].require_current(time)?;
        Ok(self
            .directory
            .join("trusted")
            .join(format!("{}.der", material.sha256())))
    }
    fn peer_details(&self) -> Vec<(String, String)> {
        vec![("Trust scope".into(),"Issuing CA for this connection only. TLS still checks hostname, validity, chain and signatures; no leaf auto-trust.".into())]
    }
}

#[derive(Debug)]
struct RecordingVerifier {
    inner: Arc<dyn ServerCertVerifier>,
    rejected: PathBuf,
    bytes: usize,
    notices: Arc<Mutex<Vec<SourceNotice>>>,
}
impl ServerCertVerifier for RecordingVerifier {
    fn verify_server_cert(
        &self,
        end: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        time: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let result = self.inner.verify_server_cert(end, chain, name, ocsp, time);
        if result.is_err() && end.len() <= self.bytes {
            let fingerprint = kyubi_security::fingerprint(end.as_ref());
            // One bounded observation slot per connection attempt, replaced rather than accumulated.
            let path = self.rejected.join("server.der");
            let saved = (|| -> std::io::Result<()> {
                kyubi_fs::create_dir_durable(&self.rejected)?;
                kyubi_fs::private_directory(&self.rejected)?;
                if let Ok(m) = std::fs::symlink_metadata(&path)
                    && (!m.is_file() || m.file_type().is_symlink())
                {
                    return Err(std::io::ErrorKind::InvalidInput.into());
                }
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&path)?;
                file.write_all(end.as_ref())?;
                file.sync_all()
            })();
            if saved.is_ok()
                && let Ok(mut notices) = self.notices.lock()
                && notices.is_empty()
            {
                notices.push(SourceNotice::ServerCertificateRejected {
                    thumbprint: fingerprint,
                    file: path.display().to_string(),
                });
            }
        }
        result
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        s: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(m, c, s)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        s: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(m, c, s)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}
pub(crate) async fn connect(
    settings: &Settings,
    index: usize,
    directory: &Path,
    security: SecurityPolicy,
) -> Result<(Socket, Vec<SourceNotice>), Failure> {
    let (host, port) = &settings.endpoints[index];
    let deadline = tokio::time::Instant::now() + settings.t0;
    let tcp = tokio::time::timeout_at(
        deadline,
        tokio::net::TcpStream::connect((host.as_str(), *port)),
    )
    .await
    .map_err(|_| SourceFailure::Unreachable)?
    .map_err(|_| SourceFailure::Unreachable)?;
    if !settings.tls {
        return Ok((Box::new(tcp), Vec::new()));
    }
    let pki = directory.join("pki");
    let cert_path = pki.join(CERTIFICATE);
    let material = Material::read(&cert_path, security.certificate_bytes)
        .map_err(|_| SourceFailure::TrustRequired)?;
    let info = material
        .inspect(Encoding::Der)
        .map_err(|_| SourceFailure::TrustRequired)?;
    let leaf = info.first().ok_or(SourceFailure::TrustRequired)?;
    if leaf.not_after_ms <= now() {
        return Err(Failure {
            reason: SourceFailure::IdentityExpired,
            gap: kyubi_core::GapCause::Disconnected,
            notices: vec![
                SourceNotice::ClientCertificateExpired {
                    file: cert_path.display().to_string(),
                    not_after: leaf.not_after.clone(),
                },
                SourceNotice::IdentityExpired {},
            ],
        });
    }
    if leaf.not_before_ms > now() {
        return Err(SourceFailure::TrustRequired.into());
    }
    let mut notices = Vec::new();
    const MILLIS_PER_DAY: i64 = 86_400_000;
    if leaf.not_after_ms - now() <= (settings.expiry_warning_days as i64) * MILLIS_PER_DAY {
        notices.push(SourceNotice::ClientCertificateExpiring {
            file: cert_path.display().to_string(),
            not_after: leaf.not_after.clone(),
        });
    }
    let mut roots = rustls::RootCertStore::empty();
    if let Ok(entries) = std::fs::read_dir(pki.join("trusted")) {
        for (index, entry) in entries.enumerate() {
            if index >= settings.trust_files {
                return Err(SourceFailure::Budget.into());
            }
            let path = entry.map_err(|_| SourceFailure::TrustRequired)?.path();
            let ca = Material::read(&path, security.certificate_bytes)
                .map_err(|_| SourceFailure::TrustRequired)?;
            let infos = ca
                .inspect(Encoding::Der)
                .map_err(|_| SourceFailure::TrustRequired)?;
            if infos.len() != 1 || !infos[0].is_ca || infos[0].require_current(now()).is_err() {
                return Err(SourceFailure::TrustRequired.into());
            }
            roots
                .add(CertificateDer::from(ca.bytes().to_vec()))
                .map_err(|_| SourceFailure::TrustRequired)?;
        }
    }
    // An empty root store is rejected locally; no permissive verifier exists.
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .map_err(|_| SourceFailure::TrustRequired)?;
    let observations = Arc::new(Mutex::new(Vec::new()));
    let verifier = Arc::new(RecordingVerifier {
        inner: verifier,
        rejected: pki.join("rejected"),
        bytes: security.certificate_bytes.get(),
        notices: observations.clone(),
    });
    let key = Zeroizing::new(
        kyubi_fs::read_bounded(&pki.join(PRIVATE_KEY), security.certificate_bytes)
            .map_err(|_| SourceFailure::TrustRequired)?,
    );
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| SourceFailure::Configuration)?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(
            vec![CertificateDer::from(material.bytes().to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec())),
        )
        .map_err(|_| SourceFailure::Authentication)?;
    let name = ServerName::try_from(host.clone()).map_err(|_| SourceFailure::Configuration)?;
    let result = tokio::time::timeout_at(
        deadline,
        TlsConnector::from(Arc::new(config)).connect(name, tcp),
    )
    .await;
    if let Ok(mut observed) = observations.lock() {
        notices.append(&mut observed);
    }
    match result {
        Ok(Ok(socket)) => Ok((Box::new(socket), notices)),
        _ => Err(Failure {
            reason: SourceFailure::Authentication,
            gap: kyubi_core::GapCause::Disconnected,
            notices,
        }),
    }
}
