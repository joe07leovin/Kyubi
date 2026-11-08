//! Read-only acknowledged mapping audit lookup using the existing integrity reader.
//! No configuration repository, source session, repair or writer is owned here.
use crate::{Manifest, WalConfig, WalReader};
use kyubi_core::{
    Alarm, AlarmSink, Limit, LogId, LogKind, MappingChange, Record, SeqId,
    configuration::StoragePolicy,
};
use std::{io, num::NonZeroUsize, path::Path, sync::Arc};
fn invalid(message: &'static str) -> io::Error {
    io::Error::other(message)
}
struct NoAlarms;
impl AlarmSink for NoAlarms {
    fn raise(&self, _: Alarm) {}
}
/// Read the acknowledged tail through the existing WAL integrity reader, without repair.
/// A single record is structural: only the final sealed import binds the active pointer.
pub fn last_audit(
    dir: &Path,
    storage: StoragePolicy,
) -> io::Result<Option<(LogId, MappingChange)>> {
    if !dir.try_exists()? {
        return Ok(None);
    }
    let limit = NonZeroUsize::new(crate::manifest::MAX_MANIFEST_LEN)
        .ok_or_else(|| invalid("Invalid manifest format bound"))?;
    let bytes = kyubi_fs::read_bounded(&dir.join(crate::names::MANIFEST_FILE), limit)?;
    let manifest =
        Manifest::decode(&bytes).map_err(|_| invalid("Mapping history manifest is invalid"))?;
    if manifest.log.kind != LogKind::Mapping {
        return Err(invalid("Expected a mapping-history log"));
    }
    let log = manifest.log.clone();
    let config = WalConfig::builder(dir, manifest.log, manifest.mode, Arc::new(NoAlarms))
        .policy(storage)
        .build()
        .map_err(|_| invalid("Mapping history reader policy is invalid"))?;
    let reader = WalReader::open_detached(config).map_err(|_| {
        invalid("Mapping history integrity cannot be verified; restore or recover it")
    })?;
    let Some(head) = reader
        .durable_head()
        .map_err(|_| invalid("Mapping history acknowledged head cannot be read"))?
    else {
        return Ok(None);
    };
    let since = if head.id().get() > 1 {
        Some(
            SeqId::new(head.id().get() - 1)
                .map_err(|_| invalid("Invalid mapping history sequence"))?,
        )
    } else {
        None
    };
    let rows = reader
        .rows_since_blocking(
            since,
            Limit::new(1).map_err(|_| invalid("Invalid audit-tail selection"))?,
        )
        .map_err(|_| invalid("Mapping history acknowledged record cannot be verified"))?;
    let row = rows
        .last()
        .ok_or_else(|| invalid("Mapping history acknowledged record is missing"))?;
    if row.id() != head.id() || row.hash() != head.hash() {
        return Err(invalid(
            "Mapping history changed while capturing its audit; retry capture",
        ));
    }
    match row.record() {
        Record::MappingChange(change) => Ok(Some((log, change.clone()))),
        _ => Err(invalid("Mapping history contains an unexpected record")),
    }
}
