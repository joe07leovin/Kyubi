//! The trend read side: sealed readings in, per-signal downsampled buckets out.
//!
//! For every signal it keeps, at each resolution in config/trend.toml, a fixed ring of the newest
//! buckets (min, max, average, last, count). A reading touches one bucket per resolution, so the
//! work per reading never grows with what is kept, and memory per signal is fixed by the settings.
//! A query names signals, a range and about how many points; it is answered from the coarsest
//! resolution that still gives that many points, so its cost is bounded by one ring per signal,
//! whatever the range. The state is rebuilt from the log by feeding it again from the start
//! (through the shared follower, `kyubi_profiler::read::Follower`); a rebuild equals the state
//! built incrementally.

mod settings;

use std::collections::HashMap;

use kyubi_core::Envelope;
use kyubi_profiler::read::{Feed, number};
use serde::{Deserialize, Serialize};

pub use settings::{Limits, Resolution, Settings};

/// A signal: the source that sends it and the point at that source.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signal {
    /// The source (device) id.
    pub source: String,
    /// The point's address at that source.
    pub point: String,
}

impl Signal {
    /// A signal named in a query: plain text, not empty, bounded, no control characters.
    ///
    /// # Errors
    /// The name is empty, too long or holds a control character.
    pub fn checked(source: &str, point: &str, max_bytes: usize) -> Result<Self, Refused> {
        for name in [source, point] {
            if name.is_empty() || name.len() > max_bytes || name.chars().any(char::is_control) {
                return Err(Refused::BadSignal);
            }
        }
        Ok(Self {
            source: source.to_owned(),
            point: point.to_owned(),
        })
    }
}

/// One bucket slot of a ring. `number` is the bucket's index (time / width); an unused slot
/// holds `EMPTY`. The last value's time is kept as an offset into the bucket.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Slot {
    number: i64,
    min: f64,
    max: f64,
    sum: f64,
    last: f64,
    last_offset: u32,
    count: u32,
}

const EMPTY: i64 = i64::MIN;

impl Slot {
    const UNUSED: Self = Self {
        number: EMPTY,
        min: 0.0,
        max: 0.0,
        sum: 0.0,
        last: 0.0,
        last_offset: 0,
        count: 0,
    };

    fn first(number: i64, offset: u32, value: f64) -> Self {
        Self {
            number,
            min: value,
            max: value,
            sum: value,
            last: value,
            last_offset: offset,
            count: 1,
        }
    }

    fn add(&mut self, offset: u32, value: f64) {
        self.min = self.min.min(value);
        self.max = self.max.max(value);
        self.sum += value;
        // The latest by source time is the bucket's last value; a tie keeps the later-sealed.
        if offset >= self.last_offset {
            self.last = value;
            self.last_offset = offset;
        }
        self.count = self.count.saturating_add(1);
    }
}

/// The newest `keep` buckets of one width for one signal.
#[derive(Debug, Clone, PartialEq)]
struct Ring {
    slots: Vec<Slot>,
    /// The newest bucket number seen: a bucket `keep` or more older is outside the ring.
    newest: i64,
}

/// One signal's rings, one per resolution, in the settings' order.
#[derive(Debug, Clone, PartialEq)]
struct Series {
    rings: Vec<Ring>,
}

/// What the read side has seen that it did not keep, so nothing is dropped silently.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// Readings fed and kept in at least one resolution.
    pub kept: u64,
    /// Readings older than every kept bucket of their signal (late backfill past the window).
    pub too_old: u64,
    /// Readings whose value is not a finite number.
    pub not_finite: u64,
    /// Readings of signals past `max_signals`.
    pub signals_over_limit: u64,
}

/// One ring as kept between starts: slots as (number, value bits, offset, count).
#[derive(Serialize, Deserialize)]
struct SavedRing {
    newest: i64,
    slots: Vec<(i64, [u64; 4], u32, u32)>,
}

/// One signal's rings as kept between starts.
#[derive(Serialize, Deserialize)]
struct SavedSeries {
    source: String,
    point: String,
    rings: Vec<SavedRing>,
}

/// The read side as kept between starts.
#[derive(Serialize, Deserialize)]
struct Saved {
    widths_ms: Vec<i64>,
    series: Vec<SavedSeries>,
    signals: usize,
    counts: (u64, u64, u64, u64),
}

