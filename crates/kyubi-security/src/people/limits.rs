//! What keeps guessing and floods small, all in memory and all bounded:
//!
//! - wrong password tries per name: after `tries`, a wait that doubles to `wait_max_ms`, never a
//!   permanent lock; unknown names are counted the same, so a wait does not say who exists;
//! - wrong tries per address in one window;
//! - redeems per address and per box in one window (there is no per-code count: a wrong code
//!   matches no stored code, so nothing exists to count it against);
//! - at most `hash_slots` password hashes at once.

use super::{Policy, store::PeopleError};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy)]
struct Name {
    wrong: u32,
    wait_until_ms: i64,
    last_ms: i64,
}

#[derive(Debug, Clone, Copy)]
struct Window {
    since_ms: i64,
    count: u32,
}

impl Window {
    fn admit(&mut self, now_ms: i64, window_ms: i64, most: u32) -> bool {
        if now_ms.saturating_sub(self.since_ms) >= window_ms || now_ms < self.since_ms {
            *self = Self {
                since_ms: now_ms,
                count: 0,
            };
        }
        if self.count >= most {
            return false;
        }
        self.count += 1;
        true
    }
}

#[derive(Default)]
struct Inner {
    names: HashMap<String, Name>,
    wrong_from: HashMap<String, Window>,
    redeem_from: HashMap<String, Window>,
    redeem_box: Option<Window>,
}

pub struct Limits {
    policy: Policy,
    inner: Mutex<Inner>,
    running: AtomicUsize,
}

/// One of the `hash_slots`; given back when dropped.
pub struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Make room: forget what is stale, then the oldest, so a flood of new keys cannot grow a map.
fn bound<V>(map: &mut HashMap<String, V>, most: usize, key: &str, stale: impl Fn(&V) -> i64) {
    if map.len() < most || map.contains_key(key) {
        return;
    }
    if let Some(oldest) = map
        .iter()
        .min_by_key(|(_, v)| stale(v))
        .map(|(k, _)| k.clone())
    {
        map.remove(&oldest);
    }
}

impl Limits {
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            inner: Mutex::new(Inner::default()),
            running: AtomicUsize::new(0),
        }
    }

    fn inner(&self) -> Result<std::sync::MutexGuard<'_, Inner>, PeopleError> {
        self.inner.lock().map_err(|_| PeopleError::Unavailable)
    }

    /// A slot for one password hash, or `Busy` at once when all are taken.
    ///
    /// # Errors
    /// All `hash_slots` are in use.
    pub fn slot(&self) -> Result<Slot<'_>, PeopleError> {
        let taken = self.running.fetch_add(1, Ordering::AcqRel);
        if taken >= self.policy.hash_slots {
            self.running.fetch_sub(1, Ordering::AcqRel);
            return Err(PeopleError::Busy);
        }
        Ok(Slot(&self.running))
    }

    /// Whether a password try of `name` from `address` may be made now.
    ///
    /// # Errors
    /// The name is waiting, or the address has tried too often.
    pub fn sign_in_gate(&self, name: &str, address: &str, now_ms: i64) -> Result<(), PeopleError> {
        let inner = self.inner()?;
        if let Some(from) = inner.wrong_from.get(address)
            && now_ms.saturating_sub(from.since_ms) < self.policy.window_ms
            && from.count >= self.policy.address_tries
        {
            return Err(PeopleError::AddressLimit);
        }
        if let Some(entry) = inner.names.get(&key(name))
            && now_ms < entry.wait_until_ms
        {
            return Err(PeopleError::Wait(
                (entry.wait_until_ms - now_ms + 999) / 1000,
            ));
        }
        Ok(())
    }

    /// A wrong try of `name` from `address`.
    pub fn wrong(&self, name: &str, address: &str, now_ms: i64) {
        let Ok(mut inner) = self.inner() else { return };
        let (most, policy) = (self.policy.limits_max, self.policy);
        let name_key = key(name);
        bound(&mut inner.names, most, &name_key, |n| n.last_ms);
        let entry = inner.names.entry(name_key).or_insert(Name {
            wrong: 0,
            wait_until_ms: 0,
            last_ms: now_ms,
        });
        if now_ms.saturating_sub(entry.last_ms) >= policy.forget_after_ms {
            entry.wrong = 0;
        }
        entry.wrong = entry.wrong.saturating_add(1);
        entry.last_ms = now_ms;
        if entry.wrong >= policy.tries {
            let doublings = (entry.wrong - policy.tries).min(30);
            let wait = policy
                .wait_base_ms
                .saturating_mul(1_i64 << doublings)
                .min(policy.wait_max_ms);
            entry.wait_until_ms = now_ms.saturating_add(wait);
        }
        bound(&mut inner.wrong_from, most, address, |w| w.since_ms);
        let window = inner
            .wrong_from
            .entry(address.to_owned())
            .or_insert(Window {
                since_ms: now_ms,
                count: 0,
            });
        // The count is of wrong tries; `admit` renews the window and counts this one.
        let _ = window.admit(now_ms, policy.window_ms, u32::MAX);
    }

    /// A right password: the name's wrong tries are forgotten.
    pub fn right(&self, name: &str) {
        if let Ok(mut inner) = self.inner() {
            inner.names.remove(&key(name));
        }
    }

    /// Whether a redeem from `address` may be tried now, counting it.
    ///
    /// # Errors
    /// The address, or the whole box, has tried too many codes in this window.
    pub fn redeem_gate(&self, address: &str, now_ms: i64) -> Result<(), PeopleError> {
        let mut inner = self.inner()?;
        let p = self.policy;
        bound(&mut inner.redeem_from, p.limits_max, address, |w| {
            w.since_ms
        });
        let from = inner
            .redeem_from
            .entry(address.to_owned())
            .or_insert(Window {
                since_ms: now_ms,
                count: 0,
            });
        if !from.admit(now_ms, p.redeem_window_ms, p.redeem_per_address) {
            return Err(PeopleError::AddressLimit);
        }
        let whole = inner.redeem_box.get_or_insert(Window {
            since_ms: now_ms,
            count: 0,
        });
        if !whole.admit(now_ms, p.redeem_window_ms, p.redeem_per_box) {
            return Err(PeopleError::BoxLimit);
        }
        Ok(())
    }

    /// How many names, addresses and windows are remembered (a test holds this bounded).
    pub fn remembered(&self) -> usize {
        self.inner().map_or(0, |i| {
            i.names.len() + i.wrong_from.len() + i.redeem_from.len()
        })
    }
}

fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        Limits::new(Policy::default())
    }

    #[test]
    fn wrong_tries_bring_a_doubling_wait_and_never_a_permanent_lock() {
        let l = limits();
        for i in 0..5 {
            assert!(l.sign_in_gate("ana", "a", i).is_ok());
            l.wrong("ana", "a", i);
        }
        assert_eq!(l.sign_in_gate("ana", "a", 10), Err(PeopleError::Wait(30)));
        assert!(l.sign_in_gate("ana", "a", 40_000).is_ok());
        l.wrong("ana", "a", 40_000);
        assert_eq!(
            l.sign_in_gate("ana", "a", 40_001),
            Err(PeopleError::Wait(60))
        );
        for k in 0..40 {
            l.wrong("ana", "a", 100_000 + k);
        }
        let last = 100_039;
        assert!(l.sign_in_gate("ana", "z", last + 900_001).is_ok());
        l.right("ana");
        assert!(l.sign_in_gate("ana", "z", last).is_ok());
    }

    #[test]
    fn another_name_is_not_held_by_a_wait_on_one() {
        let l = limits();
        for i in 0..9 {
            l.wrong("ana", "a", i);
        }
        assert!(l.sign_in_gate("rui", "b", 10).is_ok());
    }

    #[test]
    fn an_address_that_tries_too_often_is_refused_and_recovers() {
        let l = limits();
        for i in 0..20 {
            l.wrong(&format!("name{i}"), "evil", i);
        }
        assert_eq!(
            l.sign_in_gate("other", "evil", 30),
            Err(PeopleError::AddressLimit)
        );
        assert!(l.sign_in_gate("other", "evil", 70_000).is_ok());
        assert!(l.sign_in_gate("other", "good", 30).is_ok());
    }

    #[test]
    fn redeems_are_capped_per_address_and_per_box_and_come_back_after_the_window() {
        let l = limits();
        for _ in 0..10 {
            assert!(l.redeem_gate("a", 0).is_ok());
        }
        assert_eq!(l.redeem_gate("a", 1), Err(PeopleError::AddressLimit));
        // 50 more from other addresses reach the box's 60.
        for i in 0..50 {
            assert!(l.redeem_gate(&format!("x{i}"), 2).is_ok());
        }
        assert_eq!(l.redeem_gate("fresh", 3), Err(PeopleError::BoxLimit));
        assert!(l.redeem_gate("fresh", 60_001).is_ok());
    }

    #[test]
    fn hash_slots_are_taken_and_given_back() {
        let l = limits();
        let a = l.slot().expect("one");
        let _b = l.slot().expect("two");
        assert_eq!(l.slot().err(), Some(PeopleError::Busy));
        drop(a);
        assert!(l.slot().is_ok());
    }

    #[test]
    fn a_flood_of_new_names_and_addresses_does_not_grow_memory_past_the_bound() {
        let policy = Policy {
            limits_max: 100,
            ..Policy::default()
        };
        let l = Limits::new(policy);
        for i in 0..10_000 {
            l.wrong(&format!("n{i}"), &format!("addr{i}"), i);
            let _ = l.redeem_gate(&format!("r{i}"), i);
        }
        assert!(l.remembered() <= 300);
    }
}
