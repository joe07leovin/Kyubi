//! Read only, proven on the wire (ADR 0008, "Read only", rule 3): the
//! connector's whole lifecycle against `opc-plc` (browse, connect,
//! subscribe, a network cut, a server restart, shutdown), through the
//! request-recording proxy. Every request it sends is on the allowlist, and
//! writable nodes hold their values throughout.
//!
//! It runs twice: with security `None`, and with SignAndEncrypt. For the
//! secured run the server gets a key pair made by the test, so the proxy can
//! decrypt the channel and read every request too. Each run has its own
//! container, since it restarts the server. Needs Docker; see
//! `support/opc_plc.rs`.

// Test-only file: a failed fixture or Docker step should fail the test.
#![cfg(unix)] // Unix Docker fixture uses POSIX permissions and shell reapers.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use kyubi_connectors::Clock as _;
use kyubi_connectors::SystemClock;
use kyubi_connectors::opcua::{OpcUaDevice, create_client_certificate};
use kyubi_core::{ChannelId, EdgeId, GapCause, PayloadEncoding, TimestampMs};
use opcua::crypto::{CertificateStore, PrivateKey, X509};
use opcua::types::{
    AttributeId, DataValue, MessageSecurityMode, ReadValueId, TimestampsToReturn, Variant,
};
use support::allowlist;
use support::opc_plc::{self, OpcPlc};
use support::proxy::{ChannelKeys, RecordingProxy, Request};
use support::running::{Running, Seen, connector, readings, summary};
use support::session::Connected;

const PLC: &str = "http://microsoft.com/Opc/OpcPlc/";
const REFERENCE: &str = "http://microsoft.com/Opc/OpcPlc/ReferenceTest";

/// The channels the connector subscribes to.
const NODES: [(&str, PayloadEncoding); 2] = [
    ("StepUp", PayloadEncoding::U32Be),
    ("RandomSignedInt32", PayloadEncoding::I32Be),
];

/// Nodes a client could write, which must hold their values: `opc-plc`'s
/// static reference nodes. StepUp, which counts on its own, is checked
/// through its readings instead.
const STATIC_WRITABLE: &[&str] = &[
    "Scalar_Static_Boolean",
    "Scalar_Static_Int32",
    "Scalar_Static_Double",
    "Scalar_Static_String",
];

/// The secured container's host name, which is part of its application
/// URI, which its certificate must name.
const SECURED_HOST: &str = "plc-read-only";

/// The `AccessLevel` bit that allows writing the current value.
const CURRENT_WRITE: u8 = 0x02;

fn plc_node(id: &str) -> String {
    format!("nsu={PLC};s={id}")
}

fn reference_node(id: &str) -> String {
    format!("nsu={REFERENCE};s={id}")
}

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

