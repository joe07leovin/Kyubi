//! Connection core of the loopback AMQP 0-9-1 broker simulators: the server
//! side of the handshake, channel open and close, and one loop that hands
//! every other method (and an optional periodic tick) to a package `Broker`.
use crate::amqp::{self, Method, Value, Wire};
use async_trait::async_trait;
use std::time::Duration;
use tokio::net::TcpListener;

/// Package-specific broker behaviour on top of the shared connection core.
#[async_trait]
pub trait Broker: Send {
    /// Answer one method on an open channel; `None` sends no reply. An error
    /// ends this connection only.
    async fn method(
        &mut self,
        wire: &mut Wire,
        channel: u16,
        method: Method,
    ) -> Result<Option<Method>, String>;
    /// How often `tick` runs while the connection is open; `None` never.
    fn period(&self) -> Option<Duration> {
        None
    }
    /// Periodic work such as pushing deliveries; an error ends this connection.
    async fn tick(&mut self, _wire: &mut Wire) -> Result<(), String> {
        Ok(())
    }
}

/// What the simulated server announces.
pub struct Server {
    /// Release announced in connection.start.
    pub version: String,
    /// frame_max offered in connection.tune.
    pub frame: usize,
}

/// Refuse a simulator listener that is not on loopback.
pub fn require_loopback(listener: &TcpListener) -> Result<(), String> {
    if listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .ip()
        .is_loopback()
    {
        Ok(())
    } else {
        Err("RabbitMQ simulator requires loopback".into())
    }
}

/// Serve one client connection until it closes or fails.
pub async fn serve(
    wire: &mut Wire,
    server: &Server,
    broker: &mut impl Broker,
) -> Result<(), String> {
    wire.expect_protocol_header().await?;
    let capabilities = [
        "publisher_confirms",
        "basic.nack",
        "consumer_cancel_notify",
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
                    Value::LongStr(server.version.as_bytes().to_vec()),
                ),
                ("capabilities".into(), Value::Table(capabilities)),
            ],
            mechanisms: "PLAIN ANONYMOUS".into(),
            locales: "en_US".into(),
        },
    )
    .await?;
    let mut ticker = broker.period().map(|period| {
        let mut ticker = tokio::time::interval(period);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticker
    });
    loop {
        // `Wire::next_significant` is cancel-safe, so a tick never loses input.
        let frame = match ticker.as_mut() {
            Some(ticker) => tokio::select! {
                frame = wire.next_significant() => Some(frame?),
                _ = ticker.tick() => None,
            },
            None => Some(wire.next_significant().await?),
        };
        let Some(frame) = frame else {
            broker.tick(wire).await?;
            continue;
        };
        let method = amqp::method_of(&frame)?;
        let channel = frame.channel;
        let reply = match method {
            Method::ConnectionStartOk { .. } => Some(Method::ConnectionTune {
                channel_max: 2047,
                frame_max: u32::try_from(server.frame).map_err(|e| e.to_string())?,
                heartbeat: 60,
            }),
            Method::ConnectionTuneOk { frame_max, .. } => {
                wire.set_limit(frame_max as usize);
                None
            }
            Method::ConnectionOpen { .. } => Some(Method::ConnectionOpenOk),
            Method::ChannelOpen => Some(Method::ChannelOpenOk),
            Method::ChannelClose(_) => Some(Method::ChannelCloseOk),
            Method::ConnectionClose(_) => {
                wire.send_method(0, &Method::ConnectionCloseOk).await?;
                return Ok(());
            }
            Method::ChannelCloseOk | Method::ConnectionCloseOk => None,
            other => broker.method(wire, channel, other).await?,
        };
        if let Some(reply) = reply {
            wire.send_method(channel, &reply).await?;
        }
    }
}
