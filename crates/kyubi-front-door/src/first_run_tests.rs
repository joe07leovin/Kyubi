//! The first-run wizard and sign-in through the same router production serves.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use fake::{FakeEngine, FakeSettings};
use kyubi_credentials::{CredentialError, CredentialProvider, SecretValue};
use kyubi_engine_api::Name;
use kyubi_security::{first_run::FirstRun, keys::StoreKeys};
use std::{
    num::{NonZeroU32, NonZeroUsize},
    sync::Arc,
};

struct NoSecrets;
impl CredentialProvider for NoSecrets {
    fn resolve(&self, _: &str, _: NonZeroUsize) -> Result<SecretValue, CredentialError> {
        Err(CredentialError::Unavailable)
    }
}

fn now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

const PASSWORD: &str = "correct horse battery";

struct Box {
    _dir: tempfile::TempDir,
    run: Arc<FirstRun>,
    app: Application,
}

fn a_box(admin_role: Option<&str>) -> Box {
    a_box_with(admin_role, None)
}

fn a_box_with(admin_role: Option<&str>, session_ms: Option<u64>) -> Box {
    a_box_with_clock(admin_role, session_ms, Arc::new(limiter::Monotonic::new()))
}

fn a_box_with_clock(
    admin_role: Option<&str>,
    session_ms: Option<u64>,
    clock: Arc<dyn limiter::Clock>,
) -> Box {
    let dir = tempfile::tempdir().unwrap();
    let keys = Arc::new(StoreKeys::with_rounds(
        dir.path().join("secrets"),
        NonZeroU32::MIN,
    ));
    let run = Arc::new(FirstRun::with_rounds(dir.path(), keys, NonZeroU32::MIN));
    let mut settings = settings::Settings::bundled().unwrap();
    settings.bind = "127.0.0.1:0".parse().unwrap();
    settings.identities = Vec::new();
    settings.admin_role = admin_role.map(|r| Name::new(r).unwrap());
    if let Some(ms) = session_ms {
        settings.limits.session_ms = std::num::NonZeroU64::new(ms).unwrap();
    }
    let engine = FakeEngine::new(FakeSettings::bundled().unwrap()).unwrap();
    let app = Application::with_clock(settings, engine.ports(), &NoSecrets, clock)
        .unwrap()
        .with_first_run(run.clone());
    Box {
        _dir: dir,
        run,
        app,
    }
}

