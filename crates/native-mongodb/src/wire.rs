//! MongoDB wire messages used here: OP_MSG (2013) with one body section, and the
//! legacy OP_QUERY (2004) / OP_REPLY (1) pair, used only for the first `isMaster`
//! handshake (every server version answers it) and `buildInfo` on servers without OP_MSG.
use crate::bson::{self, Document};
use tokio::io::{AsyncRead, AsyncReadExt};

/// OP_REPLY opcode.
pub const OP_REPLY: i32 = 1;
/// OP_QUERY opcode.
pub const OP_QUERY: i32 = 2004;
/// OP_MSG opcode.
pub const OP_MSG: i32 = 2013;
const HEADER: usize = 16;
const CHECKSUM_PRESENT: u32 = 1;
const MORE_TO_COME: u32 = 1 << 1;
const QUERY_FAILURE: i32 = 1 << 1;

/// One decoded message.
#[derive(Debug)]
pub struct Message {
    /// Sender's request id.
    pub request_id: i32,
    /// Request this message answers (0 for requests).
    pub response_to: i32,
    /// What the message carries.
    pub body: Body,
}
/// Message payloads understood here.
#[derive(Debug)]
pub enum Body {
    /// OP_MSG with its single body document.
    Msg(Document),
    /// OP_QUERY: full collection name and query document.
    Query(String, Document),
    /// OP_REPLY: first returned document, and whether the server flagged a query failure.
    Reply(Document, bool),
}

fn frame(
    request_id: i32,
    response_to: i32,
    opcode: i32,
    payload: &[u8],
) -> Result<Vec<u8>, String> {
    let total = i32::try_from(HEADER + payload.len())
        .map_err(|_| "MongoDB message exceeds 2 GiB".to_owned())?;
    let mut out = Vec::with_capacity(HEADER + payload.len());
    for field in [total, request_id, response_to, opcode] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(payload);
    Ok(out)
}

/// OP_MSG carrying `document` as its kind-0 body section.
pub fn msg(request_id: i32, response_to: i32, document: &Document) -> Result<Vec<u8>, String> {
    let mut payload = 0_u32.to_le_bytes().to_vec();
    payload.push(0);
    payload.extend_from_slice(&document.to_bytes()?);
    frame(request_id, response_to, OP_MSG, &payload)
}

/// OP_QUERY of one command document on `<database>.$cmd`, returning one document.
pub fn query(request_id: i32, collection: &str, document: &Document) -> Result<Vec<u8>, String> {
    let mut payload = 0_i32.to_le_bytes().to_vec();
    payload.extend_from_slice(collection.as_bytes());
    payload.push(0);
    payload.extend_from_slice(&0_i32.to_le_bytes());
    payload.extend_from_slice(&(-1_i32).to_le_bytes());
    payload.extend_from_slice(&document.to_bytes()?);
    frame(request_id, 0, OP_QUERY, &payload)
}

/// OP_REPLY with one document (simulator side).
pub fn reply(request_id: i32, response_to: i32, document: &Document) -> Result<Vec<u8>, String> {
    let mut payload = 0_i32.to_le_bytes().to_vec();
    payload.extend_from_slice(&0_i64.to_le_bytes());
    payload.extend_from_slice(&0_i32.to_le_bytes());
    payload.extend_from_slice(&1_i32.to_le_bytes());
    payload.extend_from_slice(&document.to_bytes()?);
    frame(request_id, response_to, OP_REPLY, &payload)
}

fn i32_at(bytes: &[u8], at: usize) -> Result<i32, String> {
    bytes
        .get(at..at + 4)
        .and_then(|slice| slice.try_into().ok())
        .map(i32::from_le_bytes)
        .ok_or_else(|| "MongoDB message is truncated".to_owned())
}

/// Total length announced by a 16-byte header, refused above `limit`.
pub fn announced(header: &[u8; HEADER], limit: usize) -> Result<usize, String> {
    let total = usize::try_from(i32_at(header, 0)?)
        .ok()
        .filter(|total| *total >= HEADER)
        .ok_or("MongoDB message has an invalid length")?;
    if total > limit {
        return Err(format!(
            "MongoDB message of {total} bytes exceeds the {limit}-byte limit"
        ));
    }
    Ok(total)
}

