//! Read-only Rockwell Logix source over EtherNet/IP (CIP). The only requests built are
//! RegisterSession, SendRRData carrying Read Tag (0x4C) or Multiple Service Packet (0x0A) of
//! Read Tags, and Get Instance Attribute List (0x55) on the Symbol object for Browse; an
//! Unconnected Send (0x52) routes them to the processor's slot. Clean-room from the public ODVA
//! descriptions and Rockwell's Logix data access manual.
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_source::*, adapter_versions::PeerVersion, connection_setup::SetupDraft,
};
use kyubi_clr::seal::Typed;
use kyubi_credentials::CredentialValues;
use kyubi_plant_source::{Documents, Driver, config, disconnected, reading};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Package-owned forms, limits and compatibility.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-cip-read/setup.toml"),
    policy: include_str!("../../../connectors/native-cip-read/policy.toml"),
    versions: include_str!("../../../connectors/native-cip-read/versions.toml"),
    rating: include_str!("../../../connectors/native-cip-read/rating.toml"),
    events: false,
};

/// Standard installed package inventory.
///
/// # Errors
/// The package documents are not valid.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}

/// Immutable package budgets.
///
/// # Errors
/// The policy document is not valid.
pub fn policy() -> Result<kyubi_plant_source::Policy, String> {
    DOCUMENTS.policy()
}

/// Serve the existing source exchange; there are no write operations.
///
/// # Errors
/// The exchange fails.
pub async fn run(args: &[String]) -> Result<(), String> {
    kyubi_plant_source::serve::<Peer>(args).await
}

/// The CIP limits of policy.toml.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct Limits {
    /// Services per Multiple Service Packet.
    pub services_per_packet: usize,
    /// A packet's reply size, bytes.
    pub packet_bytes: usize,
    /// Packets per poll.
    pub packets_per_poll: usize,
    /// Tags one browse lists.
    pub browse_tags: usize,
}

/// The package's CIP limits.
///
/// # Errors
/// The policy is not valid.
pub fn limits() -> Result<Limits, SourceFailure> {
    let l: Limits =
        kyubi_plant_source::document("policy.toml", DOCUMENTS.policy).map_err(config)?;
    if l.services_per_packet == 0
        || !(100..=4000).contains(&l.packet_bytes)
        || l.packets_per_poll == 0
        || l.browse_tags == 0
    {
        return Err(SourceFailure::Configuration);
    }
    Ok(l)
}

/// The atomic CIP data types this package reads, by their type code.
pub const TYPES: &[(&str, u16)] = &[
    ("BOOL", 0xC1),
    ("SINT", 0xC2),
    ("INT", 0xC3),
    ("DINT", 0xC4),
    ("LINT", 0xC5),
    ("USINT", 0xC6),
    ("UINT", 0xC7),
    ("UDINT", 0xC8),
    ("ULINT", 0xC9),
    ("REAL", 0xCA),
    ("LREAL", 0xCB),
];

fn sample(code: u16) -> Option<Typed> {
    Some(match code {
        0xC1 => Typed::Bool(false),
        0xC2 => Typed::I8(0),
        0xC3 => Typed::I16(0),
        0xC4 => Typed::I32(0),
        0xC5 => Typed::I64(0),
        0xC6 => Typed::U8(0),
        0xC7 => Typed::U16(0),
        0xC8 => Typed::U32(0),
        0xC9 => Typed::U64(0),
        0xCA => Typed::F32(0.0),
        0xCB => Typed::F64(0.0),
        _ => return None,
    })
}

