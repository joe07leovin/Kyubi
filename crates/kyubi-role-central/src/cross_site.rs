//! Event-time evidence used by the central rule when comparing verified source copies.
//! A contact, retry or wall-clock tick cannot complete an interval at a disconnected site.

use kyubi_core::{ChainHead, EdgeId, LogId, TimestampMs};

/// The position of a qualified input at a captured event-time frontier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteFrontier {
    /// Site identity bound to the evidence.
    pub site: EdgeId,
    /// Original source log.
    pub log: LogId,
    /// Verified sequence and seal hash.
    pub position: ChainHead,
    /// Event time covered by this copy.
    pub through: TimestampMs,
}

/// Evidence retained for a window, including which endpoint prevented it from closing.
#[derive(Debug, PartialEq, Eq)]
pub enum Window<'a> {
    /// Both endpoints cover the requested event time.
    Complete {
        /// Supplying endpoint evidence.
        from: &'a SiteFrontier,
        /// Receiving endpoint evidence.
        to: &'a SiteFrontier,
    },
    /// One or both inputs have insufficient verified coverage.
    Incomplete {
        /// The supplying endpoint lacks coverage.
        from_missing: bool,
        /// The receiving endpoint lacks coverage.
        to_missing: bool,
    },
}

/// Both site and original log must match the configured endpoint. A box can be
/// enrolled under a new site while earlier records keep their original identity.
#[derive(Debug)]
pub struct Endpoint {
    /// Site identity bound to the evidence.
    pub site: EdgeId,
    /// Original source log.
    pub log: LogId,
}

impl Endpoint {
    fn covers(&self, frontier: &SiteFrontier, end: TimestampMs) -> bool {
        frontier.site == self.site && frontier.log == self.log && frontier.through >= end
    }
}

/// Read one bounded page of a captured, acknowledged copy. The cursor advances over
/// all envelopes, including those sealed before the source enrolled under this site.
/// The caller keeps page results provisional until it reaches both captured heads.
///
/// # Errors
/// The reader belongs to a different log, the cursor or captured head disagrees with
/// the chain, or the copy ends before the captured position.
pub async fn read_copy_page(
    endpoint: &Endpoint,
    reader: &dyn kyubi_core::LogReplay,
    captured: ChainHead,
    cursor: Option<ChainHead>,
    limit: std::num::NonZeroUsize,
    mut observe: impl FnMut(&kyubi_core::Envelope) -> anyhow::Result<()>,
) -> anyhow::Result<ChainHead> {
    use anyhow::{Context as _, ensure};
    use kyubi_core::{SeqId, verify, verify_from};
    ensure!(
        reader.log() == &endpoint.log,
        "cross-site input log differs from its binding"
    );
    if let Some(last) = cursor {
        ensure!(last.id() <= captured.id(), "cursor exceeds captured head");
        if last.id() == captured.id() {
            ensure!(last == captured, "captured head changed");
            return Ok(last);
        }
    }
    let start = match cursor {
        Some(last) => last.id().next()?,
        None => SeqId::FIRST,
    };
    let mut stream = reader.replay(start);
    let mut last = cursor;
    for _ in 0..limit.get() {
        let envelope = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx))
            .await
            .context("verified copy ended before its captured head")??;
        let head = match last {
            Some(prior) => verify_from(prior, [&envelope])?,
            None => verify(&endpoint.log, [&envelope])?.context("missing first envelope")?,
        };
        if head.id() == captured.id() {
            ensure!(head == captured, "verified copy differs from captured seal");
        }
        if envelope.site(&endpoint.log)? == &endpoint.site {
            observe(&envelope)?;
        }
        last = Some(head);
        if head == captured {
            return Ok(head);
        }
    }
    last.context("verified copy page contained no evidence")
}

/// A change to the value held at an endpoint. A gap or unusable reading ends the hold.
#[derive(Debug)]
pub struct Observation {
    /// Receipt time at the source, independent of delivery to Hashi.
    pub at: TimestampMs,
    /// Original sequence and seal of the reading or gap.
    pub position: ChainHead,
    /// Numeric flow or demand in the units declared by the binding.
    pub value: Option<f64>,
}

