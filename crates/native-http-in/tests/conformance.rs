//! Actual process/HTTP proof plus the unchanged shared installed-source exercise.
#![allow(clippy::unwrap_used)]
use kyubi_push_source::Codec;
#[test]
fn native_http_handoff_and_crash_probe() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
    )
    .arg(root.join("crates/kyubi-push-source/tests/probe.py"))
    .arg("native-http-in")
    .arg(env!("CARGO_BIN_EXE_native-http-in"))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("PASS:"));
}
#[tokio::test(flavor = "multi_thread")]
async fn installed_shared_source_contract() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut settings = native_http_in::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings
        .values
        .insert("unauthenticated_loopback".into(), "true".into());
    settings.values.insert("token".into(), String::new());
    kyubi_push_source::installed_fixture::fixture(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-http-in")),
        native_http_in::manifest,
        &root.join("connectors/native-http-in/simulate.py"),
        native_http_in::JsonPush::points(&settings).unwrap(),
        native_http_in::policy().unwrap().poll_ms,
    )
    .await;
}

#[test]
fn reviewed_profile_runs_the_unchanged_http_handoff_and_crash_probe() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
    )
    .arg(root.join("crates/kyubi-push-source/tests/probe.py"))
    .arg("native-http-in")
    .arg(env!("CARGO_BIN_EXE_native-http-in"))
    .arg("--profile")
    .arg(root.join("config/translation/http.json"))
    .arg("--fixture")
    .arg(root.join("config/translation/http-fixture.json"))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn reference_language_calls_the_shared_translation_contract() {
    use kyubi_clr::{
        Limits,
        profile::{Profile, Wire},
        proof::Case,
    };
    use std::{io::Write, sync::Arc};
    let limits: Limits =
        serde_json::from_str(include_str!("../../../config/translation/limits.json")).unwrap();
    let language = Arc::new(
        Profile::load(
            include_bytes!("../../../config/translation/http.json"),
            limits.clone(),
        )
        .unwrap(),
    );
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../config/translation/http-fixture.json"
    ))
    .unwrap();
    let values: Vec<Box<serde_json::value::RawValue>> =
        serde_json::from_str(fixture["valid_batch"].as_str().unwrap()).unwrap();
    let samples = values
        .iter()
        .map(|v| Wire {
            path: "push/temperature".into(),
            bytes: v.get().as_bytes().to_vec(),
        })
        .collect();
    let source = kyubi_core::SourceChannel {
        device: kyubi_core::DeviceId::new("translation-reference").unwrap(),
        adapter: native_http_in::policy().unwrap().namespace,
        address: kyubi_core::ChannelAddress::new("temperature").unwrap(),
        encoding: kyubi_core::PayloadEncoding::Json,
    };
    let case = Case::from_profile(language, samples, source, limits).unwrap();
    let store = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::LogId::raw(
        kyubi_core::EdgeId::new("translation-reference").unwrap(),
    ));
    let mut file = tempfile::tempfile().unwrap();
    kyubi_clr::proof::contract(store, case, |wire| {
        file.write_all(&wire.bytes).unwrap();
        file.sync_all().unwrap();
        Ok(())
    })
    .await
    .unwrap();
}
