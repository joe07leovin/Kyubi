//! The unchanged shared business suite against the package's own OData V2
//! loopback simulator (equipment entity set). Only the source mutations below
//! are package-specific.
use kyubi_ingest_json::{
    conformance::{Case, Fixture, Observation},
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    plugin_host::{PluginHost, ProcessSpec},
};
use serde_json::{Value, json};
use std::path::PathBuf;
struct Records {
    runtime: tokio::runtime::Runtime,
    server: tokio::task::JoinHandle<Result<(), String>>,
    host: PluginHost,
    transport: HttpReadTransport,
    endpoint: String,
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
        let limits = native_sap::policy()?;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let installed = kyubi_config::packages::qualification::install_native(
            root.path(),
            std::path::Path::new(env!("CARGO_BIN_EXE_native-sap")),
            native_sap::manifest,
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
            include_bytes!("../../../connectors/native-sap/record-equipment.json"),
        )
        .map_err(|e| e.to_string())?;
        // Bind in advance: no port-selection race.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let files = native_sap::SimulatorFiles {
            equipment: Some(file.clone()),
            ..Default::default()
        };
        let server = runtime.spawn(async move { native_sap::serve(listener, files).await });
        let host = PluginHost::new(
            ProcessSpec {
                executable: installed.artifact,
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
            _root: root,
        })
    }
}
impl Fixture for Records {
    fn mapping(&self) -> &[u8] {
        native_sap::MAPPINGS[0].1
    }
    fn limits(&self) -> Result<kyubi_ingest_json::business_reader::Limits, String> {
        native_sap::policy()
    }
    fn observe(&mut self, case: Option<Case>, other: bool) -> Result<Observation, String> {
        let mut value: Value = serde_json::from_slice(include_bytes!(
            "../../../connectors/native-sap/record-equipment.json"
        ))
        .map_err(|e| e.to_string())?;
        match case {
            Some(Case::Unmapped) => value["EquipmentIsInactive"] = json!(false),
            Some(Case::Renamed | Case::Layout) => {
                let old = value
                    .as_object_mut()
                    .ok_or("Object")?
                    .remove("EquipmentName");
                value["EquipmentDescription"] = json!(old);
            }
            Some(Case::Removed | Case::Required) => {
                value
                    .as_object_mut()
                    .ok_or("Object")?
                    .remove("EquipmentName");
            }
            Some(Case::Type) => value["EquipmentName"] = json!(7),
            Some(Case::DateFormat) => value["LastChangeDateTime"] = json!("2025-11-13T10:00:00Z"),
            Some(Case::NumberFormat) => value["GrossWeight"] = json!("120,500"),
            Some(Case::UnitFormat) => value["GrossWeightUnit"] = json!("kilogram"),
            Some(Case::Empty) => value["EquipmentName"] = json!(""),
            Some(Case::ReformattedId) => value["Equipment"] = json!("PLANT-1010/10000001"),
            Some(Case::Disagreement) if other => {
                value["EquipmentName"] = json!("Feed pump P-101 (other system)")
            }
            _ => {}
        }
        let raw = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        std::fs::write(&self.file, &raw).map_err(|e| e.to_string())?;
        let mut settings: Value =
            serde_json::from_str(native_sap::SETTINGS_EQUIPMENT).map_err(|e| e.to_string())?;
        settings["endpoint"] = json!(self.endpoint);
        if other {
            settings["instance"] = json!("s4-b");
        }
        let binding = native_sap::binding(&settings)?;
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