/// Project one configured channel out of its verified copy, retaining exact provenance.
/// Return an error on non-monotone evidence instead of applying a late event as a new one.
pub async fn observations(
    endpoint: &Endpoint,
    channel: kyubi_core::ChannelId,
    reader: &dyn kyubi_core::LogReplay,
    captured: ChainHead,
    page: std::num::NonZeroUsize,
    capacity: std::num::NonZeroUsize,
    range: std::ops::Range<TimestampMs>,
) -> anyhow::Result<Vec<Observation>> {
    use kyubi_core::{QualityClass, Record, ScalarValue};
    anyhow::ensure!(range.start < range.end, "empty observation range");
    let mut result: Vec<Observation> = Vec::new();
    let mut previous_time = None;
    let mut cursor = None;
    while cursor != Some(captured) {
        cursor = Some(
            read_copy_page(endpoint, reader, captured, cursor, page, |envelope| {
                let (at, value) = match envelope.record() {
                    Record::RawPayload(r) if r.channel.id() == channel => {
                        let good = r
                            .source_quality
                            .as_ref()
                            .is_some_and(|q| q.class == QualityClass::Good);
                        let value = match r.channel.encoding.decode_scalar(r.payload.as_bytes()) {
                            Some(ScalarValue::Float64(v)) => Some(v),
                            Some(ScalarValue::Float32(v)) => Some(f64::from(v)),
                            // Refuse integers outside the consecutive exact range for binary64.
                            Some(ScalarValue::Signed(v))
                                if v.unsigned_abs() <= (1 << f64::MANTISSA_DIGITS) =>
                            {
                                Some(v as f64)
                            }
                            Some(ScalarValue::Unsigned(v)) if v <= (1 << f64::MANTISSA_DIGITS) => {
                                Some(v as f64)
                            }
                            _ => None,
                        };
                        (r.t_wall, value.filter(|n| good && n.is_finite()))
                    }
                    Record::DataGap(gap) if gap.channel == channel => {
                        // Loss may have begun just after the preceding reading. Do not credit
                        // the interval between that observation and detection toward a ticket.
                        (gap.last_seen, None)
                    }
                    _ => return Ok(()),
                };
                anyhow::ensure!(
                    previous_time.is_none_or(|last| last <= at),
                    "source event time moved backwards"
                );
                previous_time = Some(at);
                // Retain only the value carried into this range and one observation
                // proving the source progressed to its end. Verify the entire copy.
                if at <= range.start {
                    result.clear();
                } else if result.last().is_some_and(|last| last.at >= range.end) {
                    return Ok(());
                }
                anyhow::ensure!(
                    result.len() < capacity.get(),
                    "cross-site observation budget exhausted"
                );
                result.push(Observation {
                    at,
                    position: ChainHead::of(envelope),
                    value,
                });
                Ok(())
            })
            .await?,
        );
    }
    Ok(result)
}

/// Check the event-time boundary against the two configured ends of a relationship.
pub fn window<'a>(
    from: &Endpoint,
    to: &Endpoint,
    from_copy: Option<&'a SiteFrontier>,
    to_copy: Option<&'a SiteFrontier>,
    end: TimestampMs,
) -> Window<'a> {
    let from_copy = from_copy.filter(|copy| from.covers(copy, end));
    let to_copy = to_copy.filter(|copy| to.covers(copy, end));
    match (from_copy, to_copy) {
        (Some(from), Some(to)) => Window::Complete { from, to },
        _ => Window::Incomplete {
            from_missing: from_copy.is_none(),
            to_missing: to_copy.is_none(),
        },
    }
}

/// Result of evaluating one aligned interval of the two site-qualified inputs.
#[derive(Debug, PartialEq, Eq)]
pub enum Expectation {
    /// One or both copies have yet to arrive; revisit the same interval.
    Waiting,
    /// A sealed gap or an unusable value interrupted the observation.
    Unknown,
    /// Supply covered demand.
    Confirmed,
    /// Supply was below demand, starting at this event time.
    Deficit(TimestampMs),
    /// The delay elapsed. Use the episode start in the stable ticket identity.
    TicketDue(TimestampMs),
    /// This interval was already evaluated.
    AlreadyEvaluated,
}

/// Carries a continuous deficit across complete, contiguous event-time intervals.
#[derive(Debug, Default)]
pub struct DeficitEpisode {
    through: Option<TimestampMs>,
    began: Option<TimestampMs>,
    ticket_due: bool,
}

impl DeficitEpisode {
    /// The caller supplies the comparison over the whole interval. A missing comparison
    /// denotes missing source evidence even when both copy frontiers have advanced.
    ///
    /// # Errors
    /// A reversed, empty or partially overlapping interval cannot advance the episode.
    pub fn advance(
        &mut self,
        start: TimestampMs,
        end: TimestampMs,
        coverage: &Window<'_>,
        supply_below_demand: Option<bool>,
        delay_ms: std::num::NonZeroU64,
    ) -> anyhow::Result<Expectation> {
        anyhow::ensure!(start < end, "empty or reversed cross-site interval");
        if self.through.is_some_and(|previous| end <= previous) {
            return Ok(Expectation::AlreadyEvaluated);
        }
        anyhow::ensure!(
            self.through.is_none_or(|previous| start >= previous),
            "overlapping cross-site intervals"
        );
        if !matches!(coverage, Window::Complete { from, to } if from.through >= end && to.through >= end)
        {
            return Ok(Expectation::Waiting);
        }
        if self.through != Some(start) || supply_below_demand != Some(true) {
            self.began = None;
            self.ticket_due = false;
        }
        self.through = Some(end);
        Ok(match supply_below_demand {
            None => Expectation::Unknown,
            Some(false) => Expectation::Confirmed,
            Some(true) => {
                let began = *self.began.get_or_insert(start);
                if !self.ticket_due && end.get().abs_diff(began.get()) >= delay_ms.get() {
                    self.ticket_due = true;
                    Expectation::TicketDue(began)
                } else {
                    Expectation::Deficit(began)
                }
            }
        })
    }
}

