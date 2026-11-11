//! Native installed-package declaration and source-v3 dispatch.
use crate::{
    codec::{self, Asdu},
    link::{Link, Packet},
    settings::{self, Settings},
    tls::{self, Profile},
};
use async_trait::async_trait;
use kyubi_core::{
    GapCause, Hash32,
    adapter::{
        AdapterManifest, EntryPoint, MANIFEST_FILE, PACKAGE_VERSION, PackageFile, ReadCapability,
        ResourceKind, package_path,
    },
    adapter_capabilities::{DiscoveredChannel, SetupContext},
    adapter_source::*,
    configuration::SecurityPolicy,
    connection_setup::{SetupDraft, SetupReport},
    operations::LinkState,
};
use kyubi_security::{Action, ObservedMaterial, Preparation};
use kyubi_source_process::server::{Backend, EventsBudget, Limits, ReplyBudget, RequestContext};
use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroUsize,
    path::PathBuf,
};
use tokio::time::Instant;

/// Installed implementation identity, independent of the source namespace.
pub const ID: &str = "kyubi-iec104-native";
fn capabilities() -> Vec<ReadCapability> {
    vec![
        ReadCapability::Read,
        ReadCapability::Subscribe,
        ReadCapability::Browse,
        ReadCapability::Setup,
    ]
}
/// Emit reviewed installation metadata for the exact built artifact, without I/O.
pub fn manifest(artifact: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    if !package_path(&artifact)
        || artifact.contains('/')
        || sha256.parse::<Hash32>().is_err()
        || sha256 != sha256.to_ascii_lowercase()
        || bytes == 0
    {
        return Err("Invalid artifact inventory".into());
    }
    Ok(AdapterManifest {
        format_version: PACKAGE_VERSION,
        id: ID.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        publisher: "Kyubi local build; publisher claim requires independent verification".into(),
        contract: "source-v3".into(),
        protocols: vec!["iec104".into()],
        platforms: vec![format!(
            "{}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )],
        resources: ResourceKind::Signals,
        sink: None,
        capabilities: capabilities(),
        performance: Some(
            toml::from_str(include_str!(
                "../../../connectors/native-iec104/rating.toml"
            ))
            .map_err(|_| "Invalid reference rating")?,
        ),
        setup: settings::declaration(ID)?,
        channel_setup: Some(settings::channel_declaration(ID)?),
        credentials: vec![],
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
/// Admit only explicit host-supplied frame budgets; there are no guessed limits.
pub fn arguments(args: &[String]) -> Result<Limits, String> {
    if args.len() != 6 {
        return Err("Expected three frame budgets".into());
    }
    let mut values = BTreeMap::new();
    for pair in args.as_chunks::<2>().0 {
        if values
            .insert(
                pair[0].as_str(),
                pair[1]
                    .parse::<NonZeroUsize>()
                    .map_err(|_| "Invalid frame budget")?,
            )
            .is_some()
        {
            return Err("Duplicate frame budget".into());
        }
    }
    if values.len() != 3 {
        return Err("Invalid frame budgets".into());
    }
    Ok(Limits {
        request_bytes: *values
            .get("--request-bytes")
            .ok_or("Missing request budget")?,
        reply_bytes: *values.get("--reply-bytes").ok_or("Missing reply budget")?,
        json_depth: *values.get("--json-depth").ok_or("Missing depth budget")?,
    })
}
/// Run one owned read-only source session on private standard pipes.
pub async fn serve(limits: Limits) -> Result<(), String> {
    let value = |key| std::env::var(key).map_err(|_| "Missing package invocation scope".to_owned());
    let directory = PathBuf::from(value(DATA_DIRECTORY_ENV)?);
    let source = value(SOURCE_ID_ENV)?;
    kyubi_core::DeviceId::new(&source).map_err(|_| "Invalid source identity")?;
    kyubi_core::EdgeId::new(value(COLLECTOR_ID_ENV)?).map_err(|_| "Invalid collector identity")?;
    if !directory.is_absolute() {
        return Err("Package data path must be absolute".into());
    }
    let security: SecurityPolicy = serde_json::from_str(&value(SECURITY_POLICY_ENV)?)
        .map_err(|_| "Invalid security policy")?;
    let budget: NonZeroUsize = value(MANIFEST_BYTES_ENV)?
        .parse()
        .map_err(|_| "Invalid manifest budget")?;
    let path = std::env::current_exe()
        .map_err(|_| "Cannot locate artifact")?
        .parent()
        .ok_or("Missing package directory")?
        .join(MANIFEST_FILE);
    let bytes =
        kyubi_fs::read_bounded(&path, budget).map_err(|_| "Missing bounded regular manifest")?;
    let pinned: AdapterManifest =
        toml::from_str(std::str::from_utf8(&bytes).map_err(|_| "Invalid manifest encoding")?)
            .map_err(|_| "Invalid manifest")?;
    let inventory = pinned.files.first().ok_or("Missing artifact")?;
    let expected = manifest(
        inventory.path.clone(),
        inventory.sha256.clone(),
        inventory.bytes,
    )?;
    if serde_json::to_value(&pinned).ok() != serde_json::to_value(expected).ok() {
        return Err("Running package does not match reviewed declarations".into());
    }
    let mut native = Native::new(directory, source, security);
    kyubi_source_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut native,
        limits,
    )
    .await
    .map_err(|_| "Package session closed".into())
}
pub(crate) struct Native {
    pub directory: PathBuf,
    pub source: String,
    pub security: SecurityPolicy,
    active: Option<Active>,
}
struct Active {
    settings: Settings,
    channels: Vec<WireChannel>,
    point_index: BTreeMap<String, usize>,
    purpose: SourcePurpose,
    link: Option<Link>,
    endpoint: usize,
    retry: Instant,
    pending: VecDeque<WireEvent>,
    last_seen: BTreeMap<String, i64>,
    opened: i64,
    stopping: bool,
    finished: bool,
    discovery: Option<Vec<DiscoveredChannel>>,
    cursor: usize,
}
impl Active {
    fn new(settings: Settings, channels: Vec<WireChannel>, purpose: SourcePurpose) -> Self {
        Self {
            point_index: channels
                .iter()
                .enumerate()
                .map(|(i, c)| (c.address.clone(), i))
                .collect(),
            settings,
            channels,
            purpose,
            link: None,
            endpoint: 0,
            retry: Instant::now(),
            pending: VecDeque::new(),
            last_seen: BTreeMap::new(),
            opened: tls::now(),
            stopping: false,
            finished: false,
            discovery: None,
            cursor: 0,
        }
    }
    fn notices(&mut self, notices: Vec<SourceNotice>) {
        self.pending.extend(
            notices
                .into_iter()
                .map(|notice| WireEvent::Notice { notice }),
        );
    }
    fn gaps(&mut self, cause: GapCause) {
        let detected = tls::now();
        self.pending.extend(self.channels.iter().map(|c| {
            WireEvent::Gap {
                channel: c.clone(),
                cause: cause.code(),
                last_seen_ms: self
                    .last_seen
                    .get(&c.address)
                    .copied()
                    .unwrap_or(self.opened),
                detected_at_ms: detected,
            }
        }));
    }
    fn lost(&mut self, cause: GapCause) {
        self.link = None;
        self.gaps(cause);
        self.endpoint = (self.endpoint + 1) % self.settings.endpoints.len();
        self.retry = crate::link::delay(self.settings.reconnect);
        if self.stopping {
            self.finished = true;
        }
    }
    fn accept(&mut self, asdu: Asdu) {
        match asdu {
            Asdu::Values {
                cot,
                casdu,
                objects,
            } if casdu == self.settings.casdu => {
                for object in objects {
                    if let Some(index) = self
                        .point_index
                        .get(&format!("{}/{}", object.casdu, object.ioa))
                    {
                        let channel = self.channels[*index].clone();
                        self.last_seen.insert(channel.address.clone(), tls::now());
                        self.pending.push_back(WireEvent::Reading {
                            selected: channel.clone(),
                            sample: WireSample {
                                channel,
                                payload: object.payload,
                                source_time_ms: object.time,
                                quality: Some(if cot & codec::COT_TEST_FLAG != 0 {
                                    kyubi_core::QualityClass::Uncertain.code()
                                } else {
                                    object.quality.code()
                                }),
                                status: Some(u32::from(object.status)),
                            },
                        });
                    }
                }
            }
            // Setup excludes unsupported types; they have no selected channel.
            // source-v3 has no nonfatal diagnostic: do not report a false failure.
            _ => {}
        }
    }
    async fn read(
        &mut self,
        limit: usize,
        ctx: RequestContext,
        directory: &std::path::Path,
        security: SecurityPolicy,
    ) -> Result<SourceResult, SourceFailure> {
        if limit == 0 || self.purpose != SourcePurpose::Collect {
            return Err(SourceFailure::Configuration);
        }
        if self.pending.is_empty() && !self.finished {
            if self.link.is_none() && !self.stopping {
                if Instant::now() < self.retry {
                    tokio::time::sleep_until(self.retry.min(Instant::now() + self.settings.pull))
                        .await;
                }
                if Instant::now() >= self.retry {
                    match Link::open(&self.settings, self.endpoint, directory, security).await {
                        Ok((link, notices)) => {
                            self.link = Some(link);
                            self.notices(notices);
                        }
                        Err(failure) => {
                            self.notices(failure.notices);
                            self.notices(vec![SourceNotice::ConnectionFailure {}]);
                            self.lost(failure.gap);
                        }
                    }
                }
            }
            // A skipped/control ASDU is not an idle source. Continue to queued
            // readings within one pull deadline, rather than triggering host backoff.
            let until = Instant::now() + self.settings.pull;
            while self.pending.is_empty() && !self.finished {
                let Some(link) = self.link.as_mut() else {
                    break;
                };
                match link.next(until).await {
                    Ok(Packet::Asdu(asdu)) => self.accept(asdu),
                    Ok(Packet::Stopped) => {
                        self.link = None;
                        self.finished = true;
                    }
                    Ok(Packet::Idle) => break,
                    Err(lost) => self.lost(lost.0),
                }
                if Instant::now() >= until {
                    break;
                }
            }
        }
        let mut budget = EventsBudget::new(ctx)?;
        let mut events = Vec::new();
        while events.len() < limit {
            let Some(event) = self.pending.front() else {
                break;
            };
            if !budget.admit(event) {
                if events.is_empty() {
                    return Err(SourceFailure::Budget);
                }
                break;
            }
            if let Some(event) = self.pending.pop_front() {
                events.push(event);
            }
        }
        Ok(SourceResult::Events {
            events,
            link: if self.link.is_some() {
                LinkState::Up
            } else {
                LinkState::Down
            },
            finished: self.finished && self.pending.is_empty(),
            issue: None,
        })
    }
    async fn browse(
        &mut self,
        cursor: Option<String>,
        limit: usize,
        ctx: RequestContext,
        directory: &std::path::Path,
        security: SecurityPolicy,
    ) -> Result<SourceResult, SourceFailure> {
        if self.purpose != SourcePurpose::Browse
            || limit == 0
            || cursor
                != if self.cursor == 0 {
                    None
                } else {
                    Some(self.cursor.to_string())
                }
        {
            return Err(SourceFailure::Configuration);
        }
        if self.discovery.is_none() {
            let (mut link, _) = Link::open(&self.settings, self.endpoint, directory, security)
                .await
                .map_err(|f| f.reason)?;
            let end = Instant::now() + self.settings.browse_timeout;
            let mut rows = BTreeMap::new();
            let mut confirmed = false;
            loop {
                match link
                    .next(end)
                    .await
                    .map_err(|_| SourceFailure::Disconnected)?
                {
                    Packet::Asdu(Asdu::Interrogation { casdu, cot })
                        if casdu == self.settings.casdu =>
                    {
                        match cot {
                            codec::ACTIVATION_CON => confirmed = true,
                            codec::ACTIVATION_END if confirmed => break,
                            _ => return Err(SourceFailure::Unsupported),
                        }
                    }
                    Packet::Asdu(Asdu::Values {
                        cot: codec::INTERROGATED,
                        casdu,
                        objects,
                    }) if casdu == self.settings.casdu => {
                        for object in objects {
                            let channel = settings::channel(&object);
                            if !rows.contains_key(&channel.address)
                                && rows.len() >= self.settings.browse_points
                            {
                                return Err(SourceFailure::Budget);
                            }
                            rows.insert(
                                channel.address.clone(),
                                DiscoveredChannel {
                                    channel,
                                    name: format!("IOA {}", object.ioa),
                                    display_name: format!(
                                        "CASDU {} / IOA {} / type {}",
                                        object.casdu, object.ioa, object.type_id
                                    ),
                                    path: vec![object.casdu.to_string()],
                                    properties: [("type_id".into(), object.type_id.to_string())]
                                        .into(),
                                    hints: Default::default(),
                                },
                            );
                        }
                    }
                    Packet::Asdu(Asdu::Unknown) => {}
                    Packet::Idle | Packet::Stopped => return Err(SourceFailure::Unreachable),
                    _ => {}
                }
                if Instant::now() >= end {
                    return Err(SourceFailure::Unreachable);
                }
            }
            link.stop().await.map_err(|_| SourceFailure::Disconnected)?;
            self.discovery = Some(rows.into_values().collect());
        }
        let rows = self
            .discovery
            .as_ref()
            .ok_or(SourceFailure::Configuration)?;
        let mut budget = ReplyBudget::new(
            ctx,
            SourceResult::Browsed {
                channels: vec![],
                names: vec![],
                issues: vec![],
                next: Some(usize::MAX.to_string()),
                complete: false,
            },
        )?;
        let mut channels = Vec::new();
        let mut names = Vec::new();
        for row in rows.iter().skip(self.cursor).take(limit) {
            if !budget.admit_pair(&row.channel, row) {
                if channels.is_empty() {
                    return Err(SourceFailure::Budget);
                }
                break;
            }
            channels.push(row.channel.clone());
            names.push(row.clone());
        }
        self.cursor += channels.len();
        let complete = self.cursor == rows.len();
        Ok(SourceResult::Browsed {
            channels,
            names,
            issues: vec![],
            next: if complete {
                None
            } else {
                Some(self.cursor.to_string())
            },
            complete,
        })
    }
}
impl Native {
    pub(crate) fn new(directory: PathBuf, source: String, security: SecurityPolicy) -> Self {
        Self {
            directory,
            source,
            security,
            active: None,
        }
    }
    fn preparation(
        &self,
        draft: &SetupDraft,
        context: &SetupContext,
    ) -> Result<(Preparation, Profile, Settings), SourceFailure> {
        let settings = Settings::parse(ID, draft).map_err(|_| SourceFailure::Configuration)?;
        if !settings.tls
            || context.connection != self.source
            || context.configuration.parse::<Hash32>().is_err()
            || kyubi_core::ActorId::new(&context.actor).is_err()
        {
            return Err(SourceFailure::Configuration);
        }
        let binding = kyubi_security::fingerprint(
            &serde_json::to_vec(&(draft, &context.configuration))
                .map_err(|_| SourceFailure::Configuration)?,
        );
        Ok((
            Preparation {
                context: kyubi_security::Context {
                    adapter: ID.into(),
                    connection: self.source.clone(),
                    endpoint: draft.values.get("endpoints").cloned().unwrap_or_default(),
                    config_digest: binding.clone(),
                    actor: context.actor.clone(),
                    now_ms: tls::now(),
                },
                limits: kyubi_security::Limits {
                    certificate_bytes: self.security.certificate_bytes,
                    validity_days: self.security.validity_days,
                },
                receipts: self.directory.join("preparation-receipts"),
            },
            Profile {
                directory: self.directory.join("pki"),
                binding,
            },
            settings,
        ))
    }
    async fn dispatch(
        &mut self,
        operation: SourceOperation,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        match operation {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: ID.into(),
                version: env!("CARGO_PKG_VERSION").into(),
                capabilities: capabilities(),
                protocols: vec![WireProtocol {
                    namespace: "iec104".into(),
                }],
                credentials: vec![],
            }),
            SourceOperation::Open {
                connection,
                purpose,
                settings,
                channels,
            } => {
                if self.active.is_some()
                    || connection != self.source
                    || purpose == SourcePurpose::History
                {
                    return Err(SourceFailure::Configuration);
                }
                let config =
                    Settings::parse(ID, &settings).map_err(|_| SourceFailure::Configuration)?;
                config
                    .channels(ID, &channels)
                    .map_err(|_| SourceFailure::Configuration)?;
                self.active = Some(Active::new(config, channels, purpose));
                Ok(SourceResult::Opened {
                    link: LinkState::Connecting,
                })
            }
            SourceOperation::Read { limit } => {
                self.active
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .read(limit, ctx, &self.directory, self.security)
                    .await
            }
            SourceOperation::Browse { cursor, limit } => {
                self.active
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .browse(cursor, limit, ctx, &self.directory, self.security)
                    .await
            }
            SourceOperation::StopIntake {} => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                active.stopping = true;
                if let Some(link) = active.link.as_mut() {
                    if let Err(lost) = link.request_stop().await {
                        active.lost(lost.0);
                    }
                } else {
                    active.finished = true;
                }
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Validate { settings } => {
                if self.active.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                if settings.adapter == format!("{ID}-channel") {
                    settings::channel_declaration(ID)
                        .map_err(|_| SourceFailure::Configuration)?
                        .validate_draft_details(&settings)
                        .map_err(|_| SourceFailure::Configuration)?;
                    let ioa = settings
                        .values
                        .get("ioa")
                        .ok_or(SourceFailure::Configuration)?;
                    let ca = settings
                        .values
                        .get("casdu")
                        .ok_or(SourceFailure::Configuration)?;
                    let c = WireChannel {
                        protocol: WireProtocol {
                            namespace: "iec104".into(),
                        },
                        address: format!("{ca}/{ioa}"),
                        encoding: "bytes".into(),
                        settings: settings.values,
                    };
                    settings::point(&c).map_err(|_| SourceFailure::Configuration)?;
                    return Ok(SourceResult::Validated {
                        report: SetupReport {
                            summary: "Point declaration validated; no device action".into(),
                            details: vec![],
                        },
                    });
                }
                let config =
                    Settings::parse(ID, &settings).map_err(|_| SourceFailure::Configuration)?;
                let (mut link, _) = Link::open(&config, 0, &self.directory, self.security)
                    .await
                    .map_err(|f| f.reason)?;
                link.stop().await.map_err(|_| SourceFailure::Disconnected)?;
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Read-only link tested; collection is not activated".into(),
                        details: vec![(
                            "Security".into(),
                            if config.tls {
                                "Mutual TLS 1.2+"
                            } else {
                                "Explicitly acknowledged unprotected TCP"
                            }
                            .into(),
                        )],
                    },
                })
            }
            SourceOperation::ReviewSetup {
                settings,
                action,
                context,
            }
            | SourceOperation::ConfirmSetup {
                settings,
                action,
                context,
                digest: _,
            } if self.active.is_some() => {
                let _ = (settings, action, context);
                Err(SourceFailure::Configuration)
            }
            SourceOperation::ReviewSetup {
                settings,
                action,
                context,
            } => {
                let action = Action::try_from(action.as_str()).map_err(security_failure)?;
                let (preparation, profile, config) = self.preparation(&settings, &context)?;
                let observed = observe(&profile, &config, action, self.security)?;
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
                let action = Action::try_from(action.as_str()).map_err(security_failure)?;
                let (preparation, profile, config) = self.preparation(&settings, &context)?;
                let observed = observe(&profile, &config, action, self.security)?;
                Ok(SourceResult::SetupConfirmed {
                    report: preparation
                        .execute(&profile, action, &digest, observed.as_ref())
                        .map_err(security_failure)?,
                })
            }
            SourceOperation::Close {} => {
                self.active = None;
                Ok(SourceResult::Closed {})
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}
fn observe(
    profile: &Profile,
    config: &Settings,
    action: Action,
    security: SecurityPolicy,
) -> Result<Option<ObservedMaterial>, SourceFailure> {
    if matches!(action, Action::TrustServer) {
        let path = PathBuf::from(&config.server_ca);
        if !path.is_absolute() {
            return Err(SourceFailure::Configuration);
        }
        Ok(Some(
            ObservedMaterial::capture(profile, &path, security.certificate_bytes)
                .map_err(security_failure)?,
        ))
    } else {
        Ok(None)
    }
}
fn security_failure(error: kyubi_security::Error) -> SourceFailure {
    match error {
        kyubi_security::Error::Budget => SourceFailure::Budget,
        kyubi_security::Error::Uncertain => SourceFailure::Uncertain,
        _ => SourceFailure::TrustRequired,
    }
}
#[async_trait]
impl Backend for Native {
    async fn handle(&mut self, op: SourceOperation, ctx: RequestContext) -> SourceResult {
        self.dispatch(op, ctx)
            .await
            .unwrap_or_else(|code| SourceResult::Failed { reason: code })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.active = None;
        Ok(())
    }
}
