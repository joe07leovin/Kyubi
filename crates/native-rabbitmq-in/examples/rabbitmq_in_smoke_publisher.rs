//! Development-only independent publisher for the Docker smoke run; never installed.
//! Usage: rabbitmq_in_smoke_publisher <host:port> <username> <password> <queue> <period_ms>
//! Declares the durable queue, prints READY, then publishes a counter (text) with a
//! message-id and a timestamp every period through the default exchange.
use kyubi_amqp_common::{
    amqp::{self, Method, Properties},
    client::{self, CHANNEL, Login},
};
use kyubi_core::credentials::{CredentialValues, SecretValue};
use std::{io::Write, num::NonZeroUsize, time::Duration};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [endpoint, username, password, queue, period] = args.as_slice() else {
        return Err("expected endpoint, username, password, queue and period".into());
    };
    let period = Duration::from_millis(period.parse().map_err(|_| "invalid period")?);
    let limit = NonZeroUsize::new(4096).ok_or("limit")?;
    let secret = |text: &str| SecretValue::new(text.into(), limit).map_err(|e| e.to_string());
    let credentials = CredentialValues::from([
        ("username".to_owned(), secret(username)?),
        ("password".to_owned(), secret(password)?),
    ]);
    let options = client::Options {
        endpoint,
        virtual_host: "/",
        login: Login::Password,
        frame_bytes: 131_072,
        heartbeat_seconds: 0,
        capabilities: &[],
    };
    let mut connection = client::connect(&options, &credentials)
        .await
        .map_err(|e| e.to_string())?;
    let wire = &mut connection.wire;
    wire.send_method(
        CHANNEL,
        &Method::QueueDeclare {
            queue: queue.clone(),
            passive: false,
            durable: true,
        },
    )
    .await?;
    client::expect(wire, CHANNEL, |m| {
        matches!(m, Method::QueueDeclareOk { .. })
    })
    .await
    .map_err(|e| e.to_string())?;
    println!("READY");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    let publish = Method::BasicPublish {
        exchange: String::new(),
        routing_key: queue.clone(),
        mandatory: false,
    };
    let mut value = 0u64;
    loop {
        value += 1;
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut out = Vec::new();
        amqp::content_frames(
            &mut out,
            CHANNEL,
            &publish,
            &Properties {
                content_type: Some("text/plain".into()),
                headers: None,
                raw_headers: None,
                delivery_mode: Some(2),
                message_id: Some(format!("{queue}:{seconds}:{value}")),
                timestamp: Some(seconds),
            },
            value.to_string().as_bytes(),
            connection.frame_max,
        )?;
        wire.send(&out).await?;
        // Surface a broker close instead of publishing into a dead channel.
        if let Some(frame) = wire.ready()?
            && frame.kind == amqp::METHOD
        {
            let method = amqp::method_of(&frame)?;
            if let Some(failure) = client::refusal(wire, frame.channel, &method).await {
                return Err(failure.to_string());
            }
        }
        tokio::time::sleep(period).await;
    }
}
