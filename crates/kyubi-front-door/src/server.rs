//! Axum routes over capability ports; bounded socket, parser, body, call and reply lifetimes.
use crate::{
    audit, encryption,
    identity::Identities,
    limiter::{Clock, Limiter, Monotonic},
    rights,
    settings::{Settings, StartError},
    wire::Reply,
};
use axum::{
    Router,
    body::to_bytes,
    extract::{Request, State},
    http::{Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::any,
};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use kyubi_credentials::CredentialProvider;
use kyubi_engine_api::*;
use std::{future::Future, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::Semaphore, task::JoinSet};
/// Composition supplies each capability independently; absent groups stay unavailable.
#[derive(Clone)]
pub struct Engine {
    /// Human-authorized enrolment administration, never granted by a box certificate.
    pub link_admin: Option<Arc<dyn kyubi_engine_api::link::Administer>>,
    /// Optional central enrolment/import capability; independent of human capability grants.
    pub link: Option<Arc<dyn kyubi_engine_api::link::Link>>,
    /// Read-only observations.
    pub look: Arc<dyn Look>,
    /// Immediate bounded engine-owned audit handoff.
    pub audit: Arc<dyn AuditSink>,
    /// Engine-owned progress, if installed.
    pub jobs: Option<Arc<dyn Jobs>>,
    /// Runtime lifecycle changes.
    pub run: Option<Arc<dyn Run>>,
    /// Reviewed local preparation.
    pub setup: Option<Arc<dyn SetUp>>,
    /// Reviewed context proposals.
    pub context: Option<Arc<dyn Context>>,
    /// Existing command safety boundary; never a driver.
    pub act: Option<Arc<dyn Act>>,
    /// Reviewed movement/verification.
    pub move_data: Option<Arc<dyn MoveData>>,
    /// Reviewed schema changes (`/v1/schemas/*`), under the context group's rights.
    pub schemas: Option<Arc<dyn kyubi_engine_api::Schemas>>,
    /// Choosing Ask's provider (`/v1/ask/setup/*`), under the set-up group's rights.
    pub ask_setup: Option<Arc<dyn kyubi_engine_api::AskSetup>>,
    /// Bounded text uploads (`/v1/uploads`), kept for the document store; under the context
    /// group's rights.
    pub ask_uploads: Option<Arc<dyn kyubi_engine_api::AskUploads>>,
    /// Drafting a schema from a sentence (`/v1/schemas/ask/*`); a draft is never kept by itself.
    pub ask_schemas: Option<Arc<dyn kyubi_engine_api::AskSchemas>>,
    /// Drafting a set-up field's value from a sentence (`/v1/set-up/ask/*`); only shown.
    pub ask_field: Option<Arc<dyn kyubi_engine_api::AskField>>,
    /// Reviewed rule changes (`/v1/rules/*`), under the context group's rights.
    pub rules: Option<Arc<dyn kyubi_engine_api::Rules>>,
    /// Reviewed learning changes (`/v1/learning/*`): train, approve, refuse.
    pub learning: Option<Arc<dyn kyubi_engine_api::Learning>>,
    /// Writes asked for, approved or refused (`/v1/writes/*`), under the act group's rights.
    pub writes: Option<Arc<dyn kyubi_engine_api::Writes>>,
    /// Drafting rules from a sentence (Ask); a draft never runs.
    pub ask: Option<Arc<dyn AskRules>>,
    /// Questions over the read sides as one read-only query (`/v1/data/*`), under the look
    /// group's read rights.
    pub data: Option<Arc<dyn kyubi_engine_api::DataQuery>>,
    /// Drafting such a query from a sentence (`/v1/data/ask/*`); a draft is only shown.
    pub ask_data: Option<Arc<dyn kyubi_engine_api::AskData>>,
    /// The one document upload flow (`/v1/documents/upload`), under the context group's rights.
    pub uploads: Option<Arc<dyn kyubi_engine_api::Uploads>>,
}
pub(crate) struct Shared {
    pub(crate) settings: Settings,
    pub(crate) engine: Engine,
    pub(crate) identities: Identities,
    pub(crate) limiter: Limiter,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) calls: Arc<Semaphore>,
    pub(crate) people: Vec<Arc<Semaphore>>,
    pub(crate) connections: Arc<Semaphore>,
    io_tasks: Arc<std::sync::atomic::AtomicUsize>,
    active_connections: Arc<std::sync::atomic::AtomicUsize>,
    /// The first-run wizard and the sessions it and sign-in hand out, when supplied.
    pub(crate) first_run: Option<Arc<crate::first_run::Door>>,
    /// The person slot sessions share.
    pub(crate) session_slot: usize,
    /// The limiter slot the first-run and sign-in routes share.
    pub(crate) first_run_slot: usize,
}
/// Ephemeral admission observations only; no engine work is retained in the door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    /// Fixed configured person slots.
    pub caller_slots: usize,
    pub calls: usize,
    /// Active connections, including parser/TLS work.
    pub connections: usize,
    /// Retained I/O task entries, including completed entries awaiting reaping.
    pub io_tasks: usize,
}
/// Authenticated routing can be embedded or tested without opening a socket.
#[derive(Clone)]
pub struct Application {
    shared: Arc<Shared>,
}
impl Application {
    /// Capture settings and credential hashes. No engine call or socket is opened.
    pub fn new(
        settings: Settings,
        engine: Engine,
        provider: &dyn CredentialProvider,
    ) -> Result<Self, StartError> {
        Self::with_clock(settings, engine, provider, Arc::new(Monotonic::new()))
    }
    /// Same boundary with an injected monotonic limiter clock.
    pub fn with_clock(
        settings: Settings,
        engine: Engine,
        provider: &dyn CredentialProvider,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, StartError> {
        settings.validate()?;
        let identities = Identities::capture(&settings, provider)?;
        if identities.slots() > 1 && settings.limits.per_caller == settings.limits.in_flight {
            return Err(StartError::Settings);
        }
        // Two slots more than the configured people: one shared by sessions, one by the
        // first-run and sign-in routes.
        let session_slot = identities.slots();
        let first_run_slot = session_slot + 1;
        let people = (0..first_run_slot + 1)
            .map(|_| Arc::new(Semaphore::new(settings.limits.per_caller.get())))
            .collect();
        let limiter = Limiter::new(
            first_run_slot + 1,
            settings.limits.calls_per_window,
            settings.limits.window_ms,
            clock.now_ms(),
        );
        let calls = Arc::new(Semaphore::new(settings.limits.in_flight.get()));
        let connections = Arc::new(Semaphore::new(settings.limits.connections.get()));
        Ok(Self {
            shared: Arc::new(Shared {
                settings,
                engine,
                identities,
                limiter,
                clock,
                calls,
                people,
                connections,
                io_tasks: Default::default(),
                active_connections: Default::default(),
                first_run: None,
                session_slot,
                first_run_slot,
            }),
        })
    }
    /// Open the first-run wizard and password sign-in (when the settings name `admin_role`).
    #[must_use]
    pub fn with_first_run(
        mut self,
        first_run: Arc<kyubi_security::first_run::FirstRun>,
        people: Arc<dyn kyubi_security::people::port::PeoplePort>,
    ) -> Self {
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            shared.first_run = Some(Arc::new(crate::first_run::Door::new(first_run, people)));
        }
        self
    }
    /// The same routed checks used by the live server; the guarded listener is the public entrance.
    pub(crate) fn router(&self) -> Router {
        Router::new()
            .fallback(any(handle))
            .with_state(self.shared.clone())
    }
    /// Counts stay bounded by captured settings; no token or audit entry is exposed.
    pub fn usage(&self) -> Usage {
        Usage {
            caller_slots: self.shared.identities.slots(),
            calls: self.shared.settings.limits.in_flight.get()
                - self.shared.calls.available_permits(),
            connections: self
                .shared
                .active_connections
                .load(std::sync::atomic::Ordering::Relaxed),
            io_tasks: self
                .shared
                .io_tasks
                .load(std::sync::atomic::Ordering::Relaxed),
        }
    }
}
/// Listener ownership is separate from engine ownership. Dropping it aborts only door I/O.
/// The first run and the people store, as the front door is given them.
pub type FirstRunPorts = (
    Arc<kyubi_security::first_run::FirstRun>,
    Arc<dyn kyubi_security::people::port::PeoplePort>,
);

