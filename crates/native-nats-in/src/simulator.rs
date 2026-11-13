//! Loopback JetStream fixture: one stream with a limits policy, continuously appended,
//! answering stream info, ephemeral consumer create/delete and `CONSUMER.MSG.NEXT`
//! pulls. Framing and routing are the shared NATS server loop. It refuses any consumer
//! that would expect acknowledgements and counts every `$JS.ACK` it receives, so tests
//! can prove the package acknowledges nothing. In a JetStream domain it stands for a
//! stream behind a leaf node: only `$JS.<domain>.API.` reaches it (the plain prefix
//! finds no responder) and deliveries carry the acknowledgement subject with domain and
//! account. Also the fixture publisher for a real server (`--publish`).
use crate::{
    Policy,
    jetstream::{Fault, JetStream, StreamStorage},
};
use kyubi_nats_common::{
    client::{self, Auth},
    domain::{Api, Domain},
    server::{self, Outgoing, Published},
    wire,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{net::TcpListener, task::JoinHandle, time::Instant};

struct Stored {
    sequence: u64,
    subject: String,
    payload: Vec<u8>,
    time_ns: u64,
}
struct Consumer {
    filters: Vec<String>,
    next: u64,
    delivered: u64,
}
struct State {
    stream: String,
    domain: Domain,
    capture: Vec<String>,
    messages: VecDeque<Stored>,
    last: u64,
    retained: usize,
    consumers: BTreeMap<String, Consumer>,
    created: u64,
    acknowledgements: u64,
    /// Configuration of the most recently created consumer.
    last_consumer: Option<serde_json::Value>,
}
impl State {
    fn first(&self) -> u64 {
        self.messages.front().map_or(self.last + 1, |m| m.sequence)
    }
    fn info(&self, filter: Option<&str>) -> serde_json::Value {
        let mut state = serde_json::json!({
            "messages": self.messages.len(),
            "first_seq": self.messages.front().map_or(0, |m| m.sequence),
            "last_seq": self.last,
            "consumer_count": self.consumers.len(),
        });
        if let Some(filter) = filter {
            let mut subjects = BTreeMap::<&str, u64>::new();
            for message in self
                .messages
                .iter()
                .filter(|m| wire::matches(filter, &m.subject))
            {
                *subjects.entry(&message.subject).or_default() += 1;
            }
            state["subjects"] = serde_json::json!(subjects);
        }
        serde_json::json!({
            "type": "io.nats.jetstream.api.v1.stream_info_response",
            "config": {"name": self.stream, "subjects": self.capture, "retention": "limits"},
            "state": state,
        })
    }
    fn create(&mut self, body: &serde_json::Value) -> serde_json::Value {
        let config = &body["config"];
        if config["ack_policy"].as_str() != Some("none") {
            // This fixture only serves consumers that never expect an acknowledgement.
            return refuse(400, 10084, "simulator serves ack_policy none only");
        }
        if config.get("durable_name").is_some() {
            return refuse(400, 10084, "simulator serves ephemeral consumers only");
        }
        let mut filters: Vec<String> = config["filter_subjects"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|s| s.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(single) = config["filter_subject"].as_str() {
            filters.push(single.into());
        }
        let next = match config["deliver_policy"].as_str() {
            Some("all") | None => self.first(),
            Some("by_start_sequence") => config["opt_start_seq"]
                .as_u64()
                .unwrap_or(1)
                .max(self.first()),
            Some("new") => self.last + 1,
            Some(_) => return refuse(400, 10084, "deliver policy not simulated"),
        };
        self.created += 1;
        self.last_consumer = Some(config.clone());
        let name = format!("SIM{}", self.created);
        self.consumers.insert(
            name.clone(),
            Consumer {
                filters,
                next,
                delivered: 0,
            },
        );
        serde_json::json!({
            "type": "io.nats.jetstream.api.v1.consumer_create_response",
            "stream_name": self.stream,
            "name": name,
            "config": config,
        })
    }
    /// Up to `batch` messages for `consumer`, in stream order; `None` for an unknown consumer.
    fn take(&mut self, consumer: &str, batch: usize) -> Option<Vec<Outgoing>> {
        let first = self.first();
        let stream = self.stream.clone();
        // Plain form as 2.10 servers send it; with a domain the longer form with domain
        // and account that newer servers send.
        let prefix = match self.domain.name() {
            Some(domain) => format!("$JS.ACK.{domain}.SIMACCOUNT.{stream}.{consumer}"),
            None => format!("$JS.ACK.{stream}.{consumer}"),
        };
        let suffix = if self.domain.name().is_some() {
            ".sim"
        } else {
            ""
        };
        let consumer_state = self.consumers.get_mut(consumer)?;
        // Messages removed by limits before delivery are passed over, as JetStream does.
        consumer_state.next = consumer_state.next.max(first);
        let mut out = Vec::new();
        for message in self.messages.iter() {
            if out.len() >= batch {
                break;
            }
            if message.sequence < consumer_state.next {
                continue;
            }
            consumer_state.next = message.sequence + 1;
            if !consumer_state.filters.is_empty()
                && !consumer_state
                    .filters
                    .iter()
                    .any(|f| wire::matches(f, &message.subject))
            {
                continue;
            }
            consumer_state.delivered += 1;
            out.push(Outgoing {
                route: String::new(),
                subject: message.subject.clone(),
                reply: Some(format!(
                    "{prefix}.1.{}.{}.{}.0{suffix}",
                    message.sequence, consumer_state.delivered, message.time_ns
                )),
                headers: None,
                payload: message.payload.clone(),
            });
        }
        Some(out)
    }
}

fn refuse(code: u64, err_code: u64, description: &str) -> serde_json::Value {
    serde_json::json!({"error": {"code": code, "err_code": err_code, "description": description}})
}
fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_nanos()).ok())
        .unwrap_or(0)
}

