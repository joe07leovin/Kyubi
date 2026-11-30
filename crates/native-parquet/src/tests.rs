#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::{
    ChannelAddress, DataGap, DeviceId, GapCause, Lost, MonoNs, Payload, PayloadEncoding,
    QualityClass, RawReading, Record, RunId, SourceChannel, SourceQuality, TimestampMs,
    testing::sample_log,
};
use std::{fs, path::Path, process::Command};

const LOST: u64 = 4;

fn records() -> Vec<Envelope> {
    let channel = SourceChannel {
        device: DeviceId::new("pump-7").unwrap(),
        adapter: "fixture".into(),
        address: ChannelAddress::new("discharge.pressure").unwrap(),
        encoding: PayloadEncoding::I64Be,
    };
    let mut id = SeqId::FIRST;
    let mut prev = sample_log().genesis();
    [1000, 1100, 2100]
        .into_iter()
        .enumerate()
        .map(|(i, ms)| {
            let t = TimestampMs::new(ms);
            let record = if i == 2 {
                Record::DataGap(DataGap {
                    channel: channel.id(),
                    // An overflow that counted what it dropped: its count reaches the file.
                    cause: GapCause::Overflow,
                    last_seen: t,
                    detected_at: t,
                    lost: Some(Lost {
                        values: LOST,
                        first: t,
                        last: t,
                    }),
                })
            } else {
                Record::RawPayload(RawReading {
                    channel: channel.clone(),
                    payload: Payload::from((51 + i as i64).to_be_bytes().to_vec()),
                    run: RunId::new(1),
                    t_wall: t,
                    t_origin: Some(t),
                    t_mono: MonoNs::new(0),
                    source_id: None,
                    source_quality: Some(SourceQuality {
                        class: QualityClass::Good,
                        native: Some(192),
                    }),
                    late: None,
                })
            };
            let envelope = Envelope::seal(id, prev, record);
            id = id.next().unwrap();
            prev = *envelope.hash();
            envelope
        })
        .collect()
}
fn draft(dir: &Path) -> SetupDraft {
    let mut d = declaration().unwrap().initial_draft().unwrap();
    for (k, v) in [
        ("destination", dir.to_str().unwrap()),
        ("plaintext", "approved"),
        ("window_ms", "1000"),
        (
            "mapping_lines",
            r#"[{"part":"value","field":"pressure","by":"operator"}]"#,
        ),
    ] {
        d.values.insert(k.into(), v.into());
    }
    d
}
fn archive(d: &SetupDraft) -> Archive {
    configure(d, &sample_log().to_string(), None).unwrap()
}
fn folder(dir: &Path) -> std::path::PathBuf {
    dir.join(digest(sample_log().to_string().as_bytes()))
}

