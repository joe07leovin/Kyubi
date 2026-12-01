//! Browsing `opc-plc` (ADR 0008, "Browse"), through the request-recording
//! proxy. Needs Docker; see `support/opc_plc.rs`.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use std::num::{NonZeroU32, NonZeroUsize};

use kyubi_connectors::opcua::{
    Browse, BrowseOptions, BrowseReport, BrowsedVariable, EngineeringProperties, LimitReached,
    OpcUaDevice, browse, read_properties,
};
use kyubi_core::PayloadEncoding;
use opcua::types::{
    BinaryDecodable, BrowseNextRequest, ContextOwned, OpenSecureChannelRequest,
    SecurityTokenRequestType,
};
use support::opc_plc;
use support::proxy::{RecordingProxy, Request};
use support::session::Connected;

const PLC: &str = "http://microsoft.com/Opc/OpcPlc/";

/// `opc-plc`'s nodes the example `channels.toml` uses, with the encoding
/// each should get, and where each is below the Objects folder.
const KNOWN: &[(&str, PayloadEncoding, &str)] = &[
    (
        "StepUp",
        PayloadEncoding::U32Be,
        "OpcPlc/Telemetry/Basic/StepUp",
    ),
    (
        "AlternatingBoolean",
        PayloadEncoding::Bool,
        "OpcPlc/Telemetry/Basic/AlternatingBoolean",
    ),
    (
        "RandomSignedInt32",
        PayloadEncoding::I32Be,
        "OpcPlc/Telemetry/Basic/RandomSignedInt32",
    ),
];

fn plc_node(id: &str) -> String {
    format!("nsu={PLC};s={id}")
}

fn limits(root: &str, max_depth: u32, max_nodes: u32) -> Browse {
    Browse {
        root: root.parse().unwrap(),
        max_depth: NonZeroU32::new(max_depth).unwrap(),
        max_nodes: NonZeroU32::new(max_nodes).unwrap(),
    }
}

fn paging(references_per_node: u32, nodes_per_request: usize) -> BrowseOptions {
    BrowseOptions {
        references_per_node: NonZeroU32::new(references_per_node).unwrap(),
        nodes_per_request: NonZeroUsize::new(nodes_per_request).unwrap(),
        ..BrowseOptions::default()
    }
}

/// Requests as the proxy recorded them, each with its body.
type Recorded = Vec<(Request, Vec<u8>)>;

/// Browses `opc-plc` through a fresh proxy; returns the report and the
/// requests sent while the session was open.
async fn run(browse_limits: &Browse, options: BrowseOptions) -> Option<(BrowseReport, Recorded)> {
    let plc = opc_plc::shared()?;
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = OpcUaDevice::builder("opc-plc", proxy.url())
        .build()
        .unwrap();
    let connected = Connected::new(&device, || plc.logs()).await;
    let report = browse(&connected.session, browse_limits, options)
        .await
        .unwrap();
    connected.close().await;
    Some((report, while_open(&proxy.bodies())))
}

/// The requests after `ActivateSession` and before `CloseSession`: what
/// browsing sent, plus the library's own keep-alive reads.
fn while_open(requests: &[(Request, Vec<u8>)]) -> Recorded {
    let service = |name: &str| Request::Service(name.to_owned());
    let start = requests
        .iter()
        .position(|(r, _)| *r == service("ActivateSessionRequest"))
        .expect("the session was activated");
    let end = requests
        .iter()
        .position(|(r, _)| *r == service("CloseSessionRequest"))
        .expect("the session was closed");
    requests[start + 1..end].to_vec()
}

/// The services browsing calls.
const BROWSE_SERVICES: &[&str] = &["BrowseRequest", "BrowseNextRequest", "ReadRequest"];

