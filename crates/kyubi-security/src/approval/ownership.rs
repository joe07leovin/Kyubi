//! Who owns a point, as the write log says (docs/designs/write-ownership.md, sections 2, 4, 8-10):
//! the lease generations this log wrote under, the holds another writer caused, the signed
//! releases of them, the writes sent to points that cannot prove themselves at the controller, and
//! the re-seeds of controllers that restarted, and each fenced point's commissioning (the
//! controller refused one deliberately stale write, or did not). Rebuilt from the sealed trust records alone, each
//! checked again as it is read back (a release against the signature it carries, under the policy
//! then in force), so a standby that replays a copy of the log believes what the first box did.
//!
//! Everything here is bounded by the policy: one hold, one pending release and one last record of
//! each kind per point the policy names.
use super::policy::{ApprovalPolicy, Owner};
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// A point another writer moved: Kyubi's writes to it are refused until it is released.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    /// The point.
    pub target: String,
    /// The digest of the sealed hold record at its log position: what a release signs.
    #[serde(serialize_with = "hex")]
    pub digest: [u8; 32],
    /// Where the hold is sealed in the write log.
    pub position: u64,
    /// The value Kyubi last wrote or was writing (raw, in the point's encoding), when it had one.
    pub kyubi: Option<i64>,
    /// The value the other writer left (raw).
    pub other: i64,
    /// When the other value was read, UTC ms.
    pub seen_at_ms: i64,
    /// Where the other value was read (the reading's place in the source log).
    pub source: String,
    /// When the hold was sealed, UTC ms.
    pub at_ms: i64,
    /// People who signed its release so far, under the policy in force.
    pub releasers: Vec<String>,
}

/// The last release of a point: an ownership record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Released {
    /// The hold it released.
    #[serde(serialize_with = "hex")]
    pub hold: [u8; 32],
    /// Who signed it.
    pub people: Vec<String>,
    /// The record that completed it.
    pub position: u64,
    /// When, UTC ms.
    pub at_ms: i64,
}

/// The last write to an unfenced point: what is assumed, and for how long.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnfencedWrite {
    /// The command.
    pub command: String,
    /// The generation it went under.
    pub generation: u64,
    /// How long an older box's write could still land after a take-over, ms.
    pub window_ms: u64,
    /// When, UTC ms.
    pub at_ms: i64,
}

/// What commissioning a fenced point showed (write-ownership.md, 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommissionResult {
    /// The controller refused the deliberately stale write and said so: its fence is proven.
    Proven,
    /// The controller took the stale write (or did not say it refused it): its fence is not
    /// proven, and its writes are sent as unfenced, assumed.
    NotProven,
    /// Commissioning could not be done (no lease, no fresh reading, the first write refused...):
    /// nothing is known; an earlier result stays.
    NotDone,
}

/// A fenced point's last commissioning result (proven or not proven).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Commissioning {
    /// What it showed.
    pub result: CommissionResult,
    /// What happened, in plain words.
    pub words: String,
    /// Who signed it (`the other box` for one carried from the other box's write log).
    pub by: String,
    /// Where it is sealed.
    pub position: u64,
    /// When, UTC ms.
    pub at_ms: i64,
    /// The digest of its sealed record at its position (what a box that takes over copies once).
    #[serde(serialize_with = "hex")]
    pub digest: [u8; 32],
}

/// The ownership the write log records.
#[derive(Debug, Default, Clone)]
pub struct Ownership {
    highest_tenure: u64,
    /// Who the highest tenure was sealed for (its record's holder).
    tenure_holder: String,
    holds: BTreeMap<String, Hold>,
    released: BTreeMap<String, Released>,
    unfenced: BTreeMap<String, UnfencedWrite>,
    reseeded: BTreeMap<String, (u64, u64)>,
    /// The last hold copied from the other box's write log, per point.
    copied: BTreeMap<String, [u8; 32]>,
    /// Each fenced point's last commissioning result.
    commissioned: BTreeMap<String, Commissioning>,
    /// A signed commissioning on its way: who signed it and where it is sealed.
    commissioning: BTreeMap<String, (String, u64)>,
    /// The last commissioning copied from the other box's write log, per point.
    copied_commission: BTreeMap<String, [u8; 32]>,
    /// How many commissionings of each point were signed (what the next one signs).
    rounds: BTreeMap<String, u64>,
}

