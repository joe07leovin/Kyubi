//! Modbus TCP write driver (write-v1): one write per approved command, nothing retried.
//!
//! Addresses use the reader's grammar (PLC4X, the `modbus-tcp` namespace), so a write is read
//! back on the very channel it wrote: `0x00001` or `coil:1` (a coil, FC05), `4x00001` or
//! `holding-register:1` (holding registers, FC06 for one, FC16 for several), with an optional
//! `:TYPE` suffix (the target's encoding decides). Numbers are 1-based, as the reader's.
//! Input registers and discrete inputs cannot be written.
//!
//! Outcomes: the device's echo is `Accepted`; a Modbus exception is `Rejected` with its code;
//! no connection is `NotSent(NotConnected)`; no answer in time after sending is `Uncertain`.
use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_adapter_contract::adapter_write::{Declaration, DriverOpen, WRITE_CONTRACT};
use kyubi_adapter_contract::connection_setup::{SetupAdapter, SetupDraft};
use kyubi_command_contract::write::{
    NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome,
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
        fencing: true,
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
}

/// Build the driver for `channel` from the open frame; returns it and its canonical settings.
///
/// # Errors
/// No simulator consent, an endpoint that is not this computer, an address that cannot be
/// written, or invalid settings.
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
    let driver = ModbusWriteDriver {
        endpoint: format!("{host}:{port}"),
        area,
        unit: u8::try_from(number("unit_id")?).map_err(|_| "unit id is 0 to 255")?,
        little_words: draft.values["word_order"] == "little",
        timeout: Duration::from_millis(number("timeout_ms")?),
        target: channel,
        transaction: 0,
    };
    let canonical = serde_json::to_string(&draft.values).map_err(|e| e.to_string())?;
    Ok((driver, canonical))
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
                let words = registers(self.target.encoding, value, self.little_words)?;
                if let [one] = words.as_slice() {
                    let mut pdu = vec![0x06];
                    pdu.extend(at.to_be_bytes());
                    pdu.extend(one.to_be_bytes());
                    return Some(pdu);
                }
                let count = u16::try_from(words.len()).ok()?;
                at.checked_add(count - 1)?;
                let mut pdu = vec![0x10];
                pdu.extend(at.to_be_bytes());
                pdu.extend(count.to_be_bytes());
                pdu.push(u8::try_from(words.len() * 2).ok()?);
                for word in words {
                    pdu.extend(word.to_be_bytes());
                }
                Some(pdu)
            }
        }
    }

    async fn once(&mut self, command: &NativeWrite) -> WriteOutcome {
        if command.target() != &self.target {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        }
        let Some(pdu) = command.scalar().and_then(|v| self.pdu(v)) else {
            return WriteOutcome::NotSent(NotSentReason::InvalidValue);
        };
        let frame = self.request(&pdu);
        let budget = command.timeout().duration().min(self.timeout);
        let connected =
            tokio::time::timeout(budget, tokio::net::TcpStream::connect(&self.endpoint)).await;
        let Ok(Ok(mut stream)) = connected else {
            return WriteOutcome::NotSent(NotSentReason::NotConnected);
        };
        // From here the device may have the write: any doubt is uncertain, never retried.
        if stream.write_all(&frame).await.is_err() {
            return WriteOutcome::Uncertain;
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
            return WriteOutcome::Uncertain;
        };
        if header[..2] != frame[..2] || header[6] != self.unit {
            return WriteOutcome::Uncertain;
        }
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
}

impl WriteDriver for ModbusWriteDriver {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(self.once(command))
    }
}
