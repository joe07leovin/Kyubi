//! Disposable installed package, a profile's loopback simulator and the
//! package's own host path (headers, login, one request, decode by plugin).
#![allow(dead_code)]
use kyubi_ingest_json::{
    business_reader::{self, Limits},
    delivery::DeliveryError,
    mapping::JsonMapping,
    outbox::Outbox,
    plugin::read::DecodedPage,
    plugin_host::{PluginHost, ProcessSpec},
    traversal::{RetainedPage, TraversalError, TraversalReport, traverse},
};
use native_http_json::{Profile, RestSettings, host, simulator};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

/// Fixture-only credential values, resolved instead of the environment.
pub const SECRETS: &[(&str, &str)] = &[
    ("env:MAXIMO_APIKEY", "fixture-only-key"),
    ("env:TULIP_API_KEY", "fixture-only-key"),
    ("env:TULIP_API_SECRET", "fixture-only-secret"),
    ("env:EMAINT_USERNAME", "fixture-user"),
    ("env:EMAINT_PASSWORD", "fixture-password"),
    ("env:OPENMAINT_SESSION", "fixture-session"),
];

pub fn resolve(reference: &str) -> Result<String, String> {
    SECRETS
        .iter()
        .find(|(r, _)| *r == reference)
        .map(|(_, v)| (*v).to_owned())
        .ok_or_else(|| format!("No fixture value for {reference}"))
}

/// The connectors folder.
pub fn connectors() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors")
}

/// Every profile folder of this package, found by its `profile.json`.
pub fn profiles() -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(connectors()).map_err(|e| e.to_string())? {
        let dir = entry.map_err(|e| e.to_string())?.path();
        if dir.join("profile.json").is_file() {
            let profile = Profile::load(&dir)?;
            if profile.name != dir.file_name().and_then(|n| n.to_str()).unwrap_or_default() {
                return Err(format!("{} names another folder", dir.display()));
            }
            names.push(profile.name);
        }
    }
    names.sort();
    Ok(names)
}

