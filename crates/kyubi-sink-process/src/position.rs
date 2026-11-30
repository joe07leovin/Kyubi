use kyubi_adapter_contract::adapter_sink::{
    KeptInForce, KeptRecord, LossStore, LossSummary, PositionStore, SetAsideError, SetAsideRecord,
    SetAsideStore, SetAsideSummary,
};
use kyubi_core::{AdapterError, LogId, SeqId};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

/// Atomic independent destination progress. Hash-bound filenames never use user paths.
/// Records a destination never accepts are kept beside the position, under the same name.
pub struct FilePositions {
    directory: PathBuf,
}
const ASIDE: &str = "aside";
const SEAL: &[u8] = b"kyubi/set-aside/v1\0";
const STOPPED: &str = "stopped";
const NAME: &str = "destination";
const RECORD: &str = "record";
const IN_FORCE: &str = "in-force";
const IN_FORCE_SEAL: &[u8] = b"kyubi/in-force/v1\0";
const LOST: &str = "lost";
const LOST_SEAL: &[u8] = b"kyubi/lost/v1\0";
/// One destination's counted losses as kept: its name, the count, the first cause and the newest
/// position counted.
struct Counted {
    name: String,
    values: u64,
    first_cause: String,
    through: SeqId,
}
impl FilePositions {
    /// Capture the composition-owned progress directory, outside the live log.
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }
    fn key(destination: &str, log: &LogId) -> kyubi_core::Hash32 {
        let mut hash = Sha256::new();
        hash.update(b"kyubi/sink-position/v1\0");
        hash.update((destination.len() as u64).to_be_bytes());
        hash.update(destination.as_bytes());
        hash.update(log.genesis().as_bytes());
        kyubi_core::Hash32::from_bytes(hash.finalize().into())
    }
    fn path(&self, destination: &str, log: &LogId) -> PathBuf {
        self.directory
            .join(format!("{}.position", Self::key(destination, log)))
    }
    /// Where the record in force kept with the checkpoint lives, beside it.
    fn in_force_path(&self, destination: &str, log: &LogId) -> PathBuf {
        self.path(destination, log).with_extension(IN_FORCE)
    }
    /// Sealed bytes: fixed label, the record, the prior and its checkpoint, then SHA-256.
    fn encode_in_force(kept: &KeptInForce) -> Vec<u8> {
        fn record(bytes: &mut Vec<u8>, record: Option<&KeptRecord>) {
            match record {
                None => bytes.push(0),
                Some((at, wire)) => {
                    bytes.push(1);
                    bytes.extend(at.get().to_be_bytes());
                    bytes.extend((wire.len() as u64).to_be_bytes());
                    bytes.extend(wire);
                }
            }
        }
        let mut bytes = IN_FORCE_SEAL.to_vec();
        record(&mut bytes, kept.record.as_ref());
        match &kept.prior {
            None => bytes.push(0),
            Some((prior, through)) => {
                bytes.push(1);
                record(&mut bytes, prior.as_ref());
                bytes.extend(through.get().to_be_bytes());
            }
        }
        let seal: [u8; 32] = Sha256::digest(&bytes).into();
        bytes.extend(seal);
        bytes
    }
    fn decode_in_force(bytes: &[u8]) -> Option<KeptInForce> {
        fn take<'a>(rest: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
            let (head, tail) = rest.split_at_checked(n)?;
            *rest = tail;
            Some(head)
        }
        fn number(rest: &mut &[u8]) -> Option<u64> {
            Some(u64::from_be_bytes(take(rest, 8)?.try_into().ok()?))
        }
        fn flag(rest: &mut &[u8]) -> Option<bool> {
            match take(rest, 1)? {
                [0] => Some(false),
                [1] => Some(true),
                _ => None,
            }
        }
        fn record(rest: &mut &[u8]) -> Option<Option<KeptRecord>> {
            if !flag(rest)? {
                return Some(None);
            }
            let at = SeqId::new(number(rest)?).ok()?;
            let length = usize::try_from(number(rest)?).ok()?;
            Some(Some((at, take(rest, length)?.to_vec())))
        }
        let (body, seal) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
        if Sha256::digest(body).as_slice() != seal {
            return None;
        }
        let mut rest = body.strip_prefix(IN_FORCE_SEAL)?;
        let kept = record(&mut rest)?;
        let prior = if flag(&mut rest)? {
            let prior = record(&mut rest)?;
            Some((prior, SeqId::new(number(&mut rest)?).ok()?))
        } else {
            None
        };
        rest.is_empty().then_some(KeptInForce {
            record: kept,
            prior,
        })
    }
    /// Where one destination's counted losses live, beside its bookmark.
    fn lost_path(&self, destination: &str, log: &LogId) -> PathBuf {
        self.path(destination, log).with_extension(LOST)
    }
    /// Sealed bytes: fixed label, position, count, first cause, name, then SHA-256.
    fn encode_lost(counted: &Counted) -> Vec<u8> {
        let mut bytes = LOST_SEAL.to_vec();
        bytes.extend(counted.through.get().to_be_bytes());
        bytes.extend(counted.values.to_be_bytes());
        for text in [&counted.first_cause, &counted.name] {
            bytes.extend((text.len() as u64).to_be_bytes());
            bytes.extend(text.as_bytes());
        }
        let seal: [u8; 32] = Sha256::digest(&bytes).into();
        bytes.extend(seal);
        bytes
    }
    fn decode_lost(bytes: &[u8]) -> Option<Counted> {
        fn take<'a>(rest: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
            let (head, tail) = rest.split_at_checked(n)?;
            *rest = tail;
            Some(head)
        }
        fn number(rest: &mut &[u8]) -> Option<u64> {
            Some(u64::from_be_bytes(take(rest, 8)?.try_into().ok()?))
        }
        fn text(rest: &mut &[u8]) -> Option<String> {
            let length = usize::try_from(number(rest)?).ok()?;
            String::from_utf8(take(rest, length)?.to_vec()).ok()
        }
        let (body, seal) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
        if Sha256::digest(body).as_slice() != seal {
            return None;
        }
        let mut rest = body.strip_prefix(LOST_SEAL)?;
        let through = SeqId::new(number(&mut rest)?).ok()?;
        let values = number(&mut rest)?;
        let first_cause = text(&mut rest)?;
        let name = text(&mut rest)?;
        rest.is_empty().then_some(Counted {
            name,
            values,
            first_cause,
            through,
        })
    }
    /// The counted losses kept at `path`; none when nothing was counted. A damaged file is an
    /// error naming it, never a count of zero.
    fn read_lost(path: &Path) -> Result<Option<Counted>, AdapterError> {
        match std::fs::read(path) {
            Ok(bytes) => Self::decode_lost(&bytes)
                .map(Some)
                .ok_or_else(|| format!("the loss count {} is damaged", path.display()).into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{} cannot be read: {e}", path.display()).into()),
        }
    }
    /// Every destination with values counted as lost, named as configured. Read only.
    pub fn loss_summaries(&self) -> Result<Vec<(String, LossSummary)>, AdapterError> {
        let entries = match std::fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut summaries = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) != Some(LOST) {
                continue;
            }
            if let Some(counted) = Self::read_lost(&path)? {
                summaries.push((
                    counted.name,
                    LossSummary {
                        values: counted.values,
                        first_cause: Some(counted.first_cause),
                        through: Some(counted.through),
                    },
                ));
            }
        }
        summaries.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(summaries)
    }
    fn aside(&self, destination: &str, log: &LogId) -> PathBuf {
        self.directory
            .join(format!("{}.{ASIDE}", Self::key(destination, log)))
    }
    /// Write a whole file durably, or leave the old one.
    fn write(directory: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        std::fs::create_dir_all(directory)?;
        kyubi_fs::save(path, bytes)
    }
    fn records(directory: &Path) -> std::io::Result<Vec<(u64, PathBuf, u64)>> {
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut records = Vec::new();
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some(RECORD) {
                continue;
            }
            if let Some(seq) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u64>().ok())
            {
                records.push((seq, path, entry.metadata()?.len()));
            }
        }
        records.sort_by_key(|(seq, ..)| *seq);
        Ok(records)
    }
    /// Sealed bytes: fixed label, sequence, cause, envelope, then SHA-256 over all of it.
    fn encode(record: &SetAsideRecord) -> Vec<u8> {
        let mut bytes = SEAL.to_vec();
        bytes.extend(record.seq.get().to_be_bytes());
        bytes.extend((record.cause.len() as u64).to_be_bytes());
        bytes.extend(record.cause.as_bytes());
        bytes.extend((record.envelope.len() as u64).to_be_bytes());
        bytes.extend(&record.envelope);
        let seal: [u8; 32] = Sha256::digest(&bytes).into();
        bytes.extend(seal);
        bytes
    }
    fn decode(bytes: &[u8]) -> Option<SetAsideRecord> {
        let (body, seal) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
        if Sha256::digest(body).as_slice() != seal {
            return None;
        }
        let rest = body.strip_prefix(SEAL)?;
        let take = |rest: &mut &[u8], n: usize| -> Option<Vec<u8>> {
            let (head, tail) = rest.split_at_checked(n)?;
            *rest = tail;
            Some(head.to_vec())
        };
        let number = |rest: &mut &[u8]| -> Option<u64> {
            Some(u64::from_be_bytes(take(rest, 8)?.try_into().ok()?))
        };
        let mut rest = rest;
        let seq = SeqId::new(number(&mut rest)?).ok()?;
        let length = usize::try_from(number(&mut rest)?).ok()?;
        let cause = String::from_utf8(take(&mut rest, length)?).ok()?;
        let length = usize::try_from(number(&mut rest)?).ok()?;
        let envelope = take(&mut rest, length)?;
        rest.is_empty().then_some(SetAsideRecord {
            seq,
            envelope,
            cause,
        })
    }
    fn summarise(directory: &Path) -> Result<SetAsideSummary, SetAsideError> {
        let records = Self::records(directory)?;
        let first_cause = match records.first() {
            Some((_, path, _)) => Some(
                Self::decode(&std::fs::read(path)?)
                    .map_or_else(|| "set-aside record is damaged".into(), |r| r.cause),
            ),
            None => None,
        };
        let stopped = match std::fs::read(directory.join(STOPPED)) {
            Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        Ok(SetAsideSummary {
            count: records.len() as u64,
            first_cause,
            stopped,
        })
    }
    /// Every destination with records set aside or a stop, named as configured. Read only.
    pub fn set_aside_summaries(&self) -> Result<Vec<(String, SetAsideSummary)>, SetAsideError> {
        let entries = match std::fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut summaries = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) != Some(ASIDE) || !path.is_dir() {
                continue;
            }
            let name = std::fs::read_to_string(path.join(NAME)).unwrap_or_default();
            let summary = Self::summarise(&path)?;
            if summary.count > 0 || summary.stopped.is_some() {
                summaries.push((name, summary));
            }
        }
        summaries.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(summaries)
    }
    /// Where one destination's bookmark lives; for inspection and fault tests only.
    pub fn bookmark_path(&self, destination: &str, log: &LogId) -> PathBuf {
        self.path(destination, log)
    }
    /// Bytes the set-aside records of one destination take now.
    pub fn set_aside_bytes(&self, destination: &str, log: &LogId) -> u64 {
        Self::records(&self.aside(destination, log))
            .map_or(0, |records| records.iter().map(|(.., n)| n).sum())
    }
    fn named(directory: &Path, destination: &str) -> std::io::Result<()> {
        if !directory.join(NAME).is_file() {
            Self::write(directory, &directory.join(NAME), destination.as_bytes())?;
        }
        Ok(())
    }
}
impl FilePositions {
    /// Read the bookmark file exactly. Missing is `None`; anything else that is not a
    /// whole bookmark for this log is an error with a plain cause.
    fn read(&self, destination: &str, log: &LogId) -> Result<Option<Option<SeqId>>, AdapterError> {
        let path = self.path(destination, log);
        let mut file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("bookmark {} cannot be read: {e}", path.display()).into()),
        };
        let expected = kyubi_adapter_contract::KokonoePosition::new(log, None)
            .to_bytes()
            .len();
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
            .take((expected + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("bookmark {} cannot be read: {e}", path.display()))?;
        kyubi_adapter_contract::KokonoePosition::from_bytes(&bytes, log)
            .map(|position| Some(position.acked()))
            .map_err(|cause| format!("bookmark {} is not usable: {cause}", path.display()).into())
    }
    /// A person's choice of where a destination continues; `None` is the beginning. The record
    /// in force kept with the old checkpoint is dropped first (it says nothing of a position a
    /// person chose), so the destination reads the log for it once.
    pub fn set(
        &self,
        destination: &str,
        log: &LogId,
        at: Option<SeqId>,
    ) -> Result<(), AdapterError> {
        match std::fs::remove_file(self.in_force_path(destination, log)) {
            Ok(()) => kyubi_fs::sync_dir(&self.directory)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        self.checkpoint(destination, log, at)
    }
    fn checkpoint(
        &self,
        destination: &str,
        log: &LogId,
        at: Option<SeqId>,
    ) -> Result<(), AdapterError> {
        let position = kyubi_adapter_contract::KokonoePosition::new(log, at);
        Self::write(
            &self.directory,
            &self.path(destination, log),
            &position.to_bytes(),
        )?;
        Ok(())
    }
}
impl PositionStore for FilePositions {
    fn select_revision(
        &self,
        destination: &str,
        log: &LogId,
        revision: &str,
    ) -> Result<(), AdapterError> {
        let path = self.path(destination, log).with_extension("revision");
        let mut recorded = Vec::new();
        if let Ok(file) = std::fs::File::open(&path) {
            file.take(revision.len() as u64 + 1)
                .read_to_end(&mut recorded)?;
        }
        if recorded == revision.as_bytes() {
            return Ok(());
        }
        let bookmark = self.path(destination, log);
        if recorded.is_empty() && !bookmark.exists() && !path.exists() {
            // A new destination: its start setting decides, not a reset.
            Self::write(&self.directory, &path, revision.as_bytes())?;
            return Ok(());
        }
        // Reset before publishing the new revision: a crash can only cause more replay.
        // "At the beginning", on purpose: a reviewed layout change replays.
        self.set(destination, log, None)?;
        Self::write(&self.directory, &path, revision.as_bytes())?;
        Ok(())
    }

