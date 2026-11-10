//! OPC UA identity, SDK generation and exact-leaf placement for shared preparation.
use super::{OpcUaDevice, application_uri, create_client_certificate, inspect_server_certificate};
use kyubi_core::{EdgeId, TimestampMs};
use kyubi_security::{CertificateProfile, Encoding, Error, IdentityPaths, Material};
use opcua::crypto::{CertificateStore, X509};
use std::{
    num::NonZeroU32,
    path::{Path, PathBuf},
};

/// Protocol rules only; filesystem coordination and review live in kyubi-security.
pub struct OpcUaCertificateProfile {
    device: OpcUaDevice,
    edge: EdgeId,
    directory: PathBuf,
}
impl OpcUaCertificateProfile {
    /// Preserve the existing device/edge application URI and PKI layout.
    pub fn new(device: OpcUaDevice, edge: EdgeId) -> Result<Self, Error> {
        device
            .certificate_subject
            .validate()
            .map_err(Error::Profile)?;
        let directory = device
            .security
            .pki_dir()
            .ok_or(Error::Unsupported)?
            .to_owned();
        Ok(Self {
            device,
            edge,
            directory,
        })
    }
}
impl CertificateProfile for OpcUaCertificateProfile {
    fn binding(&self) -> String {
        let legacy = format!(
            "{}\0{}\0{}",
            application_uri(&self.device, &self.edge),
            self.device.endpoint.as_str(),
            self.directory.display()
        );
        if self.device.certificate_subject == super::CertificateSubject::default() {
            legacy
        } else {
            format!(
                "{legacy}\0subject-v1\0{:?}",
                self.device.certificate_subject.values()
            )
        }
    }
    fn directory(&self) -> &Path {
        &self.directory
    }
    fn identity(&self) -> Option<IdentityPaths> {
        let store = CertificateStore::new(&self.directory);
        Some(IdentityPaths {
            certificate: store.own_certificate_path(),
            private_key: store.own_private_key_path(),
            encoding: Encoding::Der,
        })
    }
    fn generate_identity(&self, days: NonZeroU32) -> Result<(), Error> {
        create_client_certificate(&self.device, &self.edge, days.get(), false)
            .map_err(|error| Error::Profile(error.to_string()))?;
        Ok(())
    }
    fn replace_identity(&self, days: NonZeroU32) -> Result<(), Error> {
        create_client_certificate(&self.device, &self.edge, days.get(), true)
            .map_err(|error| Error::Profile(error.to_string()))?;
        Ok(())
    }
    fn validate_identity(&self, material: &Material) -> Result<(), Error> {
        X509::from_der(material.bytes())
            .map_err(|_| Error::Material)?
            .is_application_uri_valid(&application_uri(&self.device, &self.edge))
            .map_err(|_| {
                Error::Profile("client application URI differs from this connection".into())
            })?;
        Ok(())
    }
    fn identity_details(&self) -> Vec<(String, String)> {
        vec![
            ("Application URI".into(), application_uri(&self.device,&self.edge)),
            ("Requested subject".into(), self.device.certificate_subject.summary()),
            ("Next step".into(), "Give only the public certificate to the PLC owner for read-only access; the server must authorize it".into()),
        ]
    }
    fn peer_encoding(&self) -> Encoding {
        Encoding::Der
    }
    fn peer_target(&self, material: &Material, now_ms: i64) -> Result<PathBuf, Error> {
        inspect_server_certificate(&self.device, material.bytes(), TimestampMs::new(now_ms))
            .map_err(|error| Error::Profile(error.to_string()))?;
        let certificate = X509::from_der(material.bytes()).map_err(|_| Error::Material)?;
        let name = CertificateStore::cert_file_name(&certificate);
        if name.contains(['/', '\\', ':']) {
            return Err(Error::Material);
        }
        Ok(CertificateStore::new(&self.directory)
            .trusted_certs_dir()
            .join(name))
    }
    fn observation_directory(&self) -> Option<PathBuf> {
        Some(CertificateStore::new(&self.directory).rejected_certs_dir())
    }
    fn remove_observed_after_trust(&self) -> bool {
        true
    }
    fn peer_details(&self) -> Vec<(String, String)> {
        vec![("Trust scope".into(),"Exact OPC UA leaf for this identity; hostname, expiry, application URI and security policy remain checked on connection".into())]
    }
}
