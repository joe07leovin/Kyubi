//! Configurable JSON object/array snapshots. Vendor-neutral field selection;
//! exact entity slices remain evidence, not reserialized JSON projections.
use crate::{
    json::UniqueValue,
    plugin::read::{DecodedPage, PageBinding, PageLimits},
};
use kyubi_core::business::{self, IdentityPart, Operation, PayloadKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use std::{collections::BTreeMap, num::NonZeroU8};

/// Source-owned JSON selectors. No credentials, network or mutation permission.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SnapshotSettings {
    /// RFC 6901 pointer to one object or an array of objects; empty selects root.
    pub records: String,
    /// RFC 6901 pointer inside each object to its string/integer identity.
    pub identity: String,
}
/// Redacted validation failures; never echo entity content.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SnapshotError {
    /// Invalid pointer, source shape, identity or ambiguous JSON.
    #[error("invalid JSON snapshot settings or entity shape")]
    Invalid,
    /// Explicit page, depth or payload budget exceeded.
    #[error("JSON snapshot exceeds its configured budget")]
    Budget,
}
/// Compiled generic adapter; no vendor class/field names are assumed.
pub struct JsonSnapshot {
    records: Vec<String>,
    identity: Vec<String>,
    binding: PageBinding,
    limits: PageLimits,
}
impl JsonSnapshot {
    /// Compile source selectors; host binds the full reviewed profile digest.
    pub fn new(
        settings: SnapshotSettings,
        binding: PageBinding,
        limits: PageLimits,
        path_depth: NonZeroU8,
    ) -> Result<Self, SnapshotError> {
        let records =
            crate::mapping::pointer(&settings.records).map_err(|_| SnapshotError::Invalid)?;
        let identity =
            crate::mapping::pointer(&settings.identity).map_err(|_| SnapshotError::Invalid)?;
        if identity.is_empty() {
            return Err(SnapshotError::Invalid);
        }
        if records.len() > usize::from(path_depth.get())
            || identity.len() > usize::from(path_depth.get())
        {
            return Err(SnapshotError::Budget);
        }
        Ok(Self {
            records,
            identity,
            binding,
            limits,
        })
    }
    /// Decode a complete snapshot without inventing change history/tombstones.
    /// Empty arrays are healthy empty snapshots. Pagination is not inferred.
    pub fn decode(&self, body: &[u8]) -> Result<DecodedPage, SnapshotError> {
        if body.len()
            > self
                .limits
                .payload_bytes
                .get()
                .min(business::MAX_PAYLOAD_BYTES)
        {
            return Err(SnapshotError::Budget);
        }
        // Reject duplicate keys before selecting raw slices; ordinary Value
        // decoding would otherwise silently choose one contradictory field.
        serde_json::from_slice::<UniqueValue>(body).map_err(|_| SnapshotError::Invalid)?;
        let root: &RawValue = serde_json::from_slice(body).map_err(|_| SnapshotError::Invalid)?;
        let selected = select(root, &self.records)?;
        let entities: Vec<&RawValue> = match selected.get().as_bytes().first() {
            Some(b'{') => vec![selected],
            Some(b'[') => {
                serde_json::from_str(selected.get()).map_err(|_| SnapshotError::Invalid)?
            }
            _ => return Err(SnapshotError::Invalid),
        };
        if entities.len() > self.limits.entities.get() {
            return Err(SnapshotError::Budget);
        }
        let mut submissions = Vec::with_capacity(entities.len());
        let mut identities = BTreeMap::new();
        for entity in entities {
            if !entity.get().starts_with('{') {
                return Err(SnapshotError::Invalid);
            }
            let id: Value = serde_json::from_str(select(entity, &self.identity)?.get())
                .map_err(|_| SnapshotError::Invalid)?;
            let id = match id {
                Value::String(value) => value,
                Value::Number(value) if value.is_i64() || value.is_u64() => value.to_string(),
                _ => return Err(SnapshotError::Invalid),
            };
            IdentityPart::new(id.clone()).map_err(|_| SnapshotError::Invalid)?;
            let payload = entity.get().as_bytes();
            let revision = business::payload_digest(payload).map_err(|_| SnapshotError::Budget)?;
            if identities
                .insert(id.clone(), revision)
                .is_some_and(|previous| previous != revision)
            {
                return Err(SnapshotError::Invalid);
            }
            let content = business::content_digest(Operation::Upsert, PayloadKind::Json, payload)
                .map_err(|_| SnapshotError::Budget)?;
            submissions.push(serde_json::json!({"version":1,"scope":self.binding.scope.as_str(),"instance":self.binding.instance.as_str(),"entity_kind":self.binding.entity_kind.as_str(),"external_id":id,"revision":{"strategy":"content_sha256","value":revision.to_string()},"config_digest":self.binding.config_digest.to_string(),"source_updated_at_ms":null,"operation":"upsert","payload_kind":"json","payload_hex":hex(payload),"content_digest":content.to_string()}));
        }
        DecodedPage::decode(
            serde_json::json!({"submissions":submissions,"next_token":null}),
            &self.binding,
            self.limits,
        )
        .map_err(|_| SnapshotError::Invalid)
    }
}
fn select<'a>(mut value: &'a RawValue, path: &[String]) -> Result<&'a RawValue, SnapshotError> {
    for segment in path {
        value = match value.get().as_bytes().first() {
            Some(b'{') => {
                let fields: BTreeMap<String, &RawValue> =
                    serde_json::from_str(value.get()).map_err(|_| SnapshotError::Invalid)?;
                *fields.get(segment).ok_or(SnapshotError::Invalid)?
            }
            Some(b'[') => {
                let index: usize = segment.parse().map_err(|_| SnapshotError::Invalid)?;
                if index.to_string() != *segment {
                    return Err(SnapshotError::Invalid);
                }
                let values: Vec<&RawValue> =
                    serde_json::from_str(value.get()).map_err(|_| SnapshotError::Invalid)?;
                *values.get(index).ok_or(SnapshotError::Invalid)?
            }
            _ => return Err(SnapshotError::Invalid),
        };
    }
    Ok(value)
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
