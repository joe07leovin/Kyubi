//! MQTT 3.1.1 and 5 packets, the subset this broker speaks, decoded from untrusted bytes within
//! limits and encoded for its answers, each in the version its session's CONNECT chose (plant
//! equipment and SCADA mostly speak 3.1.1: docs/designs/interop.md). Nothing here allocates more than the packet's declared length,
//! and that length is refused above `max_packet_bytes` before any of it is read.
//!
//! Packets a client sends: CONNECT, PUBLISH, PUBACK, SUBSCRIBE, UNSUBSCRIBE, PINGREQ,
//! DISCONNECT. Anything else (PUBREC/PUBREL/PUBCOMP of QoS 2, AUTH, server packets sent by a
//! client, reserved types) is a [`Refusal`] the session answers with a reason code and a reason
//! string the client sees.

/// MQTT 5 reason codes this broker sends (protocol codes, not limits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    /// Success / normal disconnection / granted QoS 0.
    Success = 0x00,
    /// Granted QoS 1.
    GrantedQos1 = 0x01,
    /// Unspecified error.
    Unspecified = 0x80,
    /// Malformed packet.
    Malformed = 0x81,
    /// Protocol error.
    ProtocolError = 0x82,
    /// Implementation specific error.
    ImplementationSpecific = 0x83,
    /// Unsupported protocol version.
    UnsupportedProtocolVersion = 0x84,
    /// Client identifier not valid.
    ClientIdNotValid = 0x85,
    /// Bad user name or password.
    BadUserNameOrPassword = 0x86,
    /// Not authorized.
    NotAuthorized = 0x87,
    /// Server busy.
    ServerBusy = 0x89,
    /// Session taken over.
    SessionTakenOver = 0x8E,
    /// Topic filter invalid.
    TopicFilterInvalid = 0x8F,
    /// Topic name invalid.
    TopicNameInvalid = 0x90,
    /// Keep alive timeout.
    KeepAliveTimeout = 0x8D,
    /// Packet too large.
    PacketTooLarge = 0x95,
    /// Message rate too high.
    MessageRateTooHigh = 0x96,
    /// Quota exceeded.
    QuotaExceeded = 0x97,
    /// Retain not supported.
    RetainNotSupported = 0x9A,
    /// QoS not supported.
    QosNotSupported = 0x9B,
    /// Shared subscriptions not supported.
    SharedSubscriptionsNotSupported = 0x9E,
    /// Topic alias invalid (this broker supports none).
    TopicAliasInvalid = 0x94,
    /// Wildcard subscriptions not supported.
    WildcardSubscriptionsNotSupported = 0xA2,
}

impl Reason {
    /// The code on the wire.
    pub fn code(self) -> u8 {
        self as u8
    }
}

/// Bounds a decoder holds to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest whole packet, fixed header included.
    pub max_packet_bytes: usize,
    /// Most properties in one packet.
    pub max_properties: usize,
    /// Longest topic name or filter.
    pub max_topic_bytes: usize,
    /// Most filters in one SUBSCRIBE or UNSUBSCRIBE.
    pub max_filters: usize,
}

/// The protocol a session speaks, set by its CONNECT (protocol level 4 or 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    /// MQTT 3.1.1: no properties, CONNACK and SUBACK return codes, no server DISCONNECT.
    V311,
    /// MQTT 5.
    V5,
}

impl Version {
    fn properties(self) -> bool {
        matches!(self, Self::V5)
    }
}

/// A CONNECT's will: published by the broker when the session ends without DISCONNECT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Will {
    /// Its topic.
    pub topic: String,
    /// Its payload.
    pub payload: Vec<u8>,
    /// Its QoS (2 is refused by the session).
    pub qos: u8,
    /// Kept as the topic's retained state.
    pub retain: bool,
}

/// Why bytes are not a packet this broker takes: the reason code and words for the client.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{words}")]
pub struct Refusal {
    /// The MQTT 5 reason code.
    pub code: u8,
    /// What the client is told.
    pub words: String,
}

fn refuse(code: u8, words: impl Into<String>) -> Refusal {
    Refusal {
        code,
        words: words.into(),
    }
}

fn malformed(what: &str) -> Refusal {
    refuse(
        Reason::Malformed.code(),
        format!("malformed packet: {what}"),
    )
}

