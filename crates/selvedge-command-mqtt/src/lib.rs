//! Command MQTT adapter. It owns transport only; policy and WAL stay elsewhere.
use rumqttc::v5::mqttbytes::{
    QoS,
    v5::{Filter, Subscribe},
};
use rumqttc::v5::{AsyncClient, Event, EventLoop, Incoming, MqttOptions, Request};
use std::time::Duration;
/// Received broker publication. Topic principals require the dedicated ACLs.
#[derive(Debug)]
pub struct Delivery {
    /// Broker topic, including the ACL-bound principal.
    pub topic: String,
    /// Whether this was a retained publication.
    pub retained: bool,
    /// Bounded raw input; parsing/validation is owned by the composition root.
    pub payload: Vec<u8>,
}
/// MQTT transport error without exposing credentials.
#[derive(Debug, thiserror::Error)]
#[error("command MQTT transport failed")]
pub struct TransportError;
/// Independent gateway connection, separate from all Weft publishers.
pub struct CommandMqtt {
    client: AsyncClient,
    events: EventLoop,
    filter: String,
}
/// Cloneable result sender; never owns policy, approval or storage.
#[derive(Clone)]
pub struct ResultSender(AsyncClient);
impl CommandMqtt {
    /// Connects to the explicitly consented local demo broker. Authentication
    /// is username/password plus topic ACLs; remote/insecure production is unsupported.
    pub async fn local(
        host: &str,
        port: u16,
        id: &str,
        user: &str,
        password: &str,
        edge: &str,
    ) -> Result<Self, TransportError> {
        if !matches!(host, "127.0.0.1" | "localhost" | "::1") {
            return Err(TransportError);
        }
        let mut options = MqttOptions::new(id, host, port);
        options.set_credentials(user, password);
        options.set_keep_alive(Duration::from_secs(5));
        options.set_max_packet_size(Some(8192));
        options.set_outgoing_inflight_upper_limit(64);
        options.set_receive_maximum(Some(64));
        let (client, events) = AsyncClient::new(options, 64);
        Ok(Self {
            client,
            events,
            filter: format!("selvedge-command/{edge}/+/+"),
        })
    }
    /// Returns the independent result sender, whose queue is bounded.
    pub fn sender(&self) -> ResultSender {
        ResultSender(self.client.clone())
    }
    fn resubscribe(&mut self) {
        // Do not await our own full client queue while owning its only poller.
        // Keep exactly one control subscription in the bounded pending work.
        self.events
            .pending
            .retain(|r| !matches!(r, Request::Subscribe(_)));
        self.events
            .pending
            .push_front(Request::Subscribe(Subscribe::new(
                Filter {
                    preserve_retain: true,
                    ..Filter::new(self.filter.clone(), QoS::AtLeastOnce)
                },
                None,
            )));
    }
    /// Polls the transport continuously; no device work or WAL lock is held here.
    pub async fn next(&mut self) -> Result<Option<Delivery>, TransportError> {
        match self.events.poll().await.map_err(|_| TransportError)? {
            Event::Incoming(Incoming::ConnAck(_)) => {
                self.resubscribe();
                Ok(None)
            }
            Event::Incoming(Incoming::Publish(p)) => Ok(Some(Delivery {
                topic: String::from_utf8(p.topic.to_vec()).map_err(|_| TransportError)?,
                retained: p.retain,
                payload: p.payload.to_vec(),
            })),
            _ => Ok(None),
        }
    }
}
impl ResultSender {
    /// Publishes a non-retained application receipt/result. MQTT PUBACK by
    /// itself is never advertised as proof of durable gateway acceptance.
    pub async fn send(
        &self,
        edge: &str,
        principal: &str,
        payload: Vec<u8>,
    ) -> Result<(), TransportError> {
        self.0
            .publish(
                format!("selvedge-result/{edge}/{principal}"),
                QoS::AtLeastOnce,
                false,
                payload,
            )
            .await
            .map_err(|_| TransportError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn reconnect_subscription_does_not_wait_on_a_full_result_queue() {
        let mut mqtt = CommandMqtt::local(
            "127.0.0.1",
            18840,
            "test",
            "gateway",
            "local-test",
            "return-demo",
        )
        .await
        .unwrap();
        let sender = mqtt.sender();
        for _ in 0..64 {
            sender
                .send("return-demo", "consumer-a", b"{}".to_vec())
                .await
                .unwrap();
        }
        mqtt.resubscribe();
        mqtt.resubscribe();
        assert_eq!(mqtt.events.pending.len(), 1);
        assert!(
            matches!(mqtt.events.pending.front(),Some(Request::Subscribe(s)) if s.filters.len()==1 && s.filters[0].preserve_retain)
        );
    }
}