/// The trend read side.
#[derive(Debug, Clone)]
pub struct Trends {
    settings: Settings,
    widths_ms: Vec<i64>,
    /// By source, then point: a reading is looked up without building a key.
    series: HashMap<String, HashMap<String, Series>>,
    signals: usize,
    counts: Counts,
}

/// Two read sides are equal when they hold the same buckets for the same signals and the same
/// counts; how the records were paged in does not matter.
impl PartialEq for Trends {
    fn eq(&self, other: &Self) -> bool {
        self.settings == other.settings
            && self.counts == other.counts
            && self.signals == other.signals
            && self.series == other.series
    }
}

/// A question: these signals, from and to (milliseconds since the epoch), about this many points.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    /// The signals, at most `max_signals_per_query`.
    pub signals: Vec<Signal>,
    /// Range start, inclusive.
    pub from_ms: i64,
    /// Range end, exclusive; after `from_ms`.
    pub to_ms: i64,
    /// About how many points per signal, 1 to `max_points`.
    pub points: u32,
}

/// Why a query was refused. Nothing is run for a refused query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "refused", rename_all = "snake_case")]
pub enum Refused {
    /// No signal was named.
    NoSignals,
    /// More signals than one query may name.
    TooManySignals {
        /// The most allowed.
        max: u32,
    },
    /// A signal name is empty, too long or holds a control character.
    BadSignal,
    /// A signal the read side does not follow.
    UnknownSignal {
        /// The signal.
        signal: Signal,
    },
    /// The range ends at or before its start.
    EmptyRange,
    /// The range is longer than allowed.
    RangeTooLong {
        /// The longest allowed, in days.
        max_days: u32,
    },
    /// Zero points, or more than allowed.
    Points {
        /// The most allowed.
        max: u32,
    },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSignals => write!(f, "name at least one signal"),
            Self::TooManySignals { max } => write!(f, "at most {max} signals in one query"),
            Self::BadSignal => write!(f, "a signal name is empty, too long or not plain text"),
            Self::UnknownSignal { signal } => {
                write!(f, "no readings of {} {}", signal.source, signal.point)
            }
            Self::EmptyRange => write!(f, "the range must end after it starts"),
            Self::RangeTooLong { max_days } => {
                write!(f, "the range may be at most {max_days} days")
            }
            Self::Points { max } => write!(f, "ask for 1 to {max} points"),
        }
    }
}

/// One bucket of an answer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bucket {
    /// Bucket start, milliseconds since the epoch.
    pub start_ms: i64,
    /// Smallest value in the bucket.
    pub min: f64,
    /// Largest value.
    pub max: f64,
    /// Average.
    pub avg: f64,
    /// The latest value by source time.
    pub last: f64,
    /// How many readings.
    pub count: u32,
}

/// One signal's answer: the resolution used and the buckets in the range that hold readings,
/// oldest first. Missing buckets are gaps, never filled in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Answer {
    /// The signal.
    pub signal: Signal,
    /// Bucket width used, in milliseconds.
    pub width_ms: i64,
    /// The buckets.
    pub buckets: Vec<Bucket>,
}

impl Trends {
    /// An empty read side with these settings.
    pub fn new(settings: Settings) -> Self {
        let widths_ms = settings
            .resolution
            .iter()
            .map(|r| i64::from(r.seconds.get()) * 1000)
            .collect();
        Self {
            settings,
            widths_ms,
            series: HashMap::new(),
            signals: 0,
            counts: Counts::default(),
        }
    }

    /// The settings it runs with.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// What a later start resumes from instead of reading the log again (audit N11). Values
    /// are kept as their exact bits.
    pub fn save(&self) -> Vec<u8> {
        let series = self
            .series
            .iter()
            .flat_map(|(source, points)| {
                points.iter().map(move |(point, s)| SavedSeries {
                    source: source.clone(),
                    point: point.clone(),
                    rings: s
                        .rings
                        .iter()
                        .map(|r| SavedRing {
                            newest: r.newest,
                            slots: r
                                .slots
                                .iter()
                                .map(|x| {
                                    (
                                        x.number,
                                        [
                                            x.min.to_bits(),
                                            x.max.to_bits(),
                                            x.sum.to_bits(),
                                            x.last.to_bits(),
                                        ],
                                        x.last_offset,
                                        x.count,
                                    )
                                })
                                .collect(),
                        })
                        .collect(),
                })
            })
            .collect();
        let saved = Saved {
            widths_ms: self.widths_ms.clone(),
            series,
            signals: self.signals,
            counts: (
                self.counts.kept,
                self.counts.too_old,
                self.counts.not_finite,
                self.counts.signals_over_limit,
            ),
        };
        serde_json::to_vec(&saved).unwrap_or_default()
    }

