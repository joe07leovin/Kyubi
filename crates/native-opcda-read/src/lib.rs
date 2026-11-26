//! Read-only OPC DA source (Windows, COM/DCOM). The platform-independent part is here: points,
//! value and quality conversion, the DCOM guided check, batching, and the worker thread that
//! owns the COM objects. The COM transport is in `com` (Windows only); the reads go through the
//! [`Server`] trait, which has no write.
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_source::*, adapter_versions::PeerVersion, connection_setup::SetupDraft,
};
use kyubi_clr::seal::Typed;
use kyubi_credentials::CredentialValues;
use kyubi_plant_source::{Documents, Driver, config, reading};
use std::collections::BTreeMap;
use std::time::Duration;

#[cfg(windows)]
mod com;

/// Package-owned forms, limits and compatibility.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-opcda-read/setup.toml"),
    policy: include_str!("../../../connectors/native-opcda-read/policy.toml"),
    versions: include_str!("../../../connectors/native-opcda-read/versions.toml"),
    rating: include_str!("../../../connectors/native-opcda-read/rating.toml"),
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

/// The OPC DA limits of policy.toml.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct Limits {
    /// The group's update rate, ms.
    pub update_ms: u32,
    /// Items per read call.
    pub items_per_read: usize,
    /// Items one browse lists.
    pub browse_items: usize,
}

/// The package's OPC DA limits.
///
/// # Errors
/// The policy is not valid.
pub fn limits() -> Result<Limits, SourceFailure> {
    let l: Limits =
        kyubi_plant_source::document("policy.toml", DOCUMENTS.policy).map_err(config)?;
    if l.update_ms == 0 || l.items_per_read == 0 || l.browse_items == 0 {
        return Err(SourceFailure::Configuration);
    }
    Ok(l)
}

/// The item types this package reads (VARIANT types).
pub const TYPES: &[(&str, u16)] = &[
    ("BOOL", 11),
    ("I1", 16),
    ("I2", 2),
    ("I4", 3),
    ("I8", 20),
    ("UI1", 17),
    ("UI2", 18),
    ("UI4", 19),
    ("UI8", 21),
    ("R4", 4),
    ("R8", 5),
    ("STRING", 8),
];

/// A value as a server gave it.
#[derive(Debug, Clone, PartialEq)]
pub enum DaValue {
    /// VT_BOOL.
    Bool(bool),
    /// A signed integer of its VARIANT type.
    Signed(u16, i64),
    /// An unsigned integer of its VARIANT type.
    Unsigned(u16, u64),
    /// VT_R4.
    F32(f32),
    /// VT_R8.
    F64(f64),
    /// VT_BSTR.
    Text(String),
    /// Nothing (VT_EMPTY), or a type this package does not read.
    Empty(u16),
}

impl DaValue {
    /// Its VARIANT type.
    pub fn vt(&self) -> u16 {
        match self {
            Self::Bool(_) => 11,
            Self::Signed(vt, _) | Self::Unsigned(vt, _) | Self::Empty(vt) => *vt,
            Self::F32(_) => 4,
            Self::F64(_) => 5,
            Self::Text(_) => 8,
        }
    }
    /// The typed value for a point of type `vt`; `None` when it is not that type.
    pub fn typed(&self, vt: u16) -> Option<Typed> {
        if self.vt() != vt {
            return None;
        }
        Some(match self {
            Self::Bool(b) => Typed::Bool(*b),
            Self::Signed(16, v) => Typed::I8(i8::try_from(*v).ok()?),
            Self::Signed(2, v) => Typed::I16(i16::try_from(*v).ok()?),
            Self::Signed(3, v) => Typed::I32(i32::try_from(*v).ok()?),
            Self::Signed(_, v) => Typed::I64(*v),
            Self::Unsigned(17, v) => Typed::U8(u8::try_from(*v).ok()?),
            Self::Unsigned(18, v) => Typed::U16(u16::try_from(*v).ok()?),
            Self::Unsigned(19, v) => Typed::U32(u32::try_from(*v).ok()?),
            Self::Unsigned(_, v) => Typed::U64(*v),
            Self::F32(v) => Typed::F32(*v),
            Self::F64(v) => Typed::F64(*v),
            Self::Text(t) => Typed::Utf8(t.clone()),
            Self::Empty(_) => return None,
        })
    }
}

