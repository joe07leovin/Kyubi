//! The unchanged shared business suite, run against every profile this
//! generic package is given. One child run per profile: the child gets the
//! profile through `KYUBI_ODATA_SUITE` and `KYUBI_ODATA_PROFILE`. The source
//! mutations are profile data (`suite-*.json` beside the profile); a shared
//! case a profile's field table cannot express is skipped by name with the
//! reason the profile states, never silently.
mod common;
use kyubi_ingest_json::{
    conformance::{Case, Fixture, Observation},
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    plugin_host::{PluginHost, ProcessSpec},
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const SUITE: &str = "KYUBI_ODATA_SUITE";
const PROFILE: &str = "KYUBI_ODATA_PROFILE";
const INSTALLED: &str = "KYUBI_ODATA_INSTALLED";
const DRIVER: &str = "every_profile_passes_the_shared_suite";

/// Install this package's artifact through the real review and install path.
fn install(root: &Path) -> Result<PathBuf, String> {
    let installed = kyubi_config::packages::qualification::install_native(
        root,
        Path::new(env!("CARGO_BIN_EXE_native-odata")),
        native_odata::manifest,
    )?;
    if installed.package.manifest.resources != kyubi_core::adapter::ResourceKind::Business {
        return Err("Wrong installed resource".into());
    }
    Ok(installed.artifact)
}

struct Records {
    runtime: tokio::runtime::Runtime,
    server: tokio::task::JoinHandle<Result<(), String>>,
    host: PluginHost,
    transport: HttpReadTransport,
    endpoint: String,
    file: PathBuf,
    settings: Value,
    mapping: Vec<u8>,
    record: Value,
    suite: Value,
    _root: tempfile::TempDir,
}
impl Drop for Records {
    fn drop(&mut self) {
        self.server.abort();
    }
}
/// The suite and profile to run: the child's environment, or (in the parent
/// run) the first suite that expresses every shared case.
fn selected() -> Result<(PathBuf, Value, String), String> {
    if let (Some(suite), Some(profile)) = (std::env::var_os(SUITE), std::env::var_os(PROFILE)) {
        let suite = PathBuf::from(suite);
        let value = common::json(&suite)?;
        let profile = profile.into_string().map_err(|_| "Invalid profile name")?;
        return Ok((suite, value, profile));
    }
    for (folder, name) in common::suites()? {
        let value = common::json(&folder.join(&name))?;
        if value["not_expressible"]
            .as_object()
            .is_some_and(|skips| skips.is_empty())
        {
            let profile = value["profiles"][0]
                .as_str()
                .ok_or("Suite without profiles")?
                .to_owned();
            return Ok((folder.join(name), value, profile));
        }
    }
    Err("No profile expresses every shared case".into())
}
impl Records {
    fn new() -> Result<Self, String> {
        let (suite_path, suite, profile) = selected()?;
        let folder = suite_path.parent().ok_or("Suite folder")?.to_owned();
        let limits = native_odata::policy()?;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        // A child run uses the package its parent installed once for all
        // profiles; the parent's own run installs per test.
        let artifact = match std::env::var_os(INSTALLED) {
            Some(artifact) => PathBuf::from(artifact),
            None => install(root.path())?,
        };
        let settings = common::load(&folder, &profile, None)?;
        let mapping = native_odata::mapping_for(&settings)?.to_vec();
        let mut record = common::json(&folder.join(suite["record"].as_str().ok_or("record")?))?;
        if let Some(index) = suite["index"].as_u64() {
            record = record
                .get_mut(index as usize)
                .map(Value::take)
                .ok_or("Suite index")?;
        }
        if !record.is_object() {
            return Err("Suite record must be one entity".into());
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(limits.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let guard = runtime.enter();
        let file = root.path().join("record.json");
        // Bind in advance: no port-selection race.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let routes = vec![native_odata::route(&settings, file.clone())?];
        let server = runtime.spawn(async move { native_odata::serve(listener, routes).await });
        let host = PluginHost::new(
            ProcessSpec {
                executable: artifact,
                arguments: vec![],
                environment: Default::default(),
            },
            limits.process,
        )
        .map_err(|e| e.to_string())?;
        let endpoint = format!("http://{address}/");
        let transport = HttpReadTransport::new(
            HttpReadConfig {
                base_url: endpoint.clone(),
                headers: vec![("accept".into(), "application/json".into())],
                allow_loopback_http: true,
                trust: TrustRoots::System,
            },
            limits.http,
        )
        .map_err(|e| e.to_string())?;
        runtime
            .block_on(kyubi_ingest_json::business_reader::check(&host))
            .map_err(|e| e.to_string())?;
        drop(guard);
        Ok(Self {
            runtime,
            server,
            host,
            transport,
            endpoint,
            file,
            settings,
            mapping,
            record,
            suite,
            _root: root,
        })
    }
}
/// Apply one profile-stated mutation: renames, removals, then values set.
fn mutate(value: &mut Value, entry: &Value) -> Result<(), String> {
    let object = value.as_object_mut().ok_or("Object")?;
    for (old, new) in entry["rename"].as_object().into_iter().flatten() {
        let moved = object
            .remove(old)
            .ok_or(format!("No field {old} to rename"))?;
        object.insert(new.as_str().ok_or("rename")?.to_owned(), moved);
    }
    for name in entry["remove"].as_array().into_iter().flatten() {
        let name = name.as_str().ok_or("remove")?;
        object
            .remove(name)
            .ok_or(format!("No field {name} to remove"))?;
    }
    for (name, set) in entry["set"].as_object().into_iter().flatten() {
        object.insert(name.clone(), set.clone());
    }
    Ok(())
}
impl Fixture for Records {
    fn mapping(&self) -> &[u8] {
        &self.mapping
    }
    fn limits(&self) -> Result<kyubi_ingest_json::business_reader::Limits, String> {
        native_odata::policy()
    }
    fn observe(&mut self, case: Option<Case>, other: bool) -> Result<Observation, String> {
        let mut value = self.record.clone();
        if let Some(case) = case {
            let entry = &self.suite["cases"][format!("{case:?}")];
            if !entry["other_only"].as_bool().unwrap_or(false) || other {
                mutate(&mut value, entry)?;
            }
        }
        let raw = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        std::fs::write(&self.file, &raw).map_err(|e| e.to_string())?;
        let mut settings = self.settings.clone();
        settings["endpoint"] = json!(self.endpoint);
        if other {
            settings["instance"] = self.suite["other_instance"].clone();
        }
        let binding = native_odata::binding(&settings)?;
        let limits = self.limits()?;
        let page=self.runtime.block_on(async {
            let plan=self.host.plan_read("plan",&json!({"settings":settings,"cursor":null}),limits.plan).await.map_err(|e|e.to_string())?;
            let response=self.transport.get(&plan).await.map_err(|e|e.to_string())?;
            response.ensure_success().map_err(|e|e.to_string())?;
            self.host.decode_page("decode",&json!({"settings":settings,"body":std::str::from_utf8(&response.body).map_err(|e|e.to_string())?}),&binding,limits.page).await.map_err(|e|e.to_string())
        })?;
        Ok(Observation { raw, page })
    }
}
kyubi_ingest_json::business_contract_tests!(Records::new());

/// Runs this same test binary once per profile, all at once, so every profile
/// meets the unchanged shared suite. Fails if a profile has no suite file, a
/// skip has no reason, or a skip names no shared case.
#[test]
fn every_profile_passes_the_shared_suite() -> Result<(), String> {
    if std::env::var_os(SUITE).is_some() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // One reviewed install serves every child run; it lives until they end.
    let installed_root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let artifact = install(installed_root.path())?;
    let mut runs = Vec::new();
    for (folder, name) in common::suites()? {
        let path = folder.join(&name);
        let suite = common::json(&path)?;
        let skips: Vec<String> = suite["not_expressible"]
            .as_object()
            .ok_or(format!("{name}: not_expressible"))?
            .iter()
            .map(|(case, reason)| match reason.as_str() {
                Some(text) if !text.trim().is_empty() => Ok(case.clone()),
                _ => Err(format!("{name}: skipped {case} without a reason")),
            })
            .collect::<Result<_, _>>()?;
        for profile in suite["profiles"].as_array().ok_or("profiles")? {
            let profile = profile.as_str().ok_or("profile")?.to_owned();
            let mut command = std::process::Command::new(&exe);
            command
                .env(SUITE, &path)
                .env(PROFILE, &profile)
                .env(INSTALLED, &artifact)
                .args(["--exact", "--skip", DRIVER])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            for case in &skips {
                command.args(["--skip", case]);
            }
            let child = command.spawn().map_err(|e| e.to_string())?;
            runs.push((folder.clone(), profile, skips.clone(), child));
        }
    }
    let mut covered = Vec::new();
    let mut failures = Vec::new();
    for (folder, profile, skips, child) in runs {
        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let summary = stdout
            .lines()
            .find(|line| line.starts_with("test result: ok."));
        let count = |label: &str| -> Option<usize> {
            let before = summary?.split(label).next()?;
            before
                .rsplit([' ', '.'])
                .find(|s| !s.is_empty())?
                .parse()
                .ok()
        };
        let (passed, filtered) = (count(" passed"), count(" filtered out"));
        if !output.status.success() {
            failures.push(format!(
                "{}/{profile} failed the shared suite:\n{stdout}{}",
                folder.display(),
                String::from_utf8_lossy(&output.stderr)
            ));
        } else if filtered != Some(skips.len() + 1) || passed.is_none_or(|n| n == 0) {
            failures.push(format!(
                "{}/{profile}: a skip names no shared case: {summary:?}",
                folder.display()
            ));
        } else {
            println!(
                "{profile}: {} shared cases passed; not expressible: {skips:?}",
                passed.unwrap_or(0)
            );
        }
        covered.push((folder, profile));
    }
    for (folder, profile) in common::profiles()? {
        if !covered.contains(&(folder.clone(), profile.clone())) {
            failures.push(format!(
                "{}/{profile} has no shared-suite file",
                folder.display()
            ));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}
