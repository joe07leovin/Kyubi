use crate::{Application, Request, policy::Policy};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, State},
    http::{Request as HttpRequest, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rand::{RngCore, rngs::OsRng};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender},
    },
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

include!(concat!(env!("OUT_DIR"), "/assets.rs"));
const COOKIE: &str = "kyubi_session";
const ENTROPY_BYTES: usize = 32; // 256-bit cryptographic session identity, not a tuning default.

/// Explicit owner-local code handoff, not an application logging callback.
pub type PairingHandoff = Arc<dyn Fn(&str) + Send + Sync>;

/// A bound server and one-use bootstrap code. Never place the code in a URL or log.
pub struct Launch {
    /// Loopback listener allocated before showing the local URL.
    pub listener: tokio::net::TcpListener,
    /// Random one-use local pairing secret, displayed only to the invoking user.
    pub bootstrap: String,
    /// Invoking CLI can present the next one-use code after successful pairing.
    pub pairing_handoff: Option<PairingHandoff>,
}
impl Launch {
    /// Bind only IPv4 loopback; zero port is OS allocation.
    pub async fn bind(policy: &Policy) -> Result<Self, String> {
        if ASSETS.is_empty() {
            return Err("Web assets are missing. Build web before compiling Kyubi.".into());
        }
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, policy.port))
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self {
            listener,
            bootstrap: secret(),
            pairing_handoff: None,
        })
    }
    /// Actual local address; no wildcard or DNS name accepted.
    pub fn address(&self) -> Result<SocketAddr, String> {
        self.listener.local_addr().map_err(|e| e.to_string())
    }
}
fn secret() -> String {
    let mut bytes = [0; ENTROPY_BYTES];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
struct Credentials {
    bootstrap: Option<String>,
    attempts: usize,
    session: String,
    proof: String,
    established: Option<Instant>,
}
struct Job {
    request: Request,
    response: oneshot::Sender<Result<Value, String>>,
}
#[derive(Clone)]
struct Server {
    origin: String,
    host: String,
    credentials: Arc<Mutex<Credentials>>,
    jobs: SyncSender<Job>,
    policy: Policy,
    admission: Arc<tokio::sync::Semaphore>,
    pairing_handoff: Option<PairingHandoff>,
}
fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error":message}))).into_response()
}
fn authenticated(state: &Server, request: &HttpRequest<Body>) -> bool {
    let Ok(credentials) = state.credentials.lock() else {
        return false;
    };
    let valid = credentials.established.is_some_and(|at| {
        at.elapsed() < Duration::from_secs(state.policy.session_lifetime_seconds.get())
    });
    valid
        && request
            .headers()
            .get("x-kyubi-proof")
            .and_then(|v| v.to_str().ok())
            == Some(credentials.proof.as_str())
        && request
            .headers()
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|cookies| {
                cookies.split(';').any(|c| {
                    c.trim()
                        .strip_prefix(&format!("{COOKIE}="))
                        .is_some_and(|v| v == credentials.session)
                })
            })
}
async fn guard(State(state): State<Server>, request: HttpRequest<Body>, next: Next) -> Response {
    let headers = request.headers();
    let valid_host =
        headers.get(header::HOST).and_then(|v| v.to_str().ok()) == Some(state.host.as_str());
    let valid_origin = headers
        .get(header::ORIGIN)
        .is_none_or(|v| v.to_str().ok() == Some(state.origin.as_str()));
    let cross_site = headers
        .get("sec-fetch-site")
        .is_some_and(|v| v == "cross-site");
    if !valid_host || !valid_origin || cross_site {
        return error(
            StatusCode::FORBIDDEN,
            "This local interface accepts only its own origin",
        );
    }
    let api = request.uri().path().starts_with("/api/");
    let _admission = if api {
        match state.admission.clone().try_acquire_owned() {
            Ok(permit) => Some(permit),
            Err(_) => {
                return error(
                    StatusCode::TOO_MANY_REQUESTS,
                    "Management request capacity reached",
                );
            }
        }
    } else {
        None
    };
    let session = request.uri().path() == "/api/v1/session";
    if api && !session && !authenticated(&state, &request) {
        return error(
            StatusCode::UNAUTHORIZED,
            "Pair this browser using the code shown by kyubi web",
        );
    }
    if request.method() != axum::http::Method::GET
        && headers.get("x-kyubi-request").and_then(|v| v.to_str().ok()) != Some("local")
    {
        return error(
            StatusCode::FORBIDDEN,
            "Missing same-origin request protection",
        );
    }
    let mut response = match tokio::time::timeout(
        Duration::from_millis(state.policy.request_timeout_ms.get()),
        next.run(request),
    )
    .await
    {
        Ok(response) => response,
        Err(_) => error(
            StatusCode::GATEWAY_TIMEOUT,
            "Request wait expired. An admitted action may still be running; reconcile before retrying.",
        ),
    };
    let h = response.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY,axum::http::HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"));
    h.insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        axum::http::HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("no-referrer"),
    );
    response
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    code: String,
}
async fn pair(State(state): State<Server>, Json(pair): Json<Pair>) -> Response {
    let Ok(mut credentials) = state.credentials.lock() else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Session unavailable");
    };
    if credentials.attempts >= state.policy.bootstrap_attempts.get() {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "Pairing locked. Restart kyubi web to get a fresh code.",
        );
    }
    credentials.attempts += 1;
    if credentials.bootstrap.as_deref() != Some(pair.code.as_str()) {
        return error(
            StatusCode::UNAUTHORIZED,
            "Invalid or already used pairing code",
        );
    }
    let next = secret();
    credentials.bootstrap = Some(next.clone());
    credentials.session = secret();
    credentials.proof = secret();
    credentials.attempts = 0;
    credentials.established = Some(Instant::now());
    let cookie = format!(
        "{COOKIE}={}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}",
        credentials.session, state.policy.session_lifetime_seconds
    );
    let Ok(value) = axum::http::HeaderValue::from_str(&cookie) else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Session unavailable");
    };
    let mut response = Json(json!({"paired":true,"proof":credentials.proof})).into_response();
    response.headers_mut().insert(header::SET_COOKIE, value);
    drop(credentials);
    if let Some(handoff) = &state.pairing_handoff {
        handoff(&next);
    }
    response
}
async fn session(State(state): State<Server>, request: HttpRequest<Body>) -> Json<Value> {
    Json(json!({"paired":authenticated(&state,&request)}))
}
async fn call(State(state): State<Server>, body: Bytes) -> Response {
    let request = match serde_json::from_slice::<Request>(&body) {
        Ok(v) => v,
        Err(_) => return error(StatusCode::BAD_REQUEST, "Invalid management request"),
    };
    let (tx, rx) = oneshot::channel();
    if state
        .jobs
        .try_send(Job {
            request,
            response: tx,
        })
        .is_err()
    {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "Management queue is busy; no new operation was admitted",
        );
    }
    match tokio::time::timeout(
        Duration::from_millis(state.policy.request_timeout_ms.get()),
        rx,
    )
    .await
    {
        Ok(Ok(Ok(data))) => match serde_json::to_vec(&json!({"data":data})) {
            Ok(bytes) if bytes.len() <= state.policy.response_max_bytes.get() => {
                ([(header::CONTENT_TYPE, "application/json")], bytes).into_response()
            }
            _ => error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "Result exceeds response budget; narrow the query",
            ),
        },
        Ok(Ok(Err(message))) => match serde_json::to_vec(&json!({"error":message})) {
            Ok(bytes) if bytes.len() <= state.policy.response_max_bytes.get() => (
                StatusCode::UNPROCESSABLE_ENTITY,
                [(header::CONTENT_TYPE, "application/json")],
                bytes,
            )
                .into_response(),
            _ => StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        },
        Ok(Err(_)) => error(StatusCode::SERVICE_UNAVAILABLE, "Management worker stopped"),
        Err(_) => error(
            StatusCode::GATEWAY_TIMEOUT,
            "Wait expired. The admitted operation may still be running; reconcile its state before retrying.",
        ),
    }
}
async fn asset(request: HttpRequest<Body>) -> Response {
    let route = match request.uri().path() {
        "/" => "/index.html",
        path => path,
    };
    let Some((_, bytes)) = ASSETS.iter().find(|(path, _)| *path == route) else {
        return error(StatusCode::NOT_FOUND, "Asset not found");
    };
    let content = if route.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if route.ends_with(".js") {
        "text/javascript; charset=utf-8"
    } else if route.ends_with(".css") {
        "text/css; charset=utf-8"
    } else {
        "application/octet-stream"
    };
    ([(header::CONTENT_TYPE, content)], *bytes).into_response()
}
/// Serve one local workspace with bounded admission and a single application owner.
/// This does not stop collection or enable remote access.
pub async fn serve(
    launch: Launch,
    policy: Policy,
    mut application: impl Application,
) -> Result<(), String> {
    let address = launch.address()?;
    let (jobs, receiver) = mpsc::sync_channel::<Job>(policy.queue_capacity.get());
    std::thread::Builder::new()
        .name("kyubi-web-application".into())
        .spawn(move || {
            while let Ok(job) = receiver.recv() {
                // Abandoned, not-yet-started requests must not become surprise mutations.
                if job.response.is_closed() {
                    continue;
                }
                let result = application.handle(job.request);
                let _ = job.response.send(result);
            }
        })
        .map_err(|e| e.to_string())?;
    let state = Server {
        origin: format!("http://{address}"),
        host: address.to_string(),
        credentials: Arc::new(Mutex::new(Credentials {
            bootstrap: Some(launch.bootstrap),
            attempts: 0,
            session: secret(),
            proof: secret(),
            established: None,
        })),
        jobs,
        policy: policy.clone(),
        admission: Arc::new(tokio::sync::Semaphore::new(policy.queue_capacity.get())),
        pairing_handoff: launch.pairing_handoff,
    };
    let app = Router::new()
        .route("/favicon.ico", get(async || StatusCode::NO_CONTENT))
        .route("/api/v1/session", get(session).post(pair))
        .route("/api/v1/workspace", post(call))
        .fallback(get(asset))
        .layer(DefaultBodyLimit::max(policy.request_max_bytes.get()))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state);
    axum::serve(launch.listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .map_err(|e| e.to_string())
}
