//! Offline projection of verified WAL records into standard Parquet.
use kyubi_core::{LogReplay, LogStoreError, SeqId};
use kyubi_presentation::arrow::Layout;
use kyubi_presentation::arrow::batch;
use parquet::{arrow::ArrowWriter, file::properties::WriterProperties};
use std::{future::poll_fn, io::Write, num::NonZeroUsize, ops::Range};

/// Errors that prevent publication of a complete export.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// The source could not be read.
    #[error(transparent)]
    Replay(#[from] LogStoreError),
    /// An expected sequence was absent from the source.
    #[error("WAL range is incomplete at record {0}")]
    Incomplete(SeqId),
    /// The requested range has no records.
    #[error("WAL export range must be nonempty")]
    Empty,
    /// Invalid caller-supplied output layout.
    #[error("{0}")]
    Layout(String),
    /// Arrow or Parquet could not represent the projection.
    #[error(transparent)]
    Parquet(#[from] parquet::errors::ParquetError),
}

/// Write one immutable sequence range. The caller supplies an unpublished
/// destination and publishes it only after this function succeeds.
pub async fn write_range(
    log: &dyn LogReplay,
    range: Range<SeqId>,
    batch_rows: NonZeroUsize,
    destination: impl Write + Send,
) -> Result<(), ExportError> {
    write_range_with_layout(log, range, batch_rows, destination, &Layout::default()).await
}
/// Export using a validated caller-owned column and quality layout.
pub async fn write_range_with_layout(
    log: &dyn LogReplay,
    range: Range<SeqId>,
    batch_rows: NonZeroUsize,
    destination: impl Write + Send,
    layout: &Layout,
) -> Result<(), ExportError> {
    layout.validate().map_err(ExportError::Layout)?;
    if range.is_empty() {
        return Err(ExportError::Empty);
    }
    let log_id = log.log().to_string();
    let schema = batch(&log_id, &[], layout)
        .map_err(parquet::errors::ParquetError::from)?
        .schema();
    let properties = WriterProperties::builder()
        .set_max_row_group_row_count(Some(batch_rows.get()))
        .build();
    let mut writer = ArrowWriter::try_new(destination, schema, Some(properties))?;
    let mut replay = log.replay(range.start);
    let mut expected = range.start;
    let mut rows = Vec::new();
    while expected < range.end {
        let envelope = poll_fn(|cx| replay.as_mut().poll_next(cx))
            .await
            .transpose()?
            .filter(|record| record.id() == expected)
            .ok_or(ExportError::Incomplete(expected))?;
        rows.push(envelope);
        if rows.len() == batch_rows.get() {
            writer.write(
                &batch(&log_id, &rows, layout).map_err(parquet::errors::ParquetError::from)?,
            )?;
            rows.clear();
        }
        expected = expected
            .next()
            .map_err(|_| ExportError::Incomplete(expected))?;
    }
    if !rows.is_empty() {
        writer
            .write(&batch(&log_id, &rows, layout).map_err(parquet::errors::ParquetError::from)?)?;
    }
    writer.close()?;
    Ok(())
}
