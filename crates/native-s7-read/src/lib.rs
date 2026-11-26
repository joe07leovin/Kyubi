//! Read-only Siemens S7 source: S7comm over ISO-on-TCP (RFC 1006 TPKT, ISO 8073 COTP).
//! Only connection setup and Read Var (function 0x04) requests exist here. Clean-room from the
//! public protocol descriptions.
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
    setup: include_str!("../../../connectors/native-s7-read/setup.toml"),
    policy: include_str!("../../../connectors/native-s7-read/policy.toml"),
    versions: include_str!("../../../connectors/native-s7-read/versions.toml"),
    rating: include_str!("../../../connectors/native-s7-read/rating.toml"),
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

/// The S7 limits of policy.toml.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct Limits {
    /// PDU size asked for at setup.
    pub pdu_bytes: u16,
    /// Items per read request.
    pub items_per_request: usize,
    /// Requests per poll.
    pub requests_per_poll: usize,
}

/// The package's S7 limits.
///
/// # Errors
/// The policy is not valid, or a limit is beyond what the protocol allows.
pub fn limits() -> Result<Limits, SourceFailure> {
    let l: Limits =
        kyubi_plant_source::document("policy.toml", DOCUMENTS.policy).map_err(config)?;
    if !(240..=960).contains(&l.pdu_bytes)
        || !(1..=20).contains(&l.items_per_request)
        || l.requests_per_poll == 0
    {
        return Err(SourceFailure::Configuration);
    }
    Ok(l)
}

/// An S7 memory area. Each has its area code in a Read Var item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// Process inputs (I, E).
    Inputs,
    /// Process outputs (Q, A).
    Outputs,
    /// Markers (M).
    Markers,
    /// A data block.
    Db(u16),
}

impl Area {
    fn code(self) -> u8 {
        match self {
            Self::Inputs => 0x81,
            Self::Outputs => 0x82,
            Self::Markers => 0x83,
            Self::Db(_) => 0x84,
        }
    }
    fn db(self) -> u16 {
        match self {
            Self::Db(n) => n,
            _ => 0,
        }
    }
}

/// How the bytes read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One bit.
    Bool,
    /// Unsigned 8-bit.
    Byte,
    /// Unsigned 16-bit.
    Word,
    /// Signed 16-bit.
    Int,
    /// Unsigned 32-bit.
    Dword,
    /// Signed 32-bit.
    Dint,
    /// IEEE 754 single.
    Real,
}

impl Kind {
    fn bytes(self) -> u16 {
        match self {
            Self::Bool | Self::Byte => 1,
            Self::Word | Self::Int => 2,
            Self::Dword | Self::Dint | Self::Real => 4,
        }
    }
    fn sample(self) -> Typed {
        match self {
            Self::Bool => Typed::Bool(false),
            Self::Byte => Typed::U8(0),
            Self::Word => Typed::U16(0),
            Self::Int => Typed::I16(0),
            Self::Dword => Typed::U32(0),
            Self::Dint => Typed::I32(0),
            Self::Real => Typed::F32(0.0),
        }
    }
}

/// One S7 point: an area, a byte offset, a bit for a Bool, and how it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    /// The area.
    pub area: Area,
    /// Byte offset.
    pub byte: u32,
    /// Bit (0-7) for a Bool.
    pub bit: u8,
    /// How it reads.
    pub kind: Kind,
}

