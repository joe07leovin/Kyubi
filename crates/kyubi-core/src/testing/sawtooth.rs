//! The sawtooth integrity oracle (ADR 0013, M2b step 2).
//!
//! A sawtooth channel carries a counter that rises by a fixed step per
//! value and wraps. Every value is predictable from the one before, so a
//! replayed log of such a channel can be checked exactly:
//!
//! - record numbers rise, and no value repeats (no duplicates);
//! - values never decrease, except an exact wrap, or a reset right after a
//!   gap when [`Resets::AfterGap`] allows it;
//! - every jump larger than one step has a gap record between the two
//!   values that spans it: one that starts at or before the earlier value;
//! - no gap sits between two values that follow each other exactly.
//!
//! Pure: it reads records, any source's, from any log. Chaos and soak runs
//! (ADR 0013) check their replayed logs with it; so will the secondary source source.
//!
//! [`ViolationKind::Duplicate`] holds for sawtooth channels only. On other
//! signals a value may repeat legitimately (a polled source reads the same
//! value again; source reports a status change with an unchanged value), so
//! a repeat is no fault there and this oracle is not meant for them.

use std::fmt;

use crate::channel::{ChannelId, PayloadEncoding};
use crate::gap::DataGap;
use crate::id::SeqId;
use crate::reading::{QualityClass, RawReading};
use crate::record::Record;
use crate::time::TimestampMs;

/// What a channel's counter does: its step, its wrap, and whether it may
/// restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sawtooth {
    /// How much the counter rises per value. At least 1.
    pub step: u64,
    /// Where it wraps, if it does.
    pub wrap: Option<Wrap>,
    /// Whether it may start again from a lower value.
    pub resets: Resets,
}

/// After `max` the counter goes on at `min`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wrap {
    /// The lowest value.
    pub min: i128,
    /// The highest value.
    pub max: i128,
}

/// Whether a counter may start again lower down, as a server restart does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resets {
    /// Never: every decrease that is not a wrap is a violation.
    Never,
    /// Only right after a gap, which covers the values lost with it.
    AfterGap,
}

impl Sawtooth {
    /// A counter rising by one that never wraps or resets in the run, as
    /// `opc-plc`'s `StepUp` (a UInt32 that would take 13 years to wrap at
    /// its 100 ms rate).
    pub const fn counter() -> Self {
        Self {
            step: 1,
            wrap: None,
            resets: Resets::Never,
        }
    }

    /// Checks `channel`'s values among `records`, given in log order with
    /// their record numbers. Other channels' records are skipped.
    pub fn check<'a>(
        &self,
        channel: ChannelId,
        records: impl IntoIterator<Item = (SeqId, &'a Record)>,
    ) -> SawtoothReport {
        let step = i128::from(self.step.max(1));
        let mut report = SawtoothReport::default();
        let mut last_seq: Option<SeqId> = None;
        // The last value, and the gaps since it.
        let mut last: Option<Value> = None;
        let mut gaps: Vec<(SeqId, &DataGap)> = Vec::new();

        for (seq, record) in records {
            if let Some(previous) = last_seq
                && seq <= previous
            {
                report.violation(seq, ViolationKind::OutOfSequence { previous });
            }
            last_seq = Some(seq);
            match record {
                Record::DataGap(gap) if gap.channel == channel => {
                    report.gaps += 1;
                    gaps.push((seq, gap));
                }
                Record::RawPayload(reading) if reading.channel.id() == channel => {
                    let Some(value) = integer(reading) else {
                        if !reading
                            .source_quality
                            .is_some_and(|q| q.class != QualityClass::Good)
                        {
                            report.violation(
                                seq,
                                ViolationKind::NotAnInteger {
                                    encoding: reading.channel.encoding,
                                },
                            );
                            continue;
                        }
                        // A reading the source marked not Good, with no
                        // value: present, at the value expected next.
                        report.values += 1;
                        report.valueless += 1;
                        if let Some(before) = last {
                            let now = Value {
                                seq,
                                value: self.next_after(before.value, step),
                                t_wall: reading.t_wall,
                            };
                            self.compare(&mut report, step, before, now, &gaps);
                            last = Some(now);
                        }
                        gaps.clear();
                        continue;
                    };
                    report.values += 1;
                    let now = Value {
                        seq,
                        value,
                        t_wall: reading.t_wall,
                    };
                    if let Some(before) = last {
                        self.compare(&mut report, step, before, now, &gaps);
                    }
                    last = Some(now);
                    gaps.clear();
                }
                _ => {}
            }
        }
        report
    }