fn sample(vt: u16) -> Option<Typed> {
    Some(match vt {
        11 => Typed::Bool(false),
        16 => Typed::I8(0),
        2 => Typed::I16(0),
        3 => Typed::I32(0),
        20 => Typed::I64(0),
        17 => Typed::U8(0),
        18 => Typed::U16(0),
        19 => Typed::U32(0),
        21 => Typed::U64(0),
        4 => Typed::F32(0.0),
        5 => Typed::F64(0.0),
        8 => Typed::Utf8(String::new()),
        _ => return None,
    })
}

/// One read item: its value, OPC quality word, and server timestamp (ms since 1970).
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// The value.
    pub value: DaValue,
    /// OPC quality (bits 7-6: 11 good, 01 uncertain, 00 bad; then substatus and limit).
    pub quality: u16,
    /// The server's timestamp.
    pub time_ms: Option<i64>,
}

/// The reading's quality code (1 good, 2 uncertain, 3 bad) from an OPC quality word.
pub fn quality(word: u16) -> u8 {
    match word & 0xC0 {
        0xC0 => 1,
        0x40 => 2,
        _ => 3,
    }
}

/// Milliseconds since 1970 from a FILETIME (100 ns since 1601); `None` for zero.
pub fn filetime_ms(ft: u64) -> Option<i64> {
    // 1601-01-01 to 1970-01-01 is 11,644,473,600 seconds (the FILETIME format's own epoch).
    (ft != 0).then(|| i64::try_from(ft / 10_000).unwrap_or(i64::MAX) - 11_644_473_600_000)
}

/// The DCOM guided check: what a COM failure means, in plain words.
pub fn dcom_words(hresult: u32) -> &'static str {
    match hresult {
        0x8007_0005 => {
            "access denied: this account is not in the OPC server's launch and access permissions (dcomcnfg: the server's Security tab, and My Computer's COM Security limits); on another computer the account must exist there with the same password"
        }
        0x8004_0154 => {
            "the OPC server is not registered on that computer: check the ProgID, and that the server is installed there"
        }
        0x8007_06BA | 0x8007_06BF => {
            "the computer cannot be reached by DCOM: it is off, or a firewall blocks TCP 135 and DCOM's dynamic ports (or the server's fixed endpoint)"
        }
        0x8008_0005 => {
            "the OPC server failed to start: start it on that computer and look at its own log"
        }
        0x8000_4002 => {
            "the server does not offer the OPC DA interfaces this package needs (not an OPC DA 2.05 or 3.0 server)"
        }
        0xC004_0007 => {
            "the server does not know this item ID: browse again and choose it from the list"
        }
        _ => "the OPC server or DCOM refused the call",
    }
}

/// What a server can be asked: browse its items, read items. There is no write.
pub trait Server: Send {
    /// Its items, flat, at most `limit`.
    ///
    /// # Errors
    /// The server refused (an HRESULT).
    fn browse(&mut self, limit: usize) -> Result<Vec<String>, u32>;
    /// The items' values from the server's cache: each its item or its own HRESULT.
    ///
    /// # Errors
    /// The server refused the whole call.
    fn read(&mut self, items: &[String]) -> Result<Vec<Result<Item, u32>>, u32>;
}

enum Job {
    Browse(usize, std::sync::mpsc::Sender<Result<Vec<String>, u32>>),
    Read(
        Vec<String>,
        std::sync::mpsc::Sender<Result<Vec<Result<Item, u32>>, u32>>,
    ),
}

/// The thread that owns the COM objects: COM calls stay on the thread that made them.
#[derive(Debug)]
pub struct Worker {
    jobs: std::sync::mpsc::Sender<Job>,
}

