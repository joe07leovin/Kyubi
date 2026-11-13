//! One plaintext NATS client connection: INFO, CONNECT with credentials taken only from
//! resolved references (none, username/password or token), a private reply inbox and
//! the first PONG. The server's announced version is returned before anything is sent,
//! so a package can report it and stop before login when the host would refuse it.
use crate::wire;
use kyubi_core::credentials::CredentialValues;
use tokio::{
    io::{AsyncWriteExt, BufReader, BufWriter},
    net::{
        TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    time::{Duration, timeout},
};

/// Fields of the server's INFO announcement the NATS packages rely on.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Info {
    /// Announced server release.
    pub version: String,
    /// Largest message (headers and payload) the server accepts.
    #[serde(default)]
    pub max_payload: u64,
    /// Message headers supported.
    #[serde(default)]
    pub headers: bool,
    /// JetStream enabled.
    #[serde(default)]
    pub jetstream: bool,
    /// The server accepts TLS clients only.
    #[serde(default)]
    pub tls_required: bool,
}

/// Bounds for one connection.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Longest accepted control line.
    pub line_bytes: usize,
    /// Largest accepted message payload.
    pub reply_bytes: usize,
    /// Header budget on top of the payload.
    pub header_bytes: usize,
    /// Connect, INFO and first PONG deadline; also the bound for one frame.
    pub timeout: Duration,
}

/// One frame received from the server.
pub enum Incoming {
    /// Keep-alive request; answer with `pong`.
    Ping,
    /// Keep-alive answer.
    Pong,
    /// `-ERR` with the server's text.
    Fault(String),
    /// `MSG` or `HMSG`.
    Message {
        /// Subject the message was published to.
        subject: String,
        /// Subscription id it was delivered for.
        sid: String,
        /// Reply subject, when the message carries one.
        reply: Option<String>,
        /// Header block (`HMSG` only), including the `NATS/1.0` line.
        headers: Option<Vec<u8>>,
        /// Exact message payload.
        payload: Vec<u8>,
    },
    /// `+OK`, `INFO` and other frames without meaning here.
    Other,
}

/// Why a connection could not be opened. Texts never contain credentials.
#[derive(Debug)]
pub enum ConnectError {
    /// Connect, INFO or the first PONG did not arrive in time.
    Timeout,
    /// The endpoint could not be reached.
    Unreachable(String),
    /// The peer is not a NATS server.
    NotNats(String),
    /// The server lacks something this client needs (TLS only, no headers, no JetStream).
    Unsupported(String),
    /// The server refused the login (`-ERR`), for example an authorization violation.
    Refused(String),
    /// The connection broke during the opening exchange.
    Broken(String),
}
impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => f.write_str("NATS connection timed out"),
            Self::Unreachable(text)
            | Self::NotNats(text)
            | Self::Unsupported(text)
            | Self::Refused(text)
            | Self::Broken(text) => f.write_str(text),
        }
    }
}
impl ConnectError {
    /// True when the server refused the credentials.
    pub fn is_authorization(&self) -> bool {
        matches!(self, Self::Refused(text) if text.to_ascii_lowercase().contains("authoriz"))
    }
}

/// Host-port without credentials, scheme or path.
pub fn valid_endpoint(endpoint: &str) -> bool {
    let Some((host, port)) = endpoint.rsplit_once(':') else {
        return false;
    };
    !host.is_empty()
        && port.parse::<u16>().is_ok_and(|port| port > 0)
        && !endpoint
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '@' | '/' | '\\'))
}
/// A JetStream stream name: no dots, wildcards, separators or whitespace.
pub fn valid_stream(stream: &str) -> bool {
    !stream
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '.' | '*' | '>' | '/' | '\\'))
}
/// A client name for CONNECT (setup data): 1 to 128 bytes without control characters.
pub fn valid_client_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control)
}

