//! Loopback NATS server subset acting as one JetStream stream. Confirmations are
//! withheld while `available` is false; a receipt line is written and synced before
//! the acknowledgement is sent, and a repeated Nats-Msg-Id is acknowledged as a
//! duplicate without a second receipt, as JetStream does.
use crate::{delivery, policy, wire};
use std::{
    collections::HashMap,
    io::Write,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    io::{AsyncWriteExt, BufReader, BufWriter},
    net::{TcpListener, TcpStream},
    sync::Mutex,
    time::Duration,
};

struct Stream {
    name: String,
    subject: String,
    last: u64,
    ids: HashMap<String, u64>,
    receipts: PathBuf,
    available: Arc<AtomicBool>,
    wait: Duration,
}
enum Answer {
    Json(serde_json::Value),
    NoResponders,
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
            return serde_json::json!({"stream":self.name,"seq":seq,"duplicate":true});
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
        serde_json::json!({"stream":self.name,"seq":self.last})
    }
    async fn publish(&mut self, subject: &str, headers: Option<&[u8]>, payload: &[u8]) -> Answer {
        if subject == self.subject {
            Answer::Json(self.store(headers, payload).await)
        } else {
            Answer::NoResponders
        }
    }
}

async fn connection(
    socket: TcpStream,
    stream: Arc<Mutex<Stream>>,
    info: String,
    line_bytes: usize,
    max_payload: usize,
) -> Result<(), String> {
    let (reader, writer) = socket.into_split();
    let mut reader = BufReader::new(reader);
    let mut writer = BufWriter::new(writer);
    let io = |e: std::io::Error| e.to_string();
    writer.write_all(info.as_bytes()).await.map_err(io)?;
    writer.flush().await.map_err(io)?;
    let mut subscriptions: Vec<(String, String)> = Vec::new();
    loop {
        let line = wire::read_line(&mut reader, line_bytes).await?;
        let mut words = line.split_ascii_whitespace();
        let operation = words.next().unwrap_or("").to_ascii_uppercase();
        let fields: Vec<&str> = words.collect();
        let published = match (operation.as_str(), fields.len()) {
            ("CONNECT", _) => {
                let json = line.get(7..).unwrap_or("").trim();
                serde_json::from_str::<serde_json::Value>(json)
                    .map_err(|_| "invalid CONNECT".to_owned())?;
                None
            }
            ("PING", _) => {
                writer.write_all(b"PONG\r\n").await.map_err(io)?;
                None
            }
            ("PONG", _) => None,
            ("SUB", 2 | 3) => {
                subscriptions.push((fields[0].to_owned(), fields[fields.len() - 1].to_owned()));
                None
            }
            ("UNSUB", 1 | 2) => {
                subscriptions.retain(|(_, sid)| sid != fields[0]);
                None
            }
            ("PUB", 2 | 3) => {
                let bytes = wire::size(fields.last().copied(), max_payload)?;
                let body = wire::read_body(&mut reader, bytes).await?;
                Some((
                    fields[0],
                    fields.get(1).filter(|_| fields.len() == 3),
                    None,
                    body,
                ))
            }
            ("HPUB", 3 | 4) => {
                let total = wire::size(fields.last().copied(), max_payload)?;
                let split = wire::size(fields.get(fields.len() - 2).copied(), total)?;
                let mut headers = wire::read_body(&mut reader, total).await?;
                let payload = headers.split_off(split);
                Some((
                    fields[0],
                    fields.get(1).filter(|_| fields.len() == 4),
                    Some(headers),
                    payload,
                ))
            }
            _ => {
                let _ = writer
                    .write_all(b"-ERR 'Unknown Protocol Operation'\r\n")
                    .await;
                let _ = writer.flush().await;
                return Err("unknown protocol operation".into());
            }
        };
        if let Some((subject, reply, headers, payload)) = published {
            let answer = stream
                .lock()
                .await
                .publish(subject, headers.as_deref(), &payload)
                .await;
            let target = reply.and_then(|reply| {
                subscriptions
                    .iter()
                    .find(|(pattern, _)| wire::matches(pattern, reply))
                    .map(|(_, sid)| (*reply, sid))
            });
            if let Some((reply, sid)) = target {
                let frame = match answer {
                    Answer::Json(json) => {
                        let json = json.to_string();
                        format!("MSG {reply} {sid} {}\r\n{json}\r\n", json.len())
                    }
                    Answer::NoResponders => {
                        format!("HMSG {reply} {sid} 16 16\r\nNATS/1.0 503\r\n\r\n\r\n")
                    }
                };
                writer.write_all(frame.as_bytes()).await.map_err(io)?;
            }
        }
        writer.flush().await.map_err(io)?;
    }
}

/// Serve the NATS subset on a loopback listener until the task is dropped.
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
        return Err("The NATS simulator requires a loopback address".into());
    }
    let policy = policy()?;
    let max_payload = policy.simulator_max_payload.get();
    let info = format!(
        "INFO {}\r\n",
        serde_json::json!({
            "server_id": "kyubi-simulator",
            "server_name": "kyubi-simulator",
            "version": version,
            "proto": 1,
            "headers": true,
            "max_payload": max_payload,
            "jetstream": true,
        })
    );
    let stream = Arc::new(Mutex::new(Stream {
        name: policy.simulator_stream.clone(),
        subject: policy.simulator_subject.clone(),
        last: 0,
        ids: HashMap::new(),
        receipts,
        available,
        wait: Duration::from_millis(delivery()?.idle_ms.get()),
    }));
    loop {
        let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
        tokio::spawn(connection(
            socket,
            stream.clone(),
            info.clone(),
            policy.line_bytes.get(),
            max_payload,
        ));
    }
}