impl Worker {
    /// Start a worker; `make` runs on its thread (COM is initialised there).
    ///
    /// # Errors
    /// `make` failed (its HRESULT).
    pub fn start(
        make: impl FnOnce() -> Result<Box<dyn Server>, u32> + Send + 'static,
    ) -> Result<Self, u32> {
        let (jobs, inbox) = std::sync::mpsc::channel::<Job>();
        let (made, ready) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut server = match make() {
                Ok(s) => {
                    let _ = made.send(Ok(()));
                    s
                }
                Err(hr) => {
                    let _ = made.send(Err(hr));
                    return;
                }
            };
            while let Ok(job) = inbox.recv() {
                match job {
                    Job::Browse(limit, reply) => {
                        let _ = reply.send(server.browse(limit));
                    }
                    Job::Read(items, reply) => {
                        let _ = reply.send(server.read(&items));
                    }
                }
            }
        });
        ready.recv().map_err(|_| 0x8000_FFFF_u32)??;
        Ok(Self { jobs })
    }

    async fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(std::sync::mpsc::Sender<T>) -> Job,
        timeout: Duration,
    ) -> Result<T, SourceFailure> {
        let (reply, answer) = std::sync::mpsc::channel();
        self.jobs
            .send(job(reply))
            .map_err(|_| SourceFailure::Disconnected)?;
        tokio::task::spawn_blocking(move || {
            answer
                .recv_timeout(timeout)
                .map_err(|_| SourceFailure::Disconnected)
        })
        .await
        .map_err(|_| SourceFailure::Disconnected)?
    }
}

/// One point: an item ID and its VARIANT type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Point {
    /// The server's item ID.
    pub item: String,
    /// Its VARIANT type.
    pub vt: u16,
}

impl Point {
    /// Parse `ItemID:TYPE`.
    ///
    /// # Errors
    /// No item ID, or not a type this package reads.
    pub fn parse(address: &str) -> Result<Self, SourceFailure> {
        let (item, ty) = address
            .rsplit_once(':')
            .ok_or(SourceFailure::Configuration)?;
        let vt = TYPES
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(ty))
            .map(|(_, v)| *v)
            .ok_or(SourceFailure::Configuration)?;
        if item.trim().is_empty() || item.len() > 512 || item.chars().any(char::is_control) {
            return Err(SourceFailure::Configuration);
        }
        Ok(Self {
            item: item.to_owned(),
            vt,
        })
    }
    /// The sealed encoding of its value.
    pub fn encoding(&self) -> &'static str {
        sample(self.vt).map_or("bytes", |s| kyubi_clr::seal::encoding_of(&s).name())
    }
}

/// One OPC DA session, through its worker.
#[derive(Debug)]
pub struct Peer {
    worker: Worker,
    limits: Limits,
    timeout: Duration,
    found: Vec<kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel>,
}

fn refused(hresult: u32) -> SourceFailure {
    eprintln!("opc da refused ({hresult:#010x}): {}", dcom_words(hresult));
    match hresult {
        0x8007_0005 => SourceFailure::Authentication,
        0x8007_06BA | 0x8007_06BF => SourceFailure::Unreachable,
        0xC004_0007 | 0x8004_0154 => SourceFailure::Configuration,
        _ => SourceFailure::Unsupported,
    }
}

impl Peer {
    /// A session over a server the caller made (tests, and the Windows transport).
    ///
    /// # Errors
    /// The policy is not valid, or making the server failed.
    pub fn with(
        make: impl FnOnce() -> Result<Box<dyn Server>, u32> + Send + 'static,
    ) -> Result<Self, SourceFailure> {
        let p = policy().map_err(config)?;
        Ok(Self {
            worker: Worker::start(make).map_err(refused)?,
            limits: limits()?,
            timeout: Duration::from_millis(p.timeout_ms.get()),
            found: Vec::new(),
        })
    }

    /// Read points, `items_per_read` at a time.
    ///
    /// # Errors
    /// The server refused, or an item is not what its point says.
    pub async fn read_points(&self, points: &[Point]) -> Result<Vec<Item>, SourceFailure> {
        let mut out = Vec::with_capacity(points.len());
        for chunk in points.chunks(self.limits.items_per_read) {
            let items: Vec<String> = chunk.iter().map(|p| p.item.clone()).collect();
            let answer = self
                .worker
                .ask(|reply| Job::Read(items, reply), self.timeout)
                .await?
                .map_err(refused)?;
            if answer.len() != chunk.len() {
                return Err(SourceFailure::Disconnected);
            }
            for item in answer {
                out.push(item.map_err(refused)?);
            }
        }
        Ok(out)
    }
}