    /// Take up what [`Trends::save`] kept, when it was kept with these resolutions. False (and
    /// nothing changed) for anything else.
    pub fn resume(&mut self, saved: &[u8]) -> bool {
        let Ok(saved) = serde_json::from_slice::<Saved>(saved) else {
            return false;
        };
        let keeps: Vec<usize> = self
            .settings
            .resolution
            .iter()
            .map(|r| r.keep.get() as usize)
            .collect();
        if saved.widths_ms != self.widths_ms
            || saved.series.iter().any(|s| {
                s.rings.len() != keeps.len()
                    || s.rings.iter().zip(&keeps).any(|(r, k)| r.slots.len() != *k)
            })
        {
            return false;
        }
        let mut series: HashMap<String, HashMap<String, Series>> = HashMap::new();
        for s in saved.series {
            let rings = s
                .rings
                .into_iter()
                .map(|r| Ring {
                    newest: r.newest,
                    slots: r
                        .slots
                        .into_iter()
                        .map(|(number, [min, max, sum, last], last_offset, count)| Slot {
                            number,
                            min: f64::from_bits(min),
                            max: f64::from_bits(max),
                            sum: f64::from_bits(sum),
                            last: f64::from_bits(last),
                            last_offset,
                            count,
                        })
                        .collect(),
                })
                .collect();
            series
                .entry(s.source)
                .or_default()
                .insert(s.point, Series { rings });
        }
        self.series = series;
        self.signals = saved.signals;
        let (kept, too_old, not_finite, signals_over_limit) = saved.counts;
        self.counts = Counts {
            kept,
            too_old,
            not_finite,
            signals_over_limit,
        };
        true
    }

    /// What it has kept and what it has not.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// The signals it follows.
    pub fn signals(&self) -> usize {
        self.signals
    }

    fn series_of(&self, signal: &Signal) -> Option<&Series> {
        self.series.get(&signal.source)?.get(&signal.point)
    }

    /// Memory the buckets take, in bytes: fixed per signal by the settings.
    pub fn bucket_bytes(&self) -> usize {
        let per_signal: usize = self
            .settings
            .resolution
            .iter()
            .map(|r| r.keep.get() as usize)
            .sum();
        self.signals * per_signal * std::mem::size_of::<Slot>()
    }

    /// Take one reading: one bucket per resolution changes, nothing else.
    pub fn observe(&mut self, source: &str, point: &str, at_ms: i64, value: f64) {
        if !value.is_finite() {
            self.counts.not_finite += 1;
            return;
        }
        let known = self
            .series
            .get(source)
            .is_some_and(|points| points.contains_key(point));
        if !known {
            if self.signals >= self.settings.limits.max_signals.get() as usize {
                self.counts.signals_over_limit += 1;
                return;
            }
            let rings = self
                .settings
                .resolution
                .iter()
                .map(|r| Ring {
                    slots: vec![Slot::UNUSED; r.keep.get() as usize],
                    newest: EMPTY,
                })
                .collect();
            self.series
                .entry(source.to_owned())
                .or_default()
                .insert(point.to_owned(), Series { rings });
            self.signals += 1;
        }
        let Some(series) = self
            .series
            .get_mut(source)
            .and_then(|points| points.get_mut(point))
        else {
            return;
        };
        let mut kept = false;
        for (ring, &width) in series.rings.iter_mut().zip(&self.widths_ms) {
            let number = at_ms.div_euclid(width);
            let offset = u32::try_from(at_ms.rem_euclid(width)).unwrap_or(u32::MAX);
            let len = ring.slots.len() as i64;
            if ring.newest != EMPTY && number <= ring.newest.saturating_sub(len) {
                // Older than this ring keeps.
                continue;
            }
            ring.newest = ring.newest.max(number);
            let Some(slot) = usize::try_from(number.rem_euclid(len))
                .ok()
                .and_then(|i| ring.slots.get_mut(i))
            else {
                continue;
            };
            if slot.number == number {
                slot.add(offset, value);
                kept = true;
            } else if slot.number < number {
                // A newer bucket takes the slot of the one `keep` buckets older.
                *slot = Slot::first(number, offset, value);
                kept = true;
            }
            // Otherwise the reading is older than this ring keeps.
        }
        if kept {
            self.counts.kept += 1;
        } else {
            self.counts.too_old += 1;
        }
    }