/// Replay both qualified histories in event time. Expiring either held value breaks
/// continuity even if no fresh reading arrives on that side. Findings refer to the
/// last original observation from each endpoint.
pub fn replay_intervals(
    supply: &[Observation],
    demand: &[Observation],
    range: std::ops::Range<TimestampMs>,
    coverage: &Window<'_>,
    hold_ms: std::num::NonZeroU32,
    delay_ms: std::num::NonZeroU64,
    mut emit: impl FnMut(
        TimestampMs,
        Expectation,
        Option<ChainHead>,
        Option<ChainHead>,
    ) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    anyhow::ensure!(range.start < range.end, "empty cross-site replay");
    let mut episode = DeficitEpisode::default();
    let mut at = range.start;
    let mut indices = [0, 0];
    let mut held: [Option<&Observation>; 2] = [None, None];
    while at < range.end {
        let mut next = range.end;
        let mut values = [None, None];
        for (side, history) in [supply, demand].into_iter().enumerate() {
            while let Some(observation) = history.get(indices[side]) {
                if observation.at > at {
                    next = next.min(observation.at);
                    break;
                }
                held[side] = Some(observation);
                indices[side] += 1;
            }
            if let Some(observation) = held[side] {
                let expiry = TimestampMs::new(
                    observation
                        .at
                        .get()
                        .saturating_add(i64::from(hold_ms.get())),
                );
                if expiry > at {
                    next = next.min(expiry);
                    values[side] = observation.value;
                }
            }
        }
        let deficit = values[0]
            .zip(values[1])
            .map(|(available, needed)| available < needed);
        if deficit == Some(true) && !episode.ticket_due {
            let began = episode.began.unwrap_or(at);
            if let Ok(deadline) =
                i64::try_from(i128::from(began.get()) + i128::from(delay_ms.get()))
                && deadline > at.get()
            {
                next = next.min(TimestampMs::new(deadline));
            }
        }
        let result = episode.advance(at, next, coverage, deficit, delay_ms)?;
        let pending = result == Expectation::Waiting;
        emit(
            next,
            result,
            held[0].map(|r| r.position),
            held[1].map(|r| r.position),
        )?;
        if pending {
            break;
        }
        at = next;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use kyubi_core::{Hash32, SeqId};

    #[test]
    fn delayed_copy_can_catch_up_but_a_sealed_gap_breaks_the_day() {
        let day = std::num::NonZeroU64::new(86_400_000).unwrap();
        let t = TimestampMs::new;
        let frontier = SiteFrontier {
            site: EdgeId::new("west").unwrap(),
            log: kyubi_core::testing::sample_log(),
            position: ChainHead::new(SeqId::FIRST, Hash32::from_bytes([1; 32])),
            through: t(200_000_000),
        };
        let complete = Window::Complete {
            from: &frontier,
            to: &frontier,
        };
        let waiting = Window::Incomplete {
            from_missing: false,
            to_missing: true,
        };
        let mut episode = DeficitEpisode::default();
        let mut advance = |start, end, coverage, deficit| {
            episode
                .advance(t(start), t(end), coverage, deficit, day)
                .unwrap()
        };
        assert_eq!(
            advance(0, 10, &complete, Some(true)),
            Expectation::Deficit(t(0))
        );
        assert_eq!(advance(10, 20, &complete, None), Expectation::Unknown);
        assert_eq!(
            advance(20, 86_400_019, &complete, Some(true)),
            Expectation::Deficit(t(20))
        );
        assert_eq!(
            advance(86_400_019, 86_400_020, &waiting, Some(true)),
            Expectation::Waiting
        );
        assert_eq!(
            advance(86_400_019, 86_400_020, &complete, Some(true)),
            Expectation::TicketDue(t(20))
        );
        assert_eq!(
            advance(86_400_019, 86_400_020, &complete, Some(true)),
            Expectation::AlreadyEvaluated
        );
        assert_eq!(
            advance(86_400_020, 86_400_021, &complete, Some(false)),
            Expectation::Confirmed
        );
    }

    #[test]
    fn replay_emits_one_ticket_due_after_one_day_with_both_original_positions() {
        let day = 86_400_000;
        let edge = |name| EdgeId::new(name).unwrap();
        let frontier = |name, seal| SiteFrontier {
            site: edge(name),
            log: LogId::raw(edge(name)),
            through: TimestampMs::new(day + 1),
            position: ChainHead::new(SeqId::FIRST, Hash32::from_bytes([seal; 32])),
        };
        let from = frontier("west", 1);
        let to = frontier("east", 2);
        let input = |position, value| Observation {
            at: TimestampMs::new(0),
            position,
            value: Some(value),
        };
        let supply = [input(from.position, 4.0)];
        let demand = [input(to.position, 7.0)];
        let coverage = Window::Complete {
            from: &from,
            to: &to,
        };
        let run = || {
            let mut results = Vec::new();
            replay_intervals(
                &supply,
                &demand,
                TimestampMs::new(0)..to.through,
                &coverage,
                std::num::NonZeroU32::new(day as u32 + 1).unwrap(),
                std::num::NonZeroU64::new(day as u64).unwrap(),
                |at, res, left, right| {
                    results.push((at.get(), res, left, right));
                    Ok(())
                },
            )
            .unwrap();
            results
        };
        let expected = [
            (
                day,
                Expectation::TicketDue(TimestampMs::new(0)),
                Some(from.position),
                Some(to.position),
            ),
            (
                day + 1,
                Expectation::Deficit(TimestampMs::new(0)),
                Some(from.position),
                Some(to.position),
            ),
        ];
        assert_eq!(run(), expected);
        assert_eq!(run(), expected);
    }

    #[tokio::test]
    async fn replay_stops_at_the_captured_head_and_skips_the_previous_site() {
        use kyubi_core::testing::{InMemoryImportLog, RecordingAlarms, sample_records};
        use kyubi_core::{Chain, LogImport};
        let log = kyubi_core::testing::sample_log();
        let endpoint = Endpoint {
            site: EdgeId::new("new-site").unwrap(),
            log: log.clone(),
        };
        let mut chain = Chain::new(log.clone());
        let mut envelopes = Vec::new();
        for (i, record) in sample_records(0..4).into_iter().enumerate() {
            let site = (i > 0).then_some(&endpoint.site);
            envelopes.push(chain.append_at_site(record, site).unwrap());
        }
        let captured = ChainHead::of(&envelopes[2]);
        let mut reader = InMemoryImportLog::new(log, std::sync::Arc::new(RecordingAlarms::new()));
        reader.import(envelopes).await.unwrap();
        let mut ids = Vec::new();
        let mut cursor = None;
        while cursor != Some(captured) {
            cursor = Some(
                read_copy_page(
                    &endpoint,
                    &reader,
                    captured,
                    cursor,
                    std::num::NonZeroUsize::MIN,
                    |e| {
                        ids.push(e.id().get());
                        Ok(())
                    },
                )
                .await
                .unwrap(),
            );
        }
        assert_eq!(ids, [2, 3]);
        let wrong = ChainHead::new(captured.id(), Hash32::from_bytes([0; 32]));
        assert!(
            read_copy_page(
                &endpoint,
                &reader,
                wrong,
                cursor,
                std::num::NonZeroUsize::MIN,
                |_| Ok(())
            )
            .await
            .is_err()
        );
    }

    #[test]
    fn late_copy_closes_at_its_evidence_time_and_both_original_positions_survive() {
        let endpoint = |site, edge| Endpoint {
            site: EdgeId::new(site).unwrap(),
            log: LogId::raw(EdgeId::new(edge).unwrap()),
        };
        let source = endpoint("west", "collector-one");
        let target = endpoint("east", "collector-two");
        let copy = |endpoint: &Endpoint, through, seal| SiteFrontier {
            site: endpoint.site.clone(),
            log: endpoint.log.clone(),
            position: ChainHead::new(SeqId::FIRST, Hash32::from_bytes([seal; 32])),
            through: TimestampMs::new(through),
        };
        let end = TimestampMs::new(100);
        let a = copy(&source, 101, 1);
        let b = copy(&target, 99, 2);
        let missing = Window::Incomplete {
            from_missing: false,
            to_missing: true,
        };
        assert_eq!(window(&source, &target, Some(&a), Some(&b), end), missing);
        assert_eq!(window(&source, &target, Some(&a), Some(&a), end), missing);
        let b = copy(&target, 100, 3);
        assert_eq!(
            window(&source, &target, Some(&a), Some(&b), end),
            Window::Complete { from: &a, to: &b }
        );
    }
}
