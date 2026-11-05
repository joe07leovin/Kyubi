//! Native HTTP transport limits and fixed-origin credential handling.
#![allow(clippy::unwrap_used)]
use kyubi_core::business::IdentityPart;
use kyubi_ingest_json::http_read::*;
use kyubi_ingest_json::plugin::read::{PlanLimits, ReadPlan};
use serde_json::json;
use std::{
    num::{NonZeroU8, NonZeroU64, NonZeroUsize},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::oneshot,
};
fn limits() -> HttpReadLimits {
    HttpReadLimits {
        timeout_ms: NonZeroU64::new(2000).unwrap(),
        response_bytes: NonZeroUsize::new(4096).unwrap(),
        response_header_bytes: NonZeroUsize::new(4096).unwrap(),
        request_target_bytes: NonZeroUsize::new(1024).unwrap(),
        max_in_flight: NonZeroUsize::new(1).unwrap(),
    }
}
fn config(base: String) -> HttpReadConfig {
    HttpReadConfig {
        base_url: base,
        headers: vec![("X-Test-Session".into(), "fixture-session".into())],
        allow_loopback_http: true,
        trust: TrustRoots::System,
    }
}
fn plan() -> ReadPlan {
    ReadPlan::decode(
        json!({"path":["objects","café"],"query":[{"name":"filter","value":"a/b & c"}]}),
        PlanLimits {
            path_segments: NonZeroU8::new(8).unwrap(),
            query_parameters: NonZeroUsize::new(8).unwrap(),
            query_value_bytes: NonZeroUsize::new(256).unwrap(),
        },
    )
    .unwrap()
}
async fn fixture(
    response: Vec<u8>,
    hold_open: bool,
) -> (
    String,
    oneshot::Receiver<Vec<u8>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (send, receive) = oneshot::channel();
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buffer = [0; 1024];
        while !request.ends_with(b"\r\n\r\n") {
            let count = stream.read(&mut buffer).await.unwrap();
            if count == 0 {
                return;
            }
            request.extend_from_slice(&buffer[..count]);
            assert!(request.len() < 16384);
        }
        let _ = send.send(request);
        let _ = stream.write_all(&response).await;
        if hold_open {
            std::future::pending::<()>().await;
        }
    });
    (format!("http://{address}/api/v3/"), receive, task)
}
#[tokio::test]
async fn bytes_headers_and_encoded_components_stay_on_the_configured_origin() {
    let body = b"{\"value\":\"caf\xc3\xa9\",\"scale\":1.0}\0";
    let mut response = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nX-Cursor: opaque\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    response.extend_from_slice(body);
    let (base, request, task) = fixture(response, false).await;
    let reader = HttpReadTransport::new(config(base), limits()).unwrap();
    let response = reader.get(&plan()).await.unwrap();
    response.ensure_success().unwrap();
    assert_eq!(response.body, body);
    assert!(
        response
            .headers
            .iter()
            .any(|(name, value)| name == "x-cursor" && value == b"opaque")
    );
    let request = String::from_utf8(request.await.unwrap()).unwrap();
    assert!(
        request.starts_with("GET /api/v3/objects/caf%C3%A9?filter=a%2Fb+%26+c HTTP/1.1\r\n"),
        "{request}"
    );
    assert!(
        request
            .to_ascii_lowercase()
            .contains("x-test-session: fixture-session\r\n")
    );
    task.await.unwrap();
}
#[tokio::test]
async fn redirects_and_authentication_failures_are_never_retried_or_followed() {
    let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = other.local_addr().unwrap();
    let (base,_,task)=fixture(format!("HTTP/1.1 302 Found\r\nLocation: http://{address}/leak\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes(),false).await;
    let reader = HttpReadTransport::new(config(base), limits()).unwrap();
    let response = reader.get(&plan()).await.unwrap();
    assert_eq!(response.ensure_success(), Err(HttpReadError::Status(302)));
    assert!(
        tokio::time::timeout(Duration::from_millis(50), other.accept())
            .await
            .is_err()
    );
    task.await.unwrap();
    let body = b"fixture-sensitive-error-body";
    let mut bytes = format!(
        "HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    bytes.extend_from_slice(body);
    let (base, _, task) = fixture(bytes, false).await;
    let reader = HttpReadTransport::new(config(base), limits()).unwrap();
    let response = reader.get(&plan()).await.unwrap();
    let error = response.ensure_success().unwrap_err();
    assert_eq!(error, HttpReadError::Status(401));
    assert!(!error.to_string().contains("sensitive"));
    task.await.unwrap();
}
#[tokio::test]
async fn declared_chunked_header_and_encoding_limits_fail_closed() {
    for (bytes,expected,header_budget) in [
        (b"HTTP/1.1 200 OK\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n".to_vec(),HttpReadError::Budget,4096),
        (b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n5\r\nworld\r\n0\r\n\r\n".to_vec(),HttpReadError::Budget,4096),
        (b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nX-Large: overflow\r\nConnection: close\r\n\r\n".to_vec(),HttpReadError::Budget,1),
        (b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nContent-Encoding: gzip\r\nConnection: close\r\n\r\n".to_vec(),HttpReadError::Encoding,4096),
    ] {
        let (base,_,task)=fixture(bytes,false).await;
        let mut configured=limits();
        configured.response_bytes=NonZeroUsize::new(8).unwrap();
        configured.response_header_bytes=NonZeroUsize::new(header_budget).unwrap();
        let reader=HttpReadTransport::new(config(base),configured).unwrap();
        assert!(matches!(reader.get(&plan()).await,Err(error) if error==expected));
        task.await.unwrap();
    }
}
#[tokio::test]
async fn timeout_capacity_and_cancellation_are_bounded_without_a_queue() {
    use std::future::Future;
    let (base, received, task) = fixture(
        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nx".to_vec(),
        true,
    )
    .await;
    let mut configured = limits();
    configured.timeout_ms = NonZeroU64::new(100).unwrap();
    let reader = HttpReadTransport::new(config(base), configured).unwrap();
    {
        let plan = plan();
        let mut first = std::pin::pin!(reader.get(&plan));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(first.as_mut().poll(&mut cx).is_pending());
        assert!(matches!(reader.get(&plan).await, Err(HttpReadError::Busy)));
        assert!(matches!(first.await, Err(HttpReadError::Timeout)));
    }
    received.await.unwrap();
    assert_eq!(reader.available_capacity(), 1);
    task.abort();
    let (base, _, task) = fixture(vec![], true).await;
    let reader = HttpReadTransport::new(config(base), limits()).unwrap();
    {
        let plan = plan();
        let mut first = std::pin::pin!(reader.get(&plan));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(first.as_mut().poll(&mut cx).is_pending());
    }
    assert_eq!(reader.available_capacity(), 1);
    task.abort();
}
#[tokio::test]
async fn configuration_and_manually_constructed_plans_cannot_bypass_target_guards() {
    for base in [
        "http://example.invalid/api/",
        "http://localhost/api/",
        "file:///api/",
        "https://user:secret@example.invalid/api/",
        "https://example.invalid/api/?query=x",
        "https://example.invalid/api/#fragment",
        "https://example.invalid/api/../other/",
        "https://example.invalid/%2e%2e/",
        "https://example.invalid/api",
    ] {
        assert!(
            matches!(
                HttpReadTransport::new(config(base.into()), limits()),
                Err(HttpReadError::Configuration)
            ),
            "{base}"
        );
    }
    for name in [
        "Host",
        "Content-Length",
        "Transfer-Encoding",
        "Connection",
        "Proxy-Authorization",
    ] {
        let mut configured = config("https://example.invalid/api/".into());
        configured.headers = vec![(name.into(), "forbidden".into())];
        assert!(matches!(
            HttpReadTransport::new(configured, limits()),
            Err(HttpReadError::Configuration)
        ));
    }
    let mut configured = config("https://example.invalid/api/".into());
    configured.headers = vec![("Authorization".into(), "secret\r\nInjected: yes".into())];
    assert!(matches!(
        HttpReadTransport::new(configured, limits()),
        Err(HttpReadError::Configuration)
    ));
    let reader =
        HttpReadTransport::new(config("https://example.invalid/api/".into()), limits()).unwrap();
    let bad = ReadPlan {
        path: vec![IdentityPart::new("..").unwrap()],
        query: vec![],
    };
    assert!(matches!(reader.get(&bad).await, Err(HttpReadError::Target)));
    let mut configured = limits();
    configured.request_target_bytes = NonZeroUsize::new(1).unwrap();
    let reader =
        HttpReadTransport::new(config("https://example.invalid/api/".into()), configured).unwrap();
    assert!(matches!(
        reader.get(&plan()).await,
        Err(HttpReadError::Budget)
    ));
}

#[tokio::test]
async fn oversized_query_and_invalid_trust_configuration_fail_before_network() {
    let reader =
        HttpReadTransport::new(config("https://example.invalid/api/".into()), limits()).unwrap();
    let mut oversized = plan();
    oversized.query[0].1 = "x".repeat(1_000_000);
    assert!(matches!(
        reader.get(&oversized).await,
        Err(HttpReadError::Budget)
    ));
    let mut configured = config("http://127.0.0.1:1/api/".into());
    configured.allow_loopback_http = false;
    assert!(matches!(
        HttpReadTransport::new(configured, limits()),
        Err(HttpReadError::Configuration)
    ));
    for roots in [vec![], vec![b"not a certificate".to_vec()]] {
        let mut configured = config("https://example.invalid/api/".into());
        configured.trust = TrustRoots::Only(roots);
        assert!(matches!(
            HttpReadTransport::new(configured, limits()),
            Err(HttpReadError::Configuration)
        ));
    }
}

#[tokio::test]
async fn tls_requires_explicit_trust_and_a_matching_server_identity() {
    use tokio::io::AsyncBufReadExt;
    let Some(python) = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON") else {
        eprintln!("TLS fixture not configured; set KYUBI_TEST_PLUGIN_PYTHON");
        return;
    };
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (certificate, explicit_trust, success) in [
        ("server.pem", false, false),
        ("server.pem", true, true),
        ("wrong-host.pem", true, false),
    ] {
        let mut command = tokio::process::Command::new(&python);
        command
            .arg("-I")
            .arg(root.join("tls_server.py"))
            .arg(root.join("tls").join(certificate))
            .arg(root.join("tls/server-key.pem"))
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().unwrap();
        let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let port = tokio::time::timeout(Duration::from_secs(3), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let mut configured = config(format!("https://127.0.0.1:{port}/api/"));
        configured.allow_loopback_http = false;
        let prepared = tempfile::tempdir().unwrap();
        let mut reviewed_file = None;
        if explicit_trust {
            use kyubi_security::{
                Action, CertificateProfile, Context, Limits, ObservedMaterial, Preparation,
            };
            let directory = prepared.path().join("trust");
            let target = directory.join("roots.pem");
            let profile = kyubi_ingest_json::tls_profile::HttpsCaProfile::new(
                configured.base_url.clone(),
                directory,
                target.clone(),
            )
            .unwrap();
            let byte_limit = NonZeroUsize::new(4096).unwrap();
            let source = root.join("tls/ca.pem");
            let material = ObservedMaterial::capture(&profile, &source, byte_limit).unwrap();
            let fingerprint = material.sha256().to_owned();
            let preparation = Preparation {
                context: Context {
                    adapter: "https".into(),
                    connection: "fixture".into(),
                    endpoint: configured.base_url.clone(),
                    config_digest: "fixture-config".into(),
                    actor: "fixture-reviewer".into(),
                    now_ms: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_millis()
                        .try_into()
                        .unwrap(),
                },
                limits: Limits {
                    certificate_bytes: byte_limit,
                    validity_days: std::num::NonZeroU32::new(1).unwrap(),
                },
                receipts: prepared.path().join("receipts"),
            };
            let review = preparation
                .review(&profile, Action::TrustServer, Some(&material))
                .unwrap();
            assert!(!profile.directory().exists());
            preparation
                .execute(
                    &profile,
                    Action::TrustServer,
                    &review.digest,
                    Some(&material),
                )
                .unwrap();
            assert!(
                source.exists(),
                "import must not remove its original CA file"
            );
            configured.trust = TrustRoots::ReviewedFile {
                path: target.clone(),
                sha256: fingerprint.clone(),
                byte_limit,
            };
            reviewed_file = Some((target, fingerprint, byte_limit));
        }
        let reader = HttpReadTransport::new(configured, limits()).unwrap();
        let result = reader.get(&plan()).await;
        if success {
            let response = result.unwrap();
            response.ensure_success().unwrap();
            assert_eq!(response.body, br#"{"tls":"verified"}"#);
        } else {
            assert!(
                matches!(result, Err(HttpReadError::Transport)),
                "{certificate}"
            );
        }
        assert!(
            tokio::time::timeout(Duration::from_secs(2), child.wait())
                .await
                .unwrap()
                .unwrap()
                .success()
        );
        if let Some((path, sha256, byte_limit)) = reviewed_file {
            let mut changed = std::fs::read(&path).unwrap();
            changed.push(b'\n');
            std::fs::write(&path, changed).unwrap();
            let mut reload = config(format!("https://127.0.0.1:{port}/api/"));
            reload.trust = TrustRoots::ReviewedFile {
                path,
                sha256,
                byte_limit,
            };
            assert!(matches!(
                HttpReadTransport::new(reload, limits()),
                Err(HttpReadError::Configuration)
            ));
        }
    }
}

#[tokio::test]
async fn native_http_and_rust_hosted_vendor_plugin_match_the_legacy_submission() {
    use kyubi_ingest_json::plugin::read::{PageBinding, PageLimits};
    use kyubi_ingest_json::plugin_host::{PluginHost, ProcessLimits, ProcessSpec};
    let Some(python) = std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON") else {
        eprintln!("native openMAINT flow fixture not configured; set KYUBI_TEST_PLUGIN_PYTHON");
        return;
    };
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
    let body =
        include_bytes!("../../../connectors/python-openmaint/tests/fixtures/host-response.json");
    let mut bytes = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    bytes.extend_from_slice(body);
    let (base, received, task) = fixture(bytes, false).await;
    let base = base.trim_end_matches("api/v3/").to_owned() + "openmaint/services/rest/v3/";
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let paths = std::env::join_paths([
        root.join("connectors/python"),
        root.join("connectors/python-openmaint"),
    ])
    .unwrap();
    let environment = std::collections::BTreeMap::from([
        (std::ffi::OsString::from("PYTHONPATH"), paths),
        (
            std::ffi::OsString::from("PYTHONDONTWRITEBYTECODE"),
            std::ffi::OsString::from("1"),
        ),
    ]);
    let mut profile: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../connectors/python-openmaint/tests/fixtures/host-profile.json"
    ))
    .unwrap();
    profile["connection"]["base_url"] = base.clone().into();
    let profile = serde_json::to_vec(&profile).unwrap();
    let mut reference = tokio::process::Command::new(&python);
    reference
        .arg("-P")
        .arg(root.join("crates/kyubi-ingest-json/tests/fixtures/openmaint_reference.py"))
        .envs(&environment)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        reference.creation_flags(CREATE_NO_WINDOW);
    }
    let mut reference = reference.spawn().unwrap();
    reference
        .stdin
        .take()
        .unwrap()
        .write_all(
            &serde_json::to_vec(&json!({"profile_hex":hex(&profile),"response_hex":hex(body)}))
                .unwrap(),
        )
        .await
        .unwrap();
    let reference = tokio::time::timeout(Duration::from_secs(5), reference.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(reference.status.success());
    let expected: serde_json::Value = serde_json::from_slice(&reference.stdout).unwrap();
    let host = PluginHost::new(
        ProcessSpec {
            executable: std::path::PathBuf::from(python),
            arguments: vec!["-P".into(), "-m".into(), "kyubi_openmaint.host".into()],
            environment,
        },
        ProcessLimits {
            timeout_ms: NonZeroU64::new(5000).unwrap(),
            request_bytes: NonZeroUsize::new(65536).unwrap(),
            response_bytes: NonZeroUsize::new(65536).unwrap(),
            max_in_flight: NonZeroUsize::new(1).unwrap(),
        },
    )
    .unwrap();
    let mut params = json!({"profile_hex":hex(&profile),"expected_profile_digest":expected["profile_digest"],"token":null});
    let plan = host
        .plan_read(
            "native-plan",
            &params,
            PlanLimits {
                path_segments: NonZeroU8::new(8).unwrap(),
                query_parameters: NonZeroUsize::new(8).unwrap(),
                query_value_bytes: NonZeroUsize::new(256).unwrap(),
            },
        )
        .await
        .unwrap();
    let mut configured = config(base);
    configured.headers = vec![("CMDBuild-Authorization".into(), "fixture-session".into())];
    let reader = HttpReadTransport::new(configured, limits()).unwrap();
    let response = reader.get(&plan).await.unwrap();
    response.ensure_success().unwrap();
    assert_eq!(response.body, body);
    let first =
        kyubi_ingest_json::decode(&serde_json::to_vec(&expected["submissions"][0]).unwrap())
            .unwrap();
    let binding = PageBinding {
        scope: first.identity.scope.clone(),
        instance: first.identity.instance.clone(),
        entity_kind: first.identity.entity_kind.clone(),
        config_digest: first.config_digest,
    };
    params["response_hex"] = hex(&response.body).into();
    let page = host
        .decode_page(
            "native-decode",
            &params,
            &binding,
            PageLimits {
                entities: NonZeroUsize::new(10).unwrap(),
                payload_bytes: NonZeroUsize::new(4096).unwrap(),
                continuation_bytes: NonZeroUsize::new(256).unwrap(),
            },
        )
        .await
        .unwrap();
    assert_eq!(page.next_token.as_deref(), expected["next_token"].as_str());
    assert_eq!(
        page.submissions.len(),
        expected["submissions"].as_array().unwrap().len()
    );
    for (actual, old) in page
        .submissions
        .iter()
        .zip(expected["submissions"].as_array().unwrap())
    {
        let old = kyubi_ingest_json::decode(&serde_json::to_vec(old).unwrap()).unwrap();
        assert_eq!(actual.payload, old.payload);
        assert_eq!(actual.identity, old.identity);
        assert_eq!(actual.config_digest, old.config_digest);
        assert_eq!(actual.content_digest, old.content_digest);
    }
    // Feed the real language-plugin decoded page through the same native
    // staging/recovery action used by the generic JSON snapshot adapter.
    {
        use kyubi_ingest_json::{
            outbox::{Outbox, OutboxLimits},
            traversal::*,
        };
        let dir = tempfile::tempdir().unwrap();
        let limits = OutboxLimits {
            items: NonZeroUsize::new(10).unwrap(),
            bytes: NonZeroUsize::new(262144).unwrap(),
            receipt_bytes: NonZeroUsize::new(8192).unwrap(),
            database_bytes: NonZeroUsize::new(1048576).unwrap(),
        };
        let mut outbox = Outbox::open(
            &dir.path().join("outbox.db"),
            binding.scope.as_str(),
            binding.instance.as_str(),
            limits,
        )
        .unwrap();
        let next = page.next_token.clone();
        let mut page = Some(RetainedPage::from_decoded(page, limits.bytes).unwrap());
        let result = traverse(
            &mut outbox,
            TraversalLimits {
                pages: NonZeroUsize::new(1).unwrap(),
            },
            |token| {
                assert_eq!(token, None);
                Ok(page.take().unwrap())
            },
            |item| {
                Ok(serde_json::to_vec(&json!({"version":1,"durable":true,"identity_digest":item.key.identity.to_string(),"content_digest":item.key.content.to_string(),"record_ref":{"log":"demo/raw","seq":7},"record_hash":"ab".repeat(32)})).unwrap())
            },
            || false,
        );
        if next.is_some() {
            assert_eq!(result, Err(TraversalError::Budget));
        } else {
            assert_eq!(result.unwrap().pages, 1);
        }
        assert_eq!(outbox.checkpoint().unwrap(), next);
        assert!(!outbox.has_page().unwrap());
    }
    let request = String::from_utf8(received.await.unwrap()).unwrap();
    assert!(request.starts_with(&format!(
        "GET /openmaint/services/rest/v3/{} HTTP/1.1",
        expected["legacy_path"].as_str().unwrap()
    )));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("cmdbuild-authorization: fixture-session\r\n")
    );
    task.await.unwrap();
}
