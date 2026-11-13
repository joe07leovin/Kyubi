//! Client side shared by the RabbitMQ packages: settings checks, the AMQP
//! 0-9-1 handshake with SASL PLAIN or ANONYMOUS login, channel 1, heartbeats
//! and an orderly close. Error text never contains a credential value.
use crate::amqp::{self, Close, Method, Value, Wire};
use kyubi_core::credentials::CredentialValues;
use std::time::Duration;
use tokio::net::TcpStream;

/// The one channel both packages use.
pub const CHANNEL: u16 = 1;

/// How a package logs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    /// SASL PLAIN with username and password references.
    Password,
    /// SASL ANONYMOUS (RabbitMQ 4.0+ when enabled), no references.
    Anonymous,
}
impl Login {
    /// Credential fields this login needs, in sorted order.
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Login::Password => &["password", "username"],
            Login::Anonymous => &[],
        }
    }
}

/// Check a broker address: host:port, no credentials, path or spaces.
pub fn check_endpoint(endpoint: &str) -> Result<(), String> {
    let port = endpoint
        .rsplit_once(':')
        .filter(|(host, _)| !host.is_empty())
        .and_then(|(_, port)| port.parse::<u16>().ok())
        .filter(|port| *port != 0);
    if port.is_none()
        || endpoint.contains(['@', '/', '\\'])
        || endpoint.chars().any(char::is_whitespace)
    {
        return Err("Broker address must be host:port without credentials or a path".into());
    }
    Ok(())
}
/// Check an AMQP short-string setting such as a virtual host or queue name.
pub fn check_name(label: &str, value: &str) -> Result<(), String> {
    if value.len() > 255 || value.chars().any(char::is_control) {
        return Err(format!("{label} must be at most 255 bytes of text"));
    }
    Ok(())
}
/// The login choice with its reference settings.
pub fn login(choice: &str, username: &str, password: &str) -> Result<Login, String> {
    match choice {
        "password" => {
            if username.is_empty() || password.is_empty() {
                return Err("Password login needs username and password references".into());
            }
            Ok(Login::Password)
        }
        "anonymous" => {
            if !username.is_empty() || !password.is_empty() {
                return Err("Anonymous login takes no username or password references".into());
            }
            Ok(Login::Anonymous)
        }
        _ => Err("Unknown login choice".into()),
    }
}

/// What kind of failure ended a connection attempt or a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The broker could not be reached.
    Unreachable,
    /// The broker refused this identity or login mechanism.
    Authentication,
    /// A setting needs correction (unknown virtual host, missing queue or exchange).
    Configuration,
    /// The connection broke or the broker spoke outside the supported subset.
    Lost,
}
/// A failure with its kind and a credential-free description.
#[derive(Debug, Clone)]
pub struct Failure {
    /// Failure kind.
    pub kind: Kind,
    /// Description; never contains a credential value.
    pub text: String,
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}
impl From<String> for Failure {
    fn from(text: String) -> Self {
        Self {
            kind: Kind::Lost,
            text,
        }
    }
}
fn fail(kind: Kind, text: impl Into<String>) -> Failure {
    Failure {
        kind,
        text: text.into(),
    }
}

/// Description of a broker close.
pub fn closed(scope: &str, close: &Close) -> String {
    format!("RabbitMQ closed the {scope}: {close}")
}
fn close_kind(code: u16) -> Kind {
    match code {
        403 => Kind::Authentication,
        404 | 405 | 406 | 530 | 540 => Kind::Configuration,
        _ => Kind::Lost,
    }
}

/// Wait for one reply on `channel`, failing on a server close.
pub async fn expect(
    wire: &mut Wire,
    channel: u16,
    wanted: impl Fn(&Method) -> bool,
) -> Result<Method, Failure> {
    loop {
        let frame = wire.next_significant().await?;
        let method = amqp::method_of(&frame)?;
        if let Some(failure) = refusal(wire, frame.channel, &method).await {
            return Err(failure);
        }
        match &method {
            Method::ConnectionBlocked(_) | Method::ConnectionUnblocked => continue,
            _ if frame.channel == channel && wanted(&method) => return Ok(method),
            other => return Err(format!("unexpected AMQP reply {other:?}").into()),
        }
    }
}
/// A server close of the connection or a channel, answered with close-ok.
pub async fn refusal(wire: &mut Wire, channel: u16, method: &Method) -> Option<Failure> {
    match method {
        Method::ConnectionClose(close) => {
            let _ = wire.send_method(0, &Method::ConnectionCloseOk).await;
            Some(fail(close_kind(close.code), closed("connection", close)))
        }
        Method::ChannelClose(close) => {
            let _ = wire.send_method(channel, &Method::ChannelCloseOk).await;
            Some(fail(close_kind(close.code), closed("channel", close)))
        }
        _ => None,
    }
}

/// Connection parameters.
pub struct Options<'a> {
    /// host:port, already checked.
    pub endpoint: &'a str,
    /// Virtual host to open.
    pub virtual_host: &'a str,
    /// Login mechanism.
    pub login: Login,
    /// Largest frame accepted or sent, including framing.
    pub frame_bytes: usize,
    /// Heartbeat seconds offered; 0 disables heartbeats.
    pub heartbeat_seconds: u16,
    /// Client capabilities announced in connection.start-ok.
    pub capabilities: &'a [&'a str],
}
/// An open connection with channel 1 open.
pub struct Connection {
    /// The framed socket.
    pub wire: Wire,
    /// Negotiated frame_max.
    pub frame_max: usize,
    /// Negotiated heartbeat; zero when disabled.
    pub heartbeat: Duration,
    /// Release the server announced in connection.start, if any.
    pub version: Option<String>,
}

