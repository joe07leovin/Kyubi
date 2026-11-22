//! The stored mapping as the read-only views (`ontology show`, `model show`) see it.

use std::path::Path;

use anyhow::Context as _;
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_mapping_csv::read_mapping;

/// Every row of the stored mapping, with the engineer's decisions.
pub struct Stored {
    /// The rows; none if nothing was imported yet.
    pub rows: Vec<RawMappingRow>,
}

impl Stored {
    /// The rows that are mapped: "Use it?" = Yes.
    pub fn mapped(&self) -> impl Iterator<Item = &RawMappingRow> {
        self.rows
            .iter()
            .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
    }

    /// The rows the engineer answered No.
    pub fn declined(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Ignore))
            .count()
    }
}

/// The current stored mapping of this edge (its state folder); empty if none was imported.
pub fn load(config: &Path) -> anyhow::Result<Stored> {
    let store = kyubi_collector::state::store(config);
    let held = kyubi_collector::mapping_bundle::current(&store)?;
    let bytes = match std::fs::read(&held.mapping) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Stored { rows: Vec::new() });
        }
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", held.mapping.display())),
    };
    let schema = kyubi_collector::workspace::load_for_edit(config)?
        .context
        .mapping_schema()?;
    decode(&held.mapping, &schema, &bytes)
}

/// Read a captured mapping without triggering workspace repair.
pub fn load_captured(
    path: &Path,
    schema: &kyubi_context::mapping_schema::MappingSchema,
    limit: std::num::NonZeroUsize,
) -> anyhow::Result<Stored> {
    match kyubi_fs::read_bounded(path, limit) {
        Ok(bytes) => decode(path, schema, &bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(Stored { rows: Vec::new() })
        }
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn decode(
    path: &Path,
    schema: &kyubi_context::mapping_schema::MappingSchema,
    bytes: &[u8],
) -> anyhow::Result<Stored> {
    let rows = read_mapping(schema, bytes)
        .with_context(|| format!("the stored mapping {} cannot be read", path.display()))?;
    Ok(Stored { rows })
}
