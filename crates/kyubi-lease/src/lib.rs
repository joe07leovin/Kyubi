//! One writer per site: a lease held at a witness both boxes reach (audit N02,
//! docs/designs/site-exclusion.md).
//!
//! - The **witness** keeps the lease: who holds it and its **generation**, changed only by a
//!   compare-and-swap. A new tenure (a new holder, or anyone after the lease ran out) takes the
//!   next generation; the generation is the **fencing number** every write carries.
//! - The **holder** (a box's write gateway) renews every `ttl / 3` and writes only while its
//!   last granted renewal, timed from when it was *sent*, is younger than `ttl - margin` on its
//!   own monotonic clock: it stops by itself before the witness can give the lease away.
//! - The **margin rule**: `margin >= witness clock drift + the longest write`, and
//!   `ttl > 3 * margin`; settings that break it are refused at start ([`Timing::new`]).
//! - A witness on the primary or the standby proves nothing about a cut between them: it is
//!   refused ([`refuse_place`]).
//!
//! [`LeaseCore`] is the witness side's state machine (the broker keeps one); [`Holder`] is the
//! box side. Neither reads a wall clock: time is passed in.

use std::time::Duration;

pub mod k8s;
pub mod keeper;
pub mod package;
/// Test support: a fake Kubernetes API server, and a link that can be cut.
#[cfg(feature = "test-support")]
pub mod testing;

use kyubi_lease_contract::{Answer, Lease, Witness, WitnessError};

/// The lease timing, checked: see the module's margin rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// How long a granted lease holds at the witness.
    pub ttl: Duration,
    /// How long before the lease runs out the holder stops writing.
    pub margin: Duration,
}

impl Timing {
    /// The timing, refused when it breaks the margin rule: `margin` covers the witness's
    /// clock `drift` and the `longest_write`, and the lease is renewed (every `ttl / 3`) well
    /// before the holder stops (`ttl > 3 * margin`).
    ///
    /// # Errors
    /// The rule, in words, with the numbers.
    pub fn new(
        ttl: Duration,
        margin: Duration,
        drift: Duration,
        longest_write: Duration,
    ) -> Result<Self, String> {
        let needed = drift.saturating_add(longest_write);
        if margin < needed {
            return Err(format!(
                "the lease margin ({} ms) must be at least the witness's clock drift ({} ms) plus the longest write ({} ms)",
                margin.as_millis(),
                drift.as_millis(),
                longest_write.as_millis()
            ));
        }
        if ttl <= margin.saturating_mul(3) {
            return Err(format!(
                "the lease ({} ms) must be longer than three times its margin ({} ms)",
                ttl.as_millis(),
                margin.as_millis()
            ));
        }
        Ok(Self { ttl, margin })
    }

    /// How often the holder renews.
    pub fn renew_every(&self) -> Duration {
        self.ttl / 3
    }
}

/// Refuse a witness that sits on either box: from there it cannot settle a cut between them.
/// `boxes` are the primary's and the standby's hosts (as configured), `here` this machine's
/// names. A loopback witness is on this box.
///
/// # Errors
/// Why, in words.
pub fn refuse_place(witness: &str, boxes: &[&str], here: &[&str]) -> Result<(), String> {
    let host = host_of(witness);
    if host.is_empty() {
        return Err("the witness has no host".to_owned());
    }
    let loopback = host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified());
    if loopback || here.iter().any(|h| host_of(h) == host) {
        return Err(format!(
            "the witness {witness} is on this box: it must run on a third machine, so a cut between the boxes is settled by neither of them"
        ));
    }
    if let Some(b) = boxes.iter().find(|b| host_of(b) == host) {
        return Err(format!(
            "the witness {witness} is on a box of the site ({b}): it must run on a third machine"
        ));
    }
    Ok(())
}

