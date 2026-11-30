//! The one fence contract every write-capable package passes (docs/designs/write-ownership.md,
//! section 5), run against the package's own driver and its fence form's simulator:
//!
//! - **carried**: the pair, the request id and the value arrive in the one request;
//! - **stale refused**: a lower pair, or the same pair for another request, is not applied, also
//!   when it is a delayed copy of an older request arriving after a newer write;
//! - **duplicate idempotent**: the last request again is answered and applied once;
//! - **restart**: a controller that forgets is re-seeded before it takes writes; one that keeps
//!   its pair still refuses an older one after its restart;
//! - **unfenced declared**: a point without a form says so, with a reason;
//! - **commissioning** ([`stale_refused`]): a deliberately stale write sent past the package's own
//!   check reaches the controller, which refuses it and says so;
//! - **conditional** ([`conditional`], where the profile declares one): the value is applied only
//!   while the point holds the expected one; otherwise refused as moved, the pair not taken.
#![allow(
    clippy::missing_panics_doc,
    reason = "a test suite: a failed case panics"
)]
use crate::fence::SEED_TAG;
use kyubi_command_contract::write::{
    Expected, FencePair, Fencing, Keeps, NativeWrite, NotSentReason, Refusal, WriteDriver,
    WriteOutcome, WriteTimeout,
};

/// What one request carried to the controller, as the controller read it from that request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Carried {
    /// The pair.
    pub fence: FencePair,
    /// The request's tag ([`crate::fence::Tags`]: under the driver's own key).
    pub request: u64,
    /// The value, in the target's encoding as a number.
    pub value: i64,
}

/// A fence form's simulator: the controller behind the package, keeping [`crate::fence::Rule`].
pub trait Controller: Send + Sync {
    /// The values it applied, in order.
    fn applied(&self) -> Vec<i64>;
    /// What the last request with a value carried.
    fn carried(&self) -> Option<Carried>;
    /// Whether its refusal reaches the package's outcome (some forms answer only that the
    /// message was delivered; the read-back then shows the value unapplied).
    fn reports_refusal(&self) -> bool;
    /// It loses power and starts again.
    fn restart(&self);
}

/// Builds one write of `value` for the package's point, as request `id` carrying `fence`.
pub type Make<'a> = &'a (dyn Fn(&str, i64, FencePair) -> NativeWrite + Sync);

fn pair(generation: u64, sequence: u64) -> FencePair {
    FencePair {
        generation,
        sequence,
    }
}

fn refused(controller: &dyn Controller, outcome: &WriteOutcome) {
    if controller.reports_refusal() {
        assert!(
            !matches!(outcome, WriteOutcome::Accepted(_)),
            "a refused write is not reported accepted: {outcome:?}"
        );
    }
}

/// Commissioning: after `value` is written under `pair`, the same value sent as a stale write
/// (a pair below, another request) reaches the controller and is refused by it, in words a
/// gateway can read ([`Refusal::Stale`]) when the form reports refusals; nothing is applied.
pub async fn stale_refused(
    driver: &mut dyn WriteDriver,
    controller: &dyn Controller,
    make: Make<'_>,
    value: i64,
    pair: FencePair,
) {
    let before = controller.applied();
    assert!(matches!(
        driver.write(&make("commission", value, pair)).await,
        WriteOutcome::Accepted(_)
    ));
    let first = controller.carried().map(|c| c.request);
    let stale = FencePair {
        generation: pair.generation.saturating_sub(1),
        sequence: u64::MAX,
    };
    let outcome = driver.stale(&make("commission-stale", value, stale)).await;
    let carried = controller.carried();
    assert_eq!(
        carried.map(|c| c.fence),
        Some(stale),
        "the stale write reached the controller"
    );
    assert!(
        carried.is_some_and(|c| Some(c.request) != first && c.request != SEED_TAG),
        "under its own request's tag"
    );
    if controller.reports_refusal() {
        assert_eq!(outcome, WriteOutcome::Refused(Refusal::Stale));
    }
    let mut expected = before;
    expected.push(value);
    assert_eq!(
        controller.applied(),
        expected,
        "the stale write is not applied"
    );
}

/// A conditional write: the point holds `holds`; `values` are three other distinct values. The
/// controller applies a write only while the point holds what it expects.
pub async fn conditional(
    driver: &mut dyn WriteDriver,
    controller: &dyn Controller,
    make: Make<'_>,
    holds: i64,
    values: [i64; 3],
    start: FencePair,
) {
    assert!(
        driver.conditional(),
        "the profile declares a conditional write"
    );
    let [a, b, c] = values;
    let next = |n: u64| FencePair {
        generation: start.generation,
        sequence: start.sequence + n,
    };
    let before = controller.applied();
    let first = make("expects-start", a, next(0)).with_expect(Expected::new(holds, 0.0));
    assert!(matches!(
        driver.write(&first).await,
        WriteOutcome::Accepted(_)
    ));
    // The point holds a: a write expecting a is applied.
    let holds = make("expects-a", b, next(1)).with_expect(Expected::new(a, 0.0));
    assert!(matches!(
        driver.write(&holds).await,
        WriteOutcome::Accepted(_)
    ));
    // It holds b now: a write still expecting a is refused as moved, nothing applied.
    let moved = make("expects-a-again", c, next(2)).with_expect(Expected::new(a, 0.0));
    let outcome = driver.write(&moved).await;
    if controller.reports_refusal() {
        assert_eq!(outcome, WriteOutcome::Refused(Refusal::Moved));
    }
    let mut applied = before;
    applied.extend([a, b]);
    assert_eq!(
        controller.applied(),
        applied,
        "a moved point is not written"
    );
    // The refused write took no pair: the next one, expecting b, is applied under that pair.
    let again = make("expects-b", c, next(2)).with_expect(Expected::new(b, 0.0));
    assert!(matches!(
        driver.write(&again).await,
        WriteOutcome::Accepted(_)
    ));
    applied.push(c);
    assert_eq!(controller.applied(), applied);
}

