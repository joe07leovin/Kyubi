//! Shared installed-package plumbing for profile-driven transports.
use crate::{
    auth::{Auth, Mtls},
    client::{Client, ClientConfig, Trust},
    retry::MonotonicClock,
    secret::Secrets,
    settings::HttpSettings,
};
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_source::{SourceFailure, WireChannel, WireEvent},
    adapter_versions::PeerVersion,
    connection_setup::SetupDraft,
};
use kyubi_clr::profile::{Language, Profile, Wire};
use kyubi_credentials::{CredentialError, CredentialProvider, CredentialValues, SecretValue};
use kyubi_plant_source::{Documents, config};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::Arc,
};

/// A reviewed profile document with one protocol-specific configuration and a shared mapping.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site<T> {
    /// Settings for the protocol transport.
    pub transport: T,
    /// Reference-only authentication.
    #[serde(default)]
    pub auth: Auth,
    /// Optional client certificate references.
    pub mtls: Option<Mtls>,
    /// Site CA bundle in PEM form. Absence selects platform roots.
    pub ca_pem: Option<String>,
    /// Consent for unencrypted loopback simulation.
    #[serde(default)]
    pub allow_loopback_http: bool,
    /// Path supplied to the shared translation profile.
    pub route: String,
    /// Validated mapping document.
    pub mapping: kyubi_clr::profile::Document,
}

struct Captured(CredentialValues);
impl CredentialProvider for Captured {
    fn validate(&self, r: &str) -> Result<(), CredentialError> {
        if self.0.contains_key(r) {
            Ok(())
        } else {
            Err(CredentialError::Unavailable)
        }
    }
    fn resolve(&self, r: &str, limit: NonZeroUsize) -> Result<SecretValue, CredentialError> {
        let value = self.0.get(r).ok_or(CredentialError::Unavailable)?;
        SecretValue::new(value.expose().to_owned(), limit)
    }
}

/// Validated connection data shared by the installed source and approved write entry points.
pub struct Open<T> {
    /// The protocol's data profile.
    pub site: Site<T>,
    /// Directory containing the profile and its relative schemas.
    pub root: PathBuf,
    /// Digest of the exact reviewed profile.
    pub digest: String,
    /// HTTP limits from package data.
    pub settings: HttpSettings,
    /// Connection endpoint, authentication, trust and consent.
    pub config: ClientConfig,
    /// Only credentials supplied on the host pipe.
    pub secrets: Secrets,
}
impl<T: DeserializeOwned> Open<T> {
    /// Load a bounded profile from the path selected in Setup.
    pub fn load(
        profile: &Path,
        limit: NonZeroUsize,
        endpoint: String,
        settings: HttpSettings,
        values: CredentialValues,
    ) -> Result<Self, String> {
        let bytes = kyubi_fs::read_bounded(profile, limit)
            .map_err(|_| "cannot read the selected profile")?;
        let site: Site<T> =
            serde_json::from_slice(&bytes).map_err(|_| "invalid transport profile")?;
        let config = ClientConfig {
            base_url: endpoint,
            allow_loopback_http: site.allow_loopback_http,
            auth: site.auth.clone(),
            mtls: site.mtls.clone(),
            trust: site
                .ca_pem
                .as_ref()
                .map_or(Trust::System, |pem| Trust::Pem(pem.as_bytes().to_vec())),
            headers: Vec::new(),
        };
        let secrets = Secrets::new(Arc::new(Captured(values)), settings.limits.secret_bytes);
        let root = profile
            .canonicalize()
            .map_err(|_| "cannot resolve the selected profile")?
            .parent()
            .ok_or("missing profile directory")?
            .to_owned();
        Ok(Self {
            site,
            digest: kyubi_clr::digest(&bytes).to_string(),
            root,
            settings,
            config,
            secrets,
        })
    }
    /// Open the HTTP policy engine with the same profile and reference resolver.
    pub fn client(&self) -> Result<Client, crate::Error> {
        Client::new(
            self.config.clone(),
            self.settings.clone(),
            &self.secrets,
            Arc::new(MonotonicClock::default()),
        )
    }
}

