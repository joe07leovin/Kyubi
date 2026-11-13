//! Loopback OTLP/HTTP receiver subset: HTTP/1.1 with Content-Length bodies, POST
//! /v1/logs in the JSON encoding. Each log record is checked to be a sealed envelope of
//! the sequence it names, then one receipt line is written and synced before the 2xx
//! reply. Replies are withheld while `available` is false; `answer` lets tests make the
//! receiver busy, refuse, or reject part of a request.
use crate::{delivery, otlp, policy};
use std::{
    io::Write,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::Mutex,
    time::Duration,
};

/// How the simulated receiver answers the next export requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Answer {
    /// Store every record and reply 200 `{}`.
    Store = 0,
    /// Store nothing and reply 503 with Retry-After.
    Busy = 1,
    /// Store nothing and reply 400 with a status message.
    Refuse = 2,
    /// Store all but the last record and reply 200 with partialSuccess rejecting it.
    Partial = 3,
}

/// Switches shared with the running simulator.
#[derive(Debug)]
pub struct Control {
    /// Replies are withheld while this is false.
    pub available: AtomicBool,
    answer: AtomicU8,
}
impl Default for Control {
    fn default() -> Self {
        Self {
            available: AtomicBool::new(true),
            answer: AtomicU8::new(Answer::Store as u8),
        }
    }
}
impl Control {
    /// Change how the next requests are answered.
    pub fn answer(&self, answer: Answer) {
        self.answer.store(answer as u8, Ordering::Release);
    }
    fn current(&self) -> Answer {
        match self.answer.load(Ordering::Acquire) {
            1 => Answer::Busy,
            2 => Answer::Refuse,
            3 => Answer::Partial,
            _ => Answer::Store,
        }
    }
}

struct Receiver {
    receipts: PathBuf,
    control: Arc<Control>,
    wait: Duration,
}
struct Reply {
    status: u16,
    reason: &'static str,
    headers: &'static str,
    body: String,
}
fn reply(status: u16, reason: &'static str, body: serde_json::Value) -> Reply {
    Reply {
        status,
        reason,
        headers: "",
        body: body.to_string(),
    }
}
fn refusal(status: u16, reason: &'static str, message: &str) -> Reply {
    // google.rpc.Status, as OTLP/HTTP error replies carry it.
    reply(
        status,
        reason,
        serde_json::json!({"code": 3, "message": message}),
    )
}
impl Receiver {
    fn store(&self, records: &[(u64, Vec<u8>)]) -> std::io::Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.receipts)?;
        for (sequence, evidence) in records {
            let line = serde_json::json!({"sequence": sequence, "evidence": evidence});
            writeln!(file, "{line}")?;
        }
        file.sync_all()
    }
    async fn export(&self, body: &[u8]) -> Reply {
        // The fixture reads the shipped attribute names.
        let shipped = otlp::layout("");
        let Some(sequence) = shipped
            .as_ref()
            .ok()
            .and_then(|layout| layout.name(kyubi_sink_layout::Field::Sequence))
        else {
            return refusal(500, "Internal Server Error", "shipped layout unreadable");
        };
        let records = match otlp::records(body, sequence) {
            Ok(records) => records,
            Err(cause) => return refusal(400, "Bad Request", &cause),
        };
        for (sequence, bytes) in &records {
            match kyubi_core::Envelope::decode(bytes) {
                Ok(envelope) if envelope.id().get() == *sequence => {}
                _ => {
                    return refusal(
                        400,
                        "Bad Request",
                        "log record body is not that sealed envelope",
                    );
                }
            }
        }
        while !self.control.available.load(Ordering::Acquire) {
            tokio::time::sleep(self.wait).await;
        }
        let (stored, rejected) = match self.control.current() {
            Answer::Busy => {
                return Reply {
                    headers: "Retry-After: 1\r\n",
                    ..refusal(503, "Service Unavailable", "receiver is busy")
                };
            }
            Answer::Refuse => return refusal(400, "Bad Request", "receiver refused the export"),
            Answer::Store => (records.as_slice(), 0),
            Answer::Partial => {
                let keep = records.len().saturating_sub(1);
                (&records[..keep], records.len() - keep)
            }
        };
        // Fixture-only durable receipt; a socket send alone is never confirmation.
        if self.store(stored).is_err() {
            return refusal(503, "Service Unavailable", "simulator storage failed");
        }
        if rejected == 0 {
            reply(200, "OK", serde_json::json!({}))
        } else {
            reply(
                200,
                "OK",
                serde_json::json!({"partialSuccess": {
                    "rejectedLogRecords": rejected.to_string(),
                    "errorMessage": "simulated rejection of the last record",
                }}),
            )
        }
    }
}

