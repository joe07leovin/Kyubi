//! The generic HTTP core with a generic profile against the shared test server: every verb,
//! templates in path, query and headers, authentication from the profile, bounded retry,
//! and hostile values that stay in their place.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use crate::common;
use common::{command, open};
use kyubi_command_contract::write::{NotSentReason, WriteDriver, WriteOutcome};
use kyubi_http_common::test_support::{Reply, TestServer};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const PROFILE: &str = r#"{
 "profile": "stand-in/things",
 "auth": {"kind": "basic", "user": "env:USER", "password": "env:PASSWORD"},
 "headers": [{"name": "Accept", "value": "application/json"}],
 "actions": {
  "get": {"label": "Read", "method": "GET", "path": ["things", "{id}"],
          "query": [{"name": "view", "value": "{view}"}],
          "headers": [{"name": "X-Reason", "value": "asked by {who}"}],
          "fields": {"id": {"kind": "text", "max_bytes": 64, "required": true},
                     "view": {"kind": "text", "max_bytes": 64, "required": true},
                     "who": {"kind": "text", "max_bytes": 64, "required": true}}},
  "head": {"label": "Probe", "method": "HEAD", "path": ["things", "{id}"],
           "fields": {"id": {"kind": "text", "max_bytes": 64, "required": true}}},
  "delete": {"label": "Remove", "method": "DELETE", "path": ["things", "{id}"],
             "fields": {"id": {"kind": "integer", "min": 1, "max": 1000000, "required": true}}},
  "patch": {"label": "Rename", "method": "PATCH", "path": ["things", "{id}"],
            "body": {"name": "{name}"},
            "fields": {"id": {"kind": "integer", "min": 1, "max": 1000000, "required": true},
                       "name": {"kind": "text", "max_bytes": 64, "required": true}}},
  "put": {"label": "Replace", "method": "PUT", "path": ["things", "{id}"],
          "body": {"name": "{name}", "fixed": true}, "created_id": "/id",
          "fields": {"id": {"kind": "integer", "min": 1, "max": 1000000, "required": true},
                     "name": {"kind": "text", "max_bytes": 64, "required": true}}},
  "post": {"label": "Create", "method": "POST", "path": ["things"],
           "body": {"name": "{name}"}, "created_id": "/id",
           "fields": {"name": {"kind": "text", "max_bytes": 64, "required": true}}}
 }
}"#;

fn profile_file() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("things.json");
    std::fs::write(&path, PROFILE).unwrap();
    let path = path.to_str().unwrap().to_owned();
    (dir, path)
}

