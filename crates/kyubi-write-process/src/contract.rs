//! The one fence contract every write-capable package passes (docs/designs/write-ownership.md,
//! section 5), run against the package's own driver and its fence form's simulator:
//!
//! - **carried**: the pair, the request id and the value arrive in the one request;
//! - **stale refused**: a lower pair, or the same pair for another request, is not applied, also
//!   when it is a delayed copy of an older request arriving after a newer write;
//! - **duplicate idempotent**: the last request again is answered and applied once;
//! - **restart**: a controller that forgets is re-seeded before it takes writes; one that keeps
//!   its pair still refuses an older one after its restart;
//! - **unfenced declared**: a point without a form says so, with a reason.
#![allow(
    clippy::missing_panics_doc,
    reason = "a test suite: a failed case panics"
)]
use crate::fence::request_tag;
use kyubi_command_contract::write::{
    FencePair, Fencing, Keeps, NativeWrite, NotSentReason, WriteDriver, WriteOutcome, WriteTimeout,
};

/// What one request carried to the controller, as the controller read it from that request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Carried {
    /// The pair.
    pub fence: FencePair,
    /// The request's tag ([`request_tag`]).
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
    assert_eq!(
        controller.carried(),
        Some(Carried {
            fence: first,
            request: request_tag("first"),
            value: a,
        })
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
                        WriteOutcome::NotSent(NotSentReason::Reseed) | WriteOutcome::Rejected(_)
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