/// The channel messages allowed while the session is open: only the secure
/// channel's token renewal, an `OpenSecureChannel` whose request type is
/// `Renew`. The library sends it at about three quarters of the 60 s
/// channel lifetime, so a long browse shows it. It maintains the transport
/// and calls no service.
const CHANNEL_MESSAGES: &[&str] = &["OpenSecureChannelRequest"];

/// While the session was open, only [`BROWSE_SERVICES`] were called, and
/// the only channel messages were renewals.
fn assert_only_browse_and_read(requests: &Recorded) {
    for (request, body) in requests {
        match request {
            Request::Service(name) if BROWSE_SERVICES.contains(&name.as_str()) => {}
            Request::Service(name) if CHANNEL_MESSAGES.contains(&name.as_str()) => {
                let ctx = ContextOwned::default();
                let open =
                    OpenSecureChannelRequest::decode(&mut body.as_slice(), &ctx.context()).unwrap();
                assert_eq!(
                    open.request_type,
                    SecurityTokenRequestType::Renew,
                    "an OpenSecureChannel that is not a renewal while the session was open"
                );
            }
            other => panic!("browsing sent {other}"),
        }
    }
    assert!(count(requests, "BrowseRequest") > 0, "{requests:?}");
}

fn count(requests: &Recorded, name: &str) -> usize {
    requests
        .iter()
        .filter(|(r, _)| *r == Request::Service(name.to_owned()))
        .count()
}