impl Point {
    /// Parse an absolute S7 address (`DB1.DBD8:REAL`, `MW10`, `I0.0`, `QB2`).
    ///
    /// # Errors
    /// Not an S7 address this package reads.
    pub fn parse(address: &str) -> Result<Self, SourceFailure> {
        let (body, typed) = match address.split_once(':') {
            Some((b, t)) => (b, Some(t)),
            None => (address, None),
        };
        let upper = body.trim().to_ascii_uppercase();
        let (area, rest) = if let Some(db) = upper.strip_prefix("DB") {
            let (n, rest) = db.split_once(".DB").ok_or(SourceFailure::Configuration)?;
            let n: u16 = n.parse().map_err(config)?;
            if n == 0 {
                return Err(SourceFailure::Configuration);
            }
            (Area::Db(n), rest.to_owned())
        } else {
            let (area, rest) = match upper.chars().next() {
                Some('I' | 'E') => (Area::Inputs, &upper[1..]),
                Some('Q' | 'A') => (Area::Outputs, &upper[1..]),
                Some('M') => (Area::Markers, &upper[1..]),
                _ => return Err(SourceFailure::Configuration),
            };
            // `I0.0` has no size letter: a bit.
            let rest = if rest.starts_with(|c: char| c.is_ascii_digit()) {
                format!("X{rest}")
            } else {
                rest.to_owned()
            };
            (area, rest)
        };
        let size = rest.chars().next().ok_or(SourceFailure::Configuration)?;
        let offset = &rest[1..];
        let (byte, bit) = match size {
            'X' => {
                let (b, bit) = offset.split_once('.').ok_or(SourceFailure::Configuration)?;
                let bit: u8 = bit.parse().map_err(config)?;
                if bit > 7 {
                    return Err(SourceFailure::Configuration);
                }
                (b.parse::<u32>().map_err(config)?, bit)
            }
            'B' | 'W' | 'D' => (offset.parse::<u32>().map_err(config)?, 0),
            _ => return Err(SourceFailure::Configuration),
        };
        let natural = match size {
            'X' => Kind::Bool,
            'B' => Kind::Byte,
            'W' => Kind::Word,
            _ => Kind::Dword,
        };
        let kind = match typed.map(str::to_ascii_uppercase).as_deref() {
            None => natural,
            Some("BOOL") => Kind::Bool,
            Some("BYTE" | "USINT") => Kind::Byte,
            Some("WORD" | "UINT") => Kind::Word,
            Some("INT") => Kind::Int,
            Some("DWORD" | "UDINT") => Kind::Dword,
            Some("DINT") => Kind::Dint,
            Some("REAL") => Kind::Real,
            Some(_) => return Err(SourceFailure::Configuration),
        };
        // The type fits the size letter's bytes.
        let size_bytes = match size {
            'X' | 'B' => 1,
            'W' => 2,
            _ => 4,
        };
        if (kind == Kind::Bool) != (size == 'X')
            || (kind != Kind::Bool && kind.bytes() != size_bytes)
            || byte > 0x00FF_FFFF / 8
        {
            return Err(SourceFailure::Configuration);
        }
        Ok(Self {
            area,
            byte,
            bit,
            kind,
        })
    }

    /// The sealed encoding of its value.
    pub fn encoding(&self) -> &'static str {
        kyubi_clr::seal::encoding_of(&self.kind.sample()).name()
    }

    /// One Read Var item for this point (S7ANY addressing).
    pub fn item(&self) -> [u8; 12] {
        let (transport, length, address) = if self.kind == Kind::Bool {
            (0x01u8, 1u16, self.byte * 8 + u32::from(self.bit))
        } else {
            (0x02, self.kind.bytes(), self.byte * 8)
        };
        let a = address.to_be_bytes();
        let l = length.to_be_bytes();
        let d = self.area.db().to_be_bytes();
        [
            0x12,
            0x0A,
            0x10,
            transport,
            l[0],
            l[1],
            d[0],
            d[1],
            self.area.code(),
            a[1],
            a[2],
            a[3],
        ]
    }

    /// Its value from an item's data.
    ///
    /// # Errors
    /// The data does not hold this point.
    pub fn value(&self, data: &[u8]) -> Result<Typed, SourceFailure> {
        let need = usize::from(self.kind.bytes());
        let b = data.get(..need).ok_or(SourceFailure::Disconnected)?;
        Ok(match self.kind {
            Kind::Bool => Typed::Bool(b[0] & 1 == 1),
            Kind::Byte => Typed::U8(b[0]),
            Kind::Word => Typed::U16(u16::from_be_bytes([b[0], b[1]])),
            Kind::Int => Typed::I16(i16::from_be_bytes([b[0], b[1]])),
            Kind::Dword => Typed::U32(u32::from_be_bytes([b[0], b[1], b[2], b[3]])),
            Kind::Dint => Typed::I32(i32::from_be_bytes([b[0], b[1], b[2], b[3]])),
            Kind::Real => Typed::F32(f32::from_be_bytes([b[0], b[1], b[2], b[3]])),
        })
    }
}