/// A value of a type from its little-endian data.
///
/// # Errors
/// The data is shorter than the type, or the type is not atomic.
pub fn value(code: u16, d: &[u8]) -> Result<Typed, SourceFailure> {
    let take = |n: usize| d.get(..n).ok_or(SourceFailure::Disconnected);
    Ok(match code {
        0xC1 => Typed::Bool(take(1)?[0] != 0),
        0xC2 => Typed::I8(i8::from_le_bytes([take(1)?[0]])),
        0xC6 => Typed::U8(take(1)?[0]),
        0xC3 => Typed::I16(i16::from_le_bytes(
            take(2)?.try_into().map_err(disconnected)?,
        )),
        0xC7 => Typed::U16(u16::from_le_bytes(
            take(2)?.try_into().map_err(disconnected)?,
        )),
        0xC4 => Typed::I32(i32::from_le_bytes(
            take(4)?.try_into().map_err(disconnected)?,
        )),
        0xC8 => Typed::U32(u32::from_le_bytes(
            take(4)?.try_into().map_err(disconnected)?,
        )),
        0xCA => Typed::F32(f32::from_le_bytes(
            take(4)?.try_into().map_err(disconnected)?,
        )),
        0xC5 => Typed::I64(i64::from_le_bytes(
            take(8)?.try_into().map_err(disconnected)?,
        )),
        0xC9 => Typed::U64(u64::from_le_bytes(
            take(8)?.try_into().map_err(disconnected)?,
        )),
        0xCB => Typed::F64(f64::from_le_bytes(
            take(8)?.try_into().map_err(disconnected)?,
        )),
        _ => return Err(SourceFailure::Configuration),
    })
}

/// One point: a tag name (with members and array elements) and its atomic type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Point {
    /// The tag path: `Program:Main.Recipe.Speed`, `Temps[3]`.
    pub tag: String,
    /// The CIP type code.
    pub code: u16,
}

impl Point {
    /// Parse `tag:TYPE`.
    ///
    /// # Errors
    /// Not a tag name, or not an atomic type.
    pub fn parse(address: &str) -> Result<Self, SourceFailure> {
        let (tag, ty) = address
            .rsplit_once(':')
            .ok_or(SourceFailure::Configuration)?;
        let code = TYPES
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(ty))
            .map(|(_, c)| *c)
            .ok_or(SourceFailure::Configuration)?;
        path(tag)?;
        Ok(Self {
            tag: tag.to_owned(),
            code,
        })
    }

    /// The sealed encoding of its value.
    pub fn encoding(&self) -> &'static str {
        sample(self.code).map_or("bytes", |s| kyubi_clr::seal::encoding_of(&s).name())
    }
}

/// The request path of a tag: ANSI extended symbolic segments (0x91), member by member, and
/// element segments for array indexes.
///
/// # Errors
/// Not a Logix tag name.
pub fn path(tag: &str) -> Result<Vec<u8>, SourceFailure> {
    if tag.is_empty() || tag.len() > 400 {
        return Err(SourceFailure::Configuration);
    }
    let mut out = Vec::new();
    // `Program:Main` is one symbol; dots separate members.
    for part in tag.split('.') {
        let (name, index) = match part.split_once('[') {
            Some((n, rest)) => (
                n,
                Some(rest.strip_suffix(']').ok_or(SourceFailure::Configuration)?),
            ),
            None => (part, None),
        };
        let valid = !name.is_empty()
            && name.len() <= 255
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':'))
            && !name.starts_with(|c: char| c.is_ascii_digit());
        if !valid {
            return Err(SourceFailure::Configuration);
        }
        out.push(0x91);
        out.push(u8::try_from(name.len()).map_err(config)?);
        out.extend(name.as_bytes());
        if name.len() % 2 == 1 {
            out.push(0);
        }
        if let Some(index) = index {
            for i in index.split(',') {
                let i: u32 = i.trim().parse().map_err(config)?;
                if let Ok(b) = u8::try_from(i) {
                    out.extend([0x28, b]);
                } else if let Ok(w) = u16::try_from(i) {
                    out.extend([0x29, 0]);
                    out.extend(w.to_le_bytes());
                } else {
                    out.extend([0x2A, 0]);
                    out.extend(i.to_le_bytes());
                }
            }
        }
    }
    Ok(out)
}

/// A Read Tag request (service 0x4C) for one element.
pub fn read_tag(tag_path: &[u8]) -> Vec<u8> {
    let mut out = vec![0x4C, u8::try_from(tag_path.len() / 2).unwrap_or(0)];
    out.extend(tag_path);
    out.extend(1u16.to_le_bytes());
    out
}

/// A Multiple Service Packet (0x0A) to the Message Router holding these requests.
pub fn multiple(requests: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0x0A, 0x02, 0x20, 0x02, 0x24, 0x01];
    let n = u16::try_from(requests.len()).unwrap_or(0);
    out.extend(n.to_le_bytes());
    let mut offset = 2 + 2 * requests.len();
    for r in requests {
        out.extend(u16::try_from(offset).unwrap_or(0).to_le_bytes());
        offset += r.len();
    }
    for r in requests {
        out.extend(r);
    }
    out
}

