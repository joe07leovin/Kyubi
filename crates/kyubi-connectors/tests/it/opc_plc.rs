//! The read-only session against a real server: Microsoft's `opc-plc` in
//! Docker, reached through the request-recording proxy (ADR 0008,
//! "Testing"). Needs Docker; see `support/opc_plc.rs`.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use kyubi_connectors::opcua::OpcUaDevice;
use opcua::types::{
    AttributeId, BrowseDescription, BrowseDirection, BrowseResultMask, NodeId, ObjectId,
    ReadValueId, ReferenceTypeId, TimestampsToReturn, VariableId, Variant,
};
use support::opc_plc;
use support::proxy::{RecordingProxy, Request};
use support::session::Connected;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

const OPC_PLC_NAMESPACE: &str = "http://microsoft.com/Opc/OpcPlc/";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn connects_reads_and_browses_through_the_recording_proxy() {
    let _limit = support::limit::time_limit();
    let errors = record_errors();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = OpcUaDevice::builder("plc-1", proxy.url())
        .reconnect(Duration::from_millis(200), Duration::from_secs(1))
        .build()
        .unwrap();
    let connected = Connected::new(&device, || format!("opc-plc log:\n{}", plc.logs())).await;
    eprintln!("connected: {:?}", connected.mode);
    let session = &connected.session;

    // Read: the server's namespace array names opc-plc's namespace.
    let values = session
        .read(
            &[ReadValueId {
                node_id: VariableId::Server_NamespaceArray.into(),
                attribute_id: AttributeId::Value as u32,
                ..Default::default()
            }],
            TimestampsToReturn::Neither,
            Duration::ZERO,
        )
        .await
        .unwrap();
    let Some(Variant::Array(namespaces)) = &values[0].value else {
        panic!("NamespaceArray is not an array: {:?}", values[0]);
    };
    let namespaces: Vec<String> = namespaces
        .values
        .iter()
        .map(|v| match v {
            Variant::String(s) => s.to_string(),
            other => panic!("a namespace that is not a string: {other:?}"),
        })
        .collect();
    assert_eq!(namespaces[0], "http://opcfoundation.org/UA/");
    assert!(
        namespaces.iter().any(|n| n == OPC_PLC_NAMESPACE),
        "{namespaces:?}"
    );

    // Browse: the Objects folder holds opc-plc's root object.
    let results = session
        .browse(
            &[BrowseDescription {
                node_id: NodeId::from(ObjectId::ObjectsFolder),
                browse_direction: BrowseDirection::Forward,
                reference_type_id: ReferenceTypeId::HierarchicalReferences.into(),
                include_subtypes: true,
                node_class_mask: 0,
                result_mask: BrowseResultMask::All as u32,
            }],
            100,
        )
        .await
        .unwrap();
    assert!(results[0].status_code.is_good(), "{:?}", results[0]);
    let names: Vec<String> = results[0]
        .references
        .iter()
        .flatten()
        .map(|r| r.browse_name.name.to_string())
        .collect();
    assert!(names.iter().any(|n| n == "OpcPlc"), "{names:?}");

    // Close: the event stream ends.
    connected.close().await;

    // On the wire: only allowed services, and the ones this test used.
    let requests = proxy.requests();
    eprintln!(
        "requests: {}",
        requests
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    );
    let refused = support::allowlist::refused(&requests);
    assert!(
        refused.is_empty(),
        "requests off the allowlist: {refused:?}"
    );
    for used in [
        "GetEndpointsRequest",
        "CreateSessionRequest",
        "ActivateSessionRequest",
        "ReadRequest",
        "BrowseRequest",
        "CloseSessionRequest",
    ] {
        assert!(
            requests.contains(&Request::Service(used.to_owned())),
            "{used} not seen: {requests:?}"
        );
    }

    // Security None: the library's missing-certificate errors were
    // filtered. Only those are checked: the recorder is shared by every
    // test in this binary, and another test's session may log its own
    // errors while closing (`BadSessionIdInvalid` was seen once).
    let errors = errors.lock().unwrap().clone();
    let missing_certificate: Vec<&String> = errors
        .iter()
        .filter(|line| MISSING_CLIENT_CERTIFICATE.iter().any(|m| line.contains(m)))
        .collect();
    assert!(
        missing_certificate.is_empty(),
        "missing-certificate errors were logged: {missing_certificate:#?}"
    );
}

/// The start of each ERROR message the library logs because the client has
/// no certificate of its own (async-opcua 0.19.0). Without the filter, a
/// connect logs six of them.
const MISSING_CLIENT_CERTIFICATE: &[&str] = &[
    "Client is missing its application instance certificate",
    "Failed to get cert and private key:",
    "Failed to get cert or private key:",
    "Failed to read own certificate:",
    "Failed to read own private key:",
];

/// Installs, once per test binary, a subscriber that records every ERROR
/// event as `target: message`.
fn record_errors() -> Arc<Mutex<Vec<String>>> {
    static ERRORS: OnceLock<Arc<Mutex<Vec<String>>>> = OnceLock::new();
    ERRORS
        .get_or_init(|| {
            let errors = Arc::new(Mutex::new(Vec::new()));
            tracing::subscriber::set_global_default(ErrorRecorder(errors.clone()))
                .expect("no other global subscriber");
            errors
        })
        .clone()
}

struct ErrorRecorder(Arc<Mutex<Vec<String>>>);

impl Subscriber for ErrorRecorder {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= Level::ERROR || metadata.is_span()
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        struct Message(String);
        impl Visit for Message {
            fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.0 = format!("{value:?}");
                }
            }
        }
        if *event.metadata().level() == Level::ERROR {
            let mut message = Message(String::new());
            event.record(&mut message);
            self.0
                .lock()
                .unwrap()
                .push(format!("{}: {}", event.metadata().target(), message.0));
        }
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn localhost_reaches_a_server_listening_on_127_0_0_1_only() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let resolved: Vec<std::net::SocketAddr> = tokio::net::lookup_host(("localhost", 1))
        .await
        .unwrap()
        .collect();
    eprintln!("localhost resolves to {resolved:?}");
    let device = OpcUaDevice::builder("plc-1", proxy.localhost_url())
        .build()
        .unwrap();
    let connected = Connected::new(&device, || format!("opc-plc log:\n{}", plc.logs())).await;
    connected.close().await;
    assert!(
        proxy
            .requests()
            .contains(&Request::Service("CreateSessionRequest".into()))
    );
}
