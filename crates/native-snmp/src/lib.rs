//! Read-only plant source. Protocol implementation stays in this package.
use kyubi_plant_source::Documents;
/// Package-owned forms, limits and compatibility.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-snmp/setup.toml"),
    policy: include_str!("../../../connectors/native-snmp/policy.toml"),
    versions: include_str!("../../../connectors/native-snmp/versions.toml"),
    rating: include_str!("../../../connectors/native-snmp/rating.toml"),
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
mod ber;
use async_trait::async_trait;
use kyubi_core::{
    adapter_source::*,
    adapter_versions::PeerVersion,
    connection_setup::SetupDraft,
    credentials::{CredentialValues, SecretValue},
};
use kyubi_plant_source::{Datagram, Driver, config, reading};
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Protocol {
    public_reference: String,
    name: String,
    wire_version: i32,
    security: String,
}
impl Protocol {
    #[cfg(test)]
    fn parse(text: &str) -> Result<Self, SourceFailure> {
        Self::validate(toml::from_str(text).map_err(config)?)
    }
    fn validate(profile: Self) -> Result<Self, SourceFailure> {
        if profile.public_reference.is_empty()
            || profile.name.is_empty()
            || profile.wire_version < 0
        {
            return Err(SourceFailure::Configuration);
        }
        if profile.security != "community" {
            return Err(SourceFailure::Unsupported);
        }
        Ok(profile)
    }
}
fn protocol() -> Result<Protocol, SourceFailure> {
    Protocol::validate(
        kyubi_plant_source::document(
            "protocol.toml",
            include_str!("../../../connectors/native-snmp/protocol.toml"),
        )
        .map_err(config)?,
    )
}
/// SNMP v2c read-only UDP session. No SET, v1 trap, or v3 operation exists.
pub struct Peer {
    udp: Datagram,
    community: SecretValue,
    id: i32,
    root: Vec<u32>,
}
impl Peer {
    async fn get(
        &mut self,
        points: &[String],
        next: bool,
    ) -> Result<Vec<(String, serde_json::Value)>, SourceFailure> {
        self.id = self.id.checked_add(1).ok_or(SourceFailure::Budget)?;
        let bytes = ber::request(self.community.expose().as_bytes(), self.id, next, points)?;
        let result = self.udp.exchange(&bytes).await?;
        let rows = ber::response(&result, self.community.expose().as_bytes(), self.id)?;
        if rows.len() != points.len() {
            return Err(SourceFailure::Configuration);
        }
        Ok(rows)
    }
}
#[async_trait]
impl Driver for Peer {
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        protocol()?;
        let points = DOCUMENTS.points(s)?;
        ber::arcs(&s.values["root"])?;
        points
            .iter()
            .map(|p| {
                ber::arcs(p)?;
                DOCUMENTS.channel(p, "json")
            })
            .collect()
    }
    async fn open(
        s: &SetupDraft,
        c: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        let points = Self::channels(s)?;
        let mut peer = Self {
            udp: Datagram::connect(&s.values["endpoint"], &policy().map_err(config)?).await?,
            community: c
                .get("community")
                .ok_or(SourceFailure::Authentication)?
                .clone(),
            id: 0,
            root: ber::arcs(&s.values["root"])?,
        };
        let result = peer.get(&[points[0].address.clone()], false).await?;
        if result[0].0 != points[0].address || result[0].1.get("exception").is_some() {
            return Err(SourceFailure::Configuration);
        }
        Ok((
            peer,
            vec![PeerVersion {
                label: DOCUMENTS
                    .compatibility()
                    .map_err(config)?
                    .speaks
                    .first()
                    .ok_or(SourceFailure::Configuration)?
                    .label
                    .clone(),
                version: Some(protocol()?.name),
            }],
        ))
    }
    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure> {
        let points = selected
            .iter()
            .map(|c| c.address.clone())
            .collect::<Vec<_>>();
        let rows = self.get(&points, false).await?;
        rows.into_iter()
            .zip(selected)
            .map(|((oid, value), ch)| {
                if oid != ch.address || value.get("exception").is_some() {
                    return Err(SourceFailure::Configuration);
                }
                Ok(reading(
                    ch.clone(),
                    kyubi_plant_source::json(
                        &serde_json::json!({"oid":oid,"data":value}),
                        policy().map_err(config)?.frame_bytes.get(),
                    )?,
                    None,
                    None,
                    None,
                ))
            })
            .collect()
    }
    async fn browse(&mut self, s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        let mut cursor = s.values["root"].clone();
        let mut out = vec![];
        loop {
            let rows = self.get(&[cursor.clone()], true).await?;
            let (oid, value) = &rows[0];
            if value.get("exception").is_some() {
                break;
            }
            let arcs = ber::arcs(oid)?;
            if !arcs.starts_with(&self.root) {
                break;
            }
            if arcs <= ber::arcs(&cursor)? {
                return Err(SourceFailure::Configuration);
            }
            if out.len() == policy().map_err(config)?.channels.get() {
                return Err(SourceFailure::Budget);
            }
            out.push(DOCUMENTS.channel(oid, "json")?);
            cursor = oid.clone();
        }
        Ok(out)
    }
}
