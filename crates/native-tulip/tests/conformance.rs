//! Copied packages keep the suite; replace only this fixture's source mutations.
use kyubi_ingest_json::{
    conformance::{Case, Fixture, Observation},
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    plugin_host::{PluginHost, ProcessSpec},
};
use serde_json::{Value, json};
use std::path::PathBuf;
const KEY: &str = "fixture-only-key";
const SECRET: &str = "fixture-only-secret";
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
        let limits = native_tulip::policy()?;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let installed = kyubi_config::packages::qualification::install_native(
            root.path(),
            std::path::Path::new(env!("CARGO_BIN_EXE_native-tulip")),
            native_tulip::manifest,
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
            include_bytes!("../../../connectors/native-tulip/record.json"),
        )
        .map_err(|e| e.to_string())?;
        // Bind in advance: no port-selection race. The package simulator also
        // accepts an existing listener for the shared fixture.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let owned_file = file.clone();
        let authorization = native_tulip::basic_authorization(KEY, SECRET)?;
        let files = native_tulip::Simulated {
            records: owned_file,
            tables: None,
            authorization: Some(authorization.clone()),
        };
        let server = runtime.spawn(async move { native_tulip::serve(listener, files).await });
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
                base_url: format!("http://{address}/api/v3/"),
                headers: vec![("authorization".into(), authorization)],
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
        native_tulip::MAPPING
    }
    fn limits(&self) -> Result<kyubi_ingest_json::business_reader::Limits, String> {
        native_tulip::policy()
    }
    fn observe(&mut self, case: Option<Case>, other: bool) -> Result<Observation, String> {
        let mut value: Value = serde_json::from_slice(include_bytes!(
            "../../../connectors/native-tulip/record.json"
        ))
        .map_err(|e| e.to_string())?;
        // Each mutation changes a documented Tulip record field; see
        // connectors/native-tulip/README.md, "Shared suite mutations".
        match case {
            // A customer-defined column: its meaning is never documented.
            Some(Case::Unmapped) => value["quantity"] = json!(5),
            Some(Case::Renamed | Case::Layout) => {
                let old = value.as_object_mut().ok_or("Object")?.remove("_updatedAt");
                value["updatedAt"] = json!(old);
            }
            Some(Case::Removed) => {
                value.as_object_mut().ok_or("Object")?.remove("_updatedAt");
            }
            // `id` is the record identity, so the required built-in dropped
            // here is _createdAt (present on every record).
            Some(Case::Required) => {
                value.as_object_mut().ok_or("Object")?.remove("_createdAt");
            }
            // _sequenceNumber is a documented integer, here sent as text.
            Some(Case::Type) => value["_sequenceNumber"] = json!("1"),
            Some(Case::DateFormat) => value["_createdAt"] = json!("10/07/2026 17:01:20"),
            // No numeric field is documented as text. The only number inside a
            // documented text value is the seconds fraction of a timestamp,
            // written here with a decimal comma instead of a point.
            Some(Case::NumberFormat) => {
                value["_createdAt"] = json!("2026-10-07T17:01:20,500-04:00")
            }
            // No unit-bearing field is documented on a record. The only
            // unit-like presentation is a timestamp's UTC offset, written here
            // as a zone name instead of the documented +hh:mm.
            Some(Case::UnitFormat) => value["_createdAt"] = json!("2026-10-07T17:01:20 EDT"),
            Some(Case::Empty) => value["_updatedAt"] = json!(""),
            // Record ids are free text chosen by the writing app; a padded id
            // is shown as a format change and never trimmed.
            Some(Case::ReformattedId) => value["id"] = json!(" WO-1001"),
            Some(Case::Disagreement) if other => {
                value["_updatedAt"] = json!("2026-10-08T09:00:00-04:00")
            }
            _ => {}
        }
        let raw = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        std::fs::write(&self.file, &raw).map_err(|e| e.to_string())?;
        let mut settings: Value =
            serde_json::from_str(native_tulip::SETTINGS).map_err(|e| e.to_string())?;
        if other {
            settings["instance"] = json!("tulip-b");
        }
        let binding = native_tulip::binding(&settings)?;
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
