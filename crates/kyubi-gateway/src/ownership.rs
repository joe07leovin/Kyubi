//! Who owns a point, checked at the gateway (docs/designs/write-ownership.md, sections 4, 6-10):
//! the owner and hold gate, the handshake's permissive, compare before write, the judgement of a
//! new reading against what Kyubi wrote (another writer, or the controller's own declared
//! behaviour), and the bounded window of an unfenced write. Pure: the runtime hands in the
//! sealed trust, the readings and the clock, and seals what these decide.
use kyubi_command_contract::command::{CommandObservation, CommandRefusal, value};
use kyubi_command_contract::write::Fencing;
use kyubi_core::{PayloadEncoding, QualityClass, TimestampMs};
use kyubi_security::approval::ownership::CommissionResult;
use kyubi_security::approval::policy::{Behaviour, Owner, PointOwner};
use kyubi_security::approval::trust::TrustState;

/// Whether Kyubi may write `alias` now, by its owner and its hold.
///
/// # Errors
/// The refusal: another writer owns it, it is held, or the policy names no owner.
pub(crate) fn owner_gate(state: &TrustState, alias: &str) -> Result<(), CommandRefusal> {
    let owner = state
        .policy()
        .and_then(|p| p.owner_of(alias))
        .ok_or(CommandRefusal::NotAllowlisted)?;
    if owner.owner == Owner::OtherWriter {
        return Err(CommandRefusal::OtherWriterOwns);
    }
    if state.ownership().hold(alias).is_some() {
        return Err(CommandRefusal::PointHeld);
    }
    Ok(())
}

/// A fenced point takes writes only once commissioned (write-ownership.md, 11): its controller
/// refused one deliberately stale write (proven), or it was shown not to (its writes then go as
/// unfenced, assumed). An unfenced point has nothing to commission.
///
/// # Errors
/// [`CommandRefusal::NotCommissioned`] for a fenced point never commissioned.
pub(crate) fn commissioned_gate(
    state: &TrustState,
    alias: &str,
    fencing: &Fencing,
) -> Result<(), CommandRefusal> {
    match (fencing, state.ownership().commission(alias)) {
        (Fencing::Unfenced { .. }, _) => Ok(()),
        (Fencing::Fenced { .. }, Some(c)) if c.result != CommissionResult::NotDone => Ok(()),
        (Fencing::Fenced { .. }, _) => Err(CommandRefusal::NotCommissioned),
    }
}

/// How a write to `alias` proves itself: its package's declaration, except that a fenced point
/// whose commissioning showed the controller took a stale write is unfenced, with that reason.
pub(crate) fn proof_of(state: &TrustState, alias: &str, fencing: Fencing) -> Fencing {
    match (&fencing, state.ownership().commission(alias)) {
        (Fencing::Fenced { .. }, Some(c)) if c.result == CommissionResult::NotProven => {
            Fencing::Unfenced {
                reason: format!("commissioning: {}", c.words),
            }
        }
        _ => fencing,
    }
}

/// A handshake point's permissive: read within its age window, of good quality, and true.
///
/// # Errors
/// [`CommandRefusal::PermissiveOff`] otherwise.
pub(crate) fn permissive_gate(
    owner: &Owner,
    permissive: Option<&CommandObservation>,
    now: TimestampMs,
) -> Result<(), CommandRefusal> {
    let Owner::Handshake { age_ms, .. } = owner else {
        return Ok(());
    };
    if permissive_on(permissive, *age_ms, now) {
        Ok(())
    } else {
        Err(CommandRefusal::PermissiveOff)
    }
}

/// Whether a permissive reading says yes now: good, within `age_ms`, true.
pub(crate) fn permissive_on(
    permissive: Option<&CommandObservation>,
    age_ms: u32,
    now: TimestampMs,
) -> bool {
    permissive.is_some_and(|p| {
        let age = i128::from(now.get()) - i128::from(p.at.get());
        p.quality == Some(QualityClass::Good)
            && (0..=i128::from(age_ms)).contains(&age)
            && p.value == 1
    })
}

/// Compare before write (section 6): the value the approval was judged against is still there,
/// within the point's one tolerance.
///
/// # Errors
/// [`CommandRefusal::ValueMoved`] when it moved; [`CommandRefusal::ObservationUnavailable`]
/// when either reading is missing.
pub(crate) fn compare_before_write(
    encoding: PayloadEncoding,
    approved: Option<&CommandObservation>,
    current: Option<&CommandObservation>,
    tolerance: f64,
) -> Result<(), CommandRefusal> {
    let (Some(approved), Some(current)) = (approved, current) else {
        return Err(CommandRefusal::ObservationUnavailable);
    };
    if value::within(encoding, current.value, approved.value, tolerance) {
        Ok(())
    } else {
        Err(CommandRefusal::ValueMoved)
    }
}

