//! The fence rule (docs/designs/write-ownership.md, section 1), with no protocol in it.
//!
//! A controller applies a value only if its `(generation, sequence)` is above the last pair it
//! accepted, unless the request id is the one it accepted last (an idempotent retry: answered
//! as before, applied once). [`Rule`] is that rule, once: a package's own state folder keeps
//! one (so a box never sends one pair for two requests), and every simulator of a fence form
//! keeps one as the controller's program would.
use kyubi_adapter_contract::adapter_write::{WireFencing, WireKeeps};
use kyubi_command_contract::write::{FencePair, Fencing, Keeps};

/// What the rule makes of one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    /// Above the last pair: apply the value.
    Apply,
    /// The request accepted last, again: answer as before, apply nothing.
    Duplicate,
    /// Not above the last pair accepted for another request: refuse.
    Stale,
    /// The controller restarted and forgot its pair: refuse until re-seeded.
    Unseeded,
}

/// The controller's last accepted pair and request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    keeps: Keeps,
    last: Option<(FencePair, u64)>,
    seeded: bool,
}

/// The request tag a re-seed carries: no command's tag is ever 0.
pub const SEED_TAG: u64 = 0;

impl Rule {
    /// A controller that never accepted anything. One that forgets on restart starts
    /// unseeded: commissioning seeds it.
    pub fn new(keeps: Keeps) -> Self {
        Self {
            keeps,
            last: None,
            seeded: keeps == Keeps::Retentive,
        }
    }

    /// A rule that already accepted `pair` for `request` (kept state read back).
    pub fn kept(keeps: Keeps, pair: FencePair, request: u64) -> Self {
        Self {
            keeps,
            last: Some((pair, request)),
            seeded: true,
        }
    }

    /// The last pair and request tag accepted.
    pub fn last(&self) -> Option<(FencePair, u64)> {
        self.last
    }

    /// The rule for one request carrying `pair` and the request's tag; an applied request is
    /// taken as the last.
    pub fn admit(&mut self, pair: FencePair, request: u64) -> Admit {
        let admit = self.check(pair, request);
        if admit == Admit::Apply {
            self.last = Some((pair, request));
        }
        admit
    }

    /// What [`Self::admit`] would say, taking nothing: a conditional write whose condition then
    /// fails leaves the last pair as it was.
    pub fn check(&self, pair: FencePair, request: u64) -> Admit {
        if !self.seeded {
            return Admit::Unseeded;
        }
        match self.last {
            Some((_, last)) if last == request && request != SEED_TAG => Admit::Duplicate,
            Some((last, _)) if pair <= last => Admit::Stale,
            _ if request == SEED_TAG => Admit::Stale,
            _ => Admit::Apply,
        }
    }

    /// A re-seed with the lease holder's pair: taken while unseeded, or when above the last
    /// pair; never below it.
    pub fn seed(&mut self, pair: FencePair) -> bool {
        if self.seeded && self.last.is_some_and(|(last, _)| pair <= last) {
            return false;
        }
        self.last = Some((pair, SEED_TAG));
        self.seeded = true;
        true
    }

    /// The controller restarted: one without retentive storage forgets everything.
    pub fn restart(&mut self) {
        if self.keeps == Keeps::Reseed {
            self.last = None;
            self.seeded = false;
        }
    }
}

/// The tag a request id travels as in a fence form: 64 bits of its FNV-1a hash, never 0 (the
/// seed's). Only the last accepted tag is compared, so two requests in a row would have to
/// collide for a new one to be taken as a retry; the read-back would then show it unapplied.
pub fn request_tag(id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash.max(1)
}

/// The port's declaration on the wire.
pub fn to_wire(fencing: Fencing) -> WireFencing {
    match fencing {
        Fencing::Fenced { form, keeps } => WireFencing::Fenced {
            form,
            keeps: match keeps {
                Keeps::Retentive => WireKeeps::Retentive,
                Keeps::Reseed => WireKeeps::Reseed,
            },
        },
        Fencing::Unfenced { reason } => WireFencing::Unfenced { reason },
    }
}

/// The wire's declaration on the port.
pub fn from_wire(fencing: WireFencing) -> Fencing {
    match fencing {
        WireFencing::Fenced { form, keeps } => Fencing::Fenced {
            form: crate::plain(&form),
            keeps: match keeps {
                WireKeeps::Retentive => Keeps::Retentive,
                WireKeeps::Reseed => Keeps::Reseed,
            },
        },
        WireFencing::Unfenced { reason } => Fencing::Unfenced {
            reason: crate::plain(&reason),
        },
    }
}