/// Get Instance Attribute List (0x55) on the Symbol object (class 0x6B) from `instance`:
/// attribute 1 (name) and 2 (type).
pub fn browse_request(instance: u32) -> Vec<u8> {
    let mut out = vec![0x55, 0x03, 0x20, 0x6B, 0x25, 0x00];
    out.extend(instance.to_le_bytes());
    out.extend([0x02, 0x00, 0x01, 0x00, 0x02, 0x00]);
    out
}

/// The EtherNet/IP encapsulation header around `data`.
fn encapsulation(command: u16, session: u32, data: &[u8]) -> Vec<u8> {
    let mut out = command.to_le_bytes().to_vec();
    out.extend(u16::try_from(data.len()).unwrap_or(0).to_le_bytes());
    out.extend(session.to_le_bytes());
    out.extend([0u8; 4]); // status
    out.extend([0u8; 8]); // sender context
    out.extend([0u8; 4]); // options
    out.extend(data);
    out
}

/// RegisterSession (0x65), protocol version 1.
pub fn register_session() -> Vec<u8> {
    encapsulation(0x65, 0, &[1, 0, 0, 0])
}

/// SendRRData (0x6F) carrying one CIP request, routed by Unconnected Send to `slot` when given.
pub fn send(session: u32, slot: Option<u8>, cip: &[u8]) -> Vec<u8> {
    let message = match slot {
        None => cip.to_vec(),
        Some(slot) => {
            // Unconnected Send to the Connection Manager, then the route to the backplane slot.
            let mut u = vec![0x52, 0x02, 0x20, 0x06, 0x24, 0x01, 0x0A, 0x0E];
            u.extend(u16::try_from(cip.len()).unwrap_or(0).to_le_bytes());
            u.extend(cip);
            if cip.len() % 2 == 1 {
                u.push(0);
            }
            u.extend([0x01, 0x00, 0x01, slot]);
            u
        }
    };
    let mut data = vec![0u8; 4]; // interface handle
    data.extend(10u16.to_le_bytes()); // timeout
    data.extend(2u16.to_le_bytes()); // item count
    data.extend([0, 0, 0, 0]); // null address item
    data.extend(0x00B2u16.to_le_bytes());
    data.extend(u16::try_from(message.len()).unwrap_or(0).to_le_bytes());
    data.extend(message);
    encapsulation(0x6F, session, &data)
}

/// The CIP reply carried by a SendRRData answer.
///
/// # Errors
/// Not a SendRRData answer, or the encapsulation reports an error.
pub fn cip_reply(frame: &[u8], session: u32) -> Result<Vec<u8>, SourceFailure> {
    if frame.len() < 24
        || u16::from_le_bytes([frame[0], frame[1]]) != 0x6F
        || u32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]) != session
        || frame[8..12] != [0, 0, 0, 0]
    {
        return Err(SourceFailure::Disconnected);
    }
    let d = &frame[24..];
    let items = usize::from(u16::from_le_bytes([
        *d.get(6).ok_or(SourceFailure::Disconnected)?,
        *d.get(7).ok_or(SourceFailure::Disconnected)?,
    ]));
    let mut at = 8;
    for _ in 0..items {
        let ty = u16::from_le_bytes([
            *d.get(at).ok_or(SourceFailure::Disconnected)?,
            *d.get(at + 1).ok_or(SourceFailure::Disconnected)?,
        ]);
        let len = usize::from(u16::from_le_bytes([
            *d.get(at + 2).ok_or(SourceFailure::Disconnected)?,
            *d.get(at + 3).ok_or(SourceFailure::Disconnected)?,
        ]));
        let body = d
            .get(at + 4..at + 4 + len)
            .ok_or(SourceFailure::Disconnected)?;
        if ty == 0x00B2 {
            return Ok(body.to_vec());
        }
        at += 4 + len;
    }
    Err(SourceFailure::Disconnected)
}

