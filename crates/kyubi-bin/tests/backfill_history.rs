//! Backfill end to end against a server WITH history (ADR 0015, M2c step 7).
//!
//! An async-opcua server runs in this process. Its node manager keeps raw history for a
//! sawtooth tag (`Saw`, a UInt32 that rises by one every 100 ms; each value is stored with its
//! source time). `kyubi run` reads it through a proxy; the proxy cuts the network for a
//! while and restores it. The gap the outage leaves must be filled from the server's history:
//! the sawtooth checker, given the readings in source-time order, sees every value once and
//! none missing, the log holds one `GapRecovery` (Full) for the outage's gap, and
//! `kyubi read --gaps` shows it as recovered. No Docker needed.
//!
//! A second test stops `kyubi run` (SIGTERM) while a backfill job is paging through history:
//! the process exits cleanly, the gap is left pending (no `GapRecovery`), and the next run
//! recovers it in full.

// Test-only file: a failed fixture or step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../kyubi-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kyubi_core::EdgeId;
use opcua::crypto::SecurityPolicy;
use opcua::server::address_space::{AccessLevel, AddressSpace, DataTypeBuilder, VariableBuilder};
use opcua::server::diagnostics::NamespaceMetadata;
use opcua::server::node_manager::memory::{
    InMemoryNodeManager, InMemoryNodeManagerBuilder, InMemoryNodeManagerImpl,
    SimpleNodeManagerBuilder, SimpleNodeManagerImpl,
};
use opcua::server::node_manager::{
    HistoryNode, MonitoredItemRef, MonitoredItemUpdateRef, ParsedReadValueId, RequestContext,
    ServerContext,
};
use opcua::server::{
    ANONYMOUS_USER_TOKEN_ID, ContinuationPoint, CreateMonitoredItem, ServerBuilder,
};
use opcua::sync::RwLock;
use opcua::types::{
    AttributeId, DataEncoding, DataTypeId, DataValue, DateTime, HistoryData, MessageSecurityMode,
    MonitoringMode, NodeId, NumericRange, ObjectId, ReadRawModifiedDetails, StatusCode,
    TimestampsToReturn,
};
use support::proxy::RecordingProxy;

const NAMESPACE: &str = "urn:kyubi-history-test";

/// The server samples every 100 ms.
const EVERY: Duration = Duration::from_millis(100);

/// Raw history, per node, in source-time order, behind the simple node manager.
struct HistoryNodeManager {
    inner: SimpleNodeManagerImpl,
    history: Mutex<HashMap<NodeId, Vec<DataValue>>>,
    /// `HistoryRead` requests answered.
    reads: Mutex<u32>,
    requested_batches: Mutex<Vec<u32>>,
    /// Of those, the ones that carried a continuation point: a read in the middle of its pages.
    continued: Mutex<u32>,
    /// At most this many values per answer, whatever the client asks for (0: as asked).
    page: AtomicUsize,
}

struct Continuation {
    next: usize,
}

#[async_trait]
impl InMemoryNodeManagerImpl for HistoryNodeManager {
    async fn init(&self, address_space: &mut AddressSpace, context: ServerContext) {
        self.inner.init(address_space, context).await;
    }

    fn name(&self) -> &str {
        self.inner.name()
    }

    fn namespaces(&self) -> Vec<NamespaceMetadata> {
        self.inner.namespaces()
    }

    async fn read_values(
        &self,
        context: &RequestContext,
        address_space: &RwLock<AddressSpace>,
        nodes: &[&ParsedReadValueId],
        max_age: f64,
        timestamps_to_return: TimestampsToReturn,
    ) -> Vec<DataValue> {
        self.inner
            .read_values(context, address_space, nodes, max_age, timestamps_to_return)
            .await
    }

    async fn create_value_monitored_items(
        &self,
        context: &RequestContext,
        address_space: &RwLock<AddressSpace>,
        items: &mut [&mut &mut CreateMonitoredItem],
    ) {
        self.inner
            .create_value_monitored_items(context, address_space, items)
            .await;
    }

    async fn modify_monitored_items(
        &self,
        context: &RequestContext,
        items: &[&MonitoredItemUpdateRef],
    ) {
        self.inner.modify_monitored_items(context, items).await;
    }

    async fn set_monitoring_mode(
        &self,
        context: &RequestContext,
        mode: MonitoringMode,
        items: &[&MonitoredItemRef],
    ) {
        self.inner.set_monitoring_mode(context, mode, items).await;
    }