#[test]
fn setup_requires_consent_and_bounds_before_open() {
    let root = tempfile::tempdir().unwrap();
    for (k, v) in [
        ("plaintext", "disabled"),
        ("file_bytes", "9999999999"),
        ("window_ms", "0"),
        ("mapping_lines", r#"[{"part":"sequence","field":"time"}]"#),
        ("destination", "relative"),
    ] {
        let mut d = draft(root.path());
        d.values.insert(k.into(), v.into());
        assert!(configure(&d, "log", None).is_err(), "{k}");
    }
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}
#[tokio::test]
async fn duckdb_reads_sealed_rows_after_restart_and_overlapping_replay() {
    let temp = tempfile::tempdir().unwrap();
    let d = draft(temp.path());
    let rows = records();
    let mut native = Native::default();
    native
        .open(sample_log(), d.clone(), vec![], Default::default())
        .await
        .unwrap();
    native.deliver(rows[..1].to_vec()).await.unwrap();
    native.close().await.unwrap();
    native
        .open(sample_log(), d, vec![], Default::default())
        .await
        .unwrap();
    assert_eq!(native.deliver(rows.clone()).await.unwrap(), rows[2].id());
    native.deliver(rows.clone()).await.unwrap();
    let dir = folder(temp.path());
    let python = std::env::var_os("KYUBI_PARQUET_DUCKDB_PYTHON").unwrap();
    let output = Command::new(python)
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/readback.py"))
        .arg(dir)
        .arg(rows[0].id().to_string())
        .args(rows.iter().map(|e| e.hash().to_string()))
        .arg(GapCause::Overflow.code().to_string())
        .arg(LOST.to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    println!("{}", String::from_utf8_lossy(&output.stdout));
}

#[tokio::test]
async fn interrupted_part_recovers_from_intent_before_acknowledging_replay() {
    let temp = tempfile::tempdir().unwrap();
    let d = draft(temp.path());
    let rows = records();
    let a = archive(&d);
    let dir = folder(temp.path());
    let buf = crate::part::encode(&a.log, None, &rows[..2], &a.layout, 8192).unwrap();
    let path = dir.join(format!("{}.parquet", digest(&buf)));
    // Force the atomic rename to fail after the intent is durable.
    fs::create_dir_all(&path).unwrap();
    assert!(a.deliver(&rows[..2]).await.is_err());
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    assert!(state["files"].as_array().unwrap().is_empty());
    assert!(state["pending"].is_object());
    fs::remove_dir(&path).unwrap();
    drop(a);
    archive(&d).deliver(&rows[..1]).await.unwrap();
    assert_eq!(fs::read(&path).unwrap(), buf);
    archive(&d).deliver(&rows).await.unwrap();
}

#[tokio::test]
async fn size_rolls_in_one_window_and_refuses_an_oversize_row() {
    let temp = tempfile::tempdir().unwrap();
    let d = draft(temp.path());
    let mut a = archive(&d);
    let rows = records();
    a.file_bytes = rows[..2]
        .iter()
        .map(|r| {
            crate::part::encode(&a.log, None, std::slice::from_ref(r), &a.layout, 8192)
                .unwrap()
                .len()
        })
        .max()
        .unwrap();
    a.deliver(&rows[..2]).await.unwrap();
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(folder(temp.path()).join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(state["files"].as_array().unwrap().len(), 2);
    a.file_bytes = 1;
    assert!(a.deliver(&rows[2..]).await.is_err());
}

fn bucket_archive(root: &Path, port: &str) -> Archive {
    let mut d = draft(root);
    for (key, value) in [
        ("destination", "s3://plant/line".into()),
        ("endpoint", format!("http://127.0.0.1:{port}")),
        ("access_key", "env:FIXTURE_ID".into()),
        ("secret_key", "env:FIXTURE_SECRET".into()),
    ] {
        d.values.insert(key.into(), value);
    }
    let creds = [("access_key", "sample"), ("secret_key", "test-secret")]
        .into_iter()
        .map(|(key, value)| {
            (
                key.into(),
                kyubi_credentials::SecretValue::new(
                    value.into(),
                    policy().unwrap().credential_value_bytes,
                )
                .unwrap(),
            )
        })
        .collect();
    configure(&d, &sample_log().to_string(), Some(&creds)).unwrap()
}

#[tokio::test]
async fn signed_bucket_resumes_after_partial_upload() {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Stdio};
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    if let Ok(port) = std::env::var("KYUBI_FIXTURE_BUCKET_PORT") {
        let root = std::env::current_dir().unwrap();
        bucket_archive(&root, &port)
            .deliver(&records()[..2])
            .await
            .unwrap();
        panic!("writer completed before the simulated crash");
    }
    let root = tempfile::tempdir().unwrap();
    let mut child = Server(
        Command::new(std::env::var_os("KYUBI_PARQUET_DUCKDB_PYTHON").unwrap())
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/bucket.py"))
            .arg(root.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let port = BufReader::new(child.0.stdout.take().unwrap())
        .lines()
        .next()
        .unwrap()
        .unwrap();
    let rows = records();
    let a = bucket_archive(root.path(), &port);
    fs::write(root.path().join("interrupt"), []).unwrap();
    // Run the real writer in a separate process. Kill it while the destination
    // has read only half the PUT body, before it makes that object visible.
    let mut writer = Server(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::signed_bucket_resumes_after_partial_upload",
            ])
            .current_dir(root.path())
            .env("KYUBI_FIXTURE_BUCKET_PORT", &port)
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !root.path().join("partial-seen").exists() {
        assert!(
            writer.0.try_wait().unwrap().is_none() && std::time::Instant::now() < deadline,
            "writer did not reach the partial PUT"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    writer.0.kill().unwrap();
    assert!(!writer.0.wait().unwrap().success());
    fs::remove_file(root.path().join("interrupt")).unwrap();
    let before = a
        .destination
        .read("manifest.json", a.policy.max_manifest_bytes)
        .await
        .unwrap()
        .unwrap();
    let state: serde_json::Value = serde_json::from_slice(&before.bytes).unwrap();
    let pending = state["pending"]["part"]["file"].as_str().unwrap();
    assert!(state["files"].as_array().unwrap().is_empty());
    assert!(
        a.destination
            .read(pending, a.file_bytes)
            .await
            .unwrap()
            .is_none()
    );
    drop(a);
    let reopened = bucket_archive(root.path(), &port);
    reopened.deliver(&rows).await.unwrap();
    let final_state = reopened
        .destination
        .read("manifest.json", reopened.policy.max_manifest_bytes)
        .await
        .unwrap()
        .unwrap();
    let committed: serde_json::Value = serde_json::from_slice(&final_state.bytes).unwrap();
    for part in committed["files"].as_array().unwrap() {
        let data = reopened
            .destination
            .read(part["file"].as_str().unwrap(), reopened.file_bytes)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(digest(&data.bytes), part["sha256"]);
    }
    assert!(
        reopened
            .destination
            .publish("manifest.json", before.bytes.to_vec(), Some(&before))
            .await
            .is_err()
    );
}

/// "Describe yourself" for a folder archive (hole 49): a writable folder answers each line its
/// columns really carry (as unchecked); a line naming a column it does not write (it takes its
/// setup's lines, not the contract's) is left unanswered, so the check says it is gone; a
/// folder that cannot be made or written is said.
#[tokio::test]
async fn a_folder_archive_describes_as_unchecked_and_a_missing_or_read_only_folder_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let mut native = Native(Some(archive(&draft(dir.path()))), Vec::new());
    native.lines(vec![
        MappedLine {
            part: "value".into(),
            field: "pressure".into(),
            layout_column: false,
        },
        MappedLine {
            part: "quality".into(),
            field: "quality".into(),
            layout_column: false,
        },
        // A contract renaming a column its setup does not: not written, so not claimed.
        MappedLine {
            part: "signal".into(),
            field: "point_name".into(),
            layout_column: false,
        },
    ]);
    let got = native.describe(Vec::new()).await.unwrap();
    assert_eq!(
        got,
        [
            DescribedField::self_made("pressure"),
            DescribedField::self_made("quality"),
        ]
    );
    kyubi_sink_process::conformance::describe_claims_only_what_is_written(
        &manifest(
            "native-parquet".into(),
            "0000000000000000000000000000000000000000000000000000000000000000".into(),
            1,
        )
        .unwrap(),
        &mut native,
        MappedLine {
            part: "value".into(),
            field: "pressure".into(),
            layout_column: false,
        },
        Vec::new(),
    )
    .await;
    // The archive folder itself made read-only (a permission a probe write sees; on Windows a
    // folder's read-only mark does not stop writes, so this part is the Unix case).
    #[cfg(unix)]
    {
        let archive_folder = folder(dir.path());
        let writable = fs::metadata(&archive_folder).unwrap().permissions();
        let mut readonly = writable.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&archive_folder, readonly).unwrap();
        let said = native.describe(Vec::new()).await.unwrap_err().to_string();
        // Back to exactly what it was, so the folder can be removed.
        fs::set_permissions(&archive_folder, writable).unwrap();
        assert!(said.contains("cannot be written"), "{said}");
    }
    // An archive folder under a file can never be made: said, not taken for a folder.
    let file = dir.path().join("a-file");
    fs::write(&file, b"x").unwrap();
    let mut native = Native(Some(archive(&draft(&file.join("archive")))), Vec::new());
    let said = native.describe(Vec::new()).await.unwrap_err().to_string();
    assert!(said.contains("cannot be made"), "{said}");
    // The probe leaves nothing behind.
    let mut native = Native(Some(archive(&draft(dir.path()))), Vec::new());
    native.describe(Vec::new()).await.unwrap();
    let left: Vec<_> = fs::read_dir(folder(dir.path()))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// "Describe yourself" for a bucket archive: the bucket answers HEAD for these keys; a bucket
/// that is gone, or that these keys may not use, is said. The answerer speaks only HEAD on
/// the bucket (the S3 double in tests/bucket.py serves objects, not buckets).
#[tokio::test]
async fn a_bucket_archive_asks_its_bucket_and_says_gone_or_forbidden() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let answer = std::sync::Arc::new(std::sync::Mutex::new("200 OK"));
    let status = answer.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let status = *status.lock().unwrap();
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                while !String::from_utf8_lossy(&request).contains("\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buf[..n]);
                }
                let text = String::from_utf8_lossy(&request).to_string();
                assert!(text.starts_with("HEAD /plant"), "{text}");
                assert!(text.contains("X-Amz-Signature") || text.contains("x-amz-signature"));
                let reply =
                    format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                socket.write_all(reply.as_bytes()).await.unwrap();
            });
        }
    });
    let root = tempfile::tempdir().unwrap();
    let mut native = Native(Some(bucket_archive(root.path(), &port)), Vec::new());
    assert!(native.describe(Vec::new()).await.unwrap().is_empty());
    *answer.lock().unwrap() = "404 Not Found";
    let said = native.describe(Vec::new()).await.unwrap_err().to_string();
    assert!(said.contains("bucket plant does not exist"), "{said}");
    *answer.lock().unwrap() = "403 Forbidden";
    let said = native.describe(Vec::new()).await.unwrap_err().to_string();
    assert!(said.contains("may not use bucket plant"), "{said}");
}
