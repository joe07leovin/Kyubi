//! Source-authored evidence and proposals. No reader knows a vendor, no source
//! wins by arrival order, and no proposal changes an approved mapping.
use kyubi_adapter_contract::adapter_capabilities::{DiscoveredChannel, SourceNames};
use kyubi_core::Hash32;
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet};
/// Exact-file identity; it is not a signature or approval.
pub fn hash(bytes: &[u8]) -> Hash32 {
    Hash32::from_bytes(sha2::Sha256::digest(bytes).into())
}
/// One captured source version. Bytes live in the host's hash-addressed evidence.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    /// Opaque source identity selected by the operator, distinct from device.
    pub source: String,
    /// Target device identity; no implicit cross-system address normalization.
    pub device: String,
    /// Exact-file digest.
    pub digest: String,
    /// All metadata supplied through the existing Browse result.
    pub points: Vec<DiscoveredChannel>,
    /// False prevents absence from being interpreted as removal.
    pub complete: bool,
}
/// Additive source history, bounded by host policy; never an activation store.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Book {
    /// Captures keyed by exact source/device identity, including prior versions.
    pub history: Vec<Capture>,
}
/// One visible proposal; conflicting sources coexist without a selected winner.
pub struct Proposal<'a> {
    /// Originating immutable capture.
    pub capture: &'a Capture,
    /// Literal original point metadata.
    pub point: &'a DiscoveredChannel,
    /// Name/metadata changed from the preceding source version.
    pub changed: bool,
    /// Latest complete capture no longer declares this address.
    pub vanished: bool,
}
impl Book {
    /// Same file twice is a no-op; source identities cannot overwrite each other.
    pub fn add(&mut self, capture: Capture) -> bool {
        if self
            .history
            .iter()
            .rev()
            .find(|p| p.source == capture.source && p.device == capture.device)
            .is_some_and(|p| p.digest == capture.digest)
        {
            return false;
        }
        self.history.push(capture);
        true
    }
    /// Current and vanished labels, in stable source/address order. No preference.
    pub fn proposals(&self) -> Vec<Proposal<'_>> {
        let mut out = Vec::new();
        let mut sources: BTreeMap<(&str, &str), Vec<&Capture>> = BTreeMap::new();
        for capture in &self.history {
            sources
                .entry((&capture.source, &capture.device))
                .or_default()
                .push(capture);
        }
        for versions in sources.values() {
            let Some(latest) = versions.last() else {
                continue;
            };
            let previous = versions.iter().rev().nth(1);
            let mut seen = BTreeSet::new();
            for point in &latest.points {
                seen.insert(point.channel.address.clone());
                let changed = previous
                    .and_then(|p| {
                        p.points
                            .iter()
                            .find(|p| p.channel.address == point.channel.address)
                    })
                    .is_some_and(|old| {
                        old.name != point.name || old.hints.names != point.hints.names
                    });
                out.push(Proposal {
                    capture: latest,
                    point,
                    changed,
                    vanished: false,
                });
            }
            for old in versions.iter().rev().skip(1) {
                for point in &old.points {
                    if seen.insert(point.channel.address.clone()) {
                        out.push(Proposal {
                            capture: old,
                            point,
                            changed: false,
                            vanished: latest.complete,
                        });
                    }
                }
            }
        }
        out
    }
    /// Candidate word/comment pairs only. This does not change a naming pack.
    pub fn candidates(&self) -> Vec<(&str, &str, &str)> {
        self.proposals()
            .into_iter()
            .filter(|p| !p.vanished)
            .filter_map(|p| {
                Some((
                    p.capture.source.as_str(),
                    p.point.name.as_str(),
                    p.point.hints.names.as_ref()?.comment.as_deref()?,
                ))
            })
            .collect()
    }
    /// Project into the existing pre-fill/review rows. One source can propose a
    /// name; disagreement leaves the prior row untouched and lists all evidence.
    pub fn review(
        &self,
        existing: Vec<crate::RawMappingRow>,
        schema: &crate::mapping_schema::MappingSchema,
        ontology: &crate::mapping_ontology::Ontology,
    ) -> Vec<crate::RawMappingRow> {
        let mut rows = existing;
        let mut grouped: BTreeMap<(String, String), Vec<Proposal<'_>>> = BTreeMap::new();
        for p in self.proposals() {
            grouped
                .entry((p.capture.device.clone(), p.point.channel.address.clone()))
                .or_default()
                .push(p);
        }
        for ((device, address), choices) in grouped {
            let current: Vec<_> = choices.iter().filter(|p| !p.vanished).collect();
            let signatures: BTreeSet<_> = current
                .iter()
                .map(|p| (&p.point.name, &p.point.hints.names))
                .collect();
            let index = rows
                .iter()
                .position(|r| r.device == device && r.address == address);
            let mut row = index
                .map(|i| rows[i].clone())
                .unwrap_or_else(|| crate::RawMappingRow {
                    device: device.clone(),
                    address: address.clone(),
                    status: crate::mapping_rules::MappingStatus::Suggested
                        .as_str()
                        .into(),
                    ..Default::default()
                });
            let confirmed = crate::mapping_rules::MappingStatus::parse(&row.status)
                == Some(crate::mapping_rules::MappingStatus::Confirmed);
            if !confirmed
                && signatures.len() == 1
                && let Some(choice) = current.first()
            {
                let metadata = choice.point.hints.names.clone();
                let variable = kyubi_adapter_contract::discovery::BrowseVariable {
                    node: address.clone(),
                    name: choice.point.name.clone(),
                    display_name: choice.point.display_name.clone(),
                    path: choice.point.path.clone(),
                    parent_type: None,
                    suggested: kyubi_core::PayloadEncoding::Json,
                    names: metadata.clone(),
                };
                let known = crate::mapping_prefill::Known::default();
                crate::mapping_prefill::Prefill::new(ontology, &[], &known, schema)
                    .fill_row(&mut row, &variable, None);
                row.tag_name = choice.point.name.clone();
                row.display_name = choice.point.display_name.clone();
                if let Some(unit) = metadata.and_then(|names| names.unit) {
                    row.uom = unit;
                }
            }
            row.not_found = if current.is_empty() {
                "yes".into()
            } else {
                String::new()
            };
            row.extra
                .retain(|(key, _)| !key.starts_with("source-name:"));
            for p in &choices {
                let known = crate::mapping_prefill::Known::default();
                let variable = kyubi_adapter_contract::discovery::BrowseVariable {
                    node: address.clone(),
                    name: p.point.name.clone(),
                    display_name: p.point.display_name.clone(),
                    path: p.point.path.clone(),
                    parent_type: None,
                    suggested: kyubi_core::PayloadEncoding::Json,
                    names: p.point.hints.names.clone(),
                };
                let mut expected = crate::RawMappingRow::default();
                crate::mapping_prefill::Prefill::new(ontology, &[], &known, schema).fill_row(
                    &mut expected,
                    &variable,
                    None,
                );
                if let Some(unit) = p.point.hints.names.as_ref().and_then(|m| m.unit.clone()) {
                    expected.uom = unit;
                }
                let mut expected_cells: BTreeMap<String, String> = schema
                    .edit_fields()
                    .iter()
                    .filter_map(|column| {
                        let value = expected.cell(column);
                        (!value.is_empty()).then(|| (column.clone(), value.to_owned()))
                    })
                    .collect();
                // No semantic pack means only the literal source name is offered.
                if expected_cells.is_empty() {
                    expected_cells.insert("tag_name".into(), p.point.name.clone());
                }
                let detail = serde_json::json!({"digest":p.capture.digest,"name":p.point.name,"metadata":p.point.hints.names,"changed":p.changed,"vanished":p.vanished,"expected_cells":expected_cells,"reviewed":false});
                row.extra.push((
                    format!("source-name:{}", p.capture.source),
                    detail.to_string(),
                ));
            }
            match index {
                Some(index) => rows[index] = row,
                None => rows.push(row),
            }
        }
        rows
    }
    /// Confirmation/correction counts attributable to each source, computed from
    /// ordinary confirmed review rows; conflicting evidence is never preselected.
    pub fn feedback(&self, rows: &[crate::RawMappingRow]) -> BTreeMap<String, (usize, usize)> {
        let mut counts = BTreeMap::new();
        for p in self.proposals().into_iter().filter(|p| !p.vanished) {
            if let Some(row) = rows.iter().find(|r| {
                r.device == p.capture.device
                    && r.address == p.point.channel.address
                    && crate::mapping_rules::MappingStatus::parse(&r.status)
                        == Some(crate::mapping_rules::MappingStatus::Confirmed)
            }) {
                let key = format!("source-name:{}", p.capture.source);
                let Some(value) = row
                    .extra
                    .iter()
                    .find(|(k, _)| k == &key)
                    .and_then(|(_, v)| serde_json::from_str::<serde_json::Value>(v).ok())
                else {
                    continue;
                };
                if value["reviewed"] != true || value["digest"].as_str() != Some(&p.capture.digest)
                {
                    continue;
                }
                let Some(expected) = value["expected_cells"].as_object() else {
                    continue;
                };
                let count = counts.entry(p.capture.source.clone()).or_insert((0, 0));
                if !expected.is_empty()
                    && expected
                        .iter()
                        .all(|(column, value)| value.as_str() == Some(row.cell(column)))
                {
                    count.0 += 1;
                } else {
                    count.1 += 1;
                }
            }
        }
        counts
    }
}
/// Empty metadata is genuinely absent rather than an inferred classification.
pub fn metadata(point: &DiscoveredChannel) -> SourceNames {
    point.hints.names.clone().unwrap_or_default()
}
/// Human-readable source choices for the existing review inspector. Internal
/// provenance JSON is never rendered as the operator's review interface.
pub fn review_lines(row: &crate::RawMappingRow) -> Vec<String> {
    row.extra
        .iter()
        .filter(|(key, _)| key.starts_with("source-name:") || key=="source-browse")
        .filter_map(|(key, text)| {
            let value: serde_json::Value = serde_json::from_str(text).ok()?;
            if key=="source-browse" {return Some(format!("Browse source {} | {} | {} | type {} | unit {} | sort {} | origin {} — proposal only",value["source"].as_str().unwrap_or("").escape_debug(),value["name"].as_str().unwrap_or("").escape_debug(),value["metadata"]["comment"].as_str().unwrap_or("").escape_debug(),value["metadata"]["data_type"].as_str().unwrap_or("").escape_debug(),value["metadata"]["unit"].as_str().unwrap_or("").escape_debug(),value["metadata"]["sort"].as_str().unwrap_or("").escape_debug(),value["metadata"]["origin"].as_str().unwrap_or("").escape_debug()));}
            let source = key.strip_prefix("source-name:")?;
            let state = if value["vanished"] == true {
                "vanished; kept"
            } else if value["changed"] == true {
                "changed; proposal"
            } else {
                "proposal"
            };
            Some(format!(
                "Source {} | {} | {} | {state} | SHA-256 {}",
                source.escape_debug(),
                value["name"].as_str().unwrap_or("").escape_debug(),
                value["metadata"]["comment"]
                    .as_str()
                    .unwrap_or("")
                    .escape_debug(),
                value["digest"].as_str().unwrap_or("").escape_debug()
            ))
        })
        .collect()
}

/// Preserve literal live Browse metadata separately from guessed context cells.
pub fn browse_metadata(
    row: &mut crate::RawMappingRow,
    variable: &kyubi_adapter_contract::discovery::BrowseVariable,
) {
    let Some(names) = &variable.names else { return };
    row.extra.retain(|(key, _)| key != "source-browse");
    row.extra.push((
        "source-browse".into(),
        serde_json::json!({"source":row.device,"name":variable.name,"metadata":names}).to_string(),
    ));
}

/// Called only when the existing review session receives an explicit Yes answer.
/// Merely loading a previously confirmed mapping never confirms new proposals.
pub fn reviewed(row: &mut crate::RawMappingRow) {
    for (key, text) in &mut row.extra {
        if !key.starts_with("source-name:") {
            continue;
        }
        if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(text) {
            value["reviewed"] = serde_json::Value::Bool(true);
            *text = value.to_string();
        }
    }
}
