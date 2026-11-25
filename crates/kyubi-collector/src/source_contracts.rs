//! Each source's signed inbound contract (docs/designs/output-mapping.md, section 2c): the
//! source's own edge schema and the contract that maps its names into the central schema, kept
//! in the state folder. This module reads and keeps the record and knows no schema or source.
use anyhow::{Context, Result};
use kyubi_output_mapping::{Settings, Signed};
use std::path::{Path, PathBuf};

/// The folder, in the state folder, that holds each source's signed contract (`<source>.json`).
pub const FOLDER: &str = "source-contracts";

/// Where the signed inbound contracts live for a site.
#[must_use]
pub fn folder(config: &Path) -> PathBuf {
    crate::state::dir(config).join(FOLDER)
}

/// The signed contract of `source` in `folder`, if one is signed.
///
/// # Errors
/// The record does not read or is over the settings' byte limit.
pub fn signed(folder: &Path, source: &str, settings: &Settings) -> Result<Option<Signed>> {
    let path = folder.join(format!("{source}.json"));
    let limit = std::num::NonZeroUsize::new(settings.max_bytes).context("max_bytes is zero")?;
    let text = match kyubi_fs::read_bounded(&path, limit) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let signed: Signed = serde_json::from_slice(&text)
        .with_context(|| format!("{} is not an inbound contract", path.display()))?;
    Ok(Some(signed))
}

/// Keep `signed` as the contract of `source` in `folder` (written whole, then moved in place).
///
/// # Errors
/// The folder or the file cannot be written.
pub fn keep(folder: &Path, source: &str, signed: &Signed) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(signed)?;
    std::fs::create_dir_all(folder)
        .and_then(|()| kyubi_fs::save(&folder.join(format!("{source}.json")), &bytes))
        .with_context(|| format!("the contract of {source} was not kept"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_contract_reads_back_and_a_missing_one_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let (library, settings) = crate::output_contracts::library().unwrap();
        let central = kyubi_output_mapping::Central::shipped().unwrap();
        assert!(signed(dir.path(), "s", &settings).unwrap().is_none());
        let tags = [kyubi_output_mapping::SourceTag {
            name: "G/N/D/m".into(),
            ..Default::default()
        }];
        let p = kyubi_output_mapping::propose_source(
            "s",
            &tags,
            &[library.get("sparkplug-paths").unwrap()],
            None,
            None,
            &central,
            &settings,
        )
        .unwrap();
        let record = Signed {
            schema: p.schema,
            contract: p.contract,
        };
        keep(dir.path(), "s", &record).unwrap();
        assert_eq!(signed(dir.path(), "s", &settings).unwrap(), Some(record));
        std::fs::write(dir.path().join("bad.json"), b"{").unwrap();
        assert!(signed(dir.path(), "bad", &settings).is_err());
    }
}
