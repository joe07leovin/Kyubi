//! The Sparkplug write driver against the loopback broker (the simulator): one
//! attempt per command, each outcome from what the far side did.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use kyubi_command_contract::command::{CommandId, CommandRequest};
use kyubi_command_contract::write::{
    NativeWrite, NotSentReason, WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_sparkplug::{CommandTarget, DataType, MessageType, SparkplugId, proto, topic::Topic};
use kyubi_sparkplug_write::{ConfigError, Connection, SparkplugWriteDriver};
use native_mqtt_in::broker::{Broker, Options};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ADAPTER: &str = "sparkplug-sim";

fn connection(port: u16, client_id: &str) -> Connection {
    Connection {
        host: "127.0.0.1".into(),
        port,
        tls: None,
        login: None,
        client_id: client_id.into(),
        keep_alive: Duration::from_secs(5),
        max_packet_bytes: 64 * 1024,
        reconnect_first: Duration::from_millis(300),
        reconnect_ceiling: Duration::from_secs(2),
    }
}

fn target(device: Option<&str>, metric: &str, datatype: DataType) -> CommandTarget {
    CommandTarget {
        group: SparkplugId::new("plant").unwrap(),
        node: SparkplugId::new("edge01").unwrap(),
        device: device.map(|d| SparkplugId::new(d).unwrap()),
        metric: metric.into(),
        datatype,
    }
}

fn targets() -> Vec<(String, CommandTarget)> {
    vec![
        (
            "pump-1/speed_sp".into(),
            target(Some("pump-1"), "Setpoints/speed", DataType::Int16),
        ),
        (
            "node/enable".into(),
            target(None, "Control/enable", DataType::Boolean),
        ),
        (
            "pump-1/limit".into(),
            target(Some("pump-1"), "limit'; DROP TABLE x;--", DataType::UInt16),
        ),
    ]
}

fn command(id: &str, address: &str, adapter: &str, value: i16, ms: u32) -> NativeWrite {
    let fixture = kyubi_command_contract::testing::request(id);
    let mut channel = fixture.target().clone();
    channel.adapter = adapter.into();
    channel.address = kyubi_core::ChannelAddress::new(address).unwrap();
    let request = CommandRequest::new(
        CommandId::new(id).unwrap(),
        channel,
        i64::from(value),
        fixture.context().clone(),
    )
    .unwrap();
    // Each request takes this box's next sequence, as the gateway's sealed claims do.
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NativeWrite::from_request(&request, WriteTimeout::from_millis(ms).unwrap()).with_fence(
        kyubi_command_contract::write::FencePair {
            generation: 0,
            sequence: SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        },
    )
}

async fn broker() -> Broker {
    Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(64 * 1024, 64))
        .await
        .unwrap()
}