struct Request {
    method: String,
    path: String,
    content_type: String,
    close: bool,
    body: Vec<u8>,
}

/// Read one request; `None` when the client closed the connection between requests.
async fn request(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    header_bytes: usize,
    body_bytes: usize,
) -> Result<Option<Request>, String> {
    let mut lines = Vec::new();
    let mut used = 0_usize;
    loop {
        let mut line = Vec::new();
        let limit = u64::try_from(header_bytes - used).unwrap_or(0);
        let read = (&mut *reader)
            .take(limit)
            .read_until(b'\n', &mut line)
            .await
            .map_err(|e| e.to_string())?;
        if read == 0 && lines.is_empty() {
            return Ok(None);
        }
        if !line.ends_with(b"\n") {
            return Err("request headers too long or cut off".into());
        }
        used += read;
        let line = String::from_utf8(line).map_err(|_| "request header is not text")?;
        let line = line.trim_end_matches(['\r', '\n']).to_owned();
        if line.is_empty() {
            break;
        }
        lines.push(line);
    }
    let mut start = lines.first().ok_or("empty request")?.split(' ');
    let method = start.next().unwrap_or("").to_owned();
    let path = start.next().unwrap_or("").to_owned();
    let mut length = None;
    let mut content_type = String::new();
    let mut close = false;
    for line in &lines[1..] {
        let (name, value) = line.split_once(':').ok_or("malformed request header")?;
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => {
                length = Some(
                    value
                        .parse::<usize>()
                        .map_err(|_| "invalid content-length")?,
                );
            }
            "transfer-encoding" => return Err("chunked request bodies are not supported".into()),
            "content-type" => content_type = value.to_ascii_lowercase(),
            "connection" => close = value.eq_ignore_ascii_case("close"),
            _ => {}
        }
    }
    let length = length.unwrap_or(0);
    if length > body_bytes {
        return Err("request body too large".into());
    }
    let mut body = vec![0; length];
    reader
        .read_exact(&mut body)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some(Request {
        method,
        path,
        content_type,
        close,
        body,
    }))
}

async fn connection(
    socket: TcpStream,
    receiver: Arc<Mutex<Receiver>>,
    header_bytes: usize,
    body_bytes: usize,
) -> Result<(), String> {
    let (reader, mut writer) = socket.into_split();
    let mut reader = BufReader::new(reader);
    while let Some(request) = request(&mut reader, header_bytes, body_bytes).await? {
        let answer = if request.path != format!("/{}", otlp::LOGS_PATH) {
            refusal(404, "Not Found", "no such signal")
        } else if request.method != "POST" {
            refusal(405, "Method Not Allowed", "export requests are POST")
        } else if request.content_type.split(';').next() != Some("application/json") {
            refusal(
                415,
                "Unsupported Media Type",
                "this receiver reads JSON only",
            )
        } else {
            receiver.lock().await.export(&request.body).await
        };
        let head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{}\r\n",
            answer.status,
            answer.reason,
            answer.body.len(),
            answer.headers
        );
        writer
            .write_all(head.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        writer
            .write_all(answer.body.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        writer.flush().await.map_err(|e| e.to_string())?;
        if request.close {
            break;
        }
    }
    Ok(())
}

/// Serve the OTLP/HTTP logs subset on a loopback listener until the task is dropped.
pub async fn simulate(
    listener: TcpListener,
    receipts: PathBuf,
    control: Arc<Control>,
) -> Result<(), String> {
    if !listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .ip()
        .is_loopback()
    {
        return Err("The OTLP simulator requires a loopback address".into());
    }
    let policy = policy()?;
    let receiver = Arc::new(Mutex::new(Receiver {
        receipts,
        control,
        wait: Duration::from_millis(delivery()?.idle_ms.get()),
    }));
    loop {
        let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
        tokio::spawn(connection(
            socket,
            receiver.clone(),
            policy.header_bytes.get(),
            policy.body_bytes.get(),
        ));
    }
}
