//! The first-run wizard's routes and password sign-in, open only when the program supplies a
//! first run and the settings name `admin_role`:
//!
//! - `GET /v1/first-run`: where set-up is (`admin` or `recovery`); 410 once finished.
//! - `POST /v1/first-run/admin` `{code, name, password}`: the first admin; returns a session.
//! - `GET /v1/first-run/recovery` (the admin's session): the recovery key, the same one on every
//!   read until finish (`POST` reads it too).
//! - `POST /v1/first-run/finish` (the admin's session) `{stored}`: the end; after it every
//!   first-run route answers 410.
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
use kyubi_security::people::port::{PeoplePort, SignedIn};
use kyubi_security::people::store::PeopleError;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::sync::{Arc, Mutex};
use subtle::ConstantTimeEq as _;

pub(crate) fn is_route(path: &str) -> bool {
    path == "/v1/login"
        || path == "/v1/people/redeem"
        || path == "/v1/first-run"
        || path.starts_with("/v1/first-run/")
}

struct Session {
    hash: [u8; 32],
    caller: Caller,
    until_ms: u64,
    /// Whose session it is, and the count of what ends their sessions when it was opened.
    name: String,
    epoch: u64,
}

/// The address of the peer of a connection, as a word: what the sign-in limits key on.
#[derive(Debug, Clone)]
pub(crate) struct PeerAddr(pub(crate) String);

/// One package the first run offers: what its card says, and whether it is ticked.
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct PluginCard {
    /// The package's manifest id: what is installed when it is ticked.
    pub id: String,
    /// Its name as people say it, from its card; empty when the card has none.
    pub title: String,
    pub version: String,
    /// `plant`, `business` or `out`: what it connects.
    pub group: String,
    /// One short line from its card; empty when the card has none.
    pub description: String,
    /// Its picture (plain SVG path data, checked) and tags, from its card.
    pub icon: Vec<String>,
    /// Its tags (Poll, MQTT), from its card.
    pub tags: Vec<String>,
    /// The catalogue group its card files it under; empty when the card names none.
    pub section: String,
    /// Suggested for this box's role (its card's `suggested_for`, data).
    pub ticked: bool,
    /// Already installed on this box.
    pub installed: bool,
}

/// The packages that came with the program (Settings › Packages lists them; the installers
/// install them).
pub trait Plugins: Send + Sync {
    /// The packages offered, as cards.
    ///
    /// # Errors
    /// The catalogue or a package cannot be read or does not match its pin.
    fn offer(&self) -> Result<Vec<PluginCard>, String>;
}

/// The first run and the sessions it and sign-in hand out.
pub(crate) struct Door {
    first_run: Arc<FirstRun>,
    people: Arc<dyn PeoplePort>,
    sessions: Mutex<Vec<Session>>,
}

impl Door {
    pub(crate) fn new(first_run: Arc<FirstRun>, people: Arc<dyn PeoplePort>) -> Self {
        Self {
            first_run,
            people,
            sessions: Mutex::new(Vec::new()),
        }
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
        let found = sessions.iter().find(|s| bool::from(s.hash.ct_eq(&hash)))?;
        // A reset, a redeem or a disable ends the sessions the person had before it.
        self.people
            .live(&found.name, found.epoch)
            .then(|| found.caller.clone())
    }

    fn open(
        &self,
        who: &SignedIn,
        now_ms: u64,
        most: usize,
        last_ms: u64,
    ) -> Result<String, Refused> {
        let mut raw = [0_u8; 32];
        getrandom::fill(&mut raw).map_err(|_| Refused::Unavailable)?;
        let token: String = kyubi_fs::hex::encode(&raw);
        let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        let mut sessions = self.sessions.lock().map_err(|_| Refused::Unavailable)?;
        sessions.retain(|s| s.until_ms > now_ms);
        // At most `most`: the oldest session ends first.
        while sessions.len() >= most.max(1) {
            sessions.remove(0);
        }
        sessions.push(Session {
            hash,
            caller: caller_of(who)?,
            until_ms: now_ms.saturating_add(last_ms),
            name: who.name.clone(),
            epoch: who.epoch,
        });
        Ok(token)
    }
}