pub fn read_json(path: &Path) -> Result<Value, String> {
    serde_json::from_slice(&std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Headers a profile's simulator requires: the resolved real-settings
/// credentials (when present) and, with a login, the login headers.
type Pairs = Vec<(String, String)>;

fn required(settings: &RestSettings) -> Result<(Pairs, Pairs), String> {
    let data = host::headers(&settings.headers, &mut |r| resolve(r))?;
    let login = match &settings.login {
        Some(login) => {
            let mut all = data.clone();
            all.extend(host::headers(&login.headers, &mut |r| resolve(r))?);
            all
        }
        None => vec![],
    };
    Ok((data, login))
}

/// Names a package a parent test run installed for its child runs.
pub const INSTALLED: &str = "KYUBI_HTTP_JSON_INSTALLED";

/// Install the package through the real review and install path into `root`
/// (owned and removed by the caller).
pub fn install(root: &Path) -> Result<PathBuf, String> {
    let installed = kyubi_config::packages::qualification::install_native(
        root,
        Path::new(env!("CARGO_BIN_EXE_native-http-json")),
        native_http_json::manifest,
    )?;
    if installed.package.manifest.resources
        != kyubi_adapter_contract::adapter::ResourceKind::Business
    {
        return Err("Wrong installed resource".into());
    }
    Ok(installed.artifact)
}

/// Immutable code shared by overlapping fixtures; their mutable state stays separate.
pub struct Artifact {
    pub root: tempfile::TempDir,
    pub path: PathBuf,
}

/// A weak cache does not keep temporary installs alive after their last owner.
#[derive(Default)]
pub struct ArtifactCache(Mutex<Weak<Artifact>>);
impl ArtifactCache {
    pub fn get(&self) -> Result<Arc<Artifact>, String> {
        let mut cached = self
            .0
            .lock()
            .map_err(|_| "Fixture artifact cache poisoned")?;
        if let Some(artifact) = cached.upgrade() {
            return Ok(artifact);
        }
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = install(root.path())?;
        let artifact = Arc::new(Artifact { root, path });
        *cached = Arc::downgrade(&artifact);
        Ok(artifact)
    }
}

pub fn artifact() -> Result<Arc<Artifact>, String> {
    static CACHE: ArtifactCache = ArtifactCache(Mutex::new(Weak::new()));
    CACHE.get()
}

pub struct Rig {
    pub runtime: tokio::runtime::Runtime,
    server: tokio::task::JoinHandle<Result<(), String>>,
    pub plugin: PluginHost,
    pub dir: PathBuf,
    pub profile: Profile,
    pub file: PathBuf,
    pub endpoint: String,
    pub root: tempfile::TempDir,
    /// Requests the simulator received.
    pub requests: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    _artifact: Option<Arc<Artifact>>,
}
impl Drop for Rig {
    fn drop(&mut self) {
        self.server.abort();
    }
}
impl Rig {
    /// Start `name`'s simulator answering `settings` (a file of the profile;
    /// None: its demo settings). With `secured`, the simulator requires the
    /// credentials of the profile's real settings (or its login).
    pub fn new(
        name: &str,
        settings: Option<&str>,
        records: Option<&[Value]>,
        secured: bool,
    ) -> Result<Self, String> {
        let limits = native_http_json::policy()?;
        let dir = connectors().join(name);
        let profile = Profile::load(&dir)?;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        // Child profiles use their parent's install. Parent cases share that
        // same immutable owner instead of flooding disk with private code copies.
        let (artifact, owner) = match std::env::var_os(INSTALLED) {
            Some(artifact) => (PathBuf::from(artifact), None),
            None => {
                let owner = artifact()?;
                (owner.path.clone(), Some(owner))
            }
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(limits.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let guard = runtime.enter();
        let file = root.path().join("record.json");
        // The part of the profile these settings belong to (else the main one).
        let runs = profile.runs();
        let run = settings
            .and_then(|file| runs.iter().find(|run| run.settings == file))
            .unwrap_or(&runs[0]);
        let (record, also) = match records {
            Some(list) => (serde_json::to_vec(list).map_err(|e| e.to_string())?, None),
            None => (
                std::fs::read(dir.join(&run.record)).map_err(|e| e.to_string())?,
                run.also.as_ref().map(|f| dir.join(f)),
            ),
        };
        std::fs::write(&file, record).map_err(|e| e.to_string())?;
        let answered = read_json(&dir.join(settings.unwrap_or(&profile.settings)))?;
        let answered = RestSettings::parse(&answered, &limits)?;
        let (headers, login) = if secured {
            let real = match &profile.real_settings {
                Some(real) => RestSettings::parse(&read_json(&dir.join(real))?, &limits)?,
                None => answered.clone(),
            };
            required(&real)?
        } else {
            (vec![], vec![])
        };
        let login = if answered.login.is_some() {
            required(&answered)?.1
        } else {
            login
        };
        // Bind in advance: no port-selection race.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let endpoint = format!("http://{address}/{}", profile.simulator.base);
        let sim = simulator::Simulator {
            settings: answered,
            shape: profile.simulator.clone(),
            record: file.clone(),
            also,
            headers,
            login,
            requests: Default::default(),
        };
        let requests = std::sync::Arc::clone(&sim.requests);
        let server = runtime.spawn(async move { simulator::serve(listener, sim).await });
        let plugin = PluginHost::new(
            ProcessSpec {
                executable: artifact,
                arguments: vec![],
                environment: Default::default(),
                checked: Vec::new(),
            },
            limits.process,
        )
        .map_err(|e| e.to_string())?;
        runtime
            .block_on(business_reader::check(&plugin))
            .map_err(|e| e.to_string())?;
        drop(guard);
        Ok(Self {
            runtime,
            server,
            plugin,
            dir,
            profile,
            file,
            endpoint,
            root,
            requests,
            _artifact: owner,
        })
    }

    /// Settings file of this profile with the mapping digest the host adds.
    pub fn settings(&self, file: &str, mapping: &[u8]) -> Result<Value, String> {
        native_http_json::with_mapping(&read_json(&self.dir.join(file))?, mapping)
    }

    pub fn mapping(&self, file: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.dir.join(file)).map_err(|e| e.to_string())
    }

    /// Raw body of one page, through the host path (GET or POST query).
    pub fn body(&self, settings: &Value, cursor: Option<&str>) -> Result<Vec<u8>, String> {
        let limits = native_http_json::policy()?;
        let parsed = RestSettings::parse(settings, &limits)?;
        let session = host::connect(&self.runtime, &parsed, &self.endpoint, &limits, &mut |r| {
            resolve(r)
        })?;
        self.runtime.block_on(async {
            let request = json!({"settings":settings,"cursor":cursor});
            let plan = self
                .plugin
                .plan_read("plan", &request, limits.plan)
                .await
                .map_err(|e| e.to_string())?;
            host::fetch(&session, &parsed, &plan).await
        })
    }

    /// One decoded page.
    pub fn page(
        &self,
        settings: &Value,
        cursor: Option<&str>,
    ) -> Result<(Vec<u8>, DecodedPage), String> {
        let limits = native_http_json::policy()?;
        let binding = native_http_json::binding(settings)?;
        let body = self.body(settings, cursor)?;
        let text = std::str::from_utf8(&body).map_err(|e| e.to_string())?;
        let page = self.runtime.block_on(async {
            self.plugin
                .decode_page(
                    "decode",
                    &json!({"settings":settings,"cursor":cursor,"body":text}),
                    &binding,
                    limits.page,
                )
                .await
                .map_err(|e| e.to_string())
        })?;
        Ok((body, page))
    }

    /// Whole traversal with fixture receipts; delivered ids in order.
    pub fn collect(
        &self,
        settings: &Value,
        mapping: &[u8],
        limits: &Limits,
    ) -> Result<(Result<TraversalReport, TraversalError>, Vec<String>), String> {
        let binding = native_http_json::binding(settings)?;
        let mapping = JsonMapping::compile(mapping, limits.mapping).map_err(|e| e.to_string())?;
        let mut outbox = Outbox::open(
            &self
                .root
                .path()
                .join(format!("{}.db", binding.instance.as_str())),
            binding.scope.as_str(),
            binding.instance.as_str(),
            limits.outbox,
        )
        .map_err(|e| e.to_string())?;
        let mut ids = Vec::new();
        let mut seq = 0u64;
        let result = traverse(
            &mut outbox,
            limits.traversal,
            |cursor| {
                let (_, page) = self
                    .page(settings, cursor)
                    .map_err(|_| TraversalError::Source)?;
                for entry in &page.submissions {
                    mapping
                        .inspect(&entry.payload)
                        .map_err(|_| TraversalError::Source)?;
                    ids.push(entry.identity.external_id.as_str().to_owned());
                }
                RetainedPage::from_decoded(page, limits.outbox.bytes)
            },
            |entry| {
                seq += 1;
                serde_json::to_vec(&json!({"version":1,"durable":true,"identity_digest":entry.key.identity.to_string(),"content_digest":entry.key.content.to_string(),"record_ref":{"log":"fixture/raw","seq":seq},"record_hash":"ab".repeat(32)})).map_err(|_| DeliveryError::Configuration)
            },
            || false,
        );
        Ok((result, ids))
    }
}

/// Test-only raw loopback POST, to probe the simulator's own refusals.
pub async fn post(
    base: &str,
    path: &str,
    headers: &[(String, String)],
    body: &str,
) -> Result<(u16, Vec<u8>), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rest = base.strip_prefix("http://").ok_or("Loopback HTTP only")?;
    let (address, prefix) = rest.split_once('/').unwrap_or((rest, ""));
    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .map_err(|e| e.to_string())?;
    let mut request = format!(
        "POST /{prefix}{path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(body);
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut answer = Vec::new();
    stream
        .read_to_end(&mut answer)
        .await
        .map_err(|e| e.to_string())?;
    let split = answer
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("No header end")?;
    let head = std::str::from_utf8(&answer[..split]).map_err(|e| e.to_string())?;
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or("No status")?;
    Ok((status, answer[split + 4..].to_vec()))
}
