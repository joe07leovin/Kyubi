//! ADR 0015, step 1: the wire probe. Does `opc-plc` answer `HistoryRead`?
//! Expected: no, the node has no history (`Historizing` false, `AccessLevel`
//! without the HistoryRead bit) and the service answers a Bad status.
//!
//! The first test uses a raw client to probe capability; `HistoryRead` only
//! reads, and the allowances below are for that test. The second goes
//! through `ReadOnlySession::history_read_raw` and the recording proxy
//! (step 4). Needs Docker.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// The raw client, for one read-only service the wrapper does not offer yet.
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]

use crate::support;

use std::time::Duration;

use kyubi_connectors::Clock as _;
use kyubi_connectors::opcua::{HistoryCapabilities, HistoryError, OpcUaDevice, RawHistoryQuery};
use kyubi_core::TimestampMs;
use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
use kyubi_history_contract::HistorySupport;
use opcua::client::HistoryReadAction;
use opcua::client::{ClientBuilder, IdentityToken};
use opcua::crypto::SecurityPolicy;
use opcua::types::{
    AttributeId, DateTime, HistoryReadValueId, MessageSecurityMode, NodeId, ReadRawModifiedDetails,
    ReadValueId, TimestampsToReturn, UserTokenPolicy, VariableId, Variant,
};
use std::num::{NonZeroU32, NonZeroUsize};
use support::allowlist;
use support::opc_plc;
use support::proxy::{RecordingProxy, Request};
use support::session::Connected;

/// Run with: `cargo test -p kyubi-connectors --test main -- history_probe:: --include-ignored`
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs opc-plc in Docker; skipped in the fast gate"]
async fn opc_plc_does_not_support_history_read() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let url = format!("opc.tcp://{}", plc.addr());
    let pki = tempfile::tempdir().unwrap();
    let mut client = ClientBuilder::new()
        .application_name("Kyubi probe")
        .application_uri("urn:kyubi:probe")
        .product_uri("urn:kyubi")
        .pki_dir(pki.path())
        .create_sample_keypair(false)
        .session_retry_limit(0)
        .client()
        .unwrap();
    let (session, events) = client
        .connect_to_matching_endpoint(
            (
                url.as_str(),
                SecurityPolicy::None.to_str(),
                MessageSecurityMode::None,
                UserTokenPolicy::anonymous(),
            ),
            IdentityToken::Anonymous,
        )
        .await
        .unwrap();
    let events = events.spawn();
    tokio::time::timeout(Duration::from_secs(30), session.wait_for_connection())
        .await
        .expect("connected");

    // The namespace of opc-plc's own nodes.
    let values = session
        .read(
            &[ReadValueId {
                node_id: VariableId::Server_NamespaceArray.into(),
                attribute_id: AttributeId::Value as u32,
                ..Default::default()
            }],
            TimestampsToReturn::Neither,
            0.0,
        )
        .await
        .unwrap();
    let Some(Variant::Array(namespaces)) = &values[0].value else {
        panic!("NamespaceArray is not an array: {:?}", values[0]);
    };
    let index = namespaces
        .values
        .iter()
        .position(
            |v| matches!(v, Variant::String(s) if s.as_ref() == "http://microsoft.com/Opc/OpcPlc/"),
        )
        .expect("opc-plc namespace");
    let step_up = NodeId::new(u16::try_from(index).unwrap(), "StepUp");

    // Capability, as ADR 0015 detects it: AccessLevel bit 0x04, Historizing,
    // and the server's AccessHistoryDataCapability.
    let read = |node: NodeId, attribute: AttributeId| ReadValueId {
        node_id: node,
        attribute_id: attribute as u32,
        ..Default::default()
    };
    let caps = session
        .read(
            &[
                read(step_up.clone(), AttributeId::AccessLevel),
                read(step_up.clone(), AttributeId::Historizing),
                read(
                    VariableId::HistoryServerCapabilities_AccessHistoryDataCapability.into(),
                    AttributeId::Value,
                ),
            ],
            TimestampsToReturn::Neither,
            0.0,
        )
        .await
        .unwrap();
    eprintln!("capability reads: {caps:?}");
    let access = match &caps[0].value {
        Some(Variant::Byte(b)) => *b,
        other => panic!("AccessLevel of StepUp: {other:?}"),
    };
    assert_eq!(access & 0x04, 0, "AccessLevel has the HistoryRead bit");
    assert_ne!(
        caps[1].value,
        Some(Variant::Boolean(true)),
        "StepUp is historizing"
    );

    // The service itself.
    let now = DateTime::now();
    let details = ReadRawModifiedDetails {
        is_read_modified: false,
        start_time: DateTime::from(now.ticks() - 60 * 10_000_000),
        end_time: now,
        num_values_per_node: 100,
        return_bounds: false,
    };
    let answer = session
        .history_read(
            HistoryReadAction::ReadRawModifiedDetails(details),
            TimestampsToReturn::Both,
            false,
            &[HistoryReadValueId {
                node_id: step_up,
                ..Default::default()
            }],
        )
        .await;
    eprintln!("HistoryRead answer: {answer:?}");
    match answer {
        Err(e) => assert!(e.status().is_bad(), "service answered a Bad status: {e:?}"),
        Ok(results) => {
            assert_eq!(results.len(), 1);
            assert!(results[0].status_code.is_bad(), "{:?}", results[0]);
        }
    }

    session.disconnect().await.unwrap();
    let _ = events.await;
}

