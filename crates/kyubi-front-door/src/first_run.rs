//! The first-run wizard's routes and password sign-in, open only when the program supplies a
//! first run and the settings name `admin_role`:
//!
//! - `GET /v1/first-run`: where set-up is (`admin` or `recovery`); 410 once finished.
//! - `POST /v1/first-run/admin` `{code, name, password}`: the first admin; returns a session.
//! - `POST /v1/first-run/recovery` (the admin's session): a recovery key, shown once.
//! - `POST /v1/first-run/finish` (the admin's session) `{stored}`: the end; after it every
//!   first-run route answers 410.
//! - `GET /v1/first-run/plugins` (the admin's session, before the end): the packages that came
//!   with the program, as cards, some ticked for this box's role; 404 when none are offered.
//! - `POST /v1/first-run/plugins` (the admin's session, before the end) `{install: [ids]}`: only
//!   the ticked ones are installed, through the same pinned, reviewed path as every package, as
//!   a job: 202 at once with one result per package (`waiting` until it is done); while a job
//!   runs, another POST answers that same job.
//! - `GET /v1/first-run/plugins/job` (the admin's session, before the end): that job, each
//!   package `installed`, `already_installed`, `refused` or `failed` with its reason.
//! - `POST /v1/login` `{name, password}`: a session for the admin.
//!
//! Sessions are random tokens kept only as hashes in memory, at most `max_tokens`, for
//! `session_ms` (both in the front door settings).