/// How a package's profile names a point's fence, read from its settings: the form (or `none`),
/// how the controller keeps its pair, and whether a restart signal is named. Every package
/// declares the same way.
///
/// # Errors
/// A form the package does not offer, or a re-seeding controller without a restart signal.
pub fn declare(
    form: &str,
    offered: &[&str],
    keeps: &str,
    restart_signal: bool,
) -> Result<Fencing, String> {
    if form.is_empty() || form == "none" {
        return Ok(Fencing::Unfenced {
            reason: "the point's profile names no fence form".into(),
        });
    }
    if !offered.contains(&form) {
        return Err(format!("this package has no fence form {form}"));
    }
    let keeps = match keeps {
        "retentive" => Keeps::Retentive,
        "reseed" if restart_signal => Keeps::Reseed,
        "reseed" => {
            return Err(
                "a controller that forgets its fence on restart needs a restart signal; without one the point is unfenced (fence form none)"
                    .into(),
            );
        }
        other => return Err(format!("unknown fence keeping {other}")),
    };
    Ok(Fencing::Fenced {
        form: form.to_owned(),
        keeps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(generation: u64, sequence: u64) -> FencePair {
        FencePair {
            generation,
            sequence,
        }
    }

    #[test]
    fn only_a_higher_pair_or_the_same_request_is_taken() {
        let mut rule = Rule::new(Keeps::Retentive);
        assert_eq!(rule.admit(pair(2, 1), 7), Admit::Apply);
        assert_eq!(rule.admit(pair(2, 1), 7), Admit::Duplicate);
        assert_eq!(rule.admit(pair(1, 99), 8), Admit::Stale, "older box");
        assert_eq!(
            rule.admit(pair(2, 1), 8),
            Admit::Stale,
            "one pair, two requests"
        );
        assert_eq!(rule.admit(pair(2, 2), 8), Admit::Apply);
        assert_eq!(
            rule.admit(pair(2, 1), 7),
            Admit::Stale,
            "delayed duplicate after a newer write"
        );
        assert_eq!(
            rule.admit(pair(3, 0), SEED_TAG),
            Admit::Stale,
            "a seed is no write"
        );
        rule.restart();
        assert_eq!(
            rule.admit(pair(2, 1), 9),
            Admit::Stale,
            "retentive: remembers"
        );
    }

    #[test]
    fn a_forgetful_controller_takes_nothing_until_seeded() {
        let mut rule = Rule::new(Keeps::Reseed);
        assert_eq!(rule.admit(pair(1, 1), 7), Admit::Unseeded);
        assert!(rule.seed(pair(1, 1)));
        assert_eq!(
            rule.admit(pair(1, 1), 7),
            Admit::Stale,
            "the seed's pair is taken"
        );
        assert_eq!(rule.admit(pair(1, 2), 7), Admit::Apply);
        assert!(!rule.seed(pair(1, 2)), "never below or at the last pair");
        rule.restart();
        assert_eq!(rule.admit(pair(1, 3), 8), Admit::Unseeded);
        assert!(rule.seed(pair(2, 1)));
        assert_eq!(rule.admit(pair(1, 9), 9), Admit::Stale);
    }

    #[test]
    fn tags_are_stable_and_never_the_seeds() {
        assert_eq!(request_tag("a"), request_tag("a"));
        assert_ne!(request_tag("a"), request_tag("b"));
        assert_ne!(request_tag(""), SEED_TAG);
    }

    #[test]
    fn a_profile_declares_a_form_or_says_it_has_none() {
        assert!(matches!(
            declare("none", &["register-block"], "retentive", false),
            Ok(Fencing::Unfenced { .. })
        ));
        assert_eq!(
            declare("register-block", &["register-block"], "reseed", true),
            Ok(Fencing::Fenced {
                form: "register-block".into(),
                keeps: Keeps::Reseed
            })
        );
        assert!(declare("register-block", &["register-block"], "reseed", false).is_err());
        assert!(declare("method-call", &["register-block"], "retentive", false).is_err());
        assert!(declare("register-block", &["register-block"], "sometimes", false).is_err());
    }
}
