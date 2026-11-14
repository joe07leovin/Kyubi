//! Read-only plant source. Protocol implementation stays in this package.
use kyubi_plant_source::Documents;
/// Package-owned forms, limits and compatibility.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-mtconnect/setup.toml"),
    policy: include_str!("../../../connectors/native-mtconnect/policy.toml"),
    versions: include_str!("../../../connectors/native-mtconnect/versions.toml"),
    rating: include_str!("../../../connectors/native-mtconnect/rating.toml"),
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
mod xml;
use async_trait::async_trait;
use kyubi_core::{
    GapCause, QualityClass, adapter_source::*, adapter_versions::PeerVersion,
    connection_setup::SetupDraft, credentials::CredentialValues,
};
use kyubi_ingest_json::{
    http_read::{HttpReadConfig, HttpReadLimits, HttpReadTransport, TrustRoots},
    plugin::read::ReadPlan,
};
use kyubi_plant_source::{Driver, config, reading};
/// One MTConnect HTTP agent session with bounded sample-sequence traversal.
pub struct Peer {
    http: HttpReadTransport,
    items: Vec<String>,
    instance: u64,
    next: u64,
    initial: Vec<xml::Observation>,
}
impl Peer {
    async fn get(
        &self,
        path: &str,
        query: Vec<(&str, String)>,
    ) -> Result<xml::Document, SourceFailure> {
        let plan = ReadPlan::get(
            vec![kyubi_core::business::IdentityPart::new(path).map_err(config)?],
            query
                .into_iter()
                .map(|(k, v)| {
                    Ok((
                        kyubi_core::business::IdentityPart::new(k).map_err(config)?,
                        v,
                    ))
                })
                .collect::<Result<_, SourceFailure>>()?,
        );
        let result = self
            .http
            .read(&plan)
            .await
            .map_err(|_| SourceFailure::Disconnected)?;
        result
            .ensure_success()
            .map_err(|_| SourceFailure::Disconnected)?;
        xml::decode(&result.body, policy().map_err(config)?.pending.get())
    }
    fn events(
        &self,
        rows: Vec<xml::Observation>,
        selected: &[WireChannel],
    ) -> Result<Vec<WireEvent>, SourceFailure> {
        let limit = policy().map_err(config)?.frame_bytes.get();
        rows.into_iter().filter_map(|row|selected.iter().find(|ch|ch.address==row.id).map(|ch|(row,ch))).map(|(row,ch)|{let time=chrono::DateTime::parse_from_rfc3339(&row.timestamp).map_err(config)?.timestamp_millis();let quality=match row.attributes.get("quality").map(String::as_str){Some("INVALID")=>QualityClass::Bad,Some("UNVERIFIABLE")=>QualityClass::Uncertain,_ if row.value=="UNAVAILABLE"||row.kind=="Unavailable"=>QualityClass::Bad,_=>QualityClass::Good};let value=serde_json::json!({"data_item_id":row.id,"sequence":row.sequence,"timestamp":row.timestamp,"kind":row.kind,"attributes":row.attributes,"value":row.value});Ok(reading(ch.clone(),kyubi_plant_source::json(&value,limit)?,Some(time),Some(quality.code()),None))}).collect()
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
            .map(|p| DOCUMENTS.channel(p, "json"))
            .collect()
    }
    async fn open(
        s: &SetupDraft,
        c: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        if !c.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        let selected = Self::channels(s)?;
        let p = policy().map_err(config)?;
        let http = HttpReadTransport::new(
            HttpReadConfig {
                base_url: s.values["endpoint"].clone(),
                headers: vec![("accept".into(), "application/xml".into())],
                allow_loopback_http: true,
                trust: TrustRoots::System,
                read_body: None,
            },
            HttpReadLimits {
                timeout_ms: p.timeout_ms,
                response_bytes: p.frame_bytes,
                response_header_bytes: p.frame_bytes,
                request_target_bytes: p.frame_bytes,
                max_in_flight: 1.try_into().map_err(config)?,
                request_body_bytes: None,
            },
        )
        .map_err(config)?;
        let mut peer = Self {
            http,
            items: vec![],
            instance: 0,
            next: 0,
            initial: vec![],
        };
        let probe = peer.get("probe", vec![]).await?;
        if selected.iter().any(|ch| !probe.items.contains(&ch.address)) {
            return Err(SourceFailure::Configuration);
        }
        let current = peer.get("current", vec![]).await?;
        if probe.version != current.version || current.next == 0 {
            return Err(SourceFailure::Configuration);
        }
        peer.items = probe.items;
        peer.instance = current.instance;
        peer.next = current.next;
        peer.initial = current.observations;
        Ok((
            peer,
            vec![PeerVersion {
                label: "MTConnect XML schema".into(),
                version: Some(probe.version),
            }],
        ))
    }
    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure> {
        if !self.initial.is_empty() {
            let initial = std::mem::take(&mut self.initial);
            return self.events(initial, selected);
        }
        let mut doc = self
            .get(
                "sample",
                vec![
                    ("from", self.next.to_string()),
                    // One place is kept for a Loss, so a full page with a gap still fits
                    // the batch and the position moves on.
                    (
                        "count",
                        policy()
                            .map_err(config)?
                            .pending
                            .get()
                            .saturating_sub(1)
                            .to_string(),
                    ),
                ],
            )
            .await?;
        doc.observations.sort_by_key(|o| o.sequence);
        let changed = doc.instance != self.instance;
        let mut lost = changed || doc.first > self.next || doc.next < self.next;
        let mut expected = if changed { doc.first } else { self.next };
        let mut previous = None;
        for row in &doc.observations {
            if row.sequence >= doc.next
                || (!changed && row.sequence < self.next)
                || previous.is_some_and(|p| row.sequence <= p)
            {
                return Err(SourceFailure::Configuration);
            }
            if row.sequence != expected {
                lost = true;
            }
            expected = row.sequence.checked_add(1).ok_or(SourceFailure::Budget)?;
            previous = Some(row.sequence);
        }
        if doc.next != expected {
            lost = true;
        }
        let mut events = self.events(doc.observations, selected)?;
        if lost {
            events.insert(
                0,
                WireEvent::Loss {
                    // A new agent instance is a break in the link; a hole in the
                    // sequence is the agent's own buffer discarding values.
                    cause: if changed {
                        GapCause::Disconnected
                    } else {
                        GapCause::Overflow
                    }
                    .code(),
                },
            );
        }
        if events.len() > policy().map_err(config)?.pending.get() {
            return Err(SourceFailure::Budget);
        }
        self.instance = doc.instance;
        self.next = doc.next;
        Ok(events)
    }
    async fn browse(&mut self, _: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        self.items
            .iter()
            .map(|id| DOCUMENTS.channel(id, "json"))
            .collect()
    }
}
