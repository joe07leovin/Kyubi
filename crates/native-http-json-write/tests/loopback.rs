//! The generic business write against a business system stand-in in this test (an HTTP JSON
//! server on this computer) with the openMAINT write profile: a work order is created and its id
//! returned, fields outside the profile are never sent, an error status is `Rejected`, a down
//! system is `NotConnected`, a silent one `Uncertain` and nothing is sent twice; a revision guard
//! refused by the system (412) is `Rejected`.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::adapter_write::DriverOpen;
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::write::{
    NativeWrite, NotSentReason, WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_core::{ChannelAddress, PayloadEncoding, SourceChannel};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PROFILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../connectors/native-openmaint/write.json"
);

/// What the stand-in received: (request line, headers, body).
type Seen = Arc<Mutex<Vec<(String, String, String)>>>;

/// An HTTP JSON server answering every request with `status` and `answer`, or nothing.
async fn system(status: u16, answer: &'static str, silent: bool) -> (u16, Seen) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let held = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let held = held.clone();
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let mut buffer = [0_u8; 4096];
                let (head, length) = loop {
                    let n = stream.read(&mut buffer).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&buffer[..n]);
                    if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&bytes[..end]).to_string();
                        let length = head
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length: ")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        bytes.drain(..end + 4);
                        break (head, length);
                    }
                };
                while bytes.len() < length {
                    let n = stream.read(&mut buffer).await.unwrap();
                    bytes.extend_from_slice(&buffer[..n]);
                }
                let (line, headers) = head.split_once("\r\n").unwrap();
                held.lock().unwrap().push((
                    line.to_owned(),
                    headers.to_ascii_lowercase(),
                    String::from_utf8(bytes).unwrap(),
                ));
                if silent {
                    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                    return;
                }
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
                stream.write_all(reply.as_bytes()).await.unwrap();
            });
        }
    });
    (port, seen)
}

fn point(action: &str) -> SourceChannel {
    SourceChannel {
        device: kyubi_core::DeviceId::new("openmaint").unwrap(),
        adapter: "http-json-write".into(),
        address: ChannelAddress::new(action).unwrap(),
        encoding: PayloadEncoding::Json,
    }
}

fn frame(endpoint: String, profile: &str, consent: bool) -> DriverOpen {
    DriverOpen {
        device: "openmaint".into(),
        address: "open-work-order".into(),
        endpoint,
        state: String::new(),
        acknowledge_insecure: consent,
        document: Some(format!(
            "[http_json_write]\nprofile = '{profile}'\nconnect_timeout_ms = '200'\ntimeout_ms = '500'\n"
        )),
        saved: None,
        encoding: Some("json".into()),
        secrets: Default::default(),
    }
}

fn session(reference: &str) -> Result<String, String> {
    assert_eq!(reference, "env:OPENMAINT_SESSION");
    Ok("session-1".into())
}

fn endpoint(port: u16) -> String {
    format!("http://127.0.0.1:{port}/cmdbuild/services/rest/v3/")
}

fn driver(port: u16) -> native_http_json_write::HttpJsonWriteDriver {
    native_http_json_write::open(
        &point("open-work-order"),
        &frame(endpoint(port), PROFILE, true),
        &mut session,
    )
    .unwrap()
    .0
}

