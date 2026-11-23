//! Local lease decisions and monotonic admission, not distributed ownership authority.
//!
//! - The primary renews a lease (its fencing number) every `lease_ms`; the standby sees it over
//!   the link. Ages are elapsed time on the box that judges them, never compared wall clocks.
//! - A stale lease is only a decision input. The caller must independently verify exclusion
//!   at the site's actual shared authority before acting. A local [`Gate`] or replica cannot
//!   establish that another machine has lost write access.
//! - `fenced` is an already-verified precondition, never operator confirmation or a local
//!   counter comparison. The actual takeover command requires an injected site verifier and
//!   refuses without it. These pure helpers perform neither verification nor takeover.
//! - A primary that comes back reads a higher number than its own and stays standby
//!   ([`may_seal`]).

/// What the standby should do now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The primary's lease is fresh (or no lease seen yet and not long enough): nothing.
    Wait,
    /// The lease is stale and the caller supplied verified exclusion for this generation.
    TakeOver {
        /// The fencing number to seal the takeover with.
        fence: u64,
    },
    /// The lease is stale but the primary could not be fenced: alarm and wait for a person.
    CannotFence {
        /// How long the lease has been stale, ms.
        stale_ms: u64,
    },
}

/// The standby's view of the primary's lease.
#[derive(Debug, Clone)]
pub struct Standby {
    takeover_ms: u64,
    /// The highest fencing number seen, and when (elapsed on this box) it was last renewed.
    seen: Option<(u64, u64)>,
    /// When this standby started watching (elapsed), for a primary never heard from.
    started_ms: u64,
}

impl Standby {
    /// A standby that started watching at `now_ms` (elapsed).
    pub fn new(takeover_ms: u64, now_ms: u64) -> Self {
        Self {
            takeover_ms,
            seen: None,
            started_ms: now_ms,
        }
    }

    /// The primary renewed its lease with `fence`, seen at `now_ms` (elapsed). A lease with a
    /// lower number than one already seen is an old primary's and does not count as fresh.
    pub fn renewed(&mut self, fence: u64, now_ms: u64) {
        match self.seen {
            Some((highest, _)) if fence < highest => {}
            _ => self.seen = Some((fence, now_ms)),
        }
    }

    /// The highest fencing number seen.
    pub fn highest(&self) -> u64 {
        self.seen.map_or(0, |(fence, _)| fence)
    }

    /// What to do at `now_ms`; `fenced` means the caller independently verified persistent
    /// site exclusion for the next generation. A local gate is insufficient evidence.
    pub fn decide(&self, now_ms: u64, fenced: bool) -> Decision {
        let since = self.seen.map_or(self.started_ms, |(_, at)| at);
        let stale_ms = now_ms.saturating_sub(since);
        if stale_ms <= self.takeover_ms {
            return Decision::Wait;
        }
        if let Some(fence) = self.highest().checked_add(1).filter(|_| fenced) {
            Decision::TakeOver { fence }
        } else {
            Decision::CannotFence { stale_ms }
        }
    }
}

/// One local in-memory gate. Independent gates do not provide cross-machine exclusion.
#[derive(Debug, Clone, Default)]
pub struct Gate {
    highest: u64,
}

impl Gate {
    /// Whether a command carrying `fence` is taken; a higher number becomes the gate's.
    pub fn admit(&mut self, fence: u64) -> bool {
        if fence < self.highest {
            return false;
        }
        self.highest = fence;
        true
    }

    /// The number the gate holds for.
    pub fn holds(&self) -> u64 {
        self.highest
    }
}

/// Local generation comparison only; the caller must separately establish site authority.
pub fn may_seal(own: u64, highest: u64) -> bool {
    own >= highest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_lease_waits_and_a_stale_one_takes_over_only_when_fenced() {
        let mut standby = Standby::new(10_000, 0);
        standby.renewed(1, 0);
        assert_eq!(standby.decide(10_000, true), Decision::Wait);
        standby.renewed(1, 9_000);
        assert_eq!(standby.decide(18_000, true), Decision::Wait);
        // The primary goes silent: stale after takeover_ms.
        assert_eq!(
            standby.decide(19_001, false),
            Decision::CannotFence { stale_ms: 10_001 }
        );
        assert_eq!(
            standby.decide(19_001, true),
            Decision::TakeOver { fence: 2 }
        );
    }

    #[test]
    fn a_primary_never_heard_from_is_judged_from_when_the_standby_started() {
        let standby = Standby::new(10_000, 5_000);
        assert_eq!(standby.decide(14_000, true), Decision::Wait);
        assert_eq!(
            standby.decide(15_001, true),
            Decision::TakeOver { fence: 1 }
        );
    }

    #[test]
    fn one_shared_gate_rejects_a_lower_generation() {
        // This is ONE shared gate, not proof for two machines with independent disks.
        let mut gateway = Gate::default();
        assert!(gateway.admit(1)); // the primary writes
        let mut standby = Standby::new(10_000, 0);
        standby.renewed(1, 0);
        let decision = standby.decide(20_000, true);
        let Decision::TakeOver { fence } = decision else {
            panic!("{decision:?}");
        };
        assert!(gateway.admit(fence)); // the new primary
        assert!(!gateway.admit(1)); // the old primary, still alive: refused
        assert!(!may_seal(1, gateway.holds()));
        assert!(may_seal(fence, gateway.holds()));
        // An old primary's late lease does not make the lease fresh again.
        standby.renewed(1, 25_000);
        assert_eq!(standby.highest(), 1);
    }

    #[test]
    fn independent_gates_are_not_exclusion_and_exhausted_generation_cannot_take_over() {
        let (mut a, mut b) = (Gate::default(), Gate::default());
        assert!(a.admit(1));
        assert!(b.admit(2));
        assert!(a.admit(1)); // a new number on b has not excluded a
        let mut standby = Standby::new(10, 0);
        standby.renewed(u64::MAX, 0);
        assert_eq!(
            standby.decide(11, true),
            Decision::CannotFence { stale_ms: 11 }
        );
    }

    #[test]
    fn a_clock_step_on_the_primary_does_not_matter_only_elapsed_time_here() {
        // Leases carry numbers, not times: the standby stamps them with its own elapsed time.
        let mut standby = Standby::new(10_000, 0);
        for at in (0..100_000).step_by(2_000) {
            standby.renewed(3, at);
            assert_eq!(standby.decide(at + 1_000, true), Decision::Wait);
        }
    }
}
