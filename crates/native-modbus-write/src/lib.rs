//! Modbus TCP write driver (write-v2): one write per approved command, nothing retried.
//!
//! Addresses use the reader's grammar (PLC4X, the `modbus-tcp` namespace), so a write is read
//! back on the very channel it wrote: `0x00001` or `coil:1` (a coil, FC05), `4x00001` or
//! `holding-register:1` (holding registers, FC06 for one, FC16 for several), with an optional
//! `:TYPE` suffix (the target's encoding decides). Numbers are 1-based, as the reader's.
//! Input registers and discrete inputs cannot be written.
//!
//! Fence (docs/designs/write-ownership.md): with the register-block form the generation,
//! sequence, request and value go out in one FC16 to the block the PLC program reads; the
//! program applies the value only above the pair in its status registers, which this package
//! reads back to tell accepted from refused (`Refused(Stale)`, only while the status still holds
//! the request this package itself had taken last; a status another writer moved since says
//! nothing about this request, so it is `Uncertain`). A PLC that forgets its status
//! on restart is seen restarted through its restart signal and takes nothing until re-seeded.
//!
//! Conditional write (the profile's `fence_conditional`): the same block also carries the value
//! the point is expected to hold and the point's tolerance, and the program applies the new value
//! only while the point holds the expected one; a 13th status register says why it refused
//! ([`REFUSED_STALE`] or [`REFUSED_MOVED`]), so a moved point is `Refused(Moved)`.
//!
//! Outcomes: the device's echo is `Accepted`; a Modbus exception is `Rejected` with its code;
//! no connection is `NotSent(NotConnected)`; no answer in time after sending is `Uncertain`.
use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_adapter_contract::adapter_write::{Declaration, DriverOpen, WRITE_CONTRACT};
use kyubi_adapter_contract::connection_setup::{SetupAdapter, SetupDraft};
use kyubi_command_contract::write::{
    Expected, FencePair, Fencing, Keeps, NativeStatus, NativeWrite, NotSentReason, Refusal,
    WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_core::{BoxFuture, PayloadEncoding, ScalarValue, SourceChannel};
use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SETUP: &str = include_str!("../../../connectors/native-modbus-write/setup.toml");
const POLICY: &str = include_str!("../../../connectors/native-modbus-write/policy.toml");
/// The settings document table this package reads.
pub const TABLE: &str = "modbus_write";

/// Package-owned bounds.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Adapter id of the channels written (the reader's namespace).
    pub adapter: String,
    /// Protocols named in the manifest.
    pub protocols: Vec<String>,
    /// Worker threads.
    pub runtime_threads: NonZeroUsize,
    /// Pipe frame bound.
    pub frame_bytes: NonZeroUsize,
    /// Open wait.
    pub open_ms: NonZeroU64,
}

/// The package policy.
///
/// # Errors
/// The shipped policy file is invalid.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(POLICY).map_err(|error| error.to_string())
}

fn setup() -> Result<SetupAdapter, String> {
    let setup: SetupAdapter = toml::from_str(SETUP).map_err(|error| error.to_string())?;
    setup.validate()?;
    Ok(setup)
}

/// The installation manifest for exact artifact bytes.
///
/// # Errors
/// The shipped declarations are invalid.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let policy = policy()?;
    let mut manifest = AdapterManifest::native(
        setup()?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        WRITE_CONTRACT,
        ResourceKind::Write,
    )
    .map_err(|error| error.to_string())?;
    manifest.protocols = policy.protocols;
    manifest.command = Some(Declaration {
        adapter: Some(policy.adapter),
        frame_bytes: policy.frame_bytes,
        open_ms: policy.open_ms,
    });
    Ok(manifest)
}

/// What a writable address names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// A coil (FC05).
    Coil(u16),
    /// Holding registers starting here (FC06 or FC16).
    Holding(u16),
    /// Input registers starting here: read only (a restart signal).
    Input(u16),
}

