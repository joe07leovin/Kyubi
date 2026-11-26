//! A list that only grows, which a reader copies in constant time (audit N09): what no longer
//! changes (the closed segments, their index entries) is shared behind one pointer; only the
//! small tail (the open segment's part) is each copy's own. The writer extends the shared part
//! only when a segment closes, so a reader's copy never grows with the retained history.
use std::sync::Arc;

/// A growing list: a shared frozen part and a small tail of its own.
#[derive(Debug, Clone)]
pub struct Frozen<T> {
    sealed: Arc<Vec<T>>,
    tail: Vec<T>,
}

impl<T> Default for Frozen<T> {
    fn default() -> Self {
        Self {
            sealed: Arc::new(Vec::new()),
            tail: Vec::new(),
        }
    }
}

impl<T: PartialEq + Clone> PartialEq for Frozen<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}
impl<T: Eq + Clone> Eq for Frozen<T> {}

impl<T: Clone> Frozen<T> {
    /// The items of `items` in order, all but the last `keep` frozen.
    pub(crate) fn from_vec(mut items: Vec<T>, keep: usize) -> Self {
        let tail = items.split_off(items.len().saturating_sub(keep));
        Self {
            sealed: Arc::new(items),
            tail,
        }
    }

    /// How many items.
    pub fn len(&self) -> usize {
        self.sealed.len() + self.tail.len()
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The item at `at`.
    pub fn get(&self, at: usize) -> Option<&T> {
        match at.checked_sub(self.sealed.len()) {
            None => self.sealed.get(at),
            Some(at) => self.tail.get(at),
        }
    }

    /// The last item.
    pub fn last(&self) -> Option<&T> {
        self.tail.last().or_else(|| self.sealed.last())
    }

    /// The last item, to change: it is kept in the tail, so no shared item is changed (a last
    /// item that was frozen is first moved back into the tail).
    pub(crate) fn last_mut(&mut self) -> Option<&mut T> {
        if self.tail.is_empty() {
            let last = Arc::make_mut(&mut self.sealed).pop()?;
            self.tail.push(last);
        }
        self.tail.last_mut()
    }

    /// Add an item at the end (into the tail).
    pub(crate) fn push(&mut self, item: T) {
        self.tail.push(item);
    }

    /// Freeze everything but the last `keep` items: the shared part is copied here only if a
    /// reader still holds it, once per closed segment, never per read.
    pub(crate) fn freeze_all_but(&mut self, keep: usize) {
        let moving = self.tail.len().saturating_sub(keep);
        if moving == 0 {
            return;
        }
        let rest = self.tail.split_off(moving);
        let frozen = std::mem::replace(&mut self.tail, rest);
        Arc::make_mut(&mut self.sealed).extend(frozen);
    }

    /// Every item, in order.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.sealed.iter().chain(self.tail.iter())
    }

    /// The frozen part, then the tail.
    pub(crate) fn parts(&self) -> (&[T], &[T]) {
        (&self.sealed, &self.tail)
    }

    /// Whether `other` shares this one's frozen part (a copy made without copying it).
    pub fn shares_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.sealed, &other.sealed)
    }

    /// How many items a copy of this one copies (its tail).
    pub fn own_len(&self) -> usize {
        self.tail.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_shares_the_frozen_part_and_changes_stay_its_own() {
        let mut list = Frozen::from_vec((0..10).collect::<Vec<u32>>(), 1);
        assert_eq!((list.len(), list.own_len()), (10, 1));
        let copy = list.clone();
        assert!(copy.shares_with(&list));
        list.push(10);
        *list.last_mut().unwrap() = 11;
        list.freeze_all_but(1);
        assert_eq!(
            copy.iter().copied().collect::<Vec<_>>(),
            (0..10).collect::<Vec<_>>()
        );
        assert_eq!(list.get(10), Some(&11));
        assert_eq!(list.get(9), Some(&9));
        assert_eq!(list.last(), Some(&11));
        assert_eq!(list.own_len(), 1);
        let mut frozen = Frozen::from_vec(vec![1, 2], 0);
        *frozen.last_mut().unwrap() = 3;
        assert_eq!(frozen.iter().copied().collect::<Vec<_>>(), [1, 3]);
        assert_eq!(
            Frozen::from_vec(vec![1, 2, 3], 2),
            Frozen::from_vec(vec![1, 2, 3], 0)
        );
    }
}