/// One reply's data after its status: `Ok(data)` or the general status.
fn status(reply: &[u8], service: u8) -> Result<Result<Vec<u8>, u8>, SourceFailure> {
    if reply.len() < 4 || reply[0] != service | 0x80 {
        return Err(SourceFailure::Disconnected);
    }
    let extended = usize::from(reply[3]) * 2;
    let data = reply
        .get(4 + extended..)
        .ok_or(SourceFailure::Disconnected)?;
    Ok(if reply[2] == 0 || (service == 0x55 && reply[2] == 6) {
        Ok(data.to_vec())
    } else {
        Err(reply[2])
    })
}

/// One Read Tag answer: its type and data, or the controller's general status.
pub type Answer = Result<(u16, Vec<u8>), u8>;

/// The values of a Multiple Service reply to Read Tags: each `(type, data)` or the status.
///
/// # Errors
/// Not an answer to a packet of `count` requests.
pub fn multiple_reply(reply: &[u8], count: usize) -> Result<Vec<Answer>, SourceFailure> {
    let data = match status(reply, 0x0A)? {
        Ok(d) => d,
        // 0x1E: one or more services failed; each says which below.
        Err(0x1E) => reply.get(4..).ok_or(SourceFailure::Disconnected)?.to_vec(),
        Err(_) => return Err(SourceFailure::Disconnected),
    };
    let n = usize::from(u16::from_le_bytes([
        *data.first().ok_or(SourceFailure::Disconnected)?,
        *data.get(1).ok_or(SourceFailure::Disconnected)?,
    ]));
    if n != count {
        return Err(SourceFailure::Disconnected);
    }
    let offsets: Vec<usize> = (0..n)
        .map(|i| {
            data.get(2 + 2 * i..4 + 2 * i)
                .map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
        })
        .collect::<Option<_>>()
        .ok_or(SourceFailure::Disconnected)?;
    let mut out = Vec::new();
    for (i, &start) in offsets.iter().enumerate() {
        let end = offsets.get(i + 1).copied().unwrap_or(data.len());
        let one = data.get(start..end).ok_or(SourceFailure::Disconnected)?;
        out.push(match status(one, 0x4C)? {
            Ok(d) if d.len() >= 2 => Ok((u16::from_le_bytes([d[0], d[1]]), d[2..].to_vec())),
            Ok(_) => return Err(SourceFailure::Disconnected),
            Err(s) => Err(s),
        });
    }
    Ok(out)
}

/// One tag a browse found: its name, type code, whether it is a structure, its dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The name.
    pub name: String,
    /// The type word (atomic code, or a structure's template with bit 15 set).
    pub ty: u16,
}

impl Found {
    /// A structure (UDT).
    pub fn structure(&self) -> bool {
        self.ty & 0x8000 != 0
    }
    /// Array dimensions (0-3).
    pub fn dimensions(&self) -> u16 {
        (self.ty >> 13) & 0x3
    }
    /// The atomic type's name, when it is one.
    pub fn atomic(&self) -> Option<&'static str> {
        if self.structure() {
            return None;
        }
        TYPES
            .iter()
            .find(|(_, c)| *c == self.ty & 0x00FF)
            .map(|(n, _)| *n)
    }
}

/// The tags of one Get Instance Attribute List reply, and the next instance to ask from.
///
/// # Errors
/// Not such a reply.
pub fn browse_reply(reply: &[u8]) -> Result<(Vec<Found>, Option<u32>), SourceFailure> {
    let partial = reply.get(2) == Some(&6);
    let data = status(reply, 0x55)?.map_err(|_| SourceFailure::Unsupported)?;
    let mut out = Vec::new();
    let mut at = 0;
    let mut last = 0u32;
    while at < data.len() {
        let id = data.get(at..at + 4).ok_or(SourceFailure::Disconnected)?;
        last = u32::from_le_bytes([id[0], id[1], id[2], id[3]]);
        let len = usize::from(u16::from_le_bytes([
            *data.get(at + 4).ok_or(SourceFailure::Disconnected)?,
            *data.get(at + 5).ok_or(SourceFailure::Disconnected)?,
        ]));
        let name = data
            .get(at + 6..at + 6 + len)
            .ok_or(SourceFailure::Disconnected)?;
        let ty = data
            .get(at + 6 + len..at + 8 + len)
            .ok_or(SourceFailure::Disconnected)?;
        out.push(Found {
            name: String::from_utf8_lossy(name).into_owned(),
            ty: u16::from_le_bytes([ty[0], ty[1]]),
        });
        at += 8 + len;
    }
    Ok((out, partial.then_some(last + 1)))
}