#[async_trait]
impl Driver for Peer {
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        limits()?;
        let server = s.values.get("server").map_or("", String::as_str);
        if server.trim().is_empty() || server.chars().any(|c| c.is_control() || c == '\\') {
            return Err(SourceFailure::Configuration);
        }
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
        let host = s.values.get("host").cloned().unwrap_or_default();
        let server = s.values["server"].clone();
        let update = limits()?.update_ms;
        let peer = Self::with(move || connect(&host, &server, update))?;
        let first = Point::parse(&channels[0].address)?;
        let item = peer.read_points(std::slice::from_ref(&first)).await?;
        if item[0].value.typed(first.vt).is_none() {
            eprintln!("opc da: {} is not the type its point names", first.item);
            return Err(SourceFailure::Configuration);
        }
        Ok((
            peer,
            vec![PeerVersion {
                label: "OPC DA".into(),
                version: Some("2.05".into()),
            }],
        ))
    }
    async fn browse(&mut self, s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        let declared = Self::channels(s)?;
        let limit = self.limits.browse_items;
        let items = self
            .worker
            .ask(|reply| Job::Browse(limit, reply), self.timeout)
            .await?
            .map_err(refused)?;
        // Read each found item once for its type, in bounded calls.
        let points: Vec<Point> = items
            .iter()
            .map(|i| Point {
                item: i.clone(),
                vt: 0,
            })
            .collect();
        let mut found = Vec::new();
        for chunk in points.chunks(self.limits.items_per_read) {
            let names: Vec<String> = chunk.iter().map(|p| p.item.clone()).collect();
            let answer = self
                .worker
                .ask(|reply| Job::Read(names, reply), self.timeout)
                .await?
                .map_err(refused)?;
            for (p, item) in chunk.iter().zip(answer) {
                let Ok(item) = item else { continue };
                let Some((ty, _)) = TYPES.iter().find(|(_, vt)| *vt == item.value.vt()) else {
                    continue;
                };
                let address = format!("{}:{ty}", p.item);
                let Ok(channel) = DOCUMENTS.channel(&address, Point::parse(&address)?.encoding())
                else {
                    continue;
                };
                found.push(
                    kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel {
                        channel,
                        name: p.item.clone(),
                        display_name: p.item.rsplit('.').next().unwrap_or(&p.item).to_owned(),
                        path: p
                            .item
                            .split('.')
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                            .split_last()
                            .map_or_else(Vec::new, |(_, rest)| rest.to_vec()),
                        properties: BTreeMap::from([("opcda.type".to_owned(), (*ty).to_owned())]),
                        hints: Default::default(),
                    },
                );
            }
        }
        self.found = found;
        let mut out = declared;
        out.extend(self.found.iter().map(|f| f.channel.clone()));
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
        let items = self.read_points(&points).await?;
        let mut events = Vec::new();
        for ((ch, p), item) in selected.iter().zip(&points).zip(items) {
            let Some(value) = item.value.typed(p.vt) else {
                eprintln!("opc da: {} is not the type its point names", p.item);
                return Err(SourceFailure::Configuration);
            };
            let (_, payload) = kyubi_clr::seal::seal(&value);
            events.push(reading(
                ch.clone(),
                payload.as_bytes().to_vec(),
                item.time_ms,
                Some(quality(item.quality)),
                Some(u32::from(item.quality)),
            ));
        }
        Ok(events)
    }
}

/// Create the server and its group: COM on Windows; elsewhere OPC DA does not exist.
#[cfg(windows)]
fn connect(host: &str, server: &str, update_ms: u32) -> Result<Box<dyn Server>, u32> {
    com::Com::connect(host, server, update_ms).map(|c| Box::new(c) as Box<dyn Server>)
}

/// Create the server and its group: COM on Windows; elsewhere OPC DA does not exist.
#[cfg(not(windows))]
fn connect(_host: &str, _server: &str, _update_ms: u32) -> Result<Box<dyn Server>, u32> {
    eprintln!(
        "opc da: OPC DA is COM, which only Windows has; run this source on a Windows computer"
    );
    // E_NOTIMPL.
    Err(0x8000_4001)
}

#[cfg(test)]
mod tests;
