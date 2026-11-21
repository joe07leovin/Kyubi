//! Native FINS installed-package manifest and source-v3 dispatch.
use crate::{
    codec::Command,
    point::{self, Plan, Point, Unit},
    settings::{self, Settings},
    transport::{Error, Session},
};
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter::{
        AdapterManifest, EntryPoint, MANIFEST_FILE, PACKAGE_VERSION, PackageFile, ReadCapability,
        ResourceKind, package_path,
    },
    adapter_capabilities::DiscoveredChannel,
    adapter_source::*,
    connection_setup::SetupReport,
    operations::LinkState,
};
use kyubi_core::{GapCause, Hash32};
use kyubi_source_process::server::{Backend, EventsBudget, Limits, ReplyBudget, RequestContext};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    num::NonZeroUsize,
};
use tokio::time::Instant;
/// Installed implementation identity, independent of the source namespace.
/// Package-owned far-side version declarations.
pub fn compatibility() -> Result<kyubi_adapter_contract::adapter_versions::Compatibility, String> {
    kyubi_source_process::data::json(
        "versions.json",
        include_str!("../../../connectors/native-fins/versions.json"),
    )
    .map_err(|_| "Invalid package version declarations".into())
}
/// Stable identity owned by this installed implementation.
pub const ID: &str = "kyubi-fins-native";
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
        position_bytes: None,
        sections: Default::default(),
        data: Default::default(),
        implementation_version: None,
        compatibility: compatibility()?,
        outage_heartbeat_ms: None,
        format_version: PACKAGE_VERSION,
        id: ID.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        publisher: "Kyubi local build; publisher claim requires independent verification".into(),
        contract: "source-v3".into(),
        protocols: vec!["fins".into()],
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
                include_str!("../../../connectors/native-fins/rating.toml"),
            )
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
    kyubi_source_process::server::arguments(args)
}
/// Run one owned read-only source session on private standard pipes.
pub async fn serve(limits: Limits) -> Result<(), String> {
    let value = |key| std::env::var(key).map_err(|_| "Missing package invocation scope".to_owned());
    let directory = std::path::PathBuf::from(value(DATA_DIRECTORY_ENV)?);
    let source = value(SOURCE_ID_ENV)?;
    kyubi_core::DeviceId::new(&source).map_err(|_| "Invalid source identity")?;
    kyubi_core::EdgeId::new(value(COLLECTOR_ID_ENV)?).map_err(|_| "Invalid collector identity")?;
    if !directory.is_absolute() {
        return Err("Package data path must be absolute".into());
    }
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
    let mut native = Native::new(source);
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
    source: String,
    active: Option<Active>,
}
struct Active {
    settings: Settings,
    session: Session,
    points: Vec<(WireChannel, Point)>,
    plan: Plan,
    purpose: SourcePurpose,
    pending: VecDeque<WireEvent>,