/// What the PLC said no to, in plain words (logged; the host sees the failure kind).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The ISO connection was refused or closed at once: S7comm-plus only, or the wrong
    /// rack and slot.
    Connection,
    /// The PLC refuses S7comm reads: PUT/GET access is off.
    PutGet,
    /// The address does not exist, or is an optimized data block.
    Address,
}

impl Refusal {
    /// Plain words for the person setting it up.
    pub fn words(self) -> &'static str {
        match self {
            Self::Connection => {
                "the PLC refused the S7comm connection: check rack and slot; an S7-1200/1500 that only answers S7comm-plus cannot be read this way, read it through its OPC UA server"
            }
            Self::PutGet => {
                "the PLC refuses S7comm reads: in the CPU's protection settings, permit access with PUT/GET from remote partner, or read it through its OPC UA server"
            }
            Self::Address => {
                "the PLC has no such address: the data block may not exist, or it is an optimized block (turn off optimized block access, or read it through OPC UA)"
            }
        }
    }
    fn failure(self) -> SourceFailure {
        eprintln!("s7 read refused: {}", self.words());
        match self {
            Self::Connection | Self::PutGet => SourceFailure::Unsupported,
            Self::Address => SourceFailure::Configuration,
        }
    }
}

/// The COTP connection request for rack and slot (TSAP 0x0100 to 0x01xx).
pub fn connect_request(rack: u8, slot: u8) -> Vec<u8> {
    let cotp = [
        0x11,
        0xE0,
        0x00,
        0x00,
        0x00,
        0x01,
        0x00, // CR, refs, class 0
        0xC1,
        0x02,
        0x01,
        0x00, // calling TSAP
        0xC2,
        0x02,
        0x01,
        rack * 32 + slot, // called TSAP
        0xC0,
        0x01,
        0x0A, // TPDU size 1024
    ];
    tpkt(&cotp)
}

fn tpkt(payload: &[u8]) -> Vec<u8> {
    let len = u16::try_from(payload.len() + 4)
        .unwrap_or(u16::MAX)
        .to_be_bytes();
    let mut out = vec![3, 0, len[0], len[1]];
    out.extend_from_slice(payload);
    out
}

/// An S7 job in a COTP data frame: header, parameters.
fn job(reference: u16, parameters: &[u8]) -> Vec<u8> {
    let mut s7 = vec![0x02, 0xF0, 0x80, 0x32, 0x01, 0x00, 0x00];
    s7.extend(reference.to_be_bytes());
    s7.extend(u16::try_from(parameters.len()).unwrap_or(0).to_be_bytes());
    s7.extend([0, 0]);
    s7.extend_from_slice(parameters);
    tpkt(&s7)
}

/// Setup communication, asking for `pdu` bytes.
pub fn setup_request(reference: u16, pdu: u16) -> Vec<u8> {
    let p = pdu.to_be_bytes();
    job(reference, &[0xF0, 0x00, 0x00, 0x01, 0x00, 0x01, p[0], p[1]])
}

/// A Read Var request for the points (function 0x04): the only S7 function this package sends.
pub fn read_request(reference: u16, points: &[Point]) -> Vec<u8> {
    let mut p = vec![0x04, u8::try_from(points.len()).unwrap_or(0)];
    for point in points {
        p.extend(point.item());
    }
    job(reference, &p)
}

/// Group points into requests within the item limit and the PDU's reply size.
pub fn plan(points: &[Point], limits: &Limits, pdu: u16) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let (mut request, mut reply) = (19usize, 14usize);
    for (i, p) in points.iter().enumerate() {
        let item_request = 12;
        let item_reply = 4 + usize::from(p.kind.bytes()) + 1;
        let fits = out.last().is_some_and(|r| {
            r.len() < limits.items_per_request
                && request + item_request <= usize::from(pdu)
                && reply + item_reply <= usize::from(pdu)
        });
        if !fits {
            out.push(Vec::new());
            request = 19;
            reply = 14;
        }
        if let Some(r) = out.last_mut() {
            r.push(i);
        }
        request += item_request;
        reply += item_reply;
    }
    out
}

