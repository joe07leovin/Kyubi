//! The session-message fence form against the loopback broker and an edge node in this test whose
//! logic keeps the shared fence rule: the generation, sequence and request arrive as metrics of
//! the same command message as the value, and the node applies the value only above the pair it
//! keeps (retentively). Runs the shared fence contract every write-capable package passes.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::write::{FencePair, Keeps, NativeWrite, WriteDriver, WriteTimeout};
use kyubi_core::{ChannelAddress, PayloadEncoding, SourceChannel};
use kyubi_sparkplug::{CommandTarget, DataType, SparkplugId, proto};
use kyubi_sparkplug_write::{Connection, FenceMetrics, SparkplugWriteDriver};
use kyubi_write_process::contract::{self, Carried, Controller};
use kyubi_write_process::fence::{Admit, Rule};
use native_mqtt_in::broker::{Broker, Options};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ADAPTER: &str = "sparkplug-sim";
const ADDRESS: &str = "pump-1/speed_sp";
const VALUE: &str = "Setpoints/speed";

fn fence_metrics() -> FenceMetrics {
    FenceMetrics {
        generation: "Fence/Generation".into(),
        sequence: "Fence/Sequence".into(),
        request: "Fence/Request".into(),
    }
}

struct Node {
    rule: Rule,
    applied: Vec<i64>,
    carried: Option<Carried>,
    messages: usize,
}

#[derive(Clone)]
struct EdgeNode(Arc<Mutex<Node>>);

impl Controller for EdgeNode {
    fn applied(&self) -> Vec<i64> {
        self.0.lock().unwrap().applied.clone()
    }
    fn carried(&self) -> Option<Carried> {
        self.0.lock().unwrap().carried
    }
    fn reports_refusal(&self) -> bool {
        // The broker's PUBACK says delivered, not taken: the read-back shows a refusal.
        false
    }
    fn restart(&self) {
        self.0.lock().unwrap().rule.restart();
    }
}

impl EdgeNode {
    /// The node's logic for one command message: all four metrics or nothing.
    fn command(&self, bytes: &[u8]) {
        let payload = proto::decode(bytes).unwrap();
        let names = fence_metrics();
        let number = |name: &str| {
            payload
                .metrics
                .iter()
                .find(|m| m.name.as_deref() == Some(name))
                .and_then(|m| match m.value {
                    Some(proto::metric::Value::LongValue(n)) => Some(n),
                    Some(proto::metric::Value::IntValue(n)) => Some(u64::from(n)),
                    _ => None,
                })
        };
        let mut node = self.0.lock().unwrap();
        node.messages += 1;
        let (Some(generation), Some(sequence), Some(request), Some(value)) = (
            number(&names.generation),
            number(&names.sequence),
            number(&names.request),
            number(VALUE),
        ) else {
            return;
        };
        let fence = FencePair {
            generation,
            sequence,
        };
        let value = i64::from(u16::try_from(value).unwrap().cast_signed());
        node.carried = Some(Carried {
            fence,
            request,
            value,
        });
        if node.rule.admit(fence, request) == Admit::Apply {
            node.applied.push(value);
        }
    }
}

async fn edge_node(port: u16) -> EdgeNode {
    let node = EdgeNode(Arc::new(Mutex::new(Node {
        rule: Rule::new(Keeps::Retentive),
        applied: Vec::new(),
        carried: None,
        messages: 0,
    })));
    let mut options = MqttOptions::new("edge-node-fence", "127.0.0.1", port);
    options.set_keep_alive(Duration::from_secs(5));
    let (client, mut events) = AsyncClient::new(options, 16);
    client
        .subscribe("spBv1.0/plant/+/edge01/#", QoS::AtLeastOnce)
        .await
        .unwrap();
    let (subscribed_tx, subscribed) = tokio::sync::oneshot::channel();
    let held = node.clone();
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
                Event::Incoming(Packet::Publish(p)) => held.command(&p.payload),
                _ => {}
            }
        }
    });
    subscribed.await.unwrap();
    node
}

