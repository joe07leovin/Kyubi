//! Version 1 archives, read only: their manifest and parts stay byte for byte where they are; a
//! v2 archive continues one (its `start.predecessor`), and a replay into a v1 range is checked
//! against its parts here. Removed when no v1 archive is left to upgrade (installer report).
use crate::{Result, digest, storage::Store};
use bytes::Bytes;
use kyubi_core::Envelope;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use serde::Deserialize;

pub(crate) const MANIFEST: &str = "manifest.json";

#[derive(Deserialize)]
pub(crate) struct Manifest {
    files: Vec<Part>,
}

#[derive(Deserialize)]
struct Part {
    file: String,
    sha256: String,
    first: u64,
    rows: usize,
    last_hash: String,
    hash_column: String,
}

fn valid_file(name: &str) -> bool {
    name.strip_suffix(".parquet")
        .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()))
}

/// The v1 manifest of this log, with the sha of its bytes; none when there is none.
pub(crate) async fn read(
    store: &dyn Store,
    limit: usize,
    max_rows: usize,
) -> Result<Option<(Manifest, String)>> {
    let Some(snapshot) = store.read(MANIFEST, limit).await? else {
        return Ok(None);
    };
    let manifest: Manifest = serde_json::from_slice(&snapshot.bytes)?;
    let mut expected = None;
    for p in &manifest.files {
        ensure!(
            valid_file(&p.file)
                && p.file == format!("{}.parquet", p.sha256)
                && p.rows > 0
                && p.rows <= max_rows
                && expected.is_none_or(|id| id == p.first),
            "Invalid v1 archive manifest"
        );
        expected = Some(
            p.first
                .checked_add(p.rows as u64)
                .ok_or("Sequence overflow")?,
        );
    }
    Ok(Some((manifest, digest(&snapshot.bytes))))
}

impl Manifest {
    /// The position after its last part and that part's last hash; none for an empty one.
    pub fn next(&self) -> Option<(u64, String)> {
        let last = self.files.last()?;
        Some((
            last.first.checked_add(last.rows as u64)?,
            last.last_hash.clone(),
        ))
    }

    /// Each replayed envelope below the v1 frontier against its sealed hash in its part.
    pub async fn check_replay(
        &self,
        store: &dyn Store,
        rows: &[Envelope],
        max_file_bytes: usize,
    ) -> Result<()> {
        let mut rows = rows;
        while let Some(r) = rows.first() {
            let index = self.files.partition_point(|p| p.first <= r.id().get());
            let p = index
                .checked_sub(1)
                .and_then(|i| self.files.get(i))
                .ok_or("Replay predates archive")?;
            let offset = usize::try_from(r.id().get() - p.first)?;
            ensure!(offset < p.rows, "Replay evidence differs");
            let count = (p.rows - offset).min(rows.len());
            let data = store
                .read(&p.file, max_file_bytes)
                .await?
                .ok_or("Missing replay file")?;
            ensure!(digest(&data.bytes) == p.sha256, "Replay evidence differs");
            for (i, envelope) in rows[..count].iter().enumerate() {
                ensure!(
                    verifies(data.bytes.clone(), &p.hash_column, offset + i, envelope)?,
                    "Replay evidence differs"
                );
            }
            rows = &rows[count..];
        }
        Ok(())
    }
}

/// The envelope's sealed hash against row `offset` of a v1 part.
fn verifies(bytes: Bytes, column: &str, offset: usize, envelope: &Envelope) -> Result<bool> {
    let mut reader = ParquetRecordBatchReaderBuilder::try_new(bytes)?
        .with_offset(offset)
        .with_limit(1)
        .with_batch_size(1)
        .build()?;
    let row = reader.next().transpose()?.ok_or("Missing replay row")?;
    let hashes = row
        .column_by_name(column)
        .and_then(|array| {
            array
                .as_any()
                .downcast_ref::<arrow_array::FixedSizeBinaryArray>()
        })
        .ok_or("Missing sealed hash column")?;
    Ok(hashes.value(0) == envelope.hash().as_bytes())
}