    async fn delete_monitored_items(&self, context: &RequestContext, items: &[&MonitoredItemRef]) {
        self.inner.delete_monitored_items(context, items).await;
    }

    async fn history_read_raw_modified(
        &self,
        _context: &RequestContext,
        details: &ReadRawModifiedDetails,
        nodes: &mut [&mut &mut HistoryNode],
        _timestamps_to_return: TimestampsToReturn,
    ) -> Result<(), StatusCode> {
        if details.is_read_modified {
            return Err(StatusCode::BadHistoryOperationUnsupported);
        }
        *self.reads.lock().unwrap() += 1;
        self.requested_batches
            .lock()
            .unwrap()
            .push(details.num_values_per_node);
        let per_request = match details.num_values_per_node {
            0 => 1_000,
            n => n as usize,
        };
        let per_request = match self.page.load(Ordering::SeqCst) {
            0 => per_request,
            page => page.min(per_request),
        };
        let history = self.history.lock().unwrap();
        for node in nodes.iter_mut() {
            let values = history.get(node.node_id()).map_or(&[][..], Vec::as_slice);
            let start = match node.continuation_point() {
                Some(cp) => match cp.get::<Continuation>() {
                    Some(cp) => {
                        *self.continued.lock().unwrap() += 1;
                        cp.next
                    }
                    None => {
                        node.set_status(StatusCode::BadContinuationPointInvalid);
                        continue;
                    }
                },
                None => values.partition_point(|v| {
                    v.source_timestamp.is_some_and(|t| t < details.start_time)
                }),
            };
            let in_span: Vec<&DataValue> = values
                .iter()
                .skip(start)
                .take_while(|v| v.source_timestamp.is_some_and(|t| t < details.end_time))
                .collect();
            let page: Vec<DataValue> = in_span.iter().take(per_request).copied().cloned().collect();
            let more = in_span.len() > per_request;
            node.set_status(StatusCode::Good);
            node.set_result(HistoryData {
                data_values: Some(page),
            });
            if more {
                node.set_next_continuation_point(Some(ContinuationPoint::new(Box::new(
                    Continuation {
                        next: start + per_request,
                    },
                ))));
            }
        }
        Ok(())
    }
}

type Manager = InMemoryNodeManager<HistoryNodeManager>;

/// The server: it listens on `addr`, counts up `Saw` every 100 ms until dropped.
struct HistoryServer {
    addr: std::net::SocketAddr,
    namespace: u16,
    manager: Arc<Manager>,
    _stop: tokio_util::sync::DropGuard,
}

