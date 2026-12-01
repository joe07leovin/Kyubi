//! Command MQTT adapter. It owns transport only; policy and WAL stay elsewhere.
pub mod package;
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
    pub retained: bool,
    /// Bounded raw input; parsing/validation is owned by the composition root.
    pub payload: Vec<u8>,
}
/// Broker session bounds; every value is the package's data.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Session {
    /// MQTT keep-alive, ms (whole seconds).
    pub keep_alive_ms: std::num::NonZeroU64,
    pub max_packet_bytes: std::num::NonZeroU32,
    /// In-flight QoS 1 messages each way.
    pub inflight: std::num::NonZeroU16,
    pub queue: std::num::NonZeroUsize,
}
/// MQTT transport error without exposing credentials.
#[derive(Debug, thiserror::Error)]
#[error("command MQTT transport failed")]
pub struct TransportError;
/// Independent gateway connection, separate from all Kokonoe publishers.
pub struct CommandMqtt {
    client: AsyncClient,
    events: EventLoop,
    filter: String,
    topics: TopicLayout,
}
/// Cloneable result sender; never owns policy, approval or storage.
#[derive(Clone)]
pub struct ResultSender(AsyncClient, TopicLayout);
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
        session: &Session,
    ) -> Result<Self, TransportError> {
        // The one loopback rule: an address, never a name (a resolver can send a name anywhere).
        if !kyubi_adapter_contract::adapter_write::is_loopback_host(host) {
            return Err(TransportError);
        }
        let mut options = MqttOptions::new(id, host, port);
        options.set_credentials(user, password);
        options.set_keep_alive(Duration::from_millis(session.keep_alive_ms.get()));
        options.set_max_packet_size(Some(session.max_packet_bytes.get()));
        options.set_outgoing_inflight_upper_limit(session.inflight.get());
        options.set_receive_maximum(Some(session.inflight.get()));
        let (client, events) = AsyncClient::new(options, session.queue.get());
        Ok(Self {
            client,
            events,
            filter: TopicLayout::default().filter(edge),
            topics: TopicLayout::default(),
        })
    }
    /// Apply a validated site layout before connecting/subscribing.
    pub fn with_topics(mut self, topics: TopicLayout, edge: &str) -> Result<Self, TransportError> {
        topics.validate().map_err(|_| TransportError)?;
        self.filter = topics.filter(edge);
        self.topics = topics;
        Ok(self)
    }
    /// Returns the independent result sender, whose queue is bounded.
    pub fn sender(&self) -> ResultSender {
        ResultSender(self.client.clone(), self.topics.clone())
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
                self.1.result(edge, principal),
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
        let policy = package::policy().unwrap();
        let mut mqtt = CommandMqtt::local(
            "127.0.0.1",
            18840,
            "test",
            "gateway",
            "local-test",
            "return-demo",
            &policy.session,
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

/// Site-owned topic templates; transport semantics and authorization are unchanged.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopicLayout {
    /// Request template, containing edge, principal and action placeholders once each.
    pub request: String,
    /// Result template, containing edge and principal placeholders once each.
    pub result: String,
}
impl Default for TopicLayout {
    fn default() -> Self {
        #[allow(clippy::expect_used, reason = "shipped topic layout tested")]
        toml::from_str(include_str!(
            "../../../connectors/native-mqtt/command-topics.toml"
        ))
        .expect("valid shipped command topics")
    }
}
impl TopicLayout {
    /// Preserve old configuration digests when no topic change was requested.
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
    /// Literal topic levels plus exactly the supported standalone placeholders.
    pub fn validate(&self) -> Result<(), String> {
        for (template, roles) in [
            (&self.request, &["{edge}", "{principal}", "{action}"][..]),
            (&self.result, &["{edge}", "{principal}"][..]),
        ] {
            let levels: Vec<_> = template.split('/').collect();
            if roles
                .iter()
                .any(|role| levels.iter().filter(|v| *v == role).count() != 1)
                || levels.iter().any(|v| {
                    v.is_empty()
                        || v.contains(['+', '#', '\0'])
                        || v.chars().any(char::is_control)
                        || (v.contains(['{', '}']) && !roles.contains(v))
                })
            {
                return Err("Command topic template has invalid levels or placeholders".into());
            }
        }
        let request: Vec<_> = self.request.split('/').collect();
        let result: Vec<_> = self.result.split('/').collect();
        if request.len() == result.len()
            && request
                .iter()
                .zip(&result)
                .all(|(a, b)| a == b || a.starts_with('{') || b.starts_with('{'))
        {
            return Err("Request and result topic namespaces must not overlap".into());
        }
        Ok(())
    }
    /// Subscription filter for this collector only.
    pub fn filter(&self, edge: &str) -> String {
        self.request
            .replace("{edge}", edge)
            .replace("{principal}", "+")
            .replace("{action}", "+")
    }
    /// Result address for the ACL-bound requester.
    pub fn result(&self, edge: &str, principal: &str) -> String {
        self.result
            .replace("{edge}", edge)
            .replace("{principal}", principal)
    }
    /// Parse only the configured exact literal levels and collector identity.
    pub fn request_parts<'a>(&self, topic: &'a str, edge: &str) -> Option<(&'a str, &'a str)> {
        let levels: Vec<_> = topic.split('/').collect();
        let template: Vec<_> = self.request.split('/').collect();
        if levels.len() != template.len() {
            return None;
        }
        let mut principal = None;
        let mut action = None;
        for (slot, value) in template.into_iter().zip(levels) {
            if value.is_empty() {
                return None;
            }
            match slot {
                "{edge}" => {
                    if value != edge {
                        return None;
                    }
                }
                "{principal}" => principal = Some(value),
                "{action}" => action = Some(value),
                literal if literal == value => {}
                _ => return None,
            }
        }
        Some((principal?, action?))
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    #[test]
    fn literal_edge_and_self_loop_layout_are_refused() {
        let layout = TopicLayout {
            request: "commands/{edge}/{action}/{principal}".into(),
            result: "results/{edge}/{principal}".into(),
        };
        assert_eq!(
            layout.request_parts("commands/{edge}/request/operator", "floor-a"),
            None
        );
        let overlapping = TopicLayout {
            request: "commands/{edge}/{principal}/{action}".into(),
            result: "commands/{edge}/{principal}/result".into(),
        };
        assert!(overlapping.validate().is_err());
    }
    #[test]
    fn command_layout_preserves_principal_and_edge_binding() {
        let layout = TopicLayout {
            request: "commands/{edge}/{action}/{principal}".into(),
            result: "results/{edge}/{principal}".into(),
        };
        layout.validate().unwrap();
        assert_eq!(layout.filter("floor-a"), "commands/floor-a/+/+");
        assert_eq!(
            layout.request_parts("commands/floor-a/request/operator", "floor-a"),
            Some(("operator", "request"))
        );
        assert_eq!(
            layout.request_parts("commands/floor-b/request/operator", "floor-a"),
            None
        );
        assert_eq!(
            layout.result("floor-a", "operator"),
            "results/floor-a/operator"
        );
        assert!(
            TopicLayout {
                request: "commands/{edge}/#".into(),
                ..layout
            }
            .validate()
            .is_err()
        );
    }
}