fn hex<S: serde::Serializer>(digest: &[u8; 32], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&kyubi_fs::hex::encode(digest))
}

/// The digest of a hold record at its log position: what a release signs. Two holds with the
/// same values at the same millisecond are still two records.
pub fn hold_digest(record: &[u8], position: u64) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"kyubi-hold-v1\0");
    hasher.update(position.to_be_bytes());
    hasher.update(record);
    hasher.finalize().into()
}

/// Whether Kyubi writes `target` under `policy` (and so another writer holds it).
pub fn kyubi_writes(policy: &ApprovalPolicy, target: &str) -> bool {
    policy
        .owner_of(target)
        .is_some_and(|o| matches!(o.owner, Owner::Kyubi | Owner::Handshake { .. }))
}

impl Ownership {
    /// The highest lease generation this log wrote under (0: none).
    pub fn highest_tenure(&self) -> u64 {
        self.highest_tenure
    }
    /// The holder the highest tenure was sealed for: this box's name, or `the other box` for a
    /// generation carried from the other box's write log (empty: none).
    pub fn tenure_holder(&self) -> &str {
        &self.tenure_holder
    }
    /// The hold on a point, when it is held.
    pub fn hold(&self, target: &str) -> Option<&Hold> {
        self.holds.get(target)
    }
    /// Every point held now.
    pub fn holds(&self) -> impl Iterator<Item = &Hold> {
        self.holds.values()
    }
    /// The last release of a point.
    pub fn released(&self, target: &str) -> Option<&Released> {
        self.released.get(target)
    }
    /// The last write to an unfenced point.
    pub fn unfenced(&self, target: &str) -> Option<&UnfencedWrite> {
        self.unfenced.get(target)
    }
    /// The last hold copied from the other box's write log onto a point.
    pub fn last_copied(&self, target: &str) -> Option<&[u8; 32]> {
        self.copied.get(target)
    }
    pub(super) fn copied(&mut self, target: &str, digest: [u8; 32]) {
        self.copied.insert(target.to_owned(), digest);
    }
    /// The last re-seed of a point's controller: its generation and log position.
    pub fn reseeded(&self, target: &str) -> Option<(u64, u64)> {
        self.reseeded.get(target).copied()
    }
    /// A fenced point's last commissioning result (proven or not proven), when it has one.
    pub fn commission(&self, target: &str) -> Option<&Commissioning> {
        self.commissioned.get(target)
    }
    /// Every point's last commissioning result.
    pub fn commissions(&self) -> impl Iterator<Item = (&String, &Commissioning)> {
        self.commissioned.iter()
    }
    /// The signed commissioning on its way for a point: who signed it and where it is sealed.
    pub fn commissioning(&self, target: &str) -> Option<(&str, u64)> {
        self.commissioning
            .get(target)
            .map(|(person, position)| (person.as_str(), *position))
    }
    /// How many commissionings of a point were signed so far: the round the next one signs.
    pub fn commission_round(&self, target: &str) -> u64 {
        self.rounds.get(target).copied().unwrap_or(0)
    }
    /// The last commissioning copied from the other box's write log onto a point.
    pub fn last_copied_commission(&self, target: &str) -> Option<&[u8; 32]> {
        self.copied_commission.get(target)
    }

    pub(super) fn check_commissioned(
        &self,
        target: &str,
        copied: Option<&[u8; 32]>,
    ) -> Result<(), String> {
        match copied {
            None if !self.commissioning.contains_key(target) => {
                Err(format!("no signed commissioning of {target} is on its way"))
            }
            Some(digest) if self.copied_commission.get(target) == Some(digest) => Err(format!(
                "this commissioning of {target} was carried over already"
            )),
            _ => Ok(()),
        }
    }
    pub(super) fn commission_signed(&mut self, target: &str, person: String, position: u64) {
        self.commissioning
            .insert(target.to_owned(), (person, position));
        let round = self.rounds.entry(target.to_owned()).or_insert(0);
        *round = round.saturating_add(1);
    }
    pub(super) fn commissioned(
        &mut self,
        target: &str,
        mut result: Commissioning,
        copied: Option<[u8; 32]>,
    ) {
        match copied {
            Some(digest) => {
                self.copied_commission.insert(target.to_owned(), digest);
            }
            None => {
                if let Some((person, _)) = self.commissioning.remove(target) {
                    result.by = person;
                }
            }
        }
        // A commissioning that could not be done changes nothing that was known.
        if result.result != CommissionResult::NotDone {
            self.commissioned.insert(target.to_owned(), result);
        }
    }