/// A refusal as the browser sees it: a status and a word, never a code, password or key.
enum Refused {
    Step(FirstRunError),
    People(PeopleError),
    Request,
    Unauthorized,
    NotHere,
    Unavailable,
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
                    FirstRunError::Unavailable => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
                };
                (status, word, e.to_string())
            }
            Self::People(e) => {
                let (status, word) = match e {
                    PeopleError::WrongSignIn => (StatusCode::UNAUTHORIZED, "wrong_sign_in"),
                    PeopleError::CodeNotRight => (StatusCode::UNAUTHORIZED, "code_not_right"),
                    PeopleError::CodeExpired => (StatusCode::GONE, "code_expired"),
                    PeopleError::CodeUsed => (StatusCode::GONE, "code_used"),
                    PeopleError::CodeEnded => (StatusCode::GONE, "code_ended"),
                    PeopleError::BadPassword(_) => (StatusCode::BAD_REQUEST, "bad_password"),
                    PeopleError::Wait(_) => (StatusCode::TOO_MANY_REQUESTS, "locked"),
                    PeopleError::AddressLimit => (StatusCode::TOO_MANY_REQUESTS, "too_many_tries"),
                    PeopleError::BoxLimit => (StatusCode::TOO_MANY_REQUESTS, "too_many_codes"),
                    PeopleError::Busy => (StatusCode::TOO_MANY_REQUESTS, "busy"),
                    PeopleError::Disabled => (StatusCode::FORBIDDEN, "disabled"),
                    PeopleError::StoreChanged => (StatusCode::SERVICE_UNAVAILABLE, "store_changed"),
                    _ => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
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
struct RedeemBody {
    code: String,
    password: String,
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
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(value),
    )
        .into_response()
}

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
    let address = request
        .extensions()
        .get::<PeerAddr>()
        .map_or_else(|| "unknown".to_owned(), |a| a.0.clone());
    let limit = shared.settings.limits.body_bytes.get();
    let body = match to_bytes(request.into_body(), limit).await {
        Ok(body) => body,
        Err(_) => return Refused::Request.into_response(),
    };
    let most = shared.settings.limits.max_tokens.get();
    let last_ms = shared.settings.limits.session_ms.get();
    // The password hash takes a moment: off the async threads.
    let work = tokio::task::spawn_blocking(move || -> Result<Response, Refused> {
        let run = &door.first_run;
        match (method, path.as_str()) {
            (Method::GET, "/v1/first-run") => match run.step().map_err(Refused::Step)? {
                Step::Done => Err(Refused::Step(FirstRunError::Finished)),
                step => Ok(json(
                    serde_json::json!({"step": step, "code_required": true, "code_digits": run.code_digits()}),
                )),
            },
            (Method::POST, "/v1/first-run/admin") => {
                let b: AdminBody = serde_json::from_slice(&body).map_err(|_| Refused::Request)?;
                let name = run
                    .create_admin(&b.code, &b.name, &b.password, wall_ms())
                    .map_err(Refused::Step)?;
                // The admin moves into the people store, and signs in from there.
                let who = door
                    .people
                    .adopt_first_admin(role.as_str(), wall_ms())
                    .map_err(Refused::People)?
                    .ok_or(Refused::Unavailable)?;
                let token = door.open(&who, now, most, last_ms)?;
                Ok(json(serde_json::json!({"token": token, "name": name})))
            }
            // The same key until finish, so reading it again (a reload, a second browser) is safe:
            // the page reads it when its step opens, and nothing new is made per read.
            (Method::GET | Method::POST, "/v1/first-run/recovery") => {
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
                run.finish(b.stored).map_err(Refused::Step)?;
                Ok(json(serde_json::json!({"step": Step::Done})))
            }
            (Method::POST, "/v1/login") => {
                let b: LoginBody = serde_json::from_slice(&body).map_err(|_| Refused::Request)?;
                let who = door
                    .people
                    .sign_in(&b.name, &b.password, &address, wall_ms())
                    .map_err(Refused::People)?;
                let token = door.open(&who, now, most, last_ms)?;
                Ok(json(serde_json::json!({"token": token, "name": who.name})))
            }
            // A reset link or code, spent: the person sets their own password and is signed in.
            (Method::POST, "/v1/people/redeem") => {
                let b: RedeemBody = serde_json::from_slice(&body).map_err(|_| Refused::Request)?;
                let who = door
                    .people
                    .redeem(&b.code, &b.password, &address, wall_ms())
                    .map_err(Refused::People)?;
                let token = door.open(&who, now, most, last_ms)?;
                Ok(json(serde_json::json!({"token": token, "name": who.name})))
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

/// The person as a caller: their caller id and role, from the people store.
fn caller_of(who: &SignedIn) -> Result<Caller, Refused> {
    Ok(Caller {
        person: Some(Name::new(who.caller.clone()).map_err(|_| Refused::Unavailable)?),
        role: Some(Name::new(who.role.clone()).map_err(|_| Refused::Unavailable)?),
    })
}