impl HistoryServer {
    async fn start(pki: &Path) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let builder = ServerBuilder::new()
            .application_name("kyubi-history-test")
            .application_uri("urn:kyubi-history-test-server")
            .product_uri("urn:kyubi-history-test")
            .create_sample_keypair(true)
            .pki_dir(pki)
            .host("127.0.0.1")
            .port(addr.port())
            .discovery_urls(vec![format!("opc.tcp://{addr}")])
            .add_endpoint(
                "none",
                (
                    "/",
                    SecurityPolicy::None,
                    MessageSecurityMode::None,
                    &[ANONYMOUS_USER_TOKEN_ID] as &[&str],
                ),
            )
            .with_node_manager(InMemoryNodeManagerBuilder::new(
                move |context: ServerContext, address_space: &mut AddressSpace| {
                    let inner = SimpleNodeManagerBuilder::new(
                        NamespaceMetadata {
                            namespace_uri: NAMESPACE.to_owned(),
                            ..Default::default()
                        },
                        "history",
                    );
                    HistoryNodeManager {
                        inner: opcua::server::node_manager::memory::InMemoryNodeManagerImplBuilder::build(
                            inner,
                            context,
                            address_space,
                        ),
                        history: Mutex::default(),
                        reads: Mutex::new(0),
                        requested_batches: Mutex::default(),
                        continued: Mutex::new(0),
                        page: AtomicUsize::new(0),
                    }
                },
            ));
        // Sample on every change: the
        // server's own sampling filter would otherwise re-stamp live source times (to its
        // default 100 ms grid) and the live and history copies of a value would differ.
        let mut builder = builder;
        builder.limits_mut().subscriptions.min_sampling_interval_ms = 0.0;
        let (server, handle) = builder.build().unwrap();
        let manager = handle
            .node_managers()
            .get_of_type::<Manager>()
            .expect("the history node manager");
        let ns = handle
            .get_namespace_index(NAMESPACE)
            .expect("the test namespace");
        let id = NodeId::new(ns, "Saw");
        {
            let mut space = manager.address_space().write();
            let level = AccessLevel::CURRENT_READ | AccessLevel::HISTORY_READ;
            VariableBuilder::new(&id, "Saw", "Saw")
                .data_type(DataTypeId::UInt32)
                .value(0_u32)
                .historizing(true)
                .access_level(level)
                .user_access_level(level)
                .organized_by(ObjectId::ObjectsFolder)
                .insert(&mut *space);
        }
        tokio::spawn(server.run_with(listener));
        let subscriptions = handle.subscriptions().clone();
        let counter = manager.clone();
        let token = handle.token().clone();
        tokio::spawn(async move {
            let mut value = 0_u32;
            let mut tick = tokio::time::interval(EVERY);
            loop {
                tokio::select! {
                    () = token.cancelled() => return,
                    _ = tick.tick() => {}
                }
                value += 1;
                let now = DateTime::now();
                let sample = DataValue {
                    value: Some(value.into()),
                    status: Some(StatusCode::Good),
                    source_timestamp: Some(now),
                    server_timestamp: Some(now),
                    ..Default::default()
                };
                let _ = counter.set_value(&subscriptions, &id, None, sample);
                // What the server now holds is what subscribers get: the same value with the
                // source time it stamped. History keeps exactly that, as a historian fed by the
                // same sample would.
                let held = {
                    let space = counter.address_space().read();
                    space.find(&id).and_then(|n| {
                        n.as_node().get_attribute(
                            TimestampsToReturn::Both,
                            AttributeId::Value,
                            &NumericRange::None,
                            &DataEncoding::Binary,
                        )
                    })
                };
                if let Some(held) = held {
                    counter
                        .inner()
                        .history
                        .lock()
                        .unwrap()
                        .entry(id.clone())
                        .or_default()
                        .push(held);
                }
            }
        });
        Self {
            addr,
            namespace: ns,
            manager,
            _stop: handle.token().clone().drop_guard(),
        }
    }

    #[cfg(unix)]
    fn history_reads(&self) -> u32 {
        *self.manager.inner().reads.lock().unwrap()
    }

    /// `HistoryRead` requests that carried a continuation point.
    #[cfg(unix)]
    fn continued_reads(&self) -> u32 {
        *self.manager.inner().continued.lock().unwrap()
    }

    /// From now on, at most `page` values per answer (`None`: as many as asked), so a read of a
    /// long gap takes many requests (each continuation request waits for the client's rate limit).
    #[cfg(unix)]
    fn set_page(&self, page: Option<usize>) {
        self.manager
            .inner()
            .page
            .store(page.unwrap_or(0), Ordering::SeqCst);
    }
}

