//! The newest sealed position of every source ownership, without reading the log from its
//! first record at each start (audit N11). The log stays the only store of positions: this is
//! an index of them, kept in the state folder with the record it was read up to, taken up only
//! while the log still holds that record with the same hash, and caught up from there to the
//! head (what changed since). Anything else (no file, a damaged one, another log) reads the log
//! once from its first record, for every source at once.
//!
//! The file is rebuilt from the log when lost, so it is replaced without a flush.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kyubi_core::{
    DeviceId, Hash32, LogReplay, Record, SeqId, TimestampMs, source_position::SourcePosition,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

const FILE: &str = "source-positions.json";
const VERSION: u32 = 1;

/// One kept position, in plain words for the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    device: String,
    origin: String,
    token: String,
    at: i64,
}

/// The file: the record it was read up to, with its hash, and the positions so far.
#[derive(Debug, Serialize, Deserialize)]
struct Saved {
    version: u32,
    through: u64,
    hash: String,
    positions: Vec<Kept>,
}

#[derive(Debug, Default)]
struct Index {
    /// The last record read, with its hash.
    through: Option<(SeqId, Hash32)>,
    latest: BTreeMap<(DeviceId, Hash32), SourcePosition>,
}

/// The positions index of one log, caught up on demand.
pub(crate) struct SourcePositions {
    path: PathBuf,
    index: Mutex<Option<Index>>,
}

impl SourcePositions {
    /// The index kept in `state`, read at first use.
    pub(crate) fn new(state: &Path) -> Self {
        Self {
            path: state.join(FILE),
            index: Mutex::new(None),
        }
    }

    /// The newest sealed position of `device` under `origin`, reading only what was sealed
    /// since the index last looked (the whole log once, when nothing was kept).
    ///
    /// # Errors
    /// Reading the log fails; no position is returned from an incomplete read.
    pub(crate) async fn last_sealed(
        &self,
        reader: &(dyn LogReplay + Sync),
        device: &DeviceId,
        origin: Hash32,
    ) -> Result<Option<SourcePosition>, kyubi_core::LogStoreError> {
        let mut held = self.index.lock().await;
        let index = match held.take() {
            Some(index) => index,
            None => self.load(reader).await,
        };
        let index = catch_up(index, reader).await?;
        let found = index.latest.get(&(device.clone(), origin)).cloned();
        self.save(&index);
        *held = Some(index);
        Ok(found)
    }

    async fn load(&self, reader: &(dyn LogReplay + Sync)) -> Index {
        let Ok(bytes) = std::fs::read(&self.path) else {
            return Index::default();
        };
        let taken = serde_json::from_slice::<Saved>(&bytes)
            .ok()
            .filter(|saved| saved.version == VERSION)
            .and_then(|saved| {
                let through = SeqId::new(saved.through).ok()?;
                let hash = saved.hash.parse::<Hash32>().ok()?;
                let latest = saved
                    .positions
                    .into_iter()
                    .map(|k| {
                        let position = SourcePosition {
                            device: DeviceId::new(&k.device).ok()?,
                            origin: k.origin.parse().ok()?,
                            token: k.token,
                            at: TimestampMs::new(k.at),
                        };
                        Some(((position.device.clone(), position.origin), position))
                    })
                    .collect::<Option<BTreeMap<_, _>>>()?;
                Some(Index {
                    through: Some((through, hash)),
                    latest,
                })
            });
        let Some(index) = taken else {
            tracing::warn!(path = %self.path.display(), "source positions: the kept index is damaged; reading the log");
            return Index::default();
        };
        let Some((through, hash)) = index.through else {
            return Index::default();
        };
        if hash_at(reader, through).await != Some(hash) {
            tracing::warn!(path = %self.path.display(), seq = through.get(), "source positions: the log no longer holds the kept record; reading the log");
            return Index::default();
        }
        index
    }

    fn save(&self, index: &Index) {
        let Some((through, hash)) = index.through else {
            return;
        };
        let saved = Saved {
            version: VERSION,
            through: through.get(),
            hash: hash.to_string(),
            positions: index
                .latest
                .values()
                .map(|p| Kept {
                    device: p.device.as_str().to_owned(),
                    origin: p.origin.to_string(),
                    token: p.token.clone(),
                    at: p.at.get(),
                })
                .collect(),
        };
        let written = serde_json::to_vec(&saved)
            .map_err(std::io::Error::other)
            .and_then(|bytes| kyubi_fs::replace(&self.path, &bytes));
        if let Err(e) = written {
            tracing::warn!(path = %self.path.display(), "source positions: cannot keep the index: {e}");
        }
    }
}