    /// Answer a query from the coarsest resolution that still gives about `points` points.
    ///
    /// # Errors
    /// The query is refused: see [`Refused`]. Nothing is read for a refused query.
    pub fn query(&self, query: &Query) -> Result<Vec<Answer>, Refused> {
        let limits = &self.settings.limits;
        if query.signals.is_empty() {
            return Err(Refused::NoSignals);
        }
        if query.signals.len() > limits.max_signals_per_query.get() as usize {
            return Err(Refused::TooManySignals {
                max: limits.max_signals_per_query.get(),
            });
        }
        if query.to_ms <= query.from_ms {
            return Err(Refused::EmptyRange);
        }
        let span = query.to_ms.saturating_sub(query.from_ms);
        let max_span = i64::from(limits.max_range_days.get()) * 86_400_000;
        if span > max_span {
            return Err(Refused::RangeTooLong {
                max_days: limits.max_range_days.get(),
            });
        }
        if query.points == 0 || query.points > limits.max_points.get() {
            return Err(Refused::Points {
                max: limits.max_points.get(),
            });
        }
        for signal in &query.signals {
            Signal::checked(
                &signal.source,
                &signal.point,
                self.settings.limits.max_name_bytes,
            )?;
            if self.series_of(signal).is_none() {
                return Err(Refused::UnknownSignal {
                    signal: signal.clone(),
                });
            }
        }
        // Only resolutions whose ring spans the whole range can answer it completely. Among
        // them the coarsest that still gives the points asked for; if none gives that many, the
        // finest of them; if no ring spans the range, the widest ring.
        let wanted = i64::from(query.points);
        let spans: Vec<(usize, i64)> = self
            .settings
            .resolution
            .iter()
            .zip(&self.widths_ms)
            .enumerate()
            .filter(|(_, (r, w))| i64::from(r.keep.get()).saturating_mul(**w) >= span)
            .map(|(i, (_, w))| (i, *w))
            .collect();
        let level = spans
            .iter()
            .rev()
            .find(|(_, w)| span / w >= wanted)
            .or_else(|| spans.first())
            .map_or(self.widths_ms.len().saturating_sub(1), |(i, _)| *i);
        let Some(&width) = self.widths_ms.get(level) else {
            return Ok(Vec::new());
        };
        let (first, last) = (
            query.from_ms.div_euclid(width),
            (query.to_ms - 1).div_euclid(width),
        );
        let mut answers = Vec::with_capacity(query.signals.len());
        for signal in &query.signals {
            let Some(ring) = self.series_of(signal).and_then(|s| s.rings.get(level)) else {
                continue;
            };
            let mut buckets: Vec<Bucket> = ring
                .slots
                .iter()
                .filter(|slot| slot.number != EMPTY && (first..=last).contains(&slot.number))
                .map(|slot| Bucket {
                    start_ms: slot.number.saturating_mul(width),
                    min: slot.min,
                    max: slot.max,
                    avg: slot.sum / f64::from(slot.count.max(1)),
                    last: slot.last,
                    count: slot.count,
                })
                .collect();
            buckets.sort_by_key(|b| b.start_ms);
            answers.push(Answer {
                signal: signal.clone(),
                width_ms: width,
                buckets,
            });
        }
        Ok(answers)
    }
}

/// The trend read side follows the sealed log through the shared follower.
impl Feed for Trends {
    fn feed(&mut self, envelope: &Envelope) {
        if let Some(n) = number(envelope) {
            self.observe(n.device, n.address, n.at_ms, n.value);
        }
    }
}

#[cfg(test)]
mod tests;
