//! Versioned semantic patterns contain no addresses, place, endpoints or credentials.
use anyhow::{Context as _, anyhow};
use kyubi_context::mapping_template::{EquipmentTemplate, TemplateField};
use kyubi_core::PayloadEncoding;
use serde::{Deserialize, Serialize};
use std::path::Path;
// Immutable file-format revision: semantic roles now use a neutral stored key.
const STORE_VERSION: u32 = 2;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    version: u32,
    templates: Vec<Pattern>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pattern {
    name: String,
    class: String,
    fields: Vec<Field>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Field {
    signal: String,
    measure: String,
    uom: String,
    role: String,
    encoding: String,
}
/// Read every pattern or refuse malformed store; never silently use a subset.
pub(crate) fn read(path: &Path) -> anyhow::Result<Vec<EquipmentTemplate>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let store: Store =
        serde_json::from_slice(&bytes).context("invalid equipment template store")?;
    if store.version != STORE_VERSION {
        return Err(anyhow!("unsupported equipment template version"));
    }
    let mut result = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for pattern in store.templates {
        if !names.insert(pattern.name.clone()) {
            return Err(anyhow!("duplicate equipment template name"));
        }
        let fields = pattern
            .fields
            .into_iter()
            .map(|f| {
                Ok(TemplateField {
                    signal: f.signal,
                    measure: f.measure,
                    uom: f.uom,
                    role: f.role,
                    encoding: PayloadEncoding::from_name(&f.encoding)
                        .ok_or_else(|| anyhow!("unknown template encoding"))?,
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let pattern = EquipmentTemplate {
            name: pattern.name,
            class: pattern.class,
            fields,
        };
        pattern.validate()?;
        result.push(pattern);
    }
    Ok(result)
}
/// Capture is explicit and cannot overwrite a saved pattern with the same name.
pub(crate) fn store(path: &Path, pattern: EquipmentTemplate) -> anyhow::Result<()> {
    pattern.validate()?;
    let _lock = kyubi_collector::files::lock_destination(path)?;
    let mut templates = read(path)?;
    if templates.iter().any(|p| p.name == pattern.name) {
        return Err(anyhow!(
            "template name already exists; choose a different name"
        ));
    }
    templates.push(pattern);
    let templates = templates
        .into_iter()
        .map(|p| Pattern {
            name: p.name,
            class: p.class,
            fields: p
                .fields
                .into_iter()
                .map(|f| Field {
                    signal: f.signal,
                    measure: f.measure,
                    uom: f.uom,
                    role: f.role,
                    encoding: f.encoding.name().into(),
                })
                .collect(),
        })
        .collect();
    kyubi_collector::files::write_atomically(
        path,
        &serde_json::to_vec_pretty(&Store {
            version: STORE_VERSION,
            templates,
        })?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neutral_roles_round_trip_in_the_new_store_revision_and_old_revisions_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("patterns.json");
        let pattern = EquipmentTemplate {
            name: "reviewed-pattern".into(),
            class: "custom-class".into(),
            fields: vec![TemplateField {
                signal: "campaign".into(),
                measure: String::new(),
                uom: String::new(),
                role: "campaign-code".into(),
                encoding: PayloadEncoding::Utf8,
            }],
        };
        store(&path, pattern.clone()).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["version"], STORE_VERSION);
        assert_eq!(json["templates"][0]["fields"][0]["role"], "campaign-code");
        assert_eq!(read(&path).unwrap(), vec![pattern]);
        let previous = br#"{"version":1,"templates":[]}"#;
        std::fs::write(&path, previous).unwrap();
        assert!(
            read(&path)
                .unwrap_err()
                .to_string()
                .contains("unsupported equipment template version")
        );
        assert_eq!(std::fs::read(&path).unwrap(), previous);
    }
}