/// Parse a writable address in the reader's grammar; `None` for anything else.
pub fn area(address: &str) -> Option<Area> {
    let (place, _type) = address.split_once(':').map_or((address, None), |(p, t)| {
        // `coil:1` and `holding-register:1:INT` put the number after the first colon.
        (p, Some(t))
    });
    let (kind, number) = match place {
        "coil" | "holding-register" => {
            let rest = _type?;
            let number = rest.split(':').next()?;
            (if place == "coil" { 0 } else { 4 }, number)
        }
        _ if place.len() > 2 && (place.starts_with("0x") || place.starts_with("4x")) => {
            (if place.starts_with("0x") { 0 } else { 4 }, &place[2..])
        }
        _ => return None,
    };
    let number: u32 = number.parse().ok().filter(|n| (1..=65_536).contains(n))?;
    let offset = u16::try_from(number - 1).ok()?;
    Some(if kind == 0 {
        Area::Coil(offset)
    } else {
        Area::Holding(offset)
    })
}

/// The registers (big-endian words) a typed value takes in an encoding; `None` when the
/// encoding is not a number a register holds.
pub fn registers(
    encoding: PayloadEncoding,
    value: ScalarValue,
    little_words: bool,
) -> Option<Vec<u16>> {
    use PayloadEncoding as E;
    use ScalarValue as S;
    let bytes: Vec<u8> = match (encoding, value) {
        (E::Bool, S::Boolean(v)) => vec![0, u8::from(v)],
        (E::I8, S::Signed(v)) => i16::from(i8::try_from(v).ok()?).to_be_bytes().to_vec(),
        (E::U8, S::Unsigned(v)) => u16::from(u8::try_from(v).ok()?).to_be_bytes().to_vec(),
        (E::I16Be, S::Signed(v)) => i16::try_from(v).ok()?.to_be_bytes().to_vec(),
        (E::U16Be, S::Unsigned(v)) => u16::try_from(v).ok()?.to_be_bytes().to_vec(),
        (E::I32Be, S::Signed(v)) => i32::try_from(v).ok()?.to_be_bytes().to_vec(),
        (E::U32Be, S::Unsigned(v)) => u32::try_from(v).ok()?.to_be_bytes().to_vec(),
        (E::I64Be, S::Signed(v)) => v.to_be_bytes().to_vec(),
        (E::U64Be, S::Unsigned(v)) => v.to_be_bytes().to_vec(),
        (E::F32Be, S::Float32(v)) => v.to_be_bytes().to_vec(),
        (E::F64Be, S::Float64(v)) => v.to_be_bytes().to_vec(),
        _ => return None,
    };
    let mut words: Vec<u16> = bytes
        .chunks(2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .collect();
    if little_words {
        words.reverse();
    }
    Some(words)
}

/// Registers the fence takes in the block and in the status: generation, sequence and request,
/// four registers (64 bits, high word first) each.
pub const FENCE_REGISTERS: u16 = 12;

/// What a conditional block's 13th status register holds after the PLC program refused a
/// block for its pair.
pub const REFUSED_STALE: u16 = 1;
/// What it holds after the program refused a block because the point did not hold the value
/// the block expected.
pub const REFUSED_MOVED: u16 = 2;

/// The fence forms this package offers.
pub const FORMS: &[&str] = &["register-block"];

/// A point's register-block fence (docs/designs/write-ownership.md, section 1): the PLC program
/// reads the block written in one request (FC16), applies the value to the point only when the
/// pair is above the one in its status (or the request is the one there), and keeps the pair it
/// took in the status registers.
#[derive(Debug, Clone)]
struct Fence {
    block: u16,
    status: u16,
    keeps: Keeps,
    /// The block carries the expected value and tolerance before the value (a conditional
    /// write), and the status a 13th register with the refusal's reason.
    conditional: bool,
    /// Where the PLC counts its starts, and the file this package keeps the last seen count in.
    restart: Option<(Area, Option<std::path::PathBuf>)>,
    /// The start count last seen with an accepted request or seed (memory when no state folder).
    seen_start: Option<u16>,
    /// The pair and request the status held when this package last saw a request of its own
    /// taken: while the status still holds it, no other writer moved it since.
    taken: Option<(FencePair, u64)>,
}

/// One driver for one writable point.
#[derive(Debug)]
pub struct ModbusWriteDriver {
    endpoint: String,
    target: SourceChannel,
    area: Area,
    unit: u8,
    little_words: bool,
    timeout: Duration,
    transaction: u16,
    fence: Option<Fence>,
    fencing: Fencing,
    /// The tags its requests travel as (`None`: no random key; no fenced write goes).
    tags: Option<kyubi_write_process::fence::Tags>,
}

/// A register address in the reader's grammar that names one holding register (or, for a
/// restart signal, an input register too).
fn register(address: &str, input_allowed: bool) -> Result<Area, String> {
    let input = address.starts_with("3x") || address.starts_with("input-register:");
    if input && input_allowed {
        let holding =
            address
                .replacen("3x", "4x", 1)
                .replacen("input-register:", "holding-register:", 1);
        return match area(&holding) {
            Some(Area::Holding(at)) => Ok(Area::Input(at)),
            _ => Err(format!("{address} is not a register")),
        };
    }
    match area(address) {
        Some(Area::Holding(at)) => Ok(Area::Holding(at)),
        _ => Err(format!("{address} is not a holding register")),
    }
}

fn fence(
    values: &BTreeMap<String, String>,
    point: Area,
    state: &str,
) -> Result<(Option<Fence>, Fencing), String> {
    let restart = values["restart_signal"].trim();
    let fencing = kyubi_write_process::fence::declare(
        values["fence_form"].trim(),
        FORMS,
        values["fence_keeps"].trim(),
        !restart.is_empty(),
    )?;
    let conditional = match values["fence_conditional"].trim() {
        "" | "no" => false,
        "yes" => true,
        other => return Err(format!("unknown conditional write setting {other}")),
    };
    let Fencing::Fenced { keeps, .. } = &fencing else {
        if conditional {
            return Err(
                "a conditional write rides in the fence block: it needs the register-block form"
                    .into(),
            );
        }
        return Ok((None, fencing));
    };
    if matches!(point, Area::Coil(_)) {
        return Err("a coil cannot be fenced: its write carries one bit".into());
    }
    let Area::Holding(block) = register(values["fence_block"].trim(), false)? else {
        return Err("the fence block must be holding registers".into());
    };
    let Area::Holding(status) = register(values["fence_status"].trim(), false)? else {
        return Err("the fence status must be holding registers".into());
    };
    if block.checked_add(FENCE_REGISTERS).is_none()
        || status.checked_add(FENCE_REGISTERS + 1).is_none()
    {
        return Err("the fence block or status runs past the last register".into());
    }
    let restart = match keeps {
        Keeps::Retentive => None,
        Keeps::Reseed => Some((
            register(restart, true)?,
            (!state.is_empty()).then(|| std::path::Path::new(state).join("restart-signal")),
        )),
    };
    let seen_start = match &restart {
        Some((_, Some(file))) => match std::fs::read_to_string(file) {
            Ok(text) => Some(
                text.trim()
                    .parse()
                    .map_err(|_| format!("the kept start count {} is damaged", file.display()))?,
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("the kept start count cannot be read: {e}")),
        },
        _ => None,
    };
    Ok((
        Some(Fence {
            block,
            status,
            keeps: *keeps,
            conditional,
            restart,
            seen_start,
            taken: None,
        }),
        fencing,
    ))
}

/// Build the driver for `channel` from the open frame; returns it and its canonical settings.
///
/// # Errors
/// No simulator consent, an endpoint that is not this computer, an address that cannot be
/// written, or invalid settings (a fence form without its registers among them).
pub fn open(
    channel: SourceChannel,
    open: &DriverOpen,
) -> Result<(ModbusWriteDriver, String), String> {
    if !open.acknowledge_insecure {
        return Err("Modbus has no security: it needs explicit simulator consent".into());
    }
    let (host, port) = open
        .endpoint
        .rsplit_once(':')
        .and_then(|(host, port)| Some((host, port.parse::<u16>().ok()?)))
        .filter(|(_, port)| *port != 0)
        .ok_or("endpoint must be host:port")?;
    // Simulators only for now: the device must be on this computer.
    if !matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]") {
        return Err("writes go only to a simulator on this computer (loopback) for now".into());
    }
    let area = area(channel.address.as_str())
        .ok_or("this address cannot be written (coils and holding registers only)")?;
    if matches!(area, Area::Coil(_)) && channel.encoding != PayloadEncoding::Bool {
        return Err("a coil holds a boolean".into());
    }
    let document: toml::Table = toml::from_str(open.document.as_deref().unwrap_or_default())
        .map_err(|_| "settings document is not TOML")?;
    let empty = toml::Table::new();
    let table = document
        .get(TABLE)
        .and_then(toml::Value::as_table)
        .unwrap_or(&empty);
    let setup = setup()?;
    if let Some(unknown) = table
        .keys()
        .find(|k| !setup.fields.iter().any(|f| &f.id == *k))
    {
        return Err(format!("unknown setting {unknown}"));
    }
    let mut values = BTreeMap::new();
    for field in &setup.fields {
        let value = match table.get(&field.id) {
            Some(toml::Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => field.default.clone().unwrap_or_default(),
        };
        values.insert(field.id.clone(), value);
    }
    let draft = SetupDraft {
        adapter: setup.id.clone(),
        values,
    };
    setup
        .validate_draft_details(&draft)
        .map_err(|e| e.to_string())?;
    let number = |id: &str| {
        draft.values[id]
            .parse::<u64>()
            .map_err(|_| format!("{id} is not a number"))
    };
    let (fence, fencing) = fence(&draft.values, area, &open.state)?;
    let driver = ModbusWriteDriver {
        endpoint: format!("{host}:{port}"),
        area,
        unit: u8::try_from(number("unit_id")?).map_err(|_| "unit id is 0 to 255")?,
        little_words: draft.values["word_order"] == "little",
        timeout: Duration::from_millis(number("timeout_ms")?),
        target: channel,
        transaction: 0,
        fence,
        fencing,
        tags: kyubi_write_process::fence::Tags::random(),
    };
    let canonical = serde_json::to_string(&draft.values).map_err(|e| e.to_string())?;
    Ok((driver, canonical))
}