fn write_config(dir: &Path, url: &str) -> std::path::PathBuf {
    let text = format!(
        r#"[edge]
id = "edge-history"
log_dir = {log}
state_dir = {state}

[[opcua.device]]
id = "plc"
endpoint = "{url}"
security = {{ mode = "none", acknowledge_insecure = true }}
publishing_interval_ms = 250

[[opcua.device.channel]]
node = "nsu={NAMESPACE};s=Saw"
encoding = "u32be"
sampling_interval_ms = 0
"#,
        log = toml::Value::String(dir.join("raw").to_string_lossy().into_owned()),
        state = toml::Value::String(dir.join("state").to_string_lossy().into_owned())
    );
    let path = dir.join("channels.toml");
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn history_fixture_serializes_portable_isolated_paths() {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let file = write_config(dir.path(), "opc.tcp://127.0.0.1:4840");
    let config: toml::Value = toml::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(
        config["edge"]["log_dir"].as_str().unwrap(),
        dir.path().join("raw").to_str().unwrap()
    );
    assert_eq!(
        config["edge"]["state_dir"].as_str().unwrap(),
        dir.path().join("state").to_str().unwrap()
    );
}

/// The seconds the network stays cut.

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_limits_reach_native_source_and_multiple_tag_wire_requests() {
    use futures_core::Stream;
    use kyubi_connectors::opcua::{OpcUaSection, OpcUaSource};
    use kyubi_core::{Source as _, SourceEvent};
    use opcua::types::{
        BinaryDecodable, BrowseRequest, ContextOwned, CreateMonitoredItemsRequest,
        CreateSubscriptionRequest, ReadRequest,
    };
    use std::{collections::HashSet, future::poll_fn, pin::Pin};
    use support::proxy::Request;

    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let server = HistoryServer::start(&dir.path().join("pki-server")).await;
    {
        let mut space = server.manager.address_space().write();
        let derived = NodeId::new(server.namespace, "DerivedU32");
        DataTypeBuilder::new(&derived, "DerivedU32", "DerivedU32")
            .subtype_of(DataTypeId::UInt32)
            .insert(&mut *space);
        VariableBuilder::new(&NodeId::new(server.namespace, "Typed"), "Typed", "Typed")
            .data_type(derived)
            .value(5_u32)
            .access_level(AccessLevel::CURRENT_READ)
            .user_access_level(AccessLevel::CURRENT_READ)
            .organized_by(ObjectId::ObjectsFolder)
            .insert(&mut *space);
        for (name, value) in [("AuxA", 7_u32), ("AuxB", 9)] {
            VariableBuilder::new(&NodeId::new(server.namespace, name), name, name)
                .data_type(DataTypeId::UInt32)
                .value(value)
                .historizing(false)
                .access_level(AccessLevel::CURRENT_READ)
                .user_access_level(AccessLevel::CURRENT_READ)
                .organized_by(ObjectId::ObjectsFolder)
                .insert(&mut *space);
        }
    }
    let proxy = RecordingProxy::start(server.addr).await.unwrap();
    #[derive(serde::Deserialize)]
    struct Fixture {
        opcua: OpcUaSection,
    }
    let mut text = format!(
        r#"[[opcua.device]]
id = "read-limits"
endpoint = "{}"
security = {{ mode = "none", acknowledge_insecure = true }}
publishing_interval_ms = 250
subscription_lifetime_s = 1
[opcua.device.timeouts]
dead_session_ms = 1000
[opcua.device.read_limits]
source_output_capacity = 1
source_control_capacity = 1
monitored_items_per_call = 1
history_tags_per_read = 1
max_notifications_per_publish = 7
subscription_keep_alive_count = 3
channel_queue_cap = 41
browse_references_per_node = 13
browse_nodes_per_request = 2
browse_supertype_depth = 1
browse_exclude_namespace_zero = true
session_probe_divisor = 4
minimum_dead_session_ms = 500
minimum_probe_interval_ms = 100
"#,
        proxy.url()
    );
    for name in ["Saw", "AuxA", "AuxB"] {
        text.push_str(&format!("\n[[opcua.device.channel]]\nnode = \"nsu={NAMESPACE};s={name}\"\nencoding = \"u32be\"\nsampling_interval_ms = 0\n"));
        if name == "AuxB" {
            text.push_str("queue_size = 7\n");
        }
    }
    let fixture: Fixture = toml::from_str(&text).unwrap();
    let device = fixture.opcua.validate().unwrap().devices.remove(0);
    let mut source = OpcUaSource::new(
        device.clone(),
        EdgeId::new("limits-fixture").unwrap(),
        kyubi_core::RunId::new(1),
        Arc::new(kyubi_connectors::SystemClock::new()),
        Arc::new(kyubi_core::testing::RecordingAlarms::new()),
    );
    let browsed = source.browse().await.unwrap();
    assert!(browsed.len() >= 3);
    assert!(browsed.iter().all(|channel| {
        channel
            .address
            .as_str()
            .starts_with(&format!("nsu={NAMESPACE};"))
    }));
    assert_eq!(
        browsed
            .iter()
            .find(|channel| channel.address.as_str().ends_with(";s=Typed"))
            .unwrap()
            .encoding,
        kyubi_core::PayloadEncoding::Bytes
    );
    let mut deeper_device = device;
    deeper_device.read_limits.browse_supertype_depth = std::num::NonZeroU32::new(2).unwrap();
    let mut deeper = OpcUaSource::new(
        deeper_device,
        EdgeId::new("deeper-fixture").unwrap(),
        kyubi_core::RunId::new(1),
        Arc::new(kyubi_connectors::SystemClock::new()),
        Arc::new(kyubi_core::testing::RecordingAlarms::new()),
    );
    let deeper = deeper.browse().await.unwrap();
    assert_eq!(
        deeper
            .iter()
            .find(|channel| channel.address.as_str().ends_with(";s=Typed"))
            .unwrap()
            .encoding,
        kyubi_core::PayloadEncoding::U32Be
    );
    source.connect().await.unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    let mut observed = HashSet::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        while observed.len() < 3 {
            if let SourceEvent::Reading(reading) = poll_fn(|cx| Pin::new(&mut events).poll_next(cx))
                .await
                .unwrap()
                .unwrap()
            {
                observed.insert(reading.channel.id());
            }
        }
        stop.send(()).unwrap();
        while let Some(event) = poll_fn(|cx| Pin::new(&mut events).poll_next(cx)).await {
            event.unwrap();
        }
    })
    .await
    .unwrap();

    let context = ContextOwned::default();
    let (mut subscriptions, mut monitored, mut history, mut browse_requests) = (0, 0, 0, 0);
    for (request, body) in proxy.bodies() {
        match request {
            Request::Service(name) if name == "CreateSubscriptionRequest" => {
                let request =
                    CreateSubscriptionRequest::decode(&mut &body[..], &context.context()).unwrap();
                assert_eq!(request.max_notifications_per_publish, 7);
                assert_eq!(request.requested_max_keep_alive_count, 3);
                assert_eq!(request.requested_lifetime_count, 9);
                subscriptions += 1;
            }
            Request::Service(name) if name == "CreateMonitoredItemsRequest" => {
                let request =
                    CreateMonitoredItemsRequest::decode(&mut &body[..], &context.context())
                        .unwrap();
                let items = request.items_to_create.unwrap();
                assert_eq!(items.len(), 1);
                let expected_queue =
                    if items[0].item_to_monitor.node_id == NodeId::new(server.namespace, "AuxB") {
                        7
                    } else {
                        41
                    };
                assert_eq!(items[0].requested_parameters.queue_size, expected_queue);
                assert_eq!(items[0].requested_parameters.sampling_interval, 0.0);
                monitored += 1;
            }
            Request::Service(name) if name == "BrowseRequest" => {
                let request = BrowseRequest::decode(&mut &body[..], &context.context()).unwrap();
                let nodes = request.nodes_to_browse.unwrap();
                if nodes.iter().all(|node| {
                    node.browse_direction == opcua::types::BrowseDirection::Inverse
                        && node.reference_type_id == opcua::types::ReferenceTypeId::HasSubtype
                }) {
                    assert_eq!(nodes.len(), 1);
                    assert_eq!(
                        request.requested_max_references_per_node, 1,
                        "one supertype per OPC UA type"
                    );
                } else {
                    assert_eq!(request.requested_max_references_per_node, 13);
                    assert!(nodes.len() <= 2);
                }
                browse_requests += 1;
            }
            Request::Service(name) if name == "ReadRequest" => {
                let request = ReadRequest::decode(&mut &body[..], &context.context()).unwrap();
                let nodes = request.nodes_to_read.unwrap_or_default();
                if nodes
                    .iter()
                    .any(|node| node.attribute_id == AttributeId::Historizing as u32)
                {
                    assert_eq!(
                        nodes.len(),
                        2,
                        "one tag's fixed pair of attributes per configured call"
                    );
                    history += 1;
                }
            }
            _ => {}
        }
    }
    assert!(browse_requests >= 1);
    assert!(subscriptions >= 1);
    assert!(monitored >= 3);
    assert!(history >= 3);
}

