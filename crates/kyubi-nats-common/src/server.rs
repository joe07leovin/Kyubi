//! Loopback NATS server subset for the package simulators: INFO, CONNECT, PING/PONG,
//! SUB/UNSUB and PUB/HPUB. What a publish means (a JetStream store, an API request,
//! a pull) belongs to the package's `Handler`; this loop only frames and routes.
use crate::wire;
use std::sync::Arc;
use tokio::{
    io::{AsyncWriteExt, BufReader, BufWriter},
    net::{TcpListener, TcpStream},
};

/// One message a client published.
pub struct Published {
    /// Target subject.
    pub subject: String,
    /// Reply subject, when given.
    pub reply: Option<String>,
    /// Header block (`HPUB` only), including the `NATS/1.0` line.
    pub headers: Option<Vec<u8>>,
    /// Exact payload.
    pub payload: Vec<u8>,
}

/// One message the server sends back to the publishing connection.
pub struct Outgoing {
    /// Subject matched against the connection's subscriptions to pick the sid.
    pub route: String,
    /// Subject written in the frame (JetStream deliveries keep the stored subject).
    pub subject: String,
    /// Reply subject written in the frame.
    pub reply: Option<String>,
    /// Header block, including the `NATS/1.0` line and the closing blank line.
    pub headers: Option<Vec<u8>>,
    /// Exact payload.
    pub payload: Vec<u8>,
}
impl Outgoing {
    /// A JSON answer on `reply`.
    pub fn json(reply: &str, value: &serde_json::Value) -> Self {
        Self {
            route: reply.into(),
            subject: reply.into(),
            reply: None,
            headers: None,
            payload: value.to_string().into_bytes(),
        }
    }
    /// A status-only answer on `reply`, such as `503` (no responders) or `408 Request Timeout`.
    pub fn status(reply: &str, code: u16, description: &str) -> Self {
        let line = if description.is_empty() {
            format!("NATS/1.0 {code}\r\n\r\n")
        } else {
            format!("NATS/1.0 {code} {description}\r\n\r\n")
        };
        Self {
            route: reply.into(),
            subject: reply.into(),
            reply: None,
            headers: Some(line.into_bytes()),
            payload: Vec::new(),
        }
    }
}

/// Package-specific meaning of a publish.
#[async_trait::async_trait]
pub trait Handler: Send + Sync + 'static {
    /// Handle one publish and return the messages to send back, in order. The loop
    /// writes only those whose `route` matches a subscription of this connection.
    async fn publish(&self, message: Published) -> Vec<Outgoing>;
}

/// The INFO line a simulator announces: `version`, headers and JetStream enabled.
pub fn info(version: &str, max_payload: usize) -> String {
    format!(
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
    )
}

/// Serve the subset on a loopback listener until the task is dropped.
pub async fn serve(
    listener: TcpListener,
    info: String,
    handler: Arc<dyn Handler>,
    line_bytes: usize,
    max_payload: usize,
) -> Result<(), String> {
    if !listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .ip()
        .is_loopback()
    {
        return Err("The NATS simulator requires a loopback address".into());
    }
    loop {
        let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
        tokio::spawn(connection(
            socket,
            handler.clone(),
            info.clone(),
            line_bytes,
            max_payload,
        ));
    }
}

async fn connection(
    socket: TcpStream,
    handler: Arc<dyn Handler>,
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
                Some(Published {
                    subject: fields[0].to_owned(),
                    reply: (fields.len() == 3).then(|| fields[1].to_owned()),
                    headers: None,
                    payload: body,
                })
            }
            ("HPUB", 3 | 4) => {
                let total = wire::size(fields.last().copied(), max_payload)?;
                let split = wire::size(fields.get(fields.len() - 2).copied(), total)?;
                let mut headers = wire::read_body(&mut reader, total).await?;
                let payload = headers.split_off(split);
                Some(Published {
                    subject: fields[0].to_owned(),
                    reply: (fields.len() == 4).then(|| fields[1].to_owned()),
                    headers: Some(headers),
                    payload,
                })
            }
            _ => {
                let _ = writer
                    .write_all(b"-ERR 'Unknown Protocol Operation'\r\n")
                    .await;
                let _ = writer.flush().await;
                return Err("unknown protocol operation".into());
            }
        };
        if let Some(published) = published {
            for answer in handler.publish(published).await {
                let Some(sid) = subscriptions
                    .iter()
                    .find(|(pattern, _)| wire::matches(pattern, &answer.route))
                    .map(|(_, sid)| sid)
                else {
                    continue;
                };
                let reply = answer
                    .reply
                    .as_deref()
                    .map(|reply| format!(" {reply}"))
                    .unwrap_or_default();
                let head = match &answer.headers {
                    Some(headers) => format!(
                        "HMSG {} {sid}{reply} {} {}\r\n",
                        answer.subject,
                        headers.len(),
                        headers.len() + answer.payload.len()
                    ),
                    None => format!(
                        "MSG {} {sid}{reply} {}\r\n",
                        answer.subject,
                        answer.payload.len()
                    ),
                };
                writer.write_all(head.as_bytes()).await.map_err(io)?;
                if let Some(headers) = &answer.headers {
                    writer.write_all(headers).await.map_err(io)?;
                }
                writer.write_all(&answer.payload).await.map_err(io)?;
                writer.write_all(b"\r\n").await.map_err(io)?;
            }
        }
        writer.flush().await.map_err(io)?;
    }
}