/// The wrapper's `history_read_raw` against the server without history: a
/// typed `NotSupported`, a `HistoryRead` on the wire, all of it on the
/// allowlist, and no `HistoryUpdate`.
/// Run with: `cargo test -p kyubi-connectors --test main -- history_probe:: --include-ignored`
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs opc-plc in Docker; skipped in the fast gate"]
async fn wrapper_reports_not_supported_and_sends_no_history_update() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = OpcUaDevice::builder("opc-plc", proxy.url())
        .build()
        .unwrap();
    let connected = Connected::new(&device, || plc.logs()).await;
    let namespaces = connected.session.namespaces().await.unwrap();
    let node = namespaces
        .node_id(
            &"nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp"
                .parse()
                .unwrap(),
        )
        .unwrap();
    let now = kyubi_connectors::SystemClock::new().wall();
    let query = RawHistoryQuery {
        node,
        start: TimestampMs::new(now.get() - 60_000),
        end: now,
        chunk_values: NonZeroU32::new(100).unwrap(),
        max_values: NonZeroUsize::new(1_000).unwrap(),
        request_timeout: Duration::from_secs(10),
        overall_timeout: Duration::from_secs(30),
        min_interval: Duration::ZERO,
        stop: tokio_util::sync::CancellationToken::new(),
    };
    let answer = connected.session.history_read_raw(&query).await;
    assert!(
        matches!(answer, Err(HistoryError::NotSupported { .. })),
        "{answer:?}"
    );
    connected.close().await;

    let requests = proxy.requests();
    assert!(
        requests.contains(&Request::Service("HistoryReadRequest".to_owned())),
        "no HistoryRead on the wire: {requests:?}"
    );
    assert!(
        !requests.contains(&Request::Service("HistoryUpdateRequest".to_owned())),
        "a HistoryUpdate was sent"
    );
    let refused = allowlist::refused(&requests);
    assert!(
        refused.is_empty(),
        "requests off the allowlist: {refused:?}"
    );
}

/// ADR 0015, step 5: per-tag detection on the server without history. Every
/// opc-plc tag is `Unsupported`; one never read stays `Unknown`.
/// Run with: `cargo test -p kyubi-connectors --test main -- history_probe:: --include-ignored`
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs opc-plc in Docker; skipped in the fast gate"]
async fn opc_plc_tags_are_detected_as_no_history() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let url = format!("opc.tcp://{}", plc.addr());
    let device = OpcUaDevice::builder("opc-plc", &url).build().unwrap();
    let connected = Connected::new(&device, || plc.logs()).await;
    let namespaces = connected.session.namespaces().await.unwrap();
    let mut tags = Vec::new();
    for name in ["StepUp", "AlternatingBoolean", "RandomSignedInt32"] {
        let address: kyubi_connectors::opcua::NodeAddress =
            format!("nsu=http://microsoft.com/Opc/OpcPlc/;s={name}")
                .parse()
                .unwrap();
        let channel = SourceChannel {
            device: DeviceId::new("opc-plc").unwrap(),
            adapter: "opcua".into(),
            address: ChannelAddress::new(address.to_string()).unwrap(),
            encoding: PayloadEncoding::Json,
        };
        tags.push((channel.id(), namespaces.node_id(&address).unwrap()));
    }
    let mut capabilities = HistoryCapabilities::default();
    assert_eq!(capabilities.get(&tags[0].0), HistorySupport::Unknown);
    capabilities
        .detect(&connected.session, &tags)
        .await
        .unwrap();
    for (id, _) in &tags {
        assert_eq!(capabilities.get(id), HistorySupport::Unsupported);
    }
    capabilities.clear();
    assert_eq!(capabilities.get(&tags[0].0), HistorySupport::Unknown);
    connected.close().await;
}