/// Decode one complete message (header included).
pub fn parse(bytes: &[u8], depth: usize) -> Result<Message, String> {
    let request_id = i32_at(bytes, 4)?;
    let response_to = i32_at(bytes, 8)?;
    let opcode = i32_at(bytes, 12)?;
    let payload = &bytes[HEADER..];
    let body = match opcode {
        OP_MSG => {
            let flags = u32::from_le_bytes(
                payload
                    .get(..4)
                    .and_then(|slice| slice.try_into().ok())
                    .ok_or("OP_MSG is truncated")?,
            );
            if flags & MORE_TO_COME != 0 {
                return Err("OP_MSG streaming replies (moreToCome) are not supported".into());
            }
            if flags & !(CHECKSUM_PRESENT | MORE_TO_COME) & 0xFFFF != 0 {
                return Err("OP_MSG carries required flags this client does not know".into());
            }
            let end = if flags & CHECKSUM_PRESENT == 0 {
                payload.len()
            } else {
                payload.len().checked_sub(4).ok_or("OP_MSG is truncated")?
            };
            let sections = payload.get(4..end).ok_or("OP_MSG is truncated")?;
            match sections.split_first() {
                Some((0, document)) => Body::Msg(bson::decode(document, depth)?),
                Some((kind, _)) => {
                    return Err(format!(
                        "OP_MSG section kind {kind} is not supported (one body section only)"
                    ));
                }
                None => return Err("OP_MSG has no body section".into()),
            }
        }
        OP_QUERY => {
            let rest = payload.get(4..).ok_or("OP_QUERY is truncated")?;
            let end = rest
                .iter()
                .position(|byte| *byte == 0)
                .ok_or("OP_QUERY collection is not terminated")?;
            let collection = std::str::from_utf8(&rest[..end])
                .map_err(|_| "OP_QUERY collection is not UTF-8")?
                .to_owned();
            let document = rest.get(end + 9..).ok_or("OP_QUERY is truncated")?;
            let length = bson::document_length(document)?;
            let document = document.get(..length).ok_or("OP_QUERY is truncated")?;
            Body::Query(collection, bson::decode(document, depth)?)
        }
        OP_REPLY => {
            let flags = i32_at(payload, 0)?;
            if i32_at(payload, 16)? < 1 {
                return Err("OP_REPLY returned no document".into());
            }
            let document = payload.get(20..).ok_or("OP_REPLY is truncated")?;
            let length = bson::document_length(document)?;
            let document = document.get(..length).ok_or("OP_REPLY is truncated")?;
            Body::Reply(bson::decode(document, depth)?, flags & QUERY_FAILURE != 0)
        }
        other => return Err(format!("MongoDB opcode {other} is not supported here")),
    };
    Ok(Message {
        request_id,
        response_to,
        body,
    })
}

/// Read one bounded message from an async stream.
pub async fn read<R: AsyncRead + Unpin>(
    reader: &mut R,
    limit: usize,
    depth: usize,
) -> Result<Message, String> {
    let mut header = [0; HEADER];
    reader
        .read_exact(&mut header)
        .await
        .map_err(|e| format!("MongoDB connection failed: {e}"))?;
    let total = announced(&header, limit)?;
    let mut bytes = header.to_vec();
    bytes.resize(total, 0);
    reader
        .read_exact(&mut bytes[HEADER..])
        .await
        .map_err(|e| format!("MongoDB connection failed: {e}"))?;
    parse(&bytes, depth)
}

/// Read one bounded message from a blocking stream (the smoke reader).
pub fn read_blocking<R: std::io::Read>(
    reader: &mut R,
    limit: usize,
    depth: usize,
) -> Result<Message, String> {
    let mut header = [0; HEADER];
    reader
        .read_exact(&mut header)
        .map_err(|e| format!("MongoDB connection failed: {e}"))?;
    let total = announced(&header, limit)?;
    let mut bytes = header.to_vec();
    bytes.resize(total, 0);
    reader
        .read_exact(&mut bytes[HEADER..])
        .map_err(|e| format!("MongoDB connection failed: {e}"))?;
    parse(&bytes, depth)
}

/// A command reply that is not `ok: 1`, as `message (CodeName code)`; never echoes the request.
pub fn failure(reply: &Document) -> Option<String> {
    if reply.int("ok") == Some(1) {
        return None;
    }
    let text = reply
        .str("errmsg")
        .or_else(|| reply.str("$err"))
        .unwrap_or("no reason given")
        .replace(char::is_control, " ");
    Some(format!(
        "{text} ({} {})",
        reply.str("codeName").unwrap_or("code"),
        reply.int("code").unwrap_or_default()
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[tokio::test]
    async fn messages_round_trip_and_are_bounded() {
        let command = Document::new().with("ping", 1_i32).with("$db", "admin");
        let bytes = msg(7, 0, &command).unwrap();
        let message = read(&mut bytes.as_slice(), 1024, 8).await.unwrap();
        assert_eq!(message.request_id, 7);
        assert!(matches!(message.body, Body::Msg(ref d) if *d == command));
        assert!(read(&mut bytes.as_slice(), 20, 8).await.is_err());

        let bytes = query(8, "admin.$cmd", &command).unwrap();
        let message = parse(&bytes, 8).unwrap();
        assert!(
            matches!(message.body, Body::Query(ref c, ref d) if c == "admin.$cmd" && *d == command)
        );

        let bytes = reply(9, 8, &Document::new().with("ok", 1.0)).unwrap();
        let message = read_blocking(&mut bytes.as_slice(), 1024, 8).unwrap();
        assert_eq!(message.response_to, 8);
        assert!(matches!(message.body, Body::Reply(ref d, false) if failure(d).is_none()));

        // A checksum trailer is skipped; a document-sequence section is refused by name.
        let mut summed = msg(1, 0, &command).unwrap();
        summed[16] = 1;
        summed.extend_from_slice(&[0; 4]);
        let total = i32::try_from(summed.len()).unwrap().to_le_bytes();
        summed[..4].copy_from_slice(&total);
        assert!(parse(&summed, 8).is_ok());
        let mut sequence = msg(1, 0, &command).unwrap();
        sequence[20] = 1;
        assert!(parse(&sequence, 8).unwrap_err().contains("section kind 1"));
        let refused = Document::new()
            .with("ok", 0.0)
            .with("errmsg", "Authentication failed.")
            .with("code", 18_i32)
            .with("codeName", "AuthenticationFailed");
        assert_eq!(
            failure(&refused).unwrap(),
            "Authentication failed. (AuthenticationFailed 18)"
        );
    }
}