fn echo() -> impl Fn(&kyubi_http_common::test_support::Seen) -> Reply + Send + Sync {
    |seen| match seen.method.as_str() {
        "DELETE" => Reply::status(204),
        "HEAD" => Reply::status(200),
        _ => Reply::ok("application/json", r#"{"id": 7}"#),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_verb_with_templates_and_profile_auth() {
    let (_dir, profile) = profile_file();
    let server = TestServer::start(echo()).await;
    let endpoint = server.url("/api/");
    let run = |action: &'static str, parameters: &'static str| {
        let endpoint = endpoint.clone();
        let profile = profile.clone();
        async move {
            open(&endpoint, &profile, action)
                .unwrap()
                .write(&command(action, parameters))
                .await
        }
    };
    let accepted = |s: u32| matches!(s, 200 | 204);
    assert!(matches!(
        run("get", r#"{"id":"a b","view":"full&x=1","who":"ops"}"#).await,
        WriteOutcome::Accepted(s) if accepted(s.get())
    ));
    assert!(matches!(
        run("head", r#"{"id":"x"}"#).await,
        WriteOutcome::Accepted(_)
    ));
    assert!(
        matches!(run("delete", r#"{"id":5}"#).await, WriteOutcome::Accepted(s) if s.get() == 204)
    );
    assert!(matches!(
        run("patch", r#"{"id":5,"name":"n"}"#).await,
        WriteOutcome::Accepted(_)
    ));
    assert_eq!(
        run("put", r#"{"id":5,"name":"n"}"#).await,
        WriteOutcome::Created("7".into())
    );
    assert_eq!(
        run("post", r#"{"name":"n"}"#).await,
        WriteOutcome::Created("7".into())
    );
    let seen = server.seen();
    let lines: Vec<String> = seen
        .iter()
        .map(|s| format!("{} {}", s.method, s.target))
        .collect();
    assert_eq!(
        lines,
        [
            "GET /api/things/a%20b?view=full%26x%3D1",
            "HEAD /api/things/x",
            "DELETE /api/things/5",
            "PATCH /api/things/5",
            "PUT /api/things/5",
            "POST /api/things",
        ]
    );
    for s in &seen {
        assert_eq!(
            s.header("authorization"),
            Some("Basic YWxpY2U6cHctU0VDUkVULTE=")
        );
        assert_eq!(s.header("accept"), Some("application/json"));
    }
    assert_eq!(seen[0].header("x-reason"), Some("asked by ops"));
    assert_eq!(seen[4].body, br#"{"fixed":true,"name":"n"}"#);
    assert_eq!(seen[4].header("content-type"), Some("application/json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn hostile_values_stay_in_their_place_or_nothing_is_sent() {
    let (_dir, profile) = profile_file();
    let server = TestServer::start(echo()).await;
    let endpoint = server.url("/api/");
    let mut get = open(&endpoint, &profile, "get").unwrap();
    // A path value with slashes and dots stays one segment.
    get.write(&command(
        "get",
        r#"{"id":"../../admin","view":"v","who":"w"}"#,
    ))
    .await;
    assert_eq!(server.seen()[0].path(), "/api/things/..%2F..%2Fadmin");
    // A segment that is only dots, or a header value with a line break: nothing is sent.
    for parameters in [
        r#"{"id":"..","view":"v","who":"w"}"#,
        r#"{"id":"x","view":"v","who":"a\r\nX-Evil: 1"}"#,
        r#"{"id":"x","view":"v","who":"é"}"#,
    ] {
        assert_eq!(
            get.write(&command("get", parameters)).await,
            WriteOutcome::NotSent(NotSentReason::InvalidValue),
            "{parameters}"
        );
    }
    assert_eq!(server.count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn retry_is_bounded_and_only_for_transient_answers() {
    let (_dir, profile) = profile_file();
    // 503 with Retry-After once, then created: one record, two requests.
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let server = TestServer::start(move |_| {
        if c.fetch_add(1, Ordering::SeqCst) == 0 {
            Reply::Http(503, vec![("retry-after".into(), "0".into())], vec![])
        } else {
            Reply::ok("application/json", r#"{"id": 9}"#)
        }
    })
    .await;
    let mut post = open(&server.url("/api/"), &profile, "post").unwrap();
    assert_eq!(
        post.write(&command("post", r#"{"name":"n"}"#)).await,
        WriteOutcome::Created("9".into())
    );
    assert_eq!(server.count(), 2);
    // 429 without Retry-After and 500: the refusal itself, one request each.
    for status in [429, 500] {
        let server = TestServer::start(move |_| Reply::status(status)).await;
        let mut post = open(&server.url("/api/"), &profile, "post").unwrap();
        assert!(matches!(
            post.write(&command("post", r#"{"name":"n"}"#)).await,
            WriteOutcome::Rejected(s) if s.get() == u32::from(status)
        ));
        assert_eq!(server.count(), 1);
    }
    // Always 503: three attempts (settings), then the refusal.
    let server =
        TestServer::start(|_| Reply::Http(503, vec![("retry-after".into(), "0".into())], vec![]))
            .await;
    let mut post = open(&server.url("/api/"), &profile, "post").unwrap();
    assert!(matches!(
        post.write(&command("post", r#"{"name":"n"}"#)).await,
        WriteOutcome::Rejected(s) if s.get() == 503
    ));
    assert_eq!(server.count(), 3);
    // Silent after the request: uncertain, sent once.
    let server = TestServer::start(|_| Reply::Silent(std::time::Duration::from_secs(3))).await;
    let mut post = open(&server.url("/api/"), &profile, "post").unwrap();
    assert_eq!(
        post.write(&command("post", r#"{"name":"n"}"#)).await,
        WriteOutcome::Uncertain
    );
    assert_eq!(server.count(), 1);
}

#[test]
fn a_profile_that_cannot_be_sent_as_written_is_refused() {
    let parse = |p: &str| native_http_json_write::Profile::parse(p.as_bytes());
    for bad in [
        // Unknown name in a template.
        r#"{"profile":"p","actions":{"a":{"label":"a","method":"GET","path":["x","{nope}"],"fields":{}}}}"#,
        // GET with a body.
        r#"{"profile":"p","actions":{"a":{"label":"a","method":"GET","path":["x"],"body":{},"fields":{}}}}"#,
        // Two shapes at once.
        r#"{"profile":"p","actions":{"a":{"label":"a","method":"GET","path":["x"],"fields":{},
            "upsert":{"lookup":{"path":["x"],"records":"/d","id":"/id","key":{"pointer":"/k","equals":"k"}},
            "create":{"method":"POST","path":["x"],"created_id":"/id"},"update":{"method":"PUT","path":["x","{id}"]}}}}}"#,
        // An upsert whose create gives no id.
        r#"{"profile":"p","actions":{"a":{"label":"a","fields":{},
            "upsert":{"lookup":{"path":["x"],"records":"/d","id":"/id","key":{"pointer":"/k","equals":"k"}},
            "create":{"method":"POST","path":["x"]},"update":{"method":"PUT","path":["x","{id}"]}}}}}"#,
        // An inline secret in auth.
        r#"{"profile":"p","auth":{"kind":"bearer","token":"abc"},"actions":{}}"#,
        // Unknown method.
        r#"{"profile":"p","actions":{"a":{"label":"a","method":"TRACE","path":["x"],"fields":{}}}}"#,
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_business_write_declares_itself_unfenced() {
    let (_dir, profile) = profile_file();
    let driver = open("http://127.0.0.1:9/api/", &profile, "post").unwrap();
    kyubi_write_process::contract::unfenced(&driver);
}
