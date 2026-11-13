//! The OPC UA write package passes the unchanged shared write suite against a
//! loopback OPC UA server, reached through a small fault-injecting relay.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::BoxFuture;
use kyubi_gateway::conformance::{Fixture, Simulator};
use opcua::nodes::VariableBuilder;
use opcua::server::ServerBuilder;
use opcua::server::diagnostics::NamespaceMetadata;
use opcua::server::node_manager::memory::{SimpleNodeManager, simple_node_manager};
use opcua::types::{
    DataEncoding, DataTypeId, NodeId, NumericRange, ObjectId, TimestampsToReturn, Variant,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const NAMESPACE: &str = "urn:kyubi:write-suite";
const NAME: &str = "Register";
// WriteRequest binary encoding identity (ns=0;i=673) as a four-byte node id.
const WRITE_REQUEST: [u8; 4] = [0x01, 0x00, 0xA1, 0x02];
// MSG chunk: header 8, channel 4, token 4, sequence 4, request 4, then the type id.
const TYPE_OFFSET: usize = 24;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Forward,
    Cut,
    Hold,
}
struct Device {
    endpoint: String,
    manager: Arc<SimpleNodeManager>,
    node: NodeId,
    writes: Arc<AtomicU64>,
    mode: Arc<Mutex<Mode>>,
    _pki: tempfile::TempDir,
}
impl Simulator for Device {
    fn endpoint(&self) -> String {
        self.endpoint.clone()
    }
    fn address(&self) -> String {
        format!("nsu={NAMESPACE};s={NAME}")
    }
    fn read(&self) -> Option<i64> {
        let space = self.manager.address_space().read();
        let opcua::nodes::NodeType::Variable(variable) = space.find(&self.node)? else {
            return None;
        };
        match variable
            .value(
                TimestampsToReturn::Neither,
                &NumericRange::None,
                &DataEncoding::Binary,
                0.0,
            )
            .value
        {
            Some(Variant::Int16(value)) => Some(value.into()),
            _ => None,
        }
    }
    fn writes(&self) -> u64 {
        self.writes.load(Ordering::SeqCst)
    }
    fn cut_next_write(&self) {
        *self.mode.lock().unwrap() = Mode::Cut;
    }
    fn hold_next_write(&self) {
        *self.mode.lock().unwrap() = Mode::Hold;
    }
}
async fn chunk<R: tokio::io::AsyncRead + Unpin>(stream: &mut R) -> Option<Vec<u8>> {
    let mut header = [0; 8];
    stream.read_exact(&mut header).await.ok()?;
    let size = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
    let mut bytes = header.to_vec();
    bytes.resize(size.max(8), 0);
    stream.read_exact(&mut bytes[8..]).await.ok()?;
    Some(bytes)
}
/// Forwards client chunks; a Write request is counted, then forwarded, cut or held.
async fn relay(
    listener: TcpListener,
    server: String,
    writes: Arc<AtomicU64>,
    mode: Arc<Mutex<Mode>>,
) {
    loop {
        let Ok((client, _)) = listener.accept().await else {
            continue;
        };
        let server = server.clone();
        let writes = writes.clone();
        let mode = mode.clone();
        tokio::spawn(async move {
            let Ok(upstream) = TcpStream::connect(&server).await else {
                return;
            };
            let (mut from_server, mut to_server) = upstream.into_split();
            let (mut from_client, mut to_client) = client.into_split();
            let back = async {
                let _ = tokio::io::copy(&mut from_server, &mut to_client).await;
            };
            let forth = async {
                loop {
                    let Some(bytes) = chunk(&mut from_client).await else {
                        return;
                    };
                    if bytes.starts_with(b"MSG")
                        && bytes.get(TYPE_OFFSET..TYPE_OFFSET + 4) == Some(&WRITE_REQUEST[..])
                    {
                        writes.fetch_add(1, Ordering::SeqCst);
                        let mode = std::mem::take(&mut *mode.lock().unwrap());
                        match mode {
                            Mode::Forward => {}
                            Mode::Cut => return,
                            Mode::Hold => std::future::pending::<()>().await,
                        }
                    }
                    if to_server.write_all(&bytes).await.is_err() {
                        return;
                    }
                }
            };
            tokio::select! { () = back => {}, () = forth => {} }
        });
    }
}
async fn device() -> Device {
    let pki = tempfile::tempdir().unwrap();
    let (server, handle) = ServerBuilder::new_anonymous("Kyubi write suite")
        .application_uri("urn:kyubi:write-suite-server")
        .product_uri("urn:kyubi:write-suite-server")
        .create_sample_keypair(false)
        .pki_dir(pki.path())
        .with_node_manager(simple_node_manager(
            NamespaceMetadata {
                namespace_uri: NAMESPACE.into(),
                ..Default::default()
            },
            "write-suite",
        ))
        .trust_client_certs(true)
        .build()
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_address = listener.local_addr().unwrap().to_string();
    tokio::spawn(server.run_with(listener));
    let manager = handle
        .node_managers()
        .get_of_type::<SimpleNodeManager>()
        .unwrap();
    let index = handle.get_namespace_index(NAMESPACE).unwrap();
    let node = NodeId::new(index, NAME);
    {
        let mut space = manager.address_space().write();
        VariableBuilder::new(&node, NAME, NAME)
            .data_type(DataTypeId::Int16)
            .value(0_i16)
            .writable()
            .organized_by(ObjectId::ObjectsFolder)
            .insert(&mut *space);
    }
    let front = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("opc.tcp://{}", front.local_addr().unwrap());
    let writes = Arc::new(AtomicU64::new(0));
    let mode = Arc::new(Mutex::new(Mode::Forward));
    tokio::spawn(relay(front, server_address, writes.clone(), mode.clone()));
    Device {
        endpoint,
        manager,
        node,
        writes,
        mode,
        _pki: pki,
    }
}
struct Package;
impl Fixture for Package {
    fn executable(&self) -> std::path::PathBuf {
        env!("CARGO_BIN_EXE_kyubi-opcua-write").into()
    }
    fn manifest(
        &self,
        path: String,
        sha256: String,
        bytes: u64,
    ) -> Result<kyubi_core::adapter::AdapterManifest, String> {
        kyubi_opcua_write::manifest(path, sha256, bytes)
    }
    fn simulate(&self) -> BoxFuture<'_, Arc<dyn Simulator>> {
        Box::pin(async { Arc::new(device().await) as Arc<dyn Simulator> })
    }
}

kyubi_gateway::write_contract_tests!(Package);