/// One EtherNet/IP session to a controller.
#[derive(Debug)]
pub struct Peer {
    stream: tokio::net::TcpStream,
    session: u32,
    slot: Option<u8>,
    limits: Limits,
    found: Vec<kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel>,
}

impl Peer {
    async fn exchange(&mut self, frame: &[u8]) -> Result<Vec<u8>, SourceFailure> {
        let p = policy().map_err(config)?;
        let stream = &mut self.stream;
        tokio::time::timeout(Duration::from_millis(p.timeout_ms.get()), async {
            stream.write_all(frame).await.map_err(disconnected)?;
            let mut head = [0u8; 24];
            stream.read_exact(&mut head).await.map_err(disconnected)?;
            let len = usize::from(u16::from_le_bytes([head[2], head[3]]));
            if len > p.frame_bytes.get() {
                return Err(SourceFailure::Budget);
            }
            let mut rest = vec![0; len];
            stream.read_exact(&mut rest).await.map_err(disconnected)?;
            let mut out = head.to_vec();
            out.extend(rest);
            Ok(out)
        })
        .await
        .map_err(|_| SourceFailure::Disconnected)?
    }

    /// One CIP request and its reply.
    ///
    /// # Errors
    /// The controller does not answer, or answers something else.
    pub async fn request(&mut self, cip: &[u8]) -> Result<Vec<u8>, SourceFailure> {
        let frame = send(self.session, self.slot, cip);
        let answer = self.exchange(&frame).await?;
        cip_reply(&answer, self.session)
    }

    /// Read points in one Multiple Service Packet.
    ///
    /// # Errors
    /// The controller does not answer, or answers something else.
    pub async fn read(
        &mut self,
        points: &[&Point],
    ) -> Result<Vec<Result<(u16, Vec<u8>), u8>>, SourceFailure> {
        let requests = points
            .iter()
            .map(|p| Ok(read_tag(&path(&p.tag)?)))
            .collect::<Result<Vec<_>, SourceFailure>>()?;
        let reply = self.request(&multiple(&requests)).await?;
        multiple_reply(&reply, points.len())
    }
}

/// Group points into packets within the services and reply-size limits.
pub fn plan(points: &[Point], limits: &Limits) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut bytes = 0;
    for (i, p) in points.iter().enumerate() {
        let size =
            6 + 2 + sample(p.code).map_or(8, |s| kyubi_clr::seal::seal(&s).1.as_bytes().len());
        let fits = out.last().is_some_and(|r| {
            r.len() < limits.services_per_packet && bytes + size <= limits.packet_bytes
        });
        if !fits {
            out.push(Vec::new());
            bytes = 4;
        }
        if let Some(r) = out.last_mut() {
            r.push(i);
        }
        bytes += size;
    }
    out
}

fn slot(s: &SetupDraft) -> Result<Option<u8>, SourceFailure> {
    match s.values.get("slot").map(|v| v.trim()) {
        None | Some("") => Ok(None),
        Some(v) => {
            let n: u8 = v.parse().map_err(config)?;
            (n <= 16)
                .then_some(Some(n))
                .ok_or(SourceFailure::Configuration)
        }
    }
}

