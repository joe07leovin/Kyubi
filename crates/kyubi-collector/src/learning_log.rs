//! The site's learning log: the sealed results of the learning engine (model versions, training
//! runs, decisions on them), beside the state store. It is a derived log (records worked out
//! from the readings), which takes the learning crate's named kinds; the definitions log takes
//! only the kinds the kinds table names for it. Readers replay it; one writer at a time in this
//! process.

use anyhow::Result;
use kyubi_core::{Envelope, Limit, LogKind, Record};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// One change is sealed at a time in this process, so a check and its record see one log.
pub static WRITING: Mutex<()> = Mutex::new(());

/// The log's folder.
pub fn dir(config: &Path) -> PathBuf {
    crate::state::store(config).with_file_name("learning")
}

/// Every record of the log, oldest first, read `page` at a time; none when there is no log.
///
/// # Errors
/// The log cannot be opened or read.
pub fn read(config: &Path, page: Limit) -> Result<Vec<Envelope>> {
    crate::definitions_log::read_at(config, dir(config), LogKind::Derived, page)
}

/// Append `records` and return once they are durable. The caller holds [`WRITING`] across its
/// check and this call.
///
/// # Errors
/// The log cannot be opened or written.
pub fn seal(config: &Path, records: Vec<Record>) -> Result<()> {
    crate::definitions_log::seal_at(config, dir(config), LogKind::Derived, records)
}
