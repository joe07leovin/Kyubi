//! Loopback AMQP 0-9-1 broker subset for tests and the smoke run. The shared
//! simulator core speaks the connection frames; this file adds publishing: it
//! stores a receipt before each publisher confirm and withholds confirms while
//! `available` is false.
use crate::amqp::{self, Close, Method, Wire};
use async_trait::async_trait;
use kyubi_amqp_common::simulator::{Broker, Server, require_loopback, serve};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{net::TcpListener, time::Duration};

/// Serve connections on a loopback `listener`, announcing `version`.
pub async fn simulate(
    listener: TcpListener,
    receipts: PathBuf,
    available: Arc<AtomicBool>,
    version: String,
) -> Result<(), String> {
    require_loopback(&listener)?;
    let policy = crate::policy()?;
    let delivery = crate::delivery()?;
    let config = Arc::new(Config {
        max_body: delivery.request_bytes.get(),
        wait: Duration::from_millis(delivery.idle_ms.get()),
        routing_key: policy.simulator_routing_key,
        refuse_key: policy.simulator_refuse_key,
    });
    let server = Arc::new(Server {
        version,
        frame: policy.frame_bytes.get(),
    });
    loop {
        let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let mut publisher = Publisher {
            config: config.clone(),
            available: available.clone(),
            receipts: receipts.clone(),
            frame: server.frame,
            tag: 0,
            confirming: false,
        };
        let server = server.clone();
        tokio::spawn(async move {
            let mut wire = Wire::new(socket, server.frame);
            // A failed or closed client connection ends only its own task.
            let _ = serve(&mut wire, &server, &mut publisher).await;
        });
    }
}

struct Config {
    max_body: usize,
    wait: Duration,
    routing_key: String,
    refuse_key: String,
}

fn store(receipts: &Path, sequence: u64, evidence: &[u8]) -> std::io::Result<()> {
    let line = serde_json::json!({"sequence": sequence, "evidence": evidence});
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(receipts)?;
    writeln!(file, "{line}")?;
    file.sync_all()
}

/// One client connection's publishing state.
struct Publisher {
    config: Arc<Config>,
    available: Arc<AtomicBool>,
    receipts: PathBuf,
    frame: usize,
    tag: u64,
    confirming: bool,
}

#[async_trait]
impl Broker for Publisher {
    async fn method(
        &mut self,
        wire: &mut Wire,
        channel: u16,
        method: Method,
    ) -> Result<Option<Method>, String> {
        let reply = match method {
            Method::ConfirmSelect => {
                self.confirming = true;
                Method::ConfirmSelectOk
            }
            Method::ExchangeDeclare { exchange, .. } => {
                if exchange.is_empty() || exchange == "amq.direct" {
                    Method::ExchangeDeclareOk
                } else {
                    Method::ChannelClose(Close {
                        code: 404,
                        text: format!("NOT_FOUND - no exchange '{exchange}' in vhost '/'"),
                        class: 40,
                        method: 10,
                    })
                }
            }
            Method::BasicPublish {
                routing_key,
                mandatory,
                exchange,
            } => {
                let config = &self.config;
                let (properties, body) = wire.content(channel, config.max_body).await?;
                if self.confirming {
                    self.tag += 1;
                }
                if routing_key == config.refuse_key {
                    Method::BasicNack {
                        delivery_tag: self.tag,
                        multiple: false,
                        requeue: false,
                    }
                } else if routing_key != config.routing_key {
                    if mandatory {
                        let mut out = Vec::new();
                        amqp::content_frames(
                            &mut out,
                            channel,
                            &Method::BasicReturn {
                                reply: Close {
                                    code: 312,
                                    text: "NO_ROUTE".into(),
                                    class: 60,
                                    method: 40,
                                },
                                exchange,
                                routing_key,
                            },
                            &properties,
                            &body,
                            self.frame,
                        )?;
                        wire.send(&out).await?;
                    }
                    // RabbitMQ confirms an unroutable message after returning it.
                    Method::BasicAck {
                        delivery_tag: self.tag,
                        multiple: false,
                    }
                } else {
                    let sequence = kyubi_core::Envelope::decode(&body)
                        .map_err(|e| e.to_string())?
                        .id()
                        .get();
                    while !self.available.load(Ordering::Acquire) {
                        tokio::time::sleep(config.wait).await;
                    }
                    // Fixture-only durable receipt; a socket send alone is never confirmation.
                    store(&self.receipts, sequence, &body).map_err(|e| e.to_string())?;
                    Method::BasicAck {
                        delivery_tag: self.tag,
                        multiple: false,
                    }
                }
            }
            other => return Err(format!("simulator does not support {other:?}")),
        };
        if !self.confirming && matches!(reply, Method::BasicAck { .. } | Method::BasicNack { .. }) {
            return Ok(None);
        }
        Ok(Some(reply))
    }
}
