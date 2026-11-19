//! Loopback AMQP 0-9-1 broker subset for tests and the smoke run. It speaks the
//! same frames as the client, stores a receipt before each publisher confirm and
//! withholds confirms while `available` is false.
use crate::amqp::{self, Close, Method, Value, Wire};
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
    if !listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .ip()
        .is_loopback()
    {
        return Err("RabbitMQ simulator requires loopback".into());
    }
    let policy = crate::policy()?;
    let delivery = crate::delivery()?;
    let config = Arc::new(Config {
        version,
        frame: policy.frame_bytes.get(),
        max_body: delivery.request_bytes.get(),
        wait: Duration::from_millis(delivery.idle_ms.get()),
        routing_key: policy.simulator_routing_key,
        refuse_key: policy.simulator_refuse_key,
    });
    loop {
        let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let config = config.clone();
        let available = available.clone();
        let receipts = receipts.clone();
        tokio::spawn(async move {
            let mut wire = Wire::new(socket, config.frame);
            // A failed or closed client connection ends only its own task.
            let _ = serve(&mut wire, &config, &receipts, &available).await;
        });
    }
}

struct Config {
    version: String,
    frame: usize,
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

async fn serve(
    wire: &mut Wire,
    config: &Config,
    receipts: &Path,
    available: &AtomicBool,
) -> Result<(), String> {
    wire.expect_protocol_header().await?;
    let capabilities = [
        "publisher_confirms",
        "basic.nack",
        "authentication_failure_close",
    ]
    .into_iter()
    .map(|name| (name.to_owned(), Value::Bool(true)))
    .collect();
    wire.send_method(
        0,
        &Method::ConnectionStart {
            major: 0,
            minor: 9,
            properties: vec![
                (
                    "product".into(),
                    Value::LongStr(b"Kyubi RabbitMQ simulator".to_vec()),
                ),
                (
                    "version".into(),
                    Value::LongStr(config.version.as_bytes().to_vec()),
                ),
                ("capabilities".into(), Value::Table(capabilities)),
            ],
            mechanisms: "PLAIN ANONYMOUS".into(),
            locales: "en_US".into(),
        },
    )
    .await?;
    let mut tag = 0u64;
    let mut confirming = false;
    loop {
        let frame = wire.next_significant().await?;
        let method = amqp::method_of(&frame)?;
        let channel = frame.channel;
        let reply = match method {
            Method::ConnectionStartOk { .. } => Method::ConnectionTune {
                channel_max: 2047,
                frame_max: u32::try_from(config.frame).map_err(|e| e.to_string())?,
                heartbeat: 60,
            },
            Method::ConnectionTuneOk { frame_max, .. } => {
                wire.set_limit(frame_max as usize);
                continue;
            }
            Method::ConnectionOpen { .. } => Method::ConnectionOpenOk,
            Method::ChannelOpen => Method::ChannelOpenOk,
            Method::ConfirmSelect => {
                confirming = true;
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
                let (properties, body) = wire.content(channel, config.max_body).await?;
                if confirming {
                    tag += 1;
                }
                if routing_key == config.refuse_key {
                    Method::BasicNack {
                        delivery_tag: tag,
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
                            config.frame,
                        )?;
                        wire.send(&out).await?;
                    }
                    // RabbitMQ confirms an unroutable message after returning it.
                    Method::BasicAck {
                        delivery_tag: tag,
                        multiple: false,
                    }
                } else {
                    let sequence = kyubi_core::Envelope::decode(&body)
                        .map_err(|e| e.to_string())?
                        .id()
                        .get();
                    while !available.load(Ordering::Acquire) {
                        tokio::time::sleep(config.wait).await;
                    }
                    // Fixture-only durable receipt; a socket send alone is never confirmation.
                    store(receipts, sequence, &body).map_err(|e| e.to_string())?;
                    Method::BasicAck {
                        delivery_tag: tag,
                        multiple: false,
                    }
                }
            }
            Method::ChannelClose(_) => Method::ChannelCloseOk,
            Method::ConnectionClose(_) => {
                wire.send_method(0, &Method::ConnectionCloseOk).await?;
                return Ok(());
            }
            Method::ChannelCloseOk | Method::ConnectionCloseOk => continue,
            other => return Err(format!("simulator does not support {other:?}")),
        };
        if !confirming && matches!(reply, Method::BasicAck { .. } | Method::BasicNack { .. }) {
            continue;
        }
        wire.send_method(channel, &reply).await?;
    }
}
