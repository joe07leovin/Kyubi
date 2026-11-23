//! Read-only lookup of a log's last acknowledged record, through the existing integrity reader,
//! opened as the caller's kind. No configuration repository, source session, repair or writer is
//! owned here, and no record kind is named.
use crate::{Manifest, WalConfig, WalReader};
use kyubi_adapter_contract::configuration::StoragePolicy;
use kyubi_core::{Alarm, AlarmSink, KindOwners, Limit, LogId, LogKind, RecordKind, SeqId};
use std::{io, num::NonZeroUsize, path::Path, sync::Arc};
fn invalid(message: &'static str) -> io::Error {
    io::Error::other(message)
}
struct NoAlarms;
impl AlarmSink for NoAlarms {
    fn raise(&self, _: Alarm) {}
}
/// The last acknowledged record of the `kind` log in `dir`, opened as `T`; `None` when the log
/// is absent or empty.
///
/// # Errors
/// The log is another kind, cannot be verified, changed while read, or its last record is not
/// The caller's at-rest choice for the log it reads (the site's cipher, or a named plaintext):
/// infrastructure holds no cipher of its own.
pub type AtRestChoice = fn(crate::WalConfigBuilder) -> crate::WalConfigBuilder;

/// a `T`.
pub fn last_record<T: RecordKind>(
    dir: &Path,
    kind: LogKind,
    storage: StoragePolicy,
    owners: &KindOwners,
    at_rest: AtRestChoice,
) -> io::Result<Option<(LogId, T)>> {
    last_record_within::<T>(dir, kind, storage, owners, 1, at_rest)
}

/// The last record of kind `T` among the log's last `within` records: other kinds sealed after
/// it (at most `within - 1`) are passed over; anything else there is refused.
///
/// # Errors
/// As [`last_record`]; also when none of the last `within` records is a `T`.
pub fn last_record_within<T: RecordKind>(
    dir: &Path,
    kind: LogKind,
    storage: StoragePolicy,
    owners: &KindOwners,
    within: usize,
    at_rest: AtRestChoice,
) -> io::Result<Option<(LogId, T)>> {
    if !dir.try_exists()? {
        return Ok(None);
    }
    let limit = NonZeroUsize::new(crate::manifest::MAX_MANIFEST_LEN)
        .ok_or_else(|| invalid("Invalid manifest format bound"))?;
    let bytes = kyubi_fs::read_bounded(&dir.join(crate::names::MANIFEST_FILE), limit)?;
    let manifest = Manifest::decode(&bytes).map_err(|_| invalid("Log manifest is invalid"))?;
    if manifest.log.kind != kind {
        return Err(invalid("The log is not of the expected kind"));
    }
    let log = manifest.log.clone();
    let config = at_rest(WalConfig::builder(
        dir,
        manifest.log,
        manifest.mode,
        Arc::new(NoAlarms),
    ))
    .policy(storage)
    .owners(owners.clone())
    .build()
    .map_err(|_| invalid("Log reader policy is invalid"))?;
    let reader = WalReader::open_detached(config)
        .map_err(|_| invalid("Log integrity cannot be verified; restore or recover it"))?;
    let Some(head) = reader
        .durable_head()
        .map_err(|_| invalid("Log acknowledged head cannot be read"))?
    else {
        return Ok(None);
    };
    let within = within.max(1);
    let back = u64::try_from(within).unwrap_or(u64::MAX);
    let since = if head.id().get() > back {
        Some(SeqId::new(head.id().get() - back).map_err(|_| invalid("Invalid log sequence"))?)
    } else {
        None
    };
    let rows = reader
        .rows_since_blocking(
            since,
            Limit::new(u32::try_from(within).unwrap_or(u32::MAX))
                .map_err(|_| invalid("Invalid audit-tail selection"))?,
        )
        .map_err(|_| invalid("Log acknowledged record cannot be verified"))?;
    let row = rows
        .last()
        .ok_or_else(|| invalid("Log acknowledged record is missing"))?;
    if row.id() != head.id() || row.hash() != head.hash() {
        return Err(invalid(
            "Log changed while capturing its audit; retry capture",
        ));
    }
    for row in rows.iter().rev() {
        if let Some(found) = row.open::<T>() {
            return found
                .map(|value| Some((log.clone(), value)))
                .map_err(|_| invalid("Log contains an unexpected record"));
        }
    }
    Err(invalid("Log contains an unexpected record"))
}
