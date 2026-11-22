//! Bounded sample-and-hold history and explicit gap/backfill event times.
use crate::evaluate::{Evaluated, Sample};
use kyubi_core::{Envelope, LateDelivery, LogId, QualityClass, Record, RecordRef};
use kyubi_rules_contract::rules::{Quality, TimeSource, Value};
use std::collections::BTreeMap;

/// Captured semantic reading. Identity and time provenance stay attached to its value.
#[derive(Debug, Clone)]
pub struct Reading {
    /// Original evidence reference.
    pub reference: RecordRef,
    /// Original sealed hash, for input lineage.
    pub hash: kyubi_core::Hash32,
    /// Selected event time.
    pub at: i64,
    /// Receive time used to map intent expiry to wall time.
    pub wall: i64,
    /// How event time was chosen.
    pub time_source: TimeSource,
    /// Total merged order, not arrival clock order.
    pub order: u64,
    /// Good, uncertain or unavailable input.
    pub value: Evaluated,
    /// Whether this reading explicitly fills an earlier sealed gap.
    pub backfill: bool,
}
/// A gap affects the interval after the last pre-gap reading through the next ordinary reading.
#[derive(Debug, Clone)]
pub struct Gap {
    /// Sealed gap hash, retained in derived input lineage.
    pub hash: kyubi_core::Hash32,
    /// Original gap evidence.
    pub reference: RecordRef,
    /// Last ordinary reading's event time (not the gap clock metadata).
    pub start: i64,
    /// First post-gap ordinary reading's event time, when received.
    pub end: Option<i64>,
    /// Gap's clock bounds used only for backfill timestamp admission.
    pub clock_bounds: (i64, i64),
}
/// A raw reading's value as the evaluator sees it: integers exact, floats finite, flags as
/// flags, no unit (the caller's binding gives it one); anything else is unknown.
pub fn project(raw: &kyubi_core::RawReading) -> Value {
    use kyubi_core::ScalarValue;
    use kyubi_rules_contract::rules::Finite;
    match raw.channel.encoding.decode_scalar(raw.payload.as_bytes()) {
        Some(ScalarValue::Signed(v)) => Value::Integer(v, String::new()),
        Some(ScalarValue::Unsigned(v)) => i64::try_from(v)
            .map(|v| Value::Integer(v, String::new()))
            .unwrap_or(Value::Unknown),
        Some(ScalarValue::Float32(v)) => Finite::new(f64::from(v))
            .map(|v| Value::Quantity(v, String::new()))
            .unwrap_or(Value::Unknown),
        Some(ScalarValue::Float64(v)) => Finite::new(v)
            .map(|v| Value::Quantity(v, String::new()))
            .unwrap_or(Value::Unknown),
        Some(ScalarValue::Boolean(v)) => Value::Bool(v),
        None => Value::Unknown,
    }
}
/// One channel's history. Retention and capacity come from admission policy.
#[derive(Debug, Clone, Default)]
pub struct History {
    readings: Vec<Reading>,
    gaps: Vec<Gap>,
}
/// Bounded projection refusals; the runtime degrades affected rules and consumes the input.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Losing retained evidence would change a future evaluation.
    #[error("rule history capacity exceeded ({0})")]
    Capacity(usize),
    /// Raw envelope had an unexpected kind.
    #[error("expected a reading or gap")]
    Kind,
    /// Backfill must identify a retained gap and provide a bounded origin time.
    #[error("backfill has no matching gap or origin, or has invalid gap bounds")]
    Backfill,
}
impl History {
    /// Retained readings in merged order.
    pub fn readings(&self) -> &[Reading] {
        &self.readings
    }
    /// Retained explicit gaps.
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }
    /// Admit an already projected reading; no raw bytes are interpreted here.
    /// # Errors
    /// Refuses capacity before mutating the history, or invalid backfill evidence.
    pub fn push(
        &mut self,
        log: &LogId,
        envelope: &Envelope,
        projected: Value,
        skew: i64,
        order: u64,
        capacity: usize,
    ) -> Result<(), Error> {
        if self.readings.len() + self.gaps.len() >= capacity {
            return Err(Error::Capacity(capacity));
        }
        let reference = RecordRef {
            log: log.clone(),
            seq: envelope.id(),
        };
        match envelope.record() {
            Record::RawPayload(raw) => {
                let wall = raw.t_wall.get();
                let backfill = matches!(raw.late, Some(LateDelivery::Backfill { .. }));
                let (at, time_source) = if let Some(LateDelivery::Backfill { gap }) = &raw.late {
                    let gap = self
                        .gaps
                        .iter()
                        .find(|g| &g.reference == gap)
                        .ok_or(Error::Backfill)?;
                    let origin = raw.t_origin.ok_or(Error::Backfill)?.get();
                    if gap.clock_bounds.0 > gap.clock_bounds.1 {
                        return Err(Error::Backfill);
                    }
                    (
                        origin.clamp(gap.clock_bounds.0, gap.clock_bounds.1),
                        TimeSource::BackfillOrigin,
                    )
                } else if let Some(origin) = raw.t_origin
                    && origin.get().abs_diff(wall) <= skew.unsigned_abs()
                {
                    (origin.get(), TimeSource::Origin)
                } else {
                    (wall, TimeSource::Wall)
                };
                let quality = raw.source_quality.as_ref().map(|q| q.class);
                let value = Evaluated {
                    value: if quality == Some(QualityClass::Bad) {
                        Value::Unknown
                    } else {
                        projected
                    },
                    quality: if quality == Some(QualityClass::Uncertain) {
                        Quality::Uncertain
                    } else {
                        Quality::Good
                    },
                };
                self.admit(Reading {
                    reference,
                    hash: *envelope.hash(),
                    at,
                    wall,
                    time_source,
                    order,
                    value,
                    backfill,
                });
            }
            Record::DataGap(gap) => {
                let start = self
                    .readings
                    .iter()
                    .rev()
                    .find(|r| !r.backfill)
                    .map(|r| r.at)
                    .unwrap_or(gap.last_seen.get());
                self.gaps.push(Gap {
                    hash: *envelope.hash(),
                    reference,
                    start,
                    end: None,
                    clock_bounds: (gap.last_seen.get(), gap.detected_at.get()),
                });
            }
            _ => return Err(Error::Kind),
        }
        Ok(())
    }
    /// Admit a reading projected from any sealed record (a business record's field as well as a
    /// raw reading); an ordinary reading ends the open gaps. Capacity is the caller's check.
    pub fn admit(&mut self, reading: Reading) {
        if !reading.backfill {
            for gap in &mut self.gaps {
                if gap.end.is_none() {
                    gap.end = Some(reading.at);
                }
            }
        }
        self.readings.push(reading);
    }
    /// Last reading by event time, with ties resolved by merged order. Holds never cross gaps.
    pub fn value(&self, at: i64, hold: i64, uncertain: bool) -> Evaluated {
        self.value_at_order(at, hold, uncertain, u64::MAX)
    }
    /// Sample hold with a merged-order ceiling for equal-time readings.
    pub fn value_at_order(&self, at: i64, hold: i64, uncertain: bool, order: u64) -> Evaluated {
        let candidate = self
            .readings
            .iter()
            .filter(|r| r.at <= at && r.order <= order)
            .max_by_key(|r| (r.at, r.order));
        let Some(r) = candidate else {
            return Evaluated::unknown();
        };
        if at.abs_diff(r.at) > hold.unsigned_abs()
            || (!uncertain && r.value.quality == Quality::Uncertain)
        {
            return Evaluated::unknown();
        }
        if self.gaps.iter().any(|g| {
            at > g.start && g.end.is_none_or(|end| at < end) && (!r.backfill || r.at <= g.start)
        }) {
            return Evaluated::unknown();
        }
        r.value.clone()
    }
    /// All samples in a span, retaining merged order for summation.
    pub fn samples(&self, start: i64, end: i64, uncertain: bool) -> Vec<Sample> {
        self.readings
            .iter()
            .filter(|r| r.at >= start && r.at <= end)
            .map(|r| Sample {
                at: r.at,
                order: r.order,
                value: if !uncertain && r.value.quality == Quality::Uncertain {
                    Evaluated::unknown()
                } else {
                    r.value.clone()
                },
            })
            .collect()
    }
    /// The first time after `now` at which the held value can change without new evidence:
    /// the deciding reading's expiry, a later-dated reading, or a gap edge.
    pub fn next_change(&self, now: i64, hold: i64) -> i64 {
        let deciding = self
            .readings
            .iter()
            .filter(|r| r.at <= now)
            .max_by_key(|r| (r.at, r.order));
        let expiry =
            deciding.and_then(|r| r.at.checked_add(hold.abs()).and_then(|v| v.checked_add(1)));
        let later = self.readings.iter().map(|r| r.at).filter(|at| *at > now);
        let gaps = self
            .gaps
            .iter()
            .flat_map(|g| [Some(g.start.saturating_add(1)), g.end])
            .flatten()
            .filter(|at| *at > now);
        expiry
            .into_iter()
            .chain(later)
            .chain(gaps)
            .filter(|at| *at > now)
            .min()
            .unwrap_or(i64::MAX)
    }
    /// Boundaries where a sample, gap or expiry can change the held value.
    pub fn boundaries(&self, start: i64, end: i64, hold: i64) -> Vec<i64> {
        let mut times = Vec::new();
        for r in &self.readings {
            times.push(r.at);
            if let Some(expiry) = r.at.checked_add(hold).and_then(|v| v.checked_add(1)) {
                times.push(expiry);
            }
        }
        for g in &self.gaps {
            times.push(g.start.saturating_add(1));
            if let Some(end) = g.end {
                times.push(end);
            }
        }
        times.retain(|t| *t >= start && *t <= end);
        times
    }
    /// Prune only evidence older than every open window and its late/hold horizon.
    /// Keeps one event-time predecessor so an unchanged held value remains reproducible.
    pub fn retain_since(&mut self, cutoff: i64) {
        let previous = self
            .readings
            .iter()
            .filter(|r| r.at < cutoff)
            .max_by_key(|r| (r.at, r.order))
            .map(|r| r.order);
        self.gaps.retain(|g| g.end.is_none_or(|end| end >= cutoff));
        // Retain both log neighbours, even when a later backfill is the event-time
        // predecessor. Rebuilding a checkpoint must recreate the same gap span.
        let neighbours = self
            .gaps
            .iter()
            .flat_map(|g| {
                let before = self.readings.iter().rev().find(|r| {
                    !r.backfill
                        && r.reference.log == g.reference.log
                        && r.reference.seq < g.reference.seq
                });
                let after = self.readings.iter().find(|r| {
                    !r.backfill
                        && r.reference.log == g.reference.log
                        && r.reference.seq > g.reference.seq
                });
                before.into_iter().chain(after).map(|r| r.order)
            })
            .collect::<std::collections::BTreeSet<_>>();
        self.readings.retain(|r| {
            r.at >= cutoff || Some(r.order) == previous || neighbours.contains(&r.order)
        });
    }
}
/// Channel histories by position: each confirmed channel identity gets a number once (the
/// read tables refer to it); text is used only to find that number at the edges.
#[derive(Debug, Clone, Default)]
pub struct Histories {
    ids: std::sync::Arc<BTreeMap<String, u32>>,
    list: Vec<Option<History>>,
}
impl Histories {
    /// The channel's number, giving it one when new.
    pub fn intern(&mut self, channel: &str) -> u32 {
        if let Some(id) = self.ids.get(channel) {
            return *id;
        }
        let id = u32::try_from(self.list.len()).unwrap_or(u32::MAX);
        std::sync::Arc::make_mut(&mut self.ids).insert(channel.to_owned(), id);
        self.list.push(None);
        id
    }
    /// The channel's number, if it has one.
    pub fn id(&self, channel: &str) -> Option<u32> {
        self.ids.get(channel).copied()
    }
    /// History of a channel by name.
    pub fn get(&self, channel: &str) -> Option<&History> {
        self.by_id(self.id(channel)?)
    }
    /// History of a channel by number.
    pub fn by_id(&self, id: u32) -> Option<&History> {
        self.list.get(id as usize)?.as_ref()
    }
    /// History of a channel for writing, empty when new.
    pub fn entry(&mut self, channel: &str) -> &mut History {
        let id = self.intern(channel) as usize;
        self.list[id].get_or_insert_with(History::default)
    }
    /// Forget a channel's history (its number stays).
    pub fn remove(&mut self, channel: &str) {
        if let Some(id) = self.id(channel) {
            self.list[id as usize] = None;
        }
    }
    /// Every history, in channel name order.
    pub fn values(&self) -> impl Iterator<Item = &History> {
        self.ids
            .values()
            .filter_map(|id| self.list.get(*id as usize).and_then(Option::as_ref))
    }
    /// Every history for writing (order does not matter to callers).
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut History> {
        self.list.iter_mut().flatten()
    }
}