pub struct Server {
    application: Application,
    listener: TcpListener,
    tls: Option<tokio_rustls::TlsAcceptor>,
}
impl Server {
    /// Validate security and load TLS before binding. Remote plaintext/login bypasses fail here.
    ///
    /// # Errors
    /// Returns configuration, credential, TLS, task or listener failures with their causes.
    pub async fn bind(
        settings: Settings,
        engine: Engine,
        provider: Arc<dyn CredentialProvider>,
    ) -> Result<Self, StartError> {
        Self::bind_with(settings, engine, provider, None).await
    }
    /// The same, with the first-run wizard and password sign-in when `first_run` is given.
    ///
    /// # Errors
    /// As [`Server::bind`].
    pub async fn bind_with(
        settings: Settings,
        engine: Engine,
        provider: Arc<dyn CredentialProvider>,
        first_run: Option<FirstRunPorts>,
    ) -> Result<Self, StartError> {
        settings.validate()?;
        if engine.link.is_some() && settings.tls.as_ref().is_none_or(|t| t.client_ca.is_none()) {
            return Err(StartError::LinkEncryption);
        }
        let mut application = Application::new(settings.clone(), engine, provider.as_ref())?;
        if let Some((first_run, people)) = first_run {
            application = application.with_first_run(first_run, people);
        }
        let captured = settings.clone();
        let tls =
            tokio::task::spawn_blocking(move || encryption::capture(&captured, provider.as_ref()))
                .await??;
        let listener = TcpListener::bind(settings.bind)
            .await
            .map_err(StartError::Listener)?;
        Ok(Self {
            application,
            listener,
            tls,
        })
    }
    /// Clone an admission monitor, without an engine control or transport bypass.
    pub fn monitor(&self) -> Application {
        self.application.clone()
    }
    /// Actual listener address, including a kernel-selected test port.
    pub fn local_addr(&self) -> Result<SocketAddr, StartError> {
        self.listener.local_addr().map_err(StartError::Listener)
    }
    /// Serve one-request connections with bounded admission and total lifetime.
    /// Engine jobs survive shutdown/cancellation; no engine shutdown port is held.
    pub async fn serve(self, shutdown: impl Future<Output = ()> + Send) -> Result<(), StartError> {
        let mut shutdown = std::pin::pin!(shutdown);
        let mut tasks = JoinSet::new();
        loop {
            let permit = tokio::select! {biased;()=&mut shutdown=>break,_ = tasks.join_next(),if !tasks.is_empty()=>continue,p=self.application.shared.connections.clone().acquire_owned()=>p?};
            let socket = tokio::select! {biased;()=&mut shutdown=>break,_ = tasks.join_next(),if !tasks.is_empty()=>continue,result=self.listener.accept()=>result.map_err(StartError::Listener)?.0};
            let shared = self.application.shared.clone();
            let router = self.application.router();
            let address = socket
                .peer_addr()
                .map(|a| a.ip().to_string())
                .unwrap_or_default();
            let router = router.layer(axum::Extension(crate::first_run::PeerAddr(address)));
            let tls = self.tls.clone();
            shared
                .io_tasks
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let retained = Retained(shared.io_tasks.clone());
            shared
                .active_connections
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let active = Active {
                _permit: permit,
                count: shared.active_connections.clone(),
            };
            tasks.spawn(async move {
                let _active = active;
                let lifetime =
                    Duration::from_millis(shared.settings.limits.connection_timeout_ms.get());
                let work = async {
                    if let Some(tls) = tls {
                        match tokio::time::timeout(
                            Duration::from_millis(shared.settings.limits.tls_handshake_ms.get()),
                            tls.accept(socket),
                        )
                        .await
                        {
                            Ok(Ok(stream)) => {
                                let peer = kyubi_engine_api::link::Peer {
                                    certificate: stream
                                        .get_ref()
                                        .1
                                        .peer_certificates()
                                        .and_then(|certs| certs.first())
                                        .map(|c| kyubi_security::fingerprint(c.as_ref())),
                                };
                                connection(
                                    stream,
                                    router.layer(axum::Extension(peer)),
                                    shared.clone(),
                                )
                                .await;
                            }
                            _ => {
                                let _ = audit::submit(
                                    shared.engine.audit.as_ref(),
                                    &Caller::anonymous(),
                                    None,
                                    Phase::Transport,
                                    AuditDecision::Refused {
                                        error: Error::InvalidRequest,
                                    },
                                );
                            }
                        }
                    } else {
                        connection(socket, router, shared.clone()).await;
                    }
                };
                if tokio::time::timeout(lifetime, work).await.is_err() {
                    let _ = audit::submit(
                        shared.engine.audit.as_ref(),
                        &Caller::anonymous(),
                        None,
                        Phase::Transport,
                        AuditDecision::Refused {
                            error: Error::Timeout,
                        },
                    );
                }
                retained
            });
        }
        tasks.abort_all();
        let _ = tokio::time::timeout(
            Duration::from_millis(self.application.shared.settings.limits.shutdown_ms.get()),
            async { while tasks.join_next().await.is_some() {} },
        )
        .await;
        Ok(())
    }
}
struct Active {
    _permit: tokio::sync::OwnedSemaphorePermit,
    count: Arc<std::sync::atomic::AtomicUsize>,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.count
            .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}
