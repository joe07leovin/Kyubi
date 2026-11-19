//! Gathers records into batches for `LogStore::append` (ADR 0003): a batch
//! is flushed at `max_batch_records`, `max_batch_bytes` (framed), or
//! `max_batch_wait` after its first record, whichever comes first.
//!
//! The limits are applied as records arrive; [`Batcher::next_batch`] adds the
//! time limit while waiting on a channel. The pipeline (M4) drives it.

use std::time::Duration;

use kyubi_core::{Envelope, Record};
use tokio::sync::mpsc::Receiver;
use tokio::time::Instant;

use crate::config::WalConfig;
use crate::frame::FRAME_HEADER_LEN;

/// The three flush limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchPolicy {
    /// Most records per batch.
    pub max_records: usize,
    /// Most framed bytes per batch.
    pub max_bytes: usize,
    /// Longest a batch waits after its first record.
    pub max_wait: Duration,
}

impl From<&WalConfig> for BatchPolicy {
    fn from(c: &WalConfig) -> Self {
        Self {
            max_records: c.max_batch_records,
            // Reserve the maximum attribution overhead for the complete batch.
            max_bytes: c
                .max_batch_bytes
                .saturating_sub(c.site.as_ref().map_or(0, |s| {
                    (1 + 4 + s.as_str().len()).saturating_mul(c.max_batch_records)
                })),
            max_wait: c.max_batch_wait,
        }
    }
}

/// A record too large to fit any batch. It cannot be stored; the caller
/// must report it, never drop it silently.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("record of {bytes} framed bytes exceeds max_batch_bytes {max}")]
pub struct OversizedRecord {
    /// The record.
    pub record: Box<Record>,
    /// Its framed size.
    pub bytes: usize,
    /// The batch limit.
    pub max: usize,
}

/// Bytes a record takes once sealed and framed.
pub fn framed_len(record: &Record) -> usize {
    FRAME_HEADER_LEN + Envelope::stored_len(record)
}

/// Accumulates records into batches.
#[derive(Debug)]
pub struct Batcher {
    policy: BatchPolicy,
    pending: Vec<Record>,
    bytes: usize,
    opened: Option<Instant>,
}

impl Batcher {
    /// An empty batcher.
    pub fn new(policy: BatchPolicy) -> Self {
        Self {
            policy,
            pending: Vec::new(),
            bytes: 0,
            opened: None,
        }
    }

    /// Adds `record`, received at `now`. Returns a batch if one is complete:
    /// the pending records, when adding this one would exceed the byte limit
    /// (this record then starts the next batch), or the pending records with
    /// this one, when they reach the record limit.
    pub fn push(
        &mut self,
        record: Record,
        now: Instant,
    ) -> Result<Option<Vec<Record>>, OversizedRecord> {
        let size = framed_len(&record);
        if size > self.policy.max_bytes {
            return Err(OversizedRecord {
                record: Box::new(record),
                bytes: size,
                max: self.policy.max_bytes,
            });
        }
        let mut out = None;
        if !self.pending.is_empty() && self.bytes + size > self.policy.max_bytes {
            out = Some(self.take());
        }
        if self.pending.is_empty() {
            self.opened = Some(now);
        }
        self.pending.push(record);
        self.bytes += size;
        if out.is_none() && self.pending.len() >= self.policy.max_records {
            out = Some(self.take());
        }
        Ok(out)
    }

    /// When the pending batch must be flushed, if there is one.
    pub fn deadline(&self) -> Option<Instant> {
        self.opened.map(|t| t + self.policy.max_wait)
    }

    /// Takes the pending records as a batch.
    pub fn take(&mut self) -> Vec<Record> {
        self.bytes = 0;
        self.opened = None;
        std::mem::take(&mut self.pending)
    }

