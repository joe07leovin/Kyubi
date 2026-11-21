//! Installed native package entry point. All protocol interpretation stays here;
//! the package receives no WAL, command gateway or collector-control capability.
use super::{OpcUaCertificateProfile, PackageBrowse, PackageHistory, SessionError};
use super::{
    owned_session::OwnedSession,
    package_live::Live,
    package_settings::{self, Settings},
};
use crate::Clock as _;
use async_trait::async_trait;
use kyubi_adapter_contract::adapter::{
    AdapterManifest, CREDENTIAL_PACKAGE_VERSION, EntryPoint, MANIFEST_FILE, PackageFile,
    ReadCapability, ResourceKind, package_path,
};
use kyubi_adapter_contract::adapter_capabilities::{Browse as _, History as _, SetupContext};
use kyubi_adapter_contract::adapter_source::*;
use kyubi_adapter_contract::connection_setup::{SetupDraft, SetupReport};
use kyubi_adapter_contract::operations::LinkState;
use kyubi_core::{DeviceId, EdgeId, Hash32, SourceError};
use kyubi_security::{Action, ObservedMaterial, Preparation};
use kyubi_source_process::server::{Backend, Limits, RequestContext};
use std::{collections::BTreeMap, io::Read, num::NonZeroUsize, path::PathBuf};

/// Default implementation identity belongs to this package, never to the engine.
/// Package-owned far-side version declarations.
pub fn compatibility() -> Result<kyubi_adapter_contract::adapter_versions::Compatibility, String> {
    kyubi_source_process::data::json(
        "versions.json",
        include_str!("../../../../connectors/native-opcua/versions.json"),
    )
    .map_err(|_| "Invalid package version declarations".into())
}
/// Stable identity owned by this installed implementation.
pub const ID: &str = "kyubi-opcua-native";

fn capabilities() -> Vec<ReadCapability> {
    vec![
        ReadCapability::Read,
        ReadCapability::Browse,
        ReadCapability::Subscribe,
        ReadCapability::History,
        ReadCapability::Setup,
    ]
}