use crate::server::Shared;
use axum::{
    body::to_bytes,
    extract::Request,
    http::{Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use kyubi_engine_api::{Caller, Name};
use kyubi_security::first_run::{FirstRun, FirstRunError, Step};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::sync::{Arc, Mutex};
use subtle::ConstantTimeEq as _;

/// Whether `path` is one of these routes.
pub(crate) fn is_route(path: &str) -> bool {
    path == "/v1/login" || path == "/v1/first-run" || path.starts_with("/v1/first-run/")
}

struct Session {
    hash: [u8; 32],
    caller: Caller,
    until_ms: u64,
}

/// One package the first run offers: what its card says, and whether it is ticked.
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct PluginCard {
    /// The package's manifest id: what is installed when it is ticked.
    pub id: String,
    /// Its name as people say it, from its card; empty when the card has none.
    pub title: String,
    /// Its version.
    pub version: String,
    /// `plant`, `business` or `out`: what it connects.
    pub group: String,
    /// One short line from its card; empty when the card has none.
    pub description: String,
    /// Its picture (plain SVG path data, checked) and tags, from its card.
    pub icon: Vec<String>,
    /// Its tags (Plant, Poll, MQTT), from its card.
    pub tags: Vec<String>,
    /// Ticked to start with: suggested for this box's role, or already installed.
    pub ticked: bool,
    /// Already installed on this box.
    pub installed: bool,
}

/// What became of one chosen package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Not reached yet.
    Waiting,
    /// Installed now.
    Installed,
    /// It was installed before; nothing done.
    AlreadyInstalled,
    /// Not offered or not allowed; nothing done.
    Refused,
    /// The install was tried and did not succeed.
    Failed,
}

/// One chosen package's result, with the reason when it was refused or failed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PluginResult {
    /// The package id.
    pub id: String,
    /// What became of it.
    pub result: Outcome,
    /// Why, for `refused` and `failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The first run's install job: one at a time, its results as they come.
struct InstallJob {
    id: u64,
    done: bool,
    results: Vec<PluginResult>,
}

impl InstallJob {
    fn json(&self) -> serde_json::Value {
        serde_json::json!({"job": self.id.to_string(), "done": self.done, "results": self.results})
    }
}

/// The packages that came with the program, for the first run's "Choose what to connect".
pub trait Plugins: Send + Sync {
    /// The packages offered, as cards.
    ///
    /// # Errors
    /// The catalogue or a package cannot be read or does not match its pin.
    fn offer(&self) -> Result<Vec<PluginCard>, String>;
    /// Install the packages with these ids, one at a time, giving each its result through
    /// `each` as soon as it is known; one that is refused or fails does not stop the others.
    /// Every id gets exactly one result.
    fn install(&self, ids: &[String], each: &mut dyn FnMut(PluginResult));
}

/// The first run and the sessions it and sign-in hand out.
pub(crate) struct Door {
    first_run: Arc<FirstRun>,
    sessions: Mutex<Vec<Session>>,
    plugins: std::sync::OnceLock<Arc<dyn Plugins>>,
    /// The last install job, kept for its results until the end of the first run.
    install: Arc<Mutex<Option<InstallJob>>>,
}

impl Door {
    pub(crate) fn new(first_run: Arc<FirstRun>) -> Self {
        Self {
            first_run,
            sessions: Mutex::new(Vec::new()),
            plugins: std::sync::OnceLock::new(),
            install: Arc::new(Mutex::new(None)),
        }
    }

    /// Whether an install job is running.
    fn installing(&self) -> Result<bool, Refused> {
        Ok(self
            .install
            .lock()
            .map_err(|_| Refused::Unavailable)?
            .as_ref()
            .is_some_and(|job| !job.done))
    }

    /// Start installing `ids` on a thread of its own and answer the job as it stands; while a
    /// job runs, that same job is answered and nothing more is started.
    fn start_install(
        &self,
        plugins: Arc<dyn Plugins>,
        ids: Vec<String>,
    ) -> Result<serde_json::Value, Refused> {
        let mut slot = self.install.lock().map_err(|_| Refused::Unavailable)?;
        if let Some(job) = slot.as_ref().filter(|job| !job.done) {
            return Ok(job.json());
        }
        let id = slot.as_ref().map_or(1, |job| job.id + 1);
        let job = InstallJob {
            id,
            done: ids.is_empty(),
            results: ids
                .iter()
                .map(|id| PluginResult {
                    id: id.clone(),
                    result: Outcome::Waiting,
                    reason: None,
                })
                .collect(),
        };
        let answer = job.json();
        *slot = Some(job);
        drop(slot);
        if ids.is_empty() {
            return Ok(answer);
        }
        let shared = self.install.clone();
        let started = std::thread::Builder::new()
            .name("first-run-install".into())
            .spawn(move || install_job(&shared, plugins.as_ref(), &ids));
        if let Err(e) = started {
            tracing::error!("the chosen packages cannot be installed: no thread: {e}");
            let mut slot = self.install.lock().map_err(|_| Refused::Unavailable)?;
            if let Some(job) = slot.as_mut() {
                stop(job, "the install could not start");
            }
            return Err(Refused::Unavailable);
        }
        Ok(answer)
    }

    /// Offer the program's packages in the first run (set once).
    pub(crate) fn offer_plugins(&self, plugins: Arc<dyn Plugins>) {
        let _ = self.plugins.set(plugins);
    }

    /// The caller of a session token, if it is a live one.
    pub(crate) fn caller(&self, headers: &axum::http::HeaderMap, now_ms: u64) -> Option<Caller> {
        let mut values = headers.get_all(header::AUTHORIZATION).iter();
        let value = values.next()?;
        if values.next().is_some() {
            return None;
        }
        let (scheme, token) = value.to_str().ok()?.split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("Bearer") {
            return None;
        }
        let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        let mut sessions = self.sessions.lock().ok()?;
        sessions.retain(|s| s.until_ms > now_ms);
        sessions
            .iter()
            .find(|s| bool::from(s.hash.ct_eq(&hash)))
            .map(|s| s.caller.clone())
    }

    fn open(
        &self,
        caller: Caller,
        now_ms: u64,
        most: usize,
        last_ms: u64,
    ) -> Result<String, Refused> {
        let mut raw = [0_u8; 32];
        getrandom::fill(&mut raw).map_err(|_| Refused::Unavailable)?;
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        let mut sessions = self.sessions.lock().map_err(|_| Refused::Unavailable)?;
        sessions.retain(|s| s.until_ms > now_ms);
        // At most `most`: the oldest session ends first.
        while sessions.len() >= most.max(1) {
            sessions.remove(0);
        }
        sessions.push(Session {
            hash,
            caller,
            until_ms: now_ms.saturating_add(last_ms),
        });
        Ok(token)
    }
}

/// A refusal as the browser sees it: a status and a word, never a code, password or key.
enum Refused {
    Step(FirstRunError),
    Request,
    Unauthorized,
    NotHere,
    Unavailable,
    /// The chosen packages are still being installed.
    Installing,
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let (status, word, message) = match self {
            Self::Step(e) => {
                let (status, word) = match e {
                    FirstRunError::Finished => (StatusCode::GONE, "finished"),
                    FirstRunError::AdminExists => (StatusCode::CONFLICT, "admin_exists"),
                    FirstRunError::NoCode => (StatusCode::CONFLICT, "no_code"),
                    FirstRunError::Expired => (StatusCode::CONFLICT, "code_expired"),
                    FirstRunError::Locked => (StatusCode::TOO_MANY_REQUESTS, "locked"),
                    FirstRunError::WrongCode => (StatusCode::UNAUTHORIZED, "wrong_code"),
                    FirstRunError::BadName => (StatusCode::BAD_REQUEST, "bad_name"),
                    FirstRunError::BadPassword => (StatusCode::BAD_REQUEST, "bad_password"),
                    FirstRunError::NotYet => (StatusCode::CONFLICT, "not_yet"),
                    FirstRunError::NotStored => (StatusCode::BAD_REQUEST, "not_stored"),
                    FirstRunError::WrongSignIn => (StatusCode::UNAUTHORIZED, "wrong_sign_in"),
                    FirstRunError::Unavailable => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
                };
                (status, word, e.to_string())
            }
            Self::Request => (
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "not a valid request".into(),
            ),
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "sign in first".into(),
            ),
            Self::NotHere => (StatusCode::NOT_FOUND, "not_found", "not found".into()),
            Self::Installing => (
                StatusCode::CONFLICT,
                "installing",
                "the chosen packages are still being installed".into(),
            ),
            Self::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "try again".into(),
            ),
        };
        (
            status,
            axum::Json(serde_json::json!({"error": word, "message": message})),
        )
            .into_response()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdminBody {
    code: String,
    name: String,
    password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FinishBody {
    stored: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginsBody {
    install: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginBody {
    name: String,
    password: String,
}

fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn json(value: serde_json::Value) -> Response {
    json_status(StatusCode::OK, value)
}

fn json_status(status: StatusCode, value: serde_json::Value) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(value),
    )
        .into_response()
}

/// Answer one of these routes.
pub(crate) async fn handle(shared: Arc<Shared>, request: Request) -> Response {
    let (Some(door), Some(role)) = (shared.first_run.clone(), shared.settings.admin_role.clone())
    else {
        return Refused::NotHere.into_response();
    };
    let Ok(_permit) = shared.calls.clone().try_acquire_owned() else {
        return (StatusCode::TOO_MANY_REQUESTS, "try again").into_response();
    };
    // These routes share one slot of the call limiter: a flood waits, it is not served.
    if shared
        .limiter
        .admit(shared.first_run_slot, shared.clock.now_ms())
        .is_err()
    {
        return (StatusCode::TOO_MANY_REQUESTS, "try again").into_response();
    }
    let path = request.uri().path().to_owned();
    let method = request.method().clone();
    if request.uri().query().is_some() {
        return Refused::Request.into_response();
    }
    let now = shared.clock.now_ms();
    let session = door.caller(request.headers(), now);
    let limit = shared.settings.limits.body_bytes.get();
    let body = match to_bytes(request.into_body(), limit).await {
        Ok(body) => body,
        Err(_) => return Refused::Request.into_response(),
    };
    let most = shared.settings.limits.max_tokens.get();
    let most_items = shared.settings.limits.page_items.get();
    let last_ms = shared.settings.limits.session_ms.get();
    // The password hash takes a moment: off the async threads.
    let work = tokio::task::spawn_blocking(move || -> Result<Response, Refused> {
        let run = &door.first_run;
        match (method.clone(), path.as_str()) {
            (Method::GET, "/v1/first-run") => match run.step().map_err(Refused::Step)? {
                Step::Done => Err(Refused::Step(FirstRunError::Finished)),
                step => Ok(json(
                    serde_json::json!({"step": step, "code_required": true}),
                )),
            },
            (Method::POST, "/v1/first-run/admin") => {
                let b: AdminBody = serde_json::from_slice(&body).map_err(|_| Refused::Request)?;
                let name = run
                    .create_admin(&b.code, &b.name, &b.password, wall_ms())
                    .map_err(Refused::Step)?;
                let token = door.open(admin(&name, &role)?, now, most, last_ms)?;
                Ok(json(serde_json::json!({"token": token, "name": name})))
            }
            (Method::POST, "/v1/first-run/recovery") => {
                if run.step().map_err(Refused::Step)? == Step::Done {
                    return Err(Refused::Step(FirstRunError::Finished));
                }
                session.ok_or(Refused::Unauthorized)?;
                let key = run.issue_recovery().map_err(Refused::Step)?;
                Ok(json(serde_json::json!({"key": key.grouped()})))
            }
            (Method::POST, "/v1/first-run/finish") => {
                if run.step().map_err(Refused::Step)? == Step::Done {
                    return Err(Refused::Step(FirstRunError::Finished));
                }
                session.ok_or(Refused::Unauthorized)?;
                let b: FinishBody = serde_json::from_slice(&body).map_err(|_| Refused::Request)?;
                if door.installing()? {
                    return Err(Refused::Installing);
                }
                run.finish(b.stored).map_err(Refused::Step)?;
                Ok(json(serde_json::json!({"step": Step::Done})))
            }
            (Method::GET | Method::POST, "/v1/first-run/plugins") => {
                // Only the admin, only before the end: afterwards packages go through Settings.
                if run.step().map_err(Refused::Step)? == Step::Done {
                    return Err(Refused::Step(FirstRunError::Finished));
                }
                session.ok_or(Refused::Unauthorized)?;
                let Some(plugins) = door.plugins.get() else {
                    tracing::warn!(
                        "first run: no packages are offered: none came beside the program"
                    );
                    return Err(Refused::NotHere);
                };
                if method == Method::GET {
                    // The reason is logged by the program's side.
                    let offered = plugins.offer().map_err(|_| Refused::Unavailable)?;
                    // The screens' page size goes with them: the list renders one window of rows.
                    return Ok(json(
                        serde_json::json!({ "plugins": offered, "page_items": shared.settings.limits.page_items.get() }),
                    ));
                }
                let b: PluginsBody = serde_json::from_slice(&body).map_err(|_| Refused::Request)?;
                // Bounded without reading the catalogue here (that read is the slow part): the
                // installer refuses, per package, any id it does not offer.
                let distinct: std::collections::BTreeSet<&String> = b.install.iter().collect();
                if b.install.len() > most_items || distinct.len() != b.install.len() {
                    return Err(Refused::Request);
                }
                // "None" is a choice too: recorded, never a silent skip.
                if b.install.is_empty() {
                    tracing::info!("first run: no package chosen to install");
                }
                // Installing takes longer than a call may: a job, answered at once.
                let job = door.start_install(plugins.clone(), b.install)?;
                Ok(json_status(StatusCode::ACCEPTED, job))
            }
            (Method::GET, "/v1/first-run/plugins/job") => {
                if run.step().map_err(Refused::Step)? == Step::Done {
                    return Err(Refused::Step(FirstRunError::Finished));
                }
                session.ok_or(Refused::Unauthorized)?;
                let job = door.install.lock().map_err(|_| Refused::Unavailable)?;
                Ok(json(job.as_ref().ok_or(Refused::NotHere)?.json()))
            }
            (Method::POST, "/v1/login") => {
                let b: LoginBody = serde_json::from_slice(&body).map_err(|_| Refused::Request)?;
                let name = run
                    .sign_in(&b.name, &b.password, wall_ms())
                    .map_err(Refused::Step)?;
                let token = door.open(admin(&name, &role)?, now, most, last_ms)?;
                Ok(json(serde_json::json!({"token": token, "name": name})))
            }
            _ => Err(Refused::NotHere),
        }
    });
    match work.await {
        Ok(Ok(response)) => response,
        Ok(Err(refused)) => refused.into_response(),
        Err(_) => Refused::Unavailable.into_response(),
    }
}

/// Run one install job: each result recorded (and every refusal or failure logged with its
/// reason) as it comes; a package never reached, even after a panic, is recorded as failed.
fn install_job(job: &Mutex<Option<InstallJob>>, plugins: &dyn Plugins, ids: &[String]) {
    let record = |result: PluginResult| {
        log_install("first run", &result);
        if let Ok(mut slot) = job.lock()
            && let Some(job) = slot.as_mut()
            && let Some(entry) = job
                .results
                .iter_mut()
                .find(|e| e.id == result.id && e.result == Outcome::Waiting)
        {
            *entry = result;
        }
    };
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut record = record;
        plugins.install(ids, &mut record);
    }));
    let reason = if ran.is_err() {
        tracing::error!("first run: the install stopped unexpectedly");
        "the install stopped before this package"
    } else {
        "the installer gave no result for this package"
    };
    if let Ok(mut slot) = job.lock()
        && let Some(job) = slot.as_mut()
    {
        stop(job, reason);
    }
}