// These CLI scenarios explicitly exercise POSIX SIGTERM. The native service/history
// and portable-path tests above run on every platform.
#[cfg(unix)]
mod cli_signal_scenarios {
    use super::*;
    use common::process::{Process, all_recovered, kyubi};
    use kyubi_core::testing::sawtooth::Sawtooth;
    use kyubi_core::{
        ChannelAddress, DeviceId, GapCause, LogId, PayloadEncoding, Record, RecoveryOutcome, SeqId,
        SourceChannel,
    };
    use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
    use std::time::Instant;
    const CUT: Duration = Duration::from_secs(20);
    /// Every envelope of the raw log in `log_dir`, the log opened again (no `kyubi` running).
    async fn sealed(log_dir: &Path) -> Vec<kyubi_core::Envelope> {
        let log = LogId::raw(EdgeId::new("edge-history").unwrap());
        let wal = WalWriter::<Sealing>::open(
            WalConfig::builder(
                log_dir,
                log,
                LogMode::Sealing,
                Arc::new(kyubi_core::testing::RecordingAlarms::new()),
            )
            .build()
            .unwrap(),
        )
        .await
        .unwrap();
        let envelopes = common::replay_all(&wal).await;
        wal.close().await.unwrap();
        envelopes
    }

    /// The longest `Disconnected` gap of the `Saw` channel: the outage's own gap.
    fn outage_gap(envelopes: &[kyubi_core::Envelope]) -> (SeqId, kyubi_core::DataGap) {
        let channel = saw_channel().id();
        envelopes
            .iter()
            .filter_map(|e| match e.record() {
                Record::DataGap(g) if g.channel == channel && g.cause == GapCause::Disconnected => {
                    Some((e.id(), g.clone()))
                }
                _ => None,
            })
            .max_by_key(|(_, g)| g.detected_at.get() - g.last_seen.get())
            .expect("the cut left a Disconnected gap")
    }

