//! Fixture publisher: the same client drives the loopback broker and a real
//! broker in a container, so the smoke cases differ only in the broker.
use crate::Endpoint;
use rumqttc::{AsyncClient, Event, LastWill, MqttOptions, Packet, QoS};
use std::time::Duration;

/// One message to publish at QoS 0.
pub struct Message {
    /// Exact topic name.
    pub topic: String,
    /// Exact payload bytes.
    pub payload: Vec<u8>,
    /// Ask the broker to keep this as the topic's last value.
    pub retain: bool,
}

/// Publish what `next` produces every `period`, forever. `next` receives
/// `true` after each (re)connection so it can start a new session (for
/// example a Sparkplug birth). Reconnects after `period` on failure.
pub async fn run(
    endpoint: Endpoint,
    will: Option<LastWill>,
    period: Duration,
    mut next: impl FnMut(bool) -> Vec<Message>,
) -> Result<(), String> {
    loop {
        let mut options = MqttOptions::new(
            endpoint.client_id.clone(),
            endpoint.host.clone(),
            endpoint.port,
        );
        options
            .set_clean_session(true)
            .set_keep_alive(endpoint.keep_alive)
            .set_max_packet_size(endpoint.max_packet_bytes, endpoint.max_packet_bytes);
        if let Some((user, password)) = &endpoint.login {
            options.set_credentials(user.clone(), password.clone());
        }
        if let Some(will) = will.clone() {
            options.set_last_will(will);
        }
        let (client, mut events) = AsyncClient::new(options, 64);
        let mut connected = false;
        let mut fresh = true;
        let mut tick = tokio::time::interval(period);
        loop {
            tokio::select! {
                event = events.poll() => match event {
                    Ok(Event::Incoming(Packet::ConnAck(_))) => { connected = true; fresh = true; }
                    Ok(_) => {}
                    Err(_) => break,
                },
                _ = tick.tick(), if connected => {
                    for message in next(fresh) {
                        if client.try_publish(message.topic, QoS::AtMostOnce, message.retain, message.payload).is_err() {
                            break;
                        }
                    }
                    fresh = false;
                }
            }
        }
        tokio::time::sleep(period).await;
    }
}
