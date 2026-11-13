//! Loopback NATS server subset acting as one JetStream stream. Confirmations are
//! withheld while `available` is false; a receipt line is written and synced before
//! the acknowledgement is sent, and a repeated Nats-Msg-Id is acknowledged as a
//! duplicate without a second receipt, as JetStream does. With a JetStream domain the
//! stream answers as one in that domain behind a leaf node: acknowledgements name the
//! domain. Framing, routing and the acknowledgement shape are shared with the other
//! NATS simulator; only the stream's store rules live here.
use crate::{delivery, policy, wire};
use kyubi_nats_common::{
    domain::Domain,
    server::{self, Outgoing, Published},
};
use std::{
    collections::HashMap,
    io::Write,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{net::TcpListener, sync::Mutex, time::Duration};

struct Stream {
    name: String,
    subject: String,
    domain: Domain,
    last: u64,
    ids: HashMap<String, u64>,
    receipts: PathBuf,
    available: Arc<AtomicBool>,
    wait: Duration,
}
impl Stream {
    async fn store(&mut self, headers: Option<&[u8]>, payload: &[u8]) -> serde_json::Value {
        let refuse = |code: u64, err_code: u64, description: &str| serde_json::json!({"error":{"code":code,"err_code":err_code,"description":description}});
        if headers
            .and_then(|block| wire::header(block, "Nats-Expected-Stream"))
            .is_some_and(|expected| expected != self.name)
        {
            return refuse(400, 10060, "expected stream does not match");
        }
        while !self.available.load(Ordering::Acquire) {
            tokio::time::sleep(self.wait).await;
        }
        let id = headers.and_then(|block| wire::header(block, "Nats-Msg-Id"));
        if let Some(seq) = id.and_then(|id| self.ids.get(id)) {
            return self.domain.acknowledgement(&self.name, *seq, true);
        }
        let Ok(envelope) = kyubi_core::Envelope::decode(payload) else {
            return refuse(400, 10000, "message is not a sealed envelope");
        };
        // Fixture-only durable receipt; a socket send alone is never confirmation.
        let line = serde_json::json!({"sequence":envelope.id().get(),"evidence":payload});
        let stored = (|| -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.receipts)?;
            writeln!(file, "{line}")?;
            file.sync_all()
        })();
        if stored.is_err() {
            return refuse(503, 10077, "simulator storage failed");
        }
        self.last += 1;
        if let Some(id) = id {
            self.ids.insert(id.to_owned(), self.last);
        }
        self.domain.acknowledgement(&self.name, self.last, false)
    }
}

struct Store(Mutex<Stream>);
#[async_trait::async_trait]
impl server::Handler for Store {
    async fn publish(&self, message: Published) -> Vec<Outgoing> {
        let mut stream = self.0.lock().await;
        let answer = if message.subject == stream.subject {
            Some(
                stream
                    .store(message.headers.as_deref(), &message.payload)
                    .await,
            )
        } else {
            None
        };
        let Some(reply) = message.reply else {
            return Vec::new();
        };
        vec![match answer {
            Some(json) => Outgoing::json(&reply, &json),
            None => Outgoing::status(&reply, 503, ""),
        }]
    }
}

/// Serve the NATS subset on a loopback listener until the task is dropped.
pub async fn simulate(
    listener: TcpListener,
    receipts: PathBuf,
    available: Arc<AtomicBool>,
    version: String,
) -> Result<(), String> {
    simulate_in(listener, receipts, available, version, Domain::local()).await
}

/// As `simulate`, answering as a stream in JetStream `domain`.
pub async fn simulate_in(
    listener: TcpListener,
    receipts: PathBuf,
    available: Arc<AtomicBool>,
    version: String,
    domain: Domain,
) -> Result<(), String> {
    let policy = policy()?;
    let max_payload = policy.simulator_max_payload.get();
    let stream = Store(Mutex::new(Stream {
        name: policy.simulator_stream.clone(),
        subject: policy.simulator_subject.clone(),
        domain,
        last: 0,
        ids: HashMap::new(),
        receipts,
        available,
        wait: Duration::from_millis(delivery()?.idle_ms.get()),
    }));
    server::serve(
        listener,
        server::info(&version, max_payload),
        Arc::new(stream),
        policy.line_bytes.get(),
        max_payload,
    )
    .await
}
