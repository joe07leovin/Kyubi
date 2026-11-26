//! Adapter fixture composition into the existing installed qualification path.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::{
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
/// A package's declared loopback simulator, started from its smoke case and stopped on drop.
pub struct Simulator {
    _peer: Owned,
    /// The endpoint the simulator announced.
    pub endpoint: String,
    /// The declared smoke case.
    pub case: toml::Value,
    vars: BTreeMap<&'static str, String>,
    _work: tempfile::TempDir,
}
impl Simulator {
    /// Start the simulator of `case_id` in `smoke`, as the smoke qualification does.
    pub fn start(smoke: &Path, case_id: &str) -> Self {
        // Keep ordinary paths: canonicalize() introduces Windows verbatim paths, where
        // forward slashes in Python command arguments stop being valid separators.
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let work = tempfile::tempdir().unwrap();
        let document: toml::Value =
            toml::from_str(&std::fs::read_to_string(smoke).unwrap()).unwrap();
        let case = document["case"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"].as_str() == Some(case_id))
            .unwrap()
            .clone();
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
            .expect("declared simulator must announce READY")
            .to_owned();
        vars.insert("endpoint", endpoint.clone());
        if let Some((_, port)) = endpoint.rsplit_once(':')
            && port.parse::<u16>().is_ok()
        {
            vars.insert("port", port.into());
        }
        Self {
            _peer: peer,
            endpoint,
            case,
            vars,
            _work: work,
        }
    }
    /// The case's declared settings with the simulator's endpoint filled in.
    pub fn settings(&self) -> BTreeMap<String, String> {
        self.case["settings"]
            .as_table()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), expand(v.as_str().unwrap(), &self.vars)))
            .collect()
    }
}
/// Own the declared loopback peer, install via the shared installer, and call
/// `qualify_cases`. No alternate factory, WAL or conformance exercise lives here.
pub async fn qualify_smoke(
    binary: &Path,
    manifest: impl Fn(String, String, u64) -> Result<AdapterManifest, String>,
    smoke: &Path,
    case_id: &str,
) {
    let simulator = Simulator::start(smoke, case_id);
    qualify_endpoint(
        binary,
        manifest,
        &simulator.case,
        simulator.settings(),
        |v| expand(v, &simulator.vars),
    )
    .await;
}

/// Exercise the installed source against a caller-owned loopback endpoint.
/// Uses exactly the same installation, outage and durable measurement as smoke qualification.
pub async fn qualify_endpoint(
    binary: &Path,
    manifest: impl Fn(String, String, u64) -> Result<AdapterManifest, String>,
    case: &toml::Value,
    settings_values: BTreeMap<String, String>,
    expand_value: impl Fn(&str) -> String,
) {
    let case_id = case["id"].as_str().unwrap();
    let work = tempfile::tempdir().unwrap();
    let installed = super::install_native(work.path(), binary, manifest).unwrap();
    let mut settings = installed.package.manifest.setup.initial_draft().unwrap();
    settings.values.extend(settings_values);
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
            resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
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
        .contains(&kyubi_adapter_contract::adapter::ReadCapability::Browse)
    {
        let factory = super::installed::factory_with_credentials(
            installed.state.clone(),
            kyubi_core::EdgeId::new("source-smoke-fixture").unwrap(),
            kyubi_config::bootstrap_policy().unwrap(),
            credentials.clone(),
        );
        kyubi_adapter_contract::adapter_capabilities::BrowseFactory::browse(&factory, &definition)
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
                .insert(key.clone(), expand_value(value.as_str().unwrap()));
        }
        replay
    });
    let mut cases = super::case_document();
    cases["cases"] = serde_json::json!([{"state":installed.state,"edge":"source-smoke-fixture","definition":definition,"replay":replay,"history":null,"fixture_credentials":credentials}]);
    super::qualify_cases(&serde_json::to_vec(&cases).unwrap()).await;
}
