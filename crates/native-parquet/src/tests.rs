#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::{
    ChannelAddress, DataGap, DeviceId, GapCause, MonoNs, Payload, PayloadEncoding, QualityClass,
    RawReading, Record, RunId, SourceChannel, SourceQuality, TimestampMs, testing::sample_log,
};
use std::{fs, path::Path, process::Command};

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
                    cause: GapCause::Disconnected,
                    last_seen: t,
                    detected_at: t,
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
        .arg(GapCause::Disconnected.code().to_string())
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

/// The answer a generated screen gets names exactly the files and columns this archive writes:
/// the manifest under `location`/`directory`, each listed file's name pattern, and every column
/// of the written Parquet schema under its `column_<slot>`. No credential field is passed.
fn answer_matches_what_was_written(
    answer: &kyubi_adapter_contract::adapter_sink::ScreenAnswer,
    manifest: &[u8],
    file: &[u8],
) {
    use parquet::file::reader::{FileReader, SerializedFileReader};
    let names = &answer.names;
    assert!(
        names.keys().all(
            |k| !["access_key", "secret_key", "plaintext", "mapping_lines"].contains(&k.as_str())
        ),
        "{names:?}"
    );
    let state: serde_json::Value = serde_json::from_slice(manifest).unwrap();
    let part = &state["files"][0];
    let pattern = &names["file_pattern"];
    assert_eq!(
        part["file"].as_str().unwrap(),
        pattern.replace("{sha256}", part["sha256"].as_str().unwrap())
    );
    let reader = SerializedFileReader::new(bytes::Bytes::copy_from_slice(file)).unwrap();
    let written: std::collections::BTreeSet<String> = reader
        .metadata()
        .file_metadata()
        .schema_descr()
        .columns()
        .iter()
        .map(|c| c.name().to_owned())
        .collect();
    let answered: std::collections::BTreeSet<String> = names
        .iter()
        .filter(|(k, _)| k.starts_with("column_"))
        .map(|(_, v)| v.clone())
        .collect();
    assert_eq!(answered, written);
    // The signed mapping line renamed the value column; the answer follows it.
    assert_eq!(names["column_floating_value"], "pressure");
}

#[tokio::test]
async fn a_screen_is_told_the_folder_files_and_columns_the_archive_writes() {
    let root = tempfile::tempdir().unwrap();
    let d = draft(root.path());
    archive(&d).deliver(&records()).await.unwrap();
    let answer = screen_answer(&d, Some(sample_log().edge.as_str())).unwrap();
    assert_eq!(answer.names["location"], root.path().to_str().unwrap());
    let dir = std::path::Path::new(&answer.names["location"]).join(&answer.names["directory"]);
    assert_eq!(dir, folder(root.path()));
    let manifest = fs::read(dir.join(&answer.names["manifest"])).unwrap();
    let state: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    let file = fs::read(dir.join(state["files"][0]["file"].as_str().unwrap())).unwrap();
    answer_matches_what_was_written(&answer, &manifest, &file);
    // No collector identity: refused with why, never a guessed directory.
    assert!(screen_answer(&d, None).is_err());
}

#[tokio::test]
async fn a_screen_is_told_the_bucket_objects_and_columns_the_archive_writes() {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Stdio};
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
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
    let a = bucket_archive(root.path(), &port);
    a.deliver(&records()).await.unwrap();
    let mut d = draft(root.path());
    for (key, value) in [
        ("destination", "s3://plant/line".to_owned()),
        ("endpoint", format!("http://127.0.0.1:{port}")),
        ("access_key", "env:FIXTURE_ID".into()),
        ("secret_key", "env:FIXTURE_SECRET".into()),
    ] {
        d.values.insert(key.into(), value);
    }
    let answer = screen_answer(&d, Some(sample_log().edge.as_str())).unwrap();
    assert_eq!(
        (&answer.names["location"][..], &answer.names["endpoint"][..]),
        (
            "s3://plant/line",
            format!("http://127.0.0.1:{port}").as_str()
        )
    );
    // The objects are at `<endpoint>/<bucket>/<prefix>/<directory>/<name>`, addressed only
    // from the answer.
    let (bucket, prefix) = answer.names["location"]
        .strip_prefix("s3://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let object = |name: &str| {
        format!(
            "{}/{bucket}/{prefix}/{}/{name}",
            answer.names["endpoint"], answer.names["directory"]
        )
    };
    let get = |url: String| async move {
        let res = reqwest::get(url).await.unwrap();
        assert!(res.status().is_success());
        res.bytes().await.unwrap()
    };
    let manifest = get(object(&answer.names["manifest"])).await;
    let state: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    let file = get(object(state["files"][0]["file"].as_str().unwrap())).await;
    answer_matches_what_was_written(&answer, &manifest, &file);
}
