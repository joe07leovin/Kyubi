//! Read-only Modbus source: Modbus TCP, and Modbus RTU through a transparent TCP gateway.
//! Only the read functions exist here (1 coils, 2 discrete inputs, 3 holding registers, 4 input
//! registers): there is no code path that builds any other function. Clean-room from the public
//! Modbus Application Protocol Specification 1.1b3 and Messaging on TCP/IP 1.0b.
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_source::*, adapter_versions::PeerVersion, connection_setup::SetupDraft,
};
use kyubi_clr::seal::Typed;
use kyubi_credentials::CredentialValues;
use kyubi_plant_source::{Documents, Driver, config, disconnected, reading};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub mod discovery;

/// Package-owned forms, limits and compatibility.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-modbus-read/setup.toml"),
    policy: include_str!("../../../connectors/native-modbus-read/policy.toml"),
    versions: include_str!("../../../connectors/native-modbus-read/versions.toml"),
    rating: include_str!("../../../connectors/native-modbus-read/rating.toml"),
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

/// The Modbus limits of policy.toml.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct Limits {
    /// Registers one read may cover (protocol maximum 125).
    pub max_registers: u16,
    /// Bits one read may cover (protocol maximum 2000).
    pub max_bits: u16,
    /// Registers between two points one read may span.
    pub merge_gap: u16,
    /// The fastest a polling group may be read, ms.
    pub min_group_ms: u64,
    /// Read requests per poll, at most.
    pub requests_per_poll: usize,
    /// Registers one discovery probe may cover.
    pub probe_registers: u32,
    /// Pause between discovery reads, ms.
    pub probe_pause_ms: u64,
    /// Discovery rounds over the range.
    pub probe_rounds: u32,
}

/// The package's Modbus limits.
///
/// # Errors
/// The policy is not valid, or a limit is beyond what the protocol allows.
pub fn limits() -> Result<Limits, SourceFailure> {
    let l: Limits =
        kyubi_plant_source::document("policy.toml", DOCUMENTS.policy).map_err(config)?;
    if !(1..=125).contains(&l.max_registers)
        || !(1..=2000).contains(&l.max_bits)
        || l.min_group_ms == 0
        || l.requests_per_poll == 0
        || l.probe_rounds < 2
    {
        return Err(SourceFailure::Configuration);
    }
    Ok(l)
}

/// A Modbus data table. Each maps to exactly one read function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Table {
    /// Coils (function 1).
    Coil,
    /// Discrete inputs (function 2).
    Discrete,
    /// Holding registers (function 3).
    Holding,
    /// Input registers (function 4).
    Input,
}

impl Table {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "coil" => Self::Coil,
            "discrete" => Self::Discrete,
            "holding" => Self::Holding,
            "input" => Self::Input,
            _ => return None,
        })
    }
    /// The read function of this table: the only functions this package sends.
    pub fn function(self) -> u8 {
        match self {
            Self::Coil => 1,
            Self::Discrete => 2,
            Self::Holding => 3,
            Self::Input => 4,
        }
    }
    fn bits(self) -> bool {
        matches!(self, Self::Coil | Self::Discrete)
    }
}

/// What a point's registers hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A coil or discrete input.
    Bool,
    /// One bit (0 = least significant) of a register.
    Bit(u8),
    /// Signed 16-bit.
    I16,
    /// Unsigned 16-bit.
    U16,
    /// Signed 32-bit, two registers.
    I32,
    /// Unsigned 32-bit, two registers.
    U32,
    /// Signed 64-bit, four registers.
    I64,
    /// Unsigned 64-bit, four registers.
    U64,
    /// IEEE 754 single, two registers.
    F32,
    /// IEEE 754 double, four registers.
    F64,
    /// Text in N registers (two characters each, high byte first).
    Text(u16),
}