/// Why an exchange gave no answer.
enum Failed {
    /// Nothing reached the device.
    NotSent(NotSentReason),
    /// The request left; no usable answer came.
    Uncertain,
}

fn words_of(value: u64) -> [u16; 4] {
    let b = value.to_be_bytes();
    [
        u16::from_be_bytes([b[0], b[1]]),
        u16::from_be_bytes([b[2], b[3]]),
        u16::from_be_bytes([b[4], b[5]]),
        u16::from_be_bytes([b[6], b[7]]),
    ]
}

/// The 12 fence registers for a pair and a request tag.
pub fn fence_words(fence: FencePair, request: u64) -> Vec<u16> {
    let mut words = Vec::with_capacity(usize::from(FENCE_REGISTERS));
    words.extend(words_of(fence.generation));
    words.extend(words_of(fence.sequence));
    words.extend(words_of(request));
    words
}

/// The pair and request tag 12 fence registers hold; `None` for fewer.
pub fn fence_of(words: &[u16]) -> Option<(FencePair, u64)> {
    let number = |at: usize| {
        let part = words.get(at..at + 4)?;
        Some(part.iter().fold(0_u64, |n, w| (n << 16) | u64::from(*w)))
    };
    Some((
        FencePair {
            generation: number(0)?,
            sequence: number(4)?,
        },
        number(8)?,
    ))
}

