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
/// DNP3 objects on the shared translation port.
pub mod language;
use async_trait::async_trait;
use kyubi_core::{
    GapCause, adapter_source::*, adapter_versions::PeerVersion, connection_setup::SetupDraft,
    credentials::CredentialValues,
};
use kyubi_plant_source::{Driver, config, disconnected, reading};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[derive(serde::Deserialize)]
struct Link {
    link_source: u16,
    link_destination: u16,
}
#[derive(Clone, Copy, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Coding {
    FlagBool,
    Unsigned,
    Signed,
    Float32,
    Float64,
}
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Object {
    pub group: u8,
    pub variation: u8,
    pub bytes: usize,
    pub time: bool,
    pub coding: Coding,
    pub kind: String,
}
#[derive(Debug, serde::Deserialize)]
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
            request.extend(language::classes()?.request(integrity));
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
        let language = language::ObjectLanguage::load()?;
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
            let model = language.model(&row)?;
            events.push(reading(
                ch.clone(),
                model.value.get().as_bytes().to_vec(),
                model.time_ms,
                model.quality,
                model.status,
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod golden_tests {
    use super::*;

    async fn peer() -> (Peer, tokio::net::TcpStream) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = tokio::net::TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (server, _) = listener.accept().await.unwrap();
        (
            Peer {
                stream: client,
                source: 1,
                destination: 10,
                tx: 0,
                app: 0,
                confirm: None,
                initial: None,
                catalog: vec![],
            },
            server,
        )
    }

    /// Objects in every reviewed group and variation, with each flag class, as the
    /// simulator and a field outstation send them.
    pub(crate) fn corpus() -> Vec<u8> {
        let mut b = vec![];
        let mut obj = |g: u8, v: u8, index: u8, bytes: &[u8]| {
            b.extend([g, v, 0x17, 1, index]);
            b.extend(bytes);
        };
        let t = [1, 2, 3, 4, 5, 6];
        for flags in [0x01u8, 0x81, 0x00, 0x02, 0x04, 0x08, 0x10, 0x18, 0x83] {
            obj(1, 2, 0, &[flags]);
            obj(2, 1, 1, &[flags]);
            obj(2, 2, 2, &[[flags].as_slice(), &t].concat());
            obj(30, 1, 3, &[flags, 0x78, 0x56, 0x34, 0x92]);
        }
        obj(20, 1, 4, &[1, 0xff, 0xff, 0xff, 0xff]);
        obj(20, 2, 5, &[1, 0x34, 0x12]);
        obj(22, 1, 6, &[1, 1, 0, 0, 0]);
        obj(22, 2, 7, &[1, 2, 0]);
        obj(22, 5, 8, &[[1, 9, 0, 0, 0].as_slice(), &t].concat());
        obj(22, 6, 9, &[[1, 9, 0].as_slice(), &t].concat());
        obj(30, 2, 10, &[1, 0xfe, 0xff]);
        obj(32, 1, 11, &[1, 0xff, 0xff, 0xff, 0xff]);
        obj(32, 2, 12, &[1, 0x00, 0x80]);
        obj(32, 3, 13, &[[1, 7, 0, 0, 0].as_slice(), &t].concat());
        obj(32, 4, 14, &[[1, 7, 0].as_slice(), &t].concat());
        for f in [0.1f32, -0.0, f32::NAN, f32::INFINITY, f32::MAX] {
            obj(32, 5, 15, &[[1].as_slice(), &f.to_le_bytes()].concat());
            obj(32, 7, 16, &[[1].as_slice(), &f.to_le_bytes(), &t].concat());
        }
        for f in [
            0.1f64,
            1e300,
            f64::NAN,
            f64::NEG_INFINITY,
            f64::from_bits(1),
        ] {
            obj(32, 6, 17, &[[1].as_slice(), &f.to_le_bytes()].concat());
            obj(32, 8, 18, &[[1].as_slice(), &f.to_le_bytes(), &t].concat());
        }
        b.extend([30, 1, 0, 20, 21, 1, 1, 0, 0, 0, 0x81, 2, 0, 0, 0]);
        b
    }

    #[tokio::test]
    async fn readings_and_requests_seal_what_the_golden_recorded() {
        use tokio::io::AsyncReadExt;
        let (mut peer, mut server) = peer().await;
        let values = codec::objects(&corpus(), 1000).unwrap();
        let mut selected: Vec<WireChannel> = values
            .iter()
            .map(|v| DOCUMENTS.channel(&v.address, "json").unwrap())
            .collect();
        selected.dedup();
        let mut out = String::new();
        for iin in [0u16, 0x0800] {
            for event in peer.events(iin, values.clone(), &selected).unwrap() {
                match event {
                    WireEvent::Reading { selected, sample } => {
                        out += &format!(
                            "reading {} {} {} time={:?} quality={:?} status={:?} {}\n",
                            selected.address,
                            sample.channel.address,
                            sample.channel.encoding,
                            sample.source_time_ms,
                            sample.quality,
                            sample.status,
                            String::from_utf8(sample.payload).unwrap()
                        );
                    }
                    other => out += &format!("{other:?}\n"),
                }
            }
        }
        for integrity in [true, false, false] {
            let task = tokio::spawn(async move {
                let mut request = vec![0; 64];
                let n = server.read(&mut request).await.unwrap();
                request.truncate(n);
                (server, request)
            });
            assert!(peer.query(integrity).await.is_err());
            let (back, request) = task.await.unwrap();
            server = back;
            out += &format!(
                "request integrity={integrity} {}\n",
                kyubi_plant_source::hex(&request)
            );
        }
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden.txt");
        kyubi_clr::proof::golden(&path, &out).unwrap();
    }

    fn wires() -> Vec<kyubi_clr::profile::Wire> {
        codec::objects(&corpus(), 1000)
            .unwrap()
            .into_iter()
            .map(|row| kyubi_clr::profile::Wire {
                path: row.address,
                bytes: [vec![row.group, row.variation], row.raw].concat(),
            })
            .collect()
    }

    #[tokio::test]
    async fn objects_call_the_shared_translation_contract() {
        use kyubi_clr::proof::{Case, contract};
        use std::{io::Write, sync::Arc};
        let limits: kyubi_clr::Limits =
            serde_json::from_str(include_str!("../../../config/translation/limits.json")).unwrap();
        let language = Arc::new(language::ObjectLanguage::load().unwrap());
        let source = kyubi_core::SourceChannel {
            device: kyubi_core::DeviceId::new("translation-reference").unwrap(),
            adapter: policy().unwrap().namespace,
            address: kyubi_core::ChannelAddress::new("analog:3").unwrap(),
            encoding: kyubi_core::PayloadEncoding::Json,
        };
        let case = Case::from_profile(language, wires(), source, limits).unwrap();
        let store = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::LogId::raw(
            kyubi_core::EdgeId::new("translation-reference").unwrap(),
        ));
        let mut file = tempfile::tempfile().unwrap();
        let (peer, _server) = peer().await;
        let measured = contract(store, case, |wire| {
            // The reader's step: parse the object from a response, build its events and
            // store them durably.
            let mut response = vec![wire.bytes[0], wire.bytes[1], 0x17, 1];
            response.push(wire.path.split_once(':').unwrap().1.parse().unwrap());
            response.extend(&wire.bytes[2..]);
            let rows = codec::objects(&response, 10).unwrap();
            let selected = [DOCUMENTS.channel(&wire.path, "json").unwrap()];
            for event in peer.events(0, rows, &selected).unwrap() {
                file.write_all(format!("{event:?}").as_bytes()).unwrap();
            }
            file.sync_all().unwrap();
            Ok(())
        })
        .await
        .unwrap();
        let rating: toml::Value =
            toml::from_str(include_str!("../../../connectors/native-dnp3/rating.toml")).unwrap();
        eprintln!(
            "dnp3 translation per message {:?} beside its rated {} values/s",
            measured.translation_per_message, rating["values_per_second"]
        );
    }

    #[test]
    fn hostile_objects_and_tables_are_refused() {
        use kyubi_clr::profile::{Language, Wire};
        let language = language::ObjectLanguage::load().unwrap();
        let good = wires().remove(3);
        assert_eq!(
            language.encode(&language.decode(&good).unwrap()).unwrap(),
            good
        );
        for (path, bytes) in [
            (good.path.clone(), vec![]),
            (good.path.clone(), vec![99, 1, 1]),
            (good.path.clone(), [good.bytes.clone(), vec![0]].concat()),
            (
                good.path.clone(),
                good.bytes[..good.bytes.len() - 1].to_vec(),
            ),
            ("binary:3".to_owned(), good.bytes.clone()),
            ("analog:03".to_owned(), good.bytes.clone()),
            (
                "analog:3'; DROP TABLE readings;--".to_owned(),
                good.bytes.clone(),
            ),
            ("analog".to_owned(), good.bytes.clone()),
            (good.path.clone(), vec![0; 70_000]),
        ] {
            assert!(
                language
                    .decode(&Wire {
                        path: path.clone(),
                        bytes
                    })
                    .is_err(),
                "{path}"
            );
        }
        let mut forged = language.decode(&good).unwrap();
        forged.value = serde_json::value::RawValue::from_string(
            forged.value.get().replace("\"flags\":", "\"flags\":2"),
        )
        .unwrap();
        assert!(
            language.encode(&forged).is_err(),
            "a payload that is not the object's"
        );
        let p = policy().unwrap();
        let flags = |t: &str| {
            kyubi_clr::flags::FlagQuality::new(
                toml::from_str(t).unwrap(),
                &kyubi_plant_source::limits(&p),
            )
        };
        let text = include_str!("../../../connectors/native-dnp3/flags.toml");
        assert!(flags(text).is_ok());
        assert!(flags(&text.replace("quality = 2", "quality = 9")).is_err());
        assert!(flags(&text.replace("any = 0x18\n", "")).is_err());
        let classes = |t: &str| toml::from_str::<language::Classes>(t);
        let parsed = classes(include_str!("../../../connectors/native-dnp3/classes.toml")).unwrap();
        assert_eq!(parsed.request(true), [60, 1, 6]);
        for hostile in [
            "integrity = [\"3c01\"]\nevents = [\"3c0206\"]",
            "integrity = [\"3c0106\"]\nevents = []",
            "integrity = [\"zz0106\"]\nevents = [\"3c0206\"]",
            "integrity = [\"3c0100\"]\nevents = [\"3c0206\"]",
        ] {
            assert!(classes(hostile).unwrap().validate(&p).is_err(), "{hostile}");
        }
    }
}