async fn call(
    app: &Application,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: &str,
) -> (u16, serde_json::Value) {
    use tower::ServiceExt;
    let mut request = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .router()
        .oneshot(
            request
                .body(axum::body::Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
    )
}

/// Every file under `dir`.
fn files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

fn admin_body(code: &str, name: &str, password: &str) -> String {
    serde_json::json!({"code": code, "name": name, "password": password}).to_string()
}

#[tokio::test]
async fn the_wizard_runs_once_and_then_answers_gone() {
    let b = a_box(Some("operator"));
    let (status, body) = call(&b.app, "GET", "/v1/first-run", None, "").await;
    assert_eq!((status, body["step"].as_str()), (200, Some("admin")));
    let code = b.run.new_code(now()).unwrap();
    // A wrong code is refused and counted.
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/first-run/admin",
        None,
        &admin_body("0000-0001", "Anna", PASSWORD),
    )
    .await;
    assert_eq!((status, body["error"].as_str()), (401, Some("wrong_code")));
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/first-run/admin",
        None,
        &admin_body(&code, "Anna", PASSWORD),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let token = body["token"].as_str().unwrap().to_owned();
    assert_eq!(body["name"], "Anna");
    // The session reaches the engine as the admin role.
    let (status, _) = call(
        &b.app,
        "POST",
        "/v1/look",
        Some(&token),
        r#"{"operation":"health"}"#,
    )
    .await;
    assert_eq!(status, 200);
    // The code was used up.
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/first-run/admin",
        None,
        &admin_body(&code, "Eve", PASSWORD),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (409, Some("admin_exists"))
    );
    // Recovery and finish need the admin's session.
    let (status, _) = call(&b.app, "POST", "/v1/first-run/recovery", None, "").await;
    assert_eq!(status, 401);
    let (status, _) = call(
        &b.app,
        "POST",
        "/v1/first-run/recovery",
        Some("not-a-session"),
        "",
    )
    .await;
    assert_eq!(status, 401);
    let (status, body) = call(&b.app, "POST", "/v1/first-run/recovery", Some(&token), "").await;
    assert_eq!(status, 200);
    let key = body["key"].as_str().unwrap().to_owned();
    assert_eq!(key.len(), 24);
    // Asked again, from this session or another of the same admin (a reloaded page signs in
    // again): the same key until set-up finishes.
    let (status, body) = call(&b.app, "POST", "/v1/first-run/recovery", Some(&token), "").await;
    assert_eq!((status, body["key"].as_str()), (200, Some(key.as_str())));
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/login",
        None,
        r#"{"name":"Anna","password":"correct horse battery"}"#,
    )
    .await;
    assert_eq!(status, 200);
    let other = body["token"].as_str().unwrap().to_owned();
    let (status, body) = call(&b.app, "POST", "/v1/first-run/recovery", Some(&other), "").await;
    assert_eq!((status, body["key"].as_str()), (200, Some(key.as_str())));
    // Only in memory: no file of the box (state, secrets, logs) holds it, with or without dashes.
    for path in files(b._dir.path()) {
        let bytes = std::fs::read(&path).unwrap();
        for form in [key.clone(), key.replace('-', "")] {
            assert!(
                !bytes.windows(form.len()).any(|w| w == form.as_bytes()),
                "{} holds the recovery key",
                path.display()
            );
        }
    }
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/first-run/finish",
        Some(&token),
        r#"{"stored":false}"#,
    )
    .await;
    assert_eq!((status, body["error"].as_str()), (400, Some("not_stored")));
    let (status, _) = call(
        &b.app,
        "POST",
        "/v1/first-run/finish",
        Some(&token),
        r#"{"stored":true}"#,
    )
    .await;
    assert_eq!(status, 200);
    // Gone, every route of it.
    for (method, path, body) in [
        ("GET", "/v1/first-run", ""),
        (
            "POST",
            "/v1/first-run/admin",
            &*admin_body(&code, "Eve", PASSWORD),
        ),
        ("POST", "/v1/first-run/recovery", ""),
        ("POST", "/v1/first-run/finish", r#"{"stored":true}"#),
    ] {
        let (status, _) = call(&b.app, method, path, Some(&token), body).await;
        assert_eq!(status, 410, "{path}");
    }
    // Sign-in works afterwards.
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/login",
        None,
        r#"{"name":"Anna","password":"correct horse battery"}"#,
    )
    .await;
    assert_eq!(status, 200);
    let fresh = body["token"].as_str().unwrap();
    let (status, _) = call(
        &b.app,
        "POST",
        "/v1/look",
        Some(fresh),
        r#"{"operation":"health"}"#,
    )
    .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn wrong_sign_ins_are_limited() {
    let b = a_box(Some("operator"));
    let code = b.run.new_code(now()).unwrap();
    call(
        &b.app,
        "POST",
        "/v1/first-run/admin",
        None,
        &admin_body(&code, "Anna", PASSWORD),
    )
    .await;
    for _ in 0..5 {
        let (status, _) = call(
            &b.app,
            "POST",
            "/v1/login",
            None,
            r#"{"name":"Anna","password":"wrong wrong wrong"}"#,
        )
        .await;
        assert_eq!(status, 401);
    }
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/login",
        None,
        r#"{"name":"Anna","password":"correct horse battery"}"#,
    )
    .await;
    assert_eq!((status, body["error"].as_str()), (429, Some("locked")));
}

