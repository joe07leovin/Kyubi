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
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{BasicConstraints, ExtendedKeyUsage, KeyUsage, SubjectAltName};
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::{SubjectPublicKeyInfoOwned, SubjectPublicKeyInfoRef};
use x509_cert::time::{Time, Validity};
use zeroize::Zeroizing;

use crate::Error;

/// What the certificate says. Names are plain text; nothing here is parsed
/// from a peer.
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
        let key = rsa::PrivateKey::new(&mut getrandom::SysRng, bits).map_err(material)?;
        let subject: Name = request.subject.parse().map_err(material)?;
        let spki = SubjectPublicKeyInfoOwned::from_key(&key.to_public_key()).map_err(material)?;
        let validity = Validity::new(
            Time::try_from(request.not_before).map_err(material)?,
            Time::try_from(request.not_after).map_err(material)?,
        );
        let serial = match request.serial {
            0 => loop {
                let mut bytes = [0u8; 8];
                getrandom::fill(&mut bytes).map_err(material)?;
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
                .map_err(material)?;
        builder
            .add_extension(&BasicConstraints {
                ca: request.ca,
                path_len_constraint: None,
            })
            .map_err(material)?;
        builder
            .add_extension(&KeyUsage(request.key_usage))
            .map_err(material)?;
        if !request.extended.is_empty() {
            let oids = request
                .extended
                .iter()
                .map(|oid| ObjectIdentifier::new(oid).map_err(material))
                .collect::<Result<Vec<_>, _>>()?;
            builder
                .add_extension(&ExtendedKeyUsage(oids))
                .map_err(material)?;
        }
        let mut names = Vec::new();
        for uri in request.uris {
            names.push(GeneralName::UniformResourceIdentifier(
                Ia5String::new(*uri).map_err(material)?,
            ));
        }
        for dns in request.dns {
            names.push(GeneralName::DnsName(
                Ia5String::new(*dns).map_err(material)?,
            ));
        }
        for ip in request.ips {
            let octets = match ip {
                IpAddr::V4(v4) => v4.octets().to_vec(),
                IpAddr::V6(v6) => v6.octets().to_vec(),
            };
            names.push(GeneralName::IpAddress(
                OctetString::new(octets).map_err(material)?,
            ));
        }
        if !names.is_empty() {
            builder
                .add_extension(&SubjectAltName(names))
                .map_err(material)?;
        }
        let signer = SigningKey::<Sha256>::new(issuer.map_or(&key, |i| &i.key).clone());
        let certificate = builder
            .build::<_, Signature>(&signer)
            .map_err(material)?
            .to_der()
            .map_err(material)?;
        Ok(Self {
            key,
            subject,
            certificate,
        })
    }
    /// The certificate, DER.
    pub fn certificate_der(&self) -> &[u8] {
        &self.certificate
    }
    /// The certificate, PEM.
    pub fn certificate_pem(&self) -> Result<String, Error> {
        x509_cert::der::pem::encode_string("CERTIFICATE", LineEnding::LF, &self.certificate)
            .map_err(material)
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