    fn load(&self, destination: &str, log: &LogId) -> Result<Option<SeqId>, AdapterError> {
        Ok(self.read(destination, log)?.flatten())
    }
    fn bookmark(
        &self,
        destination: &str,
        log: &LogId,
    ) -> Result<kyubi_adapter_contract::adapter_sink::Bookmark, AdapterError> {
        Ok(match self.read(destination, log)? {
            None => kyubi_adapter_contract::adapter_sink::Bookmark::New,
            Some(at) => kyubi_adapter_contract::adapter_sink::Bookmark::At(at),
        })
    }
    fn save(&self, destination: &str, log: &LogId, through: SeqId) -> Result<(), AdapterError> {
        self.checkpoint(destination, log, Some(through))
    }
    fn kept_in_force(
        &self,
        destination: &str,
        log: &LogId,
    ) -> Result<Option<KeptInForce>, AdapterError> {
        let path = self.in_force_path(destination, log);
        match std::fs::read(&path) {
            Ok(bytes) => Self::decode_in_force(&bytes).map(Some).ok_or_else(|| {
                format!(
                    "the record in force kept with bookmark {} is damaged",
                    path.display()
                )
                .into()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{} cannot be read: {e}", path.display()).into()),
        }
    }
    fn keep_in_force(
        &self,
        destination: &str,
        log: &LogId,
        kept: &KeptInForce,
    ) -> Result<(), AdapterError> {
        Self::write(
            &self.directory,
            &self.in_force_path(destination, log),
            &Self::encode_in_force(kept),
        )?;
        Ok(())
    }
}
impl LossStore for FilePositions {
    fn count(
        &self,
        destination: &str,
        log: &LogId,
        through: SeqId,
        values: u64,
        cause: &str,
    ) -> Result<bool, AdapterError> {
        let path = self.lost_path(destination, log);
        let counted = match Self::read_lost(&path)? {
            Some(counted) if through <= counted.through => return Ok(false),
            Some(counted) => Counted {
                values: counted.values.saturating_add(values),
                through,
                ..counted
            },
            None => Counted {
                name: destination.to_owned(),
                values,
                first_cause: cause.to_owned(),
                through,
            },
        };
        Self::write(&self.directory, &path, &Self::encode_lost(&counted))?;
        Ok(true)
    }
    fn losses(&self, destination: &str, log: &LogId) -> Result<LossSummary, AdapterError> {
        Ok(
            Self::read_lost(&self.lost_path(destination, log))?.map_or_else(
                LossSummary::default,
                |counted| LossSummary {
                    values: counted.values,
                    first_cause: Some(counted.first_cause),
                    through: Some(counted.through),
                },
            ),
        )
    }
}
impl SetAsideStore for FilePositions {
    fn put(
        &self,
        destination: &str,
        log: &LogId,
        record: &SetAsideRecord,
        limit: NonZeroU64,
    ) -> Result<bool, SetAsideError> {
        let directory = self.aside(destination, log);
        let path = directory.join(format!("{:020}.{RECORD}", record.seq.get()));
        if path.is_file() {
            return Ok(false);
        }
        let bytes = Self::encode(record);
        let used: u64 = Self::records(&directory)?.iter().map(|(.., n)| n).sum();
        if used.saturating_add(bytes.len() as u64) > limit.get() {
            return Err(SetAsideError::Full);
        }
        Self::named(&directory, destination)?;
        Self::write(&directory, &path, &bytes)?;
        Ok(true)
    }
    fn list(&self, destination: &str, log: &LogId) -> Result<Vec<SetAsideRecord>, SetAsideError> {
        Self::records(&self.aside(destination, log))?
            .into_iter()
            .map(|(seq, path, _)| {
                Self::decode(&std::fs::read(&path)?)
                    .filter(|r| r.seq.get() == seq)
                    .ok_or_else(|| {
                        SetAsideError::Storage(
                            format!("{}: set-aside record is damaged", path.display()).into(),
                        )
                    })
            })
            .collect()
    }
    fn remove(&self, destination: &str, log: &LogId, seq: SeqId) -> Result<(), SetAsideError> {
        let directory = self.aside(destination, log);
        match std::fs::remove_file(directory.join(format!("{:020}.{RECORD}", seq.get()))) {
            Ok(()) => kyubi_fs::sync_dir(&directory)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        Ok(())
    }
    fn summary(&self, destination: &str, log: &LogId) -> Result<SetAsideSummary, SetAsideError> {
        Self::summarise(&self.aside(destination, log))
    }
    fn stop(&self, destination: &str, log: &LogId, reason: &str) -> Result<bool, SetAsideError> {
        let directory = self.aside(destination, log);
        if directory.join(STOPPED).is_file() {
            return Ok(false);
        }
        Self::named(&directory, destination)?;
        Self::write(&directory, &directory.join(STOPPED), reason.as_bytes())?;
        Ok(true)
    }
    fn resume(&self, destination: &str, log: &LogId) -> Result<(), SetAsideError> {
        let directory = self.aside(destination, log);
        match std::fs::remove_file(directory.join(STOPPED)) {
            Ok(()) => kyubi_fs::sync_dir(&directory)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        Ok(())
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn set_aside_is_sealed_once_limited_and_shown_by_name() {
        let directory = tempfile::tempdir().unwrap();
        let store = FilePositions::new(directory.path().to_owned());
        let log = kyubi_core::testing::sample_log();
        let record = |seq: u64| SetAsideRecord {
            seq: SeqId::new(seq).unwrap(),
            envelope: vec![7; 10],
            cause: "too long".into(),
        };
        let limit = NonZeroU64::new(1000).unwrap();
        assert!(store.put("db", &log, &record(4), limit).unwrap());
        assert!(!store.put("db", &log, &record(4), limit).unwrap(), "once");
        let one = store.set_aside_bytes("db", &log);
        assert!(matches!(
            store.put("db", &log, &record(5), NonZeroU64::new(one + 1).unwrap()),
            Err(SetAsideError::Full)
        ));
        assert!(store.stop("db", &log, "limit").unwrap());
        assert!(!store.stop("db", &log, "limit").unwrap(), "one stop");
        let summaries = store.set_aside_summaries().unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].0, "db");
        assert_eq!(summaries[0].1.count, 1);
        assert_eq!(summaries[0].1.first_cause.as_deref(), Some("too long"));
        assert_eq!(summaries[0].1.stopped.as_deref(), Some("limit"));
        assert_eq!(store.list("db", &log).unwrap(), vec![record(4)]);
        // A changed byte breaks the seal; the record is reported, never silently used.
        let path = store.aside("db", &log).join(format!("{:020}.{RECORD}", 4));
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[SEAL.len() + 20] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        assert!(store.list("db", &log).is_err());
        store.remove("db", &log, SeqId::new(4).unwrap()).unwrap();
        store.resume("db", &log).unwrap();
        assert!(store.set_aside_summaries().unwrap().is_empty());
    }
    #[test]
    fn losses_are_counted_once_per_position_sealed_and_shown_by_name() {
        let directory = tempfile::tempdir().unwrap();
        let store = FilePositions::new(directory.path().to_owned());
        let log = kyubi_core::testing::sample_log();
        let at = |n: u64| SeqId::new(n).unwrap();
        assert_eq!(store.losses("db", &log).unwrap(), LossSummary::default());
        assert!(store.count("db", &log, at(5), 2, "first").unwrap());
        // The same batch again (a restart before the position moved): not counted twice.
        assert!(!store.count("db", &log, at(5), 2, "first").unwrap());
        assert!(!store.count("db", &log, at(3), 9, "older").unwrap());
        assert!(store.count("db", &log, at(9), 1, "later").unwrap());
        let summary = store.losses("db", &log).unwrap();
        assert_eq!(summary.values, 3);
        assert_eq!(summary.first_cause.as_deref(), Some("first"));
        assert_eq!(summary.through, Some(at(9)));
        assert_eq!(
            store.loss_summaries().unwrap(),
            vec![("db".to_owned(), summary)]
        );
        // A changed byte breaks the seal: reported, never read as no losses.
        let path = store.lost_path("db", &log);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[LOST_SEAL.len() + 3] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        assert!(store.losses("db", &log).is_err());
        assert!(store.count("db", &log, at(10), 1, "x").is_err());
    }
    #[test]
    fn a_new_revision_replays_but_a_new_destination_keeps_its_start_setting() {
        use kyubi_adapter_contract::adapter_sink::Bookmark;
        let directory = tempfile::tempdir().unwrap();
        let store = FilePositions::new(directory.path().to_owned());
        let log = kyubi_core::testing::sample_log();
        store.select_revision("db", &log, "one").unwrap();
        assert_eq!(store.bookmark("db", &log).unwrap(), Bookmark::New, "new");
        store.save("db", &log, SeqId::new(7).unwrap()).unwrap();
        store.select_revision("db", &log, "one").unwrap();
        assert_eq!(
            store.bookmark("db", &log).unwrap(),
            Bookmark::At(Some(SeqId::new(7).unwrap()))
        );
        store.select_revision("db", &log, "two").unwrap();
        assert_eq!(
            store.bookmark("db", &log).unwrap(),
            Bookmark::At(None),
            "replays"
        );
        // A bookmark from before revisions were recorded also replays.
        let other = FilePositions::new(directory.path().join("other"));
        other.save("db", &log, SeqId::new(3).unwrap()).unwrap();
        other.select_revision("db", &log, "one").unwrap();
        assert_eq!(other.bookmark("db", &log).unwrap(), Bookmark::At(None));
    }
}