#[tokio::test]
async fn hostile_requests_are_refused_without_a_step() {
    let b = a_box(Some("operator"));
    let code = b.run.new_code(now()).unwrap();
    let huge = admin_body(&code, "Anna", &"p".repeat(100_000));
    for (path, body) in [
        ("/v1/first-run/admin", "{ not json"),
        (
            "/v1/first-run/admin",
            &*format!(r#"{{"code":"{code}","name":"Anna","password":"{PASSWORD}","role":"x"}}"#),
        ),
        ("/v1/first-run/admin", &*huge),
        (
            "/v1/first-run/admin?x=1",
            &*admin_body(&code, "Anna", PASSWORD),
        ),
        ("/v1/login", r#"{"name":"Anna"}"#),
    ] {
        let (status, _) = call(&b.app, "POST", path, None, body).await;
        assert_eq!(status, 400, "{path} {}", &body[..body.len().min(40)]);
    }
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/first-run/admin",
        None,
        &admin_body(&code, "<script>", PASSWORD),
    )
    .await;
    assert_eq!((status, body["error"].as_str()), (400, Some("bad_name")));
    let (status, _) = call(&b.app, "DELETE", "/v1/first-run/admin", None, "").await;
    assert_eq!(status, 404);
    // None of it made an admin.
    assert_eq!(
        b.run.step().unwrap(),
        kyubi_security::first_run::Step::Admin
    );
}

#[tokio::test]
async fn without_an_admin_role_the_wizard_is_not_there() {
    let b = a_box(None);
    b.run.new_code(now()).unwrap();
    for path in ["/v1/first-run", "/v1/login"] {
        let (status, _) = call(&b.app, "GET", path, None, "").await;
        assert_eq!(status, 404, "{path}");
    }
}

#[test]
fn an_admin_role_the_settings_do_not_have_is_refused() {
    let mut settings = settings::Settings::bundled().unwrap();
    settings.admin_role = Some(Name::new("emperor").unwrap());
    assert!(settings.validate().is_err());
    settings.admin_role = Some(Name::new("operator").unwrap());
    assert!(settings.validate().is_ok());
}

#[tokio::test]
async fn a_session_ends_after_session_ms() {
    let clock = Arc::new(crate::tests::Time::default());
    let b = a_box_with_clock(Some("operator"), Some(20), clock.clone());
    let code = b.run.new_code(now()).unwrap();
    let (_, body) = call(
        &b.app,
        "POST",
        "/v1/first-run/admin",
        None,
        &admin_body(&code, "Anna", PASSWORD),
    )
    .await;
    let token = body["token"].as_str().unwrap().to_owned();
    let (status, _) = call(
        &b.app,
        "POST",
        "/v1/look",
        Some(&token),
        r#"{"operation":"health"}"#,
    )
    .await;
    assert_eq!(status, 200);
    clock.0.store(20, std::sync::atomic::Ordering::Relaxed);
    let (status, _) = call(
        &b.app,
        "POST",
        "/v1/look",
        Some(&token),
        r#"{"operation":"health"}"#,
    )
    .await;
    assert_eq!(status, 401);
}

#[test]
fn the_session_length_is_a_setting_with_a_twelve_hour_default() {
    let shipped = settings::Settings::bundled().unwrap();
    assert_eq!(shipped.limits.session_ms.get(), 12 * 60 * 60 * 1000);
    // A settings file from before this setting still loads, with the default.
    let older =
        include_str!("../../../config/front-door.toml").replace("session_ms = 43200000\n", "");
    let read: settings::Settings = toml::from_str(&older).unwrap();
    assert_eq!(read.limits.session_ms.get(), 12 * 60 * 60 * 1000);
}

/// The program's side of "Choose what to connect", as a fixture: two cards, one ticked.
struct TwoCards(std::sync::Mutex<Vec<String>>);
impl Plugins for TwoCards {
    fn offer(&self) -> Result<Vec<PluginCard>, String> {
        let installed = self.0.lock().unwrap();
        Ok(["reader", "sender"]
            .iter()
            .map(|id| PluginCard {
                id: (*id).into(),
                version: "1.0.0".into(),
                group: if *id == "reader" { "plant" } else { "out" }.into(),
                description: String::new(),
                icon: vec![],
                tags: vec![],
                ticked: *id == "reader",
                installed: installed.iter().any(|i| i == id),
            })
            .collect())
    }
    fn install(&self, ids: &[String], each: &mut dyn FnMut(PluginResult)) {
        for id in ids {
            if id == "reader" || id == "sender" {
                self.0.lock().unwrap().push(id.clone());
                each(PluginResult {
                    id: id.clone(),
                    result: Outcome::Installed,
                    reason: None,
                });
            } else {
                each(PluginResult {
                    id: id.clone(),
                    result: Outcome::Refused,
                    reason: Some("not offered".into()),
                });
            }
        }
    }
}

/// The install job's state once it is done (it runs on a thread of its own).
async fn job_done(app: &Application, token: &str) -> serde_json::Value {
    for _ in 0..500 {
        let (status, job) = call(app, "GET", "/v1/first-run/plugins/job", Some(token), "").await;
        assert_eq!(status, 200, "{job}");
        if job["done"] == true {
            return job;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the install job did not end");
}

/// What became of each package, in the order chosen.
fn outcomes(job: &serde_json::Value) -> Vec<(String, String)> {
    job["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap().to_owned(),
                r["result"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_admin_chooses_what_to_connect_before_the_end_and_never_after() {
    let b = a_box(Some("operator"));
    let plugins = Arc::new(TwoCards(std::sync::Mutex::new(Vec::new())));
    // Not offered yet: not here.
    let code = b.run.new_code(now()).unwrap();
    let (_, admin) = call(
        &b.app,
        "POST",
        "/v1/first-run/admin",
        None,
        &admin_body(&code, "Anna", PASSWORD),
    )
    .await;
    let token = admin["token"].as_str().unwrap().to_owned();
    assert_eq!(
        call(&b.app, "GET", "/v1/first-run/plugins", Some(&token), "")
            .await
            .0,
        404
    );
    b.app.offer_plugins(plugins.clone());
    // Only the admin.
    assert_eq!(
        call(&b.app, "GET", "/v1/first-run/plugins", None, "")
            .await
            .0,
        401
    );
    let (status, offered) = call(&b.app, "GET", "/v1/first-run/plugins", Some(&token), "").await;
    assert_eq!(status, 200);
    assert_eq!(offered["plugins"].as_array().unwrap().len(), 2);
    assert_eq!(offered["plugins"][0]["ticked"], true);
    // A package twice, or not a list: refused, nothing installed.
    let many = r#"{"install":["reader","sender","reader"]}"#;
    assert_eq!(
        call(&b.app, "POST", "/v1/first-run/plugins", Some(&token), many)
            .await
            .0,
        400
    );
    assert_eq!(
        call(
            &b.app,
            "POST",
            "/v1/first-run/plugins",
            Some(&token),
            r#"{"install":"reader"}"#
        )
        .await
        .0,
        400
    );
    // No job yet.
    assert_eq!(
        call(&b.app, "GET", "/v1/first-run/plugins/job", Some(&token), "")
            .await
            .0,
        404
    );
    // Not offered: the job says so, with the reason; nothing installed.
    let (status, _) = call(
        &b.app,
        "POST",
        "/v1/first-run/plugins",
        Some(&token),
        r#"{"install":["other"]}"#,
    )
    .await;
    assert_eq!(status, 202);
    let job = job_done(&b.app, &token).await;
    assert_eq!(outcomes(&job), [("other".into(), "refused".into())]);
    assert_eq!(job["results"][0]["reason"], "not offered");
    assert!(plugins.0.lock().unwrap().is_empty());
    let (status, started) = call(
        &b.app,
        "POST",
        "/v1/first-run/plugins",
        Some(&token),
        r#"{"install":["reader"]}"#,
    )
    .await;
    assert_eq!(status, 202);
    assert_eq!(started["results"][0]["id"], "reader");
    let job = job_done(&b.app, &token).await;
    assert_eq!(outcomes(&job), [("reader".into(), "installed".into())]);
    assert_ne!(job["job"], serde_json::Value::Null);
    // After the end: gone, as every first-run route.
    call(&b.app, "POST", "/v1/first-run/recovery", Some(&token), "").await;
    assert_eq!(
        call(
            &b.app,
            "POST",
            "/v1/first-run/finish",
            Some(&token),
            r#"{"stored":true}"#
        )
        .await
        .0,
        200
    );
    assert_eq!(
        call(&b.app, "GET", "/v1/first-run/plugins", Some(&token), "")
            .await
            .0,
        410
    );
    assert_eq!(
        call(
            &b.app,
            "POST",
            "/v1/first-run/plugins",
            Some(&token),
            r#"{"install":["sender"]}"#
        )
        .await
        .0,
        410
    );
    assert_eq!(plugins.0.lock().unwrap().as_slice(), ["reader"]);
}

/// Five packages that install slowly (held until released); `broken` fails with its reason.
struct Slow {
    gate: std::sync::Mutex<bool>,
    open: std::sync::Condvar,
    installed: std::sync::Mutex<Vec<String>>,
}
impl Plugins for Slow {
    fn offer(&self) -> Result<Vec<PluginCard>, String> {
        Ok(["a", "b", "broken", "c", "d"]
            .iter()
            .map(|id| PluginCard {
                id: (*id).into(),
                version: "1.0.0".into(),
                group: "plant".into(),
                description: String::new(),
                icon: vec![],
                tags: vec![],
                ticked: true,
                installed: false,
            })
            .collect())
    }
    fn install(&self, ids: &[String], each: &mut dyn FnMut(PluginResult)) {
        let mut open = self.gate.lock().unwrap();
        while !*open {
            open = self.open.wait(open).unwrap();
        }
        drop(open);
        for id in ids {
            if id == "broken" {
                each(PluginResult {
                    id: id.clone(),
                    result: Outcome::Failed,
                    reason: Some("the program file cannot be copied".into()),
                });
            } else {
                self.installed.lock().unwrap().push(id.clone());
                each(PluginResult {
                    id: id.clone(),
                    result: Outcome::Installed,
                    reason: None,
                });
            }
        }
    }
}

/// The Windows installer's case: installing takes longer than a call may, so the answer is a
/// job at once; asking again answers the same job; the end waits for it; one package failing
/// is reported with its reason and the others are installed.
#[tokio::test]
async fn installing_is_a_job_answered_at_once_one_failure_reported_the_rest_installed() {
    let b = a_box(Some("operator"));
    let slow = Arc::new(Slow {
        gate: std::sync::Mutex::new(false),
        open: std::sync::Condvar::new(),
        installed: std::sync::Mutex::new(Vec::new()),
    });
    b.app.offer_plugins(slow.clone());
    let code = b.run.new_code(now()).unwrap();
    let (_, admin) = call(
        &b.app,
        "POST",
        "/v1/first-run/admin",
        None,
        &admin_body(&code, "Anna", PASSWORD),
    )
    .await;
    let token = admin["token"].as_str().unwrap().to_owned();
    let five = r#"{"install":["a","b","broken","c","d"]}"#;
    let (status, first) = call(&b.app, "POST", "/v1/first-run/plugins", Some(&token), five).await;
    assert_eq!(status, 202, "{first}");
    assert_eq!(first["done"], false);
    assert!(
        outcomes(&first).iter().all(|(_, o)| o == "waiting"),
        "{first}"
    );
    // Asked again while it runs: the same job, nothing more started.
    let (status, again) = call(
        &b.app,
        "POST",
        "/v1/first-run/plugins",
        Some(&token),
        r#"{"install":["a"]}"#,
    )
    .await;
    assert_eq!((status, &again["job"]), (202, &first["job"]));
    // The end waits for the install.
    call(&b.app, "POST", "/v1/first-run/recovery", Some(&token), "").await;
    let (status, refused) = call(
        &b.app,
        "POST",
        "/v1/first-run/finish",
        Some(&token),
        r#"{"stored":true}"#,
    )
    .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (409, Some("installing"))
    );
    *slow.gate.lock().unwrap() = true;
    slow.open.notify_all();
    let job = job_done(&b.app, &token).await;
    assert_eq!(job["job"], first["job"]);
    assert_eq!(
        outcomes(&job),
        [
            ("a".into(), "installed".into()),
            ("b".into(), "installed".into()),
            ("broken".into(), "failed".into()),
            ("c".into(), "installed".into()),
            ("d".into(), "installed".into()),
        ]
    );
    assert_eq!(
        job["results"][2]["reason"],
        "the program file cannot be copied"
    );
    assert_eq!(slow.installed.lock().unwrap().len(), 4);
    assert_eq!(
        call(
            &b.app,
            "POST",
            "/v1/first-run/finish",
            Some(&token),
            r#"{"stored":true}"#
        )
        .await
        .0,
        200
    );
}

/// An installer that panics part-way: the job still ends, each package not reached failed.
struct Panics;
impl Plugins for Panics {
    fn offer(&self) -> Result<Vec<PluginCard>, String> {
        Ok(vec![])
    }
    fn install(&self, ids: &[String], each: &mut dyn FnMut(PluginResult)) {
        each(PluginResult {
            id: ids[0].clone(),
            result: Outcome::Installed,
            reason: None,
        });
        panic!("installer fixture stops");
    }
}

#[tokio::test]
async fn an_install_that_stops_still_ends_its_job_with_every_package_answered() {
    let b = a_box(Some("operator"));
    b.app.offer_plugins(Arc::new(Panics));
    let code = b.run.new_code(now()).unwrap();
    let (_, admin) = call(
        &b.app,
        "POST",
        "/v1/first-run/admin",
        None,
        &admin_body(&code, "Anna", PASSWORD),
    )
    .await;
    let token = admin["token"].as_str().unwrap().to_owned();
    let (status, _) = call(
        &b.app,
        "POST",
        "/v1/first-run/plugins",
        Some(&token),
        r#"{"install":["a","b"]}"#,
    )
    .await;
    assert_eq!(status, 202);
    let job = job_done(&b.app, &token).await;
    assert_eq!(
        outcomes(&job),
        [
            ("a".into(), "installed".into()),
            ("b".into(), "failed".into())
        ]
    );
    assert_eq!(
        job["results"][1]["reason"],
        "the install stopped before this package"
    );
}