async fn hash_at(reader: &(dyn LogReplay + Sync), seq: SeqId) -> Option<Hash32> {
    let mut rows = reader.replay(seq);
    let row = std::future::poll_fn(|cx| rows.as_mut().poll_next(cx))
        .await?
        .ok()?;
    (row.id() == seq).then(|| *row.hash())
}

/// Read what was sealed after the index's record, up to the head as it is now.
async fn catch_up(
    mut index: Index,
    reader: &(dyn LogReplay + Sync),
) -> Result<Index, kyubi_core::LogStoreError> {
    let Some(head) = reader.head() else {
        return Ok(index);
    };
    let from = match index.through {
        Some((through, _)) if through >= head.id() => return Ok(index),
        // Below the head, so it has a next record.
        Some((through, _)) => match through.next() {
            Ok(next) => next,
            Err(_) => return Ok(index),
        },
        None => SeqId::FIRST,
    };
    let mut rows = reader.replay(from);
    while let Some(row) = std::future::poll_fn(|cx| rows.as_mut().poll_next(cx)).await {
        let row = row?;
        if row.id() > head.id() {
            break;
        }
        if let Record::SourcePosition(p) = row.record() {
            index.latest.insert((p.device.clone(), p.origin), p.clone());
        }
        index.through = Some((row.id(), *row.hash()));
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::{EdgeId, LogId, LogStore, testing::InMemoryLogStore};

    fn position(device: &str, token: &str) -> Record {
        Record::SourcePosition(SourcePosition {
            device: DeviceId::new(device).unwrap(),
            origin: Hash32::from_bytes([1; 32]),
            token: token.into(),
            at: TimestampMs::new(1),
        })
    }

    /// Counts the records a replay hands out.
    struct Counted(InMemoryLogStore, std::sync::atomic::AtomicU64);
    impl LogReplay for Counted {
        fn log(&self) -> &LogId {
            self.0.log()
        }
        fn replay(
            &self,
            from: SeqId,
        ) -> kyubi_core::BoxStream<'_, Result<kyubi_core::Envelope, kyubi_core::LogStoreError>>
        {
            Box::pin(Counting(self.0.replay(from), &self.1))
        }
        fn head(&self) -> Option<kyubi_core::ChainHead> {
            LogReplay::head(&self.0)
        }
    }

    struct Counting<'a>(
        kyubi_core::BoxStream<'a, Result<kyubi_core::Envelope, kyubi_core::LogStoreError>>,
        &'a std::sync::atomic::AtomicU64,
    );
    impl futures_core::Stream for Counting<'_> {
        type Item = Result<kyubi_core::Envelope, kyubi_core::LogStoreError>;
        fn poll_next(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Self::Item>> {
            let polled = self.0.as_mut().poll_next(cx);
            if let std::task::Poll::Ready(Some(_)) = &polled {
                self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            polled
        }
    }

    #[tokio::test]
    async fn a_start_reads_only_what_was_sealed_since_the_kept_index() {
        let folder = tempfile::tempdir().unwrap();
        let log = LogId::raw(EdgeId::new("example-edge").unwrap());
        let mut store = InMemoryLogStore::new(log);
        let mut records = vec![position("example-a", "a-1"), position("example-b", "b-1")];
        records.extend((0..1000).map(|i| position("example-c", &format!("c-{i}"))));
        store.append(records).await.unwrap();
        let origin = Hash32::from_bytes([1; 32]);
        let a = DeviceId::new("example-a").unwrap();
        // The first start reads the log once.
        let first = SourcePositions::new(folder.path());
        let counted = Counted(store.clone(), Default::default());
        let found = first.last_sealed(&counted, &a, origin).await.unwrap();
        assert_eq!(found.map(|p| p.token), Some("a-1".into()));
        assert_eq!(counted.1.load(std::sync::atomic::Ordering::Relaxed), 1002);
        // A later start, after two more records: it reads the kept record and those two.
        store
            .append(vec![
                position("example-a", "a-2"),
                position("example-b", "b-2"),
            ])
            .await
            .unwrap();
        let later = SourcePositions::new(folder.path());
        let counted = Counted(store.clone(), Default::default());
        let found = later.last_sealed(&counted, &a, origin).await.unwrap();
        assert_eq!(found.map(|p| p.token), Some("a-2".into()));
        assert_eq!(counted.1.load(std::sync::atomic::Ordering::Relaxed), 3);
        // Another log under the same file: the kept record does not match; read from the first.
        let mut other = InMemoryLogStore::new(LogId::raw(EdgeId::new("example-other").unwrap()));
        other
            .append(vec![position("example-a", "x-1")])
            .await
            .unwrap();
        let found = SourcePositions::new(folder.path())
            .last_sealed(&other, &a, origin)
            .await
            .unwrap();
        assert_eq!(found.map(|p| p.token), Some("x-1".into()));
    }
}
