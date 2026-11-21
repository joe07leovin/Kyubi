//! One layout-owned keyed context document per asset, shared by broker packages.
use kyubi_core::{Envelope, LogId};
use kyubi_sink_process::Error;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
/// Output spelling choices, independent of any broker API.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// The selection that determines each retained/keyed document's identity.
    pub root_group: String,
    /// Named selections from declared thing/relation types.
    pub groups: BTreeMap<String, Group>,
    /// Literal context topic root; transports may use just the generated key.
    pub root: String,
    /// Separate keyed stream name, keeping sealed-evidence consumers unchanged.
    pub stream: String,
    /// Logical structural slot to destination JSON spelling.
    pub keys: BTreeMap<String, String>,
}
/// One selected collection in a context document.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// Pack-defined type.
    pub entity: String,
    /// Attribute referencing the document owner; absent selects the owner itself.
    pub reference: Option<String>,
    /// Render a single row (or null) instead of an array.
    #[serde(default)]
    pub single: bool,
}
#[derive(Deserialize)]
struct Document {
    context: Layout,
}
impl Layout {
    /// Read the same pinned publication document used by value publishers.
    pub fn load(key: &str) -> Result<Self, Error> {
        let doc: Document = kyubi_process::data::toml(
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
        let root = self.groups.get(&self.root_group).ok_or(Error::Protocol)?;
        if !root.single
            || root.reference.is_some()
            || self.groups.values().any(|g| g.entity.is_empty())
        {
            return Err(Error::Protocol);
        }
        for k in [
            "point_identity",
            "site",
            "log",
            "sequence",
            "version",
            "valid_from",
            "valid_to",
            "edition",
            "closed",
            "deleted",
            "id",
            "fields",
            "entity",
        ] {
            if !self.keys.contains_key(k) {
                return Err(Error::Protocol);
            }
        }
        for name in self.groups.keys() {
            if !self.keys.contains_key(name) {
                return Err(Error::Protocol);
            }
        }
        Ok(())
    }
    fn rename(&self, value: Value) -> Result<Value, Error> {
        Ok(match value {
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(k, v)| Ok((self.keys.get(&k).cloned().unwrap_or(k), self.rename(v)?)))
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
        let Some(snapshot) = envelope.open::<kyubi_context_contract::context_rows::Snapshot>()
        else {
            return Ok(vec![]);
        };
        let snapshot = &snapshot.map_err(|e| Error::Detail(e.to_string()))?;
        let site = envelope
            .site(log)
            .map_err(|e| Error::Detail(e.to_string()))?;
        self.render_at_site(log, envelope.id(), snapshot, site)
    }
    /// Render an admitted neutral projection while preserving the original sealed position.
    pub fn render(
        &self,
        log: &LogId,
        sequence: kyubi_core::SeqId,
        snapshot: &kyubi_context_contract::context_rows::Snapshot,
    ) -> Result<Vec<(String, String, Vec<u8>)>, Error> {
        self.render_at_site(log, sequence, snapshot, &log.edge)
    }
    /// Render attribution carried by the sealed envelope.
    ///
    /// # Errors
    /// Refuses invalid snapshots, missing or ambiguous selections, or JSON encoding failures.
    pub fn render_at_site(
        &self,
        log: &LogId,
        sequence: kyubi_core::SeqId,
        snapshot: &kyubi_context_contract::context_rows::Snapshot,
        site: &kyubi_core::EdgeId,
    ) -> Result<Vec<(String, String, Vec<u8>)>, Error> {
        snapshot
            .validate()
            .map_err(|error| Error::Detail(error.to_string()))?;
        let current = snapshot.rows();
        let root = self.groups.get(&self.root_group).ok_or(Error::Protocol)?;
        let ids: BTreeSet<_> = current
            .iter()
            .chain(&snapshot.closed)
            .filter(|r| r.entity == root.entity)
            .map(|r| r.id.as_str())
            .collect();
        ids.into_iter()
            .map(|id| {
                let belongs = |row: &kyubi_context_contract::context_rows::Projection,
                               group: &Group| {
                    row.entity == group.entity
                        && group.reference.as_ref().map_or(row.id == id, |field| {
                            row.fields.get(field).and_then(Option::as_deref) == Some(id)
                        })
                };
                let present = current.iter().any(|r| belongs(r, root));
                let closed: Vec<_> = snapshot
                    .closed
                    .iter()
                    .filter(|row| self.groups.values().any(|group| belongs(row, group)))
                    .collect();
                let mut value = serde_json::Map::from_iter([
                    ("site".into(), json!(site.as_str())),
                    ("log".into(), json!(log.genesis().to_string())),
                    ("sequence".into(), json!(sequence.get())),
                    ("version".into(), json!(snapshot.version)),
                    ("valid_from".into(), json!(snapshot.valid_from)),
                    ("closed".into(), json!(closed)),
                    ("deleted".into(), json!(!present)),
                ]);
                for (name, group) in &self.groups {
                    let members: Vec<_> = current.iter().filter(|r| belongs(r, group)).collect();
                    if group.single && members.len() > 1 {
                        return Err(Error::Detail(format!(
                            "Context group {name} expected one row"
                        )));
                    }
                    value.insert(
                        name.clone(),
                        if group.single {
                            json!(members.first())
                        } else {
                            json!(members)
                        },
                    );
                }
                let value = self.rename(Value::Object(value))?;
                let key = format!("{}/{id}", log.genesis());
                let topic = format!("{}/{key}", self.root);
                Ok((
                    key,
                    topic,
                    serde_json::to_vec(&value).map_err(|e| Error::Detail(e.to_string()))?,
                ))
            })
            .collect()
    }
}

/// Select admitted source identities and their declared upstream reference closure.
/// Relations use their declared directed endpoints; unrelated source members stay excluded.
pub fn admitted(
    snapshot: &kyubi_context_contract::context_rows::Snapshot,
    channels: &BTreeSet<String>,
) -> kyubi_context_contract::context_rows::Snapshot {
    let mut ids = channels.clone();
    let rows = snapshot.rows();
    loop {
        let before = ids.len();
        for row in rows.iter().chain(&snapshot.closed) {
            let Some(definition) = snapshot.schema.get(&row.entity) else {
                continue;
            };
            if definition.endpoints.last().is_some_and(|target| {
                row.fields
                    .get(target)
                    .and_then(Option::as_ref)
                    .is_some_and(|id| ids.contains(id))
            }) {
                ids.insert(row.id.clone());
            }
            if ids.contains(&row.id) {
                for reference in definition.references.keys() {
                    if let Some(Some(id)) = row.fields.get(reference) {
                        ids.insert(id.clone());
                    }
                }
            }
        }
        if ids.len() == before {
            break;
        }
    }
    let mut selected = snapshot.clone();
    selected.things.retain(|thing| ids.contains(&thing.id));
    selected.current = rows
        .into_iter()
        .filter(|row| ids.contains(&row.id))
        .collect();
    selected.closed.retain(|row| ids.contains(&row.id));
    selected
}
