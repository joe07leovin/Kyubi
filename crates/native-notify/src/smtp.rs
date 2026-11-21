//! A small SMTP client for one message at a time: EHLO, STARTTLS or TLS from the start, AUTH
//! PLAIN only over TLS, MAIL, RCPT, DATA, QUIT. Replies are bounded (line length, lines, time
//! per step). Plain text only to a server on this computer (loopback).
use base64::Engine as _;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// How the connection is encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tls {
    /// Plain first, then STARTTLS.
    StartTls,
    /// TLS from the first byte.
    Tls,
    /// Plain, only to a loopback server.
    None,
}

/// One server and its limits.
#[derive(Clone)]
pub struct Server {
    /// Host name.
    pub host: String,
    /// Port.
    pub port: u16,
    /// Encryption.
    pub tls: Tls,
    /// The TLS client configuration (the server's CA), for StartTls and Tls.
    pub tls_config: Option<std::sync::Arc<rustls::ClientConfig>>,
    /// Account name and password, if the server wants them.
    pub login: Option<(String, String)>,
    /// Longest reply line read.
    pub line_bytes: usize,
    /// Most reply lines read for one command.
    pub reply_lines: usize,
    /// Time each step may take.
    pub step: Duration,
}

/// One message.
pub struct Message {
    /// Sender.
    pub from: String,
    /// Recipients.
    pub to: Vec<String>,
    /// Subject.
    pub subject: String,
    /// Body text.
    pub body: String,
    /// Message-ID (without brackets).
    pub id: String,
    /// Date, as an RFC 5322 date.
    pub date: String,
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// A header value: no line breaks, bounded.
pub fn header_safe(value: &str) -> bool {
    !value.is_empty() && value.len() <= 998 && !value.chars().any(|c| c == '\r' || c == '\n')
}

/// An address: header-safe, one @, no angle brackets or spaces.
pub fn address_safe(value: &str) -> bool {
    header_safe(value)
        && value.matches('@').count() == 1
        && !value
            .chars()
            .any(|c| c.is_whitespace() || c == '<' || c == '>' || c == ',')
}

/// Send one message; `Err` says which step failed (never a password).
///
/// # Errors
/// The connection, the TLS handshake or a reply that is not the expected one.
pub async fn send(server: &Server, message: &Message) -> Result<(), String> {
    let loopback = server.host == "localhost"
        || server
            .host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if server.tls == Tls::None && !loopback {
        return Err("plain e-mail is only allowed to a server on this computer".into());
    }
    if !address_safe(&message.from)
        || message.to.is_empty()
        || !message.to.iter().all(|t| address_safe(t))
        || !header_safe(&message.subject)
        || !header_safe(&message.id)
    {
        return Err("an address, the subject or the message id is not safe in a header".into());
    }
    let step = server.step;
    let timed =
        |what: &'static str| move |_| format!("the mail server did not answer in time ({what})");
    let tcp = tokio::time::timeout(
        step,
        tokio::net::TcpStream::connect((server.host.as_str(), server.port)),
    )
    .await
    .map_err(timed("connect"))?
    .map_err(|e| format!("cannot reach the mail server: {e}"))?;
    let name = || {
        rustls::pki_types::ServerName::try_from(server.host.clone())
            .map_err(|_| "the mail server's name is not a valid TLS name".to_owned())
    };
    let config = || {
        server
            .tls_config
            .clone()
            .ok_or_else(|| "TLS needs the mail server's CA file".to_owned())
    };
    let mut tcp = tcp;
    let mut stream: Box<dyn Stream> = match server.tls {
        Tls::Tls => {
            let tls = tokio_rustls::TlsConnector::from(config()?);
            let mut stream: Box<dyn Stream> = Box::new(
                tokio::time::timeout(step, tls.connect(name()?, tcp))
                    .await
                    .map_err(timed("TLS"))?
                    .map_err(|e| format!("the TLS handshake failed: {e}"))?,
            );
            let mut session = Session {
                server,
                stream: BufReader::new(&mut stream),
            };
            session.expect(220, "greeting").await?;
            session.command("EHLO kyubi", 250, "EHLO").await?;
            drop(session);
            stream
        }
        Tls::StartTls => {
            let mut session = Session {
                server,
                stream: BufReader::new(&mut tcp),
            };
            session.expect(220, "greeting").await?;
            session.command("EHLO kyubi", 250, "EHLO").await?;
            session.command("STARTTLS", 220, "STARTTLS").await?;
            drop(session);
            let tls = tokio_rustls::TlsConnector::from(config()?);
            let mut stream: Box<dyn Stream> = Box::new(
                tokio::time::timeout(step, tls.connect(name()?, tcp))
                    .await
                    .map_err(timed("STARTTLS"))?
                    .map_err(|e| format!("the TLS handshake failed: {e}"))?,
            );
            let mut session = Session {
                server,
                stream: BufReader::new(&mut stream),
            };
            session.command("EHLO kyubi", 250, "EHLO").await?;
            drop(session);
            stream
        }
        Tls::None => {
            let mut stream: Box<dyn Stream> = Box::new(tcp);
            let mut session = Session {
                server,
                stream: BufReader::new(&mut stream),
            };
            session.expect(220, "greeting").await?;
            session.command("EHLO kyubi", 250, "EHLO").await?;
            drop(session);
            stream
        }
    };
    let mut session = Session {
        server,
        stream: BufReader::new(&mut stream),
    };
    if let Some((user, password)) = &server.login {
        if server.tls == Tls::None {
            return Err("a mail password is only sent over TLS".into());
        }
        let token =
            base64::engine::general_purpose::STANDARD.encode(format!("\0{user}\0{password}"));
        session
            .command(&format!("AUTH PLAIN {token}"), 235, "AUTH")
            .await?;
    }
    session
        .command(&format!("MAIL FROM:<{}>", message.from), 250, "MAIL FROM")
        .await?;
    for to in &message.to {
        session
            .command(&format!("RCPT TO:<{to}>"), 250, "RCPT TO")
            .await?;
    }
    session.command("DATA", 354, "DATA").await?;
    let mut data = format!(
        "From: <{}>\r\nTo: {}\r\nSubject: {}\r\nMessage-ID: <{}>\r\nDate: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n",
        message.from,
        message
            .to
            .iter()
            .map(|t| format!("<{t}>"))
            .collect::<Vec<_>>()
            .join(", "),
        message.subject,
        message.id,
        message.date,
    );
    for line in message.body.lines() {
        // Dot-stuffing: a line that starts with a dot gets one more.
        if line.starts_with('.') {
            data.push('.');
        }
        data.push_str(line);
        data.push_str("\r\n");
    }
    data.push_str(".\r\n");
    session.write(&data).await?;
    session.expect(250, "message").await?;
    let _ = session.command("QUIT", 221, "QUIT").await;
    Ok(())
}

struct Session<'a, S: AsyncRead + AsyncWrite + Unpin> {
    server: &'a Server,
    stream: BufReader<&'a mut S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Session<'_, S> {
    async fn write(&mut self, text: &str) -> Result<(), String> {
        tokio::time::timeout(self.server.step, async {
            self.stream.get_mut().write_all(text.as_bytes()).await?;
            self.stream.get_mut().flush().await
        })
        .await
        .map_err(|_| "the mail server did not take the message in time".to_owned())?
        .map_err(|e| format!("cannot write to the mail server: {e}"))
    }

    async fn command(&mut self, line: &str, code: u16, what: &str) -> Result<(), String> {
        self.write(&format!("{line}\r\n")).await?;
        self.expect(code, what).await
    }

    async fn expect(&mut self, code: u16, what: &str) -> Result<(), String> {
        for _ in 0..self.server.reply_lines {
            let mut line = Vec::new();
            let read = tokio::time::timeout(self.server.step, async {
                let mut limited =
                    AsyncReadExt::take(&mut self.stream, self.server.line_bytes as u64 + 2);
                limited.read_until(b'\n', &mut line).await
            })
            .await
            .map_err(|_| format!("the mail server did not answer in time ({what})"))?
            .map_err(|e| format!("cannot read the mail server's answer: {e}"))?;
            if read == 0 || !line.ends_with(b"\n") {
                return Err(format!("the mail server's answer to {what} was cut off"));
            }
            let text = String::from_utf8_lossy(&line);
            let got: u16 = text.get(..3).and_then(|c| c.parse().ok()).unwrap_or(0);
            if got != code {
                return Err(format!("the mail server refused {what} ({got})"));
            }
            if text.as_bytes().get(3) != Some(&b'-') {
                return Ok(());
            }
        }
        Err(format!("the mail server's answer to {what} was too long"))
    }
}

/// An RFC 5322 date from milliseconds since the epoch (UTC).
pub fn rfc5322(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{}, {day:02} {} {year} {:02}:{:02}:{:02} +0000",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(month - 1) as usize],
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
    )
}
