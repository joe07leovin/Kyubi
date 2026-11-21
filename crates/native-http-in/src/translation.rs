//! Connection-owned generic profile; reviewed file replacement adds a shape without code.
use super::{JsonPush, config};
use kyubi_adapter_contract::{adapter_source::SourceFailure, connection_setup::SetupDraft};
use kyubi_clr::{
    Limits,
    profile::{Language, Profile, Wire},
};
use kyubi_push_source::{Address, Batch, Codec, Issue, Observation, Policy, PreparedCodec};
use std::sync::Arc;
pub(super) fn profile(p: &Policy) -> Result<Option<Profile>, SourceFailure> {
    let text = kyubi_process::data::text("translation-profile.json", "").map_err(config)?;
    if text.is_empty() {
        return Ok(None);
    }
    let limits = Limits {
        document_bytes: p.body_bytes.get(),
        message_bytes: p.sample_bytes.get(),
        depth: p.json_depth.get(),
        fields: p.channels.get(),
        channels: p.channels.get(),
        text_bytes: p.sample_bytes.get(),
    };
    let profile = Profile::load(text.as_bytes(), limits).map_err(config)?;
    if matches!(profile.capability(), kyubi_clr::profile::Capability::Write)
        || !matches!(profile.format(), kyubi_clr::profile::Format::Json)
    {
        return Err(SourceFailure::Configuration);
    }
    Ok(Some(profile))
}
pub(super) fn prepare(s: &SetupDraft, p: &Policy) -> Result<Arc<dyn PreparedCodec>, SourceFailure> {
    Ok(Arc::new(Prepared {
        profile: profile(p)?,
        settings: s.clone(),
        policy: p.clone(),
    }))
}
struct Prepared {
    profile: Option<Profile>,
    settings: SetupDraft,
    policy: Policy,
}
impl PreparedCodec for Prepared {
    fn parse(&self, body: &[u8], address: &Address) -> Result<Batch, Issue> {
        let Some(profile) = &self.profile else {
            return JsonPush::parse(&self.settings, body, address, &self.policy);
        };
        if !address.parameters.is_empty() {
            return Err(Issue::new(0, "query_not_supported"));
        }
        let root: Box<serde_json::value::RawValue> =
            serde_json::from_slice(body).map_err(|_| Issue::new(0, "invalid_json_document"))?;
        let records: Vec<Box<serde_json::value::RawValue>> = if root.get().starts_with('[') {
            serde_json::from_str(root.get()).map_err(|_| Issue::new(0, "invalid_json_array"))?
        } else {
            vec![root]
        };
        if records.len() > self.policy.samples.get() {
            return Err(Issue::new(0, "request_item_budget"));
        }
        let mut batch = Batch::default();
        let mut bytes = 0usize;
        for (index, raw) in records.into_iter().enumerate() {
            let position = index + 1;
            let decoded = (|| {
                let model = profile
                    .decode(&Wire {
                        path: String::new(),
                        bytes: raw.get().as_bytes().to_vec(),
                    })
                    .map_err(|_| Issue::new(position, "translation_profile_decode"))?;
                #[derive(serde::Serialize)]
                struct Payload<'a> {
                    #[serde(flatten)]
                    model: &'a kyubi_clr::profile::Model,
                    identity: String,
                    wire_json: &'a str,
                }
                let payload = kyubi_push_source::payload(
                    &Payload {
                        model: &model,
                        identity: kyubi_push_source::identity(raw.get().as_bytes()),
                        wire_json: raw.get(),
                    },
                    &self.policy,
                )?;
                Ok(Observation {
                    position,
                    point: model.key,
                    payload,
                    source_time_ms: model.time_ms,
                    quality: model.quality,
                    status: None,
                })
            })();
            match decoded {
                Ok(row) => {
                    bytes = bytes.saturating_add(row.payload.len());
                    if bytes > self.policy.pending_bytes.get() {
                        return Err(Issue::new(position, "batch_payload_budget"));
                    }
                    batch.readings.push(row);
                }
                Err(e) => batch.errors.push(e),
            }
        }
        Ok(batch)
    }
}
