//! The unchanged shared business suite, driving the package's CMDBuild-shaped
//! simulator through the installed artifact and the shared HTTP transport.
use kyubi_ingest_json::{
    conformance::{Case, Fixture, Observation},
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    plugin_host::{PluginHost, ProcessSpec},
};
use serde_json::{Value, json};
use std::path::PathBuf;
const SESSION: &str = "fixture-session";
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
        let limits = native_openmaint::policy()?;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let installed = kyubi_config::packages::qualification::install_native(
            root.path(),
            std::path::Path::new(env!("CARGO_BIN_EXE_native-openmaint")),
            native_openmaint::manifest,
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
            include_bytes!("../../../connectors/native-openmaint/record.json"),
        )
        .map_err(|e| e.to_string())?;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let owned_file = file.clone();
        let server = runtime.spawn(async move {
            native_openmaint::simulator::serve(listener, &owned_file, SESSION, Default::default())
                .await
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
                base_url: format!("http://{address}{}", native_openmaint::simulator::PREFIX),
                headers: vec![("CMDBuild-Authorization".into(), SESSION.into())],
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
        native_openmaint::MAPPING
    }
    fn limits(&self) -> Result<kyubi_ingest_json::business_reader::Limits, String> {
        native_openmaint::policy()
    }
    fn observe(&mut self, case: Option<Case>, other: bool) -> Result<Observation, String> {
        let mut value: Value = serde_json::from_slice(include_bytes!(
            "../../../connectors/native-openmaint/record.json"
        ))
        .map_err(|e| e.to_string())?;
        match case {
            Some(Case::Unmapped) => value["NewNote"] = json!("retained"),
            Some(Case::Renamed | Case::Layout) => {
                let old = value.as_object_mut().ok_or("Object")?.remove("Description");
                value["NewDescription"] = json!(old);
            }
            Some(Case::Removed | Case::Required) => {
                value.as_object_mut().ok_or("Object")?.remove("Description");
            }
            Some(Case::Type) => value["Description"] = json!(7),
            Some(Case::DateFormat) => value["LastInspection"] = json!("13/11/2026"),
            Some(Case::NumberFormat) => value["Pressure"] = json!("12,5"),
            Some(Case::UnitFormat) => value["PressureUnit"] = json!("kilopascal"),
            Some(Case::Empty) => value["Description"] = json!(""),
            // A CMDBuild `_id` is a server integer with one spelling; the real
            // event is re-identification (the card re-imported under a new
            // `_id`) with its business Code respelled. The new `_id` must come
            // through exactly and the Code format be flagged, never merged.
            Some(Case::ReformattedId) => {
                value["_id"] = json!(1001);
                value["Code"] = json!("P/001");
            }
            Some(Case::Disagreement) if other => value["Description"] = json!("Other source label"),
            _ => {}
        }
        // Entities are submitted in the earlier connector's canonical form;
        // the simulator serves exactly these bytes as the card.
        let text = serde_json::to_string(&value).map_err(|e| e.to_string())?;
        let raw = native_openmaint::canonical::encode(
            serde_json::from_str(&text).map_err(|e| e.to_string())?,
        )
        .map_err(|_| "Canonical form")?
        .into_bytes();
        std::fs::write(&self.file, &raw).map_err(|e| e.to_string())?;
        let mut settings: Value =
            serde_json::from_str(native_openmaint::SETTINGS).map_err(|e| e.to_string())?;
        if other {
            settings["instance"] = json!("maint-assets-b");
        }
        let binding = native_openmaint::binding(&settings)?;
        let limits = self.limits()?;
        let page = self.runtime.block_on(async {
            let plan = self
                .host
                .plan_read(
                    "plan",
                    &json!({"settings":settings,"cursor":null}),
                    limits.plan,
                )
                .await
                .map_err(|e| e.to_string())?;
            let response = self.transport.get(&plan).await.map_err(|e| e.to_string())?;
            response.ensure_success().map_err(|e| e.to_string())?;
            let body = std::str::from_utf8(&response.body).map_err(|e| e.to_string())?;
            self.host
                .decode_page(
                    "decode",
                    &json!({"settings":settings,"cursor":null,"body":body}),
                    &binding,
                    limits.page,
                )
                .await
                .map_err(|e| e.to_string())
        })?;
        Ok(Observation { raw, page })
    }
}
kyubi_ingest_json::business_contract_tests!(Records::new());