#[async_trait]
impl Driver for Peer {
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        limits()?;
        slot(s)?;
        DOCUMENTS
            .points(s)?
            .iter()
            .map(|a| DOCUMENTS.channel(a, Point::parse(a)?.encoding()))
            .collect()
    }
    async fn open(
        s: &SetupDraft,
        c: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        if !c.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        let channels = Self::channels(s)?;
        let endpoint = s.values["endpoint"].clone();
        let endpoint = if endpoint.contains(':') {
            endpoint
        } else {
            format!("{endpoint}:44818")
        };
        let mut peer = Self {
            stream: kyubi_plant_source::tcp(&endpoint, &policy().map_err(config)?).await?,
            session: 0,
            slot: slot(s)?,
            limits: limits()?,
            found: Vec::new(),
        };
        let answer = peer.exchange(&register_session()).await?;
        if answer.len() < 28
            || u16::from_le_bytes([answer[0], answer[1]]) != 0x65
            || answer[8..12] != [0, 0, 0, 0]
        {
            eprintln!(
                "cip read refused: the device did not register an EtherNet/IP session; is it a Logix controller or its EtherNet/IP module?"
            );
            return Err(SourceFailure::Unsupported);
        }
        peer.session = u32::from_le_bytes([answer[4], answer[5], answer[6], answer[7]]);
        // One read proves the first tag answers.
        let first = Point::parse(&channels[0].address)?;
        if let Some(Err(code)) = peer.read(&[&first]).await?.into_iter().next() {
            eprintln!(
                "cip read refused: the controller answered status {code:#04x} for {}: no such tag, or not readable from outside its program",
                first.tag
            );
            return Err(SourceFailure::Configuration);
        }
        Ok((
            peer,
            vec![PeerVersion {
                label: "EtherNet/IP".into(),
                version: Some("cip".into()),
            }],
        ))
    }
    async fn browse(&mut self, s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        let declared = Self::channels(s)?;
        let mut instance = 0;
        let mut found = Vec::new();
        loop {
            let reply = self.request(&browse_request(instance)).await?;
            let (tags, next) = match browse_reply(&reply) {
                Ok(page) => page,
                // A device without the Symbol object's list: the declared tags stand alone.
                Err(SourceFailure::Unsupported) if instance == 0 => {
                    eprintln!(
                        "cip browse: the device does not list its tags; the declared tags are used"
                    );
                    return Ok(declared);
                }
                Err(e) => return Err(e),
            };
            found.extend(tags);
            if found.len() > self.limits.browse_tags {
                return Err(SourceFailure::Budget);
            }
            match next {
                Some(n) if n > instance => instance = n,
                _ => break,
            }
        }
        self.found = found
            .iter()
            // System tags (`__…`) are the controller's own.
            .filter(|f| !f.name.starts_with("__"))
            .filter_map(|f| {
                let ty = f.atomic();
                let address = format!("{}:{}", f.name, ty.unwrap_or("DINT"));
                let channel = DOCUMENTS
                    .channel(&address, Point::parse(&address).ok()?.encoding())
                    .ok()?;
                let mut properties = BTreeMap::new();
                properties.insert(
                    "cip.type".to_owned(),
                    ty.map_or_else(
                        || format!("structure {:#06x}", f.ty & 0x0FFF),
                        str::to_owned,
                    ),
                );
                if f.dimensions() > 0 {
                    properties.insert("cip.dimensions".to_owned(), f.dimensions().to_string());
                }
                Some(
                    kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel {
                        channel,
                        name: f.name.clone(),
                        display_name: f.name.clone(),
                        path: f
                            .name
                            .split_once('.')
                            .map_or_else(Vec::new, |(p, _)| vec![p.to_owned()]),
                        properties,
                        hints: Default::default(),
                    },
                )
            })
            .collect();
        let mut out = declared;
        // Structures and arrays are listed for a person to choose members and elements; only
        // atomic scalars become channels as they are.
        out.extend(
            self.found
                .iter()
                .filter(|f| {
                    !f.properties.contains_key("cip.dimensions")
                        && !f.properties["cip.type"].starts_with("structure")
                })
                .map(|f| f.channel.clone()),
        );
        Ok(out)
    }
    fn names(&self) -> Vec<kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel> {
        self.found.clone()
    }
    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure> {
        let points = selected
            .iter()
            .map(|ch| Point::parse(&ch.address))
            .collect::<Result<Vec<_>, _>>()?;
        let mut events = Vec::new();
        for packet in plan(&points, &self.limits)
            .iter()
            .take(self.limits.packets_per_poll)
        {
            let asked: Vec<&Point> = packet.iter().map(|&i| &points[i]).collect();
            for (&i, item) in packet.iter().zip(self.read(&asked).await?) {
                let (code, data) = item.map_err(|status| {
                    eprintln!(
                        "cip read refused: status {status:#04x} for {}",
                        points[i].tag
                    );
                    SourceFailure::Configuration
                })?;
                if code != points[i].code {
                    eprintln!(
                        "cip read: {} is not the type its point names",
                        points[i].tag
                    );
                    return Err(SourceFailure::Configuration);
                }
                let (_, payload) = kyubi_clr::seal::seal(&value(code, &data)?);
                events.push(reading(
                    selected[i].clone(),
                    payload.as_bytes().to_vec(),
                    None,
                    None,
                    None,
                ));
            }
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests;
