//! Copied packages keep the suite; replace only this fixture's source mutations.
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
        let limits = template_business::policy()?;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let installed = kyubi_config::packages::qualification::install_native(
            root.path(),
            std::path::Path::new(env!("CARGO_BIN_EXE_template-business")),
            template_business::manifest,
        )?;
        if installed.package.manifest.resources
            != kyubi_adapter_contract::adapter::ResourceKind::Business
        {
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
            include_bytes!("../../../../connectors/template-business/record.json"),
        )
        .map_err(|e| e.to_string())?;
        // Bind in advance: no port-selection race. The package simulator also
        // accepts an existing listener for the shared fixture.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let owned_file = file.clone();
        let server =
            runtime.spawn(async move { template_business::serve(listener, &owned_file).await });
        let host = PluginHost::new(
            ProcessSpec {
                executable: installed.artifact,
                arguments: vec![],
                environment: Default::default(),
                checked: Vec::new(),
            },
            limits.process,
        )
        .map_err(|e| e.to_string())?;
        let transport = HttpReadTransport::new(
            HttpReadConfig {
                base_url: format!("http://{address}/"),
                headers: vec![],
                allow_loopback_http: true,
                trust: TrustRoots::System,
                read_body: None,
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
        template_business::MAPPING
    }
    fn limits(&self) -> Result<kyubi_ingest_json::business_reader::Limits, String> {
        template_business::policy()
    }
    fn observe(&mut self, case: Option<Case>, other: bool) -> Result<Observation, String> {
        let mut value: Value = serde_json::from_slice(include_bytes!(
            "../../../../connectors/template-business/record.json"
        ))
        .map_err(|e| e.to_string())?;
        match case {
            Some(Case::Unmapped) => value["new_note"] = json!("retained"),
            Some(Case::Renamed | Case::Layout) => {
                let old = value.as_object_mut().ok_or("Object")?.remove("caption");
                value["new_caption"] = json!(old);
            }
            Some(Case::Removed | Case::Required) => {
                value.as_object_mut().ok_or("Object")?.remove("caption");
            }
            Some(Case::Type) => value["caption"] = json!(7),
            Some(Case::DateFormat) => value["updated"] = json!("13/11/2026"),
            Some(Case::NumberFormat) => value["amount"] = json!("12,5"),
            Some(Case::UnitFormat) => value["unit_code"] = json!("kilopascal"),
            Some(Case::Empty) => value["caption"] = json!(""),
            Some(Case::ReformattedId) => value["asset_code"] = json!("EQ/001"),
            Some(Case::Disagreement) if other => value["caption"] = json!("Other source label"),
            _ => {}
        }
        let raw = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        std::fs::write(&self.file, &raw).map_err(|e| e.to_string())?;
        let mut settings: Value =
            serde_json::from_str(template_business::SETTINGS).map_err(|e| e.to_string())?;
        if other {
            settings["instance"] = json!("records-b");
        }
        let binding = template_business::binding(&settings)?;
        let limits = self.limits()?;
        let page=self.runtime.block_on(async {
            let plan=self.host.plan_read("plan",&json!({"settings":settings,"cursor":null}),limits.plan).await.map_err(|e|e.to_string())?;
            let response=self.transport.read(&plan).await.map_err(|e|e.to_string())?;
            response.ensure_success().map_err(|e|e.to_string())?;
            self.host.decode_page("decode",&json!({"settings":settings,"body":std::str::from_utf8(&response.body).map_err(|e|e.to_string())?}),&binding,limits.page).await.map_err(|e|e.to_string())
        })?;
        Ok(Observation { raw, page })
    }
}
kyubi_ingest_json::business_contract_tests!(Records::new());