    /// Every `GapRecovery` in the log, with its id.
    fn links(envelopes: &[kyubi_core::Envelope]) -> Vec<(SeqId, kyubi_core::GapRecovery)> {
        envelopes
            .iter()
            .filter_map(|e| match e.record() {
                Record::GapRecovery(r) => Some((e.id(), r.clone())),
                _ => None,
            })
            .collect()
    }

    /// Waits (at most `within`) until `read --gaps` shows every gap recovered.
    async fn until_all_recovered(config: &str, run: &Process, within: Duration) {
        let limit = Instant::now() + within;
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let shown = kyubi(&["read", "--gaps", "--last", "100000", "--config", config]);
            if all_recovered(&shown) {
                return;
            }
            assert!(
                Instant::now() < limit,
                "not every gap was recovered in time\n{shown}\nstderr: {}",
                run.stderr()
            );
        }
    }

    fn saw_channel() -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "opcua".into(),
            address: ChannelAddress::new(format!("nsu={NAMESPACE};s=Saw")).unwrap(),
            encoding: PayloadEncoding::U32Be,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gap_is_filled_from_the_servers_history() {
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let server = HistoryServer::start(&dir.path().join("pki-server")).await;
        let proxy = RecordingProxy::start(server.addr).await.unwrap();
        let config = write_config(dir.path(), &proxy.url());
        // The normal CLI uses a tiny pending-key budget and non-default request
        // settings against this history-capable loopback fixture.
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str("\n[opcua.device.history]\nchunk_values = 17\nmax_requests_per_s = 10\nmax_values_per_chunk = 2048\nretry_after_ms = 1000\npause_poll_ms = 5\nrequest_timeout_ms = 5000\noverall_timeout_ms = 15000\nemitted_key_capacity = 3\n");
        text.push_str("\n[opcua.device.read_limits]\nsource_output_capacity = 1\nsource_control_capacity = 1\nmonitored_items_per_call = 1\nhistory_tags_per_read = 1\nmax_notifications_per_publish = 7\n");
        std::fs::write(&config, text).unwrap();
        let config = config.to_str().unwrap().to_owned();

        let mut run = Process::start(&["run", "--config", &config]);
        tokio::time::sleep(Duration::from_secs(8)).await;
        proxy.cut();
        tokio::time::sleep(CUT).await;
        proxy.restore();
        // Reconnect (backoff), subscribe, detect history, read the gap, seal.
        let limit = Instant::now() + Duration::from_secs(90);
        let log_dir = dir.path().join("raw");
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let shown = kyubi(&["read", "--gaps", "--config", &config]);
            if all_recovered(&shown) {
                break;
            }
            assert!(
                Instant::now() < limit,
                "no gap was recovered in time\n{shown}\nstderr: {}",
                run.stderr.lock().unwrap()
            );
        }
        // A few more live values after the recovery.
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(
            run.terminate(),
            Some(0),
            "stderr: {}",
            run.stderr.lock().unwrap()
        );
        assert!(
            server.history_reads() >= 1,
            "no HistoryRead reached the server"
        );
        assert!(
            server
                .manager
                .inner()
                .requested_batches
                .lock()
                .unwrap()
                .contains(&17),
            "the configured page batch must reach the wire request"
        );

        // The log: opened again, in order.
        let edge = EdgeId::new("edge-history").unwrap();
        let log = LogId::raw(edge);
        let wal = WalWriter::<Sealing>::open(
            WalConfig::builder(
                &log_dir,
                log,
                LogMode::Sealing,
                Arc::new(kyubi_core::testing::RecordingAlarms::new()),
            )
            .build()
            .unwrap(),
        )
        .await
        .unwrap();
        let envelopes = common::replay_all(&wal).await;
        wal.close().await.unwrap();

        let channel = saw_channel().id();
        let recoveries: Vec<_> = envelopes
            .iter()
            .filter_map(|e| match e.record() {
                Record::GapRecovery(r) => Some((e.id(), r.clone())),
                _ => None,
            })
            .collect();
        let outage_gaps: Vec<_> = envelopes
            .iter()
            .filter_map(|e| match e.record() {
                Record::DataGap(g) if g.channel == channel && g.cause == GapCause::Disconnected => {
                    Some((e.id(), g.clone()))
                }
                _ => None,
            })
            .collect();
        assert!(!outage_gaps.is_empty(), "the cut left no Disconnected gap");
        // The outage's own gap: the longest Disconnected one. It has exactly one link, Full, with
        // values. (The cut also leaves small gaps, e.g. Overflow ones from the server's queue; each
        // has at most one link, and none ends in anything but Full on a server with history.)
        let outage = outage_gaps
            .iter()
            .max_by_key(|(_, g)| g.detected_at.get() - g.last_seen.get())
            .unwrap();
        assert!(
            outage.1.detected_at.get() - outage.1.last_seen.get() >= 15_000,
            "the outage's gap is shorter than the cut: {outage:?}"
        );
        let links_of_outage: Vec<_> = recoveries
            .iter()
            .filter(|(_, r)| r.gap.seq == outage.0)
            .collect();
        assert_eq!(
            links_of_outage.len(),
            1,
            "one GapRecovery for the outage gap, all: {recoveries:?}"
        );
        let (link_at, link) = links_of_outage[0];
        assert_eq!(link.outcome, RecoveryOutcome::Full, "{link:?}");
        // The sawtooth never repeats a source time with another value: no conflicts, recorded as 0.
        assert_eq!(
            link.dedupe
                .as_ref()
                .map(kyubi_core::DedupeSummary::conflict_count),
            Some(0),
            "{link:?}"
        );
        assert!(
            link.recovered.is_some_and(|v| v.count.get() >= 100),
            "20 s at 100 ms is about 200 values: {link:?}"
        );
        assert!(link.gap.seq < *link_at, "the link follows its gap");
        for (_, r) in &recoveries {
            assert_eq!(r.outcome, RecoveryOutcome::Full, "{r:?}");
            assert_eq!(
                recoveries.iter().filter(|(_, o)| o.gap == r.gap).count(),
                1,
                "a gap has one link: {r:?}"
            );
        }

        // The sawtooth, in source-time order: every value once, none missing.
        let mut readings: Vec<_> = envelopes
            .iter()
            .filter_map(|e| match e.record() {
                Record::RawPayload(r) if r.channel.id() == channel => Some(r),
                _ => None,
            })
            .collect();
        let late = readings.iter().filter(|r| r.late.is_some()).count();
        assert!(late > 100, "{late} recovered values; 20 s is about 200");
        readings.sort_by_key(|r| r.t_origin);
        let ordered: Vec<Record> = readings
            .iter()
            .map(|r| Record::RawPayload((*r).clone()))
            .collect();
        let numbered: Vec<(SeqId, &Record)> = ordered
            .iter()
            .enumerate()
            .map(|(i, r)| (SeqId::new(i as u64 + 1).unwrap(), r))
            .collect();
        let report = Sawtooth::counter().check(channel, numbered);
        eprintln!("{report}");
        assert!(
            report.is_clean(),
            "the recovered log is not a clean sawtooth: {report}"
        );

        // `read --gaps` shows the recovery and its conflict count.
        let shown = kyubi(&["read", "--gaps", "--config", &config]);
        let prefix = format!("RECOVERED: gap record {}: Full", link.gap.seq.get());
        assert!(
            shown
                .lines()
                .any(|l| l.contains(&prefix) && l.ends_with(", 0 conflicts")),
            "{shown}"
        );
    }

    /// Values per `HistoryRead` answer in the shutdown test: the outage's ~120 values take ~24
    /// requests, paced at 2 per second, so the job is still paging when the stop comes.
    const SMALL_PAGE: usize = 5;

    /// The network cut in the shutdown test.
    const SHORT_CUT: Duration = Duration::from_secs(12);

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_shutdown_mid_backfill_stops_cleanly_and_the_next_run_recovers_the_gap() {
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let server = HistoryServer::start(&dir.path().join("pki-server")).await;
        server.set_page(Some(SMALL_PAGE));
        let proxy = RecordingProxy::start(server.addr).await.unwrap();
        let config = write_config(dir.path(), &proxy.url());
        let config = config.to_str().unwrap().to_owned();
        let log_dir = dir.path().join("raw");

        // First run: an outage, then stopped while its gap is being read page by page.
        let mut first = Process::start(&["run", "--config", &config]);
        tokio::time::sleep(Duration::from_secs(6)).await;
        proxy.cut();
        tokio::time::sleep(SHORT_CUT).await;
        proxy.restore();
        let limit = Instant::now() + Duration::from_secs(60);
        while server.continued_reads() < 6 {
            assert!(
                Instant::now() < limit,
                "no backfill read paged through history; stderr: {}",
                first.stderr()
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(first.terminate(), Some(0), "stderr: {}", first.stderr());
        assert!(!first.stderr().contains("panicked"), "{}", first.stderr());

        // The job was cut off (the outage's gap, or the cut's first, shorter one before it): no
        // link, so its gap is still pending, not abandoned. The jobs after it never ran.
        let after_first = sealed(&log_dir).await;
        let first_head = after_first.last().unwrap().id();
        let (outage_at, outage) = outage_gap(&after_first);
        assert!(
            outage.detected_at.get() - outage.last_seen.get() >= 8_000,
            "the outage's gap is shorter than the cut: {outage:?}"
        );
        let closed_first: Vec<SeqId> = links(&after_first).iter().map(|(_, r)| r.gap.seq).collect();
        assert!(
            !closed_first.contains(&outage_at),
            "a stopped job must not close its gap: {closed_first:?}"
        );
        let saw = saw_channel().id();
        let pending: Vec<SeqId> = after_first
            .iter()
            .filter(|e| matches!(e.record(), Record::DataGap(g) if g.channel == saw))
            .map(kyubi_core::Envelope::id)
            .filter(|at| !closed_first.contains(at))
            .collect();
        assert!(pending.contains(&outage_at), "{pending:?}");

        // Second run: the pending gap is read again and closed in full (whole answers now, so the
        // many small gaps of the cut are quick).
        server.set_page(None);
        let mut second = Process::start(&["run", "--config", &config]);
        until_all_recovered(&config, &second, Duration::from_secs(120)).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(second.terminate(), Some(0), "stderr: {}", second.stderr());

        let envelopes = sealed(&log_dir).await;
        assert_eq!(outage_gap(&envelopes).0, outage_at);
        let all = links(&envelopes);
        // Every gap the first run left pending, the stopped job's included, is closed once, in full,
        // by the second run.
        for at in &pending {
            let of_gap: Vec<_> = all.iter().filter(|(_, r)| r.gap.seq == *at).collect();
            assert_eq!(of_gap.len(), 1, "one link for gap {at}: {all:?}");
            let (link_at, link) = of_gap[0];
            assert!(*link_at > first_head, "sealed by the second run: {link:?}");
            assert_eq!(link.outcome, RecoveryOutcome::Full, "{link:?}");
        }
        let outage_link = &all.iter().find(|(_, r)| r.gap.seq == outage_at).unwrap().1;
        assert!(
            outage_link.recovered.is_some_and(|v| v.count.get() >= 50),
            "12 s at 100 ms is about 120 values: {outage_link:?}"
        );
        for (_, r) in &all {
            assert_eq!(r.outcome, RecoveryOutcome::Full, "{r:?}");
            assert_eq!(
                all.iter().filter(|(_, o)| o.gap == r.gap).count(),
                1,
                "a gap has one link: {r:?}"
            );
        }

        // Both runs together, in source-time order: every value once, none missing. Whatever the
        // first run sealed before the stop was not sealed again.
        let channel = saw_channel().id();
        let mut readings: Vec<_> = envelopes
            .iter()
            .filter_map(|e| match e.record() {
                Record::RawPayload(r) if r.channel.id() == channel => Some(r),
                _ => None,
            })
            .collect();
        readings.sort_by_key(|r| r.t_origin);
        let ordered: Vec<Record> = readings
            .iter()
            .map(|r| Record::RawPayload((*r).clone()))
            .collect();
        let numbered: Vec<(SeqId, &Record)> = ordered
            .iter()
            .enumerate()
            .map(|(i, r)| (SeqId::new(i as u64 + 1).unwrap(), r))
            .collect();
        let report = Sawtooth::counter().check(channel, numbered);
        eprintln!("{report}");
        assert!(
            report.is_clean(),
            "the log after the resumed backfill is not a clean sawtooth: {report}"
        );
    }
}
