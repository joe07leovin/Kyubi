//! Identity first, then a careful probe. Modbus device identification (function 43, MEI type
//! 14, the basic objects: vendor, product code, revision) is read when the device answers it;
//! a requested range is read a few rounds at a bounded pace. What comes back is source metadata
//! (browse names): the engine proposes a device pack, types and orders from it, and a person
//! confirms. Both requests are reads.
use super::{Batch, Framing, Peer, Point, Table, policy};
use kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel;
use kyubi_adapter_contract::adapter_source::SourceFailure;
use kyubi_plant_source::{config, disconnected};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The device identification request (Modbus TCP): function 43, MEI 14, basic objects from 0.
pub fn identification_request(transaction: u16, unit: u8) -> Vec<u8> {
    let mut out = transaction.to_be_bytes().to_vec();
    out.extend([0, 0, 0, 5, unit, 0x2B, 0x0E, 0x01, 0x00]);
    out
}

/// The objects of a device identification reply (id to text).
///
/// # Errors
/// The reply is an exception or not a well-formed identification.
pub fn identification(pdu: &[u8]) -> Result<BTreeMap<u8, String>, SourceFailure> {
    if pdu.len() < 7 || pdu[0] != 0x2B || pdu[1] != 0x0E {
        return Err(SourceFailure::Configuration);
    }
    let count = usize::from(pdu[6]);
    let mut at = 7;
    let mut out = BTreeMap::new();
    for _ in 0..count {
        let id = *pdu.get(at).ok_or(SourceFailure::Disconnected)?;
        let len = usize::from(*pdu.get(at + 1).ok_or(SourceFailure::Disconnected)?);
        let text = pdu
            .get(at + 2..at + 2 + len)
            .ok_or(SourceFailure::Disconnected)?;
        out.insert(id, String::from_utf8_lossy(text).trim().to_owned());
        at += 2 + len;
    }
    Ok(out)
}

/// A probe request: `unit/table/start/count` (registers or bits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Probe {
    /// Unit.
    pub unit: u8,
    /// Table.
    pub table: Table,
    /// First register.
    pub start: u16,
    /// How many.
    pub count: u16,
}

impl Probe {
    /// Parse a probe request within the policy's bound.
    ///
    /// # Errors
    /// Not a probe, or more registers than the policy allows.
    pub fn parse(text: &str, most: u32) -> Result<Self, SourceFailure> {
        let p: Vec<&str> = text.split('/').collect();
        if p.len() != 4 {
            return Err(SourceFailure::Configuration);
        }
        let kind = if matches!(p[1], "coil" | "discrete") {
            "bool"
        } else {
            "uint16"
        };
        let first = Point::parse(&format!("{}/{}/{}/{kind}", p[0], p[1], p[2]))?;
        let count: u16 = p[3].parse().map_err(config)?;
        if count == 0
            || u32::from(count) > most
            || u32::from(first.register) + u32::from(count) > 65_536
        {
            return Err(SourceFailure::Configuration);
        }
        Ok(Self {
            unit: first.unit,
            table: first.table,
            start: first.register,
            count,
        })
    }
}

impl Peer {
    /// The device's identification objects, when it answers (Modbus TCP framing only; an
    /// RTU gateway's reply has no length to bound it by).
    ///
    /// # Errors
    /// The device does not answer in time or answers something else.
    pub async fn identify(&mut self, unit: u8) -> Result<BTreeMap<u8, String>, SourceFailure> {
        if self.framing != Framing::Tcp {
            return Err(SourceFailure::Configuration);
        }
        let p = policy().map_err(config)?;
        self.transaction = self.transaction.wrapping_add(1);
        let frame = identification_request(self.transaction, unit);
        let transaction = self.transaction;
        let stream = &mut self.stream;
        tokio::time::timeout(Duration::from_millis(p.timeout_ms.get()), async {
            stream.write_all(&frame).await.map_err(disconnected)?;
            let mut header = [0u8; 7];
            stream.read_exact(&mut header).await.map_err(disconnected)?;
            let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
            if u16::from_be_bytes([header[0], header[1]]) != transaction
                || header[6] != unit
                || !(2..=254).contains(&length)
            {
                return Err(SourceFailure::Disconnected);
            }
            let mut pdu = vec![0; length - 1];
            stream.read_exact(&mut pdu).await.map_err(disconnected)?;
            identification(&pdu)
        })
        .await
        .map_err(|_| SourceFailure::Disconnected)?
    }