/// Only wire-specific logic belongs to a package implementation.
#[async_trait]
pub trait Source: Send + Sized + 'static {
    /// Protocol profile type.
    type Settings: DeserializeOwned + Send;
    /// Shipped setup, bounds, version and rating.
    fn documents() -> &'static Documents;
    /// Shipped HTTP policy.
    fn http_settings() -> &'static str;
    /// Establish a read-only connection.
    async fn open(open: Open<Self::Settings>) -> Result<Self, SourceFailure>;
    /// A single frame or page, or no data on a heartbeat.
    async fn next(&mut self) -> Result<Option<Vec<u8>>, SourceFailure>;
    /// Whether accepted values unchanged since the preceding sample are suppressed.
    const CHANGES_ONLY: bool;
}

/// Installed source on the standard package pipe.
pub struct Driver<S> {
    source: S,
    language: Profile,
    route: String,
    previous: crate::poll::Changes,
}

#[async_trait]
impl<S: Source> kyubi_plant_source::Driver for Driver<S> {
    fn documents() -> &'static Documents {
        S::documents()
    }
    fn channels(settings: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        let docs = S::documents();
        docs.points(settings)?
            .iter()
            .map(|p| docs.channel(p, "json"))
            .collect()
    }
    async fn open(
        draft: &SetupDraft,
        values: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        let p = S::documents().policy().map_err(config)?;
        let captured = values
            .iter()
            .map(|(field, value)| {
                Ok((
                    draft
                        .values
                        .get(field)
                        .ok_or(SourceFailure::Configuration)?
                        .clone(),
                    value.clone(),
                ))
            })
            .collect::<Result<_, SourceFailure>>()?;
        let settings =
            kyubi_plant_source::document("http.toml", S::http_settings()).map_err(config)?;
        let open = Open::load(
            Path::new(
                draft
                    .values
                    .get("profile")
                    .ok_or(SourceFailure::Configuration)?,
            ),
            p.frame_bytes,
            draft
                .values
                .get("endpoint")
                .ok_or(SourceFailure::Configuration)?
                .clone(),
            settings,
            captured,
        )
        .map_err(config)?;
        let mapping = serde_json::to_vec(&open.site.mapping).map_err(config)?;
        let limits =
            serde_json::from_slice(include_bytes!("../../../config/translation/limits.json"))
                .map_err(config)?;
        let language = Profile::load(&mapping, limits).map_err(config)?;
        let route = open.site.route.clone();
        let source = S::open(open).await?;
        Ok((
            Self {
                source,
                language,
                route,
                previous: crate::poll::Changes::new(p.channels),
            },
            Vec::new(),
        ))
    }
    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure> {
        let Some(bytes) = self.source.next().await? else {
            return Ok(Vec::new());
        };
        let models = self
            .language
            .decode_all(&Wire {
                path: self.route.clone(),
                bytes,
            })
            .map_err(|_| SourceFailure::Disconnected)?;
        let mut events = Vec::new();
        for model in models {
            let Some(channel) = selected.iter().find(|ch| ch.address == model.key) else {
                continue;
            };
            if S::CHANGES_ONLY {
                let state = (model.value.get(), model.quality, model.status, model.unit);
                let bytes = serde_json::to_vec(&state).map_err(config)?;
                if !self.previous.update(&model.key, &bytes).map_err(config)? {
                    continue;
                }
            }
            events.push(kyubi_plant_source::reading(
                channel.clone(),
                model.value.get().as_bytes().to_vec(),
                model.time_ms,
                model.quality,
                model.status,
            ));
        }
        Ok(events)
    }
}

/// Serve or describe a profile-driven source through the installed source contract.
pub fn source_main<S: Source>() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: |path, hash, bytes| S::documents().manifest(path, hash, bytes),
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(S::documents().policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Withheld("Source stopped"),
        serve: |args: Vec<String>| async move { kyubi_plant_source::serve::<Driver<S>>(&args).await },
    })
}