    /// Records waiting.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether no records are waiting.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Waits for the next batch from `rx`: complete by count or size, or due
    /// by time. When `rx` closes, returns what is pending, then `None`.
    pub async fn next_batch(
        &mut self,
        rx: &mut Receiver<Record>,
    ) -> Option<Result<Vec<Record>, OversizedRecord>> {
        loop {
            let deadline = self.deadline();
            tokio::select! {
                received = rx.recv() => match received {
                    Some(record) => match self.push(record, Instant::now()) {
                        Ok(Some(batch)) => return Some(Ok(batch)),
                        Ok(None) => {}
                        Err(e) => return Some(Err(e)),
                    },
                    None => return (!self.is_empty()).then(|| Ok(self.take())),
                },
                () = sleep_until(deadline), if deadline.is_some() => {
                    return Some(Ok(self.take()));
                }
            }
        }
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::testing::sample_records;

    fn policy(records: usize, bytes: usize) -> BatchPolicy {
        BatchPolicy {
            max_records: records,
            max_bytes: bytes,
            max_wait: Duration::from_millis(100),
        }
    }

    fn record(n: u64) -> Record {
        sample_records(n..n + 1).remove(0)
    }

    #[test]
    fn flushes_at_the_record_limit() {
        let mut b = Batcher::new(policy(3, 1 << 20));
        let now = Instant::now();
        assert_eq!(b.push(record(1), now).unwrap(), None);
        assert_eq!(b.push(record(2), now).unwrap(), None);
        assert_eq!(b.push(record(3), now).unwrap().unwrap().len(), 3);
        assert!(b.is_empty());
        assert_eq!(b.deadline(), None);
    }

    #[test]
    fn flushes_before_exceeding_the_byte_limit() {
        let size = framed_len(&record(1));
        let mut b = Batcher::new(policy(100, size * 2));
        let now = Instant::now();
        assert_eq!(b.push(record(1), now).unwrap(), None);
        assert_eq!(b.push(record(2), now).unwrap(), None);
        let batch = b.push(record(3), now).unwrap().unwrap();
        assert_eq!(
            batch,
            sample_records(1..3),
            "the third record starts the next batch"
        );
        assert_eq!(b.len(), 1);
    }

    #[test]
    fn a_record_larger_than_any_batch_is_returned_not_dropped() {
        let mut b = Batcher::new(policy(10, 50));
        let err = b.push(record(1), Instant::now()).unwrap_err();
        assert_eq!(*err.record, record(1));
        assert_eq!(err.max, 50);
        assert!(b.is_empty());
    }

    #[test]
    fn framed_len_matches_the_writer() {
        use kyubi_core::{Chain, testing::sample_log};
        let r = record(7);
        let env = Chain::new(sample_log()).append(r.clone()).unwrap();
        let mut frame = Vec::new();
        crate::frame::encode_frame(&env, &mut frame).unwrap();
        assert_eq!(framed_len(&r), frame.len());
    }

    #[tokio::test(start_paused = true)]
    async fn a_lone_record_is_flushed_after_the_wait() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let mut b = Batcher::new(policy(10, 1 << 20));
        tx.send(record(1)).await.unwrap();
        let started = Instant::now();
        let batch = b.next_batch(&mut rx).await.unwrap().unwrap();
        assert_eq!(batch.len(), 1);
        assert_eq!(started.elapsed(), Duration::from_millis(100));
    }

    #[tokio::test(start_paused = true)]
    async fn the_wait_counts_from_the_first_record() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let mut b = Batcher::new(policy(10, 1 << 20));
        let started = Instant::now();
        tx.send(record(1)).await.unwrap();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            tx.send(record(2)).await.unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
        });
        let batch = b.next_batch(&mut rx).await.unwrap().unwrap();
        assert_eq!(batch.len(), 2);
        assert_eq!(started.elapsed(), Duration::from_millis(100));
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_batch_does_not_wait() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let mut b = Batcher::new(policy(2, 1 << 20));
        tx.send(record(1)).await.unwrap();
        tx.send(record(2)).await.unwrap();
        let started = Instant::now();
        assert_eq!(b.next_batch(&mut rx).await.unwrap().unwrap().len(), 2);
        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn closing_flushes_what_is_pending_then_ends() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let mut b = Batcher::new(policy(10, 1 << 20));
        tx.send(record(1)).await.unwrap();
        drop(tx);
        assert_eq!(b.next_batch(&mut rx).await.unwrap().unwrap().len(), 1);
        assert!(b.next_batch(&mut rx).await.is_none());
    }
}
