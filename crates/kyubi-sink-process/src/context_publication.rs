//! One layout-owned keyed context document per asset, shared by broker packages.
use crate::Error;
use kyubi_core::{Envelope, LogId, Record, context_rows::Entity};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
/// Output spelling choices, independent of any broker API.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// Literal context topic root; transports may use just the generated key.
    pub root: String,
    /// Separate keyed stream name, keeping sealed-evidence consumers unchanged.
    pub stream: String,
    /// Logical structural slot to destination JSON spelling.
    pub keys: BTreeMap<String, String>,
}
#[derive(Deserialize)]
struct Document {
    context: Layout,
}
impl Layout {
    /// Read the same pinned publication document used by value publishers.
    pub fn load(key: &str) -> Result<Self, Error> {
        let doc: Document = crate::data::toml(
            key,
            if key == "layout.toml" {
                include_str!("../../../config/publication-layout.toml")
            } else {
                ""
            },
        )
        .map_err(Error::Detail)?;
        doc.context.validate()?;
        Ok(doc.context)
    }
    /// Reject ambiguous or incomplete output names before delivery.
    pub fn validate(&self) -> Result<(), Error> {
        if self.stream.is_empty()
            || self.stream.chars().any(char::is_control)
            || self.root.is_empty()
            || self.root.chars().any(char::is_control)
            || self
                .keys
                .values()
                .any(|s| s.is_empty() || s.chars().any(char::is_control))
            || self.keys.values().collect::<BTreeSet<_>>().len() != self.keys.len()
        {
            return Err(Error::Protocol);
        }
        for k in [
            "point_identity",
            "log",
            "sequence",
            "version",
            "valid_from",
            "valid_to",
            "edition",
            "asset",
            "parts",
            "points",
            "closed",
            "deleted",
            "id",
            "label",
            "level",
            "kind",
            "parent",
            "child",
            "measure",
            "unit",
            "sort",
            "fields",
            "entity",
        ] {
            if !self.keys.contains_key(k) {
                return Err(Error::Protocol);
            }
        }
        Ok(())
    }
    fn rename(&self, value: Value) -> Result<Value, Error> {
        Ok(match value {
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(k, v)| {
                        Ok((
                            self.keys.get(&k).ok_or(Error::Protocol)?.clone(),
                            self.rename(v)?,
                        ))
                    })
                    .collect::<Result<_, Error>>()?,
            ),
            Value::Array(rows) => Value::Array(
                rows.into_iter()
                    .map(|v| self.rename(v))
                    .collect::<Result<_, _>>()?,
            ),
            value => value,
        })
    }
    /// (Stable key, retained topic, payload). A removed asset has an explicit tombstone document.
    pub fn messages(
        &self,
        log: &LogId,
        envelope: &Envelope,
    ) -> Result<Vec<(String, String, Vec<u8>)>, Error> {
        let Record::ContextSnapshot(snapshot) = envelope.record() else {
            return Ok(vec![]);
        };
        self.render(log, envelope.id(), snapshot)
    }
    /// Render an admitted neutral projection while preserving the original sealed position.
    pub fn render(
        &self,
        log: &LogId,
        sequence: kyubi_core::SeqId,
        snapshot: &kyubi_core::context_rows::Snapshot,
    ) -> Result<Vec<(String, String, Vec<u8>)>, Error> {
        snapshot.validate().map_err(Error::Detail)?;
        let current = snapshot.rows();
        let ids: BTreeSet<_> = snapshot
            .assets
            .iter()
            .map(|a| a.id.as_str())
            .chain(
                snapshot
                    .closed
                    .iter()
                    .filter(|r| r.entity == Entity::Asset)
                    .map(|r| r.id.as_str()),
            )
            .collect();
        let assets: BTreeMap<_, _> = current
            .iter()
            .filter(|r| r.entity == Entity::Asset)
            .map(|r| (r.id.as_str(), r))
            .collect();
        let mut points: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        let mut parts: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        let mut closed: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        for row in &current {
            match row.entity {
                Entity::Point => {
                    if let Some(Some(owner)) = row.fields.get("asset") {
                        points.entry(owner).or_default().push(row);
                    }
                }
                Entity::Part => {
                    if let Some(Some(parent)) = row.fields.get("parent") {
                        parts.entry(parent).or_default().push(row);
                    }
                }
                Entity::Asset => {}
            }
        }
        for row in &snapshot.closed {
            let owner = match row.entity {
                Entity::Asset => Some(row.id.as_str()),
                Entity::Point => row.fields.get("asset").and_then(Option::as_deref),
                Entity::Part => row.fields.get("parent").and_then(Option::as_deref),
            };
            if let Some(owner) = owner {
                closed.entry(owner).or_default().push(row);
            }
        }
        ids.into_iter().map(|id| {
            let asset=assets.get(id);
            let points=points.get(id).map(Vec::as_slice).unwrap_or_default();
            let parts=parts.get(id).map(Vec::as_slice).unwrap_or_default();
            let closed=closed.get(id).map(Vec::as_slice).unwrap_or_default();
            let value=self.rename(json!({"log":log.genesis().to_string(),"sequence":sequence.get(),"version":snapshot.version,"valid_from":snapshot.valid_from,"asset":asset,"points":points,"parts":parts,"closed":closed,"deleted":asset.is_none()}))?;
            let key=format!("{}/{id}",log.genesis());let topic=format!("{}/{key}",self.root);Ok((key,topic,serde_json::to_vec(&value).map_err(|e|Error::Detail(e.to_string()))?))
        }).collect()
    }
}