    next: Instant,
    stopping: bool,
    link: LinkState,
    discovery: Option<Vec<DiscoveredChannel>>,
    cursor: usize,
}
impl Active {
    fn new(
        settings: Settings,
        channels: Vec<WireChannel>,
        purpose: SourcePurpose,
    ) -> Result<Self, String> {
        let mut seen = BTreeSet::new();
        let mut points = Vec::new();
        for channel in channels {
            let point = Point::from_channel(&channel)?;
            if !seen.insert(channel.address.clone()) {
                return Err("Duplicate point".into());
            }
            points.push((channel, point));
        }
        let plan = point::plan(
            &points.iter().map(|(_, p)| *p).collect::<Vec<_>>(),
            settings.max_words,
        )?;
        Ok(Self {
            session: Session::new(settings.clone()),
            settings,
            points,
            plan,
            purpose,
            pending: VecDeque::new(),

            next: Instant::now(),
            stopping: false,
            link: LinkState::Connecting,
            discovery: None,
            cursor: 0,
        })
    }
    async fn poll(&mut self) -> Result<Vec<WireEvent>, Error> {
        let status = self.session.request(Command::Status, &[]).await?;
        if status.len() < 2 {
            return Err(Error::Protocol);
        }
        let mut units = BTreeMap::<Unit, Vec<u8>>::new();
        for block in &self.plan.blocks {
            let data = self.session.memory(*block).await?;
            for (index, bytes) in data.chunks_exact(block.bytes_per_unit()).enumerate() {
                let key = (block.area, block.bit, block.start + index as u32);
                if self.plan.needed.contains(&key) {
                    units.insert(key, bytes.to_vec());
                }
            }
        }
        let mut events = Vec::new();
        for (channel, p) in &self.points {
            let mut device = Vec::new();
            for unit in p.start()..p.start() + p.kind.units() {
                device.extend(
                    units
                        .get(&(p.area, p.bit.is_some(), unit))
                        .ok_or(Error::Protocol)?,
                );
            }
            // The point's reviewed layout on the shared translation port seals the value.
            let payload = p
                .kind
                .layout()
                .payload(&channel.address, &device)
                .map_err(|_| Error::Protocol)?;
            events.push(WireEvent::Reading {
                selected: channel.clone(),
                sample: WireSample {
                    channel: channel.clone(),
                    payload,
                    source_time_ms: None,
                    quality: Some(kyubi_core::QualityClass::Good.code()),
                    status: Some(0),
                },
            });
        }
        Ok(events)
    }
    async fn read(
        &mut self,
        limit: usize,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        if limit == 0 || self.purpose != SourcePurpose::Collect {
            return Err(SourceFailure::Configuration);
        }
        if self.pending.is_empty() && !self.stopping {
            // No overlap/catch-up storm. Host backpressure can delay a poll; no old snapshot is invented.
            tokio::time::sleep_until(self.next.min(Instant::now() + self.settings.timeout)).await;
            if Instant::now() >= self.next {
                self.next = Instant::now() + self.settings.poll;
                match self.poll().await {
                    Ok(events) => {
                        self.pending.extend(events);
                        self.link = LinkState::Up;
                    }
                    Err(error) => {
                        self.session.disconnect();
                        self.link = LinkState::Down;
                        let cause = if error == Error::Timeout {
                            GapCause::Silence
                        } else {
                            GapCause::Disconnected
                        };
                        self.pending.push_back(WireEvent::Loss {
                            cause: cause.code(),
                        });
                    }
                }
            }
        }
        let mut events = Vec::new();
        let mut budget = EventsBudget::new(ctx)?;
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
            link: self.link,
            events,
            finished: self.stopping && self.pending.is_empty(),
            issue: None,
        })
    }
    async fn browse(
        &mut self,
        cursor: Option<String>,
        limit: usize,
        ctx: RequestContext,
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
            let (model, version) = controller(&mut self.session).await?;
            let plan = point::plan(&self.settings.ranges, self.settings.max_words)
                .map_err(|_| SourceFailure::Configuration)?;
            let mut readable = BTreeSet::new();
            for block in &plan.blocks {
                match self.session.memory(*block).await {
                    Ok(_) => {
                        for index in 0..u32::from(block.count) {
                            let word = block.start + index;
                            if plan.needed.contains(&(block.area, false, word)) {
                                readable.insert((block.area, word as u16));
                            }
                        }
                    }
                    Err(Error::End(_)) => {
                        // A range may contain unreadable words; probe only declared words to identify the successes.
                        for index in 0..u32::from(block.count) {
                            let word = block.start + index;
                            if !plan.needed.contains(&(block.area, false, word)) {
                                continue;
                            }
                            match self
                                .session
                                .memory(point::Block {
                                    area: block.area,
                                    bit: false,
                                    start: word,
                                    count: 1,
                                })
                                .await
                            {
                                Ok(_) => {
                                    readable.insert((block.area, word as u16));
                                }
                                Err(Error::End(_)) => {}
                                Err(e) => return Err(failure(e)),
                            }
                        }
                    }
                    Err(e) => return Err(failure(e)),
                }
            }
            let kind = point::Kind::word().map_err(|_| SourceFailure::Configuration)?;
            self.discovery = Some(
                readable
                    .into_iter()
                    .map(|(area, word)| {
                        let p = Point {
                            area,
                            word,
                            bit: None,
                            kind,
                        };
                        let channel = p.channel();
                        DiscoveredChannel {
                            name: channel.address.clone(),
                            display_name: format!("{} Â· {} {}", channel.address, model, version),
                            path: vec![area.to_string()],
                            properties: [
                                ("controller_model".into(), model.clone()),
                                ("controller_version".into(), version.clone()),
                            ]
                            .into(),
                            hints: Default::default(),
                            channel,
                        }
                    })
                    .collect(),
            );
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
async fn controller(session: &mut Session) -> Result<(String, String), SourceFailure> {
    let data = session
        .request(Command::Data, &[0])
        .await
        .map_err(failure)?;
    let description = settings::model(&data).map_err(|_| SourceFailure::Configuration)?;
    if session
        .request(Command::Status, &[])
        .await
        .map_err(failure)?
        .len()
        < 2
    {
        return Err(SourceFailure::Disconnected);
    }
    Ok(description)
}
fn failure(error: Error) -> SourceFailure {
    match error {
        Error::Timeout => SourceFailure::Unreachable,
        _ => SourceFailure::Disconnected,
    }
}
impl Native {
    pub(crate) fn new(source: String) -> Self {
        Self {
            source,
            active: None,
        }
    }
    async fn dispatch(
        &mut self,
        op: SourceOperation,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        match op {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: ID.into(),
                version: env!("CARGO_PKG_VERSION").into(),
                protocols: vec![WireProtocol {
                    namespace: "fins".into(),
                }],
                capabilities: capabilities(),
                credentials: vec![],
            }),
            SourceOperation::Open {
                resume: _,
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
                let settings =
                    Settings::parse(ID, &settings).map_err(|_| SourceFailure::Configuration)?;
                self.active = Some(
                    Active::new(settings, channels, purpose)
                        .map_err(|_| SourceFailure::Configuration)?,
                );
                Ok(SourceResult::Opened {
                    link: LinkState::Connecting,
                })
            }
            SourceOperation::Read { limit } => {
                self.active
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .read(limit, ctx)
                    .await
            }
            SourceOperation::Browse { cursor, limit } => {
                self.active
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .browse(cursor, limit, ctx)
                    .await
            }
            SourceOperation::StopIntake {} => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                if active.purpose != SourcePurpose::Collect {
                    return Err(SourceFailure::Configuration);
                }
                active.stopping = true;
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Validate { settings } => {
                if self.active.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                let report = if settings.adapter == format!("{ID}-channel") {
                    settings::channel_declaration(ID)
                        .map_err(|_| SourceFailure::Configuration)?
                        .validate_draft_details(&settings)
                        .map_err(|_| SourceFailure::Configuration)?;
                    let p = Point::from_values(&settings.values)
                        .map_err(|_| SourceFailure::Configuration)?;
                    SetupReport {
                        summary: "Point declaration validated; no device action".into(),
                        details: vec![("Address".into(), p.to_string())],
                    }
                } else {
                    let settings =
                        Settings::parse(ID, &settings).map_err(|_| SourceFailure::Configuration)?;
                    let mut session = Session::new(settings);
                    let (model, version) = controller(&mut session).await?;
                    SetupReport{summary:"Read-only controller test passed; collection is not activated".into(),details:vec![("Model".into(),model),("Version".into(),version),("Security".into(),"Unprotected transport explicitly acknowledged; FINS has no signing, encryption or authentication".into())]}
                };
                Ok(SourceResult::Validated { report })
            }
            SourceOperation::Close {} => {
                self.active = None;
                Ok(SourceResult::Closed {})
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}
#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        compatibility().map(|v| v.unannounced()).unwrap_or_default()
    }
    async fn handle(&mut self, op: SourceOperation, ctx: RequestContext) -> SourceResult {
        self.dispatch(op, ctx)
            .await
            .unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.active = None;
        Ok(())
    }
}
