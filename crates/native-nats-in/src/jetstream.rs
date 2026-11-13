//! The JetStream API subset this package uses on top of the shared NATS connection:
//! stream info, an ephemeral pull consumer with `ack_policy: none`, pulls, and the
//! consumer's removal. Nothing here ever publishes to a `$JS.ACK` subject. Every API
//! subject carries the configured JetStream domain's prefix (`$JS.<domain>.API.` for a
//! stream behind a leaf node).
use kyubi_nats_common::{
    client::{Connection, Incoming},
    domain::Domain,
    wire,
};
use std::collections::VecDeque;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt},
    time::{Duration, Instant, timeout, timeout_at},
};

/// JetStream error code for "stream not found".
pub const STREAM_NOT_FOUND: u64 = 10059;

/// Replicas and storage of the consumer this package creates (setup data).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsumerStorage {
    /// Consumer replicas; 0 follows the stream's own replica count.
    pub replicas: u64,
    /// Keep the consumer's state in memory (true) or in files (false).
    pub memory: bool,
}

/// Storage kind and replicas of a stream the fixture publisher creates (policy data).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamStorage<'a> {
    /// JetStream storage kind: `file` or `memory`.
    pub storage: &'a str,
    /// Stream replicas.
    pub replicas: u64,
}

/// Why the JetStream session stopped.
#[derive(Debug)]
pub enum Fault {
    /// The connection is broken or the server broke the protocol.
    Lost(String),
    /// The configured stream does not exist.
    MissingStream,
    /// The JetStream API refused a request (code, error code, description).
    Api(u64, u64, String),
}
impl From<String> for Fault {
    fn from(text: String) -> Self {
        Self::Lost(text)
    }
}

/// One stored message delivered by a consumer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    /// Subject the message was stored under.
    pub subject: String,
    /// Consumer that delivered it.
    pub consumer: String,
    /// Stream sequence: the message's stable identity inside the stream.
    pub sequence: u64,
    /// The stream's stored timestamp, nanoseconds since the Unix epoch.
    pub time_ns: u64,
    /// Exact message data (stored headers are not part of it).
    pub payload: Vec<u8>,
}

/// Parsed `$JS.ACK` reply subject of a delivered message: stream, consumer, stream
/// sequence and stored time. Both the plain form (9 tokens) and the form with domain and
/// account (11 tokens or more; later tokens may be added at the end).
pub fn acknowledgement(reply: &str) -> Option<(&str, &str, u64, u64)> {
    let tokens: Vec<&str> = reply.split('.').collect();
    if tokens.first() != Some(&"$JS") || tokens.get(1) != Some(&"ACK") {
        return None;
    }
    // $JS.ACK.<stream>.<consumer>.<delivered>.<sseq>.<cseq>.<ts>.<pending>
    // $JS.ACK.<domain>.<account>.<stream>.<consumer>.<delivered>.<sseq>.<cseq>.<ts>.<pending>[.<token>...]
    let at = match tokens.len() {
        9 => 2,
        11.. => 4,
        _ => return None,
    };
    Some((
        tokens[at],
        tokens[at + 1],
        tokens[at + 3].parse().ok()?,
        tokens[at + 5].parse().ok()?,
    ))
}

/// What arrived on the connection.
#[derive(Debug)]
pub enum Event {
    /// A stored message.
    Data(Delivery),
    /// A status-only answer for pull `index`: 408/404 end a pull, 409 ends it with a reason,
    /// 503 means nobody answers the pull subject (the consumer is gone).
    Status(u64, u16, String),
}

/// Stream bounds from stream info.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// Oldest stored sequence (meaningless while `messages` is 0).
    pub first: u64,
    /// Newest assigned sequence.
    pub last: u64,
    /// Stored messages.
    pub messages: u64,
}
impl Bounds {
    /// First sequence that can still be read: after the last one when the stream is empty.
    pub fn oldest(&self) -> u64 {
        if self.messages == 0 {
            self.last + 1
        } else {
            self.first
        }
    }
}

/// One JetStream client session over a logged-in connection.
pub struct JetStream {
    connection: Connection,
    stream: String,
    domain: Domain,
    next_index: u64,
    wait: Duration,
    backlog: VecDeque<Event>,
}
impl JetStream {
    /// Wrap a logged-in connection for `stream` in JetStream `domain`; `wait` bounds API
    /// answers and one frame.
    pub fn new(connection: Connection, stream: &str, domain: Domain, wait: Duration) -> Self {
        Self {
            connection,
            stream: stream.into(),
            domain,
            next_index: 0,
            wait,
            backlog: VecDeque::new(),
        }
    }