fn write_registers(at: u16, words: &[u16]) -> Option<Vec<u8>> {
    let count = u16::try_from(words.len()).ok()?;
    at.checked_add(count.checked_sub(1)?)?;
    let mut pdu = vec![0x10];
    pdu.extend(at.to_be_bytes());
    pdu.extend(count.to_be_bytes());
    pdu.push(u8::try_from(words.len() * 2).ok()?);
    for word in words {
        pdu.extend(word.to_be_bytes());
    }
    Some(pdu)
}

fn read_registers(area: Area, count: u16) -> Vec<u8> {
    let (code, at) = match area {
        Area::Input(at) => (0x04, at),
        Area::Holding(at) | Area::Coil(at) => (0x03, at),
    };
    let mut pdu = vec![code];
    pdu.extend(at.to_be_bytes());
    pdu.extend(count.to_be_bytes());
    pdu
}

impl ModbusWriteDriver {
    fn request(&mut self, pdu: &[u8]) -> Vec<u8> {
        self.transaction = self.transaction.wrapping_add(1);
        let length = u16::try_from(pdu.len() + 1).unwrap_or(u16::MAX);
        let mut frame = Vec::with_capacity(7 + pdu.len());
        frame.extend(self.transaction.to_be_bytes());
        frame.extend(0_u16.to_be_bytes());
        frame.extend(length.to_be_bytes());
        frame.push(self.unit);
        frame.extend(pdu);
        frame
    }

