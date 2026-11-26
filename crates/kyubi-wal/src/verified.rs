//! What this process has already verified of each log (audit N11). A start opens the same log
//! several times (the writer, the rules runtime, the screens): each open verified every frame
//! again, so a start cost several full passes over the log. The first open in a process still
//! verifies everything (ADR 0003); a later open in the same process takes up the verified
//! prefix and verifies only the frames after it, once the files still match it (the same
//! segments, sealed ones at their verified length, the last at least as long). Anything else
//! is verified in full again. A new process remembers nothing.
//!
//! It is held by whoever composes the process and given to each log configuration; only the
//! operating system's storage is remembered (tests and fault injection verify in full).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use kyubi_core::{ChainHead, Hash32, SeqId};

use crate::config::WalConfig;
use crate::recovery::{SegmentInfo, SparseIndex};

/// One log's verified prefix.
#[derive(Debug, Clone)]
pub(crate) struct Prefix {
    /// Every segment verified, the last one up to its `len`.
    pub segments: Vec<SegmentInfo>,
    pub index: SparseIndex,
    pub head: ChainHead,
    pub records: u64,
    /// Frames verified in the last segment (the sparse index's stride counts from its start).
    pub frames_in_last: u64,
    /// The acknowledged id met in the prefix, with its stored hash.
    pub acked: Option<(SeqId, Hash32)>,
}

type Key = (PathBuf, Hash32);

/// What one process has verified of its logs, by folder and log.
#[derive(Debug, Default)]
pub struct Verified(Mutex<HashMap<Key, Prefix>>);

fn held(config: &WalConfig) -> Option<(&Verified, Key)> {
    let verified = config.verified.as_deref()?;
    config
        .storage
        .remembered()
        .then(|| (verified, (config.dir.clone(), config.log.genesis())))
}

/// The verified prefix of `config`'s log to go on from, when the files still match it and the
/// acknowledged id, if any, is known in it or lies after it.
pub(crate) fn start(
    config: &WalConfig,
    segments: &[(SeqId, String)],
    acked_id: Option<SeqId>,
) -> Option<Prefix> {
    let (verified, key) = held(config)?;
    let prefix = verified.0.lock().ok()?.get(&key)?.clone();
    if prefix.segments.len() > segments.len()
        || prefix
            .segments
            .iter()
            .zip(segments)
            .any(|(kept, (first, _))| kept.first_id != *first)
    {
        return None;
    }
    let last = prefix.segments.len().checked_sub(1)?;
    for (i, kept) in prefix.segments.iter().enumerate() {
        let size = config.storage.open_read(&kept.path).ok()?.size().ok()?;
        if size < kept.len || (i < last && size != kept.len) {
            return None;
        }
    }
    match acked_id {
        Some(id) if id <= prefix.head.id() && prefix.acked.map(|(a, _)| a) != Some(id) => None,
        _ => Some(prefix),
    }
}

/// Remember what an open verified.
pub(crate) fn keep(config: &WalConfig, prefix: Prefix) {
    let Some((verified, key)) = held(config) else {
        return;
    };
    if let Ok(mut kept) = verified.0.lock() {
        kept.insert(key, prefix);
    }
}
