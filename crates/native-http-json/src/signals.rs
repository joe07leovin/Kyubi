//! Polled HTTP GET/JSON source. Reuses the bounded GET transport and strict JSON mapping.
use async_trait::async_trait;
use kyubi_core::{
    adapter::*,
    adapter_source::*,
    adapter_versions::*,
    connection_setup::*,
    credentials::{CredentialDeclaration, CredentialValues},
    operations::LinkState,
};
use kyubi_ingest_json::{
    http_read::{HttpReadError, HttpReadLimits, HttpReadTransport},
    mapping::{JsonMapping, MappingError, MappingLimits},
    plugin::read::{PlanLimits, ReadPlan},
};
use kyubi_source_process::server::{Backend, ReplyBudget, RequestContext};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    num::{NonZeroU8, NonZeroU64, NonZeroUsize},
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceProfile {
    setup: String,
    policy: String,
    versions: String,
    rating: String,
    credentials: Vec<CredentialDeclaration>,
    headers: Vec<crate::Header>,
    public_reference: String,
}
static PROFILE: std::sync::OnceLock<Result<SourceProfile, String>> = std::sync::OnceLock::new();
fn documents() -> Result<&'static SourceProfile, String> {
    PROFILE
        .get_or_init(|| {
            kyubi_source_process::data::toml(
                "profile.toml",
                include_str!("../../../connectors/native-rest-in/profile.toml"),
            )
            .map_err(|_| "Invalid shipped signal profile".into())
        })
        .as_ref()
        .map_err(Clone::clone)
}
/// Reviewed package budgets. No runtime sizes or pacing are hidden in code.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Private process runtime threads.
    pub runtime_threads: NonZeroUsize,
    /// Source address namespace.
    pub namespace: String,
    /// Whole GET/body acquisition deadline.
    pub timeout_ms: NonZeroU64,
    /// Bounded source JSON bytes.
    pub document_bytes: NonZeroUsize,
    /// Aggregate source HTTP response header bytes.
    pub header_bytes: NonZeroUsize,
    /// Encoded relative request target bytes.
    pub target_bytes: NonZeroUsize,
    /// Maximum simultaneous HTTP requests.
    pub in_flight: NonZeroUsize,
    /// Maximum selected JSON pointers.
    pub channels: NonZeroUsize,
    /// Maximum JSON pointer depth.
    pub path_depth: NonZeroU8,
    /// Maximum relative resource path segments.
    pub path_segments: NonZeroU8,
    /// Host fixture poll pacing.
    pub poll_ms: NonZeroU64,
}
/// Load immutable package-owned limits.
pub fn policy() -> Result<Policy, String> {
    kyubi_source_process::data::toml("policy.toml", &documents()?.policy)
        .map_err(|_| "Invalid REST source policy".into())
}
/// Actual declared protocol; HTTP does not announce an application release.
pub fn compatibility() -> Result<Compatibility, String> {
    kyubi_source_process::data::toml("versions.toml", &documents()?.versions)
        .map_err(|_| "Invalid compatibility metadata".into())
}
/// Typed operator form, including explicit loopback-only plaintext permission.
pub fn declaration() -> Result<SetupAdapter, String> {
    kyubi_source_process::data::toml("setup.toml", &documents()?.setup)
        .map_err(|_| "Invalid source declaration".into())
}
fn capabilities() -> Vec<ReadCapability> {
    vec![
        ReadCapability::Read,
        ReadCapability::Browse,
        ReadCapability::Setup,
    ]
}
fn credentials() -> Result<Vec<CredentialDeclaration>, String> {
    let fields = declaration()?.fields;
    let declared = documents()?.credentials.clone();
    if fields
        .iter()
        .filter(|f| matches!(f.kind, SetupValueKind::Reference))
        .any(|f| declared.iter().filter(|c| c.field == f.id).count() != 1)
        || declared.iter().any(|c| {
            !fields.iter().any(|f| {
                f.id == c.field
                    && matches!(f.kind, SetupValueKind::Reference)
                    && c.value_max_bytes <= f.max_bytes
            })
        })
    {
        return Err("Profile credential declarations do not match setup".into());
    }
    Ok(declared)
}
/// Exact installed native inventory; the existing credential-aware source contract is unchanged.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let mut m = AdapterManifest::native(
        declaration()?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        "source-v4",
        ResourceKind::Signals,
    )?;
    m.format_version = kyubi_core::adapter::CREDENTIAL_PACKAGE_VERSION;
    m.compatibility = compatibility()?;
    m.protocols = vec![policy()?.namespace];
    m.capabilities = capabilities();
    m.credentials = credentials()?;
    m.performance = Some(
        kyubi_source_process::data::toml("rating.toml", &documents()?.rating)
            .map_err(|_| "Invalid performance metadata")?,
    );
    if let EntryPoint::Native { arguments, .. } = &mut m.entry {
        *arguments = [
            "--signals",
            "--request-bytes",
            "{request_bytes}",
            "--reply-bytes",
            "{response_bytes}",
            "--json-depth",
            "{json_depth}",
        ]
        .map(Into::into)
        .into();
    }
    Ok(m)
}
/// Canonical declared JSON channel. The payload is JSON, never an implicit numeric conversion.
pub fn channel(pointer: &str) -> Result<WireChannel, String> {
    if !pointer.is_empty() && !pointer.starts_with('/') {
        return Err("Expected an RFC 6901 JSON pointer".into());
    }
    Ok(WireChannel {
        settings: BTreeMap::new(),
        protocol: WireProtocol {
            namespace: policy()?.namespace,
        },
        address: if pointer.is_empty() {
            "$".into()
        } else {
            pointer.into()
        },
        encoding: "json".into(),
    })
}
fn mapping_failure(e: MappingError) -> SourceFailure {
    match e {
        MappingError::Budget => SourceFailure::Budget,
        _ => SourceFailure::Configuration,
    }
}
fn transport_failure(e: HttpReadError) -> SourceFailure {
    match e {
        HttpReadError::Budget | HttpReadError::Busy => SourceFailure::Budget,
        HttpReadError::Status(401 | 403) => SourceFailure::Authentication,
        HttpReadError::Configuration | HttpReadError::Target => SourceFailure::Configuration,
        _ => SourceFailure::Disconnected,
    }
}
struct Prepared {
    transport: HttpReadTransport,
    plan: ReadPlan,
    declared: Vec<WireChannel>,
    timestamp: String,
}
fn prepare(settings: &SetupDraft, secrets: &CredentialValues) -> Result<Prepared, SourceFailure> {
    declaration()
        .map_err(|_| SourceFailure::Configuration)?
        .validate_draft_details(settings)
        .map_err(|_| SourceFailure::Configuration)?;
    let p = policy().map_err(|_| SourceFailure::Configuration)?;
    let pointers: Vec<String> = serde_json::from_str(&settings.values["paths"])
        .map_err(|_| SourceFailure::Configuration)?;
    if pointers.is_empty()
        || pointers.len() > p.channels.get()
        || pointers.iter().collect::<BTreeSet<_>>().len() != pointers.len()
    {
        return Err(SourceFailure::Configuration);
    }
    let declared = pointers
        .iter()
        .map(|path| channel(path).map_err(|_| SourceFailure::Configuration))
        .collect::<Result<Vec<_>, _>>()?;
    compile(&declared, &settings.values["timestamp"])?;
    let path = settings.values["resource"]
        .split('/')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let plan = ReadPlan::decode(
        serde_json::json!({"path":path,"query":[]}),
        PlanLimits {
            path_segments: p.path_segments,
            query_parameters: p.channels,
            query_value_bytes: p.target_bytes,
        },
    )
    .map_err(|_| SourceFailure::Configuration)?;
    let credential_fields = credentials().map_err(|_| SourceFailure::Configuration)?;
    if secrets
        .keys()
        .any(|key| !credential_fields.iter().any(|c| &c.field == key))
    {
        return Err(SourceFailure::Configuration);
    }
    let headers = documents()
        .map_err(|_| SourceFailure::Configuration)?
        .headers
        .iter()
        .filter(|header| {
            header
                .reference
                .as_deref()
                .and_then(|r| r.strip_prefix("credential:"))
                .is_none_or(|field| settings.values.get(field).is_some_and(|v| !v.is_empty()))
        })
        .cloned()
        .collect::<Vec<_>>();
    let headers = crate::host::headers(&headers, &mut |reference| {
        let field = reference
            .strip_prefix("credential:")
            .ok_or("Signal headers must use a declared credential reference")?;
        secrets
            .get(field)
            .map(|v| v.expose().to_owned())
            .ok_or_else(|| "Credential is unavailable".to_owned())
    })
    .map_err(|_| SourceFailure::Authentication)?;
    let transport = crate::host::fixed_transport(
        &settings.values["endpoint"],
        headers,
        HttpReadLimits {
            timeout_ms: p.timeout_ms,
            response_bytes: p.document_bytes,
            response_header_bytes: p.header_bytes,
            request_target_bytes: p.target_bytes,
            max_in_flight: p.in_flight,
            request_body_bytes: None,
        },
        settings.values["allow_loopback_http"] == "true",
    )
    .map_err(transport_failure)?;
    Ok(Prepared {
        transport,
        plan,
        declared,
        timestamp: settings.values["timestamp"].clone(),
    })
}
fn compile(selected: &[WireChannel], timestamp: &str) -> Result<JsonMapping, SourceFailure> {
    let p = policy().map_err(|_| SourceFailure::Configuration)?;
    let mut rules=selected.iter().enumerate().map(|(i,c)|serde_json::json!({"from":if c.address=="$"{""}else{c.address.as_str()},"to":format!("/p{i}"),"required":true,"kind":"any"})).collect::<Vec<_>>();
    if !timestamp.is_empty() {
        rules.push(
            serde_json::json!({"from":timestamp,"to":"/timestamp","required":true,"kind":"number"}),
        );
    }
    if rules.is_empty() {
        rules.push(serde_json::json!({"from":"","to":"/document","required":true,"kind":"any"}));
    }
    let config = serde_json::to_vec(&serde_json::json!({"version":1,"fields":rules}))
        .map_err(|_| SourceFailure::Configuration)?;
    let rules = NonZeroUsize::new(
        p.channels
            .get()
            .checked_add(1)
            .ok_or(SourceFailure::Budget)?,
    )
    .ok_or(SourceFailure::Budget)?;
    JsonMapping::compile(
        &config,
        MappingLimits {
            document_bytes: p.document_bytes,
            rules,
            path_depth: p.path_depth,
        },
    )
    .map_err(mapping_failure)
}
fn decode(
    body: &[u8],
    selected: &[WireChannel],
    timestamp: &str,
) -> Result<VecDeque<WireSample>, SourceFailure> {
    let projection = compile(selected, timestamp)?
        .project(body)
        .map_err(mapping_failure)?;
    let values: BTreeMap<String, &serde_json::value::RawValue> =
        serde_json::from_slice(&projection).map_err(|_| SourceFailure::Configuration)?;
    let at = if timestamp.is_empty() {
        None
    } else {
        Some(
            serde_json::from_str::<i64>(
                values
                    .get("timestamp")
                    .ok_or(SourceFailure::Configuration)?
                    .get(),
            )
            .map_err(|_| SourceFailure::Configuration)?,
        )
    };
    selected
        .iter()
        .enumerate()
        .map(|(i, channel)| {
            Ok(WireSample {
                channel: channel.clone(),
                payload: values
                    .get(&format!("p{i}"))
                    .ok_or(SourceFailure::Configuration)?
                    .get()
                    .as_bytes()
                    .to_vec(),
                source_time_ms: at,
                quality: Some(kyubi_core::QualityClass::Good.code()),
                status: None,
            })
        })
        .collect()
}
/// One owned HTTP polling session with a bounded pending snapshot.
#[derive(Default)]
pub struct Native {
    prepared: Option<Prepared>,
    selected: Vec<WireChannel>,
    pending: VecDeque<WireSample>,
    secrets: CredentialValues,
    stopped: bool,
}
impl Native {
    async fn fetch(&mut self) -> Result<(), SourceFailure> {
        let p = self.prepared.as_ref().ok_or(SourceFailure::Disconnected)?;
        let response = p.transport.read(&p.plan).await.map_err(transport_failure)?;
        response.ensure_success().map_err(transport_failure)?;
        self.pending = decode(&response.body, &self.selected, &p.timestamp)?;
        Ok(())
    }
    async fn dispatch(
        &mut self,
        operation: SourceOperation,
        context: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        match operation {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: declaration().map_err(|_| SourceFailure::Configuration)?.id,
                version: env!("CARGO_PKG_VERSION").into(),
                capabilities: capabilities(),
                protocols: vec![WireProtocol {
                    namespace: policy()
                        .map_err(|_| SourceFailure::Configuration)?
                        .namespace,
                }],
                credentials: credentials().map_err(|_| SourceFailure::Configuration)?,
            }),
            SourceOperation::Validate { settings } => {
                // Validation grants no credential resolution and makes no HTTP request.
                let mut values = CredentialValues::new();
                for field in credentials().map_err(|_| SourceFailure::Configuration)? {
                    if settings
                        .values
                        .get(&field.field)
                        .is_some_and(|v| !v.is_empty())
                    {
                        values.insert(
                            field.field,
                            kyubi_core::credentials::SecretValue::new(
                                "validation-only".into(),
                                field.value_max_bytes,
                            )
                            .map_err(|_| SourceFailure::Configuration)?,
                        );
                    }
                }
                prepare(&settings, &values)?;
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Read-only GET settings accepted; not activated".into(),
                        details: vec![],
                    },
                })
            }
            SourceOperation::Open {
                settings, channels, ..
            } => {
                self.prepared = None;
                self.pending.clear();
                self.selected.clear();
                self.stopped = false;
                let prepared = prepare(&settings, &self.secrets)?;
                if channels.len()
                    > policy()
                        .map_err(|_| SourceFailure::Configuration)?
                        .channels
                        .get()
                    || channels
                        .iter()
                        .collect::<Vec<_>>()
                        .iter()
                        .enumerate()
                        .any(|(i, c)| channels[..i].contains(c))
                    || channels.iter().any(|c| !prepared.declared.contains(c))
                {
                    return Err(SourceFailure::Configuration);
                }
                self.selected = channels;
                self.prepared = Some(prepared);
                self.fetch().await?;
                Ok(SourceResult::Opened {
                    link: LinkState::Up,
                })
            }
            SourceOperation::Browse { cursor, limit } => {
                if limit == 0 {
                    return Err(SourceFailure::Configuration);
                }
                let declared = &self
                    .prepared
                    .as_ref()
                    .ok_or(SourceFailure::Disconnected)?
                    .declared;
                let start = cursor
                    .as_deref()
                    .map(str::parse::<usize>)
                    .transpose()
                    .map_err(|_| SourceFailure::Configuration)?
                    .unwrap_or(0);
                if start > declared.len() {
                    return Err(SourceFailure::Configuration);
                }
                let mut budget = ReplyBudget::new(
                    context,
                    SourceResult::Browsed {
                        channels: vec![],
                        names: vec![],
                        issues: vec![],
                        next: Some(declared.len().to_string()),
                        complete: false,
                    },
                )?;
                let mut channels = Vec::new();
                for channel in declared.iter().skip(start).take(limit) {
                    if !budget.admit(channel) {
                        if channels.is_empty() {
                            return Err(SourceFailure::Budget);
                        }
                        break;
                    }
                    channels.push(channel.clone());
                }
                let end = start + channels.len();
                Ok(SourceResult::Browsed {
                    channels,
                    names: vec![],
                    issues: vec![],
                    next: (end < declared.len()).then(|| end.to_string()),
                    complete: true,
                })
            }
            SourceOperation::Read { limit } => {
                if limit == 0 {
                    return Err(SourceFailure::Configuration);
                }
                if self.prepared.is_none() {
                    return Err(SourceFailure::Disconnected);
                }
                if self.pending.is_empty() && !self.stopped {
                    self.fetch().await?;
                }
                let mut budget = ReplyBudget::new(context, SourceResult::Read { samples: vec![] })?;
                let mut samples = Vec::new();
                while let Some(next) = self.pending.front() {
                    if samples.len() == limit {
                        break;
                    }
                    if !budget.admit(next) {
                        if samples.is_empty() {
                            return Err(SourceFailure::Budget);
                        }
                        break;
                    }
                    if let Some(next) = self.pending.pop_front() {
                        samples.push(next);
                    }
                }
                Ok(SourceResult::Read { samples })
            }
            SourceOperation::StopIntake {} => {
                self.stopped = true;
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Close {} => {
                self.prepared = None;
                self.pending.clear();
                self.secrets.clear();
                Ok(SourceResult::Closed {})
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}
#[async_trait]
impl Backend for Native {
    fn wire_version(&self) -> u32 {
        CREDENTIAL_SOURCE_VERSION
    }
    fn peer_versions(&self) -> Vec<PeerVersion> {
        compatibility().map(|c| c.unannounced()).unwrap_or_default()
    }
    fn open_credentials(&mut self, values: CredentialValues) -> Result<(), SourceFailure> {
        let declared = credentials().map_err(|_| SourceFailure::Configuration)?;
        if values
            .keys()
            .any(|k| !declared.iter().any(|c| &c.field == k))
        {
            return Err(SourceFailure::Configuration);
        }
        self.secrets = values;
        Ok(())
    }
    async fn handle(
        &mut self,
        operation: SourceOperation,
        context: RequestContext,
    ) -> SourceResult {
        self.dispatch(operation, context)
            .await
            .unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.prepared = None;
        self.pending.clear();
        self.secrets.clear();
        Ok(())
    }
}
/// Serve the existing bounded source contract; only GET transport is exposed.
pub async fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|a| a == "--simulate") {
        if args.len() != 2 {
            return Err("Expected --simulate host:port".into());
        }
        let listener = tokio::net::TcpListener::bind(&args[1])
            .await
            .map_err(|_| "Cannot bind loopback simulator")?;
        println!(
            "READY {}",
            listener
                .local_addr()
                .map_err(|_| "Cannot inspect loopback endpoint")?
        );
        return simulate(
            listener,
            std::sync::Arc::new(tokio::sync::Mutex::new(Simulator::default())),
        )
        .await;
    }
    let limits = kyubi_source_process::server::arguments(args)?;
    kyubi_source_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::default(),
        limits,
    )
    .await
    .map_err(|e| e.to_string())
}