    /// The value one step after `value`, wrapping if the counter does.
    fn next_after(&self, value: i128, step: i128) -> i128 {
        match self.wrap {
            Some(w) if value + step > w.max => w.min + (value + step - w.max - 1),
            _ => value + step,
        }
    }

    /// Checks one value against the one before it and the gaps between.
    fn compare(
        &self,
        report: &mut SawtoothReport,
        step: i128,
        before: Value,
        now: Value,
        gaps: &[(SeqId, &DataGap)],
    ) {
        let (from, to) = (before.value, now.value);
        let spanning = gaps.iter().any(|(_, g)| g.last_seen <= before.t_wall);
        // How far the counter went forward, if it did.
        let forward = if to > from {
            Some(to - from)
        } else {
            self.wrap
                .filter(|w| from <= w.max && to >= w.min && to < from)
                .map(|w| (w.max - from) + (to - w.min) + 1)
        };
        let wrapped = to < from && forward.is_some();
        match forward {
            _ if to == from => report.violation(
                now.seq,
                ViolationKind::Duplicate {
                    value: to,
                    previous: before.seq,
                },
            ),
            Some(d) if d == step => {
                report.wraps += usize::from(wrapped);
                if let Some(&(gap, _)) = gaps.first() {
                    report.violation(
                        gap,
                        ViolationKind::GapWithoutMissingValues {
                            before: before.seq,
                            after: now.seq,
                        },
                    );
                }
            }
            Some(d) if d % step != 0 => report.violation(
                now.seq,
                ViolationKind::OffStep {
                    from,
                    to,
                    previous: before.seq,
                },
            ),
            Some(d) if spanning => {
                report.wraps += usize::from(wrapped);
                report.covered_jumps += 1;
                report.missing += usize::try_from(d / step - 1).unwrap_or(usize::MAX);
            }
            Some(d) => report.violation(
                now.seq,
                ViolationKind::UncoveredJump {
                    from,
                    to,
                    missing: d / step - 1,
                    previous: before.seq,
                },
            ),
            None if self.resets == Resets::AfterGap && spanning => report.resets += 1,
            None => report.violation(
                now.seq,
                ViolationKind::Decrease {
                    from,
                    to,
                    previous: before.seq,
                },
            ),
        }
    }
}

/// A value of the channel, where it is in the log.
#[derive(Debug, Clone, Copy)]
struct Value {
    seq: SeqId,
    value: i128,
    t_wall: TimestampMs,
}

/// The reading's payload as an integer, for the integer encodings.
fn integer(reading: &RawReading) -> Option<i128> {
    let b = reading.payload.as_bytes();
    Some(match reading.channel.encoding {
        PayloadEncoding::U8 => i128::from(u8::from_be_bytes(b.try_into().ok()?)),
        PayloadEncoding::I8 => i128::from(i8::from_be_bytes(b.try_into().ok()?)),
        PayloadEncoding::U16Be => i128::from(u16::from_be_bytes(b.try_into().ok()?)),
        PayloadEncoding::I16Be => i128::from(i16::from_be_bytes(b.try_into().ok()?)),
        PayloadEncoding::U32Be => i128::from(u32::from_be_bytes(b.try_into().ok()?)),
        PayloadEncoding::I32Be => i128::from(i32::from_be_bytes(b.try_into().ok()?)),
        PayloadEncoding::U64Be => i128::from(u64::from_be_bytes(b.try_into().ok()?)),
        PayloadEncoding::I64Be => i128::from(i64::from_be_bytes(b.try_into().ok()?)),
        _ => return None,
    })
}

