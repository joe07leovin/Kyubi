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
    /// A new session: the integrity poll (retained events, then static values), held as the
    /// first poll's answer and the catalog. Its events are confirmed only once sealed.
    async fn start(
        stream: tokio::net::TcpStream,
        source: u16,
        destination: u16,
    ) -> Result<Self, SourceFailure> {
        let mut peer = Self {
            stream,
            source,
            destination,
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
        Ok(peer)
    }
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
            // Events (class 1, 2, 3) always; the integrity poll adds class 0 after them in the
            // same request. An outstation answers events before static values, so an event it
            // still holds from before a disconnect (sent, never confirmed because Kyubi had not
            // sealed it) reaches the log before the newer static value of the same point.
            request.extend([60, 2, 6, 60, 3, 6, 60, 4, 6]);
            if integrity {
                request.extend([60, 1, 6]);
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
        let stream =
            kyubi_plant_source::tcp(&s.values["endpoint"], &policy().map_err(config)?).await?;
        Ok((
            Self::start(stream, link.link_source, link.link_destination).await?,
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod reconnect {
    //! A kill between the outstation's send and Kyubi's seal leaves the event unconfirmed, so
    //! the outstation still holds it when Kyubi connects again. That event is older than the
    //! static value the integrity poll reads, so it must reach the log first.
    use super::*;
    use tokio::net::{TcpListener, TcpStream};

    const MASTER: u16 = 1;
    const OUTSTATION: u16 = 10;
    /// The value the outstation reported in its event before the kill, and the newer one now.
    const BEFORE_KILL: i32 = 541;
    const NOW: i32 = 697;

    fn response(sequence: u8, confirm: bool, objects: &[u8]) -> Vec<u8> {
        let mut application = vec![0xc0 | sequence | if confirm { 0x20 } else { 0 }, 0x81, 0, 0];
        application.extend(objects);
        let mut data = vec![0xc0];
        data.extend(application);
        let mut out = vec![5, 0x64, u8::try_from(data.len() + 5).unwrap(), 0x44];
        out.extend(MASTER.to_le_bytes());
        out.extend(OUTSTATION.to_le_bytes());
        out.extend(codec::crc(&out).to_le_bytes());
        for chunk in data.chunks(16) {
            out.extend(chunk);
            out.extend(codec::crc(chunk).to_le_bytes());
        }
        out
    }

    /// One outstation connection holding one unconfirmed timed event for point 0 (g32v3) and
    /// a newer static value (g30v1). It answers class 0, class 1-3, or both in one request
    /// (events first, as the standard says), and drops the event only on confirmation.
    async fn outstation(listener: TcpListener) {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut retained = true;
        loop {
            let mut header = [0; 10];
            if stream.read_exact(&mut header).await.is_err() {
                return;
            }
            let n = usize::from(header[2] - 5);
            let mut wire = vec![0; n + 2 * n.div_ceil(16)];
            stream.read_exact(&mut wire).await.unwrap();
            let data = codec::blocks(&wire, n).unwrap();
            let app = &data[1..];
            let (sequence, function, asked) = (app[0] & 15, app[1], &app[2..]);
            if function == 0 {
                retained = false;
                continue;
            }
            let classes = asked.chunks(3).map(|o| o[1]).collect::<Vec<_>>();
            let mut objects = vec![];
            let events = retained && classes.contains(&2);
            if events {
                objects.extend([32, 3, 0x17, 1, 0, 1]);
                objects.extend(BEFORE_KILL.to_le_bytes());
                objects.extend(&1_700_000_000_000_i64.to_le_bytes()[..6]);
            }
            if classes.contains(&1) {
                objects.extend([30, 1, 0, 0, 0, 1]);
                objects.extend(NOW.to_le_bytes());
            }
            stream
                .write_all(&response(sequence, events, &objects))
                .await
                .unwrap();
        }
    }

    fn values(events: &[WireEvent]) -> Vec<i64> {
        events
            .iter()
            .filter_map(|e| match e {
                WireEvent::Reading { sample, .. } => {
                    let v: serde_json::Value = serde_json::from_slice(&sample.payload).unwrap();
                    v["value"].as_i64()
                }
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn an_event_retained_across_a_kill_is_delivered_before_the_newer_snapshot() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let far = tokio::spawn(outstation(listener));
        let stream = TcpStream::connect(address).await.unwrap();
        let mut peer = Peer::start(stream, MASTER, OUTSTATION).await.unwrap();
        let selected = vec![DOCUMENTS.channel("analog:0", "json").unwrap()];
        let mut delivered = vec![];
        for _ in 0..3 {
            delivered.extend(values(&peer.poll(&selected).await.unwrap()));
            peer.sealed().await.unwrap();
        }
        drop(peer);
        far.await.unwrap();
        let first_now = delivered.iter().position(|v| *v == i64::from(NOW)).unwrap();
        assert!(
            !delivered[first_now..].contains(&i64::from(BEFORE_KILL)),
            "the event from before the kill came after the newer value: {delivered:?}"
        );
        assert!(
            delivered.contains(&i64::from(BEFORE_KILL)),
            "the retained event was lost: {delivered:?}"
        );
        assert_eq!(
            peer_catalog_after_start().await,
            vec!["analog:0".to_owned()]
        );
    }

    /// The catalog a fresh session reports for browsing is the points the outstation has.
    async fn peer_catalog_after_start() -> Vec<String> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let far = tokio::spawn(outstation(listener));
        let peer = Peer::start(
            TcpStream::connect(address).await.unwrap(),
            MASTER,
            OUTSTATION,
        )
        .await
        .unwrap();
        let catalog = peer.catalog.clone();
        drop(peer);
        far.await.unwrap();
        catalog
    }
}
