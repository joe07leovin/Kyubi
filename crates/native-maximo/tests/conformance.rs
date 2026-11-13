//! Copied packages keep the suite; replace only this fixture's source mutations.
use kyubi_ingest_json::{
    conformance::{Case, Fixture, Observation},
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    plugin_host::{PluginHost, ProcessSpec},
};
use serde_json::{Value, json};
use std::path::PathBuf;
const KEY: &str = "fixture-only-key";
struct Records {
    runtime: tokio::runtime::Runtime,
    server: tokio::task::JoinHandle<Result<(), String>>,
    host: PluginHost,
    transport: HttpReadTransport,
    file: PathBuf,
    _root: tempfile::TempDir,
}
impl Drop for Records {
    fn drop(&mut self) {
        self.server.abort();
    }
}
impl Records {
    fn new() -> Result<Self, String> {
        let limits = native_maximo::policy()?;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let installed = kyubi_config::packages::qualification::install_native(
            root.path(),
            std::path::Path::new(env!("CARGO_BIN_EXE_native-maximo")),
            native_maximo::manifest,
        )?;
        if installed.package.manifest.resources != kyubi_core::adapter::ResourceKind::Business {
            return Err("Wrong installed resource".into());
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(limits.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let guard = runtime.enter();
        let file = root.path().join("record.json");
        std::fs::write(
            &file,
            include_bytes!("../../../connectors/native-maximo/record.json"),
        )
        .map_err(|e| e.to_string())?;
        // Bind in advance: no port-selection race. The package simulator also
        // accepts an existing listener for the shared fixture.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let owned_file = file.clone();
        let server = runtime.spawn(async move {
            native_maximo::serve(listener, &owned_file, Some(KEY.into())).await
        });
        let host = PluginHost::new(
            ProcessSpec {
                executable: installed.artifact,
                arguments: vec![],
                environment: Default::default(),
            },
            limits.process,
        )
        .map_err(|e| e.to_string())?;
        let transport = HttpReadTransport::new(
            HttpReadConfig {
                base_url: format!("http://{address}/maximo/"),
                headers: vec![("apikey".into(), KEY.into())],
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
            file,
            _root: root,
        })
    }
}
impl Fixture for Records {
    fn mapping(&self) -> &[u8] {
        native_maximo::MAPPING
    }
    fn limits(&self) -> Result<kyubi_ingest_json::business_reader::Limits, String> {
        native_maximo::policy()
    }
    fn observe(&mut self, case: Option<Case>, other: bool) -> Result<Observation, String> {
        let mut value: Value = serde_json::from_slice(include_bytes!(
            "../../../connectors/native-maximo/record.json"
        ))
        .map_err(|e| e.to_string())?;
        // Each mutation changes a documented Maximo field; see
        // connectors/native-maximo/README.md, "Shared suite mutations".
        match case {
            Some(Case::Unmapped) => value["new_note"] = json!("retained"),
            Some(Case::Renamed | Case::Layout) => {
                let old = value.as_object_mut().ok_or("Object")?.remove("description");
                value["new_description"] = json!(old);
            }
            Some(Case::Removed) => {
                value.as_object_mut().ok_or("Object")?.remove("description");
            }
            Some(Case::Required) => {
                value.as_object_mut().ok_or("Object")?.remove("siteid");
            }
            Some(Case::Type) => value["description"] = json!(7),
            Some(Case::DateFormat) => value["changedate"] = json!("30/01/2005 12:34:01"),
            Some(Case::NumberFormat) => value["_rowstamp"] = json!("36,654"),
            // No unit-bearing field is documented on the asset record. The only
            // unit-like presentation is changedate's UTC offset, written here
            // as a zone name instead of the documented +-hh:mm.
            Some(Case::UnitFormat) => value["changedate"] = json!("2005-01-30T12:34:01 EST"),
            Some(Case::Empty) => value["description"] = json!(""),
            // Documented: with x-public-uri naming the /api route, record links
            // point at /api instead of /oslc (guide: API Keys).
            Some(Case::ReformattedId) => {
                value["href"] = json!("http://localhost/maximo/api/os/mxapiasset/_QTYwMDIvRkxFRVQ-")
            }
            Some(Case::Disagreement) if other => value["description"] = json!("Other source label"),
            _ => {}
        }
        let raw = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        std::fs::write(&self.file, &raw).map_err(|e| e.to_string())?;
        let mut settings: Value =
            serde_json::from_str(native_maximo::SETTINGS).map_err(|e| e.to_string())?;
        if other {
            settings["instance"] = json!("maximo-b");
        }
        let binding = native_maximo::binding(&settings)?;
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