impl Kind {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "bool" => Self::Bool,
            "int16" => Self::I16,
            "uint16" => Self::U16,
            "int32" => Self::I32,
            "uint32" => Self::U32,
            "int64" => Self::I64,
            "uint64" => Self::U64,
            "float32" => Self::F32,
            "float64" => Self::F64,
            w if w.starts_with("bit") => {
                let n: u8 = w[3..].parse().ok()?;
                (n < 16).then_some(Self::Bit(n))?
            }
            w if w.starts_with("string") => {
                let n: u16 = w[6..].parse().ok()?;
                (1..=125).contains(&n).then_some(Self::Text(n))?
            }
            _ => return None,
        })
    }
    /// Registers (or bits) it occupies.
    pub fn width(self) -> u16 {
        match self {
            Self::Bool | Self::Bit(_) | Self::I16 | Self::U16 => 1,
            Self::I32 | Self::U32 | Self::F32 => 2,
            Self::I64 | Self::U64 | Self::F64 => 4,
            Self::Text(n) => n,
        }
    }
    fn sample(self) -> Typed {
        match self {
            Self::Bool | Self::Bit(_) => Typed::Bool(false),
            Self::I16 => Typed::I16(0),
            Self::U16 => Typed::U16(0),
            Self::I32 => Typed::I32(0),
            Self::U32 => Typed::U32(0),
            Self::I64 => Typed::I64(0),
            Self::U64 => Typed::U64(0),
            Self::F32 => Typed::F32(0.0),
            Self::F64 => Typed::F64(0.0),
            Self::Text(_) => Typed::Utf8(String::new()),
        }
    }
}

/// Word and byte order of a multi-register value: the letters name the bytes of the
/// big-endian value in the order the registers carry them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Big-endian words and bytes (the protocol's own).
    Abcd,
    /// Words swapped.
    Cdab,
    /// Bytes in each word swapped.
    Badc,
    /// Both swapped (little-endian).
    Dcba,
}

impl Order {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "ABCD" => Self::Abcd,
            "CDAB" => Self::Cdab,
            "BADC" => Self::Badc,
            "DCBA" => Self::Dcba,
            _ => return None,
        })
    }
    /// The big-endian bytes of a value from its registers' bytes as the device sent them.
    pub fn arrange(self, wire: &[u8]) -> Vec<u8> {
        let mut words: Vec<[u8; 2]> = wire.as_chunks::<2>().0.to_vec();
        if matches!(self, Self::Cdab | Self::Dcba) {
            words.reverse();
        }
        if matches!(self, Self::Badc | Self::Dcba) {
            for w in &mut words {
                w.swap(0, 1);
            }
        }
        words.concat()
    }
}

/// One point: `unit/table/register/type[/order]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    /// Unit identifier (0-247; 255 for a TCP device that ignores it).
    pub unit: u8,
    /// The data table.
    pub table: Table,
    /// Zero-based protocol address.
    pub register: u16,
    /// What it holds.
    pub kind: Kind,
    /// Word and byte order.
    pub order: Order,
}

impl Point {
    /// Parse an address.
    ///
    /// # Errors
    /// The address is not a valid point.
    pub fn parse(address: &str) -> Result<Self, SourceFailure> {
        let parts: Vec<&str> = address.split('/').collect();
        if !(4..=5).contains(&parts.len()) {
            return Err(SourceFailure::Configuration);
        }
        let unit: u8 = parts[0].parse().map_err(config)?;
        if unit > 247 && unit != 255 {
            return Err(SourceFailure::Configuration);
        }
        let table = Table::parse(parts[1]).ok_or(SourceFailure::Configuration)?;
        let register: u16 = parts[2].parse().map_err(config)?;
        let kind = Kind::parse(parts[3]).ok_or(SourceFailure::Configuration)?;
        let order = match parts.get(4) {
            Some(o) => Order::parse(o).ok_or(SourceFailure::Configuration)?,
            None => Order::Abcd,
        };
        // Bits are only in bit tables; registers only hold register kinds.
        if table.bits() != (kind == Kind::Bool)
            || u32::from(register) + u32::from(kind.width()) > 65_536
            || (parts.len() == 5 && kind.width() < 2 && !matches!(kind, Kind::I16 | Kind::U16))
        {
            return Err(SourceFailure::Configuration);
        }
        Ok(Self {
            unit,
            table,
            register,
            kind,
            order,
        })
    }

