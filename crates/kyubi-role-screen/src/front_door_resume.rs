//! A screen read side starts where the last run left it, not from the log's first record
//! (audit N11): its state is kept beside the state folder with the record it had read up to,
//! and taken up again only while the log still holds that record with the same hash. Anything
//! else (no file, a damaged one, another log, changed settings) starts from the log as before.
//! The file is rebuilt from the log when lost, so it is replaced without a flush.
//!
//! ```text
//! magic "KYSB" (4) | version (1) | seq (u64 BE) | record hash (32) | SHA-256 of state (32) | state
//! ```

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kyubi_core::{Hash32, Limit, RowReader, SeqId};
use kyubi_profiler::read::Follower;
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 4] = b"KYSB";
/// How often a followed read side is kept: a restart reads at most this much of the log again.
pub(crate) const KEEP_EVERY: Duration = Duration::from_secs(30);
const VERSION: u8 = 1;
const HEADER: usize = 4 + 1 + 8 + 32 + 32;

/// A read side whose state can be kept and taken up again.
pub(crate) trait Resume {
    /// The state, as bytes.
    fn save(&self) -> Vec<u8>;
    /// Take up saved state; false, with nothing changed, when it does not fit.
    fn resume(&mut self, saved: &[u8]) -> bool;
}

impl Resume for kyubi_trend::Trends {
    fn save(&self) -> Vec<u8> {
        kyubi_trend::Trends::save(self)
    }
    fn resume(&mut self, saved: &[u8]) -> bool {
        kyubi_trend::Trends::resume(self, saved)
    }
}

/// Where one read side's state is kept, and when it was last kept.
pub(crate) struct Bookmark {
    path: PathBuf,
    every: Duration,
    kept: Option<(SeqId, Instant)>,
}

impl Bookmark {
    /// The bookmark `name` in `config`'s state folder, kept at most once every `every`.
    pub(crate) fn new(config: &std::path::Path, name: &str, every: Duration) -> Self {
        Self {
            path: kyubi_collector::state::dir(config)
                .join("screens")
                .join(format!("{name}.resume")),
            every,
            kept: None,
        }
    }

    /// Take up the kept state into `side` when the log still holds its record; the follower to
    /// go on with (after that record), or `fallback` when nothing was taken up.
    pub(crate) async fn open<S: Resume + ?Sized>(
        &mut self,
        side: &mut S,
        reader: &dyn RowReader,
        fallback: Follower,
    ) -> Follower {
        let Ok(bytes) = std::fs::read(&self.path) else {
            return fallback;
        };
        let Some((seq, hash, state)) = decode(&bytes) else {
            tracing::warn!(path = %self.path.display(), "screens: a kept read side is damaged; reading the log");
            return fallback;
        };
        if !holds(reader, seq, hash).await {
            tracing::warn!(path = %self.path.display(), seq = seq.get(), "screens: the log no longer holds a kept read side's record; reading the log");
            return fallback;
        }
        if !side.resume(state) {
            return fallback;
        }
        self.kept = Some((seq, Instant::now()));
        Follower::after(Some(seq))
    }

    /// Keep `side` as read up to `follower`'s position, when that moved and `every` has passed
    /// since it was last kept. A failure is logged; the next start reads more of the log.
    pub(crate) async fn keep<S: Resume + ?Sized>(
        &mut self,
        follower: &Follower,
        side: &S,
        reader: &dyn RowReader,
    ) {
        let Some(seq) = follower.position() else {
            return;
        };
        if self
            .kept
            .is_some_and(|(kept, at)| kept == seq || at.elapsed() < self.every)
        {
            return;
        }
        let Some(hash) = hash_of(reader, seq).await else {
            return;
        };
        let state = side.save();
        let mut bytes = Vec::with_capacity(HEADER + state.len());
        bytes.extend_from_slice(MAGIC);
        bytes.push(VERSION);
        bytes.extend_from_slice(&seq.get().to_be_bytes());
        bytes.extend_from_slice(hash.as_bytes());
        bytes.extend_from_slice(&Sha256::digest(&state));
        bytes.extend_from_slice(&state);
        let written = self
            .path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| kyubi_fs::replace(&self.path, &bytes));
        match written {
            Ok(()) => self.kept = Some((seq, Instant::now())),
            Err(e) => {
                tracing::warn!(path = %self.path.display(), "screens: cannot keep a read side: {e}");
                // Try again after `every`, not on every turn.
                self.kept = Some((self.kept.map_or(seq, |(k, _)| k), Instant::now()));
            }
        }
    }
}