/// Log one package's install result under `during` (`first run`, `packages`): a refusal or a
/// failure as a warning with its reason, anything else as information.
pub fn log_install(during: &str, result: &PluginResult) {
    match result.result {
        Outcome::Refused | Outcome::Failed => tracing::warn!(
            package = %result.id,
            outcome = ?result.result,
            "{during}: package not installed: {}",
            result.reason.as_deref().unwrap_or("no reason given")
        ),
        _ => tracing::info!(package = %result.id, outcome = ?result.result, "{during}: package"),
    }
}

/// Mark the job done; every package still waiting failed with `reason` (logged).
fn stop(job: &mut InstallJob, reason: &str) {
    for entry in &mut job.results {
        if entry.result == Outcome::Waiting {
            tracing::warn!(package = %entry.id, "first run: package not installed: {reason}");
            entry.result = Outcome::Failed;
            entry.reason = Some(reason.to_owned());
        }
    }
    job.done = true;
}

/// The admin as a caller: the person's name as an identifier, the configured admin role.
fn admin(name: &str, role: &Name) -> Result<Caller, Refused> {
    let id: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    Ok(Caller {
        person: Some(Name::new(format!("admin.{id}")).map_err(|_| Refused::Unavailable)?),
        role: Some(role.clone()),
    })
}