/// Produce exact installation metadata after the release tool fingerprints the
/// artifact. This function neither installs code nor creates an identity.
pub fn manifest(artifact: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    if !package_path(&artifact)
        || artifact.contains('/')
        || sha256.parse::<Hash32>().is_err()
        || sha256 != sha256.to_ascii_lowercase()
        || bytes == 0
    {
        return Err("Invalid package inventory".into());
    }
    Ok(AdapterManifest {
        position_bytes: None,
        sections: Default::default(),
        data: Default::default(),
        implementation_version: None,
        compatibility: compatibility()?,
        outage_heartbeat_ms: None,
        format_version: CREDENTIAL_PACKAGE_VERSION,
        id: ID.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        publisher: "Kyubi local build; publisher claim requires independent verification".into(),
        contract: "source-v4".into(),
        protocols: vec!["opcua".into()],
        platforms: vec![format!(
            "{}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )],
        resources: ResourceKind::Signals,
        sink: None,
        command: None,
        capabilities: capabilities(),
        performance: Some(
            kyubi_source_process::data::toml(
                "rating.toml",
                include_str!("../../../../connectors/native-opcua/rating.toml"),
            )
            .map_err(|_| "Invalid bundled reference rating")?,
        ),
        setup: package_settings::declaration(ID)?,
        channel_setup: Some(package_settings::channel_declaration(ID)?),
        credentials: package_settings::credential_declarations(ID)?,
        entry: EntryPoint::Native {
            artifact: artifact.clone(),
            arguments: vec![
                "--request-bytes".into(),
                "{request_bytes}".into(),
                "--reply-bytes".into(),
                "{response_bytes}".into(),
                "--json-depth".into(),
                "{json_depth}".into(),
            ],
        },
        files: vec![PackageFile {
            path: artifact,
            sha256,
            bytes,
        }],
    })
}

enum Active {
    Live(Box<Live>),
    Browse {
        device: Box<super::OpcUaDevice>,
        session: Option<Box<PackageBrowse>>,
        limit: Option<NonZeroUsize>,
    },
    History {
        device: Box<super::OpcUaDevice>,
        selected: Vec<WireChannel>,
        session: Option<Box<PackageHistory>>,
        limit: Option<NonZeroUsize>,
    },
}
struct Native {
    manifest: AdapterManifest,
    settings: Settings,
    response_bytes: NonZeroUsize,
    active: Option<Active>,
    credentials: std::sync::Arc<kyubi_credentials::CredentialValues>,
}
impl Native {
    fn load(response_bytes: NonZeroUsize) -> Result<Self, String> {
        let value = |key| {
            std::env::var(key).map_err(|_| "Missing trusted package invocation scope".to_owned())
        };
        let source = DeviceId::new(value(SOURCE_ID_ENV)?).map_err(|_| "Invalid source identity")?;
        let edge =
            EdgeId::new(value(COLLECTOR_ID_ENV)?).map_err(|_| "Invalid collector identity")?;
        let directory = PathBuf::from(value(DATA_DIRECTORY_ENV)?);
        if !directory.is_absolute() {
            return Err("Package state path must be absolute".into());
        }
        let security = serde_json::from_str(&value(SECURITY_POLICY_ENV)?)
            .map_err(|_| "Invalid security policy")?;
        let limit: NonZeroUsize = value(MANIFEST_BYTES_ENV)?
            .parse()
            .map_err(|_| "Invalid manifest admission budget")?;
        let path = std::env::current_exe()
            .map_err(|_| "Cannot locate package artifact")?
            .parent()
            .ok_or("Cannot locate package directory")?
            .join(MANIFEST_FILE);
        let metadata = std::fs::symlink_metadata(&path).map_err(|_| "Missing package manifest")?;
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || metadata.len() > limit.get() as u64
        {
            return Err("Package manifest is not a bounded regular file".into());
        }
        let mut text = String::new();
        std::fs::File::open(path)
            .map_err(|_| "Cannot read package manifest")?
            .take((limit.get() as u64).saturating_add(1))
            .read_to_string(&mut text)
            .map_err(|_| "Cannot decode package manifest")?;
        if text.len() > limit.get() {
            return Err("Package manifest exceeded its admission budget".into());
        }
        let manifest: AdapterManifest =
            toml::from_str(&text).map_err(|_| "Invalid package manifest")?;
        if manifest.contract != "source-v4"
            || manifest.resources != ResourceKind::Signals
            || manifest.version != env!("CARGO_PKG_VERSION")
            || manifest.capabilities != capabilities()
            || manifest.protocols != ["opcua"]
            || manifest.credentials != package_settings::credential_declarations(&manifest.id)?
            || serde_json::to_value(&manifest.setup).ok()
                != serde_json::to_value(package_settings::declaration(&manifest.id)?).ok()
            || serde_json::to_value(&manifest.channel_setup).ok()
                != serde_json::to_value(Some(package_settings::channel_declaration(&manifest.id)?))
                    .ok()
        {
            return Err("Running native capabilities do not match the reviewed manifest".into());
        }
        Ok(Self {
            settings: Settings {
                adapter: manifest.id.clone(),
                source,
                edge,
                directory,
                security,
            },
            manifest,
            response_bytes,
            active: None,
            credentials: Default::default(),
        })
    }

    fn preparation(
        &self,
        draft: &SetupDraft,
        context: &SetupContext,
    ) -> Result<(Preparation, OpcUaCertificateProfile), SourceFailure> {
        if context.connection != self.settings.source.as_str()
            || context.configuration.parse::<Hash32>().is_err()
            || kyubi_core::ActorId::new(&context.actor).is_err()
        {
            return Err(SourceFailure::Configuration);
        }
        let device = self
            .settings
            .device(draft, &[])
            .map_err(|_| SourceFailure::Configuration)?;
        let endpoint = device.endpoint.as_str().to_owned();
        let profile = OpcUaCertificateProfile::new(device, self.settings.edge.clone())
            .map_err(security_failure)?;
        // Bind the full exact settings as well as the host revision. Local expiry
        // checks use the current local clock, not the review's old request time.
        let binding = serde_json::to_vec(&(&context.configuration, draft))
            .map_err(|_| SourceFailure::Configuration)?;
        Ok((
            Preparation {
                context: kyubi_security::Context {
                    adapter: self.settings.adapter.clone(),
                    connection: context.connection.clone(),
                    endpoint,
                    config_digest: kyubi_security::fingerprint(&binding),
                    actor: context.actor.clone(),
                    now_ms: crate::SystemClock::new().wall().get(),
                },
                limits: kyubi_security::Limits {
                    certificate_bytes: self.settings.security.certificate_bytes,
                    validity_days: self.settings.security.validity_days,
                },
                receipts: self.settings.directory().join("preparation-receipts"),
            },
            profile,
        ))
    }

    async fn observed(
        &mut self,
        draft: &SetupDraft,
        profile: &OpcUaCertificateProfile,
    ) -> Result<ObservedMaterial, SourceFailure> {
        let device = self
            .settings
            .device(draft, &[])
            .map_err(|_| SourceFailure::Configuration)?;
        match OwnedSession::connect(&device, &self.settings.edge).await {
            Ok(session) => {
                session
                    .close()
                    .await
                    .map_err(|_| SourceFailure::Disconnected)?;
                Err(SourceFailure::Configuration)
            }
            Err(error) => {
                if let super::owned_session::Error::Session(
                    SessionError::ServerCertificateUntrusted { file, .. },
                ) = &error
                {
                    ObservedMaterial::capture(
                        profile,
                        file,
                        self.settings.security.certificate_bytes,
                    )
                    .map_err(security_failure)
                } else {
                    Err(SourceFailure::Unreachable)
                }
            }
        }
    }

    async fn operation(
        &mut self,
        operation: SourceOperation,
        context: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        match operation {
            SourceOperation::PeerVersions {} => Ok(SourceResult::PeerVersions {
                versions: self.manifest.compatibility.unannounced(),
            }),
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: self.manifest.id.clone(),
                version: self.manifest.version.clone(),
                capabilities: capabilities(),
                protocols: vec![WireProtocol {
                    namespace: "opcua".into(),
                }],
                credentials: self.manifest.credentials.clone(),
            }),
            SourceOperation::Open {
                resume: _,
                connection,
                purpose,
                settings,
                channels,
            } => {
                if self.active.is_some() || connection != self.settings.source.as_str() {
                    return Err(SourceFailure::Configuration);
                }
                for channel in &channels {
                    self.manifest
                        .validate_channel_settings(channel)
                        .map_err(|_| SourceFailure::Configuration)?;
                }
                let mut device = self
                    .settings
                    .device(&settings, &channels)
                    .map_err(|_| SourceFailure::Configuration)?;
                let required = if matches!(device.identity, super::Identity::UserName { .. }) {
                    self.manifest.credentials.as_slice()
                } else {
                    &[]
                };
                if self.credentials.len() != required.len()
                    || required.iter().any(|field| {
                        self.credentials
                            .get(&field.field)
                            .is_none_or(|value| value.expose().len() > field.value_max_bytes.get())
                    })
                {
                    return Err(SourceFailure::Configuration);
                }
                device.credentials = self.credentials.clone();
                let link;
                self.active = Some(match purpose {
                    SourcePurpose::Collect => {
                        let live = Live::open(device, self.settings.edge.clone(), channels).await?;
                        link = live.link();
                        Active::Live(Box::new(live))
                    }
                    SourcePurpose::Browse => {
                        if !channels.is_empty() {
                            return Err(SourceFailure::Configuration);
                        }
                        link = LinkState::Connecting;
                        Active::Browse {
                            device: Box::new(device),
                            session: None,
                            limit: None,
                        }
                    }
                    SourcePurpose::History => {
                        link = LinkState::Connecting;
                        Active::History {
                            device: Box::new(device),
                            selected: channels,
                            session: None,
                            limit: None,
                        }
                    }
                });
                Ok(SourceResult::Opened { link })
            }
            SourceOperation::Read { limit } => match self.active.as_mut() {
                Some(Active::Live(live)) => live.read(limit, context).await,
                _ => Err(SourceFailure::Configuration),
            },
            SourceOperation::StopIntake {} => match self.active.as_mut() {
                Some(Active::Live(live)) => {
                    live.stop_intake();
                    Ok(SourceResult::IntakeStopped {})
                }
                _ => Err(SourceFailure::Configuration),
            },
            SourceOperation::Browse {
                cursor,
                limit: requested,
            } => {
                let Some(Active::Browse {
                    device,
                    session,
                    limit,
                }) = self.active.as_mut()
                else {
                    return Err(SourceFailure::Configuration);
                };
                let requested = NonZeroUsize::new(requested).ok_or(SourceFailure::Configuration)?;
                if limit.is_some_and(|limit| limit != requested) {
                    return Err(SourceFailure::Configuration);
                }
                if session.is_none() {
                    *session = Some(Box::new(
                        PackageBrowse::connect(
                            device.as_ref().clone(),
                            &self.settings.edge,
                            requested,
                            self.response_bytes,
                        )
                        .await
                        .map_err(source_failure)?,
                    ));
                    *limit = Some(requested);
                }
                let page = session
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .page(cursor)
                    .await
                    .map_err(source_failure)?;
                let (channels, names) = page
                    .channels
                    .into_iter()
                    .map(|(_, named)| (named.channel.clone(), named))
                    .unzip();
                Ok(SourceResult::Browsed {
                    channels,
                    names,
                    issues: page.issues,
                    next: page.next,
                    complete: page.complete,
                })
            }
            SourceOperation::History {
                query,
                limit: requested,
            } => {
                let Some(Active::History {
                    device,
                    selected,
                    session,
                    limit,
                }) = self.active.as_mut()
                else {
                    return Err(SourceFailure::Configuration);
                };
                let requested = NonZeroUsize::new(requested).ok_or(SourceFailure::Configuration)?;
                if limit.is_some_and(|limit| limit != requested) {
                    return Err(SourceFailure::Configuration);
                }
                if session.is_none() {
                    *session = Some(Box::new(
                        PackageHistory::connect(
                            device.as_ref().clone(),
                            &self.settings.edge,
                            selected.clone(),
                            requested,
                            self.response_bytes,
                        )
                        .await
                        .map_err(source_failure)?,
                    ));
                    *limit = Some(requested);
                }
                Ok(SourceResult::History {
                    page: session
                        .as_mut()
                        .ok_or(SourceFailure::Configuration)?
                        .read(query)
                        .await
                        .map_err(source_failure)?,
                })
            }
            SourceOperation::Validate { settings } => {
                if self.active.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                if self
                    .manifest
                    .channel_setup
                    .as_ref()
                    .is_some_and(|schema| schema.id == settings.adapter)
                {
                    super::SourceReadSettings::from_settings(&settings.values)
                        .map_err(|_| SourceFailure::Configuration)?;
                    return Ok(SourceResult::Validated {
                        report: SetupReport {
                            summary: "Read options validated; no device connection was tested"
                                .into(),
                            details: Vec::new(),
                        },
                    });
                }
                let device = self
                    .settings
                    .device(&settings, &[])
                    .map_err(|_| SourceFailure::Configuration)?;
                let session = OwnedSession::connect(&device, &self.settings.edge)
                    .await
                    .map_err(|error| {
                        if matches!(
                            error,
                            super::owned_session::Error::Session(
                                SessionError::ServerCertificateUntrusted { .. }
                            )
                        ) {
                            SourceFailure::TrustRequired
                        } else {
                            SourceFailure::Unreachable
                        }
                    })?;
                session
                    .close()
                    .await
                    .map_err(|_| SourceFailure::Disconnected)?;
                Ok(SourceResult::Validated { report: SetupReport {
                    summary: "Read-only connection tested; collection and publication are not activated".into(),
                    details: vec![("Endpoint".into(), device.endpoint.as_str().into()), ("Package identity directory".into(), self.settings.directory().join("pki").display().to_string())],
                } })
            }
            SourceOperation::ReviewSetup {
                settings,
                action,
                context,
            } => {
                if self.active.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                let action = Action::try_from(action.as_str()).map_err(security_failure)?;
                let (mut preparation, profile) = self.preparation(&settings, &context)?;
                let observed = if matches!(action, Action::TrustServer) {
                    Some(self.observed(&settings, &profile).await?)
                } else {
                    None
                };
                preparation.context.now_ms = crate::SystemClock::new().wall().get();
                Ok(SourceResult::SetupReviewed {
                    review: preparation
                        .review(&profile, action, observed.as_ref())
                        .map_err(security_failure)?,
                })
            }
            SourceOperation::ConfirmSetup {
                settings,
                action,
                context,
                digest,
            } => {
                if self.active.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                let action = Action::try_from(action.as_str()).map_err(security_failure)?;
                let (mut preparation, profile) = self.preparation(&settings, &context)?;
                let observed = if matches!(action, Action::TrustServer) {
                    Some(self.observed(&settings, &profile).await?)
                } else {
                    None
                };
                preparation.context.now_ms = crate::SystemClock::new().wall().get();
                Ok(SourceResult::SetupConfirmed {
                    report: preparation
                        .execute(&profile, action, &digest, observed.as_ref())
                        .map_err(security_failure)?,
                })
            }
            SourceOperation::SealedThrough { .. } => Err(SourceFailure::Unsupported),
            SourceOperation::Close {} => {
                if matches!(self.active.as_ref(), Some(Active::Live(live)) if !live.drained()) {
                    return Err(SourceFailure::Configuration);
                }
                Ok(SourceResult::Closed {})
            }
            // Its fields declare no live apply, so the host never sends one.
            SourceOperation::Settings { .. } => Err(SourceFailure::Unsupported),
        }
    }
}

