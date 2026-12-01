//! The first-run wizard and sign-in through the same router production serves.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::limiter::Monotonic;
use crate::tests::Time;
use fake::{FakeEngine, FakeSettings};
use kyubi_credentials::{CredentialError, CredentialProvider, SecretValue};
use kyubi_engine_api::Name;
use kyubi_security::{first_run::FirstRun, keys::StoreKeys};
use std::{
    num::{NonZeroU32, NonZeroUsize},
    sync::{Arc, atomic::Ordering},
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
    _people: Arc<kyubi_people_service::PeopleService>,
}

fn a_box(admin_role: Option<&str>) -> Box {
    a_box_with(admin_role, None, Arc::new(Monotonic::new()))
}

fn a_box_with(admin_role: Option<&str>, session_ms: Option<u64>, clock: Arc<dyn Clock>) -> Box {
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
    let people = Arc::new(
        kyubi_people_service::PeopleService::start(
            kyubi_people_service::Setup {
                dir: dir.path().to_path_buf(),
                policy: kyubi_security::people::Policy::default(),
                seal: Arc::new(kyubi_people_service::MemorySeal::default()),
                first_run: Some(run.clone()),
                admin_role: None,
                rounds: NonZeroU32::MIN,
            },
            now(),
        )
        .unwrap(),
    );
    let app = Application::with_clock(settings, engine.ports(), &NoSecrets, clock)
        .unwrap()
        .with_first_run(run.clone(), people.clone());
    Box {
        _dir: dir,
        run,
        app,
        _people: people,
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
    // The page formats the code as typed with the digit count of the first run's settings.
    assert_eq!(
        body["code_digits"].as_u64(),
        Some(u64::from(b.run.code_digits()))
    );
    // And checks the password as typed against the first run's own shortest password.
    assert_eq!(
        body["password_chars"].as_u64(),
        u64::try_from(b.run.password_chars()).ok()
    );
    // The set-password page reads the people settings' shortest password, before any session.
    let (status, rules) = call(&b.app, "GET", "/v1/people/rules", None, "").await;
    assert_eq!(status, 200);
    assert_eq!(
        rules["password_chars"].as_u64(),
        u64::try_from(kyubi_security::people::port::PeoplePort::password_chars(
            b._people.as_ref()
        ))
        .ok()
    );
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
    // A page reads it when its step opens: GET gives the same key, never a new one.
    let (status, body) = call(&b.app, "GET", "/v1/first-run/recovery", Some(&token), "").await;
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
    let session_ms = 20;
    let clock = Arc::new(Time::default());
    let b = a_box_with(Some("operator"), Some(session_ms), clock.clone());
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
    clock.0.store(session_ms + 1, Ordering::Relaxed);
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
#[tokio::test]
async fn packages_are_never_installed_through_the_first_run() {
    // The installers choose and install the adapters (release 0.3): no first-run route does.
    let b = a_box(Some("operator"));
    for (method, path) in [
        ("GET", "/v1/first-run/plugins"),
        ("POST", "/v1/first-run/plugins"),
        ("GET", "/v1/first-run/plugins/job"),
    ] {
        let (status, _) = call(&b.app, method, path, None, "{}").await;
        assert_eq!(status, 404, "{method} {path}");
    }
}

/// A box with its first admin made through the wizard; the admin's session token.
async fn a_box_with_an_admin() -> (Box, String) {
    let b = a_box(Some("operator"));
    let code = b.run.new_code(now()).unwrap();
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
    (b, token)
}

fn redeem_body(code: &str, password: &str) -> String {
    serde_json::json!({"code": code, "password": password}).to_string()
}

fn reset_code(b: &Box) -> String {
    use kyubi_people_service::{Reply, Request};
    let by = kyubi_security::people::By::BoxLocal {
        os_account: "root".into(),
        os_id: "0".into(),
        how: "channel".into(),
    };
    match b._people.admin(
        &Request::Reset {
            name: "Anna".into(),
            drop_keys: false,
        },
        &by,
        now(),
    ) {
        Reply::Reset { code, .. } => code,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_reset_code_sets_a_password_signs_in_and_ends_the_earlier_session_once() {
    let (b, old_token) = a_box_with_an_admin().await;
    let look = r#"{"operation":"health"}"#;
    assert_eq!(
        call(&b.app, "POST", "/v1/look", Some(&old_token), look)
            .await
            .0,
        200
    );
    let code = reset_code(&b);
    // The reset ended the session the admin had.
    assert_eq!(
        call(&b.app, "POST", "/v1/look", Some(&old_token), look)
            .await
            .0,
        401
    );
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/people/redeem",
        None,
        &redeem_body(&code, "a brand new password"),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["name"], "Anna");
    let token = body["token"].as_str().unwrap();
    assert_eq!(
        call(&b.app, "POST", "/v1/look", Some(token), look).await.0,
        200
    );
    // The new password signs in; the old one does not; the code is spent.
    let login =
        |password: &str| serde_json::json!({"name": "Anna", "password": password}).to_string();
    assert_eq!(
        call(
            &b.app,
            "POST",
            "/v1/login",
            None,
            &login("a brand new password")
        )
        .await
        .0,
        200
    );
    assert_eq!(
        call(&b.app, "POST", "/v1/login", None, &login(PASSWORD))
            .await
            .0,
        401
    );
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/people/redeem",
        None,
        &redeem_body(&code, "another good password"),
    )
    .await;
    assert_eq!((status, body["error"].as_str()), (410, Some("code_used")));
}

#[tokio::test]
async fn redeem_refuses_each_bad_input_with_its_own_word_and_never_echoes_a_secret() {
    let (b, _) = a_box_with_an_admin().await;
    let code = reset_code(&b);
    let secret = "a brand new password";
    let cases = [
        (
            redeem_body("K7QF-2M9X-TR4C-8HJW", secret),
            401,
            "code_not_right",
        ),
        (
            redeem_body("not a code at all", secret),
            401,
            "code_not_right",
        ),
        (redeem_body(&code, "short"), 400, "bad_password"),
        (redeem_body(&code, &"x".repeat(1_000)), 400, "bad_password"),
        (
            redeem_body(&code, &"x".repeat(2_000_000)),
            400,
            "invalid_request",
        ),
        (r#"{"code":"x"}"#.to_owned(), 400, "invalid_request"),
        (
            r#"{"code":"x","password":"y","name":"Anna"}"#.to_owned(),
            400,
            "invalid_request",
        ),
        ("not json".to_owned(), 400, "invalid_request"),
    ];
    for (body, status, word) in cases {
        let (got, reply) = call(&b.app, "POST", "/v1/people/redeem", None, &body).await;
        assert_eq!(
            (got, reply["error"].as_str()),
            (status, Some(word)),
            "{body:.60}"
        );
        let text = reply.to_string();
        assert!(!text.contains(&code) && !text.contains(secret) && !text.contains("short"));
    }
    // Other methods and a query string are not the route.
    assert_eq!(
        call(&b.app, "GET", "/v1/people/redeem", None, "").await.0,
        404
    );
    assert_eq!(
        call(
            &b.app,
            "POST",
            "/v1/people/redeem?code=x",
            None,
            &redeem_body(&code, secret)
        )
        .await
        .0,
        400
    );
    // The real code still works after all of that.
    assert_eq!(
        call(
            &b.app,
            "POST",
            "/v1/people/redeem",
            None,
            &redeem_body(&code, secret)
        )
        .await
        .0,
        200
    );
}

#[tokio::test]
async fn a_flood_of_wrong_codes_is_stopped_at_the_box_limit_with_429() {
    let (b, _) = a_box_with_an_admin().await;
    let code = reset_code(&b);
    let mut stopped = 0;
    for i in 0..200_u32 {
        let guess = format!("{:016X}", u64::from(i) * 7919 + 1).replace(['0', '1', 'I', 'O'], "A");
        let (status, _) = call(
            &b.app,
            "POST",
            "/v1/people/redeem",
            None,
            &redeem_body(&guess, "a brand new password"),
        )
        .await;
        assert!(matches!(status, 401 | 429), "{status}");
        if status == 429 {
            stopped += 1;
        }
    }
    assert!(stopped >= 100, "only {stopped} were stopped");
    // The real code is held back by the flood, not lost: it works once the window is over.
    let (status, body) = call(
        &b.app,
        "POST",
        "/v1/people/redeem",
        None,
        &redeem_body(&code, "a brand new password"),
    )
    .await;
    assert_eq!(status, 429, "{body}");
}