/// Login method with its resolved secrets.
pub enum Auth {
    /// No credentials.
    None,
    /// Username and password.
    Password {
        /// Resolved username.
        user: zeroize::Zeroizing<String>,
        /// Resolved password.
        pass: zeroize::Zeroizing<String>,
    },
    /// Token.
    Token(zeroize::Zeroizing<String>),
}
/// Why the login method and the resolved references do not fit together.
#[derive(Debug, PartialEq, Eq)]
pub enum AuthError {
    /// A reference the method needs did not resolve (field name).
    Unresolved(&'static str),
    /// Credentials were supplied that the method does not use.
    Unexpected,
}
impl Auth {
    /// The settings' references fit the method: password uses username and password,
    /// token uses token, none uses neither. `set` says whether a reference field is filled.
    pub fn consistent(method: &str, set: impl Fn(&str) -> bool) -> bool {
        match method {
            "none" => !set("username") && !set("password") && !set("token"),
            "password" => set("username") && set("password") && !set("token"),
            "token" => set("token") && !set("username") && !set("password"),
            _ => false,
        }
    }
    /// Login from the method and the host-resolved credential values.
    pub fn resolve(method: &str, credentials: &CredentialValues) -> Result<Self, AuthError> {
        let secret = |field: &'static str| {
            credentials
                .get(field)
                .map(|value| zeroize::Zeroizing::new(value.expose().to_owned()))
                .ok_or(AuthError::Unresolved(field))
        };
        let fields: &[&str] = match method {
            "password" => &["username", "password"],
            "token" => &["token"],
            _ => &[],
        };
        if credentials
            .keys()
            .any(|key| !fields.contains(&key.as_str()))
        {
            return Err(AuthError::Unexpected);
        }
        Ok(match method {
            "password" => Self::Password {
                user: secret("username")?,
                pass: secret("password")?,
            },
            "token" => Self::Token(secret("token")?),
            _ => Self::None,
        })
    }
}

/// A TCP connection that has read the server's INFO and sent nothing yet.
pub struct Greeting {
    /// The server's announcement.
    pub info: Info,
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
}

/// Connect and read INFO within `wait`.
pub async fn greet(
    endpoint: &str,
    line_bytes: usize,
    wait: Duration,
) -> Result<Greeting, ConnectError> {
    let socket = timeout(wait, TcpStream::connect(endpoint))
        .await
        .map_err(|_| ConnectError::Timeout)?
        .map_err(|e| {
            ConnectError::Unreachable(format!("Cannot reach NATS server {endpoint}: {e}"))
        })?;
    socket
        .set_nodelay(true)
        .map_err(|e| ConnectError::Broken(e.to_string()))?;
    let (reader, writer) = socket.into_split();
    let mut reader = BufReader::new(reader);
    let line = timeout(wait, wire::read_line(&mut reader, line_bytes))
        .await
        .map_err(|_| ConnectError::Timeout)?
        .map_err(ConnectError::Broken)?;
    let info: Info = line
        .strip_prefix("INFO ")
        .and_then(|json| serde_json::from_str(json).ok())
        .ok_or_else(|| {
            ConnectError::NotNats(format!("{endpoint} did not announce a NATS server"))
        })?;
    Ok(Greeting {
        info,
        reader,
        writer,
    })
}

