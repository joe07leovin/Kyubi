//! Test fixture, not a test: an installable copy of the OPC UA, Sparkplug, Modbus and business
//! (HTTP JSON) write-driver and
//! MQTT intake package entry points, so the gateway's own tests install and run
//! real packages without another crate's executable. Run by cargo with no
//! arguments it does nothing.
#![allow(clippy::unwrap_used)]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    };
    match args.first().map(String::as_str) {
        Some("--serve-driver") => {
            let policy = kyubi_opcua_write::package::policy().unwrap();
            runtime()
                .block_on(kyubi_write_process::package::serve_driver(
                    tokio::io::stdin(),
                    tokio::io::stdout(),
                    &policy.adapter,
                    policy.frame_bytes,
                    |channel, open| async move { kyubi_opcua_write::package::open(channel, &open) },
                ))
                .unwrap();
        }
        Some("--serve-sparkplug-driver") => {
            let policy = kyubi_sparkplug_write::package::policy().unwrap();
            runtime()
                .block_on(kyubi_write_process::package::serve_driver(
                    tokio::io::stdin(),
                    tokio::io::stdout(),
                    &policy.adapter,
                    policy.frame_bytes,
                    |channel, open| async move {
                        kyubi_sparkplug_write::package::open(channel, &open)
                    },
                ))
                .unwrap();
        }
        Some("--serve-modbus-driver") => {
            let policy = native_modbus_write::policy().unwrap();
            runtime()
                .block_on(kyubi_write_process::package::serve_driver(
                    tokio::io::stdin(),
                    tokio::io::stdout(),
                    &policy.adapter,
                    policy.frame_bytes,
                    |channel, open| async move { native_modbus_write::open(channel, &open) },
                ))
                .unwrap();
        }
        Some("--serve-http-json-write") => {
            let policy = native_http_json_write::policy().unwrap();
            runtime()
                .block_on(kyubi_write_process::package::serve_driver(
                    tokio::io::stdin(),
                    tokio::io::stdout(),
                    &policy.adapter,
                    policy.frame_bytes,
                    |channel, open| async move {
                        let secrets = open.secrets.clone();
                        native_http_json_write::open(&channel, &open, &mut |reference| {
                            secrets
                                .get(reference)
                                .map(str::to_owned)
                                .ok_or_else(|| "no such credential".to_owned())
                        })
                    },
                ))
                .unwrap();
        }
        Some("--serve-loopback-intake") => {
            let policy = kyubi_command_mqtt::package::policy().unwrap();
            runtime()
                .block_on(kyubi_write_process::package::serve_intake(
                    tokio::io::stdin(),
                    tokio::io::stdout(),
                    policy.frame_bytes,
                    loopback::open,
                ))
                .unwrap();
        }
        Some("--serve-intake") => {
            let policy = kyubi_command_mqtt::package::policy().unwrap();
            runtime()
                .block_on(kyubi_write_process::package::serve_intake(
                    tokio::io::stdin(),
                    tokio::io::stdout(),
                    policy.frame_bytes,
                    kyubi_command_mqtt::package::open,
                ))
                .unwrap();
        }
        _ => {}
    }
}

/// An MQTT 3.1.1 intake for the in-repo loopback broker (which does not speak MQTT 5, the
/// product intake's protocol). Same topics and neutral deliveries; tests only.
mod loopback {
    use kyubi_adapter_contract::adapter_write::{Delivery, IntakeOpen, IntakeReply};
    use kyubi_core::BoxFuture;
    use kyubi_write_process::package::{IntakeTransport, ResultPublisher};
    use rumqttc::{AsyncClient, Event, EventLoop, MqttOptions, Packet, QoS};
    use std::sync::Arc;
    use std::time::Duration;

    fn signed(
        payload: &[u8],
    ) -> (
        Vec<u8>,
        Option<kyubi_adapter_contract::adapter_write::Assertion>,
    ) {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Signed {
            body: serde_json::Value,
            assertion: kyubi_adapter_contract::adapter_write::Assertion,
        }
        match serde_json::from_slice::<Signed>(payload) {
            Ok(s) => (s.body.to_string().into_bytes(), Some(s.assertion)),
            Err(_) => (payload.to_vec(), None),
        }
    }

    pub struct Transport {
        client: AsyncClient,
        events: EventLoop,
        edge: String,
    }
    pub async fn open(open: IntakeOpen) -> Result<Transport, String> {
        let settings: toml::Table =
            toml::from_str(&open.settings).map_err(|_| "intake settings are invalid")?;
        let port = settings
            .get("broker_port")
            .and_then(toml::Value::as_integer)
            .and_then(|p| u16::try_from(p).ok())
            .ok_or("broker_port is required")?;
        let mut options = MqttOptions::new(open.client, "127.0.0.1", port);
        options.set_keep_alive(Duration::from_secs(5));
        let (client, events) = AsyncClient::new(options, 64);
        Ok(Transport {
            client,
            events,
            edge: open.edge,
        })
    }
    struct Publisher(AsyncClient, String);
    impl ResultPublisher for Publisher {
        fn publish(&self, actor: String, body: String) -> BoxFuture<'static, ()> {
            let (client, topic) = (self.0.clone(), format!("kyubi-result/{}/{actor}", self.1));
            Box::pin(async move {
                let _ = client.try_publish(topic, QoS::AtMostOnce, false, body);
            })
        }
    }
    impl IntakeTransport for Transport {
        fn next(&mut self) -> BoxFuture<'_, IntakeReply> {
            Box::pin(async move {
                loop {
                    match self.events.poll().await {
                        Ok(Event::Incoming(Packet::ConnAck(_))) => {
                            let filter = format!("kyubi-command/{}/+/+", self.edge);
                            let _ = self.client.try_subscribe(filter, QoS::AtLeastOnce);
                        }
                        Ok(Event::Incoming(Packet::Publish(p))) => {
                            let parts: Vec<_> = p.topic.split('/').collect();
                            return match parts.as_slice() {
                                ["kyubi-command", edge, actor, action] if *edge == self.edge => {
                                    // A signed body travels as {"body": ..., "assertion": ...}:
                                    // the transport only carries the signature, as any does.
                                    let (payload, assertion) = signed(&p.payload);
                                    IntakeReply::Delivery(Delivery {
                                        actor: (*actor).to_owned(),
                                        action: (*action).to_owned(),
                                        retained: p.retain,
                                        payload,
                                        assertion,
                                    })
                                }
                                _ => IntakeReply::Foreign,
                            };
                        }
                        Ok(_) => {}
                        Err(_) => {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            return IntakeReply::Down;
                        }
                    }
                }
            })
        }
        fn publisher(&self) -> Arc<dyn ResultPublisher> {
            Arc::new(Publisher(self.client.clone(), self.edge.clone()))
        }
    }
}