    /// The sealed encoding of its value.
    pub fn encoding(&self) -> &'static str {
        kyubi_clr::seal::encoding_of(&self.kind.sample()).name()
    }

    /// Its value from the batch that read it (`data` is the reply's data, starting at `start`).
    ///
    /// # Errors
    /// The reply does not hold this point.
    pub fn value(&self, start: u16, data: &[u8]) -> Result<Typed, SourceFailure> {
        let offset = usize::from(self.register - start);
        if self.table.bits() {
            let byte = data.get(offset / 8).ok_or(SourceFailure::Disconnected)?;
            return Ok(Typed::Bool(byte >> (offset % 8) & 1 == 1));
        }
        let from = offset * 2;
        let wire = data
            .get(from..from + usize::from(self.kind.width()) * 2)
            .ok_or(SourceFailure::Disconnected)?;
        let b = self.order.arrange(wire);
        let a2 = |b: &[u8]| [b[0], b[1]];
        let a4 = |b: &[u8]| [b[0], b[1], b[2], b[3]];
        let a8 = |b: &[u8]| [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
        Ok(match self.kind {
            Kind::Bool => Typed::Bool(b[1] & 1 == 1),
            Kind::Bit(n) => Typed::Bool(u16::from_be_bytes(a2(&b)) >> n & 1 == 1),
            Kind::I16 => Typed::I16(i16::from_be_bytes(a2(&b))),
            Kind::U16 => Typed::U16(u16::from_be_bytes(a2(&b))),
            Kind::I32 => Typed::I32(i32::from_be_bytes(a4(&b))),
            Kind::U32 => Typed::U32(u32::from_be_bytes(a4(&b))),
            Kind::I64 => Typed::I64(i64::from_be_bytes(a8(&b))),
            Kind::U64 => Typed::U64(u64::from_be_bytes(a8(&b))),
            Kind::F32 => Typed::F32(f32::from_be_bytes(a4(&b))),
            Kind::F64 => Typed::F64(f64::from_be_bytes(a8(&b))),
            Kind::Text(_) => Typed::Utf8(
                String::from_utf8_lossy(&b)
                    .trim_end_matches(['\0', ' '])
                    .to_owned(),
            ),
        })
    }
}

/// One read request: a unit's table from `start`, `count` registers or bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    /// Unit identifier.
    pub unit: u8,
    /// The table.
    pub table: Table,
    /// First register or bit.
    pub start: u16,
    /// How many.
    pub count: u16,
    /// The points it reads (indexes into the planned points).
    pub members: Vec<usize>,
}

/// Group points into batch reads: per unit and table, in address order, merged while the span
/// stays within the protocol limit and the gap between points within `merge_gap`.
pub fn plan(points: &[Point], limits: &Limits) -> Vec<Batch> {
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by_key(|&i| (points[i].unit, points[i].table, points[i].register));
    let mut out: Vec<Batch> = Vec::new();
    for i in order {
        let p = points[i];
        let max = if p.table.bits() {
            limits.max_bits
        } else {
            limits.max_registers
        };
        let end = u32::from(p.register) + u32::from(p.kind.width());
        if let Some(b) = out.last_mut()
            && b.unit == p.unit
            && b.table == p.table
        {
            let b_end = u32::from(b.start) + u32::from(b.count);
            let gap = u32::from(p.register).saturating_sub(b_end);
            let span = end.max(b_end) - u32::from(b.start);
            if gap <= u32::from(limits.merge_gap) && span <= u32::from(max) {
                b.count = u16::try_from(span).unwrap_or(max);
                b.members.push(i);
                continue;
            }
        }
        out.push(Batch {
            unit: p.unit,
            table: p.table,
            start: p.register,
            count: p.kind.width(),
            members: vec![i],
        });
    }
    out
}

/// How frames travel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    /// Modbus TCP: MBAP header, no checksum.
    Tcp,
    /// Modbus RTU frames (CRC-16) carried through a transparent TCP gateway.
    RtuOverTcp,
}

impl Framing {
    fn parse(word: &str) -> Result<Self, SourceFailure> {
        match word {
            "tcp" => Ok(Self::Tcp),
            "rtu-over-tcp" => Ok(Self::RtuOverTcp),
            _ => Err(SourceFailure::Configuration),
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::RtuOverTcp => "rtu-over-tcp",
        }
    }
}

