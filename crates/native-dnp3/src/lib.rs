//! Read-only plant source. Protocol implementation stays in this package.
use kyubi_plant_source::Documents;
/// Package-owned forms, limits and compatibility.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-dnp3/setup.toml"),
    policy: include_str!("../../../connectors/native-dnp3/policy.toml"),
    versions: include_str!("../../../connectors/native-dnp3/versions.toml"),
    rating: include_str!("../../../connectors/native-dnp3/rating.toml"),
    events: true,
};
/// Standard installed package inventory.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_core::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// Immutable package budgets.
pub fn policy() -> Result<kyubi_plant_source::Policy, String> {
    DOCUMENTS.policy()
}
/// Bounded native source backend.
pub type Native = kyubi_plant_source::Native<Peer>;
/// Serve the existing source exchange; there are no write operations.
pub async fn run(args: &[String]) -> Result<(), String> {
    kyubi_plant_source::serve::<Peer>(args).await
}
mod codec;
use async_trait::async_trait;
use kyubi_core::{
    GapCause, QualityClass, adapter_source::*, adapter_versions::PeerVersion,
    connection_setup::SetupDraft, credentials::CredentialValues,
};
use kyubi_plant_source::{Driver, config, disconnected, reading};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[derive(serde::Deserialize)]
struct Link {
    link_source: u16,
    link_destination: u16,
}
#[derive(Clone, Copy, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Coding {
    FlagBool,
    Unsigned,
    Signed,
    Float32,
    Float64,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Object {
    pub group: u8,
    pub variation: u8,
    pub bytes: usize,
    pub time: bool,
    pub coding: Coding,
    pub kind: String,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Objects {
    public_reference: String,
    pub object: Vec<Object>,
}
impl Objects {
    #[cfg(test)]
    fn parse(text: &str) -> Result<Self, SourceFailure> {
        Self::validate(toml::from_str(text).map_err(config)?)
    }
    fn validate(table: Self) -> Result<Self, SourceFailure> {
        let mut keys = std::collections::BTreeSet::new();
        if table.public_reference.is_empty() || table.object.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        for o in &table.object {
            let data = o
                .bytes
                .checked_sub(1 + if o.time { 6 } else { 0 })
                .ok_or(SourceFailure::Configuration)?;
            let valid = match o.coding {
                Coding::FlagBool => data == 0,
                Coding::Unsigned | Coding::Signed => matches!(data, 1 | 2 | 4 | 8),
                Coding::Float32 => data == 4,
                Coding::Float64 => data == 8,
            };
            if !valid
                || o.kind.is_empty()
                || o.kind.contains(':')
                || !keys.insert((o.group, o.variation))
            {
                return Err(SourceFailure::Configuration);
            }
        }
        Ok(table)
    }
    fn kind(&self, kind: &str) -> bool {
        self.object.iter().any(|o| o.kind == kind)
    }
}
pub(crate) fn object_table() -> Result<Objects, SourceFailure> {
    Objects::validate(
        kyubi_plant_source::document(
            "objects.toml",
            include_str!("../../../connectors/native-dnp3/objects.toml"),
        )
        .map_err(config)?,
    )
}
fn point(value: &str) -> Result<(), SourceFailure> {
    let (kind, index) = value.split_once(':').ok_or(SourceFailure::Configuration)?;
    if !object_table()?.kind(kind) || index.parse::<u16>().is_err() {
        return Err(SourceFailure::Configuration);
    }
    Ok(())
}
/// Read-only DNP3 TCP master. No SELECT/OPERATE/WRITE or unsolicited-mode changes exist.
pub struct Peer {
    stream: tokio::net::TcpStream,
    source: u16,
    destination: u16,
    tx: u8,
    app: u8,
    confirm: Option<u8>,
    initial: Option<(u16, Vec<codec::Value>)>,
    catalog: Vec<String>,
}
impl Peer {
    async fn send(&mut self, application: &[u8]) -> Result<(), SourceFailure> {
        let mut payload = vec![0xc0 | self.tx];
        self.tx = (self.tx + 1) & 63;
        payload.extend(application);
        let frame = codec::frame(self.source, self.destination, &payload)?;
        self.stream.write_all(&frame).await.map_err(disconnected)
    }
    async fn receive(&mut self, sequence: u8) -> Result<(u16, Vec<codec::Value>), SourceFailure> {
        let p = policy().map_err(config)?;
        let mut app = vec![];
        let mut next = None;
        loop {
            let mut header = [0; 10];
            self.stream
                .read_exact(&mut header)
                .await
                .map_err(disconnected)?;
            let n = codec::header(&header, self.source, self.destination)?;
            let mut wire = vec![0; n + 2 * n.div_ceil(16)];
            self.stream
                .read_exact(&mut wire)
                .await
                .map_err(disconnected)?;
            let data = codec::blocks(&wire, n)?;
            let transport = *data.first().ok_or(SourceFailure::Configuration)?;
            if app.is_empty() {
                if transport & 0x40 == 0 {
                    return Err(SourceFailure::Disconnected);
                }
            } else if transport & 0x40 != 0 || next != Some(transport & 63) {
                return Err(SourceFailure::Disconnected);
            }
            next = Some(((transport & 63) + 1) & 63);
            app.extend(&data[1..]);
            if app.len() > p.frame_bytes.get() {
                return Err(SourceFailure::Budget);
            }
            if transport & 0x80 != 0 {
                break;
            }
        }
        if app.len() < 4 || app[0] & 15 != sequence || app[1] != 0x81 {
            return Err(SourceFailure::Disconnected);
        }
        if app[0] & 0xc0 != 0xc0 || app[0] & 0x10 != 0 {
            return Err(SourceFailure::Unsupported);
        }
        let iin = u16::from_le_bytes([app[2], app[3]]);
        if iin & 0x0700 != 0 {
            return Err(SourceFailure::Configuration);
        }
        let values = codec::objects(&app[4..], p.pending.get().saturating_sub(1))?;
        if app[0] & 0x20 != 0 {
            self.confirm = Some(sequence);
        }
        Ok((iin, values))
    }
    async fn query(&mut self, integrity: bool) -> Result<(u16, Vec<codec::Value>), SourceFailure> {
        let timeout = std::time::Duration::from_millis(policy().map_err(config)?.timeout_ms.get());
        tokio::time::timeout(timeout, async {
            let seq = self.app;
            self.app = (self.app + 1) & 15;
            let mut request = vec![0xc0 | seq, 1];
            if integrity {
                request.extend([60, 1, 6]);
            } else {
                request.extend([60, 2, 6, 60, 3, 6, 60, 4, 6]);
            }
            self.send(&request).await?;
            self.receive(seq).await
        })
        .await
        .map_err(|_| SourceFailure::Disconnected)?
    }
    fn events(
        &self,
        iin: u16,
        values: Vec<codec::Value>,
        selected: &[WireChannel],
    ) -> Result<Vec<WireEvent>, SourceFailure> {
        let mut events = vec![];
        // IIN2.3: the outstation's event buffer overflowed, so it discarded values itself.
        if iin & 0x0800 != 0 {
            events.push(WireEvent::Loss {
                cause: GapCause::Overflow.code(),
            });
        }
        for row in values {
            let Some(ch) = selected.iter().find(|ch| ch.address == row.address) else {
                continue;
            };
            let quality = if row.flags & 1 == 0 || row.flags & 6 != 0 {
                QualityClass::Bad
            } else if row.flags & 0x18 != 0 {
                QualityClass::Uncertain
            } else {
                QualityClass::Good
            };
            let payload = kyubi_plant_source::json(
                &serde_json::json!({"address":row.address,"group":row.group,"variation":row.variation,"flags":row.flags,"value":row.value,"wire_hex":kyubi_plant_source::hex(&row.raw),"source_time_ms":row.time}),
                policy().map_err(config)?.frame_bytes.get(),
            )?;
            events.push(reading(
                ch.clone(),
                payload,
                row.time,
                Some(quality.code()),
                Some(u32::from(row.flags)),
            ));
        }
        Ok(events)
    }
}
#[async_trait]
impl Driver for Peer {
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        DOCUMENTS
            .points(s)?
            .iter()
            .map(|p| {
                point(p)?;
                DOCUMENTS.channel(p, "json")
            })
            .collect()
    }
    async fn open(
        s: &SetupDraft,
        c: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        Self::channels(s)?;
        if !c.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        let link: Link =
            kyubi_plant_source::document("policy.toml", DOCUMENTS.policy).map_err(config)?;
        let mut peer = Self {
            stream: kyubi_plant_source::tcp(&s.values["endpoint"], &policy().map_err(config)?)
                .await?,
            source: link.link_source,
            destination: link.link_destination,
            tx: 0,
            app: 0,
            confirm: None,
            initial: None,
            catalog: vec![],
        };
        let initial = peer.query(true).await?;
        peer.catalog = initial
            .1
            .iter()
            .map(|r| r.address.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        peer.initial = Some(initial);
        Ok((
            peer,
            DOCUMENTS.compatibility().map_err(config)?.unannounced(),
        ))
    }
    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure> {
        let (iin, values) = if let Some(initial) = self.initial.take() {
            initial
        } else {
            self.query(false).await?
        };
        let result = self.events(iin, values, selected);
        if result.is_err() {
            // Failed conversion must never authorize receipt of undelivered events.
            self.confirm = None;
        }
        result
    }
    async fn sealed(&mut self) -> Result<(), SourceFailure> {
        // Application confirmation is a protocol delivery receipt, never an alarm acknowledgement.
        // It is sent only once the host reports every event of the response sealed.
        if let Some(seq) = self.confirm.take() {
            self.send(&[0xc0 | seq, 0]).await?;
        }
        Ok(())
    }
    async fn browse(&mut self, _: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        self.catalog
            .iter()
            .map(|p| DOCUMENTS.channel(p, "json"))
            .collect()
    }
}
