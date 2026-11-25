//! A fake Kubernetes API server with one Lease: GET, POST and PUT on
//! `coordination.k8s.io/v1` leases, a `resourceVersion` compare-and-swap (409 on a stale one),
//! a bearer token, and switches for a cut link and for hostile answers. No cluster needed.
#![allow(clippy::unwrap_used, missing_docs)]

use std::sync::{Arc, Mutex};

use axum::{
    Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
};

/// How the fake answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// As the API server does.
    #[default]
    Honest,
    /// Not reachable: every call fails (the connection is dropped).
    Cut,
    /// A body that is not JSON.
    Garbage,
    /// A body larger than any Lease.
    Huge,
    /// A Lease with a negative leaseTransitions.
    Negative,
}

#[derive(Default)]
pub struct Inner {
    pub object: Option<serde_json::Value>,
    pub version: u64,
    pub mode: Mode,
    pub writes: u64,
    pub conflicts: u64,
}

/// The fake and where it listens.
pub struct FakeApi {
    pub url: String,
    pub inner: Arc<Mutex<Inner>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeApi {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub const TOKEN: &str = "example-service-account-token";

fn authorized(headers: &HeaderMap) -> bool {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == format!("Bearer {TOKEN}"))
}

type Shared = Arc<Mutex<Inner>>;

fn hostile(inner: &Inner) -> Option<axum::response::Response> {
    match inner.mode {
        Mode::Honest => None,
        Mode::Cut => Some(StatusCode::SERVICE_UNAVAILABLE.into_response()),
        Mode::Garbage => Some((StatusCode::OK, "{not json").into_response()),
        Mode::Huge => Some((StatusCode::OK, vec![b' '; 2 << 20]).into_response()),
        Mode::Negative => None,
    }
}

async fn read(
    State(shared): State<Shared>,
    Path((_, _)): Path<(String, String)>,
    headers: HeaderMap,
) -> axum::response::Response {
    if !authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let inner = shared.lock().unwrap();
    if let Some(answer) = hostile(&inner) {
        return answer;
    }
    match &inner.object {
        Some(object) => {
            let mut object = object.clone();
            if inner.mode == Mode::Negative {
                object["spec"]["leaseTransitions"] = serde_json::json!(-3);
            }
            (StatusCode::OK, object.to_string()).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn stored(inner: &mut Inner, mut object: serde_json::Value) -> String {
    inner.version += 1;
    inner.writes += 1;
    object["metadata"]["resourceVersion"] = serde_json::json!(inner.version.to_string());
    inner.object = Some(object.clone());
    object.to_string()
}

async fn create(
    State(shared): State<Shared>,
    Path(_): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    if !authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut inner = shared.lock().unwrap();
    if let Some(answer) = hostile(&inner) {
        return answer;
    }
    if inner.object.is_some() {
        inner.conflicts += 1;
        return StatusCode::CONFLICT.into_response();
    }
    let Ok(object) = serde_json::from_slice::<serde_json::Value>(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    (StatusCode::CREATED, stored(&mut inner, object)).into_response()
}

async fn replace(
    State(shared): State<Shared>,
    Path((_, _)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    if !authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut inner = shared.lock().unwrap();
    if let Some(answer) = hostile(&inner) {
        return answer;
    }
    let Ok(object) = serde_json::from_slice::<serde_json::Value>(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let asked = object["metadata"]["resourceVersion"].as_str().unwrap_or("");
    if inner.object.is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    // The compare-and-swap: only over the version stored now.
    if asked != inner.version.to_string() {
        inner.conflicts += 1;
        return StatusCode::CONFLICT.into_response();
    }
    (StatusCode::OK, stored(&mut inner, object)).into_response()
}

impl FakeApi {
    /// A fake on a free local port.
    pub async fn start() -> Self {
        let inner: Shared = Arc::default();
        let app = Router::new()
            .route(
                "/apis/coordination.k8s.io/v1/namespaces/{ns}/leases/{name}",
                get(read).put(replace),
            )
            .route(
                "/apis/coordination.k8s.io/v1/namespaces/{ns}/leases",
                axum::routing::post(create),
            )
            .with_state(inner.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self { url, inner, task }
    }

    pub fn set(&self, mode: Mode) {
        self.inner.lock().unwrap().mode = mode;
    }
}

/// A link to `target` that can be cut: a TCP proxy on a local port. Cutting drops every open
/// connection and refuses new ones until it is joined again (a network partition, scripted).
pub struct Link {
    pub url: String,
    cut: Arc<std::sync::atomic::AtomicBool>,
    open: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.task.abort();
        for t in self.open.lock().unwrap().drain(..) {
            t.abort();
        }
    }
}

impl Link {
    /// A link to the `http://host:port` at `target`, listening on loopback.
    pub async fn to(target: &str) -> Self {
        Self::on(std::net::Ipv4Addr::LOCALHOST.into(), target).await
    }

    /// A link to `target` listening on `address` (a box reaches its witness by a name that is
    /// neither loopback nor its own).
    pub async fn on(address: std::net::IpAddr, target: &str) -> Self {
        let listener = tokio::net::TcpListener::bind((address, 0)).await.unwrap();
        let address: std::net::SocketAddr = target.trim_start_matches("http://").parse().unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let cut: Arc<std::sync::atomic::AtomicBool> = Arc::default();
        let open: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>> = Arc::default();
        let (c, o) = (cut.clone(), open.clone());
        let task = tokio::spawn(async move {
            while let Ok((mut inbound, _)) = listener.accept().await {
                if c.load(std::sync::atomic::Ordering::SeqCst) {
                    drop(inbound);
                    continue;
                }
                let handle = tokio::spawn(async move {
                    if let Ok(mut outbound) = tokio::net::TcpStream::connect(address).await {
                        let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                    }
                });
                let mut open = o.lock().unwrap();
                open.retain(|t| !t.is_finished());
                open.push(handle);
            }
        });
        Self {
            url,
            cut,
            open,
            task,
        }
    }

    /// Cut the link: open connections drop, new ones are refused.
    pub fn cut(&self) {
        self.cut.store(true, std::sync::atomic::Ordering::SeqCst);
        for t in self.open.lock().unwrap().drain(..) {
            t.abort();
        }
    }

    /// Join it again.
    pub fn join(&self) {
        self.cut.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A test program of this workspace (a `harness = false` test target that serves as a
/// package), built now in this target folder: its executable, as cargo names it. A test run
/// alone builds what it starts, never a stale copy.
pub fn test_program(package: &str, target: &str) -> std::path::PathBuf {
    let mut build = std::process::Command::new(env!("CARGO"));
    build.args([
        "test",
        "--locked",
        "--no-run",
        "--message-format=json",
        "-p",
        package,
        "--test",
        target,
    ]);
    if !cfg!(debug_assertions) {
        build.arg("--release");
    }
    let output = build
        .stderr(std::process::Stdio::inherit())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "building {package} {target} failed"
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == target)
        .find_map(|m| m["executable"].as_str().map(std::path::PathBuf::from))
        .unwrap_or_else(|| panic!("cargo named no executable for {package} {target}"))
}