/// What a new reading of a point Kyubi writes is judged against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Expect {
    /// Kyubi's own command is on its way: from `baseline` to `target`, sent at `since`.
    InFlight {
        /// The reading the write started from.
        baseline: f64,
        /// Kyubi's value.
        target: f64,
        /// When the write started, UTC ms.
        since: TimestampMs,
    },
    /// Nothing on its way; Kyubi last wrote `written`.
    Idle {
        /// Kyubi's last value read back.
        written: f64,
    },
}

/// Whether `reading` (at `at`) is another writer's: it is none of Kyubi's values (within the
/// one tolerance) and lies outside every behaviour the policy declares for the point. A change
/// inside the tolerance (and so inside the deadband) is never another writer.
pub(crate) fn another_writer(
    expect: Expect,
    reading: f64,
    at: TimestampMs,
    owner: &PointOwner,
    pv: Option<f64>,
    tolerance: f64,
) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= tolerance;
    let (from, target, since) = match expect {
        Expect::InFlight {
            baseline,
            target,
            since,
        } => (baseline, target, Some(since)),
        Expect::Idle { written } => (written, written, None),
    };
    if near(reading, from) || near(reading, target) {
        return false;
    }
    !owner.behaviours.iter().any(|behaviour| match behaviour {
        Behaviour::Clamp { minimum, maximum } => near(reading, target.clamp(minimum.0, maximum.0)),
        Behaviour::Ramp { per_second } => {
            // On its way from the old value to Kyubi's, no faster than the ramp allows.
            let (low, high) = (from.min(target), from.max(target));
            let elapsed = since.map_or(0.0, |s| {
                #[expect(clippy::cast_precision_loss, reason = "milliseconds of one write")]
                let ms = at.get().saturating_sub(s.get()).max(0) as f64;
                ms / 1000.0
            });
            reading >= low - tolerance
                && reading <= high + tolerance
                && (reading - from).abs() <= per_second.0 * elapsed + tolerance
        }
        Behaviour::Tracking { within } => pv.is_some_and(|pv| (reading - pv).abs() <= within.0),
    })
}

/// How long after a take-over an older box's write to an unfenced point could still land: the
/// witness's clock drift (skew) and the socket deadline after which the write is abandoned and
/// its connection closed. The lease's monotonic margin covers both (the margin rule refuses a
/// start that does not), so this is what the receipt names as assumed, not proven.
pub(crate) fn unfenced_window_ms(drift_ms: u64, write_timeout_ms: u32) -> u64 {
    drift_ms.saturating_add(u64::from(write_timeout_ms))
}