fn order(parameters: &str) -> NativeWrite {
    NativeWrite::new(
        CommandId::new("wo-1").unwrap(),
        point("open-work-order"),
        0,
        WriteTimeout::from_millis(500).unwrap(),
    )
    .with_parameters(parameters.as_bytes().to_vec())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_work_order_is_created_and_its_id_returned() {
    let (port, seen) = system(
        200,
        r#"{"success":true,"data":{"_id":1042,"_type":"CorrectiveMaint"}}"#,
        false,
    )
    .await;
    let outcome = driver(port)
        .write(&order(
            r#"{"asset":101,"description":"vibration high, inspect"}"#,
        ))
        .await;
    assert_eq!(outcome, WriteOutcome::Created("1042".into()));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let (line, headers, body) = &seen[0];
    assert_eq!(
        line,
        "POST /cmdbuild/services/rest/v3/processes/CorrectiveMaint/instances HTTP/1.1"
    );
    assert!(
        headers.contains("cmdbuild-authorization: session-1"),
        "{headers}"
    );
    // The optional priority was not given: its key is left out.
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"CI":101,"ShortDescr":"vibration high, inspect","_advance":true})
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn fields_outside_the_profile_are_never_sent() {
    let (port, seen) = system(200, r#"{"success":true,"data":{"_id":1}}"#, false).await;
    let mut d = driver(port);
    for parameters in [
        r#"{"asset":101}"#,
        r#"{"asset":0,"description":"x"}"#,
        r#"{"asset":"101","description":"x"}"#,
        r#"{"asset":101,"description":"x","_advance":false}"#,
        r#"{"asset":101,"description":"x","priority":9}"#,
        "{\"asset\":101,\"description\":\"a\\u0000b\"}",
        r#"[1,2]"#,
        "",
    ] {
        assert_eq!(
            d.write(&order(parameters)).await,
            WriteOutcome::NotSent(NotSentReason::InvalidValue),
            "{parameters}"
        );
    }
    let long = format!(r#"{{"asset":101,"description":"{}"}}"#, "x".repeat(2001));
    assert_eq!(
        d.write(&order(&long)).await,
        WriteOutcome::NotSent(NotSentReason::InvalidValue)
    );
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_a_down_system_a_silent_one_and_an_answer_without_an_id_are_told_apart() {
    let fine = r#"{"asset":101,"description":"x"}"#;
    let (port, _) = system(500, r#"{"success":false}"#, false).await;
    assert!(matches!(
        driver(port).write(&order(fine)).await,
        WriteOutcome::Rejected(s) if s.get() == 500
    ));
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    assert_eq!(
        driver(closed).write(&order(fine)).await,
        WriteOutcome::NotSent(NotSentReason::NotConnected)
    );
    let (quiet, heard) = system(200, "{}", true).await;
    assert_eq!(
        driver(quiet).write(&order(fine)).await,
        WriteOutcome::Uncertain
    );
    assert_eq!(heard.lock().unwrap().len(), 1);
    // Success but no id, or the profile's check fails: it may exist, its id is unknown.
    let (port, _) = system(200, r#"{"success":true,"data":{}}"#, false).await;
    assert_eq!(
        driver(port).write(&order(fine)).await,
        WriteOutcome::Uncertain
    );
    let (port, _) = system(200, r#"{"success":false,"data":{"_id":3}}"#, false).await;
    assert_eq!(
        driver(port).write(&order(fine)).await,
        WriteOutcome::Uncertain
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_changed_since_it_was_read_is_refused_by_its_revision() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guarded.json");
    std::fs::write(
        &path,
        r#"{"profile":"stand-in/guarded","actions":{"close-work-order":{"label":"Close","method":"PUT",
        "path":["orders","current"],"fields":{"revision":{"kind":"text","max_bytes":64,"required":true},
        "note":{"kind":"text","max_bytes":200}},"body":{"Note":"{note}","Status":"closed"},
        "created_id":"/id","revision":{"field":"revision","header":"If-Match"}}}}"#,
    )
    .unwrap();
    let (port, seen) = system(412, r#"{"error":"changed"}"#, false).await;
    let mut d = native_http_json_write::open(
        &point("close-work-order"),
        &frame(
            format!("http://127.0.0.1:{port}/api/"),
            path.to_str().unwrap(),
            true,
        ),
        &mut session,
    )
    .unwrap()
    .0;
    let mut command = order(r#"{"revision":"r-7","note":"done"}"#);
    command = NativeWrite::new(
        command.id().clone(),
        point("close-work-order"),
        0,
        command.timeout(),
    )
    .with_parameters(command.parameters().to_vec());
    assert!(matches!(d.write(&command).await, WriteOutcome::Rejected(s) if s.get() == 412));
    let seen = seen.lock().unwrap();
    assert!(seen[0].1.contains("if-match: r-7"), "{}", seen[0].1);
}

#[test]
fn what_cannot_be_written_is_refused_at_open() {
    let open = |action: &str, endpoint: &str, profile: &str, consent: bool| {
        native_http_json_write::open(
            &point(action),
            &frame(endpoint.into(), profile, consent),
            &mut session,
        )
        .map(|_| ())
    };
    let good = "http://127.0.0.1:9/cmdbuild/services/rest/v3/";
    assert!(open("open-work-order", good, PROFILE, true).is_ok());
    assert!(
        open(
            "open-work-order",
            "https://cmms.example/cmdbuild/services/rest/v3/",
            PROFILE,
            false
        )
        .is_ok()
    );
    for (action, endpoint, profile, consent) in [
        ("delete-everything", good, PROFILE, true),
        ("open-work-order", good, PROFILE, false),
        (
            "open-work-order",
            "http://192.0.2.1/cmdbuild/services/rest/v3/",
            PROFILE,
            true,
        ),
        (
            "open-work-order",
            "https://cmms.example/api/v4/",
            PROFILE,
            false,
        ),
        (
            "open-work-order",
            "https://u:p@cmms.example/cmdbuild/services/rest/v3/",
            PROFILE,
            false,
        ),
        ("open-work-order", good, "/nonexistent/write.json", true),
    ] {
        assert!(
            open(action, endpoint, profile, consent).is_err(),
            "{action} {endpoint}"
        );
    }
    // Connecting may not take as long as the whole answer.
    let mut slow = frame(good.into(), PROFILE, true);
    slow.document = Some(format!(
        "[http_json_write]\nprofile = '{PROFILE}'\nconnect_timeout_ms = '500'\ntimeout_ms = '500'\n"
    ));
    assert!(native_http_json_write::open(&point("open-work-order"), &slow, &mut session).is_err());
    // A missing credential: refused, naming the reference only.
    let said = native_http_json_write::open(
        &point("open-work-order"),
        &frame(good.into(), PROFILE, true),
        &mut |_| Err("not set".into()),
    )
    .unwrap_err();
    assert!(said.contains("env:OPENMAINT_SESSION"), "{said}");
    // A profile whose path could leave its directory is not a profile.
    assert!(native_http_json_write::Profile::parse(
        br#"{"profile":"p","actions":{"a":{"label":"a","method":"POST","path":[".."],"fields":{},"body":{},"created_id":"/id"}}}"#
    )
    .is_err());
    native_http_json_write::manifest("p".into(), "0".repeat(64), 1).unwrap();
}