fn source_failure(error: SourceError) -> SourceFailure {
    if error.is_terminal() {
        SourceFailure::Configuration
    } else if matches!(error, SourceError::ClientCertificateExpired(_)) {
        SourceFailure::IdentityExpired
    } else {
        SourceFailure::Unreachable
    }
}
fn security_failure(error: kyubi_security::Error) -> SourceFailure {
    if matches!(error, kyubi_security::Error::Uncertain) {
        SourceFailure::Uncertain
    } else {
        SourceFailure::Configuration
    }
}
#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        compatibility().map(|v| v.unannounced()).unwrap_or_default()
    }
    fn wire_version(&self) -> u32 {
        CREDENTIAL_SOURCE_VERSION
    }
    fn open_credentials(
        &mut self,
        values: kyubi_credentials::CredentialValues,
    ) -> Result<(), SourceFailure> {
        if self.active.is_some() {
            return Err(SourceFailure::Configuration);
        }
        self.credentials = std::sync::Arc::new(values);
        Ok(())
    }

    async fn handle(
        &mut self,
        operation: SourceOperation,
        context: RequestContext,
    ) -> SourceResult {
        self.operation(operation, context)
            .await
            .unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        match self.active.take() {
            Some(Active::Live(mut live)) => {
                live.shutdown().await;
                Ok(())
            }
            Some(Active::Browse {
                session: Some(mut session),
                ..
            }) => session.close().await.map_err(source_failure),
            Some(Active::History {
                session: Some(mut session),
                ..
            }) => session.close().await.map_err(source_failure),
            _ => Ok(()),
        }
    }
}