fn decode(bytes: &[u8]) -> Option<(SeqId, Hash32, &[u8])> {
    if bytes.len() < HEADER || &bytes[..4] != MAGIC || bytes[4] != VERSION {
        return None;
    }
    let seq = SeqId::new(u64::from_be_bytes(bytes[5..13].try_into().ok()?)).ok()?;
    let hash = Hash32::from_bytes(bytes[13..45].try_into().ok()?);
    let digest: [u8; 32] = bytes[45..77].try_into().ok()?;
    let state = &bytes[HEADER..];
    (Sha256::digest(state).as_slice() == digest).then_some((seq, hash, state))
}

async fn hash_of(reader: &dyn RowReader, seq: SeqId) -> Option<Hash32> {
    let before = seq.get().checked_sub(1).and_then(|b| SeqId::new(b).ok());
    let rows = reader.rows_since(before, Limit::new(1).ok()?).await.ok()?;
    rows.into_iter()
        .next()
        .filter(|e| e.id() == seq)
        .map(|e| *e.hash())
}

async fn holds(reader: &dyn RowReader, seq: SeqId, hash: Hash32) -> bool {
    hash_of(reader, seq).await == Some(hash)
}

/// The follower that reads at most the newest `records` of the log: what a read side that
/// keeps no state of its own reads at a start.
pub(crate) async fn newest(reader: &dyn RowReader, records: u64) -> Follower {
    let head = reader
        .head()
        .await
        .ok()
        .flatten()
        .map_or(0, |h| h.id().get());
    Follower::after(SeqId::new(head.saturating_sub(records)).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::{EdgeId, LogId, LogStore, Record, testing::InMemoryLogStore};

    struct Count(u64);
    impl Resume for Count {
        fn save(&self) -> Vec<u8> {
            self.0.to_be_bytes().to_vec()
        }
        fn resume(&mut self, saved: &[u8]) -> bool {
            match saved.try_into() {
                Ok(bytes) => {
                    self.0 = u64::from_be_bytes(bytes);
                    true
                }
                Err(_) => false,
            }
        }
    }

    fn record(i: u64) -> Record {
        Record::SourcePosition(kyubi_core::source_position::SourcePosition {
            device: kyubi_core::DeviceId::new("example-device").unwrap(),
            origin: Hash32::from_bytes([1; 32]),
            token: format!("example-{i}"),
            at: kyubi_core::TimestampMs::new(i as i64),
        })
    }

    #[tokio::test]
    async fn a_kept_side_is_taken_up_only_while_the_log_holds_its_record() {
        let folder = tempfile::tempdir().unwrap();
        let config = folder.path().join("channels.toml");
        let log = LogId::raw(EdgeId::new("example-edge").unwrap());
        let mut store = InMemoryLogStore::new(log.clone());
        store.append((1..=10).map(record).collect()).await.unwrap();
        let every = Duration::ZERO;
        let mut bookmark = Bookmark::new(&config, "example", every);
        bookmark
            .keep(&Follower::after(SeqId::new(7).ok()), &Count(42), &store)
            .await;
        let mut side = Count(0);
        let follower = Bookmark::new(&config, "example", every)
            .open(&mut side, &store, Follower::default())
            .await;
        assert_eq!((follower.position(), side.0), (SeqId::new(7).ok(), 42));
        // Another log with a record 7 of other content: not taken up.
        let mut other = InMemoryLogStore::new(log);
        other.append((11..=20).map(record).collect()).await.unwrap();
        let mut side = Count(0);
        let follower = Bookmark::new(&config, "example", every)
            .open(&mut side, &other, Follower::default())
            .await;
        assert_eq!((follower.position(), side.0), (None, 0));
        // A damaged file: not taken up.
        let path = kyubi_collector::state::dir(&config).join("screens/example.resume");
        let mut bytes = std::fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        let follower = Bookmark::new(&config, "example", every)
            .open(&mut Count(0), &store, Follower::default())
            .await;
        assert_eq!(follower.position(), None);
    }
}