    /// Read a range `rounds` times, pausing between reads: each round the range's words (or
    /// bits as 0/1), or `None` when the device refused it.
    ///
    /// # Errors
    /// The connection is lost.
    pub async fn probe(&mut self, probe: Probe) -> Result<Vec<Option<Vec<u16>>>, SourceFailure> {
        let limits = self.limits;
        let step = if probe.table == Table::Coil || probe.table == Table::Discrete {
            limits.max_bits
        } else {
            limits.max_registers
        };
        let mut rounds = Vec::new();
        // One read per tick: the probe never asks faster than the policy's pause.
        let pause = Duration::from_millis(limits.probe_pause_ms.max(1));
        let mut pace = tokio::time::interval_at(tokio::time::Instant::now() + pause, pause);
        for _ in 0..limits.probe_rounds {
            let mut words = Vec::with_capacity(usize::from(probe.count));
            let mut refused = false;
            let mut at = probe.start;
            let end = u32::from(probe.start) + u32::from(probe.count);
            while u32::from(at) < end {
                let count =
                    u16::try_from((end - u32::from(at)).min(u32::from(step))).unwrap_or(step);
                let batch = Batch {
                    unit: probe.unit,
                    table: probe.table,
                    start: at,
                    count,
                    members: vec![],
                };
                match self.read(&batch).await {
                    Ok(data) if probe.table == Table::Coil || probe.table == Table::Discrete => {
                        words.extend(
                            (0..usize::from(count)).map(|i| u16::from(data[i / 8] >> (i % 8) & 1)),
                        );
                    }
                    Ok(data) => words.extend(
                        data.as_chunks::<2>()
                            .0
                            .iter()
                            .map(|w| u16::from_be_bytes(*w)),
                    ),
                    Err(SourceFailure::Configuration) => refused = true,
                    Err(e) => return Err(e),
                }
                at = at.saturating_add(count);
                pace.tick().await;
                if at == u16::MAX {
                    break;
                }
            }
            rounds.push((!refused).then_some(words));
        }
        Ok(rounds)
    }
}

/// What a probe found, as browse names: each register present in every round, with the values
/// it held and the device's identification, for the engine to propose from.
pub fn found(
    probe: Probe,
    identity: &BTreeMap<u8, String>,
    rounds: &[Option<Vec<u16>>],
) -> Result<Vec<DiscoveredChannel>, SourceFailure> {
    let table = match probe.table {
        Table::Coil => "coil",
        Table::Discrete => "discrete",
        Table::Holding => "holding",
        Table::Input => "input",
    };
    let kind = if probe.table == Table::Coil || probe.table == Table::Discrete {
        "bool"
    } else {
        "uint16"
    };
    let mut out = Vec::new();
    for i in 0..usize::from(probe.count) {
        let Some(values) = rounds
            .iter()
            .map(|r| r.as_ref()?.get(i).copied())
            .collect::<Option<Vec<u16>>>()
        else {
            continue;
        };
        let register = probe
            .start
            .saturating_add(u16::try_from(i).unwrap_or(u16::MAX));
        let address = format!("{}/{table}/{register}/{kind}", probe.unit);
        let channel = super::DOCUMENTS.channel(&address, Point::parse(&address)?.encoding())?;
        let mut properties = BTreeMap::new();
        properties.insert(
            "probe.values".to_owned(),
            values
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(","),
        );
        for (id, key) in [
            (0u8, "identity.vendor"),
            (1, "identity.product_code"),
            (2, "identity.revision"),
        ] {
            if let Some(v) = identity.get(&id) {
                properties.insert(key.to_owned(), v.clone());
            }
        }
        out.push(DiscoveredChannel {
            channel,
            name: address.clone(),
            display_name: address,
            path: vec![format!("unit {}", probe.unit), table.to_owned()],
            properties,
            hints: Default::default(),
        });
    }
    Ok(out)
}