/// The items' data of a Read Var reply, each `Ok(data)` or the refusal of that item.
///
/// # Errors
/// The reply is not an answer to the request, or the PLC refused the whole job.
pub fn read_reply(
    frame: &[u8],
    reference: u16,
    items: usize,
) -> Result<Vec<Result<Vec<u8>, Refusal>>, SourceFailure> {
    // TPKT(4) COTP DT(3) S7 ack-data header(12) parameters(2) data.
    let s7 = frame.get(7..).ok_or(SourceFailure::Disconnected)?;
    if s7.len() < 12
        || s7[0] != 0x32
        || s7[1] != 0x03
        || u16::from_be_bytes([s7[4], s7[5]]) != reference
    {
        return Err(SourceFailure::Disconnected);
    }
    let (class, code) = (s7[10], s7[11]);
    if class != 0 || code != 0 {
        // 0x81/0x04 and its neighbours: the function is not permitted (PUT/GET off).
        return Err(Refusal::PutGet.failure());
    }
    let params = usize::from(u16::from_be_bytes([s7[6], s7[7]]));
    let p = s7.get(12..12 + params).ok_or(SourceFailure::Disconnected)?;
    if p.len() != 2 || p[0] != 0x04 || usize::from(p[1]) != items {
        return Err(SourceFailure::Disconnected);
    }
    let mut data = s7.get(12 + params..).ok_or(SourceFailure::Disconnected)?;
    let mut out = Vec::with_capacity(items);
    for i in 0..items {
        let head = data.get(..4).ok_or(SourceFailure::Disconnected)?;
        let (code, transport) = (head[0], head[1]);
        let length = usize::from(u16::from_be_bytes([head[2], head[3]]));
        // Bit and byte lengths are in bits; octet strings and reals in bytes.
        let bytes = match transport {
            0x03..=0x05 => length.div_ceil(8),
            0x00 => 0,
            _ => length,
        };
        let value = data.get(4..4 + bytes).ok_or(SourceFailure::Disconnected)?;
        out.push(match code {
            0xFF => Ok(value.to_vec()),
            0x03 => Err(Refusal::PutGet),
            _ => Err(Refusal::Address),
        });
        let mut used = 4 + bytes;
        if i + 1 < items && used % 2 == 1 {
            used += 1;
        }
        data = data.get(used.min(data.len())..).unwrap_or(&[]);
    }
    Ok(out)
}

/// The points' S7 addresses: absolute addresses, or symbols from the setup's table.
fn resolve(s: &SetupDraft, address: &str) -> Result<Point, SourceFailure> {
    if let Ok(p) = Point::parse(address) {
        return Ok(p);
    }
    let text = s.values.get("symbols").map_or("{}", String::as_str);
    let symbols: BTreeMap<String, String> =
        serde_json::from_str(if text.trim().is_empty() { "{}" } else { text }).map_err(config)?;
    let absolute = symbols.get(address).ok_or(SourceFailure::Configuration)?;
    // A TIA tag table writes `%MW10`.
    Point::parse(absolute.trim_start_matches('%'))
}

/// One S7comm session.
#[derive(Debug)]
pub struct Peer {
    stream: tokio::net::TcpStream,
    reference: u16,
    pdu: u16,
    limits: Limits,
    points: BTreeMap<String, Point>,
}

impl Peer {
    async fn exchange(&mut self, frame: &[u8]) -> Result<Vec<u8>, SourceFailure> {
        let p = policy().map_err(config)?;
        let stream = &mut self.stream;
        tokio::time::timeout(Duration::from_millis(p.timeout_ms.get()), async {
            stream.write_all(frame).await.map_err(disconnected)?;
            let mut head = [0u8; 4];
            stream.read_exact(&mut head).await.map_err(disconnected)?;
            let len = usize::from(u16::from_be_bytes([head[2], head[3]]));
            if head[0] != 3 || !(7..=p.frame_bytes.get()).contains(&len) {
                return Err(SourceFailure::Disconnected);
            }
            let mut rest = vec![0; len - 4];
            stream.read_exact(&mut rest).await.map_err(disconnected)?;
            let mut out = head.to_vec();
            out.extend(rest);
            Ok(out)
        })
        .await
        .map_err(|_| SourceFailure::Disconnected)?
    }