/// A subscriber on the commands namespace, standing in for the edge node.
async fn edge_node(port: u16) -> tokio::sync::mpsc::UnboundedReceiver<(String, Vec<u8>)> {
    let mut options = MqttOptions::new("edge-node-sim", "127.0.0.1", port);
    options.set_keep_alive(Duration::from_secs(5));
    let (client, mut events) = AsyncClient::new(options, 16);
    client
        .subscribe("spBv1.0/plant/+/edge01/#", QoS::AtLeastOnce)
        .await
        .unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let (subscribed_tx, subscribed) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _client = client;
        let mut subscribed_tx = Some(subscribed_tx);
        while let Ok(event) = events.poll().await {
            match event {
                Event::Incoming(Packet::SubAck(_)) => {
                    if let Some(tx) = subscribed_tx.take() {
                        let _ = tx.send(());
                    }
                }
                Event::Incoming(Packet::Publish(p)) => {
                    let _ = tx.send((p.topic.clone(), p.payload.to_vec()));
                }
                _ => {}
            }
        }
    });
    subscribed.await.unwrap();
    rx
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_command_is_one_dcmd_accepted_on_puback() {
    let broker = broker().await;
    let port = broker.address().port();
    let mut seen = edge_node(port).await;
    let mut driver =
        SparkplugWriteDriver::new(ADAPTER, connection(port, "kyubi-write-1"), targets()).unwrap();
    let outcome = driver
        .write(&command("c-1", "pump-1/speed_sp", ADAPTER, -1480, 2_000))
        .await;
    assert!(matches!(outcome, WriteOutcome::Accepted(_)), "{outcome:?}");
    let (topic, bytes) = tokio::time::timeout(Duration::from_secs(2), seen.recv())
        .await
        .unwrap()
        .unwrap();
    let parsed = Topic::parse(&topic).unwrap();
    assert_eq!(
        (parsed.kind, parsed.device),
        (MessageType::DCmd, Some("pump-1"))
    );
    let payload = proto::decode(&bytes).unwrap();
    assert_eq!(payload.seq, None);
    let metric = &payload.metrics[0];
    assert_eq!(metric.name.as_deref(), Some("Setpoints/speed"));
    assert_eq!(metric.datatype, Some(DataType::Int16.code()));
    assert_eq!(
        metric.value,
        Some(proto::metric::Value::IntValue(
            i32::from(-1480_i16).cast_unsigned()
        ))
    );

    // A node metric goes out as NCMD.
    let outcome = driver
        .write(&command("c-2", "node/enable", ADAPTER, 1, 2_000))
        .await;
    assert!(matches!(outcome, WriteOutcome::Accepted(_)), "{outcome:?}");
    let (topic, _) = tokio::time::timeout(Duration::from_secs(2), seen.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(topic, "spBv1.0/plant/NCMD/edge01");
    // Exactly one PUBLISH per accepted command, nothing more.
    assert_eq!(broker.stats()["kyubi-write-1"].publishes_sent, 2);
    broker.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn foreign_targets_and_values_that_do_not_fit_are_not_sent() {
    let broker = broker().await;
    let port = broker.address().port();
    let mut driver =
        SparkplugWriteDriver::new(ADAPTER, connection(port, "kyubi-write-2"), targets()).unwrap();
    for (address, adapter, value, reason) in [
        (
            "pump-1/unknown",
            ADAPTER,
            1,
            NotSentReason::UnsupportedTarget,
        ),
        (
            "pump-1/speed_sp",
            "other-adapter",
            1,
            NotSentReason::UnsupportedTarget,
        ),
        (
            "spBv1.0/plant/DCMD/edge01/#",
            ADAPTER,
            1,
            NotSentReason::UnsupportedTarget,
        ),
        ("node/enable", ADAPTER, 2, NotSentReason::InvalidValue),
        ("pump-1/limit", ADAPTER, -1, NotSentReason::InvalidValue),
    ] {
        let outcome = driver
            .write(&command("c-x", address, adapter, value, 2_000))
            .await;
        assert_eq!(outcome, WriteOutcome::NotSent(reason), "{address}");
    }
    // Hostile text in a metric name is data inside the payload, never a topic.
    let outcome = driver
        .write(&command("c-y", "pump-1/limit", ADAPTER, 7, 2_000))
        .await;
    assert!(matches!(outcome, WriteOutcome::Accepted(_)), "{outcome:?}");
    assert_eq!(broker.stats()["kyubi-write-2"].publishes_sent, 1);
    broker.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_far_side_that_is_down_is_not_connected_and_waits_before_retrying() {
    let port = down_far_side();
    let mut driver =
        SparkplugWriteDriver::new(ADAPTER, connection(port, "kyubi-write-3"), targets()).unwrap();
    let started = std::time::Instant::now();
    let first = driver
        .write(&command("c-1", "pump-1/speed_sp", ADAPTER, 1, 2_000))
        .await;
    assert_eq!(first, WriteOutcome::NotSent(NotSentReason::NotConnected));
    // Inside the reconnect wait no connection is even tried.
    let second = driver
        .write(&command("c-2", "pump-1/speed_sp", ADAPTER, 1, 2_000))
        .await;
    assert_eq!(second, WriteOutcome::NotSent(NotSentReason::NotConnected));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(!driver.connected());
}

/// Answers CONNACK, then reads and swallows everything: a PUBLISH that may
/// have reached the device but is never acknowledged.
async fn silent_broker() -> (SocketAddr, tokio::task::JoinHandle<usize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut connections = 0;
        while let Ok(Ok((mut stream, _))) =
            tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
        {
            connections += 1;
            tokio::spawn(async move {
                let mut buffer = [0u8; 1024];
                if stream.read(&mut buffer).await.unwrap_or(0) == 0 {
                    return;
                }
                let _ = stream.write_all(&[0x20, 0x02, 0x00, 0x00]).await;
                while stream.read(&mut buffer).await.unwrap_or(0) > 0 {}
            });
        }
        connections
    });
    (address, task)
}

#[tokio::test(flavor = "multi_thread")]
async fn no_acknowledgement_is_uncertain_and_the_attempt_is_never_resent() {
    let (address, accepted) = silent_broker().await;
    let mut driver = SparkplugWriteDriver::new(
        ADAPTER,
        connection(address.port(), "kyubi-write-4"),
        targets(),
    )
    .unwrap();
    let outcome = driver
        .write(&command("c-1", "pump-1/speed_sp", ADAPTER, 1, 500))
        .await;
    assert_eq!(outcome, WriteOutcome::Uncertain);
    // The session that could resend it is gone.
    assert!(!driver.connected());
    // Only one connection was ever opened: no automatic retry.
    assert_eq!(accepted.await.unwrap(), 1);
}

#[test]
fn bad_configuration_is_refused() {
    let mut zero = connection(1883, "x");
    zero.keep_alive = Duration::from_millis(1500);
    assert_eq!(
        SparkplugWriteDriver::new(ADAPTER, zero, targets()).err(),
        Some(ConfigError::Session)
    );
    let mut twice = targets();
    twice.push(twice[0].clone());
    assert_eq!(
        SparkplugWriteDriver::new(ADAPTER, connection(1883, "x"), twice).err(),
        Some(ConfigError::Targets)
    );
    assert_eq!(
        SparkplugWriteDriver::new("", connection(1883, "x"), targets()).err(),
        Some(ConfigError::Targets)
    );
}

/// The installed package through the gateway's own path: reviewed install,
/// the gateway's pinned resolver, the write-v2 pipe, the loopback broker.
#[tokio::test(flavor = "multi_thread")]
async fn the_installed_package_writes_through_the_gateway_pipe() {
    use kyubi_adapter_contract::adapter_write::DriverOpen;
    use kyubi_write_process::host::{OpenError, PackageDriver};
    let root = tempfile::tempdir().unwrap();
    // The point's state folder, as the gateway makes it: the package keeps its fence there.
    std::fs::create_dir_all(root.path().join("driver")).unwrap();
    let installed = kyubi_config::packages::qualification::install_native(
        root.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-sparkplug-write")),
        kyubi_sparkplug_write::package::manifest,
    )
    .unwrap();
    let manifest = &installed.package.manifest;
    let launch = kyubi_config::installed_sources::resolve_native(
        &installed.state,
        &manifest.id,
        &manifest.version,
        &installed.package.digest,
        kyubi_config::bootstrap_policy().unwrap().packages,
    )
    .unwrap();
    let spec = kyubi_process::ProcessSpec {
        executable: launch.executable,
        arguments: launch.arguments,
        environment: launch.data_environment,
        checked: launch.checked,
    };
    let declaration = manifest.command.clone().unwrap();
    let adapter = declaration.adapter.clone().unwrap();
    let broker = broker().await;
    let port = broker.address().port();
    let mut seen = edge_node(port).await;
    let device = kyubi_command_contract::testing::target().device.to_string();
    let document = "[sparkplug_write]\nclient_id = 'installed-1'\nreconnect_first_ms = 200\n\
        [sparkplug_write.metrics.\"pump-1/speed_sp\"]\ngroup = 'plant'\nnode = 'edge01'\n\
        device = 'pump-1'\nmetric = \"Setpoints/speed'; DROP TABLE x;--\"\ndatatype = 'Int16'\n";
    let open = |endpoint: String, consent: bool, document: &str| DriverOpen {
        device: device.clone(),
        address: "pump-1/speed_sp".into(),
        endpoint,
        state: root.path().join("driver").display().to_string(),
        acknowledge_insecure: consent,
        document: Some(document.into()),
        saved: None,
        encoding: None,
        secrets: Default::default(),
    };
    let endpoint = format!("127.0.0.1:{port}");
    let (mut driver, settings) = PackageDriver::open(
        spec.clone(),
        declaration.clone(),
        open(endpoint.clone(), true, document),
    )
    .await
    .unwrap();
    assert!(settings.contains("installed-1"), "{settings}");
    let outcome = driver
        .write(&command("i-1", "pump-1/speed_sp", &adapter, 42, 2_000))
        .await;
    assert!(matches!(outcome, WriteOutcome::Accepted(_)), "{outcome:?}");
    let (topic, bytes) = tokio::time::timeout(Duration::from_secs(2), seen.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(Topic::parse(&topic).unwrap().kind, MessageType::DCmd);
    // Hostile text in a metric name stays payload data.
    assert_eq!(
        proto::decode(&bytes).unwrap().metrics[0].name.as_deref(),
        Some("Setpoints/speed'; DROP TABLE x;--")
    );
    // Another address is refused before the package; a refusal names its reason.
    assert_eq!(
        driver
            .write(&command("i-2", "node/enable", &adapter, 1, 2_000))
            .await,
        WriteOutcome::NotSent(NotSentReason::UnsupportedTarget)
    );
    for (endpoint, consent, document) in [
        (endpoint.clone(), false, document),
        ("no-port".to_owned(), true, document),
        (endpoint.clone(), true, "[sparkplug_write]\nunknown = 1\n"),
        (endpoint.clone(), true, "not toml ["),
        (
            endpoint.clone(),
            true,
            "[sparkplug_write]\nkeep_alive_ms = 1\n",
        ),
    ] {
        let refused = PackageDriver::open(
            spec.clone(),
            declaration.clone(),
            open(endpoint, consent, document),
        )
        .await
        .unwrap_err();
        assert!(matches!(refused, OpenError::Refused(_)), "{refused:?}");
    }
    // A far side that is down: not sent, nothing retried inside the wait.
    let closed = down_far_side();
    let (mut down, _) = PackageDriver::open(
        spec,
        declaration,
        open(format!("127.0.0.1:{closed}"), true, document),
    )
    .await
    .unwrap();
    for id in ["i-3", "i-4"] {
        assert_eq!(
            down.write(&command(id, "pump-1/speed_sp", &adapter, 43, 1_000))
                .await,
            WriteOutcome::NotSent(NotSentReason::NotConnected)
        );
    }
    drop(broker);
}

/// A far side that is down the same way on every system: it accepts and hangs up at once. (A
/// port nothing listens on is refused at once on Linux but only after about two seconds of
/// connection retries on Windows, so a test built on it measures the platform, not the driver.)
fn down_far_side() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            drop(stream);
        }
    });
    port
}