/// The simulated stream, shared by every connection and the appender.
#[derive(Clone)]
pub struct Simulator {
    state: Arc<Mutex<State>>,
}
impl Simulator {
    /// A stream named `stream` keeping messages whose subject matches `capture`, at most
    /// `retained` of them (the oldest are deleted, like a limits policy).
    pub fn new(stream: &str, capture: &[String], retained: usize) -> Self {
        Self::new_in(stream, capture, retained, Domain::local())
    }
    /// As `new`, for a stream in JetStream `domain` reached through a leaf node.
    pub fn new_in(stream: &str, capture: &[String], retained: usize, domain: Domain) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                stream: stream.into(),
                domain,
                capture: capture.to_vec(),
                messages: VecDeque::new(),
                last: 0,
                retained: retained.max(1),
                consumers: BTreeMap::new(),
                created: 0,
                acknowledgements: 0,
                last_consumer: None,
            })),
        }
    }
    /// The fixture stream from the package policy.
    pub fn from_policy(policy: &Policy) -> Self {
        Self::new(
            &policy.simulator_stream,
            &policy.simulator_capture,
            policy.simulator_retained.get(),
        )
    }
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Store one message; its stream sequence, or `None` when the stream does not capture it.
    pub fn append(&self, subject: &str, payload: &[u8]) -> Option<u64> {
        let mut state = self.lock();
        if !state.capture.iter().any(|c| wire::matches(c, subject)) {
            return None;
        }
        state.last += 1;
        let sequence = state.last;
        state.messages.push_back(Stored {
            sequence,
            subject: subject.into(),
            payload: payload.to_vec(),
            time_ns: now_ns(),
        });
        while state.messages.len() > state.retained {
            state.messages.pop_front();
        }
        Some(sequence)
    }
    /// Oldest stored and newest assigned sequence.
    pub fn bounds(&self) -> (u64, u64) {
        let state = self.lock();
        (state.first(), state.last)
    }
    /// `$JS.ACK` messages received so far (the package must never send one).
    pub fn acknowledgements(&self) -> u64 {
        self.lock().acknowledgements
    }
    /// Configuration of the most recently created consumer, as the client sent it.
    pub fn last_consumer(&self) -> Option<serde_json::Value> {
        self.lock().last_consumer.clone()
    }
    /// Consumers that currently exist.
    pub fn consumers(&self) -> usize {
        self.lock().consumers.len()
    }
    /// Append a decimal counter to every fixture subject and the other subject each period.
    pub fn spawn_counter(&self, policy: &Policy) -> JoinHandle<()> {
        let simulator = self.clone();
        let mut subjects = policy.simulator_subjects.clone();
        subjects.push(policy.simulator_other_subject.clone());
        let period = Duration::from_millis(policy.simulator_period_ms.get());
        tokio::spawn(async move {
            let mut counter = 0_u64;
            let mut tick = tokio::time::interval(period);
            loop {
                tick.tick().await;
                counter += 1;
                for subject in &subjects {
                    simulator.append(subject, counter.to_string().as_bytes());
                }
            }
        })
    }
    /// Serve the loopback NATS subset announcing `version` until the task is dropped.
    pub async fn serve(
        &self,
        listener: TcpListener,
        policy: &Policy,
        version: String,
    ) -> Result<(), String> {
        let max_payload = policy.simulator_max_payload.get();
        server::serve(
            listener,
            server::info(&version, max_payload),
            Arc::new(self.clone()),
            policy.line_bytes.get(),
            max_payload,
        )
        .await
    }
    async fn pull(&self, consumer: &str, reply: &str, body: &[u8]) -> Vec<Outgoing> {
        let request: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let batch = request["batch"]
            .as_u64()
            .and_then(|b| usize::try_from(b).ok())
            .unwrap_or(1)
            .max(1);
        let no_wait = request["no_wait"].as_bool().unwrap_or(false);
        let expires = Duration::from_nanos(request["expires"].as_u64().unwrap_or(0))
            .min(Duration::from_secs(5));
        let until = Instant::now() + expires;
        loop {
            let Some(mut out) = self.lock().take(consumer, batch) else {
                return vec![Outgoing::status(reply, 503, "")];
            };
            let waiting = !no_wait && out.is_empty() && Instant::now() < until;
            if !waiting {
                for message in &mut out {
                    message.route = reply.into();
                }
                if out.len() < batch {
                    out.push(if no_wait {
                        Outgoing::status(reply, 404, "No Messages")
                    } else {
                        Outgoing::status(reply, 408, "Request Timeout")
                    });
                }
                return out;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }
}

#[async_trait::async_trait]
impl server::Handler for Simulator {
    async fn publish(&self, message: Published) -> Vec<Outgoing> {
        let Published {
            subject,
            reply,
            payload,
            ..
        } = message;
        if subject.starts_with("$JS.ACK.") {
            self.lock().acknowledgements += 1;
            return Vec::new();
        }
        let domain = self.lock().domain.clone();
        let api = match domain.route(&subject) {
            Api::Request(api) => api,
            Api::Unanswered => {
                return reply
                    .map(|reply| Outgoing::status(&reply, 503, ""))
                    .into_iter()
                    .collect();
            }
            Api::Message => {
                let stored = self.append(&subject, &payload);
                let stream = self.lock().stream.clone();
                return reply
                    .map(|reply| match stored {
                        Some(seq) => {
                            Outgoing::json(&reply, &domain.acknowledgement(&stream, seq, false))
                        }
                        None => Outgoing::status(&reply, 503, ""),
                    })
                    .into_iter()
                    .collect();
            }
        };
        let Some(reply) = reply else {
            return Vec::new();
        };
        let tokens: Vec<&str> = api.split('.').collect();
        let body: serde_json::Value = serde_json::from_slice(&payload).unwrap_or_default();
        let answer = {
            let mut state = self.lock();
            let stream = state.stream.clone();
            let known = |name: &str| name == stream;
            match tokens.as_slice() {
                ["STREAM", "INFO", name] if known(name) => {
                    Some(state.info(body["subjects_filter"].as_str()))
                }
                ["STREAM", "CREATE", name] if known(name) => Some(state.info(None)),
                ["CONSUMER", "CREATE", name, ..] if known(name) => Some(state.create(&body)),
                ["CONSUMER", "DELETE", name, consumer] if known(name) => {
                    Some(match state.consumers.remove(*consumer) {
                        Some(_) => serde_json::json!({"success": true}),
                        None => refuse(404, 10014, "consumer not found"),
                    })
                }
                ["CONSUMER", "MSG", "NEXT", name, _] if known(name) => None,
                ["STREAM", _, _] | ["CONSUMER", _, _, ..] => Some(refuse(
                    404,
                    crate::jetstream::STREAM_NOT_FOUND,
                    "stream not found",
                )),
                _ => Some(refuse(400, 10003, "not supported by the simulator")),
            }
        };
        match (answer, tokens.as_slice()) {
            (Some(json), _) => vec![Outgoing::json(&reply, &json)],
            (None, [_, _, _, _, consumer]) => self.pull(consumer, &reply, &payload).await,
            (None, _) => vec![Outgoing::status(&reply, 503, "")],
        }
    }
}

/// Fixture publisher for a real server: create the fixture stream, print `READY`, then
/// append the counter like the simulator does until the connection breaks.
pub async fn publish(endpoint: &str, policy: &Policy, deadline: Duration) -> Result<(), String> {
    let wait = Duration::from_millis(policy.timeout_ms.get());
    let until = Instant::now() + deadline;
    let limits = client::Limits {
        line_bytes: policy.line_bytes.get(),
        reply_bytes: policy.message_bytes.get(),
        header_bytes: policy.header_bytes.get(),
        timeout: wait,
    };
    // The server needs a moment before it accepts clients and JetStream answers.
    let mut stream = loop {
        let attempt = async {
            let greeting = client::greet(endpoint, limits.line_bytes, wait)
                .await
                .map_err(|e| e.to_string())?;
            let connection = greeting
                .login(&Auth::None, &policy.simulator_client_name, limits)
                .await
                .map_err(|e| e.to_string())?;
            let mut stream =
                JetStream::new(connection, &policy.simulator_stream, Domain::local(), wait);
            stream
                .create(
                    &policy.simulator_capture,
                    &StreamStorage {
                        storage: &policy.simulator_stream_storage,
                        replicas: policy.simulator_stream_replicas,
                    },
                )
                .await
                .map_err(|fault| format!("{fault:?}"))?;
            Ok::<_, String>(stream)
        }
        .await;
        match attempt {
            Ok(stream) => break stream,
            Err(cause) if Instant::now() > until => return Err(cause),
            Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
        }
    };
    println!("READY");
    let mut subjects = policy.simulator_subjects.clone();
    subjects.push(policy.simulator_other_subject.clone());
    let mut tick = tokio::time::interval(Duration::from_millis(policy.simulator_period_ms.get()));
    let mut counter = 0_u64;
    let lost = |fault: Fault| format!("{fault:?}");
    loop {
        tick.tick().await;
        counter += 1;
        for subject in &subjects {
            stream
                .publish(subject, counter.to_string().as_bytes())
                .await
                .map_err(lost)?;
        }
        // Answer keep-alive PINGs; nothing else is expected on this connection.
        while stream.next(Instant::now()).await.map_err(lost)?.is_some() {}
    }
}