/// A property this broker reads or writes; others are skipped by type when they are valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Property {
    /// 0x01 Payload format indicator.
    PayloadFormat(u8),
    /// 0x02 Message expiry interval.
    MessageExpiry(u32),
    /// 0x08 Response topic.
    ResponseTopic(String),
    /// 0x09 Correlation data.
    CorrelationData(Vec<u8>),
    /// 0x11 Session expiry interval.
    SessionExpiry(u32),
    /// 0x12 Assigned client identifier.
    AssignedClientId(String),
    /// 0x13 Server keep alive.
    ServerKeepAlive(u16),
    /// 0x1F Reason string.
    ReasonString(String),
    /// 0x21 Receive maximum.
    ReceiveMaximum(u16),
    /// 0x23 Topic alias.
    TopicAlias(u16),
    /// 0x24 Maximum QoS.
    MaximumQos(u8),
    /// 0x25 Retain available.
    RetainAvailable(u8),
    /// 0x26 User property.
    User(String, String),
    /// 0x27 Maximum packet size.
    MaximumPacketSize(u32),
    /// 0x28 Wildcard subscription available.
    WildcardAvailable(u8),
    /// 0x29 Subscription identifiers available.
    SubscriptionIdsAvailable(u8),
    /// 0x2A Shared subscription available.
    SharedAvailable(u8),
    /// 0x0B Subscription identifier (refused: this broker gives none).
    SubscriptionId(u32),
    /// Any other valid property, by identifier (read and ignored where allowed).
    Other(u8),
}

/// A packet a client sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inbound {
    /// CONNECT.
    Connect(Connect),
    /// PUBLISH.
    Publish(Publish),
    /// PUBACK for a QoS 1 message the broker sent.
    PubAck(u16),
    /// SUBSCRIBE.
    Subscribe {
        /// Packet identifier.
        id: u16,
        /// Filters with their requested QoS and options.
        filters: Vec<(String, u8)>,
    },
    /// UNSUBSCRIBE.
    Unsubscribe {
        /// Packet identifier.
        id: u16,
        /// Filters.
        filters: Vec<String>,
    },
    /// PINGREQ.
    PingReq,
    /// DISCONNECT (its reason code).
    Disconnect(u8),
}

/// CONNECT's fields this broker uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connect {
    /// The client identifier (may be empty: one is assigned).
    pub client_id: String,
    /// Keep alive, seconds.
    pub keep_alive: u16,
    /// Clean start.
    pub clean_start: bool,
    /// Its will, if one was set.
    pub will: Option<Will>,
    /// The version it speaks.
    pub version: Version,
    /// User name.
    pub username: Option<String>,
    /// Password (bytes, never logged).
    pub password: Option<Vec<u8>>,
    /// Its properties.
    pub properties: Vec<Property>,
}

/// PUBLISH.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publish {
    /// Topic name.
    pub topic: String,
    /// QoS (0 or 1; 2 is refused by the session).
    pub qos: u8,
    /// Retain flag.
    pub retain: bool,
    /// Duplicate flag.
    pub dup: bool,
    /// Packet identifier (QoS 1).
    pub id: Option<u16>,
    /// Its properties.
    pub properties: Vec<Property>,
    /// The payload.
    pub payload: Vec<u8>,
}

/// Read a variable byte integer from `bytes` at `at`; at most four bytes.
fn varint(bytes: &[u8], at: &mut usize) -> Result<u32, Refusal> {
    let mut value: u32 = 0;
    for i in 0..4 {
        let byte = *bytes
            .get(*at)
            .ok_or_else(|| malformed("a length runs past the packet"))?;
        *at += 1;
        value |= u32::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(malformed("a variable length longer than four bytes"))
}

/// How a stream holds a packet: `Ok(Some((type_and_flags, body_start, total_len)))` once its
/// fixed header is complete and its length within limits; `Ok(None)` when more bytes are
/// needed; a refusal for a length above the limit or a bad length encoding.
pub fn frame(buf: &[u8], limits: &Limits) -> Result<Option<(u8, usize, usize)>, Refusal> {
    let Some(&first) = buf.first() else {
        return Ok(None);
    };
    let mut value: usize = 0;
    for i in 0..4 {
        let Some(&byte) = buf.get(1 + i) else {
            return Ok(None);
        };
        value |= usize::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            let total = 2 + i + value;
            if total > limits.max_packet_bytes {
                return Err(refuse(
                    Reason::PacketTooLarge.code(),
                    format!(
                        "packet of {total} bytes is larger than this broker takes ({})",
                        limits.max_packet_bytes
                    ),
                ));
            }
            return Ok(Some((first, 2 + i, total)));
        }
    }
    Err(malformed("a remaining length longer than four bytes"))
}