    /// Classify one frame; API answers on `<inbox>.<n>` come back as `Err((n, body))`.
    async fn frame(&mut self) -> Result<Option<Result<Event, (u64, Vec<u8>)>>, Fault> {
        let incoming = timeout(self.wait, self.connection.incoming())
            .await
            .map_err(|_| Fault::Lost("NATS frame incomplete".into()))??;
        Ok(match incoming {
            Incoming::Ping => {
                self.connection.pong().await?;
                self.connection
                    .writer
                    .flush()
                    .await
                    .map_err(|e| Fault::Lost(format!("NATS connection failed: {e}")))?;
                None
            }
            Incoming::Fault(text) => {
                return Err(Fault::Lost(format!("NATS server reported: {text}")));
            }
            Incoming::Pong | Incoming::Other => None,
            Incoming::Message {
                subject,
                reply,
                headers,
                payload,
                ..
            } => {
                if let Some((stream, consumer, sequence, time_ns)) =
                    reply.as_deref().and_then(acknowledgement)
                {
                    (stream == self.stream).then(|| {
                        Ok(Event::Data(Delivery {
                            subject,
                            consumer: consumer.to_owned(),
                            sequence,
                            time_ns,
                            payload,
                        }))
                    })
                } else if let Some(index) = self.connection.reply_index(&subject) {
                    match headers.as_deref().and_then(wire::status) {
                        Some((code, description)) => {
                            Some(Ok(Event::Status(index, code, description)))
                        }
                        None => Some(Err((index, payload))),
                    }
                } else {
                    None
                }
            }
        })
    }