    fn words(&self, value: ScalarValue) -> Option<Vec<u16>> {
        registers(self.target.encoding, value, self.little_words)
    }

    fn pdu(&self, value: ScalarValue) -> Option<Vec<u8>> {
        match self.area {
            Area::Coil(at) => {
                let ScalarValue::Boolean(on) = value else {
                    return None;
                };
                let mut pdu = vec![0x05];
                pdu.extend(at.to_be_bytes());
                pdu.extend(if on { [0xFF, 0x00] } else { [0x00, 0x00] });
                Some(pdu)
            }
            Area::Holding(at) => {
                let words = self.words(value)?;
                if let [one] = words.as_slice() {
                    let mut pdu = vec![0x06];
                    pdu.extend(at.to_be_bytes());
                    pdu.extend(one.to_be_bytes());
                    return Some(pdu);
                }
                write_registers(at, &words)
            }
            Area::Input(_) => None,
        }
    }

    async fn connect(&self, budget: Duration) -> Result<tokio::net::TcpStream, Failed> {
        match tokio::time::timeout(budget, tokio::net::TcpStream::connect(&self.endpoint)).await {
            Ok(Ok(stream)) => Ok(stream),
            _ => Err(Failed::NotSent(NotSentReason::NotConnected)),
        }
    }

    /// One request and its answer's body (function code first). From the moment it is sent,
    /// any doubt is uncertain, never retried.
    async fn exchange(
        &mut self,
        stream: &mut tokio::net::TcpStream,
        pdu: &[u8],
        budget: Duration,
    ) -> Result<Vec<u8>, Failed> {
        let frame = self.request(pdu);
        if stream.write_all(&frame).await.is_err() {
            return Err(Failed::Uncertain);
        }
        let mut header = [0_u8; 7];
        let answer = tokio::time::timeout(budget, async {
            stream.read_exact(&mut header).await?;
            let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
            let mut body = vec![0_u8; length.saturating_sub(1).min(260)];
            stream.read_exact(&mut body).await?;
            Ok::<_, std::io::Error>(body)
        })
        .await;
        let Ok(Ok(body)) = answer else {
            return Err(Failed::Uncertain);
        };
        if header[..2] != frame[..2] || header[6] != self.unit || body.is_empty() {
            return Err(Failed::Uncertain);
        }
        Ok(body)
    }

    /// A write request's answer: the echo is accepted, an exception rejected with its code.
    fn answer(pdu: &[u8], body: &[u8]) -> WriteOutcome {
        match body.first() {
            Some(&code) if code == pdu[0] | 0x80 => WriteOutcome::Rejected(NativeStatus::new(
                u32::from(body.get(1).copied().unwrap_or(0)),
            )),
            // FC05 and FC06 echo the request; FC16 answers address and count.
            Some(&code) if code == pdu[0] && body.len() >= 5 && body[1..5] == pdu[1..5] => {
                WriteOutcome::Accepted(NativeStatus::new(0))
            }
            _ => WriteOutcome::Uncertain,
        }
    }