fn driver(port: u16, client: &str, fenced: bool) -> SparkplugWriteDriver {
    let connection = Connection {
        host: "127.0.0.1".into(),
        port,
        tls: None,
        login: None,
        client_id: client.into(),
        keep_alive: Duration::from_secs(5),
        max_packet_bytes: 64 * 1024,
        reconnect_first: Duration::from_millis(300),
        reconnect_ceiling: Duration::from_secs(2),
    };
    let target = CommandTarget {
        group: SparkplugId::new("plant").unwrap(),
        node: SparkplugId::new("edge01").unwrap(),
        device: Some(SparkplugId::new("pump-1").unwrap()),
        metric: VALUE.into(),
        datatype: DataType::Int16,
    };
    let driver =
        SparkplugWriteDriver::new(ADAPTER, connection, [(ADDRESS.to_owned(), target)]).unwrap();
    if fenced {
        driver.with_fence(ADDRESS, fence_metrics()).unwrap()
    } else {
        driver
    }
}

fn channel() -> SourceChannel {
    SourceChannel {
        device: kyubi_core::DeviceId::new("pump-1").unwrap(),
        adapter: ADAPTER.into(),
        address: ChannelAddress::new(ADDRESS).unwrap(),
        encoding: PayloadEncoding::I16Be,
    }
}

fn make(id: &str, value: i64, fence: FencePair) -> NativeWrite {
    NativeWrite::new(
        CommandId::new(id).unwrap(),
        channel(),
        value,
        WriteTimeout::from_millis(2_000).unwrap(),
    )
    .with_fence(fence)
}

/// The broker delivers asynchronously: wait until the node saw `messages`.
async fn delivered(node: &EdgeNode, messages: usize) {
    for _ in 0..200 {
        if node.0.lock().unwrap().messages >= messages {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the edge node did not receive {messages} messages");
}

/// A driver that waits, after each accepted write, until the node received it: the contract
/// reads what the node applied right after each write.
struct Synced {
    inner: SparkplugWriteDriver,
    node: EdgeNode,
    sent: usize,
}

impl WriteDriver for Synced {
    fn write<'a>(
        &'a mut self,
        command: &'a NativeWrite,
    ) -> kyubi_core::BoxFuture<'a, kyubi_command_contract::write::WriteOutcome> {
        Box::pin(async move {
            let outcome = self.inner.write(command).await;
            if matches!(
                outcome,
                kyubi_command_contract::write::WriteOutcome::Accepted(_)
            ) {
                self.sent += 1;
                delivered(&self.node, self.sent).await;
            }
            outcome
        })
    }
    fn fencing(&self) -> kyubi_command_contract::write::Fencing {
        self.inner.fencing()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_message_passes_the_fence_contract() {
    let broker = Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(64 * 1024, 64))
        .await
        .unwrap();
    let port = broker.address().port();
    let node = edge_node(port).await;
    let mut synced = Synced {
        inner: driver(port, "kyubi-fence-1", true),
        node: node.clone(),
        sent: 0,
    };
    contract::fenced(&mut synced, &node, &make, [11, 12, 13, 14]).await;
    // Every accepted write was one message: the value never travels without its pair.
    assert_eq!(node.0.lock().unwrap().messages, synced.sent);
    // Without fence metrics the point says it is unfenced.
    contract::unfenced(&driver(port, "kyubi-fence-2", false));
    broker.stop().await;
}

#[test]
fn fence_metrics_must_be_named_and_distinct() {
    let base = || driver(1, "kyubi-fence-3", false);
    let named = |generation: &str, sequence: &str, request: &str| FenceMetrics {
        generation: generation.into(),
        sequence: sequence.into(),
        request: request.into(),
    };
    assert!(base().with_fence(ADDRESS, named("", "s", "r")).is_err());
    assert!(base().with_fence(ADDRESS, named(VALUE, "s", "r")).is_err());
    assert!(base().with_fence(ADDRESS, named("g", "g", "r")).is_err());
    assert!(base().with_fence("other", fence_metrics()).is_err());
    assert!(base().with_fence(ADDRESS, fence_metrics()).is_ok());
}