/// The fenced cases. `values` are four distinct values the point can hold.
pub async fn fenced(
    driver: &mut dyn WriteDriver,
    controller: &dyn Controller,
    make: Make<'_>,
    values: [i64; 4],
) {
    let Fencing::Fenced { form, keeps } = driver.fencing() else {
        panic!("the point's profile names a fence form, so the driver declares it");
    };
    assert!(!form.is_empty());
    let [a, b, c, d] = values;
    let Some(timeout) = WriteTimeout::from_millis(5_000) else {
        panic!("a valid budget");
    };
    let mut next = 1;
    if keeps == Keeps::Reseed {
        // A new controller forgets until the lease holder seeds it.
        let outcome = driver.write(&make("unseeded", a, pair(2, next))).await;
        assert!(controller.applied().is_empty(), "nothing before the seed");
        refused(controller, &outcome);
        // Every request takes the next sequence, the seed too.
        assert!(matches!(
            driver.reseed(pair(2, next + 1), timeout).await,
            WriteOutcome::Accepted(_)
        ));
        next += 2;
    }
    // Carried: the pair, the request and the value in one request.
    let first = pair(2, next);
    assert!(matches!(
        driver.write(&make("first", a, first)).await,
        WriteOutcome::Accepted(_)
    ));
    assert_eq!(controller.applied(), vec![a]);
    assert!(
        controller
            .carried()
            .is_some_and(|c| c.fence == first && c.value == a && c.request != SEED_TAG),
        "{:?}",
        controller.carried()
    );
    // Stale: an older box, then the same pair for another request.
    let outcome = driver.write(&make("old-box", b, pair(1, 99))).await;
    refused(controller, &outcome);
    let outcome = driver.write(&make("same-pair", b, first)).await;
    refused(controller, &outcome);
    assert_eq!(
        controller.applied(),
        vec![a],
        "stale writes are not applied"
    );
    // Duplicate: the same request again is answered, applied once.
    let outcome = driver.write(&make("first", a, first)).await;
    if controller.reports_refusal() {
        assert!(matches!(outcome, WriteOutcome::Accepted(_)), "{outcome:?}");
    }
    assert_eq!(controller.applied(), vec![a], "a retry is applied once");
    // The same request under a higher pair is still that request: answered, applied once.
    let outcome = driver.write(&make("first", a, pair(2, next + 50))).await;
    if controller.reports_refusal() {
        assert!(matches!(outcome, WriteOutcome::Accepted(_)), "{outcome:?}");
    }
    assert_eq!(
        controller.applied(),
        vec![a],
        "a retry is applied once, whatever its pair"
    );
    // A newer write, then a delayed copy of the first one: refused.
    let newer = pair(2, next + 1);
    assert!(matches!(
        driver.write(&make("newer", c, newer)).await,
        WriteOutcome::Accepted(_)
    ));
    let outcome = driver.write(&make("first", a, first)).await;
    refused(controller, &outcome);
    assert_eq!(controller.applied(), vec![a, c]);
    // Restart.
    controller.restart();
    let after = pair(2, next + 2);
    match keeps {
        Keeps::Reseed => {
            let outcome = driver.write(&make("after-restart", d, after)).await;
            assert_eq!(controller.applied(), vec![a, c], "nothing until re-seeded");
            if controller.reports_refusal() {
                assert!(
                    matches!(
                        outcome,
                        WriteOutcome::NotSent(NotSentReason::Reseed)
                            | WriteOutcome::Rejected(_)
                            | WriteOutcome::Refused(_)
                    ),
                    "{outcome:?}"
                );
            }
            assert!(matches!(
                driver.reseed(pair(2, next + 3), timeout).await,
                WriteOutcome::Accepted(_)
            ));
            let reseeded = pair(2, next + 4);
            assert!(matches!(
                driver.write(&make("after-restart", d, reseeded)).await,
                WriteOutcome::Accepted(_)
            ));
            assert_eq!(controller.applied(), vec![a, c, d]);
        }
        Keeps::Retentive => {
            let outcome = driver
                .write(&make("old-after-restart", d, pair(1, 1)))
                .await;
            refused(controller, &outcome);
            assert_eq!(controller.applied(), vec![a, c], "it remembers its pair");
            assert!(matches!(
                driver.write(&make("after-restart", d, after)).await,
                WriteOutcome::Accepted(_)
            ));
            assert_eq!(controller.applied(), vec![a, c, d]);
        }
    }
}

/// The unfenced case: the driver says so, with a reason.
pub fn unfenced(driver: &dyn WriteDriver) {
    let Fencing::Unfenced { reason } = driver.fencing() else {
        panic!("a point without a fence form declares itself unfenced");
    };
    assert!(!reason.trim().is_empty(), "with a reason");
}
