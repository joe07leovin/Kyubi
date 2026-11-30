//! Shared local certificate lifecycle and credential resolution. No protocol, network or UI logic.
pub mod approval;
pub mod credentials;
pub mod first_run;
pub mod issue;
pub mod keyring;
pub mod keys;
pub mod pem_file;
pub mod release;
pub mod secret_store;
use kyubi_adapter_contract::connection_setup::{SetupReport, SetupReview};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    num::{NonZeroU32, NonZeroUsize},
    path::{Path, PathBuf},
};
use x509_cert::{
    Certificate,
    der::{Decode, Encode},
};

/// Redacted errors preserve existing material and never contain private bytes.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Original parser, signature or certificate-builder failure, retained for diagnostics.
    #[error("certificate operation failed: {source}")]
    Cause {
        /// Original typed causal chain; no key material is formatted by these parsers.
        #[source]
        source: std::sync::Arc<dyn std::error::Error + Send + Sync>,
    },
    /// Local file operation failed.
    #[error("certificate storage operation failed: {0}")]
    Io(#[from] std::io::Error),
    /// Supplied certificate is malformed or ambiguous.
    #[error("invalid certificate material")]
    Material,
    /// Explicit byte budget exceeded.
    #[error("certificate byte budget exceeded")]
    Budget,
    /// Review no longer matches input or state.
    #[error("certificate, identity or settings changed; review again")]
    Stale,
    /// Existing data would be overwritten or identity is incomplete.
    #[error("existing or incomplete identity/trust material must not be overwritten")]
    Existing,
    /// Another local preparation owns this identity.
    #[error("certificate preparation is already running for this identity")]
    Busy,
    /// Profile does not support the requested action.
    #[error("certificate action is unsupported by this profile")]
    Unsupported,
    /// Adapter-specific validation failed; never a permission to bypass it.
    #[error("certificate profile rejected material: {0}")]
    Profile(String),
    /// Preparation happened but completion evidence failed.
    #[error("local action may have completed; inspect before retrying")]
    Uncertain,
}
impl Error {
    /// Preserve a typed cause at the shared certificate boundary.
    pub fn cause(source: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Cause {
            source: std::sync::Arc::new(source),
        }
    }
}
/// SHA-256 of exact bytes, independent of any protocol's display fingerprint.
pub fn fingerprint(bytes: &[u8]) -> String {
    kyubi_fs::hex::encode(&Sha256::digest(bytes))
}
/// Bounded public certificate bytes; do not use this type for private keys.
#[derive(Clone)]
pub struct Material {
    bytes: Vec<u8>,
    sha256: String,
}
impl Material {
    /// Exact original file representation, without conversion/re-serialization.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    /// Exact-file fingerprint used to pin a reviewed input.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
    /// Read at most limit bytes, including a growth check after metadata.
    pub fn read(path: &Path, limit: NonZeroUsize) -> Result<Self, Error> {
        if std::fs::metadata(path)?.len() > limit.get() as u64 {
            return Err(Error::Budget);
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take((limit.get() as u64).saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() > limit.get() {
            return Err(Error::Budget);
        }
        Ok(Self {
            sha256: fingerprint(&bytes),
            bytes,
        })
    }
    /// Read deployment trust only if it still matches its approved fingerprint.
    pub fn read_pinned(path: &Path, expected: &str, limit: NonZeroUsize) -> Result<Self, Error> {
        let value = Self::read(path, limit)?;
        if value.sha256 != expected {
            return Err(Error::Stale);
        }
        Ok(value)
    }
    /// Inspect public X.509 data. This is not chain/hostname/policy validation.
    pub fn inspect(&self, encoding: Encoding) -> Result<Vec<CertificateInfo>, Error> {
        let certs = match encoding {
            Encoding::Der => vec![Certificate::from_der(&self.bytes).map_err(|_| Error::Material)?],
            Encoding::Pem => {
                let input = self.bytes.trim_ascii();
                if input.is_empty() {
                    return Err(Error::Material);
                }
                Certificate::load_pem_chain(input).map_err(|_| Error::Material)?
            }
        };
        if certs.is_empty() {
            return Err(Error::Material);
        }
        certs
            .into_iter()
            .map(|certificate| {
                let tbs = certificate.tbs_certificate();
                // Judge the names by their values, not their printed form: printing
                // escapes control characters, so they would never be seen there.
                if [tbs.subject(), tbs.issuer()]
                    .into_iter()
                    .any(name_has_control)
                {
                    return Err(Error::Material);
                }
                let subject = tbs.subject().to_string();
                let issuer = tbs.issuer().to_string();
                let before = certificate.tbs_certificate().validity().not_before;
                let after = certificate.tbs_certificate().validity().not_after;
                let millis = |value: std::time::Duration| {
                    i64::try_from(value.as_millis()).map_err(|_| Error::Material)
                };
                Ok(CertificateInfo {
                    subject,
                    issuer,
                    sha256: fingerprint(&certificate.to_der().map_err(|_| Error::Material)?),
                    is_ca: certificate
                        .tbs_certificate()
                        .get_extension::<x509_cert::ext::pkix::BasicConstraints>()
                        .map_err(|_| Error::Material)?
                        .is_some_and(|(_, value)| value.ca),
                    not_before_ms: millis(before.to_unix_duration())?,
                    not_after_ms: millis(after.to_unix_duration())?,
                    not_before: before.to_date_time().to_string(),
                    not_after: after.to_date_time().to_string(),
                })
            })
            .collect()
    }
}
/// Whether any attribute of `name` holds a control character. A value that is
/// not a text type is printed as hex, so it cannot carry one to a screen.
fn name_has_control(name: &x509_cert::name::Name) -> bool {
    use x509_cert::der::{Tag, Tagged};
    name.iter().any(|attribute| {
        let value = &attribute.value;
        let bytes = value.value();
        match value.tag() {
            Tag::BmpString => {
                let units = bytes
                    .chunks(2)
                    .map(|pair| u16::from_be_bytes([pair[0], *pair.get(1).unwrap_or(&0)]));
                char::decode_utf16(units).any(|c| c.map_or(true, char::is_control))
            }
            Tag::Utf8String
            | Tag::PrintableString
            | Tag::Ia5String
            | Tag::VisibleString
            | Tag::TeletexString => String::from_utf8_lossy(bytes).chars().any(char::is_control),
            _ => false,
        }
    })
}
/// Certificate representation supplied by the profile, not guessed from a URL.
#[derive(Clone, Copy)]
pub enum Encoding {
    /// Binary X.509 certificate.
    Der,
    /// PEM certificate or certificate chain.
    Pem,
}
/// Public protocol-neutral identity and expiry information.
#[derive(Debug, Clone)]
pub struct CertificateInfo {
    /// Basic Constraints CA flag, independent of a protocol's trust policy.
    pub is_ca: bool,
    /// Subject name.
    pub subject: String,
    /// Issuer name.
    pub issuer: String,
    /// Fingerprint of this certificate's DER representation.
    pub sha256: String,
    /// Validity start, Unix milliseconds.
    pub not_before_ms: i64,
    /// Validity end, Unix milliseconds.
    pub not_after_ms: i64,
    /// Readable validity start.
    pub not_before: String,
    /// Readable validity end.
    pub not_after: String,
}
impl CertificateInfo {
    /// Expired/not-yet-valid material is never approved by the shared workflow.
    pub fn require_current(&self, now_ms: i64) -> Result<(), Error> {
        if now_ms < self.not_before_ms || now_ms >= self.not_after_ms {
            return Err(Error::Profile("certificate is not valid now".into()));
        }
        Ok(())
    }
}
/// Existing identity placement is profile-defined and remains unchanged.
pub struct IdentityPaths {
    /// Public certificate path.
    pub certificate: PathBuf,
    /// Protected private-key path, never exported in a report.
    pub private_key: PathBuf,
    /// Public certificate representation.
    pub encoding: Encoding,
}
/// Protocol rules and placement; common workflow never switches on profile names.
pub trait CertificateProfile {
    /// Stable binding for source, endpoint and identity settings.
    fn binding(&self) -> String;
    /// Identity-local coordination directory.
    fn directory(&self) -> &Path;
    /// Supported client identity paths, if client preparation is supported.
    fn identity(&self) -> Option<IdentityPaths> {
        None
    }
    /// Adapter/SDK generation preserves that protocol's identity and wire format.
    /// The common coordinator protects its destination directory before calling.
    fn generate_identity(&self, _days: NonZeroU32) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    /// Explicit replacement; implementations preserve their native identity
    /// format. The coordinator holds the identity-local lease and records review.
    fn replace_identity(&self, _days: NonZeroU32) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    /// Validate protocol-specific client identity requirements.
    fn validate_identity(&self, _material: &Material) -> Result<(), Error> {
        Ok(())
    }
    /// Protocol-specific client provisioning guidance, with no secrets.
    fn identity_details(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// Encoding expected for reviewed public trust material.
    fn peer_encoding(&self) -> Encoding;
    /// Validate protocol-specific trust rules and return its exact destination.
    fn peer_target(&self, material: &Material, now_ms: i64) -> Result<PathBuf, Error>;
    /// Bound observed material to a profile-specific directory where required.
    fn observation_directory(&self) -> Option<PathBuf> {
        None
    }
    /// A rejected leaf may need moving; an imported CA file must remain intact.
    fn remove_observed_after_trust(&self) -> bool {
        false
    }
    /// Explain this profile's trust semantics without changing shared UI logic.
    fn peer_details(&self) -> Vec<(String, String)> {
        Vec::new()
    }
}
/// Exact public material pinned to one profile's tested/declared settings.
#[derive(Clone)]
pub struct ObservedMaterial {
    binding: String,
    path: PathBuf,
    sha256: String,
}
impl ObservedMaterial {
    /// Capture a tested certificate or explicitly selected import. No trust granted.
    pub fn capture(
        profile: &dyn CertificateProfile,
        path: &Path,
        limit: NonZeroUsize,
    ) -> Result<Self, Error> {
        let material = Material::read(path, limit)?;
        Ok(Self {
            binding: profile.binding(),
            path: path.to_owned(),
            sha256: material.sha256,
        })
    }
    /// Reviewed exact-file fingerprint.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
    fn load(
        &self,
        profile: &dyn CertificateProfile,
        limit: NonZeroUsize,
    ) -> Result<Material, Error> {
        if self.binding != profile.binding() {
            return Err(Error::Stale);
        }
        let path = self.path.canonicalize()?;
        if let Some(directory) = profile.observation_directory()
            && path.parent() != Some(directory.canonicalize()?.as_path())
        {
            return Err(Error::Stale);
        }
        Material::read_pinned(&path, &self.sha256, limit)
    }
}
/// Supported common local actions, independent of adapter action labels.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Create or inspect a protected local client identity.
    ClientIdentity,
    /// Create only; an existing identity must never turn this into replacement.
    CreateIdentity,
    /// Replace only after the exact current identity/configuration was reviewed.
    ReplaceIdentity,
    /// Explicitly approve observed/imported trust material.
    TrustServer,
}
impl TryFrom<&str> for Action {
    type Error = Error;
    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "client_identity" => Ok(Self::ClientIdentity),
            "create_identity" => Ok(Self::CreateIdentity),
            "replace_identity" => Ok(Self::ReplaceIdentity),
            "trust_server" => Ok(Self::TrustServer),
            _ => Err(Error::Unsupported),
        }
    }
}
/// Explicit resource/lifetime settings supplied by deployment configuration.
pub struct Limits {
    /// Maximum encoded public certificate/bundle bytes.
    pub certificate_bytes: NonZeroUsize,
    /// Lifetime requested for a newly generated identity.
    pub validity_days: NonZeroU32,
}
/// Host-owned audit and stale-configuration binding. Never secret material.
pub struct Context {
    /// Adapter registration identity, recorded without dispatching on it.
    pub adapter: String,
    /// Connection identity.
    pub connection: String,
    /// Configured endpoint.
    pub endpoint: String,
    /// Host configuration digest.
    pub config_digest: String,
    /// Local actor.
    pub actor: String,
    /// Host-assigned current time.
    pub now_ms: i64,
}
/// Shared review, no-overwrite, protected-key, publication and receipt coordinator.
pub struct Preparation {
    /// Validated host context.
    pub context: Context,
    /// Explicit preparation budgets.
    pub limits: Limits,
    /// Existing local review evidence directory.
    pub receipts: PathBuf,
}
impl Preparation {
    fn peer(
        &self,
        profile: &dyn CertificateProfile,
        observed: Option<&ObservedMaterial>,
    ) -> Result<(Material, PathBuf), Error> {
        let material = observed
            .ok_or(Error::Stale)?
            .load(profile, self.limits.certificate_bytes)?;
        for info in material.inspect(profile.peer_encoding())? {
            info.require_current(self.context.now_ms)?;
        }
        let target = profile.peer_target(&material, self.context.now_ms)?;
        if !target.is_absolute() {
            return Err(Error::Material);
        }
        if target.try_exists()?
            && Material::read(&target, self.limits.certificate_bytes)?.bytes() != material.bytes()
        {
            return Err(Error::Existing);
        }
        Ok((material, target))
    }
    /// Pure review: no key creation, trust mutation, receipt or directory writes.
    pub fn review(
        &self,
        profile: &dyn CertificateProfile,
        action: Action,
        observed: Option<&ObservedMaterial>,
    ) -> Result<SetupReview, Error> {
        if !profile.directory().is_absolute() {
            return Err(Error::Material);
        }
        let mut details = vec![
            ("Endpoint".into(), self.context.endpoint.clone()),
            (
                "Identity directory".into(),
                profile.directory().display().to_string(),
            ),
        ];
        let (fingerprint, summary, state) = match action {
            Action::ClientIdentity | Action::CreateIdentity | Action::ReplaceIdentity => {
                let paths = profile.identity().ok_or(Error::Unsupported)?;
                let has_cert = paths.certificate.try_exists()?;
                let has_key = paths.private_key.try_exists()?;
                if has_cert != has_key {
                    return Err(Error::Existing);
                }
                if has_cert && matches!(action, Action::CreateIdentity) {
                    return Err(Error::Existing);
                }
                let fingerprint = if has_cert {
                    let material =
                        Material::read(&paths.certificate, self.limits.certificate_bytes)?;
                    // Explicit replacement may change the application identity.
                    // Bind the old public material here; validate the new identity
                    // after generation before reporting success.
                    if !matches!(action, Action::ReplaceIdentity) {
                        profile.validate_identity(&material)?;
                    }
                    append_info(&mut details, &material, paths.encoding)?;
                    material.sha256
                } else {
                    "new-identity".into()
                };
                details.extend([
                    (
                        "Public client certificate".into(),
                        paths.certificate.display().to_string(),
                    ),
                    (
                        "Private key".into(),
                        "Approval enforces owner-only access without changing key contents; never export it".into(),
                    ),
                    (
                        "Configured lifetime for new certificates (days)".into(),
                        self.limits.validity_days.to_string(),
                    ),
                ]);
                details.extend(profile.identity_details());
                let summary = match action {
                    Action::ReplaceIdentity => {
                        "Replace client identity; the source owner must authorize the new public certificate"
                    }
                    Action::CreateIdentity => {
                        "Create a new client identity; existing material is never overwritten"
                    }
                    _ => "Prepare or show client identity",
                };
                (fingerprint, summary, has_cert)
            }
            Action::TrustServer => {
                let (material, target) = self.peer(profile, observed)?;
                append_info(&mut details, &material, profile.peer_encoding())?;
                details.extend([("Exact-file SHA-256".into(),material.sha256.clone()),("Trust destination".into(),target.display().to_string()),("Required verification".into(),"Compare the fingerprint independently with the source owner before confirming".into())]);
                details.extend(profile.peer_details());
                (
                    material.sha256,
                    "Review certificate trust",
                    target.try_exists()?,
                )
            }
        };
        let bytes = serde_json::to_vec(&(
            action,
            profile.binding(),
            &self.context.config_digest,
            &fingerprint,
            self.limits.validity_days.get(),
            &self.context.adapter,
            &self.context.connection,
            &self.context.endpoint,
            &self.context.actor,
            state,
        ))
        .map_err(|_| Error::Material)?;
        Ok(SetupReview {
            digest: crate::fingerprint(&bytes),
            report: SetupReport {
                summary: summary.into(),
                details,
            },
        })
    }
    /// Execute only a still-current review. Effects occur off UI threads in callers.
    pub fn execute(
        &self,
        profile: &dyn CertificateProfile,
        action: Action,
        expected: &str,
        observed: Option<&ObservedMaterial>,
    ) -> Result<SetupReport, Error> {
        if self.review(profile, action, observed)?.digest != expected {
            return Err(Error::Stale);
        }
        kyubi_fs::create_dir_durable(profile.directory())?;
        let _lease =
            kyubi_fs::FileLease::acquire(&profile.directory().join("setup")).map_err(|error| {
                if error.kind() == std::io::ErrorKind::WouldBlock {
                    Error::Busy
                } else {
                    Error::Io(error)
                }
            })?;
        let reviewed = self.review(profile, action, observed)?;
        if reviewed.digest != expected {
            return Err(Error::Stale);
        }
        let approved = self.receipt(
            action,
            expected,
            "approved",
            observed.map(|value| value.sha256.as_str()),
        )?;
        let material = match action {
            Action::ClientIdentity | Action::CreateIdentity | Action::ReplaceIdentity => {
                let result = (|| {
                    let paths = profile.identity().ok_or(Error::Unsupported)?;
                    if !paths.certificate.try_exists()? || matches!(action, Action::ReplaceIdentity)
                    {
                        let private = paths.private_key.parent().ok_or(Error::Material)?;
                        kyubi_fs::create_dir_durable(private)?;
                        kyubi_fs::private_directory(private)?;
                        if matches!(action, Action::ReplaceIdentity)
                            && paths.certificate.try_exists()?
                        {
                            profile.replace_identity(self.limits.validity_days)?;
                        } else {
                            profile.generate_identity(self.limits.validity_days)?;
                        }
                        for path in [&paths.certificate, &paths.private_key] {
                            std::fs::OpenOptions::new()
                                .write(true)
                                .open(path)?
                                .sync_all()?;
                            kyubi_fs::sync_dir(path.parent().ok_or(Error::Material)?)?;
                        }
                        kyubi_fs::sync_dir(profile.directory())?;
                    }
                    kyubi_fs::owner_only(&paths.private_key)?;
                    let material =
                        Material::read(&paths.certificate, self.limits.certificate_bytes)?;
                    profile.validate_identity(&material)?;
                    Ok::<_, Error>(material)
                })();
                if matches!(action, Action::CreateIdentity | Action::ReplaceIdentity) {
                    result.map_err(|_| Error::Uncertain)?
                } else {
                    result?
                }
            }

            Action::TrustServer => {
                let (material, target) = self.peer(profile, observed)?;
                kyubi_fs::create_dir_durable(target.parent().ok_or(Error::Material)?)?;
                if !target.try_exists()? {
                    let mut file = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&target)?;
                    file.write_all(material.bytes())?;
                    file.sync_all()?;
                    kyubi_fs::sync_dir(target.parent().ok_or(Error::Material)?)?;
                }
                if profile.remove_observed_after_trust() {
                    let source = observed.ok_or(Error::Stale)?;
                    source.load(profile, self.limits.certificate_bytes)?;
                    if source.path.canonicalize()? == target.canonicalize()? {
                        return Err(Error::Existing);
                    }
                    std::fs::remove_file(&source.path)?;
                    kyubi_fs::sync_dir(source.path.parent().ok_or(Error::Material)?)?;
                }
                material
            }
        };
        let completed = self
            .receipt(action, expected, "completed", Some(material.sha256()))
            .map_err(|_| Error::Uncertain)?;
        let mut report = if !matches!(action, Action::TrustServer) {
            self.review(profile, Action::ClientIdentity, observed)?
                .report
        } else {
            reviewed.report
        };
        report.summary = "Local preparation completed; test the connection next".into();
        report.details.extend([
            ("Approval receipt".into(), approved.display().to_string()),
            ("Completion receipt".into(), completed.display().to_string()),
        ]);
        Ok(report)
    }
    fn receipt(
        &self,
        action: Action,
        digest: &str,
        phase: &str,
        certificate_sha256: Option<&str>,
    ) -> Result<PathBuf, Error> {
        let context = &self.context;
        let at_ms = i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| Error::Material)?
                .as_millis(),
        )
        .map_err(|_| Error::Material)?;
        let bytes=serde_json::to_vec_pretty(&serde_json::json!({"version":1,"actor":context.actor,"at_ms":at_ms,"adapter":context.adapter,"connection":context.connection,"endpoint":context.endpoint,"action":action,"review_digest":digest,"phase":phase,"certificate_sha256":certificate_sha256})).map_err(|_|Error::Material)?;
        kyubi_fs::create_dir_durable(&self.receipts)?;
        let path = self.receipts.join(format!("{}.json", fingerprint(&bytes)));
        if path.try_exists()? {
            let limit = NonZeroUsize::new(bytes.len()).ok_or(Error::Material)?;
            if Material::read(&path, limit)?.bytes() != bytes {
                return Err(Error::Existing);
            }
        } else {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        kyubi_fs::sync_dir(&self.receipts)?;
        Ok(path)
    }
}
fn append_info(
    details: &mut Vec<(String, String)>,
    material: &Material,
    encoding: Encoding,
) -> Result<(), Error> {
    for info in material.inspect(encoding)? {
        details.extend([
            ("Subject".into(), info.subject),
            ("Issuer".into(), info.issuer),
            ("SHA-256".into(), info.sha256),
            ("Valid from".into(), info.not_before),
            ("Valid until".into(), info.not_after),
        ]);
    }
    Ok(())
}

/// The owners of this crate's record kinds (the `Encrypted` record), for a reader built by the
/// composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![
        kyubi_core::kinds::owner::<keyring::Encrypted>(),
        kyubi_core::kinds::owner::<approval::trust::TrustRecord>(),
    ]
}