struct Retained(Arc<std::sync::atomic::AtomicUsize>);
impl Drop for Retained {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}
async fn connection<S>(socket: S, router: Router, shared: Arc<Shared>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let result = hyper::server::conn::http1::Builder::new()
        .keep_alive(false)
        .max_buf_size(shared.settings.limits.header_bytes.get())
        .max_headers(shared.settings.limits.header_count.get())
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_millis(
            shared.settings.limits.call_timeout_ms.get(),
        ))
        .serve_connection(TokioIo::new(socket), TowerToHyperService::new(router))
        .await;
    if let Err(failure) = result {
        let _ = audit::submit(
            shared.engine.audit.as_ref(),
            &Caller::anonymous(),
            None,
            Phase::Transport,
            AuditDecision::Refused {
                error: if failure.is_timeout() {
                    Error::Timeout
                } else {
                    Error::InvalidRequest
                },
            },
        );
    }
}
/// The one document upload route; its bodies may be up to `upload_bytes`.
const UPLOAD: &str = "/v1/documents/upload";
fn body_limit(settings: &Settings, path: &str) -> usize {
    if path == UPLOAD {
        settings.limits.upload_bytes.get()
    } else {
        settings.limits.body_bytes.get()
    }
}
fn route(path: &str, method: &Method) -> Result<(Group, Phase), Error> {
    if path.contains('%') || path.contains('\\') || path.split('/').any(|s| matches!(s, "." | ".."))
    {
        return Err(Error::InvalidRequest);
    }
    if (path == "/health" || path == "/v1/look")
        && (method == Method::GET || method == Method::POST)
    {
        return Ok((Group::Look, Phase::Read));
    }
    if path == "/v1/jobs/progress" && method == Method::POST {
        return Ok((Group::Look, Phase::Read));
    }
    if path == "/v1/link/admin" && method == Method::POST {
        return Ok((Group::SetUp, Phase::Apply));
    }
    // Ask drafts a proposal (context); keeping it for approval changes nothing that runs.
    // Choosing Ask's provider is set-up; an upload is part of the site's documents (context).
    match (path, method) {
        ("/v1/ask/setup/review", &Method::POST) => return Ok((Group::SetUp, Phase::Review)),
        ("/v1/ask/setup/apply", &Method::POST) => return Ok((Group::SetUp, Phase::Apply)),
        ("/v1/uploads", &Method::POST) => return Ok((Group::Context, Phase::Apply)),
        ("/v1/ask/start" | "/v1/ask/draft", &Method::POST) => {
            return Ok((Group::Context, Phase::Review));
        }
        ("/v1/ask/keep", &Method::POST) => return Ok((Group::Context, Phase::Apply)),
        (UPLOAD, &Method::POST) => return Ok((Group::Context, Phase::Apply)),
        ("/v1/schemas/ask/start" | "/v1/schemas/ask/draft", &Method::POST) => {
            return Ok((Group::Context, Phase::Review));
        }
        (
            "/v1/set-up/ask/start" | "/v1/set-up/ask/site" | "/v1/set-up/ask/draft",
            &Method::POST,
        ) => {
            return Ok((Group::SetUp, Phase::Review));
        }
        // Asking the data reads the read sides with the caller's own rights; nothing changes.
        (
            "/v1/data/views" | "/v1/data/run" | "/v1/data/answer" | "/v1/data/ask/start"
            | "/v1/data/ask/draft",
            &Method::POST,
        ) => return Ok((Group::Look, Phase::Read)),
        _ => {}
    }
    let parts: Vec<_> = path.split('/').collect();
    if parts.len() != 4 || parts[1] != "v1" || method != Method::POST {
        return Err(Error::NotFound);
    }
    let group = match parts[2] {
        "run" => Group::Run,
        "set-up" => Group::SetUp,
        // Rules, schemas and learning are part of the site's model: the context group's rights.
        "context" | "rules" | "schemas" | "learning" => Group::Context,
        // Asking for and approving writes is acting on the plant: the act group's rights.
        "act" | "writes" => Group::Act,
        "move-data" => Group::MoveData,
        _ => return Err(Error::NotFound),
    };
    let phase = match parts[3] {
        "review" => Phase::Review,
        "apply" => Phase::Apply,
        "inspect"
            if matches!(group, Group::SetUp | Group::Context)
                && !matches!(parts[2], "rules" | "schemas" | "learning") =>
        {
            Phase::Read
        }
        _ => return Err(Error::NotFound),
    };
    Ok((group, phase))
}
async fn handle(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    if request.method() == Method::GET
        && request.uri().query().is_none()
        && crate::web::is_app(request.uri().path())
    {
        return crate::web::serve(request.uri().path());
    }
    if request.uri().path() == "/v1/link" {
        return handle_link(shared, request).await;
    }
    if crate::first_run::is_route(request.uri().path()) {
        return crate::first_run::handle(shared, request).await;
    }
    let mut caller = Caller::anonymous();
    let mut group = None;
    let mut phase = Phase::Transport;
    let result = crate::deadline::limit(shared.settings.limits.call_timeout_ms, async {
        // A configured token, else a session from the first-run wizard or sign-in.
        let identity = match shared.identities.caller(request.headers()) {
            Err(Error::Unauthorized) => shared
                .first_run
                .as_ref()
                .and_then(|door| door.caller(request.headers(), shared.clock.now_ms()))
                .map(|caller| (caller, shared.session_slot))
                .ok_or(Error::Unauthorized)?,
            other => other?,
        };
        caller = identity.0;
        if request.uri().query().is_some() {
            return Err(Error::InvalidRequest);
        }
        shared.limiter.admit(identity.1, shared.clock.now_ms())?;
        let selected = route(request.uri().path(), request.method())?;
        group = Some(selected.0);
        phase = selected.1;
        rights::check(&shared.settings.roles, &caller, selected.0)?;

        let _person = shared
            .people
            .get(identity.1)
            .ok_or(Error::Unauthorized)?
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::TryLater)?;
        let _permit = shared
            .calls
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::TryLater)?;
        if request
            .headers()
            .iter()
            .any(|(_, v)| v.as_bytes().iter().any(|b| matches!(b, b'\r' | b'\n')))
        {
            return Err(Error::InvalidRequest);
        }
        if request
            .headers()
            .get(header::CONTENT_LENGTH)
            .is_some_and(|v| {
                v.to_str()
                    .ok()
                    .and_then(|v| v.parse::<usize>().ok())
                    .is_none_or(|n| n > body_limit(&shared.settings, request.uri().path()))
            })
        {
            return Err(Error::Budget);
        }
        let reply = dispatch(&shared, &caller, selected, request).await?;
        if let Reply::Resources(page) = &reply
            && page.items.len() > shared.settings.limits.page_items.get()
        {
            return Err(Error::Budget);
        }
        kyubi_process::encode_bounded(&reply, shared.settings.limits.reply_bytes.get())
            .map_err(|_| Error::Budget)
    })
    .await
    .and_then(|value| value);
    match result {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            bytes,
        )
            .into_response(),
        Err(error) => {
            let error = audit::submit(
                shared.engine.audit.as_ref(),
                &caller,
                group,
                phase,
                AuditDecision::Refused { error },
            )
            .err()
            .unwrap_or(error);
            refusal(error)
        }
    }
}
#[derive(Debug, thiserror::Error)]
enum LinkFailure {
    #[error("Link admission refused: {0}")]
    Api(#[from] Error),
    #[error("Link concurrency admission refused: {0}")]
    Admission(#[from] tokio::sync::TryAcquireError),
    #[error("Link body admission failed: {0}")]
    Body(#[from] axum::Error),
    #[error("Link representation failed: {0}")]
    Document(#[from] serde_json::Error),
}
impl LinkFailure {
    fn category(&self) -> Error {
        match self {
            Self::Api(e) => *e,
            Self::Admission(_) => Error::TryLater,
            Self::Body(_) => Error::Budget,
            Self::Document(_) => Error::InvalidRequest,
        }
    }
}
async fn handle_link(shared: Arc<Shared>, request: Request) -> Response {
    let result = crate::deadline::limit(shared.settings.limits.call_timeout_ms, async {
        let _permit = shared.calls.clone().try_acquire_owned()?;
        if request.method() != Method::POST || request.uri().query().is_some() {
            return Err(LinkFailure::Api(Error::InvalidRequest));
        }
        let peer = request
            .extensions()
            .get::<kyubi_engine_api::link::Peer>()
            .cloned()
            .ok_or(Error::Unauthorized)?;
        let bytes = to_bytes(request.into_body(), shared.settings.limits.body_bytes.get()).await?;
        let reply = shared
            .engine
            .link
            .as_ref()
            .ok_or(Error::Unsupported)?
            .exchange(peer, serde_json::from_slice(&bytes)?)
            .await?;
        Ok(kyubi_process::encode_bounded(
            &reply,
            shared.settings.limits.reply_bytes.get(),
        )?)
    })
    .await;
    let result = match result {
        Ok(value) => value,
        Err(error) => Err(LinkFailure::Api(error)),
    };
    match result {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            bytes,
        )
            .into_response(),
        Err(failure) => {
            // Only a fixed category crosses the security boundary. The typed causal chain
            // remains in `failure` until that boundary, never a request body or private key.
            let error = failure.category();
            let error = audit::submit(
                shared.engine.audit.as_ref(),
                &Caller::anonymous(),
                None,
                Phase::Transport,
                AuditDecision::Refused { error },
            )
            .err()
            .unwrap_or(error);
            refusal(error)
        }
    }
}
fn refusal(error: Error) -> Response {
    let status = match error {
        Error::Unauthorized => StatusCode::UNAUTHORIZED,
        Error::Forbidden => StatusCode::FORBIDDEN,
        Error::TryLater => StatusCode::TOO_MANY_REQUESTS,
        Error::Budget => StatusCode::PAYLOAD_TOO_LARGE,
        Error::Timeout => StatusCode::GATEWAY_TIMEOUT,
        Error::NotFound => StatusCode::NOT_FOUND,
        Error::Unsupported => StatusCode::NOT_IMPLEMENTED,
        Error::UnknownReview | Error::Conflict | Error::ApprovalRequired | Error::Expired => {
            StatusCode::CONFLICT
        }
        Error::Unavailable | Error::AuditUnavailable => StatusCode::SERVICE_UNAVAILABLE,
        Error::InvalidRequest => StatusCode::BAD_REQUEST,
        Error::Refused(reason) => {
            // Said to the person and to the log alike: the code and its sentence.
            tracing::warn!(code = ?reason, "a change was refused: {reason}");
            StatusCode::BAD_REQUEST
        }
    };
    (status, axum::Json(crate::wire::error_value(error))).into_response()
}
fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(bytes).map_err(|_| Error::InvalidRequest)
}
async fn dispatch(
    shared: &Shared,
    caller: &Caller,
    (group, phase): (Group, Phase),
    request: Request,
) -> Result<Reply, Error> {
    let path = request.uri().path().to_owned();
    let method = request.method().clone();
    let bytes = to_bytes(request.into_body(), body_limit(&shared.settings, &path))
        .await
        .map_err(|_| Error::Budget)?;
    let budget = ReadBudget {
        calls: shared.settings.limits.per_caller,
        items: shared.settings.limits.page_items,
        bytes: shared.settings.limits.reply_bytes,
    };
    if path == UPLOAD {
        return shared
            .engine
            .uploads
            .as_ref()
            .ok_or(Error::Unsupported)?
            .upload(caller, decode(&bytes)?)
            .await
            .map(Reply::Uploaded);
    }
    if path == "/v1/link/admin" {
        return shared
            .engine
            .link_admin
            .as_ref()
            .ok_or(Error::Unsupported)?
            .administer(caller, decode(&bytes)?)
            .await
            .map(Reply::LinkAdmin);
    }
    if let Some(step) = path.strip_prefix("/v1/data/ask/") {
        let ask = shared.engine.ask_data.as_ref().ok_or(Error::Unsupported)?;
        return match step {
            "start" => ask.start(caller, decode(&bytes)?).await.map(Reply::Job),
            "draft" => ask
                .draft(caller, &decode(&bytes)?)
                .await
                .map(|d| Reply::SchemaDraft(Box::new(d))),
            _ => Err(Error::NotFound),
        };
    }
    if let Some(step) = path.strip_prefix("/v1/data/") {
        let data = shared.engine.data.as_ref().ok_or(Error::Unsupported)?;
        return match step {
            "views" => data
                .views(caller)
                .await
                .map(|v| Reply::DataViews(Box::new(v))),
            "run" => data
                .run(caller, decode(&bytes)?, budget)
                .await
                .map(Reply::Job),
            "answer" => data
                .answer(caller, &decode(&bytes)?)
                .await
                .map(|a| Reply::DataAnswer(Box::new(a))),
            _ => Err(Error::NotFound),
        };
    }
    if let Some(step) = path.strip_prefix("/v1/set-up/ask/") {
        let ask = shared.engine.ask_field.as_ref().ok_or(Error::Unsupported)?;
        return match step {
            "site" => ask
                .start_site(caller, decode(&bytes)?)
                .await
                .map(Reply::Job),
            "start" => ask.start(caller, decode(&bytes)?).await.map(Reply::Job),
            "draft" => ask
                .draft(caller, &decode(&bytes)?)
                .await
                .map(|d| Reply::SchemaDraft(Box::new(d))),
            _ => Err(Error::NotFound),
        };
    }
    if let Some(step) = path.strip_prefix("/v1/schemas/ask/") {
        let ask = shared
            .engine
            .ask_schemas
            .as_ref()
            .ok_or(Error::Unsupported)?;
        return match step {
            "start" => ask.start(caller, decode(&bytes)?).await.map(Reply::Job),
            "draft" => ask
                .draft(caller, &decode(&bytes)?)
                .await
                .map(|d| Reply::SchemaDraft(Box::new(d))),
            _ => Err(Error::NotFound),
        };
    }
    if !path.starts_with("/v1/ask/setup/")
        && let Some(step) = path.strip_prefix("/v1/ask/")
    {
        let ask = shared.engine.ask.as_ref().ok_or(Error::Unsupported)?;
        return match step {
            "start" => ask.start(caller, decode(&bytes)?).await.map(Reply::Job),
            "draft" => ask
                .draft(caller, &decode(&bytes)?)
                .await
                .map(|d| Reply::Draft(Box::new(d))),
            "keep" => ask
                .keep(caller, &decode(&bytes)?)
                .await
                .map(|d| Reply::Draft(Box::new(d))),
            _ => Err(Error::NotFound),
        };
    }
    if path == "/v1/jobs/progress" {
        let job: JobHandle = decode(&bytes)?;
        return shared
            .engine
            .jobs
            .as_ref()
            .ok_or(Error::Unsupported)?
            .progress(caller, &job)
            .await
            .map(Reply::Progress);
    }
    if group == Group::Look {
        let query = if method == Method::GET {
            if !bytes.is_empty() {
                return Err(Error::InvalidRequest);
            }
            if path == "/health" {
                LookQuery::Health {}
            } else {
                LookQuery::Status {}
            }
        } else {
            decode(&bytes)?
        };
        if query.limit().is_some_and(|limit| limit > budget.items) {
            return Err(Error::Budget);
        }
        // Who is asking is the door's own knowledge, never an engine question.
        if matches!(query, LookQuery::Viewer {}) {
            let roles: Vec<String> = shared
                .settings
                .roles
                .keys()
                .take(budget.items.get())
                .map(|r| r.as_str().to_owned())
                .collect();
            return Ok(Reply::Look(Box::new(LookReply::Viewer(ViewerView {
                person: caller.person.as_ref().map(|p| p.as_str().to_owned()),
                role: caller.role.as_ref().map(|r| r.as_str().to_owned()),
                roles,
            }))));
        }
        let reply = if matches!(query, LookQuery::Health {}) {
            crate::health::read(shared.engine.look.as_ref(), caller, budget).await?
        } else {
            shared
                .engine
                .look
                .look(caller, query.clone(), budget)
                .await?
        };
        if !reply.answers(&query) {
            return Err(Error::Unavailable);
        }
        validate_reply(&reply, budget)?;
        return Ok(Reply::Look(Box::new(reply)));
    }
    if phase == Phase::Read {
        return match group {
            Group::SetUp => shared
                .engine
                .setup
                .as_ref()
                .ok_or(Error::Unsupported)?
                .inspect(caller, decode(&bytes)?, budget)
                .await
                .map(Reply::Resources),
            Group::Context => shared
                .engine
                .context
                .as_ref()
                .ok_or(Error::Unsupported)?
                .inspect(caller, decode(&bytes)?, budget)
                .await
                .map(Reply::Resources),
            _ => Err(Error::Unsupported),
        };
    }
    // A successful handoff is required before submitting a change. Engine apply
    // remains responsible for sealing intent and atomically checking the review.
    audit::submit(
        shared.engine.audit.as_ref(),
        caller,
        Some(group),
        phase,
        AuditDecision::ChangeRequested,
    )?;
    macro_rules! change {
        ($port:expr,$input:expr) => {{
            let port = $port.as_ref().ok_or(Error::Unsupported)?;
            if phase == Phase::Apply {
                port.apply(caller, decode::<Apply>(&bytes)?)
                    .await
                    .map(Reply::Job)
            } else {
                port.review(caller, $input).await.map(Reply::Review)
            }
        }};
    }
    if path == "/v1/uploads" {
        return shared
            .engine
            .ask_uploads
            .as_ref()
            .ok_or(Error::Unsupported)?
            .upload(caller, decode(&bytes)?)
            .await
            .map(Reply::Upload);
    }
    if path.starts_with("/v1/ask/setup/") {
        return change!(
            shared.engine.ask_setup,
            decode::<kyubi_engine_api::AskSetupChange>(&bytes)?
        );
    }
    if path.starts_with("/v1/schemas/") {
        return change!(
            shared.engine.schemas,
            decode::<kyubi_engine_api::SchemaChangeRequest>(&bytes)?
        );
    }
    if path.starts_with("/v1/learning/") {
        return change!(
            shared.engine.learning,
            decode::<kyubi_engine_api::LearningChangeRequest>(&bytes)?
        );
    }
    if path.starts_with("/v1/writes/") {
        return change!(
            shared.engine.writes,
            decode::<kyubi_engine_api::WriteChangeRequest>(&bytes)?
        );
    }
    if path.starts_with("/v1/rules/") {
        return change!(
            shared.engine.rules,
            decode::<kyubi_engine_api::RuleChangeRequest>(&bytes)?
        );
    }
    match group {
        Group::Run => change!(shared.engine.run, decode::<RunChange>(&bytes)?),
        Group::SetUp => change!(shared.engine.setup, decode::<SetupChange>(&bytes)?),
        Group::Context => change!(shared.engine.context, decode::<ContextChange>(&bytes)?),
        Group::MoveData => change!(shared.engine.move_data, decode::<MoveChange>(&bytes)?),
        Group::Act => change!(shared.engine.act, command(caller, &bytes)?),
        Group::Look => Err(Error::Unsupported),
    }
}
fn validate_reply(reply: &LookReply, budget: ReadBudget) -> Result<(), Error> {
    if let LookReply::Status(snapshot) = reply
        && [
            snapshot.values_rate.as_ref(),
            snapshot.payload_rate.as_ref(),
        ]
        .into_iter()
        .flatten()
        .any(|r| !r.per_second.is_finite())
    {
        return Err(Error::Unavailable);
    }

    if reply.items() > budget.items.get() {
        return Err(Error::Budget);
    }
    Ok(())
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandWire {
    id: String,
    device: String,
    adapter: String,
    address: String,
    value: i16,
    issued_at_ms: i64,
    expires_at_ms: i64,
    reason: String,
    policy: Digest,
}
fn command(
    caller: &Caller,
    bytes: &[u8],
) -> Result<kyubi_command_contract::command::CommandRequest, Error> {
    use kyubi_command_contract::command::{CommandContext, CommandId, CommandRequest};
    use kyubi_core::{
        ActorId, ChannelAddress, DeviceId, PayloadEncoding, SourceChannel, TimestampMs,
    };
    let v: CommandWire = decode(bytes)?;
    let person = caller.person.as_ref().ok_or(Error::Unauthorized)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .ok_or(Error::Unavailable)?;
    CommandRequest::new(
        CommandId::new(v.id).map_err(|_| Error::InvalidRequest)?,
        SourceChannel {
            device: DeviceId::new(v.device).map_err(|_| Error::InvalidRequest)?,
            adapter: v.adapter,
            address: ChannelAddress::new(v.address).map_err(|_| Error::InvalidRequest)?,
            encoding: PayloadEncoding::I16Be,
        },
        i64::from(v.value),
        CommandContext {
            by: ActorId::new(person.as_str()).map_err(|_| Error::InvalidRequest)?,
            issued_at: TimestampMs::new(v.issued_at_ms),
            received_at: TimestampMs::new(now),
            expires_at: TimestampMs::new(v.expires_at_ms),
            reason: v.reason,
            policy: v.policy.0,
        },
    )
    .map_err(|_| Error::InvalidRequest)
}

#[cfg(test)]
mod rule_routes {
    use super::*;

    #[test]
    fn rule_changes_take_the_context_groups_rights_and_have_no_inspect() {
        for (path, phase) in [
            ("/v1/rules/review", Phase::Review),
            ("/v1/rules/apply", Phase::Apply),
        ] {
            assert_eq!(route(path, &Method::POST), Ok((Group::Context, phase)));
            assert_eq!(route(path, &Method::GET), Err(Error::NotFound));
        }
        for refused in [
            "/v1/rules/inspect",
            "/v1/rules/run",
            "/v1/rules/../context/apply",
            "/v1/rules/review/x",
        ] {
            assert!(route(refused, &Method::POST).is_err(), "{refused}");
        }
    }
}

#[cfg(test)]
mod schema_routes {
    use super::*;

    #[test]
    fn schema_changes_take_the_context_groups_rights_and_have_no_inspect() {
        for (path, phase) in [
            ("/v1/schemas/review", Phase::Review),
            ("/v1/schemas/apply", Phase::Apply),
        ] {
            assert_eq!(route(path, &Method::POST), Ok((Group::Context, phase)));
            assert_eq!(route(path, &Method::GET), Err(Error::NotFound));
        }
        for refused in [
            "/v1/schemas/inspect",
            "/v1/schemas/../context/apply",
            "/v1/schemas/review/x",
            "/v1/schemas/ask/keep",
        ] {
            assert!(route(refused, &Method::POST).is_err(), "{refused}");
        }
        for step in ["/v1/schemas/ask/start", "/v1/schemas/ask/draft"] {
            assert_eq!(
                route(step, &Method::POST),
                Ok((Group::Context, Phase::Review))
            );
        }
        // A drafted set-up value is only shown: drafting is a review, never an apply.
        for step in [
            "/v1/set-up/ask/start",
            "/v1/set-up/ask/site",
            "/v1/set-up/ask/draft",
        ] {
            assert_eq!(
                route(step, &Method::POST),
                Ok((Group::SetUp, Phase::Review))
            );
        }
        assert!(route("/v1/set-up/ask/keep", &Method::POST).is_err());
    }

    #[test]
    fn packages_are_installed_by_the_installers_never_through_the_front_door() {
        for path in [
            "/v1/packages/review",
            "/v1/packages/apply",
            "/v1/first-run/plugins",
        ] {
            assert_eq!(route(path, &Method::POST), Err(Error::NotFound));
        }
    }

    #[test]
    fn choosing_asks_provider_is_set_up_and_an_upload_is_context() {
        for (path, phase) in [
            ("/v1/ask/setup/review", Phase::Review),
            ("/v1/ask/setup/apply", Phase::Apply),
        ] {
            assert_eq!(route(path, &Method::POST), Ok((Group::SetUp, phase)));
            assert_eq!(route(path, &Method::GET), Err(Error::NotFound));
        }
        assert_eq!(
            route("/v1/uploads", &Method::POST),
            Ok((Group::Context, Phase::Apply))
        );
        for refused in [
            "/v1/ask/setup/inspect",
            "/v1/ask/setup",
            "/v1/uploads/x",
            "/v1/ask/setup/../../set-up/apply",
        ] {
            assert!(route(refused, &Method::POST).is_err(), "{refused}");
        }
    }
}
