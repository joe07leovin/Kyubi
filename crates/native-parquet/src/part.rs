//! Rolling files use the same projection as an offline export.
use super::Result;
use bytes::Bytes;
use kyubi_core::Envelope;
use kyubi_presentation::arrow::{Layout, numeric_batch};
use parquet::arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder};

/// Verify the last envelope of a contiguous replay against its sealed hash in the file.
pub(crate) fn verifies(
    bytes: Bytes,
    column: &str,
    offset: usize,
    envelope: &Envelope,
) -> Result<bool> {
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

/// Append to an immutable, digest-verified active revision and close a complete replacement.
/// The caller bounds both input bytes and total rows before calling.
pub fn encode(
    log: &str,
    previous: Option<Bytes>,
    rows: &[Envelope],
    layout: &Layout,
    max_rows: usize,
) -> Result<Vec<u8>> {
    let next = numeric_batch(log, rows, layout)?;
    let mut out = Vec::new();
    let mut writer = ArrowWriter::try_new(&mut out, next.schema(), None)?;
    if let Some(bytes) = previous {
        let reader = ParquetRecordBatchReaderBuilder::try_new(bytes)?;
        let old_rows = usize::try_from(reader.metadata().file_metadata().num_rows()).ok();
        if reader.schema() != &next.schema()
            || old_rows.is_none_or(|n| n > max_rows.saturating_sub(rows.len()))
        {
            return Err("Active Parquet schema or row count changed".into());
        }
        for block in reader.with_batch_size(max_rows).build()? {
            writer.write(&block.map_err(parquet::errors::ParquetError::from)?)?;
        }
    }
    writer.write(&next)?;
    writer.close()?;
    Ok(out)
}