/// Owned loopback HTTP fixture, shared by walkthroughs and protocol tests.
#[derive(Default)]
pub struct Simulator {
    /// Override response JSON; absent generates an increasing source-owned counter.
    pub body: Option<String>,
    /// Explicit HTTP response status; zero selects 200.
    pub status: u16,
    /// Number of GET requests observed independently from adapter replies.
    pub requests: u64,
}
/// Bind-free simulator entry: caller owns and aborts the listener task.
pub async fn simulate(
    listener: tokio::net::TcpListener,
    state: std::sync::Arc<tokio::sync::Mutex<Simulator>>,
) -> Result<(), String> {
    use axum::{Router, extract::State, http::StatusCode, response::IntoResponse, routing::get};
    if !listener
        .local_addr()
        .map_err(|_| "Cannot inspect fixture endpoint")?
        .ip()
        .is_loopback()
    {
        return Err("Fixture requires loopback".into());
    }
    let app=Router::new().route("/snapshot",get(|State(state):State<std::sync::Arc<tokio::sync::Mutex<Simulator>>>|async move{
        let mut state=state.lock().await;state.requests+=1;
        let body=state.body.clone().unwrap_or_else(||serde_json::json!({"value":state.requests,"time_ms":1700000000000_i64+state.requests as i64}).to_string());
        (StatusCode::from_u16(if state.status==0{200}else{state.status}).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),[("content-type","application/json")],body).into_response()
    })).with_state(state);
    axum::serve(listener, app)
        .await
        .map_err(|_| "Fixture server failed".into())
}