fn find<'a>(report: &'a BrowseReport, id: &str) -> Option<&'a BrowsedVariable> {
    report
        .variables
        .iter()
        .find(|v| v.node.to_string() == plc_node(id))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn finds_the_known_nodes_from_objects_with_their_encodings() {
    let _limit = support::limit::time_limit();
    let Some((report, requests)) = run(&limits("i=85", 10, 10_000), BrowseOptions::default()).await
    else {
        return;
    };
    for (id, encoding, path) in KNOWN {
        let variable = find(&report, id).unwrap_or_else(|| panic!("{id} not found"));
        assert_eq!(variable.suggested, *encoding, "{id}");
        assert_eq!(variable.path.join("/"), *path);
        assert!(variable.value_rank.is_scalar(), "{id}");
    }
    // The whole address space fits the default limits.
    assert_eq!(report.limits_reached, []);
    // No node appears twice, so the snippet passes the duplicate check.
    let mut nodes: Vec<String> = report
        .variables
        .iter()
        .map(|v| v.node.to_string())
        .collect();
    nodes.sort();
    nodes.dedup();
    assert_eq!(nodes.len(), report.variables.len());
    assert_only_browse_and_read(&requests);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn follows_continuation_points_to_the_same_result() {
    let _limit = support::limit::time_limit();
    let root = limits(&plc_node("OpcPlc"), 10, 10_000);
    let Some((whole, _)) = run(&root, BrowseOptions::default()).await else {
        return;
    };
    // One reference per node and request: everything past the first
    // reference of each node comes through BrowseNext.
    let (paged, requests) = run(&root, paging(1, 3)).await.unwrap();
    assert_eq!(paged.variables, whole.variables);
    assert_eq!(paged.nodes_found, whole.nodes_found);
    assert!(
        count(&requests, "BrowseNextRequest") > 0,
        "no BrowseNext: {requests:?}"
    );
    assert_only_browse_and_read(&requests);
    for (id, encoding, _) in KNOWN {
        assert_eq!(find(&paged, id).unwrap().suggested, *encoding);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn stops_at_max_depth_and_says_so() {
    let _limit = support::limit::time_limit();
    let telemetry = plc_node("Telemetry");
    // Telemetry/Basic is depth 1, Telemetry/Basic/StepUp depth 2.
    let Some((shallow, requests)) =
        run(&limits(&telemetry, 1, 10_000), BrowseOptions::default()).await
    else {
        return;
    };
    assert!(find(&shallow, "StepUp").is_none());
    assert!(shallow.variables.iter().all(|v| v.path.len() <= 1));
    assert!(
        matches!(
            shallow.limits_reached[..],
            [LimitReached::Depth { not_expanded }] if not_expanded > 0
        ),
        "{:?}",
        shallow.limits_reached
    );
    assert_only_browse_and_read(&requests);

    let (deeper, _) = run(&limits(&telemetry, 2, 10_000), BrowseOptions::default())
        .await
        .unwrap();
    assert!(find(&deeper, "StepUp").is_some());
    assert!(deeper.variables.iter().all(|v| v.path.len() <= 2));
}

/// The `releaseContinuationPoints` flag of each `BrowseNext`, in order.
fn browse_next_releases(requests: &Recorded) -> Vec<bool> {
    requests
        .iter()
        .filter(|(r, _)| *r == Request::Service("BrowseNextRequest".into()))
        .map(|(_, body)| {
            let ctx = ContextOwned::default();
            BrowseNextRequest::decode(&mut body.as_slice(), &ctx.context())
                .unwrap()
                .release_continuation_points
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn stops_at_max_nodes_and_says_so() {
    let _limit = support::limit::time_limit();
    let Some((report, requests)) = run(&limits("i=85", 10, 25), paging(5, 4)).await else {
        return;
    };
    assert_eq!(report.nodes_found, 25);
    assert!(report.variables.len() <= 25);
    assert_eq!(report.limits_reached, [LimitReached::Nodes]);
    assert_only_browse_and_read(&requests);
    // Whether a continuation point is open when the limit is hit depends on
    // the order the server lists references in, which `opc-plc` varies
    // between starts. If one was, it was released by the last BrowseNext.
    let releases = browse_next_releases(&requests);
    assert!(releases.iter().filter(|r| **r).count() <= 1, "{releases:?}");
    assert!(
        !releases.contains(&true) || releases.last() == Some(&true),
        "{releases:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn stopping_early_releases_the_open_continuation_point() {
    let _limit = support::limit::time_limit();
    // 27 Variables and more below Scalar_Static, five references per
    // request: the first response leaves a continuation point open, and
    // the limit of three is hit while reading it.
    let root = format!("nsu={PLC}ReferenceTest;s=Scalar_Static");
    let Some((report, requests)) = run(&limits(&root, 10, 3), paging(5, 1)).await else {
        return;
    };
    assert_eq!(report.nodes_found, 3);
    assert_eq!(report.limits_reached, [LimitReached::Nodes]);
    assert_only_browse_and_read(&requests);
    assert_eq!(browse_next_releases(&requests), [true]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn reads_engineering_units_and_range_with_only_browse_and_read() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = OpcUaDevice::builder("opc-plc", proxy.url())
        .build()
        .unwrap();
    let connected = Connected::new(&device, || plc.logs()).await;
    let root = limits("i=85", 10, 10_000);
    let report = browse(&connected.session, &root, BrowseOptions::default())
        .await
        .unwrap();
    let nodes: Vec<_> = report.variables.iter().map(|v| v.node.clone()).collect();
    let properties = read_properties(&connected.session, &nodes, paging(100, 7))
        .await
        .unwrap();
    connected.close().await;
    // Every variable has an entry, with or without properties.
    assert_eq!(properties.len(), nodes.len());
    // opc-plc's analog reference nodes have both.
    let analog = properties
        .iter()
        .find(|(node, _)| node.to_string().contains("DataAccess_AnalogType_Int16"))
        .map(|(_, p)| p)
        .expect("an analog node");
    assert_eq!(analog.unit.as_ref().map(|u| u.as_str()), Some("mV"));
    let range = analog.range.expect("an EURange");
    assert_eq!((range.min(), range.max()), (0.0, 100.0));
    // StepUp has neither.
    assert_eq!(
        properties[&plc_node("StepUp").parse().unwrap()],
        EngineeringProperties::default()
    );
    assert_only_browse_and_read(&while_open(&proxy.bodies()));
}