/// The words a receipt carries for an unfenced write.
pub(crate) fn assumed(window_ms: u64, reason: &str) -> String {
    format!(
        "assumed, not proven: {reason}; an older box's write could still land within {window_ms} ms, until this box's first write or re-seed of the point"
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_security::approval::policy::{Bound, OnDrop};

    fn owner(behaviours: Vec<Behaviour>) -> PointOwner {
        PointOwner {
            target: "speed".into(),
            owner: Owner::Kyubi,
            behaviours,
        }
    }

    fn reading(value: i64, at: i64) -> CommandObservation {
        let mut o = kyubi_command_contract::testing::observation();
        o.value = value;
        o.at = TimestampMs::new(at);
        o
    }

    #[test]
    fn a_supervisory_write_during_kyubis_command_is_another_writer() {
        let expect = Expect::InFlight {
            baseline: 10.0,
            target: 20.0,
            since: TimestampMs::new(1_000),
        };
        let plain = owner(Vec::new());
        assert!(!another_writer(
            expect,
            10.0,
            TimestampMs::new(1_100),
            &plain,
            None,
            0.0
        ));
        assert!(!another_writer(
            expect,
            20.0,
            TimestampMs::new(1_100),
            &plain,
            None,
            0.0
        ));
        assert!(another_writer(
            expect,
            35.0,
            TimestampMs::new(1_100),
            &plain,
            None,
            0.0
        ));
        // Idle: Kyubi's value moved by someone else.
        let idle = Expect::Idle { written: 20.0 };
        assert!(another_writer(
            idle,
            21.0,
            TimestampMs::new(5_000),
            &plain,
            None,
            0.0
        ));
    }

    #[test]
    fn a_change_inside_the_tolerance_is_no_other_writer() {
        let idle = Expect::Idle { written: 20.0 };
        let plain = owner(Vec::new());
        assert!(!another_writer(
            idle,
            20.4,
            TimestampMs::new(1),
            &plain,
            None,
            0.5
        ));
        assert!(another_writer(
            idle,
            20.6,
            TimestampMs::new(1),
            &plain,
            None,
            0.5
        ));
    }

    #[test]
    fn tracking_and_clamp_within_their_bounds_are_not_flagged() {
        let expect = Expect::InFlight {
            baseline: 10.0,
            target: 120.0,
            since: TimestampMs::new(0),
        };
        let clamped = owner(vec![Behaviour::Clamp {
            minimum: Bound(0.0),
            maximum: Bound(100.0),
        }]);
        assert!(!another_writer(
            expect,
            100.0,
            TimestampMs::new(1),
            &clamped,
            None,
            0.0
        ));
        assert!(another_writer(
            expect,
            90.0,
            TimestampMs::new(1),
            &clamped,
            None,
            0.0
        ));
        let tracking = owner(vec![Behaviour::Tracking { within: Bound(2.0) }]);
        let idle = Expect::Idle { written: 50.0 };
        assert!(!another_writer(
            idle,
            61.0,
            TimestampMs::new(1),
            &tracking,
            Some(60.0),
            0.0
        ));
        assert!(another_writer(
            idle,
            70.0,
            TimestampMs::new(1),
            &tracking,
            Some(60.0),
            0.0
        ));
        assert!(another_writer(
            idle,
            61.0,
            TimestampMs::new(1),
            &tracking,
            None,
            0.0
        ));
        let ramp = owner(vec![Behaviour::Ramp {
            per_second: Bound(10.0),
        }]);
        let up = Expect::InFlight {
            baseline: 0.0,
            target: 100.0,
            since: TimestampMs::new(0),
        };
        assert!(!another_writer(
            up,
            20.0,
            TimestampMs::new(2_000),
            &ramp,
            None,
            0.0
        ));
        assert!(
            another_writer(up, 50.0, TimestampMs::new(2_000), &ramp, None, 0.0),
            "faster than the ramp"
        );
        assert!(
            another_writer(up, -5.0, TimestampMs::new(2_000), &ramp, None, 0.0),
            "the other way"
        );
    }

    #[test]
    fn the_permissive_must_be_true_good_and_fresh() {
        let handshake = Owner::Handshake {
            permissive: "pump-1/remote".into(),
            age_ms: 1_000,
            on_drop: OnDrop::Record,
        };
        let now = TimestampMs::new(10_000);
        assert!(permissive_gate(&handshake, Some(&reading(1, 9_500)), now).is_ok());
        assert_eq!(
            permissive_gate(&handshake, Some(&reading(0, 9_500)), now),
            Err(CommandRefusal::PermissiveOff)
        );
        assert_eq!(
            permissive_gate(&handshake, Some(&reading(1, 8_000)), now),
            Err(CommandRefusal::PermissiveOff),
            "too old"
        );
        assert_eq!(
            permissive_gate(&handshake, None, now),
            Err(CommandRefusal::PermissiveOff)
        );
        assert!(permissive_gate(&Owner::Kyubi, None, now).is_ok());
    }

    #[test]
    fn compare_before_write_uses_the_one_tolerance() {
        let e = PayloadEncoding::I16Be;
        let approved = reading(100, 1);
        assert!(compare_before_write(e, Some(&approved), Some(&reading(100, 2)), 0.0).is_ok());
        assert_eq!(
            compare_before_write(e, Some(&approved), Some(&reading(101, 2)), 0.0),
            Err(CommandRefusal::ValueMoved)
        );
        assert!(compare_before_write(e, Some(&approved), Some(&reading(101, 2)), 1.0).is_ok());
        assert_eq!(
            compare_before_write(e, None, Some(&reading(101, 2)), 1.0),
            Err(CommandRefusal::ObservationUnavailable)
        );
    }

    #[test]
    fn the_unfenced_window_is_skew_plus_the_socket_deadline() {
        assert_eq!(unfenced_window_ms(500, 2_000), 2_500);
        assert!(assumed(2_500, "no fence form").contains("2500 ms"));
    }
}