/// What the oracle found: counts, and every violation with its record
/// number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SawtoothReport {
    /// Values of the channel.
    pub values: usize,
    /// Gap records of the channel.
    pub gaps: usize,
    /// Jumps covered by a gap.
    pub covered_jumps: usize,
    /// Values missing inside those jumps.
    pub missing: usize,
    /// Exact wraps.
    pub wraps: usize,
    /// Restarts after a gap, where [`Resets::AfterGap`] allows them.
    pub resets: usize,
    /// Readings the source marked not Good that carry no value (a Bad
    /// status with an empty Variant): counted as present, at the value
    /// expected next.
    pub valueless: usize,
    /// Everything that breaks the rules, in log order.
    pub violations: Vec<Violation>,
}

impl SawtoothReport {
    /// No violations.
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    /// Panics with the whole report unless it is clean.
    #[track_caller]
    ///
    /// # Panics
    /// A reading violates the expected sawtooth integrity constraints.
    pub fn assert_clean(&self) {
        assert!(self.is_clean(), "sawtooth integrity violated:\n{self}");
    }

    fn violation(&mut self, at: SeqId, kind: ViolationKind) {
        self.violations.push(Violation { at, kind });
    }
}

impl fmt::Display for SawtoothReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} values ({} without a value), {} gaps, {} covered jumps ({} values missing), {} wraps, {} resets, {} violations",
            self.values,
            self.valueless,
            self.gaps,
            self.covered_jumps,
            self.missing,
            self.wraps,
            self.resets,
            self.violations.len()
        )?;
        for v in &self.violations {
            writeln!(f, "  {v}")?;
        }
        Ok(())
    }
}

/// One broken rule, at a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The record it was found at.
    pub at: SeqId,
    /// What is wrong.
    pub kind: ViolationKind,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "record {}: {}", self.at, self.kind)
    }
}

/// The rules a sawtooth log can break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViolationKind {
    /// The record number does not rise: the log is out of order.
    OutOfSequence {
        /// The record number before it.
        previous: SeqId,
    },
    /// The channel's payload is not an integer encoding.
    NotAnInteger {
        /// The channel's encoding.
        encoding: PayloadEncoding,
    },
    /// The same value as the one before. A fault on a sawtooth channel
    /// only; see the module docs.
    Duplicate {
        /// The value.
        value: i128,
        /// The record of the value before.
        previous: SeqId,
    },
    /// A lower value that is neither a wrap nor an allowed reset: reordered
    /// values, or an unexpected restart.
    Decrease {
        /// The value before.
        from: i128,
        /// This value.
        to: i128,
        /// The record of the value before.
        previous: SeqId,
    },
    /// A rise that is not a whole number of steps.
    OffStep {
        /// The value before.
        from: i128,
        /// This value.
        to: i128,
        /// The record of the value before.
        previous: SeqId,
    },
    /// Values missing with no gap spanning them: lost silently.
    UncoveredJump {
        /// The value before.
        from: i128,
        /// This value.
        to: i128,
        /// How many values are missing.
        missing: i128,
        /// The record of the value before.
        previous: SeqId,
    },
    /// A gap between two values that follow each other exactly: nothing
    /// was missing.
    GapWithoutMissingValues {
        /// The record of the value before.
        before: SeqId,
        /// The record of the value after.
        after: SeqId,
    },
}

