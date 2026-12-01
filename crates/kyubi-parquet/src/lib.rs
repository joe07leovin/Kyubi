//! Offline projection of a verified WAL range into standard Parquet, through the CLR writer
//! (hole 60): the rows are [`Writer::rows`] of a row profile (the shipped `readable-row` by the
//! export command's default), one Parquet file per profile table that has rows. This crate opens
//! the log and hands its envelopes to the writer ([`write_range_with`]); building Arrow arrays
//! from the typed rows is [`encode`]'s alone, which names no model type.
mod encode;
#[cfg(test)]
mod tests;

use std::{future::poll_fn, io::Write, num::NonZeroUsize, ops::Range};

use kyubi_clr::output::Family;
use kyubi_clr::writer::{Writer, shipped_formats, shipped_profile};
use kyubi_core::{Envelope, Kind, LogReplay, LogStoreError, SeqId};

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error(transparent)]
    Replay(#[from] LogStoreError),
    #[error("WAL range is incomplete at record {0}")]
    Incomplete(SeqId),
    #[error("WAL export range must be nonempty")]
    Empty,
    /// The format is not shipped, does not load, or writes no rows.
    #[error("{0}")]
    Format(String),
    /// The profile's columns cannot be written as Parquet (`[native.parquet]`).
    #[error("{0}")]
    Profile(String),
    /// The format refuses a record of the range: the export is the complete range or nothing.
    #[error("record {at} is refused by the format, nothing was exported: {why}")]
    Refused { at: SeqId, why: String },
    /// A row does not hold the cells its table's columns declare.
    #[error("{0}")]
    Encoding(String),
    #[error(transparent)]
    Clr(#[from] kyubi_clr::Error),
    #[error(transparent)]
    Arrow(#[from] arrow_schema::ArrowError),
    #[error(transparent)]
    Parquet(#[from] parquet::errors::ParquetError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Where the files of one export go: one per table that has rows, created when its first row
/// comes and finished (its Parquet footer written) once the whole range is written. The caller
/// publishes them only after [`write_range`] succeeds.
pub trait Destination {
    type File: Write + Send;
    /// A new, empty file for `table` (the profile's table name).
    ///
    /// # Errors
    /// The file cannot be made.
    fn create(&mut self, table: &str) -> std::io::Result<Self::File>;
    /// `file` of `table` is complete.
    ///
    /// # Errors
    /// The file cannot be finished (sealed, synced).
    fn finish(&mut self, table: &str, file: Self::File) -> std::io::Result<()>;
}

/// The values an export wrote as no value (the format's rules, such as text holding NUL): how
/// many, and the first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lost {
    pub values: u64,
    /// The position of the record of the first.
    pub at: u64,
    pub field: String,
    pub reason: String,
}

/// What one export wrote.
#[derive(Debug, Default)]
pub struct Exported {
    /// Each table with rows and how many, in table-name order.
    pub tables: Vec<(String, u64)>,
    /// Records the format declares not sent (skipped, never a file's rows).
    pub not_sent: u64,
    /// The values written as no value (a recorded loss, never a failed export): how many, and
    /// the first.
    pub lost: Option<Lost>,
}

/// The shipped version of the format `id` (`id@version`): what an export writes when it names
/// no version.
///
/// # Errors
/// The format is not shipped or does not load.
pub fn shipped_format(id: &str) -> Result<String, ExportError> {
    let text = shipped_profile(id)
        .ok_or_else(|| ExportError::Format(format!("format `{id}` is not shipped")))?;
    let writer = Writer::load(&shipped_formats()?, text)?;
    Ok(writer.profile().cite())
}

/// Write one immutable sequence range as the rows of the shipped `format` (`id@version`);
/// `in_force` says which record kinds stay in force until the next of their kind (the kinds'
/// owners say), so the range's readings resolve against the context in force where it starts.
///
/// # Errors
/// As [`write_range_with`], and the format is not shipped at that version.
pub async fn write_range<D: Destination>(
    log: &dyn LogReplay,
    range: Range<SeqId>,
    batch_rows: NonZeroUsize,
    format: &str,
    in_force: &dyn Fn(&Kind) -> bool,
    destination: &mut D,
) -> Result<Exported, ExportError> {
    let writer = Writer::shipped(format).map_err(ExportError::Format)?;
    write_range_with(log, range, batch_rows, writer, in_force, destination).await
}

/// The newest record before `from` whose kind stays in force (`in_force`): what the records
/// from `from` on are read against, as if the log had been read from its start.
///
/// # Errors
/// The log does not replay.
async fn in_force_before(
    log: &dyn LogReplay,
    from: SeqId,
    in_force: &dyn Fn(&Kind) -> bool,
) -> Result<Option<Envelope>, ExportError> {
    let mut newest = None;
    let mut replay = log.replay(SeqId::FIRST);
    while let Some(next) = poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
        let envelope = next?;
        if envelope.id() >= from {
            break;
        }
        if in_force(&envelope.kind()) {
            newest = Some(envelope);
        }
    }
    Ok(newest)
}

/// Write one immutable sequence range as `writer`'s rows, `batch_rows` records per CLR batch
/// and at most `batch_rows` rows per row group, read against the record in force where it
/// starts (`in_force`, as [`write_range`]).
///
/// # Errors
/// The range is empty or incomplete, the profile writes no rows or its columns cannot be
/// written as Parquet, a record is refused, or a file cannot be written.
pub async fn write_range_with<D: Destination>(
    log: &dyn LogReplay,
    range: Range<SeqId>,
    batch_rows: NonZeroUsize,
    mut writer: Writer,
    in_force: &dyn Fn(&Kind) -> bool,
    destination: &mut D,
) -> Result<Exported, ExportError> {
    if range.is_empty() {
        return Err(ExportError::Empty);
    }
    if writer.profile().profile().family != Family::Row {
        return Err(ExportError::Format(format!(
            "format {} writes no rows",
            writer.profile().cite()
        )));
    }
    writer.open(log.log().clone());
    if let Some(record) = in_force_before(log, range.start, in_force).await? {
        writer.resume(&record);
    }
    let mut tables = encode::Tables::new(writer.profile().clone(), batch_rows);
    let mut not_sent = 0;
    let mut replay = log.replay(range.start);
    let mut expected = range.start;
    let mut envelopes = Vec::with_capacity(batch_rows.get());
    while expected < range.end {
        let envelope = poll_fn(|cx| replay.as_mut().poll_next(cx))
            .await
            .transpose()?
            .filter(|record| record.id() == expected)
            .ok_or(ExportError::Incomplete(expected))?;
        envelopes.push(envelope);
        if envelopes.len() == batch_rows.get() {
            not_sent += write_batch(&mut writer, &envelopes, &mut tables, destination)?;
            envelopes.clear();
        }
        expected = expected
            .next()
            .map_err(|_| ExportError::Incomplete(expected))?;
    }
    if !envelopes.is_empty() {
        not_sent += write_batch(&mut writer, &envelopes, &mut tables, destination)?;
    }
    Ok(Exported {
        tables: tables.finish(destination)?,
        not_sent,
        lost: writer.lost().map(|l| Lost {
            values: l.values,
            at: l.at,
            field: l.field,
            reason: l.reason,
        }),
    })
}

/// One CLR batch of `envelopes` written to its tables; how many records it declared not sent.
fn write_batch<D: Destination>(
    writer: &mut Writer,
    envelopes: &[Envelope],
    tables: &mut encode::Tables<D::File>,
    destination: &mut D,
) -> Result<u64, ExportError> {
    let mut batch = writer.rows(envelopes)?;
    if let Some((at, why)) = batch.refused.take() {
        return Err(ExportError::Refused { at, why });
    }
    writer.commit(&batch);
    let not_sent = u64::try_from(batch.not_sent.len()).unwrap_or(u64::MAX);
    tables.push(batch.items.into_iter().map(|(_, row)| row), destination)?;
    Ok(not_sent)
}