    /// Read points in one request.
    ///
    /// # Errors
    /// The PLC does not answer, refuses, or answers something else.
    pub async fn read(
        &mut self,
        points: &[Point],
    ) -> Result<Vec<Result<Vec<u8>, Refusal>>, SourceFailure> {
        self.reference = self.reference.wrapping_add(1);
        let frame = self.exchange(&read_request(self.reference, points)).await?;
        read_reply(&frame, self.reference, points.len())
    }
}

#[async_trait]
impl Driver for Peer {
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        limits()?;
        let rack: u8 = s
            .values
            .get("rack")
            .map_or("0", String::as_str)
            .parse()
            .map_err(config)?;
        let slot: u8 = s
            .values
            .get("slot")
            .map_or("1", String::as_str)
            .parse()
            .map_err(config)?;
        if rack > 7 || slot > 31 {
            return Err(SourceFailure::Configuration);
        }
        DOCUMENTS
            .points(s)?
            .iter()
            .map(|a| DOCUMENTS.channel(a, resolve(s, a)?.encoding()))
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
        let limits = limits()?;
        let rack: u8 = s
            .values
            .get("rack")
            .map_or("0", String::as_str)
            .parse()
            .map_err(config)?;
        let slot: u8 = s
            .values
            .get("slot")
            .map_or("1", String::as_str)
            .parse()
            .map_err(config)?;
        let endpoint = s.values["endpoint"].clone();
        let endpoint = if endpoint.contains(':') {
            endpoint
        } else {
            format!("{endpoint}:102")
        };
        let mut peer = Self {
            stream: kyubi_plant_source::tcp(&endpoint, &policy().map_err(config)?).await?,
            reference: 0,
            pdu: limits.pdu_bytes,
            limits,
            points: channels
                .iter()
                .map(|ch| Ok((ch.address.clone(), resolve(s, &ch.address)?)))
                .collect::<Result<_, SourceFailure>>()?,
        };
        // ISO connection: a refusal (or a closed socket) is S7comm-plus only or the wrong slot.
        let cc = peer
            .exchange(&connect_request(rack, slot))
            .await
            .map_err(|_| Refusal::Connection.failure())?;
        if cc.get(5) != Some(&0xD0) {
            return Err(Refusal::Connection.failure());
        }
        peer.reference = 1;
        let ack = peer
            .exchange(&setup_request(1, limits.pdu_bytes))
            .await
            .map_err(|_| Refusal::Connection.failure())?;
        let s7 = ack.get(7..).ok_or(SourceFailure::Disconnected)?;
        if s7.len() < 20 || s7[1] != 0x03 {
            return Err(Refusal::Connection.failure());
        }
        if s7[10] != 0 || s7[11] != 0 {
            return Err(Refusal::PutGet.failure());
        }
        peer.pdu = u16::from_be_bytes([s7[18], s7[19]]).clamp(240, limits.pdu_bytes);
        // One read proves the first point answers.
        let first = peer.points[&channels[0].address];
        if let Some(Err(refusal)) = peer.read(&[first]).await?.into_iter().next() {
            return Err(refusal.failure());
        }
        Ok((
            peer,
            vec![PeerVersion {
                label: "S7comm".into(),
                version: Some("s7comm".into()),
            }],
        ))
    }
    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure> {
        let points: Vec<Point> = selected
            .iter()
            .map(|ch| {
                self.points
                    .get(&ch.address)
                    .copied()
                    .ok_or(SourceFailure::Configuration)
            })
            .collect::<Result<_, _>>()?;
        let mut events = Vec::new();
        for request in plan(&points, &self.limits, self.pdu)
            .iter()
            .take(self.limits.requests_per_poll)
        {
            let asked: Vec<Point> = request.iter().map(|&i| points[i]).collect();
            for (&i, item) in request.iter().zip(self.read(&asked).await?) {
                let data = item.map_err(Refusal::failure)?;
                let (_, payload) = kyubi_clr::seal::seal(&points[i].value(&data)?);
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