fn now() -> TimestampMs {
    SystemClock::new().wall()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn the_whole_lifecycle_sends_only_allowed_requests_with_security_none() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::private() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = with_channels(OpcUaDevice::builder("opc-plc", proxy.url()));
    lifecycle(Arc::new(plc), &proxy, device).await;

    // The plain proxy read every request without keys.
    assert!(proxy.modes().iter().all(|(_, mode)| mode.is_none()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn the_whole_lifecycle_sends_only_allowed_requests_with_sign_and_encrypt() {
    let _limit = support::limit::time_limit();
    let files = tempfile::tempdir().unwrap();
    let pki = tempfile::tempdir().unwrap();
    let server = server_key_pair(files.path());
    let own_store = format!("{}:/app/pki/own:ro", server.own_store.display());
    let Some(plc) =
        opc_plc::private_with(&["--hostname", SECURED_HOST, "--volume", &own_store], &[])
    else {
        return;
    };
    let keys = ChannelKeys {
        server_cert: server.cert.clone(),
        server_key: server.key,
        client_pki: pki.path().to_owned(),
    };
    let proxy = RecordingProxy::start_decrypting(plc.addr(), keys)
        .await
        .unwrap();
    // The strongest policy the server offers, Aes256_Sha256_RsaPss.
    let device = with_channels(
        OpcUaDevice::builder("opc-plc", proxy.url()).secured_strongest(true, pki.path()),
    );
    create_client_certificate(&device, &edge(), 30, false).unwrap();
    trust(pki.path(), &server.cert);
    lifecycle(Arc::new(plc), &proxy, device).await;

    // The proof covers the secured channel: every request of the sessions
    // was decrypted from a SignAndEncrypt channel. Only GetEndpoints, asked
    // on a channel of its own before choosing an endpoint, uses `None`.
    let modes = proxy.modes();
    let session_services: Vec<&(Request, Option<MessageSecurityMode>)> = modes
        .iter()
        .filter(|(request, _)| match request {
            Request::Service(name) => !CHANNEL_SETUP.contains(&name.as_str()),
            _ => false,
        })
        .collect();
    assert!(!session_services.is_empty());
    let not_encrypted: Vec<_> = session_services
        .iter()
        .filter(|(_, mode)| *mode != Some(MessageSecurityMode::SignAndEncrypt))
        .collect();
    assert!(
        not_encrypted.is_empty(),
        "requests not on a SignAndEncrypt channel: {not_encrypted:?}"
    );
    let plain_channels = modes
        .iter()
        .filter(|(request, mode)| {
            *request == Request::Service("OpenSecureChannelRequest".into())
                && *mode != Some(MessageSecurityMode::SignAndEncrypt)
        })
        .count();
    assert_eq!(
        plain_channels,
        modes
            .iter()
            .filter(|(r, _)| *r == Request::Service("GetEndpointsRequest".into()))
            .count(),
        "one plain channel per GetEndpoints, no more: {modes:?}"
    );
}

/// The requests that may use a channel with security `None` when the
/// device is secured: GetEndpoints and its channel's own messages.
const CHANNEL_SETUP: &[&str] = &[
    "GetEndpointsRequest",
    "OpenSecureChannelRequest",
    "CloseSecureChannelRequest",
];

/// Browse, connect and subscribe, a network cut, a server restart,
/// shutdown; then checks every request the proxy saw, and the writable
/// nodes.
async fn lifecycle(plc: Arc<OpcPlc>, proxy: &RecordingProxy, device: OpcUaDevice) {
    let step_up = channel_id(&device, "StepUp");
    let before = writable_values(&plc).await;

    // Browse, with its own short session.
    let found = connector(device.clone()).browse().await.unwrap();
    assert!(
        found
            .iter()
            .any(|c| c.address.as_str() == plc_node("StepUp")),
        "browse did not find StepUp"
    );

    // Connect and subscribe.
    let running = Running::start(device.clone()).await;
    running
        .until(Duration::from_secs(20), "readings", |s| {
            readings(s, step_up).len() >= 3
        })
        .await;

    // A network cut: the session is reactivated.
    proxy.cut();
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    proxy.restore();
    let restored_at = now();
    running
        .until(Duration::from_secs(30), "readings after the cut", |s| {
            every_channel_read_after(s, &device, restored_at)
        })
        .await;
    assert_eq!(
        writable_values(&plc).await,
        before,
        "a writable node changed before the restart"
    );

    // A server restart: a new session. Its nodes start again from their
    // initial values.
    let restart_at = now();
    let restarting = plc.clone();
    tokio::task::spawn_blocking(move || restarting.restart())
        .await
        .unwrap();
    running
        .until(Duration::from_secs(40), "readings after the restart", |s| {
            every_channel_back_after(s, &device, restart_at)
        })
        .await;
    let restarted = writable_values(&plc).await;

    // Shutdown: the session is closed.
    let seen = running.shutdown().await;
    assert_eq!(
        writable_values(&plc).await,
        restarted,
        "a writable node changed after the restart"
    );

    assert!(
        !seen.iter().any(|s| matches!(s, Seen::Error(_))),
        "{}",
        summary(&seen)
    );
    step_up_only_counts_up(&seen, step_up, restart_at);
    check_requests(&proxy.requests());
}

/// Every request is on the allowlist, none is forbidden, and the lifecycle
/// used the services it should have, so the proxy saw all of it.
fn check_requests(requests: &[Request]) {
    let mut tally = std::collections::BTreeMap::<String, usize>::new();
    for request in requests {
        *tally.entry(request.to_string()).or_default() += 1;
    }
    eprintln!("requests: {tally:?}");
    let forbidden: Vec<&Request> = requests
        .iter()
        .filter(|r| matches!(r, Request::Service(name) if allowlist::FORBIDDEN.contains(&name.as_str())))
        .collect();
    assert!(forbidden.is_empty(), "forbidden requests: {forbidden:?}");
    let refused = allowlist::refused(requests);
    assert!(
        refused.is_empty(),
        "requests off the allowlist: {refused:?}"
    );

    let count = |name: &str| {
        requests
            .iter()
            .filter(|r| **r == Request::Service(name.to_owned()))
            .count()
    };
    for used in [
        "GetEndpointsRequest",
        "ReadRequest",
        "BrowseRequest",
        "CreateSubscriptionRequest",
        "CreateMonitoredItemsRequest",
        "PublishRequest",
        "CloseSessionRequest",
    ] {
        assert!(count(used) > 0, "{used} not seen: {requests:?}");
    }
    // Browse's session, the connector's, and the one after the restart.
    assert!(count("CreateSessionRequest") >= 3, "{requests:?}");
    // Each of those activated, and the connector's reactivated after the
    // cut.
    assert!(count("ActivateSessionRequest") >= 4, "{requests:?}");
}

/// StepUp counts up on its own; a write would set it. Its readings never
/// go down, before the restart and after it (where it starts again).
fn step_up_only_counts_up(seen: &[Seen], step_up: ChannelId, restart_at: TimestampMs) {
    let value = |payload: &[u8]| u32::from_be_bytes(payload.try_into().unwrap());
    let after_restart = seen
        .iter()
        .rposition(|s| {
            matches!(s, Seen::Gap(g) if g.channel == step_up
                && g.cause == GapCause::Disconnected
                && g.detected_at >= restart_at)
        })
        .unwrap_or_else(|| panic!("no gap for the restart:\n{}", summary(seen)));
    let before_restart: Vec<u32> = readings(seen, step_up)
        .into_iter()
        .filter(|r| r.t_wall < restart_at)
        .map(|r| value(r.payload.as_bytes()))
        .collect();
    let after: Vec<u32> = readings(&seen[after_restart..], step_up)
        .into_iter()
        .map(|r| value(r.payload.as_bytes()))
        .collect();
    for (part, values) in [("before the restart", before_restart), ("after", after)] {
        assert!(!values.is_empty(), "no StepUp readings {part}");
        assert!(
            values.windows(2).all(|w| w[0] <= w[1]),
            "StepUp went down {part}: {values:?}"
        );
    }
}

/// The values of the static writable nodes, read directly from the server
/// (not through the proxy). Panics unless each is writable, so the check
/// means something.
async fn writable_values(plc: &OpcPlc) -> Vec<Option<Variant>> {
    let direct = OpcUaDevice::builder("opc-plc-direct", format!("opc.tcp://{}", plc.addr()))
        .build()
        .unwrap();
    let connected = Connected::new(&direct, || plc.logs()).await;
    let namespaces = connected.session.namespaces().await.unwrap();
    let mut nodes: Vec<String> = STATIC_WRITABLE.iter().map(|n| reference_node(n)).collect();
    nodes.push(plc_node("StepUp"));
    let read = |attribute: AttributeId| -> Vec<ReadValueId> {
        nodes
            .iter()
            .map(|node| ReadValueId {
                node_id: namespaces.node_id(&node.parse().unwrap()).unwrap(),
                attribute_id: attribute as u32,
                ..Default::default()
            })
            .collect()
    };
    let session = &connected.session;
    let access = session
        .read(
            &read(AttributeId::AccessLevel),
            TimestampsToReturn::Neither,
            Duration::ZERO,
        )
        .await
        .unwrap();
    for (node, level) in nodes.iter().zip(&access) {
        let Some(Variant::Byte(level)) = level.value else {
            panic!("{node}: no access level: {level:?}");
        };
        assert_ne!(level & CURRENT_WRITE, 0, "{node} is not writable");
    }
    let values: Vec<DataValue> = session
        .read(
            &read(AttributeId::Value),
            TimestampsToReturn::Neither,
            Duration::ZERO,
        )
        .await
        .unwrap();
    connected.close().await;
    // StepUp's value is left out: it counts on its own.
    values
        .into_iter()
        .take(STATIC_WRITABLE.len())
        .map(|v| {
            assert!(v.status.is_none_or(|s| s.is_good()), "{v:?}");
            v.value
        })
        .collect()
}

fn with_channels(mut builder: kyubi_connectors::opcua::OpcUaDeviceBuilder) -> OpcUaDevice {
    // Publishing every 250 ms, a gap heartbeat of 1 s, quick reconnects.
    builder = builder
        .publishing_interval(Duration::from_millis(250))
        .reconnect(Duration::from_millis(200), Duration::from_secs(1))
        .timeouts(
            Duration::from_secs(10),
            Duration::from_secs(10),
            Duration::from_secs(5),
        );
    for (node, encoding) in NODES {
        builder = builder.channel(plc_node(node), encoding);
    }
    builder.build().unwrap()
}

fn channel_id(device: &OpcUaDevice, node: &str) -> ChannelId {
    device
        .channels
        .iter()
        .find(|c| c.node.to_string() == plc_node(node))
        .unwrap()
        .source_channel(&device.id)
        .id()
}

/// Every channel has a reading received after `at`.
fn every_channel_read_after(seen: &[Seen], device: &OpcUaDevice, at: TimestampMs) -> bool {
    NODES.iter().all(|(node, _)| {
        readings(seen, channel_id(device, node))
            .iter()
            .any(|r| r.t_wall > at)
    })
}

/// Every channel has had a Disconnected gap detected after `at` and, after
/// its last one, a reading.
fn every_channel_back_after(seen: &[Seen], device: &OpcUaDevice, at: TimestampMs) -> bool {
    NODES.iter().all(|(node, _)| {
        let id = channel_id(device, node);
        seen.iter()
            .rposition(|s| {
                matches!(s, Seen::Gap(g) if g.channel == id
                    && g.cause == GapCause::Disconnected
                    && g.detected_at >= at)
            })
            .is_some_and(|last_gap| !readings(&seen[last_gap..], id).is_empty())
    })
}

/// The server's key pair, made here so the proxy can decrypt the channel.
struct ServerKeyPair {
    cert: X509,
    key: PrivateKey,
    /// `opc-plc`'s own certificate store, holding the pair, to mount at
    /// `/app/pki/own`.
    own_store: PathBuf,
}

/// A server key pair for the secured container, valid for a year. Its
/// certificate names the container's host name, which `opc-plc` requires,
/// and the addresses the client connects to.
///
/// `opc-plc` finds it in its own store, in the .NET stack's layout:
/// `certs/<name> [<thumbprint>].der` and `private/<name>
/// [<thumbprint>].pem`. Passing it in with `--applicationcertbase64` and
/// `--privatekeybase64` does not work with this version: it stores the
/// certificate as a trusted peer and makes a key pair of its own, or fails
/// to start.
fn server_key_pair(dir: &Path) -> ServerKeyPair {
    let now = SystemTime::now();
    let day = Duration::from_secs(24 * 3600);
    let made = support::certs::server_certificate_naming(
        dir,
        &format!("urn:OpcPlc:{SECURED_HOST}"),
        &[SECURED_HOST],
        now - day,
        now + 365 * day,
    );
    let pem = std::fs::read(&made.key).unwrap();
    let own_store = dir.join("own");
    let (certs, private) = (own_store.join("certs"), own_store.join("private"));
    let name = format!("OpcPlc [{}]", made.thumbprint.to_uppercase());
    let (cert_file, key_file) = (
        certs.join(format!("{name}.der")),
        private.join(format!("{name}.pem")),
    );
    std::fs::create_dir_all(&certs).unwrap();
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(&cert_file, &made.der).unwrap();
    std::fs::write(&key_file, &pem).unwrap();
    // `opc-plc` runs as its own user (uid 1654). On Linux it reads a
    // mounted folder with the host's permissions, and temporary folders are
    // owner-only, so the store is opened to everyone: a test key, deleted
    // with the folder.
    let open = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for folder in [dir, &own_store, &certs, &private] {
        open(folder, 0o755);
    }
    open(&cert_file, 0o644);
    open(&key_file, 0o644);
    ServerKeyPair {
        cert: X509::from_der(&made.der).unwrap(),
        key: PrivateKey::from_pem(&pem).unwrap(),
        own_store,
    }
}

/// Puts the server's certificate in `trusted/`, as an operator would.
fn trust(pki: &Path, cert: &X509) {
    let trusted = pki.join("trusted");
    std::fs::create_dir_all(&trusted).unwrap();
    std::fs::write(
        trusted.join(CertificateStore::cert_file_name(cert)),
        cert.to_der().unwrap(),
    )
    .unwrap();
}