/// The profile and one attempt on the write pipe.
#[async_trait]
pub trait Writer: kyubi_write_process::parameters::ParameterWriter + Sized + Send {
    /// Read package sharing this connection.
    type Reader: Source;
    /// Write setup description, with an independent package identity.
    fn setup() -> &'static str;
    /// Open only the named address. Return the digest of any extra reviewed schema.
    async fn open(
        open: Open<<Self::Reader as Source>::Settings>,
        address: &str,
    ) -> Result<(Self, String), String>;
}

fn write_manifest<W: Writer>(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    use kyubi_adapter_contract::{
        adapter::{AdapterManifest, PackageFile, ResourceKind},
        adapter_write::{Declaration, WRITE_CONTRACT},
    };
    let docs = W::Reader::documents();
    let p = docs.policy()?;
    let setup = toml::from_str(W::setup()).map_err(|_| "invalid write setup")?;
    let mut manifest = AdapterManifest::native(
        setup,
        PackageFile {
            path,
            sha256: hash,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        WRITE_CONTRACT,
        ResourceKind::Write,
    )
    .map_err(|e| e.to_string())?;
    manifest.protocols = vec![p.namespace.clone()];
    manifest.command = Some(Declaration {
        adapter: Some(p.namespace),
        frame_bytes: p.frame_bytes,
        open_ms: p.timeout_ms,
        fencing: true,
    });
    Ok(manifest)
}

/// Serve or describe the separately installed write executable for a transport.
pub fn write_main<W: Writer + 'static>() -> std::process::ExitCode {
    kyubi_package::main(kyubi_package::Package {
        manifest: write_manifest::<W>,
        runtime: kyubi_package::Runtime::Threads(|| {
            Ok(W::Reader::documents().policy()?.runtime_threads.get())
        }),
        stop: kyubi_package::Stop::Withheld("Write adapter stopped"),
        serve: |_| async move {
            let p = W::Reader::documents().policy()?;
            kyubi_write_process::package::serve_driver(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &p.namespace,
                p.frame_bytes,
                |target, frame| async move {
                    if target.encoding != kyubi_core::PayloadEncoding::Json {
                        return Err("write requires a JSON point".into());
                    }
                    let path = match frame.saved.as_ref().and_then(|d| d.values.get("profile")) {
                        Some(path) => path.clone(),
                        None => {
                            let table: toml::Table =
                                toml::from_str(frame.document.as_deref().unwrap_or_default())
                                    .map_err(|_| "invalid write settings")?;
                            table
                                .get("profile")
                                .and_then(toml::Value::as_str)
                                .ok_or("missing write profile")?
                                .to_owned()
                        }
                    };
                    let settings: HttpSettings =
                        kyubi_plant_source::document("http.toml", W::Reader::http_settings())?;
                    let mut values = CredentialValues::new();
                    for (reference, value) in frame.secrets.0 {
                        let secret = SecretValue::new(value, settings.limits.secret_bytes)
                            .map_err(|e| e.to_string())?;
                        values.insert(reference, secret);
                    }
                    let mut open = Open::load(
                        Path::new(&path),
                        p.frame_bytes,
                        frame.endpoint.clone(),
                        settings,
                        values,
                    )?;
                    open.config.allow_loopback_http &= frame.acknowledge_insecure;
                    let digest = open.digest.clone();
                    let (writer, extra) = W::open(open, target.address.as_str()).await?;
                    let canonical = serde_json::json!({
                        "profile_digest":digest, "schema_digest":extra,
                        "endpoint":frame.endpoint, "address":target.address.as_str()
                    })
                    .to_string();
                    Ok((
                        kyubi_write_process::parameters::Bound::new(target, writer),
                        canonical,
                    ))
                },
            )
            .await
            .map_err(|e| e.to_string())
        },
    })
}
