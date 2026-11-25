//! An append-only list stored in shared fixed-size chunks.
//!
//! Readers take a snapshot of the published metadata before every read. With plain vectors that
//! snapshot copied every segment and index entry over the whole retained history, so a bounded
//! page cost work proportional to the lifetime log (audit N06/N09). Here a snapshot copies one
//! pointer per chunk; full chunks are immutable and shared, and only the last, partly filled
//! chunk is copied when the writer appends while a reader still holds it.

use std::sync::Arc;

/// Entries per chunk: a snapshot copies `len / CHUNK` pointers, never the entries.
const CHUNK: usize = 1024;

/// An append-only list whose clones share their full chunks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunked<T> {
    chunks: Vec<Arc<Vec<T>>>,
    len: usize,
}

impl<T> Default for Chunked<T> {
    fn default() -> Self {
        Self {
            chunks: Vec::new(),
            len: 0,
        }
    }
}

impl<T: Clone> Chunked<T> {
    /// Append one entry; copies at most the last chunk when a snapshot still shares it.
    pub fn push(&mut self, value: T) {
        if self.chunks.last().is_none_or(|last| last.len() == CHUNK) {
            self.chunks.push(Arc::new(Vec::with_capacity(CHUNK)));
        }
        if let Some(last) = self.chunks.last_mut() {
            Arc::make_mut(last).push(value);
            self.len += 1;
        }
    }

    /// The last entry, to update in place (copies at most the last chunk).
    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.chunks
            .last_mut()
            .and_then(|last| Arc::make_mut(last).last_mut())
    }
}

impl<T> Chunked<T> {
    /// Number of entries.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether there are no entries.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The entry at `index`.
    pub fn get(&self, index: usize) -> Option<&T> {
        self.chunks.get(index / CHUNK)?.get(index % CHUNK)
    }

    /// The last entry.
    pub fn last(&self) -> Option<&T> {
        self.chunks.last().and_then(|last| last.last())
    }

    /// Every entry, in order.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> + Clone {
        self.chunks.iter().flat_map(|chunk| chunk.iter())
    }

    /// The number of leading entries for which `pred` holds, when `pred` is true then false
    /// over the list (as [`slice::partition_point`]); a binary search over chunks, then within.
    pub fn partition_point(&self, mut pred: impl FnMut(&T) -> bool) -> usize {
        let full = self
            .chunks
            .partition_point(|chunk| chunk.last().is_some_and(&mut pred));
        match self.chunks.get(full) {
            Some(chunk) => full * CHUNK + chunk.partition_point(pred),
            None => self.len,
        }
    }

    /// Whether `other` holds the same full chunks without a copy (a snapshot of this list).
    #[cfg(test)]
    pub(crate) fn shares_full_chunks(&self, other: &Self) -> bool {
        self.chunks
            .iter()
            .zip(&other.chunks)
            .filter(|(a, _)| a.len() == CHUNK)
            .all(|(a, b)| Arc::ptr_eq(a, b))
    }
}

impl<T: Clone> From<Vec<T>> for Chunked<T> {
    fn from(values: Vec<T>) -> Self {
        let mut list = Self::default();
        for value in values {
            list.push(value);
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_shares_every_full_chunk_and_never_sees_later_appends() {
        let mut list = Chunked::default();
        for value in 0..(CHUNK * 5 + 7) {
            list.push(value);
        }
        let snapshot = list.clone();
        assert!(snapshot.shares_full_chunks(&list));
        // The writer keeps appending and updating its last entry; the snapshot is unchanged.
        for value in 0..(CHUNK + 3) {
            list.push(value);
        }
        if let Some(last) = list.last_mut() {
            *last = usize::MAX;
        }
        assert_eq!(snapshot.len(), CHUNK * 5 + 7);
        assert_eq!(snapshot.last(), Some(&(CHUNK * 5 + 6)));
        assert!(snapshot.shares_full_chunks(&list));
    }

    #[test]
    fn indexing_iteration_and_partition_point_match_a_plain_vector() {
        for len in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, CHUNK * 3, CHUNK * 3 + 5] {
            let plain: Vec<usize> = (0..len).map(|v| v * 2).collect();
            let list = Chunked::from(plain.clone());
            assert_eq!(list.len(), plain.len());
            assert_eq!(list.iter().copied().collect::<Vec<_>>(), plain);
            assert_eq!(list.last(), plain.last());
            for probe in [0, 1, 2, len, len * 2, len * 2 + 1] {
                assert_eq!(
                    list.partition_point(|v| *v <= probe),
                    plain.partition_point(|v| *v <= probe),
                    "len {len} probe {probe}"
                );
            }
            for i in [0, len / 2, len.saturating_sub(1), len] {
                assert_eq!(list.get(i), plain.get(i));
            }
        }
    }
}
