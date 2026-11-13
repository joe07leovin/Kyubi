//! HTTP behavior and bounded polling through the same package backend used by the process server.
#![allow(clippy::unwrap_used)]
use kyubi_core::{adapter_source::*, connection_setup::SetupDraft};
use kyubi_http_json_reader::source::{Native, Simulator};
use kyubi_source_process::server::{Backend, RequestContext};
use std::{num::NonZeroUsize, sync::Arc};
use tokio::{net::TcpListener, sync::Mutex};
fn context(bytes: usize) -> RequestContext {
    RequestContext {
        request_id: 1,
        reply_bytes: NonZeroUsize::new(bytes).unwrap(),
    }
}
struct Fixture {
    state: Arc<Mutex<Simulator>>,
    task: tokio::task::JoinHandle<Result<(), String>>,
    settings: SetupDraft,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Fixture {
    async fn new(body: Option<&str>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(Simulator {
            body: body.map(Into::into),
            ..Default::default()
        }));
        let task = tokio::spawn(kyubi_http_json_reader::source::simulate(
            listener,
            state.clone(),
        ));
        let mut settings = kyubi_http_json_reader::source::declaration()
            .unwrap()
            .initial_draft()
            .unwrap();
        settings.values.insert("endpoint".into(), endpoint);
        settings
            .values
            .insert("allow_loopback_http".into(), "true".into());
        settings
            .values
            .insert("timestamp".into(), "/time_ms".into());
        Self {
            state,
            task,
            settings,
        }
    }
    async fn open(&self, paths: &[&str]) -> Native {
        let mut native = Native::default();
        let mut settings = self.settings.clone();
        settings
            .values
            .insert("paths".into(), serde_json::to_string(paths).unwrap());
        let result = native
            .handle(
                SourceOperation::Open {
                    connection: "rest-fixture".into(),
                    purpose: SourcePurpose::Collect,
                    settings,
                    channels: paths
                        .iter()
                        .map(|p| kyubi_http_json_reader::source::channel(p).unwrap())
                        .collect(),
                },
                context(65536),
            )
            .await;
        assert!(matches!(result, SourceResult::Opened { .. }), "{result:?}");
        native
    }
}
#[tokio::test]
async fn pages_keep_one_snapshot_and_its_original_time() {
    let f = Fixture::new(Some(r#"{"a":9007199254740993,"b":null,"time_ms":123}"#)).await;
    let mut native = f.open(&["/a", "/b"]).await;
    for (expected, path) in [("9007199254740993", "/a"), ("null", "/b")] {
        let result = native
            .handle(SourceOperation::Read { limit: 1 }, context(65536))
            .await;
        let SourceResult::Read { samples } = result else {
            panic!("{result:?}")
        };
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].payload, expected.as_bytes());
        assert_eq!(samples[0].source_time_ms, Some(123));
        assert_eq!(samples[0].channel.address, path);
    }
    assert_eq!(f.state.lock().await.requests, 1);
    let _ = native
        .handle(SourceOperation::Read { limit: 1 }, context(65536))
        .await;
    assert_eq!(f.state.lock().await.requests, 2);
}
#[tokio::test]
async fn reply_budget_keeps_an_unadmitted_value_pending() {
    let body = serde_json::json!({"value":"x".repeat(2000),"time_ms":9}).to_string();
    let f = Fixture::new(Some(&body)).await;
    let mut native = f.open(&["/value"]).await;
    assert!(matches!(
        native
            .handle(SourceOperation::Read { limit: 1 }, context(100))
            .await,
        SourceResult::Failed {
            reason: SourceFailure::Budget
        }
    ));
    let SourceResult::Read { samples } = native
        .handle(SourceOperation::Read { limit: 1 }, context(65536))
        .await
    else {
        panic!("value was lost")
    };
    assert_eq!(samples[0].payload.len(), 2002);
    assert_eq!(f.state.lock().await.requests, 1);
}
#[tokio::test]
async fn stop_drains_pending_then_does_not_get_again() {
    let f = Fixture::new(None).await;
    let mut native = f.open(&["/value"]).await;
    assert!(matches!(
        native
            .handle(SourceOperation::StopIntake {}, context(65536))
            .await,
        SourceResult::IntakeStopped {}
    ));
    for count in [1, 0] {
        let SourceResult::Read { samples } = native
            .handle(SourceOperation::Read { limit: 10 }, context(65536))
            .await
        else {
            panic!("drain failed")
        };
        assert_eq!(samples.len(), count);
    }
    assert_eq!(f.state.lock().await.requests, 1);
}
#[tokio::test]
async fn http_error_redirect_and_auth_failure_are_explicit_failed_polls() {
    for (status, reason) in [
        (503, SourceFailure::Disconnected),
        (307, SourceFailure::Disconnected),
        (401, SourceFailure::Authentication),
    ] {
        let f = Fixture::new(None).await;
        let mut native = f.open(&["/value"]).await;
        let _ = native
            .handle(SourceOperation::Read { limit: 1 }, context(65536))
            .await;
        f.state.lock().await.status = status;
        assert!(
            matches!(native.handle(SourceOperation::Read{limit:1},context(65536)).await,SourceResult::Failed{reason:r} if r==reason)
        );
        assert_eq!(f.state.lock().await.requests, 2);
    }
}
#[tokio::test]
async fn malformed_missing_ambiguous_and_bad_time_never_return_partial_success() {
    for body in [
        r#"{"other":1,"time_ms":2}"#,
        r#"{"value":1,"value":2,"time_ms":2}"#,
        r#"{"value":1,"time_ms":"2"}"#,
        r#"{"value":1,"time_ms":2.5}"#,
        "not json",
    ] {
        let f = Fixture::new(Some(body)).await;
        let mut native = Native::default();
        let result = native
            .handle(
                SourceOperation::Open {
                    connection: "bad".into(),
                    purpose: SourcePurpose::Collect,
                    settings: f.settings.clone(),
                    channels: vec![kyubi_http_json_reader::source::channel("/value").unwrap()],
                },
                context(65536),
            )
            .await;
        assert!(matches!(
            result,
            SourceResult::Failed {
                reason: SourceFailure::Configuration
            }
        ));
    }
}
#[tokio::test]
async fn validation_has_no_get_and_rejects_remote_plaintext_traversal_and_duplicate_paths() {
    let f = Fixture::new(None).await;
    let mut native = Native::default();
    assert!(matches!(
        native
            .handle(
                SourceOperation::Validate {
                    settings: f.settings.clone()
                },
                context(65536)
            )
            .await,
        SourceResult::Validated { .. }
    ));
    assert_eq!(f.state.lock().await.requests, 0);
    for (key, value) in [
        ("endpoint", "http://example.com/"),
        ("resource", "../secrets"),
        ("paths", "[\"/value\",\"/value\"]"),
    ] {
        let mut settings = f.settings.clone();
        settings.values.insert(key.into(), value.into());
        assert!(matches!(
            native
                .handle(SourceOperation::Validate { settings }, context(65536))
                .await,
            SourceResult::Failed {
                reason: SourceFailure::Configuration
            }
        ));
    }
}
#[tokio::test]
async fn browse_is_bounded_and_versions_remain_unannounced() {
    let f = Fixture::new(None).await;
    let mut native = f.open(&["/value"]).await;
    let SourceResult::Browsed { channels, next, .. } = native
        .handle(
            SourceOperation::Browse {
                cursor: None,
                limit: 1,
            },
            context(65536),
        )
        .await
    else {
        panic!("browse failed")
    };
    assert_eq!(channels.len(), 1);
    assert!(next.is_none());
    assert!(native.peer_versions().iter().all(|v| v.version.is_none()));
}
#[tokio::test]
async fn root_array_and_escaped_pointers_keep_distinct_valid_addresses() {
    let f = Fixture::new(Some(r#"{"a/b":{"~key":[7]},"time_ms":123}"#)).await;
    let mut native = f.open(&["", "/a~1b/~0key/0"]).await;
    let SourceResult::Read { samples } = native
        .handle(SourceOperation::Read { limit: 2 }, context(65536))
        .await
    else {
        panic!("projection failed")
    };
    assert_eq!(samples[0].channel.address, "$");
    assert_eq!(samples[1].payload, b"7");
    for sample in samples {
        sample
            .channel
            .source_channel(&kyubi_core::DeviceId::new("rest").unwrap())
            .unwrap();
    }
}