    /// `count` registers read at `area`, or why not (an exception is uncertain here: the write
    /// before it may have been taken).
    async fn read(
        &mut self,
        stream: &mut tokio::net::TcpStream,
        area: Area,
        count: u16,
        budget: Duration,
    ) -> Result<Vec<u16>, Failed> {
        let pdu = read_registers(area, count);
        let body = self.exchange(stream, &pdu, budget).await?;
        let bytes = usize::from(count) * 2;
        if body.first() != Some(&pdu[0]) || body.get(1).map(|n| usize::from(*n)) != Some(bytes) {
            return Err(Failed::Uncertain);
        }
        let data = body.get(2..2 + bytes).ok_or(Failed::Uncertain)?;
        Ok(data
            .chunks(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect())
    }

    /// The PLC's start count now, or `NotSent(Reseed)` when it started since this package last
    /// saw it (or this package never saw it).
    async fn started(
        &mut self,
        stream: &mut tokio::net::TcpStream,
        budget: Duration,
    ) -> Result<Option<u16>, WriteOutcome> {
        let Some((signal, seen)) = self
            .fence
            .as_ref()
            .and_then(|f| Some((f.restart.as_ref()?.0, f.seen_start)))
        else {
            return Ok(None);
        };
        match self.read(stream, signal, 1, budget).await {
            Ok(words) => match words.first() {
                Some(now) if Some(*now) == seen => Ok(Some(*now)),
                Some(_) => Err(WriteOutcome::NotSent(NotSentReason::Reseed)),
                None => Err(WriteOutcome::NotSent(NotSentReason::NotConnected)),
            },
            // Only a read so far: nothing was written.
            Err(_) => Err(WriteOutcome::NotSent(NotSentReason::NotConnected)),
        }
    }

    fn keep_start(&mut self, count: u16) {
        let Some(fence) = self.fence.as_mut() else {
            return;
        };
        fence.seen_start = Some(count);
        if let Some((_, Some(file))) = &fence.restart
            && let Err(e) = kyubi_fs::save(file, count.to_string().as_bytes())
        {
            // Not kept: the next start of this package asks for a re-seed, never less.
            eprintln!("the start count cannot be kept: {e}");
        }
    }

    /// The words a conditional block carries before the value: the expected value in the
    /// point's registers, then the tolerance (an `f64`'s bits, four registers).
    fn condition(&self, expect: Expected) -> Option<Vec<u16>> {
        let value =
            kyubi_command_contract::command::value::scalar(self.target.encoding, expect.value)?;
        let mut words = self.words(value)?;
        words.extend(words_of(expect.tolerance().to_bits()));
        Some(words)
    }

    /// Write the fence block (and the value, unless it is a seed) in one request, then read the
    /// status the PLC program keeps: accepted only when it holds this pair and request.
    async fn fenced(
        &mut self,
        fence: FencePair,
        request: u64,
        value: Option<Vec<u16>>,
        budget: Duration,
    ) -> WriteOutcome {
        let Some((block, status, conditional)) = self
            .fence
            .as_ref()
            .map(|f| (f.block, f.status, f.conditional))
        else {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        };
        let seed = value.is_none();
        let mut words = fence_words(fence, request);
        words.extend(value.unwrap_or_default());
        let Some(pdu) = write_registers(block, &words) else {
            return WriteOutcome::NotSent(NotSentReason::InvalidValue);
        };
        let mut stream = match self.connect(budget).await {
            Ok(stream) => stream,
            Err(Failed::NotSent(reason)) => return WriteOutcome::NotSent(reason),
            Err(Failed::Uncertain) => return WriteOutcome::Uncertain,
        };
        let start = if seed {
            // A seed takes the count as it is now: the restart it answers.
            let signal = self
                .fence
                .as_ref()
                .and_then(|f| f.restart.as_ref().map(|(signal, _)| *signal));
            match signal {
                Some(signal) => match self.read(&mut stream, signal, 1, budget).await {
                    Ok(words) => words.first().copied(),
                    Err(_) => return WriteOutcome::NotSent(NotSentReason::NotConnected),
                },
                None => return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget),
            }
        } else {
            match self.started(&mut stream, budget).await {
                Ok(start) => start,
                Err(outcome) => return outcome,
            }
        };
        let body = match self.exchange(&mut stream, &pdu, budget).await {
            Ok(body) => body,
            Err(_) => return WriteOutcome::Uncertain,
        };
        let written = Self::answer(&pdu, &body);
        if !matches!(written, WriteOutcome::Accepted(_)) {
            return written;
        }
        let count = FENCE_REGISTERS + u16::from(conditional);
        let (kept, why) = match self
            .read(&mut stream, Area::Holding(status), count, budget)
            .await
        {
            Ok(words) => (
                fence_of(&words),
                words.get(usize::from(FENCE_REGISTERS)).copied(),
            ),
            Err(_) => return WriteOutcome::Uncertain,
        };
        // Taken when the status holds this request: a repeat of it under another pair is
        // answered as the first one was. A seed is taken when the status holds its pair.
        let taken = kept.is_some_and(|(pair, tag)| {
            tag == request && (request != kyubi_write_process::fence::SEED_TAG || pair == fence)
        });
        let ours = self.fence.as_ref().and_then(|f| f.taken);
        if !taken {
            // Refused only when the status still holds what this package had taken last: the
            // program refused this block. Another request's status (another writer, or one
            // that took this block's value and moved on) says nothing of this one.
            if kept.is_none() || kept != ours {
                return WriteOutcome::Uncertain;
            }
            return WriteOutcome::Refused(if conditional && why == Some(REFUSED_MOVED) {
                Refusal::Moved
            } else {
                Refusal::Stale
            });
        }
        if let Some(fence) = self.fence.as_mut() {
            fence.taken = kept;
        }
        if let Some(count) = start {
            self.keep_start(count);
        }
        written
    }