impl Greeting {
    /// Check the announcement, log in, subscribe to a private inbox and wait for the first
    /// PONG. Needs plaintext, message headers and JetStream. `client` names this client
    /// in the server's connection list.
    pub async fn login(
        self,
        auth: &Auth,
        client: &str,
        limits: Limits,
    ) -> Result<Connection, ConnectError> {
        let version = &self.info.version;
        if self.info.tls_required {
            return Err(ConnectError::Unsupported(format!(
                "NATS server {version} requires TLS; this package speaks plaintext NATS only"
            )));
        }
        if !self.info.headers {
            return Err(ConnectError::Unsupported(format!(
                "NATS server {version} does not accept message headers"
            )));
        }
        if !self.info.jetstream {
            return Err(ConnectError::Unsupported(format!(
                "JetStream is not enabled on NATS server {version}"
            )));
        }
        let mut connect = serde_json::json!({
            "verbose": false,
            "pedantic": false,
            "tls_required": false,
            "headers": true,
            "no_responders": true,
            "protocol": 1,
            "name": client,
            "lang": "rust",
            "version": env!("CARGO_PKG_VERSION"),
        });
        match auth {
            Auth::Password { user, pass } => {
                connect["user"] = user.as_str().into();
                connect["pass"] = pass.as_str().into();
            }
            Auth::Token(token) => connect["auth_token"] = token.as_str().into(),
            Auth::None => {}
        }
        let inbox = format!("_INBOX.{}", inbox_token());
        let opening =
            zeroize::Zeroizing::new(format!("CONNECT {connect}\r\nSUB {inbox}.* 1\r\nPING\r\n"));
        if let Some(object) = connect.as_object_mut() {
            for field in ["user", "pass", "auth_token"] {
                if let Some(serde_json::Value::String(text)) = object.get_mut(field) {
                    zeroize::Zeroize::zeroize(text);
                }
            }
        }
        let mut connection = Connection {
            reader: self.reader,
            writer: BufWriter::new(self.writer),
            inbox,
            info: self.info,
            limits,
        };
        timeout(limits.timeout, async {
            connection
                .writer
                .write_all(opening.as_bytes())
                .await
                .map_err(|e| ConnectError::Broken(format!("NATS connection failed: {e}")))?;
            connection
                .writer
                .flush()
                .await
                .map_err(|e| ConnectError::Broken(format!("NATS connection failed: {e}")))?;
            loop {
                match connection.incoming().await.map_err(ConnectError::Broken)? {
                    Incoming::Pong => return Ok(()),
                    Incoming::Ping => connection.pong().await.map_err(ConnectError::Broken)?,
                    Incoming::Fault(text) => {
                        return Err(ConnectError::Refused(format!(
                            "NATS server refused the connection: {text}"
                        )));
                    }
                    Incoming::Message { .. } | Incoming::Other => {}
                }
            }
        })
        .await
        .map_err(|_| ConnectError::Timeout)??;
        Ok(connection)
    }
}

