//! Complete boundary tests use the same guarded listener/handler as production.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use fake::{FakeEngine, FakeSettings};
use kyubi_credentials::{CredentialError, CredentialProvider, SecretValue};
use kyubi_engine_api::*;
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
const ALICE: &str = "ALICE_TEST_TOKEN_DO_NOT_LOG";
const BOB: &str = "BOB_TEST_TOKEN_DO_NOT_LOG";
#[derive(Clone)]
struct Secrets(BTreeMap<String, String>);
impl Secrets {
    fn new() -> Self {
        Self(BTreeMap::from([
            ("test:alice".into(), ALICE.into()),
            ("test:bob".into(), BOB.into()),
        ]))
    }
}
impl CredentialProvider for Secrets {
    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        SecretValue::new(
            self.0
                .get(reference)
                .ok_or(CredentialError::Unavailable)?
                .clone(),
            limit,
        )
    }
}
#[derive(Default)]
pub(super) struct Time(pub(super) AtomicU64);
impl Clock for Time {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}
fn settings() -> settings::Settings {
    let mut s = settings::Settings::bundled().unwrap();
    s.bind = "127.0.0.1:0".parse().unwrap();
    s.identities = vec![
        settings::Identity {
            person: Name::new("alice").unwrap(),
            role: Name::new("operator").unwrap(),
            reference: "test:alice".into(),
        },
        settings::Identity {
            person: Name::new("bob").unwrap(),
            role: Name::new("observer").unwrap(),
            reference: "test:bob".into(),
        },
    ];
    s
}
fn caller(person: &str) -> Caller {
    Caller {
        person: Some(Name::new(person).unwrap()),
        role: Some(
            Name::new(if person == "alice" {
                "operator"
            } else {
                "observer"
            })
            .unwrap(),
        ),
    }
}
fn engine() -> Arc<FakeEngine> {
    FakeEngine::new(FakeSettings::bundled().unwrap()).unwrap()
}
async fn request(
    app: &Application,
    path: &str,
    token: Option<&str>,
    body: &str,
) -> axum::response::Response {
    use tower::ServiceExt;
    let mut request = axum::http::Request::builder()
        .method("POST")
        .uri(path)
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header(
            "authorization",
            kyubi_http_authorization::bearer(token).unwrap(),
        );
    }
    app.router()
        .oneshot(
            request
                .body(axum::body::Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
}
#[tokio::test]
async fn public_engine_contract_suite_runs_unchanged_over_all_five_fake_views() {
    let engine = engine();
    let cfg = settings();
    let budget = ReadBudget {
        calls: cfg.limits.per_caller,
        items: cfg.limits.page_items,
        bytes: cfg.limits.reply_bytes,
    };
    conformance::look(
        engine.as_ref(),
        &caller("alice"),
        budget,
        &engine.cases().unwrap(),
    )
    .await
    .unwrap();
    conformance::unknown_review(
        engine.as_ref(),
        &caller("alice"),
        Digest(kyubi_core::Hash32::from_bytes([99; 32])),
    )
    .await
    .unwrap();
}
#[tokio::test]
async fn thousand_http_look_requests_throttle_one_person_while_another_is_served() {
    let engine = engine();
    let app = Application::with_clock(
        settings(),
        engine.ports(),
        &Secrets::new(),
        Arc::new(Time::default()),
    )
    .unwrap();
    let mut accepted = 0;
    let mut refused = 0;
    for _ in 0..1000 {
        let response = request(&app, "/v1/look", Some(ALICE), r#"{"operation":"health"}"#).await;
        match response.status().as_u16() {
            200 => accepted += 1,
            429 => {
                let bytes = axum::body::to_bytes(response.into_body(), 4096)
                    .await
                    .unwrap();
                assert!(String::from_utf8_lossy(&bytes).contains("try later"));
                refused += 1;
            }
            other => panic!("unexpected {other}"),
        }
    }
    assert_eq!(accepted, 100);
    assert_eq!(refused, 900);
    assert_eq!(
        request(&app, "/v1/look", Some(BOB), r#"{"operation":"health"}"#)
            .await
            .status(),
        200
    );
    assert_eq!(engine.audit_calls(), 900);
    assert_eq!(engine.audits().unwrap().len(), 900);
    assert_eq!(app.usage().caller_slots, 2);
    assert_eq!(app.usage().calls, 0);
    assert_eq!(engine.read_calls(), 101);
}

struct Live {
    address: std::net::SocketAddr,
    monitor: Application,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<Result<(), settings::StartError>>>,
}
impl Drop for Live {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}
impl Live {
    async fn new(settings: settings::Settings, engine: Arc<FakeEngine>, secrets: &Secrets) -> Self {
        let server = Server::bind(settings, engine.ports(), Arc::new(secrets.clone()))
            .await
            .unwrap();
        let address = server.local_addr().unwrap();
        let monitor = server.monitor();
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(server.serve(async {
            let _ = stopped.await;
        }));
        Self {
            address,
            monitor,
            stop: Some(stop),
            task: Some(task),
        }
    }
    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }
    async fn shutdown(mut self) {
        let _ = self.stop.take().unwrap().send(());
        self.task.take().unwrap().await.unwrap().unwrap();
    }
}
fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .tls_backend_preconfigured(
            kyubi_protocol::http_client_config(kyubi_protocol::HttpTrust::Platform, None).unwrap(),
        )
        .no_proxy()
        .build()
        .unwrap()
}
async fn wait_for(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !condition() {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
}
async fn raw(address: std::net::SocketAddr, bytes: &[u8]) -> Vec<u8> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let mut socket = tokio::net::TcpStream::connect(address).await.unwrap();
        socket.write_all(bytes).await.unwrap();
        let mut response = Vec::new();
        socket.read_to_end(&mut response).await.unwrap();
        response
    })
    .await
    .unwrap()
}
#[tokio::test]
async fn all_look_views_work_over_the_real_listener_with_exact_evidence_and_caller() {
    let engine = engine();
    let live = Live::new(settings(), engine.clone(), &Secrets::new()).await;
    let client = client();
    for case in engine.cases().unwrap() {
        let response = client
            .post(live.url("/v1/look"))
            .bearer_auth(ALICE)
            .json(&case.query)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let value: serde_json::Value = response.json().await.unwrap();
        match case.expected {
            LookReply::Sites(page) => assert_eq!(value, serde_json::to_value(page).unwrap()),
            LookReply::Status(s) => {
                assert_eq!(value["raw_head"], s.raw_head.map(|n| n.get()).unwrap());
                assert_eq!(value["sealed_values"], s.sealed_values);
                assert_eq!(value["sealed_payload_bytes"], s.sealed_payload_bytes);
                assert_eq!(value["sources"][0]["device"], s.sources[0].device.as_str());
                assert_eq!(value["sources"][0]["peer_versions"], serde_json::json!([]));
            }
            LookReply::Health(h) => {
                assert_eq!(value, serde_json::to_value(h).unwrap());
            }
            LookReply::Lag(l) => {
                assert_eq!(value, serde_json::to_value(l).unwrap());
            }
            LookReply::Alarms(p) => {
                assert_eq!(value["items"].as_array().unwrap().len(), p.items.len());
                assert!(
                    value["items"][0]["kind"]
                        .as_str()
                        .unwrap()
                        .contains("Historical simulator alarm")
                );
            }
            LookReply::Log(p) => {
                assert_eq!(value, serde_json::to_value(&p).unwrap());
                for row in p.items {
                    kyubi_core::Envelope::decode(&row.envelope).unwrap();
                }
            }
            other => panic!("the fake has no case for {other:?}"),
        }
    }
    assert_eq!(engine.last_caller().unwrap(), Some(caller("alice")));
    assert_eq!(engine.audit_calls(), 0);
    let response = client
        .get(live.url("/health"))
        .bearer_auth(ALICE)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let first = LookQuery::ReadLog {
        query: ReadLog {
            cursor: None,
            log: LogName(kyubi_core::testing::sample_log()),
            since: std::num::NonZeroU64::MIN,
            limit: NonZeroUsize::MIN,
        },
    };
    let value: Page<LogEntry> = client
        .post(live.url("/v1/look"))
        .bearer_auth(ALICE)
        .json(&first)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let second = LookQuery::ReadLog {
        query: ReadLog {
            cursor: value.next,
            log: LogName(kyubi_core::testing::sample_log()),
            since: std::num::NonZeroU64::MIN,
            limit: NonZeroUsize::MIN,
        },
    };
    let next: Page<LogEntry> = client
        .post(live.url("/v1/look"))
        .bearer_auth(ALICE)
        .json(&second)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        kyubi_core::Envelope::decode(&next.items[0].envelope)
            .unwrap()
            .id()
            .get(),
        2
    );
    live.shutdown().await;
}
#[tokio::test]
async fn every_hostile_request_is_refused_and_audited_without_submitted_secrets() {
    let engine = engine();
    let mut cfg = settings();
    cfg.roles.insert(Name::new("no-access").unwrap(), vec![]);
    cfg.identities[1].role = Name::new("no-access").unwrap();
    let app = Application::new(cfg, engine.ports(), &Secrets::new()).unwrap();
    for (path, token, input, status) in [
        ("/v1/look", None, r#"{"operation":"status"}"#, 401),
        (
            "/v1/look",
            Some("FORGED_TEST_TOKEN"),
            r#"{"operation":"status"}"#,
            401,
        ),
        ("/v1/look", Some(BOB), r#"{"operation":"status"}"#, 403),
        ("/v1/look", Some(ALICE), "{", 400),
        (
            "/v1/look",
            Some(ALICE),
            r#"{"operation":"status","write":true}"#,
            400,
        ),
        ("/v1/../look", Some(ALICE), r#"{"operation":"status"}"#, 400),
        (
            "/v1/%2e%2e/look",
            Some(ALICE),
            r#"{"operation":"status"}"#,
            400,
        ),
    ] {
        let before = engine.audit_calls();
        assert_eq!(request(&app, path, token, input).await.status(), status);
        assert_eq!(engine.audit_calls(), before + 1);
    }
    let huge = "x".repeat(10 * 1024 * 1024);
    let before = engine.audit_calls();
    assert_eq!(
        request(&app, "/v1/look", Some(ALICE), &huge).await.status(),
        413
    );
    assert_eq!(engine.audit_calls(), before + 1);
    let never = Apply {
        digest: Digest(kyubi_core::Hash32::from_bytes([0; 32])),
        approvals: vec![],
        signature: None,
    };
    assert_eq!(
        request(
            &app,
            "/v1/run/apply",
            Some(ALICE),
            &serde_json::to_string(&never).unwrap()
        )
        .await
        .status(),
        409
    );
    let audits = engine.audits().unwrap();
    assert!(audits.iter().any(|a| a.decision
        == AuditDecision::Refused {
            error: Error::UnknownReview
        }));
    let captured = serde_json::to_string(&audits).unwrap();
    for secret in [ALICE, BOB, "FORGED_TEST_TOKEN"] {
        assert!(!captured.contains(secret));
    }
    assert_eq!(engine.read_calls(), 0);
    assert_eq!(engine.review_calls(), 1);
    assert_eq!(
        request(
            &app,
            "/v1/act/apply",
            Some(ALICE),
            &serde_json::to_string(&never).unwrap()
        )
        .await
        .status(),
        501
    );
    assert_eq!(engine.review_calls(), 1); // No command driver or acting implementation exists.
}
#[tokio::test]
async fn malformed_wire_headers_and_dot_paths_are_audited_before_the_engine_is_called() {
    let engine = engine();
    let live = Live::new(settings(), engine.clone(), &Secrets::new()).await;
    let invalid = format!(
        "GET /health HTTP/1.1\r\nHost: local\r\nAuthorization: Bearer {ALICE}\rBROKEN\r\n\r\n"
    );
    let response = raw(live.address, invalid.as_bytes()).await;
    assert!(response.starts_with(b"HTTP/1.1 400"));
    let dot = format!(
        "POST /v1/../look HTTP/1.1\r\nHost: local\r\nAuthorization: Bearer {ALICE}\r\nContent-Length: 0\r\n\r\n"
    );
    assert!(
        raw(live.address, dot.as_bytes())
            .await
            .starts_with(b"HTTP/1.1 400")
    );
    wait_for(|| engine.audit_calls() >= 2).await;
    assert_eq!(engine.read_calls(), 0);
    assert!(
        engine
            .audits()
            .unwrap()
            .iter()
            .all(|a| matches!(a.decision, AuditDecision::Refused { .. }))
    );
    assert_eq!(
        client()
            .get(live.url("/health"))
            .bearer_auth(ALICE)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    live.shutdown().await;
}
#[tokio::test]
async fn ten_megabyte_network_body_is_refused_and_listener_remains_usable() {
    let engine = engine();
    let live = Live::new(settings(), engine.clone(), &Secrets::new()).await;
    let client = client();
    let result = client
        .post(live.url("/v1/look"))
        .bearer_auth(ALICE)
        .body(vec![b'x'; 10 * 1024 * 1024])
        .send()
        .await;
    if let Ok(response) = result {
        assert_eq!(response.status(), 413);
    }
    wait_for(|| {
        engine.audits().unwrap().iter().any(|a| {
            a.decision
                == AuditDecision::Refused {
                    error: Error::Budget,
                }
        })
    })
    .await;
    assert_eq!(engine.read_calls(), 0);
    assert_eq!(
        client
            .get(live.url("/health"))
            .bearer_auth(ALICE)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    live.shutdown().await;
}
#[tokio::test]
async fn a_hung_engine_call_times_out_and_another_caller_still_works() {
    let engine = engine();
    engine.hang_for(Some(Name::new("alice").unwrap())).unwrap();
    let mut cfg = settings();
    cfg.limits.call_timeout_ms = NonZeroU64::new(20).unwrap();
    let live = Live::new(cfg, engine.clone(), &Secrets::new()).await;
    let client = client();
    let response = client
        .get(live.url("/health"))
        .bearer_auth(ALICE)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 504);
    assert!(response.text().await.unwrap().contains("time limit"));
    assert_eq!(live.monitor.usage().calls, 0);
    assert_eq!(
        client
            .get(live.url("/health"))
            .bearer_auth(BOB)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert!(engine.audits().unwrap().iter().any(|a| a.decision
        == AuditDecision::Refused {
            error: Error::Timeout
        }));
    live.shutdown().await;
}
#[tokio::test]
async fn aborting_the_door_does_not_stop_engine_owned_work_or_expose_a_foreign_job() {
    let engine = engine();
    let job = engine.start_job(caller("alice")).unwrap();
    let mut live = Live::new(settings(), engine.clone(), &Secrets::new()).await;
    let response = client()
        .post(live.url("/v1/jobs/progress"))
        .bearer_auth(BOB)
        .json(&job)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
    live.task.as_ref().unwrap().abort();
    assert!(live.task.take().unwrap().await.is_err());
    let owner = caller("alice");
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if matches!(
                engine.progress(&owner, &job).await.unwrap(),
                Progress::Complete { .. }
            ) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        engine.progress(&caller("bob"), &job).await,
        Err(Error::NotFound)
    );
    wait_for(|| live.monitor.usage().io_tasks == 0).await;
}
#[tokio::test]
async fn unavailable_or_full_audit_capture_refuses_changes_and_never_grows_a_buffer() {
    let mut limits = FakeSettings::bundled().unwrap();
    limits.audit_entries = NonZeroUsize::new(4).unwrap();
    let engine = FakeEngine::new(limits).unwrap();
    let app = Application::with_clock(
        settings(),
        engine.ports(),
        &Secrets::new(),
        Arc::new(Time::default()),
    )
    .unwrap();
    engine.refuse_audits(true);
    let input = r#"{"operation":"start","profile":"demo"}"#;
    assert_eq!(
        request(&app, "/v1/run/review", Some(ALICE), input)
            .await
            .status(),
        503
    );
    assert_eq!(engine.review_calls(), 0);
    engine.refuse_audits(false);
    for _ in 0..1000 {
        let response = request(&app, "/v1/look", Some("unrecognized-token"), "{}").await;
        assert!(matches!(response.status().as_u16(), 401 | 503));
    }
    assert_eq!(engine.audits().unwrap().len(), 4);
    assert_eq!(app.usage().caller_slots, 2);
    assert_eq!(app.usage().calls, 0);
    assert_eq!(engine.review_calls(), 0);
}
#[tokio::test]
async fn completed_http_tasks_are_reaped_under_sustained_connections() {
    let engine = engine();
    let mut cfg = settings();
    cfg.limits.calls_per_window = std::num::NonZeroU32::new(2000).unwrap();
    let maximum = cfg.limits.connections.get();
    let live = Live::new(cfg, engine, &Secrets::new()).await;
    let client = client();
    for _ in 0..1000 {
        assert_eq!(
            client
                .get(live.url("/health"))
                .bearer_auth(ALICE)
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        assert!(live.monitor.usage().io_tasks <= maximum + 1);
    }
    wait_for(|| live.monitor.usage().io_tasks == 0).await;
    assert_eq!(live.monitor.usage().connections, 0);
    live.shutdown().await;
}

#[tokio::test]
async fn a_slow_flood_cannot_take_the_other_callers_engine_slots() {
    let engine = engine();
    engine.hang_for(Some(Name::new("alice").unwrap())).unwrap();
    let mut cfg = settings();
    cfg.limits.call_timeout_ms = NonZeroU64::new(1000).unwrap();
    let expected = cfg.limits.per_caller.get();
    let app = Application::new(cfg, engine.ports(), &Secrets::new()).unwrap();
    let mut calls = tokio::task::JoinSet::new();
    for _ in 0..expected + 4 {
        let app = app.clone();
        calls.spawn(async move {
            request(&app, "/v1/look", Some(ALICE), r#"{"operation":"health"}"#)
                .await
                .status()
        });
    }
    wait_for(|| app.usage().calls == expected).await;
    assert_eq!(
        request(&app, "/v1/look", Some(BOB), r#"{"operation":"health"}"#)
            .await
            .status(),
        200
    );
    assert_eq!(app.usage().calls, expected);
    calls.abort_all();
    while calls.join_next().await.is_some() {}
    assert_eq!(app.usage().calls, 0);
}
#[tokio::test]
async fn several_tokens_for_one_person_share_the_same_rate_and_concurrency_budget() {
    let engine = engine();
    let mut cfg = settings();
    cfg.identities.push(settings::Identity {
        person: Name::new("alice").unwrap(),
        role: Name::new("operator").unwrap(),
        reference: "test:alice-second".into(),
    });
    let mut secrets = Secrets::new();
    secrets
        .0
        .insert("test:alice-second".into(), "SECOND_ALICE_TEST_TOKEN".into());
    let app =
        Application::with_clock(cfg, engine.ports(), &secrets, Arc::new(Time::default())).unwrap();
    for _ in 0..100 {
        assert_eq!(
            request(&app, "/v1/look", Some(ALICE), r#"{"operation":"health"}"#)
                .await
                .status(),
            200
        );
    }
    assert_eq!(
        request(
            &app,
            "/v1/look",
            Some("SECOND_ALICE_TEST_TOKEN"),
            r#"{"operation":"health"}"#
        )
        .await
        .status(),
        429
    );
    assert_eq!(app.usage().caller_slots, 2);
}
fn certificate() -> (String, String, Vec<u8>) {
    use kyubi_security::issue::{Identity, KeyUsages, Request};
    let now = std::time::SystemTime::now();
    let identity = Identity::issue(
        &Request {
            subject: "CN=localhost",
            not_before: now - std::time::Duration::from_secs(3600),
            not_after: now + std::time::Duration::from_secs(86400),
            serial: 1,
            ca: false,
            key_usage: KeyUsages::DigitalSignature | KeyUsages::KeyEncipherment,
            extended: &["1.3.6.1.5.5.7.3.1"],
            dns: &[],
            ips: &[std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)],
            uris: &[],
        },
        2048,
        None,
    )
    .unwrap();
    (
        identity.certificate_pem().unwrap(),
        identity.private_key_pem().unwrap().to_string(),
        identity.certificate_der().to_vec(),
    )
}
#[tokio::test]
async fn real_tls_requires_the_pinned_fixture_certificate_and_still_requires_login() {
    let dir = tempfile::tempdir().unwrap();
    let (certificate, key, _der) = certificate();
    let cert_path = dir.path().join("public.pem");
    std::fs::write(&cert_path, &certificate).unwrap();
    let mut cfg = settings();
    cfg.tls = Some(settings::Tls {
        client_ca: None,
        certificate: cert_path,
        private_key_reference: "test:key".into(),
    });
    let mut secrets = Secrets::new();
    secrets.0.insert("test:key".into(), key);
    let engine = engine();
    let live = Live::new(cfg, engine.clone(), &secrets).await;
    let client = reqwest::Client::builder()
        .tls_backend_preconfigured(
            kyubi_protocol::http_client_config(
                kyubi_protocol::HttpTrust::PlatformPlus(&[certificate.as_bytes().to_vec()]),
                None,
            )
            .unwrap(),
        )
        .no_proxy()
        .build()
        .unwrap();
    let url = format!("https://{}/health", live.address);
    assert_eq!(client.get(&url).send().await.unwrap().status(), 401);
    assert_eq!(
        client
            .get(&url)
            .bearer_auth(ALICE)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert!(
        super::tests::client()
            .get(&url)
            .bearer_auth(ALICE)
            .send()
            .await
            .is_err()
    );
    let reads = engine.read_calls();
    let plaintext = b"GET /health HTTP/1.1\r\nHost: local\r\n\r\n";
    let response = raw(live.address, plaintext).await;
    assert!(!response.starts_with(b"HTTP/1.1 200"));
    assert_eq!(engine.read_calls(), reads);
    live.shutdown().await;
}

#[tokio::test]
async fn insecure_remote_start_is_refused_before_any_listener_is_opened() {
    let engine = engine();
    let mut cfg = settings();
    cfg.bind = "0.0.0.0:0".parse().unwrap();
    assert!(matches!(
        Server::bind(cfg.clone(), engine.ports(), Arc::new(Secrets::new())).await,
        Err(settings::StartError::RemoteSecurity)
    ));
    cfg.tls = Some(settings::Tls {
        client_ca: None,
        certificate: "does-not-need-to-exist.pem".into(),
        private_key_reference: "test:key".into(),
    });
    cfg.login_required = false;
    assert!(matches!(
        Server::bind(cfg, engine.ports(), Arc::new(Secrets::new())).await,
        Err(settings::StartError::RemoteSecurity)
    ));
}

struct BadRead {
    oversized: bool,
}
#[async_trait::async_trait]
impl Look for BadRead {
    async fn look(&self, _: &Caller, _: LookQuery, budget: ReadBudget) -> Result<LookReply, Error> {
        if self.oversized {
            Ok(LookReply::Lag(vec![Lag {
                reader: Name::new("x".repeat(budget.bytes.get()))?,
                records: None,
            }]))
        } else {
            Ok(LookReply::Health(Health {
                state: HealthState::Healthy,
                at_ms: 0,
            }))
        }
    }
}
#[tokio::test]
async fn invalid_or_oversized_engine_replies_are_refused_without_partial_output() {
    for (oversized, query, status) in [
        (false, r#"{"operation":"status"}"#, 503),
        (true, r#"{"operation":"lag"}"#, 413),
    ] {
        let engine = engine();
        let mut ports = engine.ports();
        ports.look = Arc::new(BadRead { oversized });
        let app = Application::new(settings(), ports, &Secrets::new()).unwrap();
        let response = request(&app, "/v1/look", Some(ALICE), query).await;
        assert_eq!(response.status(), status);
        let bytes = axum::body::to_bytes(response.into_body(), settings().limits.reply_bytes.get())
            .await
            .unwrap();
        let error: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(error.get("error").is_some());
        assert_eq!(engine.audits().unwrap().len(), 1);
        assert_eq!(app.usage().calls, 0);
    }
}

#[test]
fn source_retry_cause_and_next_try_are_preserved_in_status_json() {
    let evidence = engine()
        .cases()
        .unwrap()
        .into_iter()
        .find_map(|case| match case.expected {
            LookReply::Status(snapshot) => Some(snapshot),
            _ => None,
        })
        .unwrap();
    let mut snapshot = evidence;
    snapshot.sources[0].diagnostic = Some("Malformed data; retry scheduled".into());
    snapshot.sources[0].next_try = Some(kyubi_core::TimestampMs::new(12345));
    let value = serde_json::to_value(crate::wire::Reply::Look(Box::new(LookReply::Status(
        snapshot,
    ))))
    .unwrap();
    assert_eq!(
        value["sources"][0]["diagnostic"],
        "Malformed data; retry scheduled"
    );
    assert_eq!(value["sources"][0]["next_try_ms"], 12345);
}

#[tokio::test]
async fn app_files_are_served_same_origin_only_and_every_view_still_needs_a_login() {
    let engine = engine();
    let live = Live::new(settings(), engine.clone(), &Secrets::new()).await;
    for path in ["/", "/sources", "/model"] {
        let response = client().get(live.url(path)).send().await.unwrap();
        let policy = response
            .headers()
            .get("content-security-policy")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert!(policy.contains("default-src 'none'") && policy.contains("connect-src 'self'"));
        assert!(matches!(response.status().as_u16(), 200 | 503));
    }
    assert_eq!(engine.read_calls(), 0);
    let refused = client().get(live.url("/v1/look")).send().await.unwrap();
    assert_eq!(refused.status(), 401);
    let traversal = client()
        .get(live.url("/assets/../v1/look"))
        .send()
        .await
        .unwrap();
    assert_ne!(traversal.status(), 200);
    live.shutdown().await;
}

async fn json(
    app: &Application,
    path: &str,
    token: &str,
    body: serde_json::Value,
) -> (u16, serde_json::Value) {
    let response = request(app, path, Some(token), &body.to_string()).await;
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn the_fake_plant_serves_every_slice_view_and_a_confirm_changes_them() {
    let engine = engine();
    let app = Application::new(settings(), engine.ports(), &Secrets::new()).unwrap();
    let look =
        |operation: &str| serde_json::json!({"operation": operation, "after": null, "limit": 50});
    let measures = serde_json::json!({"operation": "measures", "parent": "machine", "after": null, "limit": 50});
    let (_, machines) = json(&app, "/v1/look", ALICE, look("machines")).await;
    assert_eq!(machines["total"], 0);
    let (status, _) = json(&app, "/v1/look", ALICE, measures.clone()).await;
    assert_eq!(status, 404);
    let (status, screens) = json(
        &app,
        "/v1/look",
        ALICE,
        serde_json::json!({"operation": "screens"}),
    )
    .await;
    assert_eq!(status, 200);
    assert!(screens["refresh_ms"].as_u64().unwrap() > 0);
    let (_, sources) = json(
        &app,
        "/v1/look",
        ALICE,
        serde_json::json!({"operation": "sources"}),
    )
    .await;
    assert_eq!(sources["sources"][1]["state"], "retrying");
    let (_, unsure) = json(&app, "/v1/look", ALICE, look("unsure")).await;
    let total = unsure["total"].as_u64().unwrap();
    assert_eq!(unsure["page"]["items"][0]["name"], "LIC100");
    assert!(
        !unsure["page"]["items"][0]["problems"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let items = unsure["page"]["items"].as_array().unwrap();
    for tag in items {
        let peers: Vec<_> = items
            .iter()
            .filter(|other| other["cohort"] == tag["cohort"])
            .collect();
        assert_eq!(peers.len() as u64, tag["look_alikes"].as_u64().unwrap() + 1);
        assert_eq!(peers[0]["tag"], tag["cohort"]);
    }
    let view = unsure["view"].clone();
    let lic = unsure["page"]["items"][0]["tag"].clone();
    let tt = unsure["page"]["items"][1]["tag"].clone();
    let change = |edit: serde_json::Value, view: &serde_json::Value| serde_json::json!({"resource": "mapping", "candidate": {"id": "mapping", "digest": view}, "edit": edit});
    // A tag the check would refuse cannot be confirmed as it stands.
    let (status, _) = json(
        &app,
        "/v1/context/review",
        ALICE,
        change(serde_json::json!({"edit": "confirm", "tag": lic}), &view),
    )
    .await;
    assert_eq!(status, 400);
    // Naming from behaviour: a proposal names its machine, an unknown says what a person
    // could do, and the evidence kinds are listed strongest first.
    assert_eq!(unsure["evidence"][0]["id"], "requested-start");
    let first = &unsure["page"]["items"][0];
    assert_eq!(
        (first["state"].as_str(), first["unknown"].as_str()),
        (Some("unknown"), Some("stopped"))
    );
    assert!(first["ask"].as_str().unwrap().contains("Start it"));
    let second = &unsure["page"]["items"][1];
    assert_eq!(
        (second["state"].as_str(), second["machine"].as_str()),
        (Some("proposed"), Some("press-1"))
    );
    let at = second["shifted_at_ms"].as_i64().unwrap();
    // A confirmation needs a listed evidence kind; one that needs a shift needs it seen after
    // the person was asked; an unknown machine has nothing to confirm.
    for (edit, expected) in [
        (serde_json::json!({"edit": "confirm", "tag": tt}), 400),
        (
            serde_json::json!({"edit": "confirm", "tag": tt, "evidence": "made-up"}),
            400,
        ),
        (
            serde_json::json!({"edit": "confirm", "tag": tt, "evidence": "requested-start"}),
            400,
        ),
        (
            serde_json::json!({"edit": "confirm", "tag": tt, "evidence": "requested-start", "asked_at_ms": at + 1}),
            400,
        ),
        (
            serde_json::json!({"edit": "confirm", "tag": tt, "evidence": "requested-start", "asked_at_ms": at}),
            200,
        ),
        (
            serde_json::json!({"edit": "confirm_sure", "machine": "'; DROP TABLE tags;--", "evidence": "drawing"}),
            404,
        ),
        (
            serde_json::json!({"edit": "confirm_sure", "machine": "press-1"}),
            400,
        ),
        (
            serde_json::json!({"edit": "reject", "tag": tt, "reason": " "}),
            400,
        ),
        (
            serde_json::json!({"edit": "maintenance", "machine": "press-1"}),
            404,
        ),
    ] {
        let (status, _) = json(
            &app,
            "/v1/context/review",
            ALICE,
            change(edit.clone(), &view),
        )
        .await;
        assert_eq!(status, expected, "{edit}");
    }
    // Confirm all look-alikes, through review, apply and progress.
    let (status, review) = json(
        &app,
        "/v1/context/review",
        ALICE,
        change(
            serde_json::json!({"edit": "confirm_look_alikes", "tag": tt, "evidence": "drawing"}),
            &view,
        ),
    )
    .await;
    assert_eq!(status, 200);
    let digest = review["value"]["digest"].clone();
    let (status, _) = json(
        &app,
        "/v1/context/apply",
        BOB,
        serde_json::json!({"digest": digest, "approvals": []}),
    )
    .await;
    assert_ne!(status, 200, "a review belongs to its person");
    let (_, job) = json(
        &app,
        "/v1/context/apply",
        ALICE,
        serde_json::json!({"digest": digest, "approvals": []}),
    )
    .await;
    let (_, progress) = json(&app, "/v1/jobs/progress", ALICE, job).await;
    assert_eq!(progress["state"], "complete");
    let (_, machines) = json(&app, "/v1/look", ALICE, look("machines")).await;
    let (status, detail) = json(&app, "/v1/look", ALICE, measures).await;
    assert_eq!(status, 200);
    assert_eq!(machines["total"], 1);
    let listed = &machines["page"]["items"][0]["node"];
    assert_eq!(detail["node"]["id"], listed["id"]);
    assert_eq!(detail["node"]["label"], listed["label"]);
    assert_eq!(detail["total"], listed["measures"]);
    let (_, after) = json(&app, "/v1/look", ALICE, look("unsure")).await;
    assert_eq!(after["total"].as_u64().unwrap(), 1);
    assert!(total > 1);
    // The old view is stale now.
    let (status, refused) = json(&app, "/v1/context/review", ALICE, change(serde_json::json!({"edit": "correct", "tag": lic, "cells": {"area": "tank-farm", "equipment": "tank-1"}, "evidence": "drawing"}), &view)).await;
    assert_eq!((status, refused["error"].as_str()), (409, Some("conflict")));
    let (_, review) = json(&app, "/v1/context/review", ALICE, change(serde_json::json!({"edit": "correct", "tag": lic, "cells": {"area": "tank-farm", "equipment": "tank-1"}, "evidence": "drawing"}), &after["view"])).await;
    let (_, job) = json(
        &app,
        "/v1/context/apply",
        ALICE,
        serde_json::json!({"digest": review["value"]["digest"], "approvals": []}),
    )
    .await;
    let (_, progress) = json(&app, "/v1/jobs/progress", ALICE, job).await;
    assert_eq!(progress["state"], "complete");
    let (_, readings) = json(&app, "/v1/look", ALICE, look("readings")).await;
    assert_eq!(
        readings["page"]["items"][0]["meaning"],
        "simulated-site/tank-farm/tank-1/level"
    );
    let (_, plant) = json(
        &app,
        "/v1/look",
        ALICE,
        serde_json::json!({"operation": "plant", "parent": null, "after": null, "limit": 50}),
    )
    .await;
    assert_eq!(plant["unmapped"]["not_sure"], 0);
    let (_, words) = json(&app, "/v1/look", ALICE, look("unknown_words")).await;
    assert_eq!(words["items"][0]["word"], "glorbinator");
    // Work on a machine sends its confirmed names back for a new look; the sure ones are then
    // confirmed in one action and a turned-down one keeps its reason.
    let (_, now) = json(&app, "/v1/look", ALICE, look("unsure")).await;
    let mut view = now["view"].clone();
    for edit in [
        serde_json::json!({"edit": "maintenance", "machine": "press-1"}),
        serde_json::json!({"edit": "reject", "tag": tt, "reason": "not on this press"}),
        serde_json::json!({"edit": "confirm_sure", "machine": "press-1", "evidence": "drawing"}),
    ] {
        let (status, review) = json(
            &app,
            "/v1/context/review",
            ALICE,
            change(edit.clone(), &view),
        )
        .await;
        assert_eq!(status, 200, "{edit}");
        let (_, job) = json(
            &app,
            "/v1/context/apply",
            ALICE,
            serde_json::json!({"digest": review["value"]["digest"], "approvals": []}),
        )
        .await;
        let (_, progress) = json(&app, "/v1/jobs/progress", ALICE, job).await;
        assert_eq!(progress["state"], "complete", "{edit}");
        let (_, after) = json(&app, "/v1/look", ALICE, look("unsure")).await;
        view = after["view"].clone();
        let items = after["page"]["items"].as_array().unwrap();
        match edit["edit"].as_str().unwrap() {
            "maintenance" => {
                assert_eq!(after["total"].as_u64().unwrap(), total - 1);
                assert!(items.iter().all(|t| t["state"] == "to_reconfirm"));
            }
            "reject" => {
                let rejected = items.iter().find(|t| t["tag"] == tt).unwrap();
                assert_eq!(
                    (rejected["state"].as_str(), rejected["reason"].as_str()),
                    (Some("rejected"), Some("not on this press"))
                );
                assert_eq!(rejected["proposed"], "");
            }
            _ => {
                assert!(
                    items
                        .iter()
                        .all(|t| t["confidence"] != "High" || t["state"] == "rejected")
                );
                assert!(items.len() < (total - 1) as usize);
            }
        }
    }
    // Every change request was handed to the audit port.
    assert!(
        engine
            .audits()
            .unwrap()
            .iter()
            .any(|a| a.group == Some(Group::Context) && a.phase == Phase::Apply)
    );
}

#[tokio::test]
async fn the_door_says_who_is_asking_and_the_set_up_draft_round_trips_over_the_listener() {
    let engine = engine();
    let live = Live::new(settings(), engine.clone(), &Secrets::new()).await;
    let client = client();
    let look = |token: &'static str, query: serde_json::Value| {
        client
            .post(live.url("/v1/look"))
            .bearer_auth(token)
            .json(&query)
            .send()
    };
    let viewer: serde_json::Value = look(ALICE, serde_json::json!({"operation": "viewer"}))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(viewer["person"], "alice");
    assert_eq!(viewer["role"], "operator");
    let roles = viewer["roles"].as_array().unwrap();
    assert!(roles.contains(&serde_json::json!("observer")));
    // The engine never answers who is asking.
    assert_eq!(engine.read_calls(), 0);
    let bob: serde_json::Value = look(BOB, serde_json::json!({"operation": "viewer"}))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bob["person"], "bob");
    // No login: refused, nothing about anyone.
    let none = client
        .post(live.url("/v1/look"))
        .json(&serde_json::json!({"operation": "viewer"}))
        .send()
        .await
        .unwrap();
    assert_eq!(none.status(), 401);

    let draft: serde_json::Value = look(ALICE, serde_json::json!({"operation": "setup_draft"}))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(draft["draft"]["site_name"], serde_json::Value::Null);
    let change = |digest: &serde_json::Value, name: &str| serde_json::json!({"resource": "draft", "candidate": {"id": "setup-draft", "digest": digest}, "edit": {"edit": "site_name", "name": name}});
    let reviewed = client
        .post(live.url("/v1/set-up/review"))
        .bearer_auth(ALICE)
        .json(&change(&draft["view"], "Cork packaging"))
        .send()
        .await
        .unwrap();
    assert_eq!(reviewed.status(), 200);
    let reviewed: serde_json::Value = reviewed.json().await.unwrap();
    let applied = client
        .post(live.url("/v1/set-up/apply"))
        .bearer_auth(ALICE)
        .json(&serde_json::json!({"digest": reviewed["value"]["digest"], "approvals": []}))
        .send()
        .await
        .unwrap();
    assert_eq!(applied.status(), 200);
    let after: serde_json::Value = look(ALICE, serde_json::json!({"operation": "setup_draft"}))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(after["draft"]["site_name"], "Cork packaging");
    assert_eq!(after["draft"]["changed"]["by"], "alice");
    // An edit on the old draft is refused as stale; one with two lines as not valid.
    let stale = client
        .post(live.url("/v1/set-up/review"))
        .bearer_auth(ALICE)
        .json(&change(&draft["view"], "Cork plant"))
        .send()
        .await
        .unwrap();
    assert_eq!(stale.status(), 409);
    let hostile = client
        .post(live.url("/v1/set-up/review"))
        .bearer_auth(ALICE)
        .json(&change(&after["view"], "Cork\npackaging"))
        .send()
        .await
        .unwrap();
    assert_eq!(hostile.status(), 400);
}

#[tokio::test]
async fn tls_material_without_a_key_or_with_damaged_pem_is_refused_at_start() {
    let dir = tempfile::tempdir().unwrap();
    let (certificate, key, _) = certificate();
    let good = dir.path().join("public.pem");
    std::fs::write(&good, &certificate).unwrap();
    // A PEM block whose body is not base64.
    let damaged = dir.path().join("damaged.pem");
    std::fs::write(
        &damaged,
        "-----BEGIN CERTIFICATE-----\n!!!! EXAMPLE not base64 !!!!\n-----END CERTIFICATE-----\n",
    )
    .unwrap();
    let start = |certificate: &std::path::Path, key: &str| {
        let mut cfg = settings();
        cfg.tls = Some(settings::Tls {
            client_ca: None,
            certificate: certificate.to_owned(),
            private_key_reference: "test:key".into(),
        });
        let mut secrets = Secrets::new();
        secrets.0.insert("test:key".into(), key.to_owned());
        let engine = engine();
        async move { Server::bind(cfg, engine.ports(), Arc::new(secrets)).await }
    };
    // The key reference holds a certificate, not a key.
    assert!(matches!(
        start(&good, &certificate).await,
        Err(settings::StartError::Tls)
    ));
    assert!(matches!(
        start(&damaged, &key).await,
        Err(settings::StartError::ClientPem(_))
    ));
    assert!(start(&good, &key).await.is_ok());
}
