//! Development-only independent reader for the Docker smoke case; never installed.
//! Waits until the server answers, prints READY, then polls `find` sorted by the sequence field and
//! writes one receipt line per stored document, in sequence order, from the stored
//! evidence bytes. It reads what the server returns to any client; it never sees the
//! package's insert replies. It reuses the package's public BSON and framing modules.
use kyubi_sink_layout::Field;
use native_mongodb::{
    bson::{Document, Value},
    wire,
};
use std::{
    io::Write,
    net::TcpStream,
    time::{Duration, Instant},
};

type Failure = Box<dyn std::error::Error>;
const DEPTH: usize = 32;
const REPLY_BYTES: usize = 48_000_000;

struct Client {
    socket: TcpStream,
    next: i32,
}
impl Client {
    fn connect(address: &str) -> Result<Self, Failure> {
        let socket = TcpStream::connect(address)?;
        socket.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut client = Self { socket, next: 0 };
        client.next += 1;
        let hello = Document::new().with("isMaster", 1_i32);
        client
            .socket
            .write_all(&wire::query(client.next, "admin.$cmd", &hello)?)?;
        match wire::read_blocking(&mut client.socket, REPLY_BYTES, DEPTH)?.body {
            wire::Body::Reply(reply, false) if wire::failure(&reply).is_none() => {}
            _ => return Err("not a MongoDB server".into()),
        }
        let ping = client.command(&Document::new().with("ping", 1_i32).with("$db", "admin"))?;
        if let Some(cause) = wire::failure(&ping) {
            return Err(cause.into());
        }
        Ok(client)
    }
    fn command(&mut self, command: &Document) -> Result<Document, Failure> {
        self.next += 1;
        self.socket.write_all(&wire::msg(self.next, 0, command)?)?;
        let reply = wire::read_blocking(&mut self.socket, REPLY_BYTES, DEPTH)?;
        match reply.body {
            wire::Body::Msg(document) if reply.response_to == self.next => Ok(document),
            _ => Err("unexpected MongoDB reply".into()),
        }
    }
}

fn main() -> Result<(), Failure> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [address, receipts, deadline, database, collection] = args.as_slice() else {
        return Err("usage: mongodb_smoke_consumer <host:port> <receipts> <deadline-seconds> <database> <collection>".into());
    };
    let deadline = Instant::now() + Duration::from_secs(deadline.parse()?);
    // The package writes the shipped layout unless setup selects another one.
    let layout = native_mongodb::layout("")?;
    let seq_field = layout
        .name(Field::Sequence)
        .ok_or("layout has no sequence")?;
    let evidence_field = layout
        .name(Field::Evidence)
        .ok_or("layout has no evidence")?;
    // The container needs a moment before it accepts clients.
    let mut client = loop {
        match Client::connect(address) {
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
    // Receipts only advance through consecutive sequences, so a later document that
    // became visible before an earlier one is never reported out of order.
    let mut next = 1_i64;
    loop {
        let reply = client.command(
            &Document::new()
                .with("find", collection.as_str())
                .with(
                    "filter",
                    Document::new().with(seq_field, Document::new().with("$gte", next)),
                )
                .with("sort", Document::new().with(seq_field, 1_i32))
                .with("limit", 1000_i32)
                .with("batchSize", 1000_i32)
                .with("singleBatch", true)
                .with("$db", database.as_str()),
        )?;
        if let Some(cause) = wire::failure(&reply) {
            return Err(format!("find refused: {cause}").into());
        }
        let batch = reply
            .doc("cursor")
            .and_then(|cursor| cursor.array("firstBatch"))
            .unwrap_or_default();
        let before = next;
        for item in batch {
            let Value::Document(document) = item else {
                return Err("find returned a non-document".into());
            };
            let seq = document.int(seq_field).ok_or("document has no sequence")?;
            if seq < next {
                continue;
            }
            if seq > next {
                break;
            }
            let evidence = document
                .binary(evidence_field)
                .ok_or("document has no evidence")?;
            let envelope = kyubi_core::Envelope::decode(evidence)?;
            if i64::try_from(envelope.id().get())? != seq {
                return Err(format!("document seq {seq} holds another record").into());
            }
            writeln!(
                file,
                "{}",
                serde_json::json!({"sequence": envelope.id().get(), "evidence": evidence})
            )?;
            file.flush()?;
            next += 1;
        }
        if next == before {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
