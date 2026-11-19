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

/// One rule's slot state as rows: a row per thing (a slot number), the slot's fields in it,
/// beside the row's sleep state. Names are only an edge index into the rows; evaluation
/// reads and writes rows by number. Rows are never removed, only emptied, so a number stays
/// valid for the rule's life and derived lists of numbers stay valid with it.
#[derive(Debug, Clone, Default)]
pub(crate) struct RuleSlots {
    ids: BTreeMap<String, u32>,
    names: Vec<String>,
    rows: Vec<Option<Slot>>,
    /// Sleep state per row (derived cache: never journaled or checkpointed).
    pub asleep: Vec<Option<(i64, i64)>>,
    live: usize,
    /// First writes of the open transaction: (row, value before; none if it was empty).
    journal: Vec<(u32, Option<Box<Slot>>)>,
}
impl RuleSlots {
    /// The row of a thing, giving it one (empty) when new.
    pub fn id(&mut self, name: &str) -> u32 {
        if let Some(id) = self.ids.get(name) {
            return *id;
        }
        let id = u32::try_from(self.rows.len()).unwrap_or(u32::MAX);
        self.ids.insert(name.to_owned(), id);
        self.names.push(name.to_owned());
        self.rows.push(None);
        self.asleep.push(None);
        id
    }
    pub fn find(&self, name: &str) -> Option<u32> {
        self.ids.get(name).copied()
    }
    pub fn name(&self, id: u32) -> &str {
        self.names.get(id as usize).map_or("", String::as_str)
    }
    pub fn get(&self, id: u32) -> Option<&Slot> {
        self.rows.get(id as usize)?.as_ref()
    }
    /// A row's name and its slot for writing, created empty when absent; the first write
    /// in transaction `generation` saves the value before.
    pub fn write(&mut self, id: u32, generation: Option<u64>) -> (&str, &mut Slot) {
        let index = id as usize;
        let fresh = self.rows[index].is_none();
        if fresh {
            self.rows[index] = Some(Slot::default());
            self.live += 1;
        }
        let Some(slot) = self.rows[index].as_mut() else {
            unreachable!("row filled above")
        };
        if let Some(generation) = generation
            && let Some(old) = first_write(slot, generation, fresh)
        {
            self.journal.push((id, old));
        }
        (self.names[index].as_str(), slot)
    }
    /// Rows with a slot, in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Slot)> {
        self.ids.iter().filter_map(|(name, id)| {
            self.rows[*id as usize]
                .as_ref()
                .map(|slot| (name.as_str(), slot))
        })
    }
    pub fn len(&self) -> usize {
        self.live
    }
    /// Every row awake (after anything that changes what a row reads).
    pub fn wake_all(&mut self) {
        self.asleep.iter_mut().for_each(|a| *a = None);
    }
    fn rollback(&mut self) {
        for (id, old) in std::mem::take(&mut self.journal).into_iter().rev() {
            let row = &mut self.rows[id as usize];
            let had = row.is_some();
            *row = old.map(|slot| *slot);
            match (had, row.is_some()) {
                (true, false) => self.live -= 1,
                (false, true) => self.live += 1,
                _ => {}
            }
        }
    }
}
/// Slots of every rule. A rule's rows are found by name once (its rule number) and then by
/// number; a worker takes one rule's rows out whole and gives them back.
#[derive(Debug, Clone, Default)]
pub(crate) struct Slots {
    rule_ids: BTreeMap<String, usize>,
    rules: Vec<RuleSlots>,
    journaling: bool,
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
    /// The number of a rule's rows, giving it one when new.
    pub fn rule(&mut self, rule: &str) -> usize {
        if let Some(index) = self.rule_ids.get(rule) {
            return *index;
        }
        let index = self.rules.len();
        self.rule_ids.insert(rule.to_owned(), index);
        self.rules.push(RuleSlots::default());
        index
    }
    pub fn rows(&mut self, rule: usize) -> &mut RuleSlots {
        &mut self.rules[rule]
    }
    fn of_rule(&self, rule: &str) -> Option<&RuleSlots> {
        self.rules.get(*self.rule_ids.get(rule)?)
    }
    pub fn len(&self) -> usize {
        self.rules.iter().map(RuleSlots::len).sum()
    }
    pub fn get(&self, rule: &str, instance: &str) -> Option<&Slot> {
        let rows = self.of_rule(rule)?;
        rows.get(rows.find(instance)?)
    }
    /// The slot for writing, created empty when absent (journaled first).
    pub fn entry(&mut self, rule: &str, instance: &str) -> &mut Slot {
        let generation = self.generation();
        let index = self.rule(rule);
        let rows = &mut self.rules[index];
        let id = rows.id(instance);
        rows.write(id, generation).1
    }
    pub fn get_mut(&mut self, rule: &str, instance: &str) -> Option<&mut Slot> {
        self.get(rule, instance)?;
        Some(self.entry(rule, instance))
    }
    /// Return a slot taken with `entry` and `mem::take`; it was journaled when taken.
    pub fn put(&mut self, rule: &str, instance: &str, slot: Slot) {
        let Some(index) = self.rule_ids.get(rule).copied() else {
            return;
        };
        let rows = &mut self.rules[index];
        if let Some(id) = rows.find(instance)
            && let Some(target) = rows.rows[id as usize].as_mut()
        {
            *target = slot;
        }
    }
    pub fn insert(&mut self, rule: &str, instance: &str, slot: Slot) {
        let target = self.entry(rule, instance);
        let stamp = target.journaled;
        *target = slot;
        target.journaled = stamp;
    }
    /// Empty every rule (journaled first); rule and row numbers stay.
    pub fn clear(&mut self) {
        let generation = self.generation();
        for rows in &mut self.rules {
            for id in 0..rows.rows.len() {
                if rows.rows[id].is_some() {
                    let id = u32::try_from(id).unwrap_or(u32::MAX);
                    rows.write(id, generation);
                    rows.rows[id as usize] = None;
                    rows.live -= 1;
                }
            }
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str, &Slot)> {
        self.rule_ids.iter().flat_map(move |(rule, index)| {
            self.rules[*index]
                .iter()
                .map(move |(instance, slot)| (rule.as_str(), instance, slot))
        })
    }
    pub fn of(&self, rule: &str) -> impl Iterator<Item = (&str, &Slot)> {
        self.of_rule(rule).into_iter().flat_map(RuleSlots::iter)
    }
    pub fn instances(&self, rule: &str) -> Vec<String> {
        self.of(rule).map(|(i, _)| i.to_owned()).collect()
    }
    /// Every slot for writing (each journaled first).
    pub fn for_each_mut(&mut self, mut f: impl FnMut(&mut Slot)) {
        let generation = self.generation();
        for rows in &mut self.rules {
            for id in 0..rows.rows.len() {
                if rows.rows[id].is_some() {
                    f(rows
                        .write(u32::try_from(id).unwrap_or(u32::MAX), generation)
                        .1);
                }
            }
        }
    }
    pub fn values(&self) -> impl Iterator<Item = &Slot> {
        self.rules
            .iter()
            .flat_map(|rows| rows.rows.iter().flatten())
    }
    /// One rule's rows, taken out for a worker; `put_rule` returns them.
    pub fn take_rule(&mut self, rule: usize) -> RuleSlots {
        std::mem::take(&mut self.rules[rule])
    }
    pub fn put_rule(&mut self, rule: usize, rows: RuleSlots) {
        self.rules[rule] = rows;
    }
    /// The transaction a write journals for, when inside one.
    pub fn generation(&self) -> Option<u64> {
        self.journaling.then_some(self.generation)
    }
    /// Every row of every rule awake.
    pub fn wake_all(&mut self) {
        self.rules.iter_mut().for_each(RuleSlots::wake_all);
    }
    /// Start recording the previous value of every slot written from now on.
    pub fn begin(&mut self) {
        self.generation += 1;
        self.journaling = true;
    }
    /// Keep every write since `begin`.
    pub fn commit(&mut self) {
        self.journaling = false;
        self.rules.iter_mut().for_each(|r| r.journal.clear());
    }
    /// Put back every slot written since `begin` (latest first, so the oldest value wins).
    pub fn rollback(&mut self) {
        if !self.journaling {
            return;
        }
        self.journaling = false;
        self.rules.iter_mut().for_each(RuleSlots::rollback);
    }
}
impl<'a, K, V> IntoIterator for &'a Small<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = std::iter::Map<std::slice::Iter<'a, (K, V)>, fn(&'a (K, V)) -> (&'a K, &'a V)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|(k, v)| (k, v))
    }
}
