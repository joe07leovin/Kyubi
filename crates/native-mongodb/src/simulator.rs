//! Loopback mongod subset: the OP_QUERY handshake, then OP_MSG `hello`, `buildInfo`,
//! `ping`, SCRAM-SHA-256 `saslStart`/`saslContinue` for one fixture user, ordered
//! `insert` (duplicate `_id` answers write error 11000) and `find` by `_id`.
//! Insert replies are withheld while `available` is false; a receipt line is written and
//! synced for each newly stored document before the reply is sent.
use crate::{
    bson::{Document, Value},
    delivery, policy, scram, wire,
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
use tokio::{
    io::{AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::Mutex,
    time::Duration,
};

struct Store {
    documents: HashMap<(String, String), Document>,
    receipts: PathBuf,
}
struct Shared {
    store: Mutex<Store>,
    available: Arc<AtomicBool>,
    wait: Duration,
    version: String,
    wire_version: i32,
    max_bson: i32,
    max_message: i32,
    max_batch: i32,
    username: String,
    verifier: scram::Verifier,
    depth: usize,
    /// Field holding the sealed bytes, from the shipped layout.
    evidence: String,
}

fn refused(code: i32, name: &str, message: &str) -> Document {
    Document::new()
        .with("ok", 0.0)
        .with("errmsg", message)
        .with("code", code)
        .with("codeName", name)
}
fn ok(document: Document) -> Document {
    document.with("ok", 1.0)
}

impl Shared {
    fn hello(&self) -> Document {
        ok(Document::new()
            .with("helloOk", true)
            .with("ismaster", true)
            .with(
                "topologyVersion",
                Document::new()
                    .with("processId", Value::ObjectId([7; 12]))
                    .with("counter", 0_i64),
            )
            .with("maxBsonObjectSize", self.max_bson)
            .with("maxMessageSizeBytes", self.max_message)
            .with("maxWriteBatchSize", self.max_batch)
            .with("localTime", Value::DateTime(0))
            .with("minWireVersion", 0_i32)
            .with("maxWireVersion", self.wire_version)
            .with("readOnly", false))
    }
    fn build_info(&self) -> Document {
        ok(Document::new()
            .with("version", self.version.as_str())
            .with("gitVersion", "kyubi-simulator"))
    }
    async fn insert(&self, command: &Document) -> Document {
        let (Some(collection), Some(database), Some(documents)) = (
            command.str("insert"),
            command.str("$db"),
            command.array("documents"),
        ) else {
            return refused(
                9,
                "FailedToParse",
                "insert needs a collection, $db and documents",
            );
        };
        if command.bool("ordered") == Some(false) {
            return refused(
                2,
                "BadValue",
                "the simulator implements ordered inserts only",
            );
        }
        // Withhold the confirmation while the fixture says the server is unavailable.
        while !self.available.load(Ordering::Acquire) {
            tokio::time::sleep(self.wait).await;
        }
        let namespace = format!("{database}.{collection}");
        let mut store = self.store.lock().await;
        let mut stored = 0_i32;
        for (index, document) in documents.iter().enumerate() {
            let index = i32::try_from(index).unwrap_or(i32::MAX);
            let fail = |code: i32, message: String| {
                Document::new()
                    .with("index", index)
                    .with("code", code)
                    .with("errmsg", message)
            };
            let Value::Document(document) = document else {
                return ok(Document::new().with("n", stored).with(
                    "writeErrors",
                    vec![Value::Document(fail(2, "document is not an object".into()))],
                ));
            };
            let Some(Value::String(id)) = document.get("_id") else {
                return ok(Document::new().with("n", stored).with(
                    "writeErrors",
                    vec![Value::Document(fail(
                        2,
                        "the simulator needs a string _id".into(),
                    ))],
                ));
            };
            let key = (namespace.clone(), id.clone());
            if store.documents.contains_key(&key) {
                let message = format!(
                    "E11000 duplicate key error collection: {namespace} index: _id_ dup key: {{ _id: \"{id}\" }}"
                );
                return ok(Document::new()
                    .with("n", stored)
                    .with("writeErrors", vec![Value::Document(fail(11000, message))]));
            }
            let Some(envelope) = document
                .binary(&self.evidence)
                .and_then(|bytes| kyubi_core::Envelope::decode(bytes).ok())
            else {
                return ok(Document::new().with("n", stored).with(
                    "writeErrors",
                    vec![Value::Document(fail(
                        2,
                        "evidence is not a sealed envelope".into(),
                    ))],
                ));
            };
            // Fixture-only durable receipt; a socket send alone is never confirmation.
            let line = serde_json::json!({
                "sequence": envelope.id().get(),
                "evidence": document.binary(&self.evidence).unwrap_or_default(),
            });
            let written = (|| -> std::io::Result<()> {
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&store.receipts)?;
                writeln!(file, "{line}")?;
                file.sync_all()
            })();
            if written.is_err() {
                return ok(Document::new().with("n", stored).with(
                    "writeErrors",
                    vec![Value::Document(fail(1, "simulator storage failed".into()))],
                ));
            }
            store.documents.insert(key, document.clone());
            stored += 1;
        }
        ok(Document::new().with("n", stored))
    }
    async fn find(&self, command: &Document) -> Document {
        let (Some(collection), Some(database), Some(Value::String(id))) = (
            command.str("find"),
            command.str("$db"),
            command.doc("filter").and_then(|filter| filter.get("_id")),
        ) else {
            return refused(2, "BadValue", "the simulator finds by string _id only");
        };
        let namespace = format!("{database}.{collection}");
        let found: Vec<Value> = self
            .store
            .lock()
            .await
            .documents
            .get(&(namespace.clone(), id.clone()))
            .cloned()
            .map(Value::Document)
            .into_iter()
            .collect();
        ok(Document::new().with(
            "cursor",
            Document::new()
                .with("firstBatch", found)
                .with("id", 0_i64)
                .with("ns", namespace),
        ))
    }
}

/// Per-connection SCRAM state.
#[derive(Default)]
struct Login {
    pending: Option<scram::Server>,
    authenticated: bool,
    skip_empty: bool,
}
impl Login {
    fn start(&mut self, shared: &Shared, command: &Document) -> Document {
        let failed = refused(18, "AuthenticationFailed", "Authentication failed.");
        if command.str("mechanism") != Some("SCRAM-SHA-256") {
            return refused(
                334,
                "MechanismUnavailable",
                "Received authentication for mechanism which is not enabled",
            );
        }
        let Some(first) = command
            .binary("payload")
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
        else {
            return failed;
        };
        let nonce = {
            use rand::RngCore;
            let mut random = [0_u8; 18];
            rand::rngs::OsRng.fill_bytes(&mut random);
            scram::base64(&random)
        };
        match scram::Server::start(first, &shared.verifier, &nonce) {
            Ok((name, server, challenge)) if name == shared.username => {
                self.pending = Some(server);
                self.authenticated = false;
                self.skip_empty = command
                    .doc("options")
                    .and_then(|options| options.bool("skipEmptyExchange"))
                    == Some(true);
                ok(Document::new()
                    .with("conversationId", 1_i32)
                    .with("done", false)
                    .with("payload", Value::Binary(0, challenge.into_bytes())))
            }
            _ => failed,
        }
    }
    fn next(&mut self, shared: &Shared, command: &Document) -> Document {
        let payload = command.binary("payload").unwrap_or_default();
        if self.authenticated && payload.is_empty() {
            return ok(Document::new()
                .with("conversationId", 1_i32)
                .with("done", true)
                .with("payload", Value::Binary(0, Vec::new())));
        }
        let verdict = self
            .pending
            .take()
            .zip(std::str::from_utf8(payload).ok())
            .map(|(server, last)| server.finish(last, &shared.verifier));
        match verdict {
            Some(Ok(signature)) => {
                self.authenticated = true;
                // Without skipEmptyExchange a real server asks for one more empty step.
                let done = self.skip_empty;
                ok(Document::new()
                    .with("conversationId", 1_i32)
                    .with("done", done)
                    .with("payload", Value::Binary(0, signature.into_bytes())))
            }
            _ => refused(18, "AuthenticationFailed", "Authentication failed."),
        }
    }
}

async fn connection(socket: TcpStream, shared: Arc<Shared>) -> Result<(), String> {
    let (reader, mut writer) = socket.into_split();
    let mut reader = BufReader::new(reader);
    let limit = usize::try_from(shared.max_message).map_err(|e| e.to_string())?;
    let mut login = Login::default();
    let mut next_id = 0_i32;
    loop {
        let message = wire::read(&mut reader, limit, shared.depth).await?;
        next_id = next_id.wrapping_add(1);
        let reply = match message.body {
            wire::Body::Query(collection, command) => {
                let answer = match command.first_key() {
                    Some("isMaster" | "ismaster" | "hello") if collection == "admin.$cmd" => {
                        shared.hello()
                    }
                    // Servers from 5.1 accept only the handshake over OP_QUERY.
                    Some("buildInfo" | "buildinfo") if shared.wire_version < 6 => {
                        shared.build_info()
                    }
                    _ => refused(
                        352,
                        "UnsupportedOpQueryCommand",
                        "Unsupported OP_QUERY command",
                    ),
                };
                wire::reply(next_id, message.request_id, &answer)?
            }
            wire::Body::Msg(command) if shared.wire_version >= 6 => {
                let answer = match command.first_key().unwrap_or_default() {
                    "hello" | "isMaster" | "ismaster" => shared.hello(),
                    "buildInfo" | "buildinfo" => shared.build_info(),
                    "ping" => ok(Document::new()),
                    "saslStart" => login.start(&shared, &command),
                    "saslContinue" => login.next(&shared, &command),
                    "insert" => shared.insert(&command).await,
                    "find" => shared.find(&command).await,
                    other => refused(
                        59,
                        "CommandNotFound",
                        &format!("no such command: '{other}'"),
                    ),
                };
                wire::msg(next_id, message.request_id, &answer)?
            }
            // A server without OP_MSG drops the connection, as a 3.4 mongod does.
            _ => return Err("unsupported message".into()),
        };
        writer.write_all(&reply).await.map_err(|e| e.to_string())?;
        writer.flush().await.map_err(|e| e.to_string())?;
    }
}

/// Wire version a server of `version` announces: 6 (OP_MSG) from 3.6, else 5.
fn wire_version(version: &str) -> i32 {
    let mut parts = version
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0));
    let release = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    if release >= (3, 6) { 21 } else { 5 }
}

