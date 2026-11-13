//! Development-only independent consumer for the Docker smoke run; never installed.
//! Usage: rabbitmq_smoke_consumer <host:port> <username> <password> <receipts>
//! Declares the durable "evidence" queue, prints READY, then writes one receipt
//! line per delivered message before acknowledging its own consumption.
use native_rabbitmq::amqp::{self, Method, Value, Wire};
use std::io::Write;

const QUEUE: &str = "evidence";

async fn expect(wire: &mut Wire, wanted: fn(&Method) -> bool) -> Result<Method, String> {
    let method = amqp::method_of(&wire.next_significant().await?)?;
    if wanted(&method) {
        Ok(method)
    } else {
        Err(format!("unexpected reply {method:?}"))
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [endpoint, username, password, receipts] = args.as_slice() else {
        return Err("expected endpoint, username, password and receipts path".into());
    };
    let frame_max = 131072;
    let socket = tokio::net::TcpStream::connect(endpoint.as_str())
        .await
        .map_err(|e| e.to_string())?;
    let mut wire = Wire::new(socket, frame_max);
    wire.send(&amqp::PROTOCOL_HEADER).await?;
    expect(&mut wire, |m| matches!(m, Method::ConnectionStart { .. })).await?;
    let mut response = vec![0];
    response.extend_from_slice(username.as_bytes());
    response.push(0);
    response.extend_from_slice(password.as_bytes());
    wire.send_method(
        0,
        &Method::ConnectionStartOk {
            properties: vec![(
                "product".into(),
                Value::LongStr(b"Kyubi smoke consumer".to_vec()),
            )],
            mechanism: "PLAIN".into(),
            response,
            locale: "en_US".into(),
        },
    )
    .await?;
    expect(&mut wire, |m| matches!(m, Method::ConnectionTune { .. })).await?;
    wire.send_method(
        0,
        &Method::ConnectionTuneOk {
            channel_max: 1,
            frame_max: 131072,
            heartbeat: 0,
        },
    )
    .await?;
    wire.send_method(0, &Method::ConnectionOpen { vhost: "/".into() })
        .await?;
    expect(&mut wire, |m| matches!(m, Method::ConnectionOpenOk)).await?;
    wire.send_method(1, &Method::ChannelOpen).await?;
    expect(&mut wire, |m| matches!(m, Method::ChannelOpenOk)).await?;
    wire.send_method(
        1,
        &Method::QueueDeclare {
            queue: QUEUE.into(),
            passive: false,
            durable: true,
        },
    )
    .await?;
    expect(&mut wire, |m| matches!(m, Method::QueueDeclareOk { .. })).await?;
    wire.send_method(1, &Method::BasicQos { prefetch_count: 64 })
        .await?;
    expect(&mut wire, |m| matches!(m, Method::BasicQosOk)).await?;
    wire.send_method(
        1,
        &Method::BasicConsume {
            queue: QUEUE.into(),
            tag: "kyubi-smoke".into(),
        },
    )
    .await?;
    expect(&mut wire, |m| matches!(m, Method::BasicConsumeOk { .. })).await?;
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(receipts)
        .map_err(|e| e.to_string())?;
    println!("READY");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    loop {
        let frame = wire.next_significant().await?;
        match amqp::method_of(&frame)? {
            Method::BasicDeliver { delivery_tag, .. } => {
                let (_, body) = wire.content(frame.channel, 16 << 20).await?;
                let envelope = kyubi_core::Envelope::decode(&body).map_err(|e| e.to_string())?;
                let line = serde_json::json!({"sequence": envelope.id().get(), "evidence": body});
                writeln!(file, "{line}").map_err(|e| e.to_string())?;
                file.sync_all().map_err(|e| e.to_string())?;
                wire.send_method(
                    1,
                    &Method::BasicAck {
                        delivery_tag,
                        multiple: false,
                    },
                )
                .await?;
            }
            other => return Err(format!("unexpected frame {other:?}")),
        }
    }
}