impl fmt::Display for ViolationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfSequence { previous } => {
                write!(f, "record number not above {previous}")
            }
            Self::NotAnInteger { encoding } => {
                write!(f, "payload is not an integer ({})", encoding.name())
            }
            Self::Duplicate { value, previous } => {
                write!(f, "duplicate value {value} (also record {previous})")
            }
            Self::Decrease { from, to, previous } => {
                write!(f, "decrease {from} -> {to} after record {previous}")
            }
            Self::OffStep { from, to, previous } => {
                write!(f, "off-step rise {from} -> {to} after record {previous}")
            }
            Self::UncoveredJump {
                from,
                to,
                missing,
                previous,
            } => write!(
                f,
                "jump {from} -> {to} ({missing} missing) after record {previous}, no gap spans it"
            ),
            Self::GapWithoutMissingValues { before, after } => write!(
                f,
                "gap between records {before} and {after}, whose values follow exactly"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::{ChannelAddress, DeviceId, SourceChannel};
    use crate::gap::GapCause;
    use crate::reading::Payload;
    use crate::time::{MonoNs, RunId};

    fn channel(address: &str) -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new(address).unwrap(),
            encoding: PayloadEncoding::U32Be,
        }
    }

    fn step_up() -> SourceChannel {
        channel("ns=3;s=StepUp")
    }

    /// A log being written: readings of `value` at 100 ms apart, and gaps
    /// from the last reading.
    #[derive(Default)]
    struct Log {
        records: Vec<Record>,
        t: i64,
    }

    impl Log {
        fn values(mut self, values: impl IntoIterator<Item = u32>) -> Self {
            for v in values {
                self.t += 100;
                self.records.push(reading(&step_up(), v, self.t));
            }
            self
        }

        fn gap(mut self) -> Self {
            self.records.push(Record::DataGap(DataGap {
                channel: step_up().id(),
                cause: GapCause::Disconnected,
                last_seen: TimestampMs::new(self.t),
                detected_at: TimestampMs::new(self.t + 50),
                lost: None,
            }));
            self
        }

        fn record(mut self, record: Record) -> Self {
            self.records.push(record);
            self
        }

        fn check(&self, sawtooth: Sawtooth) -> SawtoothReport {
            let numbered: Vec<(SeqId, &Record)> = self
                .records
                .iter()
                .enumerate()
                .map(|(i, r)| (seq(i as u64 + 1), r))
                .collect();
            sawtooth.check(step_up().id(), numbered)
        }
    }

    fn reading(channel: &SourceChannel, value: u32, t: i64) -> Record {
        Record::RawPayload(RawReading {
            channel: channel.clone(),
            payload: Payload::from(value.to_be_bytes().to_vec()),
            run: RunId::new(1),
            t_wall: TimestampMs::new(t),
            t_mono: MonoNs::new(u64::try_from(t).unwrap() * 1_000_000),
            t_origin: None,
            source_id: None,
            source_quality: None,
            late: None,
        })
    }

    fn seq(n: u64) -> SeqId {
        SeqId::new(n).unwrap()
    }

    fn kinds(report: &SawtoothReport) -> Vec<(u64, ViolationKind)> {
        report
            .violations
            .iter()
            .map(|v| (v.at.get(), v.kind.clone()))
            .collect()
    }

    #[test]
    fn a_clean_run_passes_and_is_counted() {
        let report = Log::default().values(10..20).check(Sawtooth::counter());
        report.assert_clean();
        assert_eq!(report.values, 10);
        assert_eq!(report.gaps, 0);
    }

    #[test]
    fn a_dropped_value_is_an_uncovered_jump() {
        // Records 1..=4: 10, 11, 13, 14.
        let report = Log::default()
            .values([10, 11, 13, 14])
            .check(Sawtooth::counter());
        assert_eq!(
            kinds(&report),
            vec![(
                3,
                ViolationKind::UncoveredJump {
                    from: 11,
                    to: 13,
                    missing: 1,
                    previous: seq(2)
                }
            )]
        );
        assert!(report.to_string().contains("record 3: jump 11 -> 13"));
    }

    #[test]
    fn a_duplicate_is_found() {
        let report = Log::default()
            .values([10, 11, 11, 12])
            .check(Sawtooth::counter());
        assert_eq!(
            kinds(&report),
            vec![(
                3,
                ViolationKind::Duplicate {
                    value: 11,
                    previous: seq(2)
                }
            )]
        );
    }

    #[test]
    fn reordered_values_are_found() {
        // 10, 12, 11, 13: the swap shows as a jump, then a decrease.
        let report = Log::default()
            .values([10, 12, 11, 13])
            .check(Sawtooth::counter());
        assert_eq!(
            kinds(&report),
            vec![
                (
                    2,
                    ViolationKind::UncoveredJump {
                        from: 10,
                        to: 12,
                        missing: 1,
                        previous: seq(1)
                    }
                ),
                (
                    3,
                    ViolationKind::Decrease {
                        from: 12,
                        to: 11,
                        previous: seq(2)
                    }
                ),
                (
                    4,
                    ViolationKind::UncoveredJump {
                        from: 11,
                        to: 13,
                        missing: 1,
                        previous: seq(3)
                    }
                ),
            ]
        );
    }

    #[test]
    fn a_jump_spanned_by_a_gap_passes() {
        let report = Log::default()
            .values([10, 11])
            .gap()
            .gap()
            .values([15, 16])
            .check(Sawtooth::counter());
        report.assert_clean();
        assert_eq!(
            (report.gaps, report.covered_jumps, report.missing),
            (2, 1, 3)
        );
    }

    #[test]
    fn a_gap_that_starts_after_the_last_value_does_not_span_the_jump() {
        let late_gap = Record::DataGap(DataGap {
            channel: step_up().id(),
            cause: GapCause::Overflow,
            last_seen: TimestampMs::new(150),
            detected_at: TimestampMs::new(160),
            lost: None,
        });
        let report = Log::default()
            .values([10])
            .record(late_gap)
            .values([12])
            .check(Sawtooth::counter());
        assert!(matches!(
            kinds(&report)[..],
            [(3, ViolationKind::UncoveredJump { missing: 1, .. })]
        ));
    }

    #[test]
    fn a_gap_where_values_follow_exactly_is_found() {
        let report = Log::default()
            .values([10, 11])
            .gap()
            .values([12])
            .check(Sawtooth::counter());
        assert_eq!(
            kinds(&report),
            vec![(
                3,
                ViolationKind::GapWithoutMissingValues {
                    before: seq(2),
                    after: seq(4)
                }
            )]
        );
    }

    #[test]
    fn gaps_before_the_first_or_after_the_last_value_are_only_counted() {
        let report = Log::default()
            .gap()
            .values([10, 11])
            .gap()
            .check(Sawtooth::counter());
        report.assert_clean();
        assert_eq!(report.gaps, 2);
    }

    #[test]
    fn an_exact_wrap_passes_and_any_other_decrease_does_not() {
        let wrapping = Sawtooth {
            wrap: Some(Wrap { min: 0, max: 99 }),
            ..Sawtooth::counter()
        };
        let report = Log::default().values([98, 99, 0, 1]).check(wrapping);
        report.assert_clean();
        assert_eq!(report.wraps, 1);
        // Across the wrap, a jump still needs a gap.
        let report = Log::default().values([98, 1]).check(wrapping);
        assert!(matches!(
            kinds(&report)[..],
            [(2, ViolationKind::UncoveredJump { missing: 2, .. })]
        ));
        let report = Log::default().values([98, 50]).check(wrapping);
        assert!(matches!(
            kinds(&report)[..],
            [(2, ViolationKind::UncoveredJump { missing: 51, .. })]
        ));
        // Without a wrap, any decrease is one.
        let report = Log::default().values([99, 0]).check(Sawtooth::counter());
        assert!(matches!(
            kinds(&report)[..],
            [(
                2,
                ViolationKind::Decrease {
                    from: 99,
                    to: 0,
                    ..
                }
            )]
        ));
    }

    #[test]
    fn a_reset_is_allowed_only_after_a_gap_when_configured() {
        let restarting = Sawtooth {
            resets: Resets::AfterGap,
            ..Sawtooth::counter()
        };
        let report = Log::default()
            .values([500, 501])
            .gap()
            .values([0, 1])
            .check(restarting);
        report.assert_clean();
        assert_eq!(report.resets, 1);
        let report = Log::default().values([500, 0]).check(restarting);
        assert!(matches!(
            kinds(&report)[..],
            [(2, ViolationKind::Decrease { .. })]
        ));
    }

    #[test]
    fn steps_larger_than_one() {
        let by_five = Sawtooth {
            step: 5,
            ..Sawtooth::counter()
        };
        Log::default()
            .values([0, 5, 10])
            .check(by_five)
            .assert_clean();
        let report = Log::default().values([0, 5, 12]).check(by_five);
        assert!(matches!(
            kinds(&report)[..],
            [(
                3,
                ViolationKind::OffStep {
                    from: 5,
                    to: 12,
                    ..
                }
            )]
        ));
        let report = Log::default().values([0, 15]).check(by_five);
        assert!(matches!(
            kinds(&report)[..],
            [(2, ViolationKind::UncoveredJump { missing: 2, .. })]
        ));
    }

    #[test]
    fn other_channels_are_skipped_and_record_numbers_must_rise() {
        let other = channel("ns=3;s=StepDown");
        let log = Log::default()
            .values([10])
            .record(reading(&other, 99, 150))
            .values([11]);
        log.check(Sawtooth::counter()).assert_clean();
        // Replayed out of order: records 1, 3, 2.
        let numbered = [
            (seq(1), &log.records[0]),
            (seq(3), &log.records[1]),
            (seq(2), &log.records[2]),
        ];
        let report = Sawtooth::counter().check(step_up().id(), numbered);
        assert!(matches!(
            kinds(&report)[..],
            [(2, ViolationKind::OutOfSequence { .. })]
        ));
    }

    #[test]
    fn a_bad_reading_without_a_value_counts_as_present() {
        use crate::reading::SourceQuality;
        let mut null = step_up();
        null.encoding = PayloadEncoding::Bytes;
        let valueless = |t: i64, class: QualityClass| {
            Record::RawPayload(RawReading {
                channel: null.clone(),
                // The null Variant (ADR 0008, "Mapping").
                payload: Payload::from(vec![0]),
                run: RunId::new(1),
                t_wall: TimestampMs::new(t),
                t_mono: MonoNs::new(1),
                t_origin: None,
                source_id: None,
                source_quality: Some(SourceQuality {
                    class,
                    native: Some(0x808B_0000),
                }),
                late: None,
            })
        };
        // 10, (Bad, no value), 12: nothing is missing.
        let log = Log::default()
            .values([10])
            .record(valueless(150, QualityClass::Bad))
            .values([12]);
        let report = log.check(Sawtooth::counter());
        report.assert_clean();
        assert_eq!((report.values, report.valueless), (3, 1));
        // 10, (Bad, no value), 13: one missing all the same.
        let report = Log::default()
            .values([10])
            .record(valueless(150, QualityClass::Bad))
            .values([13])
            .check(Sawtooth::counter());
        assert!(matches!(
            kinds(&report)[..],
            [(
                3,
                ViolationKind::UncoveredJump {
                    from: 11,
                    to: 13,
                    missing: 1,
                    ..
                }
            )]
        ));
        // Marked Good yet without a value: not an integer.
        let report = Log::default()
            .values([10])
            .record(valueless(150, QualityClass::Good))
            .check(Sawtooth::counter());
        assert!(matches!(
            kinds(&report)[..],
            [(2, ViolationKind::NotAnInteger { .. })]
        ));
    }

    #[test]
    fn a_payload_that_is_not_an_integer_is_reported() {
        let mut float = step_up();
        float.encoding = PayloadEncoding::F32Be;
        let record = Record::RawPayload(RawReading {
            channel: float.clone(),
            payload: Payload::from(vec![0; 4]),
            run: RunId::new(1),
            t_wall: TimestampMs::new(1),
            t_mono: MonoNs::new(1),
            t_origin: None,
            source_id: None,
            source_quality: None,
            late: None,
        });
        let report = Sawtooth::counter().check(float.id(), [(seq(1), &record)]);
        assert!(matches!(
            kinds(&report)[..],
            [(
                1,
                ViolationKind::NotAnInteger {
                    encoding: PayloadEncoding::F32Be
                }
            )]
        ));
    }
}
