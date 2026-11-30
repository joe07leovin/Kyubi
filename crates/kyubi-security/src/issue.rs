//! One place that makes an RSA key and a certificate for it, self-issued or
//! issued by another identity made here. Adapters and tests pass plain data
//! (names, times, usages); key size and validity come from the caller.
//! The key and signature come from the RSA generation whose private-key
//! arithmetic is constant time (RUSTSEC-2023-0071 fixed).
use std::net::IpAddr;
use std::time::SystemTime;

use rsa::pkcs1v15::{Signature, SigningKey};
use rsa::pkcs8::{EncodePrivateKey, LineEnding};
use rsa::sha2::Sha256;
use x509_cert::builder::{Builder, CertificateBuilder, profile::BuilderProfile};
use x509_cert::certificate::TbsCertificate;
use x509_cert::der::Encode;
use x509_cert::der::asn1::{Ia5String, ObjectIdentifier, OctetString};
pub use x509_cert::der::flagset::FlagSet;
use x509_cert::ext::Extension;
pub use x509_cert::ext::pkix::KeyUsages;
use x509_cert::ext::pkix::constraints::name::GeneralSubtree;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{
    BasicConstraints, ExtendedKeyUsage, KeyUsage, NameConstraints, SubjectAltName,
};
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::{SubjectPublicKeyInfoOwned, SubjectPublicKeyInfoRef};
use x509_cert::time::{Time, Validity};
use zeroize::Zeroizing;

use crate::Error;

/// What the certificate says. Names are plain text; nothing here is parsed
/// from a peer.
#[derive(Debug)]
pub struct Request<'a> {
    /// Subject, for example `CN=Kyubi`.
    pub subject: &'a str,
    /// First instant the certificate is valid.
    pub not_before: SystemTime,
    /// Last instant the certificate is valid.
    pub not_after: SystemTime,
    /// Serial number; zero is replaced by a random one.
    pub serial: u64,
    /// Whether this identity may issue others.
    pub ca: bool,
    /// Key usage bits.
    pub key_usage: FlagSet<KeyUsages>,
    /// Extended key usage object identifiers, dotted.
    pub extended: &'a [&'a str],
    /// Alternative DNS names.
    pub dns: &'a [&'a str],
    /// Alternative addresses.
    pub ips: &'a [IpAddr],
    /// Alternative URIs.
    pub uris: &'a [&'a str],
}

/// A private key and the DER certificate made for it.
pub struct Identity {
    key: rsa::PrivateKey,
    subject: Name,
    certificate: Vec<u8>,
}

/// Self-issued, or issued by the given subject, with no extension added
/// beyond what the request asks for.
struct Manual {
    subject: Name,
    issuer: Option<Name>,
}
impl BuilderProfile for Manual {
    fn get_issuer(&self, subject: &Name) -> Name {
        self.issuer.clone().unwrap_or_else(|| subject.clone())
    }
    fn get_subject(&self) -> Name {
        self.subject.clone()
    }
    fn build_extensions(
        &self,
        _spk: SubjectPublicKeyInfoRef<'_>,
        _issuer_spk: SubjectPublicKeyInfoRef<'_>,
        _tbs: &TbsCertificate,
    ) -> x509_cert::builder::Result<Vec<Extension>> {
        Ok(Vec::new())
    }
}

fn material<E>(_: E) -> Error {
    Error::Material
}

impl Identity {
    /// Make a new key of `bits` and a certificate for it, signed by `issuer`
    /// or by itself.
    pub fn issue(request: &Request<'_>, bits: usize, issuer: Option<&Self>) -> Result<Self, Error> {
        Self::issue_within(request, bits, issuer, &[])
    }

    /// A self-issued authority (`request.ca`) that may issue only for the DNS names `permitted`
    /// and the names below them (a critical name constraints extension, RFC 5280 4.2.1.10): a
    /// computer that trusts it trusts nothing it issues for any other name.
    ///
    /// # Errors
    /// No name permitted, a request that is not an authority, or the key or certificate cannot
    /// be made.
    pub fn issue_authority(
        request: &Request<'_>,
        bits: usize,
        permitted: &[&str],
    ) -> Result<Self, Error> {
        if !request.ca || permitted.is_empty() {
            return Err(Error::Material);
        }
        Self::issue_within(request, bits, None, permitted)
    }