    pub(super) fn check_tenure(&self, generation: u64, holder: &str) -> Result<(), String> {
        if holder.is_empty() {
            return Err("a tenure names its holder".into());
        }
        if generation <= self.highest_tenure {
            return Err(format!(
                "generation {generation} is not above {} already written under: a generation is never reused",
                self.highest_tenure
            ));
        }
        Ok(())
    }
    pub(super) fn tenure(&mut self, generation: u64, holder: &str) {
        if generation > self.highest_tenure {
            self.highest_tenure = generation;
            holder.clone_into(&mut self.tenure_holder);
        }
    }

    pub(super) fn check_hold(
        &self,
        policy: &ApprovalPolicy,
        target: &str,
        source: &str,
    ) -> Result<(), String> {
        if !kyubi_writes(policy, target) {
            return Err(format!("{target} is not a point Kyubi writes"));
        }
        if source.len() > policy.limits.text_bytes || source.chars().any(char::is_control) {
            return Err("a hold's source is longer than the policy allows".into());
        }
        if self.holds.contains_key(target) {
            return Err(format!("{target} is held already"));
        }
        Ok(())
    }
    pub(super) fn held(&mut self, hold: Hold) {
        self.holds.insert(hold.target.clone(), hold);
    }

    /// The hold a release names, and the people who signed it so far.
    pub(super) fn check_release(
        &self,
        target: &str,
        hold: &[u8; 32],
        person: &str,
    ) -> Result<&Hold, String> {
        let current = self
            .holds
            .get(target)
            .ok_or_else(|| format!("{target} is not held"))?;
        if &current.digest != hold {
            return Err(format!(
                "this release names a hold on {target} that is not the one in force"
            ));
        }
        if current.releasers.iter().any(|p| p == person) {
            return Err(format!("{person} already signed this release"));
        }
        Ok(current)
    }
    /// One more signature on a release; `needed` distinct people release the point.
    pub(super) fn release_signed(
        &mut self,
        target: &str,
        person: String,
        needed: usize,
        position: u64,
        at_ms: i64,
    ) {
        let Some(hold) = self.holds.get_mut(target) else {
            return;
        };
        hold.releasers.push(person);
        if hold.releasers.len() >= needed
            && let Some(hold) = self.holds.remove(target)
        {
            self.released.insert(
                target.to_owned(),
                Released {
                    hold: hold.digest,
                    people: hold.releasers,
                    position,
                    at_ms,
                },
            );
        }
    }

    pub(super) fn check_named(
        &self,
        policy: &ApprovalPolicy,
        target: &str,
        command: &str,
    ) -> Result<(), String> {
        if !kyubi_writes(policy, target) {
            return Err(format!("{target} is not a point Kyubi writes"));
        }
        if command.len() > policy.limits.text_bytes || command.chars().any(char::is_control) {
            return Err("the command id is longer than the policy allows".into());
        }
        Ok(())
    }
    pub(super) fn unfenced_write(&mut self, target: &str, write: UnfencedWrite) {
        self.unfenced.insert(target.to_owned(), write);
    }

    pub(super) fn check_reseed(&self, generation: u64) -> Result<(), String> {
        if generation != self.highest_tenure {
            return Err(format!(
                "a re-seed goes only under the generation this box writes under ({}), not {generation}",
                self.highest_tenure
            ));
        }
        Ok(())
    }
    pub(super) fn reseed(&mut self, target: &str, generation: u64, position: u64) {
        self.reseeded
            .insert(target.to_owned(), (generation, position));
    }

    /// A new policy is in force: releases signed under the old one start again, and a point
    /// Kyubi no longer writes is no longer held. Sealed releases stay valid unless the point's
    /// owner changed.
    pub(super) fn policy_changed(&mut self, old: Option<&ApprovalPolicy>, new: &ApprovalPolicy) {
        for hold in self.holds.values_mut() {
            hold.releasers.clear();
        }
        self.holds.retain(|target, _| kyubi_writes(new, target));
        let changed: BTreeSet<String> = self
            .released
            .keys()
            .filter(|t| old.and_then(|o| o.owner_of(t)) != new.owner_of(t))
            .cloned()
            .collect();
        for target in changed {
            self.released.remove(&target);
        }
    }
}