/// Connect, log in, tune, open the virtual host and channel 1.
pub async fn connect(
    options: &Options<'_>,
    credentials: &CredentialValues,
) -> Result<Connection, Failure> {
    let socket = TcpStream::connect(options.endpoint).await.map_err(|e| {
        fail(
            Kind::Unreachable,
            format!("cannot reach {}: {e}", options.endpoint),
        )
    })?;
    socket.set_nodelay(true).map_err(|e| e.to_string())?;
    let mut wire = Wire::new(socket, options.frame_bytes);
    wire.send(&amqp::PROTOCOL_HEADER).await?;
    let start = amqp::method_of(&wire.next_significant().await?)?;
    let Method::ConnectionStart {
        major: 0,
        minor: 9,
        properties,
        mechanisms,
        ..
    } = start
    else {
        return Err("server did not start an AMQP 0-9-1 connection"
            .to_owned()
            .into());
    };
    let version = amqp::text(&properties, "version");
    let (mechanism, response) = match options.login {
        Login::Password => {
            let get = |field: &str| {
                credentials
                    .get(field)
                    .map(|v| v.expose().to_owned())
                    .ok_or_else(|| fail(Kind::Configuration, format!("missing {field} credential")))
            };
            let mut response = vec![0];
            response.extend_from_slice(get("username")?.as_bytes());
            response.push(0);
            response.extend_from_slice(get("password")?.as_bytes());
            ("PLAIN", response)
        }
        Login::Anonymous => ("ANONYMOUS", Vec::new()),
    };
    if !mechanisms.split(' ').any(|offered| offered == mechanism) {
        return Err(fail(
            Kind::Authentication,
            format!("server does not offer SASL {mechanism} login (offers: {mechanisms})"),
        ));
    }
    let capabilities = options
        .capabilities
        .iter()
        .map(|name| ((*name).to_owned(), Value::Bool(true)))
        .collect();
    let client = vec![
        ("product".into(), Value::LongStr(b"Kyubi".to_vec())),
        (
            "version".into(),
            Value::LongStr(env!("CARGO_PKG_VERSION").as_bytes().to_vec()),
        ),
        ("capabilities".into(), Value::Table(capabilities)),
    ];
    wire.send_method(
        0,
        &Method::ConnectionStartOk {
            properties: client,
            mechanism: mechanism.into(),
            response,
            locale: "en_US".into(),
        },
    )
    .await?;
    let tune = expect(&mut wire, 0, |m| {
        matches!(m, Method::ConnectionTune { .. } | Method::ConnectionSecure)
    })
    .await
    .map_err(|e| {
        fail(
            Kind::Authentication,
            format!("login with SASL {mechanism} was refused: {e}"),
        )
    })?;
    let Method::ConnectionTune {
        frame_max,
        heartbeat,
        ..
    } = tune
    else {
        return Err(fail(
            Kind::Authentication,
            "server asked for a SASL challenge this package does not answer",
        ));
    };
    let ours = options.frame_bytes;
    let frame_max = match frame_max as usize {
        0 => ours,
        theirs => theirs.min(ours),
    };
    if frame_max < amqp::MIN_FRAME {
        return Err(format!("server frame_max {frame_max} is below the AMQP minimum").into());
    }
    let heartbeat = match (options.heartbeat_seconds, heartbeat) {
        (0, _) => 0,
        (ours, 0) => ours,
        (ours, theirs) => ours.min(theirs),
    };
    wire.set_limit(frame_max);
    wire.send_method(
        0,
        &Method::ConnectionTuneOk {
            channel_max: 1,
            frame_max: u32::try_from(frame_max).map_err(|_| "frame_max too large".to_owned())?,
            heartbeat,
        },
    )
    .await?;
    wire.send_method(
        0,
        &Method::ConnectionOpen {
            vhost: options.virtual_host.to_owned(),
        },
    )
    .await?;
    expect(&mut wire, 0, |m| matches!(m, Method::ConnectionOpenOk)).await?;
    wire.send_method(CHANNEL, &Method::ChannelOpen).await?;
    expect(&mut wire, CHANNEL, |m| matches!(m, Method::ChannelOpenOk)).await?;
    Ok(Connection {
        wire,
        frame_max,
        heartbeat: Duration::from_secs(heartbeat.into()),
        version,
    })
}

/// Fail when the broker missed two heartbeats; send one when this side was idle.
pub async fn keep_alive(wire: &mut Wire, heartbeat: Duration) -> Result<(), String> {
    if heartbeat.is_zero() {
        return Ok(());
    }
    if wire.last_read.elapsed() > heartbeat * 2 {
        return Err("RabbitMQ missed two heartbeats".into());
    }
    if wire.last_write.elapsed() >= heartbeat / 2 {
        let mut out = Vec::new();
        amqp::frame(&mut out, amqp::HEARTBEAT, 0, &[])?;
        wire.send(&out).await?;
    }
    Ok(())
}

/// Ask the broker to close the connection and wait for its close-ok; the
/// caller bounds the wait.
pub async fn close(wire: &mut Wire) -> Result<(), String> {
    wire.send_method(
        0,
        &Method::ConnectionClose(Close {
            code: 200,
            text: "Goodbye".into(),
            class: 0,
            method: 0,
        }),
    )
    .await?;
    loop {
        let frame = wire.next_significant().await?;
        if frame.channel == 0
            && amqp::method_of(&frame).is_ok_and(|m| m == Method::ConnectionCloseOk)
        {
            return Ok(());
        }
    }
}
