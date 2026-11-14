//! Adapter fixture composition into the existing installed qualification path.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    adapter::AdapterManifest,
    adapter_capabilities::SourceDefinition,
    installed_sources::{InstalledConnection, SourcePolicy},
};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
};
struct Owned(Child);
impl Drop for Owned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn expand(value: &str, vars: &BTreeMap<&str, String>) -> String {
    vars.iter().fold(value.to_owned(), |s, (k, v)| {
        s.replace(&format!("{{{k}}}"), v)
    })
}
/// Own the declared loopback peer, install via the shared installer, and call
/// `qualify_cases`. No alternate factory, WAL or conformance exercise lives here.
pub async fn qualify_smoke(
    binary: &Path,
    manifest: impl Fn(String, String, u64) -> Result<AdapterManifest, String>,
    smoke: &Path,
    case_id: &str,
) {
    run_smoke(binary, manifest, smoke, case_id, false).await;
}

/// Run the unchanged replay exercise with real installed processes and an in-memory log.
/// This isolates receipt ordering; it does not qualify filesystem durability.
pub async fn qualify_replay_smoke(
    binary: &Path,
    manifest: impl Fn(String, String, u64) -> Result<AdapterManifest, String>,
    smoke: &Path,
    case_id: &str,
) {
    run_smoke(binary, manifest, smoke, case_id, true).await;
}

async fn run_smoke(
    binary: &Path,
    manifest: impl Fn(String, String, u64) -> Result<AdapterManifest, String>,
    smoke: &Path,
    case_id: &str,
    replay_only: bool,
) {
    // Keep ordinary paths: canonicalize() introduces Windows verbatim paths, where
    // forward slashes in Python command arguments stop being valid separators.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let work = tempfile::tempdir().unwrap();
    let document: toml::Value = toml::from_str(&std::fs::read_to_string(smoke).unwrap()).unwrap();
    let case = document["case"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"].as_str() == Some(case_id))
        .unwrap();
    let python =
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").expect("explicit fixture interpreter");
    let mut vars = BTreeMap::from([
        ("root", root.display().to_string()),
        ("work", work.path().display().to_string()),
        ("python", python.to_string_lossy().into_owned()),
        ("port", "0".into()),
        (
            "receipts",
            work.path().join("receipts.jsonl").display().to_string(),
        ),
        ("suffix", if cfg!(windows) { ".exe" } else { "" }.into()),
    ]);
    vars.insert(
        "owner",
        format!(
            "source-smoke-{}",
            work.path().file_name().unwrap().to_string_lossy()
        ),
    );
    let argv: Vec<_> = case["simulator_command"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| expand(v.as_str().unwrap(), &vars))
        .collect();
    let mut peer = Owned(
        Command::new(&argv[0])
            .args(&argv[1..])
            .current_dir(root)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("start declared simulator with ordinary paths"),
    );
    let mut line = String::new();
    BufReader::new(peer.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let endpoint = line
        .trim()
        .strip_prefix("READY ")
        .expect("declared simulator must announce READY");
    vars.insert("endpoint", endpoint.into());
    if let Some((_, port)) = endpoint.rsplit_once(':')
        && port.parse::<u16>().is_ok()
    {
        vars.insert("port", port.into());
    }
    let installed = super::install_native(work.path(), binary, manifest).unwrap();
    let mut settings = installed.package.manifest.setup.initial_draft().unwrap();
    for (key, value) in case["settings"].as_table().unwrap() {
        settings
            .values
            .insert(key.clone(), expand(value.as_str().unwrap(), &vars));
    }
    let mut credentials = BTreeMap::new();
    for field in &installed.package.manifest.credentials {
        if let Some(reference) = settings.values.get(&field.field).filter(|r| !r.is_empty()) {
            let name = reference
                .strip_prefix("env:")
                .expect("fixture reference grammar");
            let value = case
                .get("environment")
                .and_then(|v| v.get(name))
                .and_then(toml::Value::as_str)
                .expect("credential fixture value must be declared in this case");
            credentials.insert(field.field.clone(), value.to_owned());
        }
    }
    let mut policy: toml::Value =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    if let Some(overrides) = case.get("policy").and_then(toml::Value::as_table) {
        for (k, v) in overrides {
            policy[k] = v.clone();
        }
    }
    let policy: SourcePolicy = policy.try_into().unwrap();
    let definition = SourceDefinition {
        connection: InstalledConnection {
            id: case_id.into(),
            adapter: installed.package.manifest.id.clone(),
            version: installed.package.manifest.version.clone(),
            digest: installed.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: case["channels"].clone().try_into().unwrap(),
            policy,
        },
        runtime_profile: None,
        security: kyubi_config::bootstrap_policy().unwrap().security,
    };
    // Check installed resolution, transient credentials and portable process launch
    // even when this machine cannot open the reference WAL afterwards.
    if installed
        .package
        .manifest
        .capabilities
        .contains(&kyubi_core::adapter::ReadCapability::Browse)
    {
        let factory = super::installed::factory_with_credentials(
            installed.state.clone(),
            kyubi_core::EdgeId::new("source-smoke-fixture").unwrap(),
            kyubi_config::bootstrap_policy().unwrap(),
            credentials.clone(),
        );
        kyubi_core::adapter_capabilities::BrowseFactory::browse(&factory, &definition)
            .await
            .expect("installed fixture must resolve, open and browse before WAL qualification");
    }
    let replay = case.get("replay_settings").map(|settings| {
        let mut replay = definition.clone();
        for (key, value) in settings.as_table().unwrap() {
            replay
                .connection
                .settings
                .values
                .insert(key.clone(), expand(value.as_str().unwrap(), &vars));
        }
        replay
    });
    if replay_only {
        let edge = kyubi_core::EdgeId::new("source-smoke-fixture").unwrap();
        let log = kyubi_core::LogId::raw(edge.clone());
        let definition = replay.as_ref().unwrap_or(&definition);
        let context = super::reference_context(definition, log.clone());
        let factory = super::installed::factory_with_credentials(
            installed.state.clone(),
            edge,
            kyubi_config::bootstrap_policy().unwrap(),
            credentials,
        );
        let mut store = kyubi_core::testing::InMemoryLogStore::new(log);
        let deadline = super::case_document()["deadline_ms"].as_u64().unwrap();
        tokio::time::timeout(
            std::time::Duration::from_millis(deadline),
            super::exercise_replay(&factory, definition, context, &mut store, None),
        )
        .await
        .expect("replay exercise deadline")
        .expect("shared replay exercise");
        return;
    }
    let mut cases = super::case_document();
    cases["cases"] = serde_json::json!([{"state":installed.state,"edge":"source-smoke-fixture","definition":definition,"replay":replay,"history":null,"fixture_credentials":credentials}]);
    super::qualify_cases(&serde_json::to_vec(&cases).unwrap()).await;
}