    async fn once(&mut self, command: &NativeWrite) -> WriteOutcome {
        if command.target() != &self.target {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        }
        let budget = command.timeout().duration().min(self.timeout);
        if let Some(fence) = &self.fence {
            let conditional = fence.conditional;
            let Some(mut words) = command.scalar().and_then(|v| self.words(v)) else {
                return WriteOutcome::NotSent(NotSentReason::InvalidValue);
            };
            if conditional {
                // The program reads the condition before the value: a write without one is
                // not sent (the gateway always carries one to a conditional point).
                let Some(mut condition) = command.expect().and_then(|e| self.condition(e)) else {
                    return WriteOutcome::NotSent(NotSentReason::InvalidValue);
                };
                condition.append(&mut words);
                words = condition;
            }
            let Some(request) = self.tags.as_ref().map(|t| t.tag(command.id().as_str())) else {
                return WriteOutcome::NotSent(NotSentReason::Fenced);
            };
            return self
                .fenced(command.fence(), request, Some(words), budget)
                .await;
        }
        let Some(pdu) = command.scalar().and_then(|v| self.pdu(v)) else {
            return WriteOutcome::NotSent(NotSentReason::InvalidValue);
        };
        let mut stream = match self.connect(budget).await {
            Ok(stream) => stream,
            Err(Failed::NotSent(reason)) => return WriteOutcome::NotSent(reason),
            Err(Failed::Uncertain) => return WriteOutcome::Uncertain,
        };
        match self.exchange(&mut stream, &pdu, budget).await {
            Ok(body) => Self::answer(&pdu, &body),
            Err(_) => WriteOutcome::Uncertain,
        }
    }

    async fn seed(&mut self, fence: FencePair, timeout: WriteTimeout) -> WriteOutcome {
        if self.fence.as_ref().is_none_or(|f| f.keeps != Keeps::Reseed) {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        }
        let budget = timeout.duration().min(self.timeout);
        self.fenced(fence, kyubi_write_process::fence::SEED_TAG, None, budget)
            .await
    }
}

impl WriteDriver for ModbusWriteDriver {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(self.once(command))
    }
    fn fencing(&self) -> Fencing {
        self.fencing.clone()
    }
    fn conditional(&self) -> bool {
        self.fence.as_ref().is_some_and(|f| f.conditional)
    }
    fn reseed(&mut self, fence: FencePair, timeout: WriteTimeout) -> BoxFuture<'_, WriteOutcome> {
        Box::pin(self.seed(fence, timeout))
    }
}
