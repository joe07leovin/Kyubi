//! HTTPS trust import profile for the shared certificate lifecycle.
use kyubi_security::{CertificateProfile, Encoding, Error, Material};
use std::path::{Path, PathBuf};
/// Connection-scoped CA trust, distinct from an exact source leaf.
pub struct HttpsCaProfile {
    binding: String,
    directory: PathBuf,
    target: PathBuf,
}
impl HttpsCaProfile {
    /// Caller supplies host-owned connection binding and managed trust paths.
    pub fn new(binding: String, directory: PathBuf, target: PathBuf) -> Result<Self, Error> {
        if binding.is_empty()
            || !directory.is_absolute()
            || target.parent() != Some(directory.as_path())
        {
            return Err(Error::Material);
        }
        Ok(Self {
            binding,
            directory,
            target,
        })
    }
}
impl CertificateProfile for HttpsCaProfile {
    fn binding(&self) -> String {
        format!("{}\0{}", self.binding, self.target.display())
    }
    fn directory(&self) -> &Path {
        &self.directory
    }
    fn peer_encoding(&self) -> Encoding {
        Encoding::Pem
    }
    fn peer_target(&self, material: &Material, _now_ms: i64) -> Result<PathBuf, Error> {
        let certificates = material.inspect(Encoding::Pem)?;
        if certificates.is_empty() {
            return Err(Error::Material);
        }
        for certificate in certificates {
            if !certificate.is_ca {
                return Err(Error::Profile(
                    "HTTPS CA import requires CA certificates, not a leaf pin".into(),
                ));
            }
        }
        Ok(self.target.clone())
    }
    fn peer_details(&self) -> Vec<(String, String)> {
        vec![("Trust scope".into(),"CA roots for this HTTPS connection only; native TLS hostname, chain and expiry validation remains enabled. This is not leaf pinning or automatic system-wide trust.".into())]
    }
}