fn u16_at(bytes: &[u8], at: &mut usize) -> Result<u16, Refusal> {
    let b = bytes
        .get(*at..*at + 2)
        .ok_or_else(|| malformed("a two-byte field runs past the packet"))?;
    *at += 2;
    Ok(u16::from_be_bytes([b[0], b[1]]))
}

fn u32_at(bytes: &[u8], at: &mut usize) -> Result<u32, Refusal> {
    let b = bytes
        .get(*at..*at + 4)
        .ok_or_else(|| malformed("a four-byte field runs past the packet"))?;
    *at += 4;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn binary(bytes: &[u8], at: &mut usize) -> Result<Vec<u8>, Refusal> {
    let len = usize::from(u16_at(bytes, at)?);
    let b = bytes
        .get(*at..*at + len)
        .ok_or_else(|| malformed("a field runs past the packet"))?;
    *at += len;
    Ok(b.to_vec())
}

fn text(bytes: &[u8], at: &mut usize) -> Result<String, Refusal> {
    let raw = binary(bytes, at)?;
    let text = String::from_utf8(raw).map_err(|_| malformed("text that is not UTF-8"))?;
    // MQTT forbids U+0000 in text.
    if text.contains('\0') {
        return Err(malformed("text holding a null character"));
    }
    Ok(text)
}

fn properties(bytes: &[u8], at: &mut usize, limits: &Limits) -> Result<Vec<Property>, Refusal> {
    let len = varint(bytes, at)? as usize;
    let end = at
        .checked_add(len)
        .filter(|end| *end <= bytes.len())
        .ok_or_else(|| malformed("properties run past the packet"))?;
    let mut out = Vec::new();
    let region = &bytes[..end];
    while *at < end {
        if out.len() >= limits.max_properties {
            return Err(malformed("more properties than this broker reads"));
        }
        let id = varint(region, at)?;
        let property = match id {
            0x01 => Property::PayloadFormat(byte_at(region, at)?),
            0x02 => Property::MessageExpiry(u32_at(region, at)?),
            0x03 => {
                text(region, at)?;
                Property::Other(0x03)
            }
            0x08 => Property::ResponseTopic(text(region, at)?),
            0x09 => Property::CorrelationData(binary(region, at)?),
            0x0B => Property::SubscriptionId(varint(region, at)?),
            0x11 => Property::SessionExpiry(u32_at(region, at)?),
            0x15 => {
                text(region, at)?;
                Property::Other(0x15)
            }
            0x16 => {
                binary(region, at)?;
                Property::Other(0x16)
            }
            0x17 | 0x19 => Property::Other(byte_at(region, at).map(|_| id as u8)?),
            0x18 => {
                u32_at(region, at)?;
                Property::Other(0x18)
            }
            0x21 => Property::ReceiveMaximum(u16_at(region, at)?),
            0x22 => {
                u16_at(region, at)?;
                Property::Other(0x22)
            }
            0x23 => Property::TopicAlias(u16_at(region, at)?),
            0x26 => Property::User(text(region, at)?, text(region, at)?),
            0x27 => Property::MaximumPacketSize(u32_at(region, at)?),
            _ => return Err(malformed(&format!("unknown property {id:#04x}"))),
        };
        out.push(property);
    }
    if *at != end {
        return Err(malformed("properties of the wrong length"));
    }
    Ok(out)
}

fn byte_at(bytes: &[u8], at: &mut usize) -> Result<u8, Refusal> {
    let b = *bytes
        .get(*at)
        .ok_or_else(|| malformed("a byte runs past the packet"))?;
    *at += 1;
    Ok(b)
}

/// Decode one whole packet (from [`frame`]) of a session speaking `version`; a CONNECT sets the
/// version itself.
///
/// # Errors
/// A malformed packet, or one this broker does not take, with its reason.
pub fn decode(
    packet: &[u8],
    body_start: usize,
    limits: &Limits,
    version: Version,
) -> Result<Inbound, Refusal> {
    let first = packet[0];
    let (kind, flags) = (first >> 4, first & 0x0F);
    let body = packet;
    let mut at = body_start;
    let inbound = match kind {
        1 => {
            if flags != 0 {
                return Err(malformed("CONNECT with flags"));
            }
            let name = text(body, &mut at)?;
            let level = byte_at(body, &mut at)?;
            let version = match (name.as_str(), level) {
                ("MQTT", 4) => Version::V311,
                ("MQTT", 5) => Version::V5,
                _ => {
                    return Err(refuse(
                        Reason::UnsupportedProtocolVersion.code(),
                        "this broker speaks MQTT 3.1.1 and 5",
                    ));
                }
            };
            let connect_flags = byte_at(body, &mut at)?;
            if connect_flags & 0x01 != 0 {
                return Err(malformed("CONNECT with the reserved flag set"));
            }
            let keep_alive = u16_at(body, &mut at)?;
            let properties = if version.properties() {
                properties(body, &mut at, limits)?
            } else {
                Vec::new()
            };
            let client_id = text(body, &mut at)?;
            let will = if connect_flags & 0x04 != 0 {
                if version.properties() {
                    // A will's own properties (delay, expiry) are read, not used.
                    properties_skip(body, &mut at, limits)?;
                }
                let topic = text(body, &mut at)?;
                if topic.is_empty() || topic.len() > limits.max_topic_bytes {
                    return Err(refuse(
                        Reason::TopicNameInvalid.code(),
                        "a will topic that is empty or too long",
                    ));
                }
                let qos = (connect_flags >> 3) & 0x03;
                if qos == 3 {
                    return Err(malformed("will QoS 3"));
                }
                Some(Will {
                    topic,
                    payload: binary(body, &mut at)?,
                    qos,
                    retain: connect_flags & 0x20 != 0,
                })
            } else if connect_flags & 0x38 != 0 {
                return Err(malformed("will QoS or retain without a will"));
            } else {
                None
            };
            let username = (connect_flags & 0x80 != 0)
                .then(|| text(body, &mut at))
                .transpose()?;
            let password = (connect_flags & 0x40 != 0)
                .then(|| binary(body, &mut at))
                .transpose()?;
            Inbound::Connect(Connect {
                client_id,
                keep_alive,
                clean_start: connect_flags & 0x02 != 0,
                will,
                version,
                username,
                password,
                properties,
            })
        }
        3 => {
            let qos = (flags >> 1) & 0x03;
            if qos == 3 {
                return Err(malformed("PUBLISH with QoS 3"));
            }
            let topic = text(body, &mut at)?;
            if topic.len() > limits.max_topic_bytes {
                return Err(refuse(
                    Reason::TopicNameInvalid.code(),
                    "the topic is longer than this broker takes",
                ));
            }
            let id = (qos > 0).then(|| u16_at(body, &mut at)).transpose()?;
            if id == Some(0) {
                return Err(malformed("PUBLISH with packet identifier 0"));
            }
            let properties = if version.properties() {
                properties(body, &mut at, limits)?
            } else {
                Vec::new()
            };
            Inbound::Publish(Publish {
                topic,
                qos,
                retain: flags & 0x01 != 0,
                dup: flags & 0x08 != 0,
                id,
                properties,
                payload: body[at..].to_vec(),
            })
        }
        4 => {
            let id = u16_at(body, &mut at)?;
            // A reason code and properties may follow; they are read, not used.
            if at < body.len() {
                byte_at(body, &mut at)?;
                if at < body.len() {
                    properties(body, &mut at, limits)?;
                }
            }
            if flags != 0 {
                return Err(malformed("PUBACK with flags"));
            }
            Inbound::PubAck(id)
        }
        8 | 10 => {
            if flags != 0x02 {
                return Err(malformed(
                    "SUBSCRIBE or UNSUBSCRIBE without its fixed flags",
                ));
            }
            let id = u16_at(body, &mut at)?;
            if id == 0 {
                return Err(malformed("packet identifier 0"));
            }
            let properties = if version.properties() {
                properties(body, &mut at, limits)?
            } else {
                Vec::new()
            };
            if properties
                .iter()
                .any(|p| matches!(p, Property::SubscriptionId(_)))
            {
                return Err(refuse(
                    Reason::ImplementationSpecific.code(),
                    "this broker gives no subscription identifiers",
                ));
            }
            let mut filters = Vec::new();
            while at < body.len() {
                if filters.len() >= limits.max_filters {
                    return Err(refuse(
                        Reason::QuotaExceeded.code(),
                        "more filters than this broker takes at once",
                    ));
                }
                let filter = text(body, &mut at)?;
                if filter.is_empty() || filter.len() > limits.max_topic_bytes {
                    return Err(refuse(
                        Reason::TopicFilterInvalid.code(),
                        "a filter that is empty or too long",
                    ));
                }
                let options = if kind == 8 {
                    byte_at(body, &mut at)?
                } else {
                    0
                };
                // 3.1.1 has only the requested QoS there; 5 adds options in the middle bits.
                let reserved = if version.properties() { 0xC0 } else { 0xFC };
                if kind == 8 && (options & reserved != 0 || options & 0x03 == 3) {
                    return Err(malformed("subscription options with reserved bits"));
                }
                filters.push((filter, options & 0x03));
            }
            if filters.is_empty() {
                return Err(malformed("SUBSCRIBE or UNSUBSCRIBE without a filter"));
            }
            if kind == 8 {
                Inbound::Subscribe { id, filters }
            } else {
                Inbound::Unsubscribe {
                    id,
                    filters: filters.into_iter().map(|(f, _)| f).collect(),
                }
            }
        }
        12 => {
            if flags != 0 || packet.len() != 2 {
                return Err(malformed("PINGREQ with a body"));
            }
            Inbound::PingReq
        }
        14 => {
            let code = if at < body.len() {
                byte_at(body, &mut at)?
            } else {
                0
            };
            if at < body.len() {
                properties(body, &mut at, limits)?;
            }
            Inbound::Disconnect(code)
        }
        5..=7 => {
            return Err(refuse(
                Reason::QosNotSupported.code(),
                "QoS 2 is not supported by this broker",
            ));
        }
        15 => {
            return Err(refuse(
                Reason::ImplementationSpecific.code(),
                "extended authentication is not supported by this broker",
            ));
        }
        _ => {
            return Err(refuse(
                Reason::ProtocolError.code(),
                "a packet a client does not send",
            ));
        }
    };
    Ok(inbound)
}

fn properties_skip(bytes: &[u8], at: &mut usize, limits: &Limits) -> Result<(), Refusal> {
    properties(bytes, at, limits).map(|_| ())
}

/// A packet the broker sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outbound {
    /// CONNACK.
    ConnAck {
        /// Session present.
        session_present: bool,
        /// Reason code.
        code: u8,
        /// Its properties.
        properties: Vec<Property>,
    },
    /// PUBLISH (to a subscriber).
    Publish(Publish),
    /// PUBACK.
    PubAck {
        /// Packet identifier.
        id: u16,
        /// Reason code.
        code: u8,
        /// Reason string, when not success.
        words: Option<String>,
    },
    /// SUBACK, one code per filter.
    SubAck {
        /// Packet identifier.
        id: u16,
        /// Reason codes.
        codes: Vec<u8>,
        /// Reason string, when one was refused.
        words: Option<String>,
    },
    /// UNSUBACK.
    UnsubAck {
        /// Packet identifier.
        id: u16,
        /// Reason codes.
        codes: Vec<u8>,
    },
    /// PINGRESP.
    PingResp,
    /// DISCONNECT with why.
    Disconnect {
        /// Reason code.
        code: u8,
        /// Reason string.
        words: Option<String>,
    },
}

