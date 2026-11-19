//! Instance state storage: compact per-slot vectors, lookups by borrowed names, and an undo
//! journal so a tick works in place and a refused or unsealed tick leaves no trace.
use super::Slot;
use std::collections::BTreeMap;

/// A few sorted entries in one small vector, in place of a map whose keys are few and fixed.
/// Iteration order equals the order of the map it replaces.
#[derive(Debug, Clone)]
pub(crate) struct Small<K, V>(Vec<(K, V)>);
impl<K, V> Default for Small<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}
impl<K: Ord, V> Small<K, V> {
    fn find<Q: Ord + ?Sized>(&self, key: &Q) -> Result<usize, usize>
    where
        K: std::borrow::Borrow<Q>,
    {
        self.0.binary_search_by(|(k, _)| k.borrow().cmp(key))
    }
    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: std::borrow::Borrow<Q>,
    {
        self.find(key).ok().map(|i| &self.0[i].1)
    }
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        match self.find(&key) {
            Ok(i) => Some(std::mem::replace(&mut self.0[i].1, value)),
            Err(i) => {
                self.0.insert(i, (key, value));
                None
            }
        }
    }
    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: std::borrow::Borrow<Q>,
    {
        self.find(key).ok().map(|i| self.0.remove(i).1)
    }
    pub fn or_insert_with(&mut self, key: K, value: impl FnOnce() -> V) -> &mut V {
        let i = match self.find(&key) {
            Ok(i) => i,
            Err(i) => {
                self.0.insert(i, (key, value()));
                i
            }
        };
        &mut self.0[i].1
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.0.iter().map(|(k, v)| (k, v))
    }
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.0.iter().map(|(k, _)| k)
    }
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.0.iter().map(|(_, v)| v)
    }
}
impl<K: Ord, V> FromIterator<(K, V)> for Small<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut out = Self::default();
        for (k, v) in iter {
            out.insert(k, v);
        }
        out
    }
}
impl<K, V> IntoIterator for Small<K, V> {
    type Item = (K, V);
    type IntoIter = std::vec::IntoIter<(K, V)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// First writes of a transaction, in order: (rule, instance, value before; none if absent).
type Journal = Vec<(String, String, Option<Box<Slot>>)>;
/// Slots by rule, then instance: the same order as a map keyed by the pair.
#[derive(Debug, Clone, Default)]
pub(crate) struct Slots {
    rules: BTreeMap<String, BTreeMap<String, Slot>>,
    len: usize,
    journal: Option<Journal>,
    /// Transaction number; a slot stamped with it is already journaled.
    generation: u64,
}
/// Journal one slot before its first write in transaction `generation`; `fresh` when it
/// did not exist. Returns the entry to record, or none when already recorded.
pub(crate) fn first_write(
    slot: &mut Slot,
    generation: u64,
    fresh: bool,
) -> Option<Option<Box<Slot>>> {
    if slot.journaled == generation {
        return None;
    }
    let old = (!fresh).then(|| Box::new(slot.clone()));
    slot.journaled = generation;
    Some(old)
}
impl Slots {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn get(&self, rule: &str, instance: &str) -> Option<&Slot> {
        self.rules.get(rule)?.get(instance)
    }
    /// The slot for writing, created empty when absent (journaled first).
    pub fn entry(&mut self, rule: &str, instance: &str) -> &mut Slot {
        if !self.rules.contains_key(rule) {
            self.rules.insert(rule.to_owned(), BTreeMap::new());
        }
        let Some(instances) = self.rules.get_mut(rule) else {
            unreachable!("rule entry inserted above")
        };
        let fresh = !instances.contains_key(instance);
        if fresh {
            instances.insert(instance.to_owned(), Slot::default());
            self.len += 1;
        }
        let Some(slot) = instances.get_mut(instance) else {
            unreachable!("instance entry inserted above")
        };
        if let Some(journal) = &mut self.journal
            && let Some(old) = first_write(slot, self.generation, fresh)
        {
            journal.push((rule.to_owned(), instance.to_owned(), old));
        }
        slot
    }
    pub fn get_mut(&mut self, rule: &str, instance: &str) -> Option<&mut Slot> {
        self.get(rule, instance)?;
        Some(self.entry(rule, instance))
    }
    /// Return a slot taken with `entry` and `mem::take`; it was journaled when taken.
    pub fn put(&mut self, rule: &str, instance: &str, slot: Slot) {
        if let Some(target) = self.rules.get_mut(rule).and_then(|r| r.get_mut(instance)) {
            *target = slot;
        }
    }
    pub fn insert(&mut self, rule: &str, instance: &str, slot: Slot) {
        let target = self.entry(rule, instance);
        let stamp = target.journaled;
        *target = slot;
        target.journaled = stamp;
    }
    pub fn clear(&mut self) {
        for (rule, instance) in self.keys() {
            self.entry(&rule, &instance);
        }
        self.rules.clear();
        self.len = 0;
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str, &Slot)> {
        self.rules.iter().flat_map(|(rule, instances)| {
            instances
                .iter()
                .map(move |(instance, slot)| (rule.as_str(), instance.as_str(), slot))
        })
    }
    pub fn of(&self, rule: &str) -> impl Iterator<Item = (&str, &Slot)> {
        self.rules
            .get(rule)
            .into_iter()
            .flat_map(|instances| instances.iter().map(|(i, s)| (i.as_str(), s)))
    }
    pub fn keys(&self) -> Vec<(String, String)> {
        self.iter()
            .map(|(r, i, _)| (r.to_owned(), i.to_owned()))
            .collect()
    }
    pub fn instances(&self, rule: &str) -> Vec<String> {
        self.of(rule).map(|(i, _)| i.to_owned()).collect()
    }
    /// Every slot for writing (each journaled first).
    pub fn for_each_mut(&mut self, mut f: impl FnMut(&mut Slot)) {
        for (rule, instance) in self.keys() {
            f(self.entry(&rule, &instance));
        }
    }
    pub fn values(&self) -> impl Iterator<Item = &Slot> {
        self.iter().map(|(_, _, s)| s)
    }
    /// Every slot of one rule, taken out for a worker; `put_rule` returns them.
    pub fn take_rule(&mut self, rule: &str) -> BTreeMap<String, Slot> {
        let taken = self.rules.remove(rule).unwrap_or_default();
        self.len -= taken.len();
        taken
    }
    pub fn put_rule(&mut self, rule: &str, slots: BTreeMap<String, Slot>) {
        self.len += slots.len();
        if !slots.is_empty() {
            self.rules.insert(rule.to_owned(), slots);
        }
    }
    /// The transaction a worker journals for, when inside one.
    pub fn generation(&self) -> Option<u64> {
        self.journal.as_ref().map(|_| self.generation)
    }
    /// Add a worker's first writes (taken from `first_write`) to the journal.
    pub fn remember(&mut self, rule: &str, entries: Vec<(String, Option<Box<Slot>>)>) {
        if let Some(journal) = &mut self.journal {
            journal.extend(
                entries
                    .into_iter()
                    .map(|(instance, old)| (rule.to_owned(), instance, old)),
            );
        }
    }
    /// Start recording the previous value of every slot written from now on.
    pub fn begin(&mut self) {
        self.generation += 1;
        self.journal = Some(Journal::new());
    }
    /// Keep every write since `begin`.
    pub fn commit(&mut self) {
        self.journal = None;
    }
    /// Put back every slot written since `begin` (latest first, so the oldest value wins).
    pub fn rollback(&mut self) {
        let Some(journal) = self.journal.take() else {
            return;
        };
        for (rule, instance, old) in journal.into_iter().rev() {
            let instances = self.rules.entry(rule.clone()).or_default();
            match old {
                Some(slot) => {
                    instances.insert(instance, *slot);
                }
                None => {
                    instances.remove(&instance);
                }
            }
            if instances.is_empty() {
                self.rules.remove(&rule);
            }
        }
        self.len = self.rules.values().map(BTreeMap::len).sum();
    }
}
impl<'a, K, V> IntoIterator for &'a Small<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = std::iter::Map<std::slice::Iter<'a, (K, V)>, fn(&'a (K, V)) -> (&'a K, &'a V)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|(k, v)| (k, v))
    }
}