/// The host of `host`, `host:port`, `[v6]:port` or a URL, lower case.
fn host_of(place: &str) -> String {
    let place = place.trim();
    let place = place.split_once("://").map_or(place, |(_, rest)| rest);
    let place = place.split(['/', '?']).next().unwrap_or("");
    let place = place.rsplit_once('@').map_or(place, |(_, host)| host);
    let host = if let Some(rest) = place.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else if place.matches(':').count() > 1 {
        place
    } else {
        place.split(':').next().unwrap_or("")
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// The box side: renews, and says whether a write may start now.
#[derive(Debug, Clone)]
pub struct Holder {
    me: String,
    timing: Timing,
    /// The tenure held and when (this box's monotonic time) its last granted renewal was sent.
    held: Option<(u64, std::time::Instant)>,
    /// The highest generation this box has seen at the witness.
    seen: u64,
    /// The highest generation this box's write log sealed: a new tenure is above it, whatever
    /// the witness's own counter says (a witness reset, a restored log).
    floor: u64,
}

/// What a renewal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renewal {
    /// This box holds tenure `generation`.
    Holds(u64),
    /// Another box holds it; this box does not write.
    Standby(Lease),
    /// The witness gave no answer; this box writes until its last renewal runs out, then stops.
    NoAnswer(WitnessError),
    /// Nothing held and not asked to take: nothing was sent.
    Idle,
}

impl Holder {
    /// A holder named `me` (a box's identity at the witness).
    pub fn new(me: impl Into<String>, timing: Timing) -> Self {
        Self {
            me: me.into(),
            timing,
            held: None,
            seen: 0,
            floor: 0,
        }
    }

    /// The highest generation this box's write log sealed; it only rises.
    pub fn set_floor(&mut self, floor: u64) {
        self.floor = self.floor.max(floor);
    }

    /// The highest generation this box's write log sealed, as last set.
    pub fn floor(&self) -> u64 {
        self.floor
    }

    /// Its timing.
    pub fn timing(&self) -> Timing {
        self.timing
    }

    /// The highest generation seen at the witness.
    pub fn seen(&self) -> u64 {
        self.seen
    }

    /// Renew the tenure held, or (when `take` and nothing is held) acquire one; `sent` is when
    /// the request left this box, from which a granted lease is timed.
    pub async fn renew(
        &mut self,
        witness: &dyn Witness,
        take: bool,
        sent: std::time::Instant,
    ) -> Renewal {
        let answer = match self.held {
            Some((generation, _)) => witness.renew(&self.me, generation, self.timing.ttl).await,
            None if take => witness.acquire(&self.me, self.timing.ttl, self.floor).await,
            None => return Renewal::Idle,
        };
        let new_tenure = self.held.is_none();
        match answer {
            // A new tenure at or below a generation this box's log already wrote under would
            // be a generation reused: the witness broke its contract, nothing is written.
            Ok(Answer::Granted(lease))
                if lease.holder == self.me && new_tenure && lease.generation <= self.floor =>
            {
                self.held = None;
                self.seen = self.seen.max(lease.generation);
                Renewal::NoAnswer(WitnessError::Contract(format!(
                    "a new tenure with generation {}, not above {} this box already wrote under",
                    lease.generation, self.floor
                )))
            }
            Ok(Answer::Granted(lease))
                if lease.holder == self.me && lease.generation >= self.seen =>
            {
                self.seen = lease.generation;
                self.held = Some((lease.generation, sent));
                Renewal::Holds(lease.generation)
            }
            Ok(Answer::Granted(lease)) => {
                // Granted to another name, or an older generation than one seen: not ours.
                self.held = None;
                self.seen = self.seen.max(lease.generation);
                Renewal::NoAnswer(WitnessError::Contract(format!(
                    "a grant for {} with generation {} (seen {})",
                    lease.holder, lease.generation, self.seen
                )))
            }
            Ok(Answer::Held(lease)) => {
                self.held = None;
                self.seen = self.seen.max(lease.generation);
                Renewal::Standby(lease)
            }
            Err(error) => Renewal::NoAnswer(error),
        }
    }

    /// The fencing number a write starting `now` carries, or `None` when this box must not
    /// write: it holds no tenure, or its last granted renewal is `ttl - margin` old.
    pub fn may_write(&self, now: std::time::Instant) -> Option<u64> {
        let (generation, sent) = self.held?;
        let stop = sent.checked_add(self.timing.ttl.saturating_sub(self.timing.margin))?;
        (now < stop).then_some(generation)
    }

    /// Give the tenure up here (a stop, or a lease seen held by another).
    pub fn release(&mut self) {
        self.held = None;
    }
}

#[cfg(test)]
mod tests;