fn put_varint(out: &mut Vec<u8>, mut value: usize) {
    loop {
        let mut byte = (value % 128) as u8;
        value /= 128;
        if value > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn put_binary(out: &mut Vec<u8>, b: &[u8]) {
    let len = u16::try_from(b.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&b[..usize::from(len)]);
}

fn put_properties(out: &mut Vec<u8>, properties: &[Property]) {
    let mut p = Vec::new();
    for property in properties {
        match property {
            Property::PayloadFormat(v) => p.extend([0x01, *v]),
            Property::MessageExpiry(v) => {
                p.push(0x02);
                p.extend_from_slice(&v.to_be_bytes());
            }
            Property::ResponseTopic(t) => {
                p.push(0x08);
                put_binary(&mut p, t.as_bytes());
            }
            Property::CorrelationData(d) => {
                p.push(0x09);
                put_binary(&mut p, d);
            }
            Property::SessionExpiry(v) => {
                p.push(0x11);
                p.extend_from_slice(&v.to_be_bytes());
            }
            Property::AssignedClientId(t) => {
                p.push(0x12);
                put_binary(&mut p, t.as_bytes());
            }
            Property::ServerKeepAlive(v) => {
                p.push(0x13);
                p.extend_from_slice(&v.to_be_bytes());
            }
            Property::ReasonString(t) => {
                p.push(0x1F);
                put_binary(&mut p, t.as_bytes());
            }
            Property::ReceiveMaximum(v) => {
                p.push(0x21);
                p.extend_from_slice(&v.to_be_bytes());
            }
            Property::TopicAlias(v) => {
                p.push(0x23);
                p.extend_from_slice(&v.to_be_bytes());
            }
            Property::MaximumQos(v) => p.extend([0x24, *v]),
            Property::RetainAvailable(v) => p.extend([0x25, *v]),
            Property::User(k, v) => {
                p.push(0x26);
                put_binary(&mut p, k.as_bytes());
                put_binary(&mut p, v.as_bytes());
            }
            Property::MaximumPacketSize(v) => {
                p.push(0x27);
                p.extend_from_slice(&v.to_be_bytes());
            }
            Property::WildcardAvailable(v) => p.extend([0x28, *v]),
            Property::SubscriptionIdsAvailable(v) => p.extend([0x29, *v]),
            Property::SharedAvailable(v) => p.extend([0x2A, *v]),
            Property::SubscriptionId(_) | Property::Other(_) => {}
        }
    }
    put_varint(out, p.len());
    out.extend_from_slice(&p);
}

/// A CONNACK reason as an MQTT 3.1.1 return code (3.1.1 has six; anything else is "server
/// unavailable").
fn v311_connack(code: u8) -> u8 {
    match code {
        0x00 => 0,
        0x84 => 1,
        0x85 => 2,
        0x86 => 4,
        0x87 => 5,
        _ => 3,
    }
}

/// Encode a packet the broker sends, in the session's version. In 3.1.1 a server sends no
/// DISCONNECT: that packet encodes to nothing and the session just closes.
pub fn encode(packet: &Outbound, version: Version) -> Vec<u8> {
    let v5 = version.properties();
    let (first, body) = match packet {
        Outbound::ConnAck {
            session_present,
            code,
            properties,
        } => {
            if v5 {
                let mut b = vec![u8::from(*session_present), *code];
                put_properties(&mut b, properties);
                (0x20, b)
            } else {
                (0x20, vec![u8::from(*session_present), v311_connack(*code)])
            }
        }
        Outbound::Publish(p) => {
            let mut b = Vec::new();
            put_binary(&mut b, p.topic.as_bytes());
            if let Some(id) = p.id {
                b.extend_from_slice(&id.to_be_bytes());
            }
            if v5 {
                put_properties(&mut b, &p.properties);
            }
            b.extend_from_slice(&p.payload);
            let flags = (u8::from(p.dup) << 3) | (p.qos << 1) | u8::from(p.retain);
            (0x30 | flags, b)
        }
        Outbound::PubAck { id, code, words } => {
            let mut b = id.to_be_bytes().to_vec();
            if v5 {
                b.push(*code);
                let props: Vec<Property> =
                    words.iter().cloned().map(Property::ReasonString).collect();
                put_properties(&mut b, &props);
            }
            (0x40, b)
        }
        Outbound::SubAck { id, codes, words } => {
            let mut b = id.to_be_bytes().to_vec();
            if v5 {
                let props: Vec<Property> =
                    words.iter().cloned().map(Property::ReasonString).collect();
                put_properties(&mut b, &props);
                b.extend_from_slice(codes);
            } else {
                b.extend(codes.iter().map(|c| if *c >= 0x80 { 0x80 } else { *c }));
            }
            (0x90, b)
        }
        Outbound::UnsubAck { id, codes } => {
            let mut b = id.to_be_bytes().to_vec();
            if v5 {
                put_properties(&mut b, &[]);
                b.extend_from_slice(codes);
            }
            (0xB0, b)
        }
        Outbound::PingResp => (0xD0, Vec::new()),
        Outbound::Disconnect { code, words } => {
            if !v5 {
                return Vec::new();
            }
            let mut b = vec![*code];
            let props: Vec<Property> = words.iter().cloned().map(Property::ReasonString).collect();
            put_properties(&mut b, &props);
            (0xE0, b)
        }
    };
    let mut out = vec![first];
    put_varint(&mut out, body.len());
    out.extend_from_slice(&body);
    out
}

#[cfg(test)]
mod tests;
