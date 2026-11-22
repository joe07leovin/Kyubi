//! Ask's routes through the same router production serves.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use fake::{FakeEngine, FakeSettings};
use kyubi_credentials::{CredentialError, CredentialProvider, SecretValue};
use kyubi_engine_api::*;
use std::{collections::BTreeMap, num::NonZeroUsize, sync::Arc};

struct Tokens;
impl CredentialProvider for Tokens {
    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        let token = BTreeMap::from([
            ("test:op", "OPERATOR_TOKEN"),
            ("test:obs", "OBSERVER_TOKEN"),
        ]);
        SecretValue::new(
            token
                .get(reference)
                .ok_or(CredentialError::Unavailable)?
                .to_string(),
            limit,
        )
    }
}

struct Canned;
#[async_trait::async_trait]
impl AskRules for Canned {
    async fn start(&self, _: &Caller, sentence: AskSentence) -> Result<JobHandle, Error> {
        assert_eq!(sentence.sentence, "Flag a hot pump");
        Ok(JobHandle {
            id: Name::new("ask-1").unwrap(),
        })
    }
    async fn draft(&self, _: &Caller, job: &JobHandle) -> Result<AskDraftView, Error> {
        assert_eq!(job.id.as_str(), "ask-1");
        Ok(AskDraftView {
            sentence: "Flag a hot pump".into(),
            state: AskState::Drafting,
            for_each: Some("every pump".into()),
            when: None,
            only_if: None,
            then: None,
            assumptions: vec![],
            id: None,
            provider: None,
            elapsed_ms: 900,
            problem: None,
        })
    }
    async fn keep(&self, _: &Caller, _: &JobHandle) -> Result<AskDraftView, Error> {
        Err(Error::Conflict)
    }
}

pub(crate) fn app(ask: bool) -> Application {
    let mut settings = settings::Settings::bundled().unwrap();
    settings.bind = "127.0.0.1:0".parse().unwrap();
    settings.identities = vec![
        settings::Identity {
            person: Name::new("op").unwrap(),
            role: Name::new("operator").unwrap(),
            reference: "test:op".into(),
        },
        settings::Identity {
            person: Name::new("obs").unwrap(),
            role: Name::new("observer").unwrap(),
            reference: "test:obs".into(),
        },
    ];
    let engine = FakeEngine::new(FakeSettings::bundled().unwrap()).unwrap();
    let mut ports = engine.ports();
    if ask {
        ports.ask = Some(Arc::new(Canned));
    }
    Application::new(settings, ports, &Tokens).unwrap()
}

pub(crate) async fn call(
    app: &Application,
    method: &str,
    path: &str,
    token: &str,
    body: &str,
) -> (u16, serde_json::Value) {
    use tower::ServiceExt;
    let request = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(axum::body::Body::from(body.to_owned()))
        .unwrap();
    let response = app.router().oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
    )
}

#[tokio::test]
async fn ask_starts_a_draft_and_shows_its_cards() {
    let app = app(true);
    let (status, job) = call(
        &app,
        "POST",
        "/v1/ask/start",
        "OPERATOR_TOKEN",
        r#"{"sentence":"Flag a hot pump"}"#,
    )
    .await;
    assert_eq!(status, 200, "{job}");
    assert_eq!(job["id"], "ask-1");
    let (status, draft) = call(
        &app,
        "POST",
        "/v1/ask/draft",
        "OPERATOR_TOKEN",
        r#"{"id":"ask-1"}"#,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(draft["state"], "drafting");
    assert_eq!(draft["for_each"], "every pump");
    let (status, _) = call(
        &app,
        "POST",
        "/v1/ask/keep",
        "OPERATOR_TOKEN",
        r#"{"id":"ask-1"}"#,
    )
    .await;
    assert_eq!(status, 409);
}

#[tokio::test]
async fn an_observer_cannot_draft_and_a_box_without_ask_says_so() {
    let (status, _) = call(
        &app(true),
        "POST",
        "/v1/ask/start",
        "OBSERVER_TOKEN",
        r#"{"sentence":"Flag a hot pump"}"#,
    )
    .await;
    assert_eq!(status, 403);
    let (status, _) = call(
        &app(false),
        "POST",
        "/v1/ask/start",
        "OPERATOR_TOKEN",
        r#"{"sentence":"Flag a hot pump"}"#,
    )
    .await;
    assert_eq!(status, 501);
    for (method, path, body) in [
        ("GET", "/v1/ask/start", ""),
        ("POST", "/v1/ask/other", "{}"),
        ("POST", "/v1/ask/start", r#"{"sentence":"x","extra":1}"#),
    ] {
        let (status, _) = call(&app(true), method, path, "OPERATOR_TOKEN", body).await;
        assert!(status == 400 || status == 404, "{method} {path}: {status}");
    }
}
