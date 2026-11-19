//! Adapter-owned bounded HTTP listener and source handoff. No protocol parser or engine writes.
use async_trait::async_trait;
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::State as HttpState,
    http::{Request, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
};
use kyubi_core::{
    adapter::*,
    adapter_source::*,
    adapter_versions::*,
    connection_setup::*,
    credentials::{CredentialDeclaration, CredentialPurpose, CredentialValues, SecretValue},
    operations::LinkState,
};
use kyubi_source_process::server::{Backend, EventsBudget, ReplyBudget, RequestContext};
use std::{
    collections::{BTreeMap, VecDeque},
    io::Read,
    num::{NonZeroU64, NonZeroUsize},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, sync::oneshot};
mod listener;
/// All deployment limits come from the concrete package's data.
#[derive(Clone, serde::Deserialize)]
pub struct Policy {
    /// Package-owned channel namespace.
    pub namespace: String,
    /// Worker threads declared by this package.
    pub runtime_threads: NonZeroUsize,
    /// Maximum compressed HTTP body bytes.
    pub body_bytes: NonZeroUsize,
    /// Maximum decompressed HTTP body bytes.
    pub decoded_bytes: NonZeroUsize,
    /// Maximum serialized observation bytes.
    pub sample_bytes: NonZeroUsize,
    /// Maximum input readings or errors per request.
    pub samples: NonZeroUsize,
    /// Maximum queued plus offered observations.
    pub pending_samples: NonZeroUsize,
    /// Maximum queued plus offered payload bytes.
    pub pending_bytes: NonZeroUsize,
    /// Maximum live sockets, including incomplete HTTP headers.
    pub connections: NonZeroUsize,
    /// Maximum configured points.
    pub channels: NonZeroUsize,
    /// Whole HTTP body admission deadline in milliseconds.
    pub body_timeout_ms: NonZeroU64,
    /// Maximum wait for the host's sealed-through receipt.
    pub ack_timeout_ms: NonZeroU64,
    /// Maximum listener shutdown wait in milliseconds.
    pub close_timeout_ms: NonZeroU64,
    /// Socket accept retry interval in milliseconds.
    pub accept_retry_ms: NonZeroU64,
    /// Reference host polling interval in milliseconds.
    pub poll_ms: NonZeroU64,
    /// Default expected delivery interval; zero disables silence detection.
    pub expected_interval_ms: u64,
    /// Authenticated read-only listener status path.
    pub status_path: String,
    /// Maximum admitted record nesting.
    pub json_depth: NonZeroUsize,
    /// Exact accepted POST paths, supplied by the package.
    pub paths: Vec<String>,
    /// Permitted Authorization schemes, supplied by the package.
    pub auth_schemes: Vec<String>,
}
/// Immutable metadata injected by the package.
pub struct Documents {
    /// Package-owned typed setup document.
    pub setup: &'static str,
    /// Explicit admission policy document.
    pub policy: &'static str,
    /// Declared protocol compatibility document.
    pub versions: &'static str,
    /// Reference performance conditions.
    pub rating: &'static str,
}
impl Documents {
    /// Decode the explicit package policy.
    pub fn policy(&self) -> Result<Policy, String> {
        kyubi_source_process::data::toml("policy.toml", self.policy)
    }
    /// Decode the package-owned setup form.
    pub fn declaration(&self) -> Result<SetupAdapter, String> {
        let mut setup: SetupAdapter = kyubi_source_process::data::toml("setup.toml", self.setup)?;
        let policy = self.policy()?;
        if let Some(field) = setup
            .fields
            .iter_mut()
            .find(|f| f.id == "expected_interval_ms")
        {
            field.default = Some(policy.expected_interval_ms.to_string());
        }
        Ok(setup)
    }
    /// Decode the declared compatibility labels. Every push source declares the
    /// sealed-through receipt: an HTTP success is a delivery receipt to the sender.
    pub fn compatibility(&self) -> Result<Compatibility, String> {
        let mut compatibility: Compatibility =
            kyubi_source_process::data::toml("versions.toml", self.versions)?;
        if !compatibility
            .speaks
            .iter()
            .any(|r| r.label == POSITION_LABEL)
        {
            compatibility.speaks.push(VersionRule {
                label: POSITION_LABEL.into(),
                accepted: vec![POSITION_VERSION.into()],
                ..Default::default()
            });
        }
        Ok(compatibility)
    }
    /// Declare only setup reference fields for transient resolution.
    pub fn credentials(&self) -> Result<Vec<CredentialDeclaration>, String> {
        Ok(self
            .declaration()?
            .fields
            .into_iter()
            .filter(|f| matches!(f.kind, SetupValueKind::Reference))
            .map(|f| CredentialDeclaration {
                field: f.id,
                purpose: CredentialPurpose::Token,
                value_max_bytes: f.max_bytes,
            })
            .collect())
    }
    /// Construct and validate a JSON point identity.
    pub fn channel(&self, address: &str) -> Result<WireChannel, SourceFailure> {
        let c = WireChannel {
            settings: Default::default(),
            protocol: WireProtocol {
                namespace: self.policy().map_err(config)?.namespace,
            },
            address: address.into(),
            encoding: "json".into(),
        };
        c.source_channel(&kyubi_core::DeviceId::new("push-validation").map_err(config)?)
            .map_err(config)?;
        Ok(c)
    }
    /// Validate setup and refuse unauthenticated non-loopback binds.
    pub fn validate(&self, s: &SetupDraft) -> Result<std::net::SocketAddr, SourceFailure> {
        self.declaration()
            .map_err(config)?
            .validate_draft_details(s)
            .map_err(config)?;
        let bind: std::net::SocketAddr = s.values["listen"].parse().map_err(config)?;
        if bind.port() == 0 {
            return Err(SourceFailure::Configuration);
        }
        let no_auth = s.values["unauthenticated_loopback"] == "true";
        if no_auth && !bind.ip().is_loopback() {
            return Err(SourceFailure::Configuration);
        };
        if !no_auth && s.values.get("token").is_none_or(String::is_empty) {
            return Err(SourceFailure::Configuration);
        };
        Ok(bind)
    }
    /// Emit the standard credential-aware installed-source manifest.
    pub fn manifest(
        &self,
        path: String,
        sha256: String,
        bytes: u64,
    ) -> Result<AdapterManifest, String> {
        let mut m = AdapterManifest::native(
            self.declaration()?,
            PackageFile {
                path,
                sha256,
                bytes,
            },
            env!("CARGO_PKG_VERSION"),
            "source-v4",
            ResourceKind::Signals,
        )
        .map_err(|error| error.to_string())?;
        m.format_version = CREDENTIAL_PACKAGE_VERSION;
        m.credentials = self.credentials()?;
        m.capabilities = capabilities();
        m.position_bytes = NonZeroUsize::new(TOKEN_BYTES);
        m.protocols = vec![self.policy()?.namespace];
        m.compatibility = self.compatibility()?;
        m.performance = Some(kyubi_source_process::data::toml(
            "rating.toml",
            self.rating,
        )?);
        if let EntryPoint::Native { arguments, .. } = &mut m.entry {
            *arguments = [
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
}
fn expected_interval(settings: &SetupDraft, policy: &Policy) -> u64 {
    settings
        .values
        .get("expected_interval_ms")
        .and_then(|s| s.parse().ok())
        .unwrap_or(policy.expected_interval_ms)
}
fn capabilities() -> Vec<ReadCapability> {
    vec![
        ReadCapability::Read,
        ReadCapability::Subscribe,
        ReadCapability::Browse,
        ReadCapability::Setup,
        ReadCapability::SealedThrough,
    ]
}
/// A batch token is a decimal counter; it never needs more bytes than this.
const TOKEN_BYTES: usize = u64::MAX.ilog10() as usize + 1;
/// Map parser/setup failures to a fixed non-secret source failure.
pub fn config<E>(_: E) -> SourceFailure {
    SourceFailure::Configuration
}
/// A fixed cause identifies the bad input position without echoing values or credentials.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Issue {
    /// One-based line or record position; zero denotes the request.
    pub position: usize,
    /// Fixed refusal cause, never input text or a secret.
    pub cause: &'static str,
}
impl Issue {
    /// Construct a fixed refusal cause at one input position.
    pub fn new(position: usize, cause: &'static str) -> Self {
        Self { position, cause }
    }
}
/// One decoded observation. Parsers do not manipulate admission or acknowledgement state.
pub struct Observation {
    /// One-based line or record position; zero denotes the request.
    pub position: usize,
    /// Complete configured point address.
    pub point: String,
    /// Lossless source representation including stable retry identity.
    pub payload: Vec<u8>,
    /// Original source clock in Unix milliseconds, if supplied.
    pub source_time_ms: Option<i64>,
    /// Original source quality class, if supplied.
    pub quality: Option<u8>,
    /// Original source status bits, if supplied.
    pub status: Option<u32>,
}
#[derive(Default)]
/// Adapter-owned source field.
pub struct Batch {
    /// Valid decoded readings; admission is performed by the listener.
    pub readings: Vec<Observation>,
    /// Per-item refusal causes; valid siblings remain eligible.
    pub errors: Vec<Issue>,
}
/// Concrete codecs own only format vocabulary and configured address interpretation.
/// A connection-owned decoder compiled before the listener is opened.
pub trait PreparedCodec: Send + Sync {
    /// Decode one bounded request using only captured configuration.
    fn parse(&self, body: &[u8], query: &str) -> Result<Batch, Issue>;
}
struct Captured<C> {
    settings: SetupDraft,
    policy: Policy,
    codec: std::marker::PhantomData<C>,
}
impl<C: Codec> PreparedCodec for Captured<C> {
    fn parse(&self, body: &[u8], query: &str) -> Result<Batch, Issue> {
        C::parse(&self.settings, body, query, &self.policy)
    }
}
/// Concrete codecs own format vocabulary and configured address interpretation.
pub trait Codec: Send + Sync + Sized + 'static {
    /// Capture and validate a decoder before accepting messages.
    fn prepare(
        settings: &SetupDraft,
        policy: &Policy,
    ) -> Result<Arc<dyn PreparedCodec>, SourceFailure> {
        Ok(Arc::new(Captured::<Self> {
            settings: settings.clone(),
            policy: policy.clone(),
            codec: std::marker::PhantomData,
        }))
    }

    /// Supply immutable package metadata.
    fn documents() -> &'static Documents;
    /// Validate setup and list the exact selectable points.
    fn points(settings: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure>;
    /// Decode input records without admission or acknowledgement side effects.
    fn parse(
        settings: &SetupDraft,
        body: &[u8],
        query: &str,
        policy: &Policy,
    ) -> Result<Batch, Issue>;
}
/// Stable identity uses the exact supplied representation, not a receipt clock or local sequence.
pub fn identity(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    kyubi_core::Hash32::from_bytes(Sha256::digest(bytes).into()).to_string()
}
/// Serialize an observation under the package sample byte limit.
pub fn payload(value: &impl serde::Serialize, p: &Policy) -> Result<Vec<u8>, Issue> {
    kyubi_process::encode_bounded(value, p.sample_bytes.get())
        .map_err(|_| Issue::new(0, "sample_byte_budget"))
}
struct Ticket {
    remaining: usize,
    reply: Option<oneshot::Sender<bool>>,
}
struct Entry {
    sample: WireSample,
    ticket: Arc<Mutex<Ticket>>,
    bytes: usize,
}
#[derive(Default)]
struct Queue {
    pending: VecDeque<Entry>,
    offered: Vec<Entry>,
    bytes: usize,
    loss: bool,
    last_delivery: Option<Instant>,
    silence_reported: bool,
    accepting: bool,
    /// Token of the offered batch the host has not yet reported sealed.
    offered_token: Option<u64>,
    /// Last token handed out, continuing from the sealed one the host resumes with.
    last_token: u64,
}
impl Queue {
    /// The host sealed the offered batch: its senders may now be told it was delivered.
    fn sealed(&mut self) {
        for entry in self.offered.drain(..) {
            self.bytes = self.bytes.saturating_sub(entry.bytes);
            if let Ok(mut ticket) = entry.ticket.lock() {
                ticket.remaining -= 1;
                if ticket.remaining == 0
                    && let Some(reply) = ticket.reply.take()
                {
                    let _ = reply.send(true);
                }
            }
        }
    }
    fn close(&mut self) {
        self.accepting = false;
        for entry in self.pending.iter().chain(self.offered.iter()) {
            if let Ok(mut ticket) = entry.ticket.lock()
                && let Some(reply) = ticket.reply.take()
            {
                let _ = reply.send(false);
            }
        }
        self.pending.clear();
        self.offered.clear();
        self.bytes = 0;
    }
}
struct App<C> {
    decoder: Arc<dyn PreparedCodec>,
    settings: SetupDraft,
    selected: BTreeMap<String, WireChannel>,
    policy: Policy,
    token: Option<SecretValue>,
    queue: Arc<Mutex<Queue>>,
    _codec: std::marker::PhantomData<C>,
}
fn reply(status: StatusCode, errors: Vec<Issue>) -> Response {
    (status, axum::Json(serde_json::json!({"errors":errors}))).into_response()
}
async fn receive<C: Codec>(
    HttpState(app): HttpState<Arc<App<C>>>,
    request: Request<Body>,
) -> Response {
    if let Some(token) = &app.token {
        let valid = request
            .headers()
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|v| v.split_once(' '))
            .is_some_and(|(scheme, value)| {
                app.policy
                    .auth_schemes
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(scheme))
                    && bool::from(value.as_bytes().ct_eq(token.expose().as_bytes()))
            });
        if !valid {
            return reply(
                StatusCode::UNAUTHORIZED,
                vec![Issue::new(0, "token_required")],
            );
        }
    }
    if request.method() == axum::http::Method::GET && request.uri().path() == app.policy.status_path
    {
        let interval = expected_interval(&app.settings, &app.policy);
        let Ok(queue) = app.queue.lock() else {
            return reply(
                StatusCode::SERVICE_UNAVAILABLE,
                vec![Issue::new(0, "queue_unavailable")],
            );
        };
        return axum::Json(serde_json::json!({
            "silence_detection": if interval == 0 { "disabled" } else { "enabled" },
            "expected_interval_ms": interval,
            "state": if queue.silence_reported { "down" } else if queue.last_delivery.is_some() { "receiving" } else { "waiting" }
        })).into_response();
    }
    if request.method() != axum::http::Method::POST {
        return reply(
            StatusCode::METHOD_NOT_ALLOWED,
            vec![Issue::new(0, "post_required")],
        );
    }
    if !app.policy.paths.iter().any(|p| p == request.uri().path()) {
        return reply(StatusCode::NOT_FOUND, vec![Issue::new(0, "unknown_path")]);
    }
    let query = request.uri().query().unwrap_or_default().to_owned();
    let encoding = match request
        .headers()
        .get(axum::http::header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
    {
        None | Some("identity") => false,
        Some("gzip") => true,
        _ => {
            return reply(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                vec![Issue::new(0, "unsupported_content_encoding")],
            );
        }
    };
    let body = match tokio::time::timeout(
        Duration::from_millis(app.policy.body_timeout_ms.get()),
        to_bytes(request.into_body(), app.policy.body_bytes.get()),
    )
    .await
    {
        Ok(Ok(b)) => b,
        Ok(Err(_)) => {
            return reply(
                StatusCode::PAYLOAD_TOO_LARGE,
                vec![Issue::new(0, "compressed_body_budget")],
            );
        }
        Err(_) => {
            return reply(
                StatusCode::REQUEST_TIMEOUT,
                vec![Issue::new(0, "body_deadline")],
            );
        }
    };
    let decoded = if encoding {
        let mut out = Vec::new();
        let max = app.policy.decoded_bytes.get();
        if flate2::read::MultiGzDecoder::new(body.as_ref())
            .take(max.saturating_add(1) as u64)
            .read_to_end(&mut out)
            .is_err()
        {
            return reply(StatusCode::BAD_REQUEST, vec![Issue::new(0, "invalid_gzip")]);
        }
        if out.len() > max {
            return reply(
                StatusCode::PAYLOAD_TOO_LARGE,
                vec![Issue::new(0, "decoded_body_budget")],
            );
        }
        out
    } else {
        if body.len() > app.policy.decoded_bytes.get() {
            return reply(
                StatusCode::PAYLOAD_TOO_LARGE,
                vec![Issue::new(0, "decoded_body_budget")],
            );
        }
        body.to_vec()
    };
    let mut batch = match app.decoder.parse(&decoded, &query) {
        Ok(b) => b,
        Err(e) => {
            if let Ok(mut q) = app.queue.lock() {
                q.loss = true;
            }
            return reply(StatusCode::BAD_REQUEST, vec![e]);
        }
    };
    if batch.readings.len() > app.policy.samples.get()
        || batch.errors.len() > app.policy.samples.get()
    {
        return reply(
            StatusCode::PAYLOAD_TOO_LARGE,
            vec![Issue::new(0, "request_item_budget")],
        );
    }
    let mut samples = Vec::new();
    let mut size = 0usize;
    for row in batch.readings {
        let Some(channel) = app.selected.get(&row.point) else {
            batch
                .errors
                .push(Issue::new(row.position, "point_not_selected"));
            continue;
        };
        size = size.saturating_add(row.payload.len());
        samples.push(WireSample {
            channel: channel.clone(),
            payload: row.payload,
            source_time_ms: row.source_time_ms,
            quality: row.quality,
            status: row.status,
        });
    }
    let count = samples.len();
    let (tx, rx) = oneshot::channel();
    {
        let Ok(mut queue) = app.queue.lock() else {
            return reply(
                StatusCode::SERVICE_UNAVAILABLE,
                vec![Issue::new(0, "listener_unavailable")],
            );
        };
        if !batch.errors.is_empty() {
            queue.loss = true;
        }
        if !queue.accepting {
            return reply(
                StatusCode::SERVICE_UNAVAILABLE,
                vec![Issue::new(0, "intake_stopped")],
            );
        }
        if queue
            .pending
            .len()
            .saturating_add(queue.offered.len())
            .saturating_add(count)
            > app.policy.pending_samples.get()
            || queue.bytes.saturating_add(size) > app.policy.pending_bytes.get()
        {
            queue.loss = true;
            return reply(
                StatusCode::SERVICE_UNAVAILABLE,
                vec![Issue::new(0, "pending_budget_retry_same_input")],
            );
        }
        if count > 0 {
            let ticket = Arc::new(Mutex::new(Ticket {
                remaining: count,
                reply: Some(tx),
            }));
            queue.bytes += size;
            for sample in samples {
                let bytes = sample.payload.len();
                queue.pending.push_back(Entry {
                    sample,
                    ticket: ticket.clone(),
                    bytes,
                });
            }
        }
    }
    // A successful response cannot be a queue receipt or a Read offer. It waits
    // for the host's sealed-through receipt. Close/EOF cancels, it never confirms.
    if count > 0
        && !matches!(
            tokio::time::timeout(Duration::from_millis(app.policy.ack_timeout_ms.get()), rx).await,
            Ok(Ok(true))
        )
    {
        return reply(
            StatusCode::SERVICE_UNAVAILABLE,
            vec![Issue::new(0, "host_handoff_unconfirmed_retry_same_input")],
        );
    }
    if batch.errors.is_empty() {
        StatusCode::NO_CONTENT.into_response()
    } else {
        reply(StatusCode::BAD_REQUEST, batch.errors)
    }
}
/// One source session; HTTP work cannot call a WAL or change a device.
pub struct Native<C: Codec> {
    settings: Option<SetupDraft>,
    selected: Vec<WireChannel>,
    queue: Arc<Mutex<Queue>>,
    server: Option<tokio::task::JoinHandle<()>>,
    stop: Option<tokio::sync::watch::Sender<bool>>,
    credentials: CredentialValues,
    stopped: bool,
    _codec: std::marker::PhantomData<C>,
}
impl<C: Codec> Default for Native<C> {
    fn default() -> Self {
        Self {
            settings: None,
            selected: vec![],
            queue: Arc::new(Mutex::new(Queue::default())),
            server: None,
            stop: None,
            credentials: CredentialValues::new(),
            stopped: false,
            _codec: std::marker::PhantomData,
        }
    }
}
impl<C: Codec> Native<C> {
    async fn close(&mut self) {
        if let Ok(mut q) = self.queue.lock() {
            q.close();
        }
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(true);
        }
        if let Some(mut server) = self.server.take() {
            let wait = C::documents()
                .policy()
                .map(|p| p.close_timeout_ms.get())
                .unwrap_or_default();
            if tokio::time::timeout(Duration::from_millis(wait), &mut server)
                .await
                .is_err()
            {
                server.abort();
                let _ = server.await;
            }
        }
        self.credentials.clear();
        self.settings = None;
    }
    async fn dispatch(
        &mut self,
        operation: SourceOperation,
        c: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        let docs = C::documents();
        let p = docs.policy().map_err(config)?;
        match operation {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: docs.declaration().map_err(config)?.id,
                version: env!("CARGO_PKG_VERSION").into(),
                capabilities: capabilities(),
                protocols: vec![WireProtocol {
                    namespace: p.namespace,
                }],
                credentials: docs.credentials().map_err(config)?,
            }),
            SourceOperation::Validate { settings } => {
                docs.validate(&settings)?;
                if C::points(&settings)?.len() > p.channels.get() {
                    return Err(SourceFailure::Configuration);
                }
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Read-only HTTP ingress settings accepted".into(),
                        details: vec![],
                    },
                })
            }
            SourceOperation::Open {
                settings,
                channels,
                purpose,
                resume,
                ..
            } => {
                if self.settings.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                let last_token = resume
                    .map(|token| token.parse::<u64>())
                    .transpose()
                    .map_err(config)?
                    .unwrap_or(0);
                let bind = docs.validate(&settings)?;
                let declared = C::points(&settings)?;
                if declared.len() > p.channels.get()
                    || channels
                        .iter()
                        .enumerate()
                        .any(|(i, ch)| channels[..i].contains(ch) || !declared.contains(ch))
                {
                    return Err(SourceFailure::Configuration);
                }
                if purpose == SourcePurpose::History {
                    return Err(SourceFailure::Unsupported);
                }
                if purpose == SourcePurpose::Collect {
                    let token = if settings.values["unauthenticated_loopback"] == "true" {
                        None
                    } else {
                        Some(
                            self.credentials
                                .get("token")
                                .ok_or(SourceFailure::Configuration)?
                                .clone(),
                        )
                    };
                    let decoder = C::prepare(&settings, &p)?;
                    let listener = TcpListener::bind(bind)
                        .await
                        .map_err(|_| SourceFailure::Unreachable)?;
                    self.queue = Arc::new(Mutex::new(Queue {
                        accepting: true,
                        last_token,
                        ..Default::default()
                    }));
                    let app = Arc::new(App::<C> {
                        decoder,
                        settings: settings.clone(),
                        selected: channels
                            .iter()
                            .map(|ch| (ch.address.clone(), ch.clone()))
                            .collect(),
                        policy: p.clone(),
                        token,
                        queue: self.queue.clone(),
                        _codec: std::marker::PhantomData,
                    });
                    let router = Router::new().fallback(any(receive::<C>)).with_state(app);
                    let (stop, rx) = tokio::sync::watch::channel(false);
                    self.stop = Some(stop);
                    let bounded = listener::Bounded::new(
                        listener,
                        p.connections,
                        p.accept_retry_ms,
                        rx.clone(),
                    );
                    self.server = Some(tokio::spawn(async move {
                        let mut rx = rx;
                        let _ = axum::serve(bounded, router)
                            .with_graceful_shutdown(async move {
                                let _ = rx.wait_for(|v| *v).await;
                            })
                            .await;
                    }));
                }
                self.selected = channels;
                self.settings = Some(settings);
                self.stopped = false;
                Ok(SourceResult::Opened {
                    link: LinkState::Up,
                })
            }
            SourceOperation::Browse { cursor, limit } => {
                if limit == 0 {
                    return Err(SourceFailure::Configuration);
                }
                let all = C::points(self.settings.as_ref().ok_or(SourceFailure::Disconnected)?)?;
                let start = cursor
                    .map(|s| s.parse::<usize>())
                    .transpose()
                    .map_err(config)?
                    .unwrap_or(0);
                if start > all.len() {
                    return Err(SourceFailure::Configuration);
                }
                let mut budget = ReplyBudget::new(
                    c,
                    SourceResult::Browsed {
                        channels: vec![],
                        names: vec![],
                        issues: vec![],
                        next: Some(all.len().to_string()),
                        complete: false,
                    },
                )?;
                let mut channels = vec![];
                for ch in all.iter().skip(start).take(limit) {
                    if !budget.admit(ch) {
                        if channels.is_empty() {
                            return Err(SourceFailure::Budget);
                        }
                        break;
                    }
                    channels.push(ch.clone());
                }
                let end = start + channels.len();
                Ok(SourceResult::Browsed {
                    channels,
                    names: vec![],
                    issues: vec![],
                    next: (end < all.len()).then(|| end.to_string()),
                    complete: true,
                })
            }
            SourceOperation::Read { limit } => {
                if limit == 0 {
                    return Err(SourceFailure::Configuration);
                }
                if self.server.as_ref().is_none_or(|h| h.is_finished()) {
                    return Err(SourceFailure::Disconnected);
                }
                let mut queue = self.queue.lock().map_err(config)?;
                if queue.offered_token.is_some() {
                    // The host reports a seal before the next Read; never confirm without one.
                    return Err(SourceFailure::Configuration);
                }
                let interval = self
                    .settings
                    .as_ref()
                    .map(|s| expected_interval(s, &p))
                    .unwrap_or(p.expected_interval_ms);
                let silent = !self.stopped
                    && interval > 0
                    && queue.pending.is_empty()
                    && !queue.silence_reported
                    && queue
                        .last_delivery
                        .is_some_and(|at| at.elapsed() > Duration::from_millis(interval));
                let mut budget = EventsBudget::new(c)?;
                let mut events = Vec::new();
                if queue.loss || silent {
                    let event = WireEvent::Loss {
                        cause: if silent {
                            kyubi_core::GapCause::Silence.code()
                        } else {
                            kyubi_core::GapCause::Disconnected.code()
                        },
                    };
                    if !budget.admit(&event) {
                        return Err(SourceFailure::Budget);
                    }
                    events.push(event);
                    queue.loss = false;
                    queue.silence_reported |= silent;
                }
                while events.len() < limit {
                    let Some(front) = queue.pending.front() else {
                        break;
                    };
                    let event = WireEvent::Reading {
                        selected: front.sample.channel.clone(),
                        sample: front.sample.clone(),
                    };
                    if !budget.admit(&event) {
                        if events.is_empty() {
                            return Err(SourceFailure::Budget);
                        }
                        break;
                    }
                    if let Some(entry) = queue.pending.pop_front() {
                        events.push(event);
                        queue.offered.push(entry);
                        queue.last_delivery = Some(Instant::now());
                        queue.silence_reported = false;
                    }
                }
                let batch = SourceResult::Events {
                    link: if queue.silence_reported {
                        LinkState::Down
                    } else {
                        LinkState::Up
                    },
                    finished: self.stopped
                        && events.is_empty()
                        && queue.pending.is_empty()
                        && queue.offered.is_empty(),
                    events,
                    issue: None,
                };
                if matches!(&batch, SourceResult::Events { events, .. } if events.is_empty()) {
                    return Ok(batch);
                }
                let token = queue
                    .last_token
                    .checked_add(1)
                    .ok_or(SourceFailure::Budget)?;
                queue.last_token = token;
                queue.offered_token = Some(token);
                Ok(SourceResult::Positioned {
                    batch: Box::new(batch),
                    token: token.to_string(),
                })
            }
            SourceOperation::SealedThrough { token } => {
                let mut queue = self.queue.lock().map_err(config)?;
                if queue.offered_token.map(|t| t.to_string()).as_ref() != Some(&token) {
                    return Err(SourceFailure::Configuration);
                }
                queue.offered_token = None;
                queue.sealed();
                Ok(SourceResult::SealedThrough {})
            }
            SourceOperation::StopIntake {} => {
                self.stopped = true;
                if let Ok(mut q) = self.queue.lock() {
                    q.accepting = false;
                }
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Close {} => {
                self.close().await;
                Ok(SourceResult::Closed {})
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}
#[async_trait]
impl<C: Codec> Backend for Native<C> {
    fn wire_version(&self) -> u32 {
        CREDENTIAL_SOURCE_VERSION
    }
    fn peer_versions(&self) -> Vec<PeerVersion> {
        C::documents()
            .compatibility()
            .map(|v| v.unannounced())
            .unwrap_or_default()
    }
    fn open_credentials(&mut self, values: CredentialValues) -> Result<(), SourceFailure> {
        if values.keys().any(|k| k != "token") {
            return Err(SourceFailure::Configuration);
        }
        self.credentials = values;
        Ok(())
    }
    async fn handle(&mut self, op: SourceOperation, c: RequestContext) -> SourceResult {
        self.dispatch(op, c)
            .await
            .unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.close().await;
        Ok(())
    }
}
/// Serve the existing source-v4 process exchange with the injected codec.
pub async fn serve<C: Codec>(args: &[String]) -> Result<(), String> {
    let limits = kyubi_source_process::server::arguments(args)?;
    kyubi_source_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::<C>::default(),
        limits,
    )
    .await
    .map_err(|e| e.to_string())
}

/// Copied-template fixture composition; no alternate installation or WAL exercise.
#[cfg(feature = "test-support")]
#[path = "../tests/installed.rs"]
pub mod installed_fixture;