/// Generic signals entry point; profile bytes are inventoried beside the executable.
pub fn command(args: &[String]) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let args = if args.first().is_some_and(|a| a == "--signals") {
        &args[1..]
    } else {
        args
    };
    let mut args = args;
    let mut captured = None;
    if args
        .first()
        .is_some_and(|a| matches!(a.as_str(), "--profile" | "--profile-relative"))
    {
        let file = args.get(1).ok_or("Missing source profile")?;
        let relative = args[0] == "--profile-relative";
        if relative {
            let p = std::path::Path::new(file);
            if p.components().count() != 1
                || !matches!(p.components().next(), Some(std::path::Component::Normal(_)))
            {
                return Err("Profile must be a bundle filename".into());
            }
        } else if !args
            .get(2)
            .is_some_and(|a| matches!(a.as_str(), "--package" | "--package-manifest"))
        {
            return Err("--profile is for package assembly; review/install before running".into());
        }
        let limit = kyubi_source_process::data::toml::<Policy>(
            "policy.toml",
            include_str!("../../../connectors/native-rest-in/policy.toml"),
        )?
        .document_bytes;
        let default = if relative {
            String::new()
        } else {
            String::from_utf8(
                kyubi_fs::read_bounded(std::path::Path::new(file), limit)
                    .map_err(|_| "Cannot read bounded assembly profile")?,
            )
            .map_err(|_| "Source profile must be UTF-8")?
        };
        let text = kyubi_source_process::data::text("profile.toml", &default)?;
        if text.len() > limit.get() {
            return Err("Source profile exceeds budget".into());
        }
        let bytes = text.into_bytes();
        let profile: SourceProfile = kyubi_source_process::data::toml(
            "profile.toml",
            std::str::from_utf8(&bytes).map_err(|_| "Source profile must be UTF-8")?,
        )?;
        if profile.public_reference.is_empty() {
            return Err("Source profile must cite its public format".into());
        }
        PROFILE
            .set(Ok(profile))
            .map_err(|_| "Source profile was already selected")?;
        captured = Some(bytes);
        args = &args[2..];
    }
    let package = args.first().is_some_and(|a| a == "--package");
    if package || args.first().is_some_and(|a| a == "--package-manifest") {
        if args.len() != if package { 5 } else { 4 } {
            return Err("Expected artifact, fingerprint and bytes".into());
        }
        let offset = usize::from(package);
        let mut m = manifest(
            args[1 + offset].clone(),
            args[2 + offset].clone(),
            args[3 + offset]
                .parse()
                .map_err(|_| "Invalid artifact bytes")?,
        )?;
        if let EntryPoint::Native { arguments, .. } = &mut m.entry {
            // The manifest function already selects this capability.
            arguments.remove(0);
            let mut prefix = vec!["--signals".into()];
            if captured.is_some() {
                prefix.extend(["--profile-relative".into(), "profile.toml".into()]);
            }
            prefix.append(arguments);
            *arguments = prefix;
        }
        if let Some(bytes) = &captured {
            m.data.insert("profile.toml".into(), "profile.toml".into());
            m.files.push(PackageFile {
                path: "profile.toml".into(),
                sha256: kyubi_core::Hash32::from_bytes(Sha256::digest(bytes).into()).to_string(),
                bytes: bytes.len() as u64,
            });
        }
        if package {
            let directory = std::path::Path::new(&args[1]);
            let name = std::path::Path::new(&args[2]);
            if matches!(args[2].as_str(), "profile.toml" | "adapter.toml")
                || name.components().count() != 1
                || !matches!(
                    name.components().next(),
                    Some(std::path::Component::Normal(_))
                )
            {
                return Err("Artifact must be a bundle filename".into());
            }
            std::fs::create_dir(directory).map_err(|_| "Package directory must be new")?;
            std::fs::copy(
                std::env::current_exe().map_err(|_| "Cannot find executable")?,
                directory.join(name),
            )
            .map_err(|_| "Cannot copy reader")?;
            if let Some(bytes) = captured {
                std::fs::write(directory.join("profile.toml"), bytes)
                    .map_err(|_| "Cannot capture profile")?;
            }
            std::fs::write(
                directory.join("adapter.toml"),
                toml::to_string(&m).map_err(|_| "Cannot encode manifest")?,
            )
            .map_err(|_| "Cannot write manifest")?;
        } else {
            print!(
                "{}",
                toml::to_string(&m).map_err(|_| "Cannot encode source manifest")?
            );
        }
        return Ok(());
    }
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(policy()?.runtime_threads.get())
        .enable_all()
        .build()
        .map_err(|_| "Cannot start source runtime")?
        .block_on(run(args))
}
