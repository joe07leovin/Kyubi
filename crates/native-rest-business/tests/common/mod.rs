//! Disposable installed package, loopback simulator and shared HTTP transport.
#![allow(dead_code)]
use kyubi_ingest_json::{
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    plugin_host::{PluginHost, ProcessSpec},
};
use native_rest_business::{SimPaging, Simulator};
use std::path::PathBuf;

pub struct Rig {
    pub runtime: tokio::runtime::Runtime,
    server: tokio::task::JoinHandle<Result<(), String>>,
    pub host: PluginHost,
    pub transport: HttpReadTransport,
    pub file: PathBuf,
    pub root: tempfile::TempDir,
}
impl Drop for Rig {
    fn drop(&mut self) {
        self.server.abort();
    }
}
impl Rig {
    /// `also` adds fixed records; `token` is required by the simulator and
    /// `header` is what the transport sends.
    pub fn new(
        paging: SimPaging,
        also: Option<&[u8]>,
        token: Option<&str>,
        header: Option<(&str, &str)>,
    ) -> Result<Self, String> {
        let limits = native_rest_business::policy()?;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let installed = kyubi_config::packages::qualification::install_native(
            root.path(),
            std::path::Path::new(env!("CARGO_BIN_EXE_native-rest-business")),
            native_rest_business::manifest,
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
            include_bytes!("../../../../connectors/native-rest-business/record.json"),
        )
        .map_err(|e| e.to_string())?;
        let also = match also {
            Some(bytes) => {
                let path = root.path().join("records.json");
                std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                Some(path)
            }
            None => None,
        };
        // Bind in advance: no port-selection race.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let simulator = Simulator {
            record: file.clone(),
            also,
            paging,
            token: token.map(str::to_owned),
        };
        let server =
            runtime.spawn(async move { native_rest_business::serve(listener, simulator).await });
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
                base_url: format!("http://{address}/"),
                headers: header
                    .map(|(n, v)| vec![(n.to_owned(), v.to_owned())])
                    .unwrap_or_default(),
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
            root,
        })
    }
}