    fn issue_within(
        request: &Request<'_>,
        bits: usize,
        issuer: Option<&Self>,
        permitted: &[&str],
    ) -> Result<Self, Error> {
        let key = rsa::PrivateKey::new(&mut getrandom::SysRng, bits).map_err(material)?;
        let subject: Name = request.subject.parse().map_err(material)?;
        let spki = SubjectPublicKeyInfoOwned::from_key(&key.to_public_key()).map_err(material)?;
        let certificate =
            Self::certificate(request, spki, subject.clone(), issuer, &key, permitted)?;
        Ok(Self {
            key,
            subject,
            certificate,
        })
    }
    fn certificate(
        request: &Request<'_>,
        spki: SubjectPublicKeyInfoOwned,
        subject: Name,
        issuer: Option<&Self>,
        key: &rsa::PrivateKey,
        permitted: &[&str],
    ) -> Result<Vec<u8>, Error> {
        let validity = Validity::new(
            Time::try_from(request.not_before).map_err(Error::cause)?,
            Time::try_from(request.not_after).map_err(Error::cause)?,
        );
        let serial = match request.serial {
            0 => loop {
                let mut bytes = [0u8; 8];
                getrandom::fill(&mut bytes).map_err(Error::cause)?;
                // Positive and non-zero, as a serial number must be.
                let value = u64::from_be_bytes(bytes) >> 1;
                if value != 0 {
                    break value;
                }
            },
            fixed => fixed,
        };
        let profile = Manual {
            subject: subject.clone(),
            issuer: issuer.map(|i| i.subject.clone()),
        };
        let mut builder =
            CertificateBuilder::new(profile, SerialNumber::from(serial), validity, spki)
                .map_err(Error::cause)?;
        builder
            .add_extension(&BasicConstraints {
                ca: request.ca,
                path_len_constraint: None,
            })
            .map_err(Error::cause)?;
        builder
            .add_extension(&KeyUsage(request.key_usage))
            .map_err(Error::cause)?;
        if !request.extended.is_empty() {
            let oids = request
                .extended
                .iter()
                .map(|oid| ObjectIdentifier::new(oid).map_err(Error::cause))
                .collect::<Result<Vec<_>, _>>()?;
            builder
                .add_extension(&ExtendedKeyUsage(oids))
                .map_err(Error::cause)?;
        }
        let mut names = Vec::new();
        for uri in request.uris {
            names.push(GeneralName::UniformResourceIdentifier(
                Ia5String::new(*uri).map_err(Error::cause)?,
            ));
        }
        for dns in request.dns {
            names.push(GeneralName::DnsName(
                Ia5String::new(*dns).map_err(Error::cause)?,
            ));
        }
        for ip in request.ips {
            let octets = match ip {
                IpAddr::V4(v4) => v4.octets().to_vec(),
                IpAddr::V6(v6) => v6.octets().to_vec(),
            };
            names.push(GeneralName::IpAddress(
                OctetString::new(octets).map_err(Error::cause)?,
            ));
        }
        if !names.is_empty() {
            builder
                .add_extension(&SubjectAltName(names))
                .map_err(Error::cause)?;
        }
        if !permitted.is_empty() {
            let subtrees = permitted
                .iter()
                .map(|dns| {
                    Ok(GeneralSubtree {
                        base: GeneralName::DnsName(Ia5String::new(*dns).map_err(Error::cause)?),
                        minimum: 0,
                        maximum: None,
                    })
                })
                .collect::<Result<Vec<_>, Error>>()?;
            builder
                .add_extension(&NameConstraints {
                    permitted_subtrees: Some(subtrees),
                    excluded_subtrees: None,
                })
                .map_err(Error::cause)?;
        }
        let signer = SigningKey::<Sha256>::new(issuer.map_or(key, |i| &i.key).clone());
        let certificate = builder
            .build::<_, Signature>(&signer)
            .map_err(Error::cause)?
            .to_der()
            .map_err(Error::cause)?;
        Ok(certificate)
    }

