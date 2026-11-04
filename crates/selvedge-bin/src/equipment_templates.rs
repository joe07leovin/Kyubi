//! Versioned semantic patterns contain no addresses, place, endpoints or credentials.
use anyhow::{Context as _, anyhow};
use selvedge_core::PayloadEncoding;
use selvedge_core::mapping_template::{EquipmentTemplate, TemplateField};
use serde::{Deserialize, Serialize};
use std::path::Path;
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
    batch_role: String,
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
    if store.version != 1 {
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
                    batch_role: f.batch_role,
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
    let _lock = crate::mapping_export::lock_destination(path)?;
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
                    batch_role: f.batch_role,
                    encoding: f.encoding.name().into(),
                })
                .collect(),
        })
        .collect();
    crate::mapping_export::write_atomically(
        path,
        &serde_json::to_vec_pretty(&Store {
            version: 1,
            templates,
        })?,
    )
}