/// The Modbus RTU CRC-16 (polynomial 0xA001, initial 0xFFFF), sent low byte first.
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &b in bytes {
        crc ^= u16::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// The request frame for a batch: a read function, always.
pub fn request(framing: Framing, transaction: u16, batch: &Batch) -> Vec<u8> {
    let mut pdu = vec![batch.table.function()];
    pdu.extend(batch.start.to_be_bytes());
    pdu.extend(batch.count.to_be_bytes());
    match framing {
        Framing::Tcp => {
            let mut out = transaction.to_be_bytes().to_vec();
            out.extend([0, 0]);
            out.extend(u16::try_from(pdu.len() + 1).unwrap_or(0).to_be_bytes());
            out.push(batch.unit);
            out.extend(pdu);
            out
        }
        Framing::RtuOverTcp => {
            let mut out = vec![batch.unit];
            out.extend(pdu);
            out.extend(crc16(&out).to_le_bytes());
            out
        }
    }
}

/// The data of a reply to `batch`, checked: same unit and function, the byte count a read of
/// that size gives. An exception reply is refused with its code.
///
/// # Errors
/// The reply is an exception, or does not answer the batch.
pub fn reply_data(batch: &Batch, unit: u8, pdu: &[u8]) -> Result<Vec<u8>, SourceFailure> {
    let function = *pdu.first().ok_or(SourceFailure::Disconnected)?;
    if unit != batch.unit {
        return Err(SourceFailure::Disconnected);
    }
    if function == batch.table.function() | 0x80 {
        // 2 illegal address, 3 illegal value: the map is wrong for this device.
        return Err(match pdu.get(1) {
            Some(2 | 3) => SourceFailure::Configuration,
            _ => SourceFailure::Disconnected,
        });
    }
    let expected = if batch.table.bits() {
        usize::from(batch.count).div_ceil(8)
    } else {
        usize::from(batch.count) * 2
    };
    if function != batch.table.function()
        || pdu.get(1).map(|&n| usize::from(n)) != Some(expected)
        || pdu.len() != 2 + expected
    {
        return Err(SourceFailure::Disconnected);
    }
    Ok(pdu[2..].to_vec())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    every_ms: u64,
    points: Vec<String>,
}

/// How often each point may be read, from the setup's groups (others: every poll).
fn intervals(s: &SetupDraft, limits: &Limits) -> Result<BTreeMap<String, Duration>, SourceFailure> {
    let text = s.values.get("groups").map_or("[]", String::as_str);
    let groups: Vec<Group> =
        serde_json::from_str(if text.trim().is_empty() { "[]" } else { text }).map_err(config)?;
    let mut out = BTreeMap::new();
    for g in groups {
        if g.every_ms < limits.min_group_ms {
            return Err(SourceFailure::Configuration);
        }
        for p in g.points {
            Point::parse(&p)?;
            if out.insert(p, Duration::from_millis(g.every_ms)).is_some() {
                return Err(SourceFailure::Configuration);
            }
        }
    }
    Ok(out)
}

/// One Modbus session to a device or gateway.
pub struct Peer {
    stream: tokio::net::TcpStream,
    framing: Framing,
    transaction: u16,
    limits: Limits,
    every: BTreeMap<String, Duration>,
    last: BTreeMap<String, Instant>,
    found: Vec<kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel>,
}

impl Peer {
    /// Read one batch: send its request, take its reply's data.
    ///
    /// # Errors
    /// The device does not answer in time, answers something else, or refuses.
    pub async fn read(&mut self, batch: &Batch) -> Result<Vec<u8>, SourceFailure> {
        let p = policy().map_err(config)?;
        self.transaction = self.transaction.wrapping_add(1);
        let frame = request(self.framing, self.transaction, batch);
        let framing = self.framing;
        let transaction = self.transaction;
        let stream = &mut self.stream;
        tokio::time::timeout(Duration::from_millis(p.timeout_ms.get()), async {
            stream.write_all(&frame).await.map_err(disconnected)?;
            match framing {
                Framing::Tcp => {
                    let mut header = [0u8; 7];
                    stream.read_exact(&mut header).await.map_err(disconnected)?;
                    let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
                    if u16::from_be_bytes([header[0], header[1]]) != transaction
                        || header[2..4] != [0, 0]
                        || !(2..=254).contains(&length)
                        || length > p.frame_bytes.get()
                    {
                        return Err(SourceFailure::Disconnected);
                    }
                    let mut pdu = vec![0; length - 1];
                    stream.read_exact(&mut pdu).await.map_err(disconnected)?;
                    reply_data(batch, header[6], &pdu)
                }
                Framing::RtuOverTcp => {
                    let mut head = [0u8; 3];
                    stream.read_exact(&mut head).await.map_err(disconnected)?;
                    // An exception is unit, function | 0x80, code, CRC.
                    let rest = if head[1] & 0x80 != 0 {
                        2
                    } else {
                        usize::from(head[2]) + 2
                    };
                    let mut tail = vec![0; rest];
                    stream.read_exact(&mut tail).await.map_err(disconnected)?;
                    let mut whole = head.to_vec();
                    whole.extend(&tail);
                    let (body, crc) = whole.split_at(whole.len() - 2);
                    if crc16(body).to_le_bytes() != [crc[0], crc[1]] {
                        return Err(SourceFailure::Disconnected);
                    }
                    reply_data(batch, body[0], &body[1..])
                }
            }
        })
        .await
        .map_err(|_| SourceFailure::Disconnected)?
    }
}

#[async_trait]
impl Driver for Peer {
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        let limits = limits()?;
        Framing::parse(s.values.get("framing").map_or("tcp", String::as_str))?;
        intervals(s, &limits)?;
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
        let limits = limits()?;
        let framing = Framing::parse(s.values.get("framing").map_or("tcp", String::as_str))?;
        let mut peer = Self {
            stream: kyubi_plant_source::tcp(&s.values["endpoint"], &policy().map_err(config)?)
                .await?,
            framing,
            transaction: 0,
            limits,
            every: intervals(s, &limits)?,
            last: BTreeMap::new(),
            found: Vec::new(),
        };
        // One read proves the device answers the map's first point.
        let first = Point::parse(&channels[0].address)?;
        let probe = plan(&[first], &peer.limits);
        peer.read(&probe[0]).await?;
        Ok((
            peer,
            vec![PeerVersion {
                label: "Modbus framing".into(),
                version: Some(framing.label().into()),
            }],
        ))
    }
    /// Browse: the declared points, and with a `probe` setting (`unit/table/start/count`) the
    /// device's identification and every register of the range present in each probe round.
    async fn browse(&mut self, s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        let declared = Self::channels(s)?;
        let Some(spec) = s.values.get("probe").filter(|p| !p.trim().is_empty()) else {
            return Ok(declared);
        };
        let probe = discovery::Probe::parse(spec, self.limits.probe_registers)?;
        let identity = self.identify(probe.unit).await.unwrap_or_default();
        let rounds = self.probe(probe).await?;
        self.found = discovery::found(probe, &identity, &rounds)?;
        let mut out = declared;
        out.extend(self.found.iter().map(|f| f.channel.clone()));
        Ok(out)
    }
    fn names(&self) -> Vec<kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel> {
        self.found.clone()
    }
    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure> {
        let now = Instant::now();
        let due: Vec<&WireChannel> = selected
            .iter()
            .filter(
                |ch| match (self.every.get(&ch.address), self.last.get(&ch.address)) {
                    (Some(every), Some(last)) => now.duration_since(*last) >= *every,
                    _ => true,
                },
            )
            .collect();
        let points = due
            .iter()
            .map(|ch| Point::parse(&ch.address))
            .collect::<Result<Vec<_>, _>>()?;
        let batches = plan(&points, &self.limits);
        let mut events = Vec::new();
        for batch in batches.iter().take(self.limits.requests_per_poll) {
            let data = self.read(batch).await?;
            for &i in &batch.members {
                let (_, payload) = kyubi_clr::seal::seal(&points[i].value(batch.start, &data)?);
                events.push(reading(
                    due[i].clone(),
                    payload.as_bytes().to_vec(),
                    None,
                    None,
                    None,
                ));
                self.last.insert(due[i].address.clone(), now);
            }
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests;