/// An open, logged-in connection with its private reply inbox `<inbox>.*` (sid 1).
pub struct Connection {
    /// Buffered server-to-client half.
    pub reader: BufReader<OwnedReadHalf>,
    /// Buffered client-to-server half; flush after writing.
    pub writer: BufWriter<OwnedWriteHalf>,
    /// Inbox prefix; replies arrive on `<inbox>.<n>`.
    pub inbox: String,
    /// The server's announcement.
    pub info: Info,
    /// Bounds of this connection.
    pub limits: Limits,
}
impl Connection {
    /// Read one frame. A partial frame is an error the caller must treat as a broken link.
    pub async fn incoming(&mut self) -> Result<Incoming, String> {
        let line = wire::read_line(&mut self.reader, self.limits.line_bytes).await?;
        let mut words = line.split_ascii_whitespace();
        let operation = words.next().unwrap_or("").to_ascii_uppercase();
        let fields: Vec<&str> = words.collect();
        // MSG <subject> <sid> [reply] <bytes>; HMSG <subject> <sid> [reply] <hdr> <total>.
        let reply = |with: usize| (fields.len() == with).then(|| fields[2].to_owned());
        Ok(match operation.as_str() {
            "PING" => Incoming::Ping,
            "PONG" => Incoming::Pong,
            "+OK" | "INFO" => Incoming::Other,
            "-ERR" => Incoming::Fault(
                line.get(4..)
                    .unwrap_or("")
                    .trim()
                    .trim_matches('\'')
                    .to_owned(),
            ),
            "MSG" if matches!(fields.len(), 3 | 4) => {
                let bytes = wire::size(fields.last().copied(), self.limits.reply_bytes)?;
                Incoming::Message {
                    subject: fields[0].to_owned(),
                    sid: fields[1].to_owned(),
                    reply: reply(4),
                    headers: None,
                    payload: wire::read_body(&mut self.reader, bytes).await?,
                }
            }
            "HMSG" if matches!(fields.len(), 4 | 5) => {
                let total = wire::size(
                    fields.last().copied(),
                    self.limits
                        .reply_bytes
                        .saturating_add(self.limits.header_bytes),
                )?;
                let split = wire::size(fields.get(fields.len() - 2).copied(), total)?;
                let mut body = wire::read_body(&mut self.reader, total).await?;
                let payload = body.split_off(split);
                Incoming::Message {
                    subject: fields[0].to_owned(),
                    sid: fields[1].to_owned(),
                    reply: reply(5),
                    headers: Some(body),
                    payload,
                }
            }
            _ => return Err("NATS server sent an unexpected protocol operation".into()),
        })
    }
    /// Answer a keep-alive PING (buffered; flush afterwards).
    pub async fn pong(&mut self) -> Result<(), String> {
        self.writer
            .write_all(b"PONG\r\n")
            .await
            .map_err(|e| format!("NATS connection failed: {e}"))
    }
    /// Index `n` of a reply subject `<inbox>.<n>`.
    pub fn reply_index(&self, subject: &str) -> Option<u64> {
        subject
            .strip_prefix(self.inbox.as_str())?
            .strip_prefix('.')?
            .parse()
            .ok()
    }
    /// Publish `payload` to `subject` with a reply subject on this connection's inbox.
    pub async fn request(
        &mut self,
        subject: &str,
        index: u64,
        payload: &[u8],
    ) -> Result<(), String> {
        let line = format!("PUB {subject} {}.{index} {}\r\n", self.inbox, payload.len());
        let written = async {
            self.writer.write_all(line.as_bytes()).await?;
            self.writer.write_all(payload).await?;
            self.writer.write_all(b"\r\n").await?;
            self.writer.flush().await
        }
        .await;
        written.map_err(|e| format!("NATS connection failed: {e}"))
    }
}

/// Random-enough private inbox token; no secret, only uniqueness per connection.
pub fn inbox_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    (0..2_u8)
        .map(|part| {
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            hasher.write_u8(part);
            hasher.write_u128(now);
            hasher.write_u32(std::process::id());
            format!("{:016x}", hasher.finish())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn endpoints_streams_and_methods_are_checked() {
        assert!(valid_endpoint("127.0.0.1:4222"));
        for endpoint in ["user:pass@host:4222", "nats://host:4222", "host", "host:0"] {
            assert!(!valid_endpoint(endpoint), "{endpoint}");
        }
        assert!(valid_stream("evidence"));
        assert!(!valid_stream("a.b"));
        let set = |filled: &'static [&'static str]| move |field: &str| filled.contains(&field);
        assert!(Auth::consistent("none", set(&[])));
        assert!(!Auth::consistent("none", set(&["token"])));
        assert!(Auth::consistent("password", set(&["username", "password"])));
        assert!(!Auth::consistent("password", set(&["username"])));
        assert!(Auth::consistent("token", set(&["token"])));
        let mut credentials = CredentialValues::new();
        assert!(matches!(
            Auth::resolve("none", &credentials),
            Ok(Auth::None)
        ));
        assert_eq!(
            Auth::resolve("token", &credentials).err(),
            Some(AuthError::Unresolved("token"))
        );
        credentials.insert(
            "token".into(),
            kyubi_core::credentials::SecretValue::new(
                "secret".into(),
                std::num::NonZeroUsize::MIN.saturating_add(16),
            )
            .unwrap(),
        );
        assert_eq!(
            Auth::resolve("none", &credentials).err(),
            Some(AuthError::Unexpected)
        );
        assert!(matches!(
            Auth::resolve("token", &credentials),
            Ok(Auth::Token(_))
        ));
    }
}
