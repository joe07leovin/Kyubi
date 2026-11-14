//! Read-only plant source. Protocol implementation stays in this package.
use kyubi_plant_source::Documents;
/// Package-owned forms, limits and compatibility.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-bacnet/setup.toml"),
    policy: include_str!("../../../connectors/native-bacnet/policy.toml"),
    versions: include_str!("../../../connectors/native-bacnet/versions.toml"),
    rating: include_str!("../../../connectors/native-bacnet/rating.toml"),
    events: false,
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
    QualityClass, adapter_source::*, adapter_versions::PeerVersion, connection_setup::SetupDraft,
    credentials::CredentialValues,
};
use kyubi_plant_source::{Datagram, Driver, config, reading};
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Objects {
    public_reference: String,
    object_type: std::collections::BTreeMap<String, u32>,
}
impl Objects {
    #[cfg(test)]
    fn parse(text: &str) -> Result<Self, SourceFailure> {
        Self::validate(toml::from_str(text).map_err(config)?)
    }
    fn validate(table: Self) -> Result<Self, SourceFailure> {
        let mut codes = std::collections::BTreeSet::new();
        if table.public_reference.is_empty()
            || table.object_type.is_empty()
            || table.object_type.iter().any(|(name, code)| {
                name.is_empty() || name.contains(':') || *code > 1023 || !codes.insert(*code)
            })
        {
            return Err(SourceFailure::Configuration);
        }
        Ok(table)
    }
    fn contains(&self, code: u32) -> bool {
        self.object_type.values().any(|v| *v == code)
    }
}
fn objects() -> Result<Objects, SourceFailure> {
    Objects::validate(
        kyubi_plant_source::document(
            "objects.toml",
            include_str!("../../../connectors/native-bacnet/objects.toml"),
        )
        .map_err(config)?,
    )
}
/// Local BACnet/IP session. Only discovery and property read services are available.
pub struct Peer {
    udp: Datagram,
    invoke: u8,
    device: u32,
    multiple: bool,
}
impl Peer {
    fn invoke(&mut self) -> u8 {
        self.invoke = self.invoke.wrapping_add(1);
        self.invoke
    }
    async fn property(
        &mut self,
        obj: u32,
        property: u32,
        index: Option<u32>,
    ) -> Result<Option<Vec<codec::Tag>>, SourceFailure> {
        let id = self.invoke();
        let request = codec::rp(id, obj, property, index)?;
        codec::rp_reply(
            &self.udp.exchange(&request).await?,
            id,
            obj,
            property,
            index,
        )
    }
    async fn read(
        &mut self,
        obj: u32,
        property: u32,
    ) -> Result<(Vec<codec::Tag>, Option<Vec<codec::Tag>>), SourceFailure> {
        if self.multiple {
            let id = self.invoke();
            let props = if property == 111 {
                vec![111]
            } else {
                vec![property, 111]
            };
            let response = self.udp.exchange(&codec::rpm(id, obj, &props)?).await?;
            let mut rows = codec::rpm_reply(&response, id, obj)?;
            let value = rows
                .remove(&property)
                .flatten()
                .ok_or(SourceFailure::Configuration)?;
            let status = if property == 111 {
                Some(value.clone())
            } else {
                rows.remove(&111).flatten()
            };
            Ok((value, status))
        } else {
            let value = self
                .property(obj, property, None)
                .await?
                .ok_or(SourceFailure::Configuration)?;
            let status = if property == 111 {
                Some(value.clone())
            } else {
                self.property(obj, 111, None).await?
            };
            Ok((value, status))
        }
    }
}
#[async_trait]
impl Driver for Peer {
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        objects()?;
        DOCUMENTS
            .points(s)?
            .iter()
            .map(|p| {
                codec::point(p)?;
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
        let udp = Datagram::connect(&s.values["endpoint"], &policy().map_err(config)?).await?;
        let device = codec::iam(&udp.exchange(&codec::packet(&[0x10, 8], false)?).await?)?;
        Ok((
            Self {
                udp,
                device,
                invoke: 0,
                multiple: s.values["service"] == "multiple",
            },
            vec![PeerVersion {
                label: "BACnet/IP framing".into(),
                version: Some("Annex-J".into()),
            }],
        ))
    }
    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure> {
        let mut out = vec![];
        for ch in selected {
            let (obj, property) = codec::point(&ch.address)?;
            let (value, status) = self.read(obj, property).await?;
            let flags = status.as_ref().and_then(|v| {
                if v.len() == 1 && v[0].number == 8 && v[0].value.len() == 2 && v[0].value[0] == 4 {
                    Some(v[0].value[1])
                } else {
                    None
                }
            });
            if status.is_some() && flags.is_none() {
                return Err(SourceFailure::Configuration);
            }
            let quality = flags.map(|b| {
                if b & 0x50 != 0 {
                    QualityClass::Bad
                } else if b & 0x20 != 0 {
                    QualityClass::Uncertain
                } else {
                    QualityClass::Good
                }
            });
            let values = value
                .iter()
                .map(codec::data)
                .collect::<Result<Vec<_>, _>>()?;
            out.push(reading(ch.clone(),kyubi_plant_source::json(&serde_json::json!({"object":obj,"property":property,"values":values,"status_flags":flags}),policy().map_err(config)?.frame_bytes.get())?,None,quality.map(QualityClass::code),flags.map(u32::from)));
        }
        Ok(out)
    }
    async fn browse(&mut self, _: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        let count = self
            .property(self.device, 76, Some(0))
            .await?
            .ok_or(SourceFailure::Configuration)?;
        if count.len() != 1 {
            return Err(SourceFailure::Configuration);
        }
        let n = codec::number(&count[0])?;
        if n as usize > policy().map_err(config)?.channels.get() {
            return Err(SourceFailure::Budget);
        }
        let mut points = vec![];
        for i in 1..=n {
            let object = self
                .property(self.device, 76, Some(i))
                .await?
                .ok_or(SourceFailure::Configuration)?;
            if object.len() != 1 || object[0].number != 12 {
                return Err(SourceFailure::Configuration);
            }
            let id = codec::number(&object[0])?;
            if objects()?.contains(id >> 22) {
                points.push(
                    DOCUMENTS.channel(&format!("{}:{}:85", id >> 22, id & 0x3fffff), "json")?,
                );
            }
        }
        Ok(points)
    }
}