    /// One API request; deliveries and statuses arriving meanwhile are kept, in order.
    async fn request(
        &mut self,
        api: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, Fault> {
        self.next_index += 1;
        let index = self.next_index;
        self.connection
            .request(&self.domain.api(api), index, body.to_string().as_bytes())
            .await?;
        let deadline = Instant::now() + self.wait;
        loop {
            let frame = timeout_at(deadline, self.frame())
                .await
                .map_err(|_| Fault::Lost("JetStream API did not answer in time".into()))??;
            match frame {
                Some(Err((answer, body))) if answer == index => {
                    let value: serde_json::Value = serde_json::from_slice(&body)
                        .map_err(|_| Fault::Lost("Invalid JetStream API answer".into()))?;
                    if let Some(error) = value.get("error") {
                        let number = |key: &str| error.get(key).and_then(|v| v.as_u64());
                        let description = error
                            .get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .replace(char::is_control, " ");
                        let code = number("err_code").unwrap_or(0);
                        if code == STREAM_NOT_FOUND {
                            return Err(Fault::MissingStream);
                        }
                        return Err(Fault::Api(number("code").unwrap_or(0), code, description));
                    }
                    return Ok(value);
                }
                Some(Ok(Event::Status(answer, code, description))) if answer == index => {
                    // 503: no JetStream answers this API subject.
                    return Err(Fault::Api(u64::from(code), 0, description));
                }
                Some(Ok(event)) => self.backlog.push_back(event),
                Some(Err(_)) | None => {}
            }
        }
    }

    /// Bounds of the stream; `MissingStream` when it does not exist.
    pub async fn bounds(&mut self) -> Result<Bounds, Fault> {
        let info = self
            .request(
                &format!("STREAM.INFO.{}", self.stream),
                &serde_json::json!({}),
            )
            .await?;
        let state = &info["state"];
        let number = |key: &str| state.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
        Ok(Bounds {
            first: number("first_seq"),
            last: number("last_seq"),
            messages: number("messages"),
        })
    }

    /// Every subject the stream holds messages for, with its message count. Refused
    /// (`None`) when the server answers only a page of a larger list.
    pub async fn subjects(&mut self, limit: usize) -> Result<Option<Vec<(String, u64)>>, Fault> {
        let info = self
            .request(
                &format!("STREAM.INFO.{}", self.stream),
                &serde_json::json!({"subjects_filter": ">"}),
            )
            .await?;
        let Some(subjects) = info["state"]["subjects"].as_object() else {
            return Ok(Some(Vec::new()));
        };
        let total = info
            .get("total")
            .and_then(|v| v.as_u64())
            .unwrap_or(subjects.len() as u64);
        if subjects.len() > limit || total > subjects.len() as u64 {
            return Ok(None);
        }
        let mut rows: Vec<(String, u64)> = subjects
            .iter()
            .map(|(subject, count)| (subject.clone(), count.as_u64().unwrap_or(0)))
            .collect();
        rows.sort();
        Ok(Some(rows))
    }

    /// Create an ephemeral pull consumer reading `subjects` from `start` (every stored
    /// message when `None`). It never expects an acknowledgement.
    pub async fn consumer(
        &mut self,
        start: Option<u64>,
        subjects: &[String],
        inactive: Duration,
        storage: &ConsumerStorage,
    ) -> Result<String, Fault> {
        let mut config = serde_json::json!({
            "ack_policy": "none",
            "replay_policy": "instant",
            "filter_subjects": subjects,
            "inactive_threshold": u64::try_from(inactive.as_nanos()).unwrap_or(u64::MAX),
            "num_replicas": storage.replicas,
            "mem_storage": storage.memory,
        });
        match start {
            Some(sequence) => {
                config["deliver_policy"] = "by_start_sequence".into();
                config["opt_start_seq"] = sequence.into();
            }
            None => config["deliver_policy"] = "all".into(),
        }
        let created = self
            .request(
                &format!("CONSUMER.CREATE.{}", self.stream),
                &serde_json::json!({"stream_name": self.stream, "config": config}),
            )
            .await?;
        created["name"]
            .as_str()
            .filter(|name| wire::valid_subject(name) && !name.contains('.'))
            .map(str::to_owned)
            .ok_or_else(|| Fault::Lost("JetStream consumer has no usable name".into()))
    }

    /// Ask `consumer` for up to `batch` messages, waiting at most `expires` for them.
    /// Returns the pull's index; its statuses carry the same index.
    pub async fn pull(
        &mut self,
        consumer: &str,
        batch: usize,
        expires: Duration,
    ) -> Result<u64, Fault> {
        self.next_index += 1;
        let body = serde_json::json!({
            "batch": batch,
            "expires": u64::try_from(expires.as_nanos()).unwrap_or(u64::MAX),
        });
        self.connection
            .request(
                &self
                    .domain
                    .api(&format!("CONSUMER.MSG.NEXT.{}.{consumer}", self.stream)),
                self.next_index,
                body.to_string().as_bytes(),
            )
            .await?;
        Ok(self.next_index)
    }

    /// Next delivery or status, or `None` once `until` passed with nothing complete
    /// buffered. A frame that has begun is always read whole (bounded by `wait`).
    pub async fn next(&mut self, until: Instant) -> Result<Option<Event>, Fault> {
        loop {
            if let Some(event) = self.backlog.pop_front() {
                return Ok(Some(event));
            }
            match timeout_at(until, self.connection.reader.fill_buf()).await {
                Err(_) => return Ok(None),
                Ok(Ok([])) => {
                    return Err(Fault::Lost("NATS connection closed by the server".into()));
                }
                Ok(Err(e)) => return Err(Fault::Lost(format!("NATS connection failed: {e}"))),
                Ok(Ok(_)) => {}
            }
            if let Some(Ok(event)) = self.frame().await? {
                return Ok(Some(event));
            }
        }
    }

    /// Create the stream capturing `subjects` (fixture publisher only; the package never
    /// creates or changes a stream). An existing stream of that name is accepted.
    pub async fn create(
        &mut self,
        subjects: &[String],
        storage: &StreamStorage<'_>,
    ) -> Result<(), Fault> {
        let body = serde_json::json!({
            "name": self.stream,
            "subjects": subjects,
            "storage": storage.storage,
            "num_replicas": storage.replicas,
        });
        match self
            .request(&format!("STREAM.CREATE.{}", self.stream), &body)
            .await
        {
            // 10058: a stream with this name already exists.
            Ok(_) | Err(Fault::Api(_, 10058, _)) => Ok(()),
            Err(fault) => Err(fault),
        }
    }

    /// Core publish without a reply (fixture publisher only).
    pub async fn publish(&mut self, subject: &str, payload: &[u8]) -> Result<(), Fault> {
        let line = format!("PUB {subject} {}\r\n", payload.len());
        let writer = &mut self.connection.writer;
        let written = async {
            writer.write_all(line.as_bytes()).await?;
            writer.write_all(payload).await?;
            writer.write_all(b"\r\n").await?;
            writer.flush().await
        }
        .await;
        written.map_err(|e| Fault::Lost(format!("NATS connection failed: {e}")))
    }

    /// Remove an ephemeral consumer; best effort, the server's inactivity threshold
    /// removes it anyway.
    pub async fn delete(&mut self, consumer: &str) -> Result<(), Fault> {
        self.request(
            &format!("CONSUMER.DELETE.{}.{consumer}", self.stream),
            &serde_json::json!({}),
        )
        .await
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn acknowledgement_subjects_name_the_stored_message() {
        assert_eq!(
            acknowledgement("$JS.ACK.plant.C1.1.42.7.1700000000123456789.3"),
            Some(("plant", "C1", 42, 1_700_000_000_123_456_789))
        );
        assert_eq!(
            acknowledgement("$JS.ACK.hub.ACC.plant.C1.1.42.7.1700000000123456789.3.r4nd"),
            Some(("plant", "C1", 42, 1_700_000_000_123_456_789))
        );
        assert_eq!(
            acknowledgement("$JS.ACK._.ACC.plant.C1.1.42.7.1700000000123456789.3"),
            Some(("plant", "C1", 42, 1_700_000_000_123_456_789))
        );
        assert_eq!(
            acknowledgement("$JS.ACK.hub.ACC.plant.C1.1.42.7.1700000000123456789.3.r4nd.x"),
            Some(("plant", "C1", 42, 1_700_000_000_123_456_789))
        );
        assert_eq!(acknowledgement("$JS.ACK.hub.plant.C1.1.42.7.17.3"), None);
        assert_eq!(acknowledgement("$JS.ACK.plant.C1.1.x.7.1.3"), None);
        assert_eq!(acknowledgement("_INBOX.a.1"), None);
        let empty = Bounds {
            first: 0,
            last: 9,
            messages: 0,
        };
        assert_eq!(empty.oldest(), 10);
    }
}