/// Serve the MongoDB subset on a loopback listener until the task is dropped.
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
        return Err("The MongoDB simulator requires a loopback address".into());
    }
    let policy = policy()?;
    let number = |value: usize| i32::try_from(value).map_err(|e| e.to_string());
    let salt = {
        use rand::RngCore;
        let mut salt = vec![0_u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut salt);
        salt
    };
    let shared = Arc::new(Shared {
        store: Mutex::new(Store {
            documents: HashMap::new(),
            receipts,
        }),
        available,
        wait: Duration::from_millis(delivery()?.idle_ms.get()),
        wire_version: wire_version(&version),
        version,
        max_bson: number(policy.simulator_max_bson_bytes.get())?,
        max_message: number(policy.simulator_max_message_bytes.get())?,
        max_batch: number(policy.simulator_max_write_batch.get())?,
        verifier: scram::Verifier::new(
            &policy.simulator_password,
            salt,
            policy.simulator_iterations,
        ),
        username: policy.simulator_username,
        depth: policy.bson_depth.get(),
        evidence: crate::layout("")?
            .name(kyubi_sink_layout::Field::Evidence)
            .ok_or("shipped layout has no evidence")?
            .to_owned(),
    });
    loop {
        let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
        tokio::spawn(connection(socket, shared.clone()));
    }
}
