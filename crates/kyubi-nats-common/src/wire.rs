//! Bounded NATS text-protocol framing shared by the client and its simulator.
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

/// Read one CRLF-terminated control line of at most `limit` bytes, without the line end.
pub async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    limit: usize,
) -> Result<String, String> {
    let mut line = Vec::new();
    loop {
        let buffer = reader
            .fill_buf()
            .await
            .map_err(|e| format!("NATS connection failed: {e}"))?;
        if buffer.is_empty() {
            return Err("NATS connection closed by the peer".into());
        }
        let (taken, done) = match buffer.iter().position(|byte| *byte == b'\n') {
            Some(end) => (end + 1, true),
            None => (buffer.len(), false),
        };
        line.extend_from_slice(&buffer[..taken]);
        reader.consume(taken);
        if line.len() > limit.saturating_add(2) {
            return Err(format!("NATS control line exceeds {limit} bytes"));
        }
        if done {
            break;
        }
    }
    line.pop();
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    String::from_utf8(line).map_err(|_| "NATS control line is not UTF-8".into())
}

/// Read a message body of exactly `bytes` followed by CRLF.
pub async fn read_body<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut body = vec![0; bytes.checked_add(2).ok_or("NATS body length overflows")?];
    reader
        .read_exact(&mut body)
        .await
        .map_err(|e| format!("NATS connection failed: {e}"))?;
    if !body.ends_with(b"\r\n") {
        return Err("NATS message body is not terminated by CRLF".into());
    }
    body.truncate(bytes);
    Ok(body)
}

/// Parse a decimal size field and refuse anything above `limit`.
pub fn size(field: Option<&str>, limit: usize) -> Result<usize, String> {
    let value: usize = field
        .and_then(|text| text.parse().ok())
        .ok_or("NATS message has an invalid size field")?;
    if value > limit {
        return Err(format!("NATS message of {value} bytes exceeds {limit}"));
    }
    Ok(value)
}

/// Status code of a header block such as `NATS/1.0 503` (with optional description).
pub fn status(headers: &[u8]) -> Option<(u16, String)> {
    let text = std::str::from_utf8(headers).ok()?;
    let first = text.split("\r\n").next()?;
    let rest = first.strip_prefix("NATS/1.0")?.trim();
    let (code, description) = rest.split_once(' ').unwrap_or((rest, ""));
    Some((code.parse().ok()?, description.trim().to_owned()))
}

/// Value of one header in a `NATS/1.0` header block (case-insensitive name).
pub fn header<'a>(headers: &'a [u8], name: &str) -> Option<&'a str> {
    std::str::from_utf8(headers)
        .ok()?
        .split("\r\n")
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
}

/// Subject token match with `*` (one token) and `>` (the rest) wildcards.
pub fn matches(pattern: &str, subject: &str) -> bool {
    let mut subject = subject.split('.');
    for token in pattern.split('.') {
        match (token, subject.next()) {
            (">", Some(_)) => return true,
            ("*", Some(_)) => {}
            (expected, Some(actual)) if expected == actual => {}
            _ => return false,
        }
    }
    subject.next().is_none()
}

/// A publishable subject: dot-separated non-empty tokens, no wildcards or whitespace.
pub fn valid_subject(subject: &str) -> bool {
    !subject.is_empty()
        && subject.split('.').all(|token| {
            !token.is_empty()
                && token != "*"
                && token != ">"
                && !token
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control() || c == '*' || c == '>')
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[tokio::test]
    async fn lines_and_bodies_are_bounded() {
        let mut input: &[u8] = b"PING\r\nMSG a 1 3\r\nabc\r\n";
        assert_eq!(read_line(&mut input, 16).await.unwrap(), "PING");
        assert_eq!(read_line(&mut input, 16).await.unwrap(), "MSG a 1 3");
        assert_eq!(read_body(&mut input, 3).await.unwrap(), b"abc");
        let mut long: &[u8] = b"INFO 0123456789\r\n";
        assert!(read_line(&mut long, 4).await.is_err());
        let mut bad: &[u8] = b"abcXY";
        assert!(read_body(&mut bad, 3).await.is_err());
        assert!(size(Some("10"), 9).is_err());
    }

    #[test]
    fn headers_status_and_subjects() {
        let block = b"NATS/1.0 503 No Responders\r\nNats-Msg-Id: a:1\r\n\r\n";
        assert_eq!(status(block), Some((503, "No Responders".into())));
        assert_eq!(status(b"NATS/1.0\r\n\r\n"), None);
        assert_eq!(header(block, "nats-msg-id"), Some("a:1"));
        assert!(matches("_INBOX.x.*", "_INBOX.x.7"));
        assert!(!matches("_INBOX.x.*", "_INBOX.x.7.8"));
        assert!(matches("a.>", "a.b.c"));
        assert!(valid_subject("plant.evidence"));
        assert!(!valid_subject("plant.*"));
        assert!(!valid_subject("a..b"));
        assert!(!valid_subject("a b"));
    }
}
