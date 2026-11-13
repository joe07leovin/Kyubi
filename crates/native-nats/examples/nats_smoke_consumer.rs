//! Development-only independent JetStream reader for the Docker smoke case; never installed.
//! Creates the stream described in `[stream]` of smoke-broker.toml (name, subjects,
//! storage kind, replicas, client name), prints READY, then reads stored messages in
//! stream order through the JetStream API and writes one receipt line per stored envelope.
//! An optional JetStream domain addresses a stream in that domain (for example the hub
//! of a leaf node pair); empty or absent is the connected server's own JetStream.
use kyubi_nats_common::domain::Domain;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

type Failure = Box<dyn std::error::Error>;

/// The fixture stream, as smoke-broker.toml describes it.
#[derive(serde::Deserialize)]
struct Stream {
    name: String,
    subjects: Vec<String>,
    storage: String,
    replicas: u64,
    client_name: String,
}
#[derive(serde::Deserialize)]
struct Fixture {
    stream: Stream,
}
fn fixture() -> Result<Stream, Failure> {
    Ok(toml::from_str::<Fixture>(include_str!(
        "../../../connectors/native-nats/smoke-broker.toml"
    ))?
    .stream)
}

struct Client {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    next: u64,
}
impl Client {
    fn connect(address: &str, name: &str) -> Result<Self, Failure> {
        let socket = TcpStream::connect(address)?;
        socket.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut client = Self {
            reader: BufReader::new(socket.try_clone()?),
            writer: socket,
            next: 0,
        };
        let info = client.line()?;
        if !info.starts_with("INFO ") {
            return Err("not a NATS server".into());
        }
        let connect = serde_json::json!({
            "verbose": false,
            "pedantic": false,
            "headers": true,
            "no_responders": true,
            "protocol": 1,
            "name": name,
        });
        write!(
            client.writer,
            "CONNECT {connect}\r\nSUB _INBOX.kyubi-smoke.* 1\r\nPING\r\n"
        )?;
        while client.line()? != "PONG" {}
        Ok(client)
    }
    fn line(&mut self) -> Result<String, Failure> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err("NATS connection closed".into());
        }
        Ok(line.trim_end().to_owned())
    }
    /// One JetStream API request; returns the reply payload (empty for a status reply).
    fn request(&mut self, subject: &str, body: &str) -> Result<Vec<u8>, Failure> {
        self.next += 1;
        let reply = format!("_INBOX.kyubi-smoke.{}", self.next);
        write!(
            self.writer,
            "PUB {subject} {reply} {}\r\n{body}\r\n",
            body.len()
        )?;
        loop {
            let line = self.line()?;
            let fields: Vec<&str> = line.split_ascii_whitespace().collect();
            match fields.first().copied() {
                Some("PING") => self.writer.write_all(b"PONG\r\n")?,
                Some("-ERR") => return Err(line.into()),
                Some("MSG") | Some("HMSG") => {
                    let total: usize = fields.last().ok_or("bad frame")?.parse()?;
                    let headers: usize = if fields[0] == "HMSG" {
                        fields[fields.len() - 2].parse()?
                    } else {
                        0
                    };
                    let mut body = vec![0; total + 2];
                    self.reader.read_exact(&mut body)?;
                    if fields[1] == reply {
                        return Ok(body[headers..total].to_vec());
                    }
                }
                _ => {}
            }
        }
    }
}

fn base64(text: &str) -> Result<Vec<u8>, Failure> {
    let mut bits = 0_u32;
    let mut count = 0;
    let mut out = Vec::new();
    for byte in text.bytes().filter(|byte| *byte != b'=') {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("invalid base64".into()),
        };
        bits = ((bits << 6) | u32::from(value)) & 0xFFFF;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push(u8::try_from((bits >> count) & 0xFF)?);
        }
    }
    Ok(out)
}

fn main() -> Result<(), Failure> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (address, receipts, deadline, domain) = match args.as_slice() {
        [address, receipts, deadline] => (address, receipts, deadline, ""),
        [address, receipts, deadline, domain] => (address, receipts, deadline, domain.as_str()),
        _ => {
            return Err(
                "usage: nats_smoke_consumer <host:port> <receipts> <deadline-seconds> [domain]"
                    .into(),
            );
        }
    };
    let domain = Domain::parse(domain).ok_or("invalid JetStream domain")?;
    let deadline = Instant::now() + Duration::from_secs(deadline.parse()?);
    let stream = fixture()?;
    let config = serde_json::json!({
        "name": stream.name,
        "subjects": stream.subjects,
        "storage": stream.storage,
        "num_replicas": stream.replicas,
    })
    .to_string();
    // The container needs a moment before it accepts clients and JetStream answers.
    let mut client = loop {
        let attempt = Client::connect(address, &stream.client_name).and_then(|mut client| {
            let created = client.request(
                &domain.api(&format!("STREAM.CREATE.{}", stream.name)),
                &config,
            )?;
            let reply: serde_json::Value = serde_json::from_slice(&created)?;
            // 10058: the stream already exists with this name.
            if reply.get("error").is_some() && reply["error"]["err_code"] != 10058 {
                return Err(format!("stream create refused: {reply}").into());
            }
            Ok(client)
        });
        match attempt {
            Ok(client) => break client,
            Err(error) if Instant::now() > deadline => return Err(error),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    };
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(receipts)?;
    println!("READY");
    std::io::stdout().flush()?;
    let mut sequence = 1_u64;
    loop {
        let reply = client.request(
            &domain.api(&format!("STREAM.MSG.GET.{}", stream.name)),
            &format!("{{\"seq\":{sequence}}}"),
        )?;
        let reply: serde_json::Value = serde_json::from_slice(&reply)?;
        let Some(data) = reply["message"]["data"].as_str() else {
            // 10037: no message at this sequence yet.
            if reply["error"]["err_code"] != 10037 {
                return Err(format!("message read refused: {reply}").into());
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let evidence = base64(data)?;
        let envelope = kyubi_core::Envelope::decode(&evidence)?;
        writeln!(
            file,
            "{}",
            serde_json::json!({"sequence": envelope.id().get(), "evidence": evidence})
        )?;
        file.flush()?;
        sequence += 1;
    }
}