    /// Load an existing issuing identity without exposing its private key.
    ///
    /// # Errors
    /// Refuses malformed material or a certificate whose public key differs from the private key.
    pub fn from_pem(certificate: &[u8], private_key: &str) -> Result<Self, Error> {
        use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};
        use x509_cert::der::{DecodePem, Encode};
        let key = rsa::PrivateKey::from_pkcs8_pem(private_key).map_err(Error::cause)?;
        let cert = x509_cert::Certificate::from_pem(certificate).map_err(Error::cause)?;
        let public = rsa::PublicKey::from_public_key_der(
            &cert
                .tbs_certificate()
                .subject_public_key_info()
                .to_der()
                .map_err(Error::cause)?,
        )
        .map_err(Error::cause)?;
        if public != key.to_public_key() {
            return Err(Error::Material);
        }
        Ok(Self {
            key,
            subject: cert.tbs_certificate().subject().clone(),
            certificate: cert.to_der().map_err(Error::cause)?,
        })
    }

    /// Make a PKCS#10 request proving possession of this identity's private key.
    ///
    /// # Errors
    /// Returns certificate-request construction or signing failures with their causes.
    pub fn request_der(&self) -> Result<Vec<u8>, Error> {
        let builder =
            x509_cert::request::RequestBuilder::new(self.subject.clone()).map_err(Error::cause)?;
        let signer = SigningKey::<Sha256>::new(self.key.clone());
        builder
            .build::<_, Signature>(&signer)
            .map_err(Error::cause)?
            .to_der()
            .map_err(Error::cause)
    }

    /// Verify a bounded RSA/SHA-256 request, ignoring its requested names and extensions.
    ///
    /// # Errors
    /// Refuses malformed requests, unsupported signature algorithms, weak keys or invalid signatures.
    pub fn verify_request(request: &[u8], minimum_bits: usize) -> Result<(), Error> {
        Self::request_key(request, minimum_bits).map(|_| ())
    }
    fn request_key(
        request: &[u8],
        minimum_bits: usize,
    ) -> Result<SubjectPublicKeyInfoOwned, Error> {
        use rsa::pkcs8::DecodePublicKey;
        use rsa::signature::Verifier;
        use rsa::traits::PublicKeyParts;
        use x509_cert::der::Decode;
        let csr = x509_cert::request::CertReq::from_der(request).map_err(Error::cause)?;
        // PKCS#1 SHA-256 signature algorithm, a protocol identifier rather than a deployment limit.
        if csr.algorithm.oid.to_string() != "1.2.840.113549.1.1.11" {
            return Err(Error::Unsupported);
        }
        let public = rsa::PublicKey::from_public_key_der(
            &csr.info.public_key.to_der().map_err(Error::cause)?,
        )
        .map_err(Error::cause)?;
        if u64::from(public.n().bit_width()) < minimum_bits as u64 {
            return Err(Error::Material);
        }
        let signature = Signature::try_from(csr.signature.as_bytes().ok_or(Error::Material)?)
            .map_err(Error::cause)?;
        rsa::pkcs1v15::VerifyingKey::<Sha256>::new(public)
            .verify(&csr.info.to_der().map_err(Error::cause)?, &signature)
            .map_err(Error::cause)?;
        Ok(csr.info.public_key)
    }

    /// Issue only the caller's approved names/usages for the key proved by the CSR.
    ///
    /// # Errors
    /// Refuses invalid proof, a non-CA issuer, or a lifetime extending beyond the issuer.
    pub fn sign_request(
        &self,
        csr: &[u8],
        request: &Request<'_>,
        minimum_bits: usize,
    ) -> Result<Vec<u8>, Error> {
        use x509_cert::der::Decode;
        let key = Self::request_key(csr, minimum_bits)?;
        let certificate =
            x509_cert::Certificate::from_der(&self.certificate).map_err(Error::cause)?;
        let tbs = certificate.tbs_certificate();
        let ca = tbs
            .get_extension::<BasicConstraints>()
            .map_err(Error::cause)?
            .is_some_and(|(_, c)| c.ca);
        let usage = tbs
            .get_extension::<KeyUsage>()
            .map_err(Error::cause)?
            .is_some_and(|(_, u)| u.0.contains(KeyUsages::KeyCertSign));
        let before = Time::try_from(request.not_before).map_err(Error::cause)?;
        let after = Time::try_from(request.not_after).map_err(Error::cause)?;
        if !ca
            || !usage
            || before.to_unix_duration() < tbs.validity().not_before.to_unix_duration()
            || after.to_unix_duration() > tbs.validity().not_after.to_unix_duration()
        {
            return Err(Error::Material);
        }
        Self::certificate(
            request,
            key,
            request.subject.parse().map_err(Error::cause)?,
            Some(self),
            &self.key,
            &[],
        )
    }

    /// The certificate, DER.
    pub fn certificate_der(&self) -> &[u8] {
        &self.certificate
    }
    /// The certificate, PEM.
    ///
    /// # Errors
    /// Returns certificate decoding or PEM encoding errors with their causes.
    pub fn certificate_pem(&self) -> Result<String, Error> {
        Self::certificate_to_pem(&self.certificate)
    }
    /// Convert a verified public certificate's DER representation to PEM.
    ///
    /// # Errors
    /// Refuses malformed DER and preserves the encoding error cause.
    pub fn certificate_to_pem(certificate: &[u8]) -> Result<String, Error> {
        use x509_cert::der::Decode;
        x509_cert::Certificate::from_der(certificate).map_err(Error::cause)?;
        x509_cert::der::pem::encode_string("CERTIFICATE", LineEnding::LF, certificate)
            .map_err(Error::cause)
    }
    /// The private key, PKCS#8 DER.
    pub fn private_key_der(&self) -> Result<Zeroizing<Vec<u8>>, Error> {
        Ok(Zeroizing::new(
            self.key
                .to_pkcs8_der()
                .map_err(material)?
                .as_bytes()
                .to_vec(),
        ))
    }
    /// The private key, PKCS#8 PEM.
    pub fn private_key_pem(&self) -> Result<Zeroizing<String>, Error> {
        Ok(Zeroizing::new(
            self.key
                .to_pkcs8_pem(LineEnding::LF)
                .map_err(material)?
                .to_string(),
        ))
    }
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity")
            .field("subject", &self.subject)
            .field("private_key", &"[redacted]")
            .finish()
    }
}
