//! Polling as a schedule around any reader, passing on only what changed. A record is a key
//! and its exact bytes; a change is a new key or a new SHA-256 of the bytes. The state is
//! the last good snapshot only (key and digest), so it never holds more than `max_keys`;
//! a snapshot over that is refused whole, not cut. A failed read changes nothing.
use crate::Error;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::{
    collections::HashMap,
    future::Future,
    num::{NonZeroU64, NonZeroUsize},
    time::Duration,
};

/// Poll settings (data).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PollSettings {
    /// Time from the start of one read to the start of the next.
    pub interval_ms: NonZeroU64,
    /// Most keys one snapshot may hold.
    pub max_keys: NonZeroUsize,
}

/// What one snapshot changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delta {
    /// Indexes into the snapshot of new or changed records, in snapshot order.
    pub changed: Vec<usize>,
    /// Keys of the previous snapshot that are gone.
    pub gone: Vec<String>,
}

/// Change detection by key and digest.
#[derive(Debug)]
pub struct Changes {
    seen: HashMap<String, [u8; 32]>,
    max_keys: NonZeroUsize,
}
impl Changes {
    /// Empty state: the first snapshot is all new.
    pub fn new(max_keys: NonZeroUsize) -> Self {
        Self {
            seen: HashMap::new(),
            max_keys,
        }
    }
    /// Keys held.
    pub fn len(&self) -> usize {
        self.seen.len()
    }
    /// Whether no key is held.
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
    /// Observe one streamed record, preserving the state of keys absent from this update.
    pub fn update(&mut self, key: &str, bytes: &[u8]) -> Result<bool, Error> {
        let digest: [u8; 32] = Sha256::digest(bytes).into();
        if let Some(previous) = self.seen.get_mut(key) {
            if *previous == digest {
                return Ok(false);
            }
            *previous = digest;
        } else {
            if self.seen.len() >= self.max_keys.get() {
                return Err(Error::Budget("poll keys"));
            }
            self.seen.insert(key.to_owned(), digest);
        }
        Ok(true)
    }
    /// Compare a full snapshot with the last one and keep it.
    ///
    /// # Errors
    /// More keys than `max_keys`, or one key twice; the state is then unchanged.
    pub fn snapshot(&mut self, records: &[(String, Vec<u8>)]) -> Result<Delta, Error> {
        if records.len() > self.max_keys.get() {
            return Err(Error::Budget("poll keys"));
        }
        let mut next = HashMap::with_capacity(records.len());
        let mut delta = Delta::default();
        for (index, (key, bytes)) in records.iter().enumerate() {
            let digest: [u8; 32] = Sha256::digest(bytes).into();
            if next.insert(key.clone(), digest).is_some() {
                return Err(Error::Paging("a key appears twice in one snapshot"));
            }
            if self.seen.get(key) != Some(&digest) {
                delta.changed.push(index);
            }
        }
        delta.gone = self
            .seen
            .keys()
            .filter(|k| !next.contains_key(*k))
            .cloned()
            .collect();
        delta.gone.sort();
        self.seen = next;
        Ok(delta)
    }
}

/// Run `read` every interval until `stop` says so; hand each snapshot's changes to
/// `deliver` and each failure to `report` (once per failed round). Returns the rounds run.
pub async fn run<R, F, D, P, S>(
    settings: &PollSettings,
    changes: &mut Changes,
    mut read: R,
    mut deliver: D,
    mut report: P,
    mut stop: S,
) -> usize
where
    R: FnMut() -> F,
    F: Future<Output = Result<Vec<(String, Vec<u8>)>, Error>>,
    D: FnMut(&[(String, Vec<u8>)], Delta),
    P: FnMut(&Error),
    S: FnMut() -> bool,
{
    let mut ticks = tokio::time::interval(Duration::from_millis(settings.interval_ms.get()));
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut rounds = 0;
    while !stop() {
        ticks.tick().await;
        rounds += 1;
        match read().await.and_then(|records| {
            let delta = changes.snapshot(&records)?;
            Ok((records, delta))
        }) {
            Ok((records, delta)) => deliver(&records, delta),
            Err(error) => report(&error),
        }
    }
    rounds
}