/// Serve only the reviewed bounded stdio protocol. Missing invocation scope is
/// an error; there are no hidden frame, security or directory defaults.
pub async fn serve(limits: Limits) -> Result<(), String> {
    let mut native = Native::load(limits.reply_bytes)?;
    kyubi_source_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut native,
        limits,
    )
    .await
    .map_err(|_| {
        "Native source package stopped; inspect its fixed outcome and local preparation evidence"
            .into()
    })
}

/// Parse the fixed package invocation without a shell or ambient program lookup.
pub fn arguments(arguments: &[String]) -> Result<Limits, String> {
    let mut values = BTreeMap::new();
    let (pairs, remainder) = arguments.as_chunks::<2>(); // Immutable flag/value CLI grammar.
    for pair in pairs {
        let value: NonZeroUsize = pair[1]
            .parse()
            .map_err(|_| "Invalid package invocation budget")?;
        if values.insert(pair[0].as_str(), value).is_some() {
            return Err("Duplicate package invocation flag".into());
        }
    }
    if !remainder.is_empty()
        || values.keys().copied().collect::<Vec<_>>()
            != ["--json-depth", "--reply-bytes", "--request-bytes"]
    {
        return Err(
            "Package invocation requires explicit request, reply and JSON depth budgets".into(),
        );
    }
    Ok(Limits {
        request_bytes: values["--request-bytes"],
        reply_bytes: values["--reply-bytes"],
        json_depth: values["--json-depth"],
    })
}
