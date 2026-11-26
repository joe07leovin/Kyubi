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

/// Exact bytes checked for review and ready for atomic replacement.
pub struct Prepared {
    path: PathBuf,
    bytes: Vec<u8>,
}

/// Why a candidate cannot be stored in the signed contract format.
#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    /// Serialization failed.
    #[error(transparent)]
    Encode(#[from] serde_json::Error),
    /// Reopening the candidate would exceed the configured read budget.
    #[error("signed source contract needs {bytes} bytes; configured limit is {limit}")]
    TooLarge {
        /// Encoded length in bytes.
        bytes: usize,
        /// Site budget in bytes.
        limit: usize,
    },
}

/// Prepare the representation read by [`signed`], without touching the current file.
///
/// # Errors
/// The record cannot be encoded or would exceed the site's byte limit.
pub fn prepare(
    folder: &Path,
    source: &str,
    signed: &Signed,
    settings: &Settings,
) -> Result<Prepared, PrepareError> {
    let bytes = serde_json::to_vec_pretty(signed)?;
    if bytes.len() > settings.max_bytes {
        return Err(PrepareError::TooLarge {
            bytes: bytes.len(),
            limit: settings.max_bytes,
        });
    }
    Ok(Prepared {
        path: folder.join(format!("{source}.json")),
        bytes,
    })
}

impl Prepared {
    /// Store the exact checked bytes atomically.
    ///
    /// # Errors
    /// The folder or file cannot be written.
    pub fn keep(self) -> Result<()> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        kyubi_fs::save(&self.path, &self.bytes)
            .with_context(|| format!("cannot keep {}", self.path.display()))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn candidate(
        library: &kyubi_output_mapping::Library,
        central: &kyubi_output_mapping::Central,
        settings: &Settings,
    ) -> Signed {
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
            central,
            settings,
        )
        .unwrap();
        Signed {
            schema: p.schema,
            contract: p.contract,
        }
    }

    #[test]
    fn a_kept_contract_reads_back_and_a_missing_one_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let (library, settings) = crate::output_contracts::library().unwrap();
        let central = kyubi_output_mapping::Central::shipped().unwrap();
        assert!(signed(dir.path(), "s", &settings).unwrap().is_none());
        let record = candidate(&library, &central, &settings);
        prepare(dir.path(), "s", &record, &settings)
            .unwrap()
            .keep()
            .unwrap();
        assert_eq!(signed(dir.path(), "s", &settings).unwrap(), Some(record));
        std::fs::write(dir.path().join("bad.json"), b"{").unwrap();
        assert!(signed(dir.path(), "bad", &settings).is_err());
    }

    #[test]
    fn exact_byte_limit_reopens_and_one_extra_byte_preserves_the_signed_file() {
        let dir = tempfile::tempdir().unwrap();
        let (library, mut settings) = crate::output_contracts::library().unwrap();
        let central = kyubi_output_mapping::Central::shipped().unwrap();
        let mut record = candidate(&library, &central, &settings);
        record.contract.version = 9;
        let expected = serde_json::to_vec_pretty(&record).unwrap();
        settings.max_bytes = expected.len();
        prepare(dir.path(), "s", &record, &settings)
            .unwrap()
            .keep()
            .unwrap();
        assert_eq!(
            signed(dir.path(), "s", &settings).unwrap().as_ref(),
            Some(&record)
        );
        let mut larger = record.clone();
        larger.contract.version = 10;
        assert!(matches!(prepare(dir.path(), "s", &larger, &settings),
            Err(PrepareError::TooLarge { bytes, limit }) if bytes == expected.len() + 1 && limit == expected.len()));
        assert_eq!(std::fs::read(dir.path().join("s.json")).unwrap(), expected);
        assert_eq!(signed(dir.path(), "s", &settings).unwrap(), Some(record));
    }
}
