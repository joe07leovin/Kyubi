//! Per-tag state of a fixed size and the numbers read from it. The floor rung runs for every
//! tag; following single frequencies and the full sweep run only where the pattern pack says.
use crate::spectrum::{Follow, strongest};
use kyubi_context::behaviour::{Observed, Onset, pattern_pack::Patterns};
use std::{collections::BTreeMap, num::NonZeroUsize, sync::Arc};

/// Distinct values remembered per tag; one more than this reads as "many".
const DISTINCT: usize = 8;
/// Shifts remembered per tag.
const ONSETS: usize = 8;
/// Frequencies followed per tag at most.
const FOLLOWED: usize = 2;
/// Changes before a tag is judged to move one way only.
const ONE_WAY_CHANGES: u64 = 8;
/// Readings from which the pace of a one-way tag is learnt, at first and after each shift.
const PACE_LEARN: u32 = 8;
/// Bytes a map entry costs beside its key and value; an estimate, on the high side.
const ENTRY_BYTES: usize = 64;

/// The profiler's budget and mechanism numbers; a settings file, never code.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// All the memory the profiler may hold for tags; a tag over it is counted, not profiled.
    pub memory_bytes: NonZeroUsize,
    /// Readings in one sweep window; a power of two.
    pub sweep_samples: NonZeroUsize,
    /// Readings between two scheduled sweeps of a tag.
    pub sweep_every: NonZeroUsize,
    /// Readings in one block of a followed frequency.
    pub follow_samples: NonZeroUsize,
    /// A reading larger than this either way is refused as absurd.
    pub absurd: f64,
    /// A change of at least this share of the spread seen so far counts as a step.
    pub step_share: f64,
    /// A fall of at least this share of the spread seen so far counts as a reset.
    pub reset_share: f64,
    /// How fast the running level follows the readings, 0 to 1.
    pub level_gain: f64,
}

impl Settings {
    /// Refuse numbers the mechanisms cannot work with.
    ///
    /// # Errors
    /// A window is not a power of two or a share is not a finite positive number.
    pub fn validate(&self) -> Result<(), String> {
        let share = |v: f64| v.is_finite() && v > 0.0 && v <= 1.0;
        if !self.sweep_samples.is_power_of_two()
            || self.sweep_samples.get() < 4
            || u32::try_from(self.follow_samples.get()).is_err()
            || !(self.absurd.is_finite() && self.absurd > 0.0)
            || !share(self.step_share)
            || !share(self.reset_share)
            || !share(self.level_gain)
        {
            return Err("profiler settings need power-of-two windows and shares in (0, 1]".into());
        }
        Ok(())
    }
}

/// What the profiler holds and what it turned away. Counters only grow; nothing is dropped
/// from the log, a refused reading is only not profiled.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Health {
    /// Tags profiled.
    pub tags: usize,
    /// Bytes accounted for them.
    pub bytes: usize,
    /// Readings of tags the budget had no room for.
    pub not_profiled: u64,
    /// Readings refused: not a number, infinite or absurd.
    pub refused: u64,
    /// Tags the pack assigned a costlier rung that the budget had no room for.
    pub rungs_refused: u64,
}

struct Sweep {
    ring: Box<[f32]>,
    at: usize,
    filled: usize,
    since: usize,
    shifted: bool,
    tone_hz: f64,
    tone_share: f64,
}

#[derive(Default)]
struct Tag {
    count: u64,
    refused: u64,
    min: f64,
    max: f64,
    mean: f64,
    squares: f64,
    first_ms: i64,
    last_ms: i64,
    last_change_ms: i64,
    longest_flat_ms: i64,
    last: f64,
    changes: u64,
    rises: u64,
    falls: u64,
    resets: u64,
    steps: u64,
    moved: f64,
    distinct: [f64; DISTINCT],
    distinct_len: u8,
    whole: bool,
    level: f64,
    spread: f64,
    /// A tag that moves one way only is watched by its pace, not its level.
    by_pace: bool,
    pace: f64,
    pace_spread: f64,
    pace_learnt: u32,
    /// Direction of the level shift still under way: 1 up, -1 down, 0 none.
    under_way: i8,
    up: f64,
    down: f64,
    onsets: [Onset0; ONSETS],
    onset_at: u8,
    shifts: u64,
    assigned: bool,
    follows: Option<Box<[Follow; FOLLOWED]>>,
    sweep: Option<Box<Sweep>>,
}

#[derive(Clone, Copy, Default)]
struct Onset0 {
    at_ms: i64,
    rise: bool,
    set: bool,
}

/// Per-tag profiles within a memory budget.
pub struct Profiler {
    settings: Settings,
    patterns: Arc<Patterns>,
    tags: BTreeMap<String, Tag>,
    key: String,
    scratch: (Vec<f64>, Vec<f64>),
    health: Health,
}

fn key_into(out: &mut String, device: &str, address: &str) {
    out.clear();
    out.push_str(device);
    out.push('\u{1f}');
    out.push_str(address);
}

impl Profiler {
    /// An empty profiler; the sweep's scratch space is taken from the budget up front.
    ///
    /// # Errors
    /// The settings are invalid or the budget cannot hold the sweep's scratch space.
    pub fn new(settings: Settings, patterns: Arc<Patterns>) -> Result<Self, String> {
        settings.validate()?;
        let window = settings.sweep_samples.get();
        let scratch_bytes = 2 * window * size_of::<f64>();
        if scratch_bytes >= settings.memory_bytes.get() {
            return Err("the profiler's memory budget is smaller than one sweep window".into());
        }
        Ok(Self {
            settings,
            patterns,
            tags: BTreeMap::new(),
            key: String::new(),
            scratch: (vec![0.0; window], vec![0.0; window]),
            health: Health {
                bytes: scratch_bytes,
                ..Health::default()
            },
        })
    }

    /// Use another pattern pack from now on. Floor numbers stay; rungs are assigned again.
    pub fn swap(&mut self, patterns: Arc<Patterns>) {
        self.patterns = patterns;
        let mut freed = 0;
        for tag in self.tags.values_mut() {
            tag.assigned = false;
            tag.shifts = 0;
            tag.onset_at = 0;
            tag.onsets = [Onset0::default(); ONSETS];
            (tag.up, tag.down, tag.pace_learnt) = (0.0, 0.0, 0);
            if tag.follows.take().is_some() {
                freed += size_of::<[Follow; FOLLOWED]>();
            }
            if let Some(sweep) = tag.sweep.take() {
                freed += size_of::<Sweep>() + sweep.ring.len() * size_of::<f32>();
            }
        }
        self.health.bytes -= freed;
    }

    /// What is held and what was turned away.
    pub fn health(&self) -> Health {
        self.health
    }

    /// One reading of one tag. A value that is not a finite, sane number is refused and
    /// counted; a tag the budget has no room for is counted and not profiled.
    pub fn observe(&mut self, device: &str, address: &str, at_ms: i64, value: f64) {
        key_into(&mut self.key, device, address);
        if !self.tags.contains_key(self.key.as_str()) {
            let cost = size_of::<Tag>() + self.key.len() + ENTRY_BYTES;
            if self.health.bytes.saturating_add(cost) > self.settings.memory_bytes.get() {
                self.health.not_profiled += 1;
                return;
            }
            self.health.bytes += cost;
            self.health.tags += 1;
            self.tags.insert(
                self.key.clone(),
                Tag {
                    whole: true,
                    ..Tag::default()
                },
            );
        }
        let Some(tag) = self.tags.get_mut(self.key.as_str()) else {
            return;
        };
        if !value.is_finite() || value.abs() > self.settings.absurd {
            tag.refused += 1;
            self.health.refused += 1;
            return;
        }
        let thresholds = &self.patterns.data().thresholds;
        let warm = tag.count >= thresholds.warmup_samples;
        let before = tag.level;
        if tag.count == 0 {
            (tag.min, tag.max, tag.mean, tag.level, tag.last) = (value, value, value, value, value);
            (tag.first_ms, tag.last_ms, tag.last_change_ms) = (at_ms, at_ms, at_ms);
        } else {
            let delta = value - tag.last;
            let span = tag.max - tag.min;
            if delta != 0.0 {
                tag.changes += 1;
                if delta > 0.0 {
                    tag.rises += 1;
                } else {
                    tag.falls += 1;
                }
                tag.moved += delta.abs();
                if span > 0.0 && warm {
                    if delta.abs() >= self.settings.step_share * span {
                        tag.steps += 1;
                    }
                    if -delta >= self.settings.reset_share * span {
                        tag.resets += 1;
                    }
                }
                if at_ms >= tag.last_change_ms {
                    tag.longest_flat_ms = tag.longest_flat_ms.max(at_ms - tag.last_change_ms);
                    tag.last_change_ms = at_ms;
                }
            }
            // A tag that only ever moves one way (it counts or totals) is always away from
            // its running level, so its level says nothing: its shifts are changes of pace.
            let one_way = thresholds.one_way_share > 0.0
                && tag.changes >= ONE_WAY_CHANGES
                && tag.rises.max(tag.falls) as f64 >= thresholds.one_way_share * tag.changes as f64;
            if one_way != tag.by_pace {
                tag.by_pace = one_way;
                (tag.up, tag.down, tag.pace_learnt) = (0.0, 0.0, 0);
            }
            let elapsed = at_ms.saturating_sub(tag.last_ms);
            let mut shifted = None;
            if thresholds.shift_limit > 0.0 && warm && tag.by_pace {
                let forward = if tag.rises >= tag.falls { 1.0 } else { -1.0 };
                // A start-again against the direction (a counter wrapping) is not a pace.
                let restart = span > 0.0 && -delta * forward >= self.settings.reset_share * span;
                if elapsed > 0 && !restart {
                    let pace = delta / elapsed as f64;
                    if tag.pace_learnt < PACE_LEARN {
                        tag.pace_learnt += 1;
                        let n = f64::from(tag.pace_learnt);
                        let off = pace - tag.pace;
                        if tag.pace_learnt == 1 {
                            (tag.pace, tag.pace_spread) = (pace, 0.0);
                        } else {
                            tag.pace += off / n;
                            tag.pace_spread += (off * (pace - tag.pace) - tag.pace_spread) / n;
                        }
                    } else {
                        let deviation = tag
                            .pace_spread
                            .max(0.0)
                            .sqrt()
                            .max(tag.pace.abs() * thresholds.tolerance)
                            .max(f64::MIN_POSITIVE);
                        let z = ((pace - tag.pace) / deviation).clamp(-1e6, 1e6);
                        tag.up = (tag.up + z - thresholds.shift_slack).max(0.0);
                        tag.down = (tag.down - z - thresholds.shift_slack).max(0.0);
                        let rise = tag.up > thresholds.shift_limit;
                        if rise || tag.down > thresholds.shift_limit {
                            shifted = Some(rise);
                            // Learn the new pace afresh before judging it.
                            (tag.up, tag.down, tag.pace_learnt) = (0.0, 0.0, 0);
                        } else {
                            let gain = self.settings.level_gain;
                            let off = pace - tag.pace;
                            tag.pace += gain * off;
                            tag.pace_spread += gain * (off * off - tag.pace_spread);
                        }
                    }
                }
            } else if thresholds.shift_limit > 0.0
                && warm
                && elapsed >= 0
                && tag.under_way != 0
                && delta * f64::from(tag.under_way) > 0.0
            {
                // Still going the way it shifted: the same shift, not a new one.
                (tag.up, tag.down, tag.level) = (0.0, 0.0, value);
            } else if thresholds.shift_limit > 0.0 && warm && elapsed >= 0 {
                tag.under_way = 0;
                // Two-sided cumulative sum against the running level, in standard deviations.
                let deviation = tag.spread.sqrt().max(span * 1e-3).max(f64::MIN_POSITIVE);
                let z = ((value - tag.level) / deviation).clamp(-1e6, 1e6);
                tag.up = (tag.up + z - thresholds.shift_slack).max(0.0);
                tag.down = (tag.down - z - thresholds.shift_slack).max(0.0);
                let rise = tag.up > thresholds.shift_limit;
                if rise || tag.down > thresholds.shift_limit {
                    shifted = Some(rise);
                    tag.under_way = if rise { 1 } else { -1 };
                    (tag.up, tag.down, tag.level) = (0.0, 0.0, value);
                }
            }
            if let Some(rise) = shifted {
                tag.onsets[usize::from(tag.onset_at) % ONSETS] = Onset0 {
                    at_ms,
                    rise,
                    set: true,
                };
                tag.onset_at = (tag.onset_at + 1) % ONSETS as u8;
                tag.shifts += 1;
                if let Some(sweep) = &mut tag.sweep {
                    sweep.shifted = true;
                }
            }
            let gain = self.settings.level_gain;
            let off = value - tag.level;
            tag.level += gain * off;
            tag.spread += gain * (off * off - tag.spread);
            tag.min = tag.min.min(value);
            tag.max = tag.max.max(value);
            tag.last = value;
            tag.last_ms = tag.last_ms.max(at_ms);
        }
        tag.count += 1;
        let n = tag.count as f64;
        let d = value - tag.mean;
        tag.mean += d / n;
        tag.squares += d * (value - tag.mean);
        tag.whole &= value.fract() == 0.0;
        let len = usize::from(tag.distinct_len);
        if len <= DISTINCT && !tag.distinct[..len.min(DISTINCT)].contains(&value) {
            if len < DISTINCT {
                tag.distinct[len] = value;
            }
            tag.distinct_len += 1;
        }
        if !tag.assigned && tag.count >= thresholds.warmup_samples.max(2) {
            tag.assigned = true;
            let observed = numbers(tag, tag.last_ms);
            if let Some(rung) = self.patterns.rung(&observed) {
                let follow = if rung.track_hz.is_empty() {
                    0
                } else {
                    size_of::<[Follow; FOLLOWED]>()
                };
                let window = self.settings.sweep_samples.get();
                let sweep = if rung.sweep {
                    size_of::<Sweep>() + window * size_of::<f32>()
                } else {
                    0
                };
                if self.health.bytes.saturating_add(follow + sweep)
                    > self.settings.memory_bytes.get()
                {
                    self.health.rungs_refused += 1;
                } else {
                    self.health.bytes += follow + sweep;
                    if follow > 0 {
                        let mut follows = [Follow::new(f64::NAN); FOLLOWED];
                        for (slot, hz) in follows.iter_mut().zip(&rung.track_hz) {
                            *slot = Follow::new(*hz);
                        }
                        tag.follows = Some(Box::new(follows));
                    }
                    if sweep > 0 {
                        tag.sweep = Some(Box::new(Sweep {
                            ring: vec![0.0; window].into_boxed_slice(),
                            at: 0,
                            filled: 0,
                            // The first full window is swept at once, later ones on schedule.
                            since: self.settings.sweep_every.get(),
                            shifted: false,
                            tone_hz: f64::NAN,
                            tone_share: f64::NAN,
                        }));
                    }
                }
            }
        }
        if tag.follows.is_none() && tag.sweep.is_none() {
            return;
        }
        let rate = rate(tag);
        let sample = value - before;
        if let Some(follows) = &mut tag.follows {
            let block = u32::try_from(self.settings.follow_samples.get()).unwrap_or(u32::MAX);
            for follow in follows.iter_mut().filter(|f| f.hz.is_finite()) {
                follow.push(sample, rate, block);
            }
        }
        if let Some(sweep) = &mut tag.sweep {
            let window = sweep.ring.len();
            sweep.ring[sweep.at] = value as f32;
            sweep.at = (sweep.at + 1) % window;
            sweep.filled = (sweep.filled + 1).min(window);
            sweep.since += 1;
            let due = sweep.since >= self.settings.sweep_every.get() || sweep.shifted;
            if sweep.filled == window && due {
                let (re, im) = (&mut self.scratch.0, &mut self.scratch.1);
                for (i, slot) in re.iter_mut().enumerate() {
                    *slot = f64::from(sweep.ring[(sweep.at + i) % window]);
                }
                (sweep.tone_hz, sweep.tone_share) =
                    strongest(re, im, rate).unwrap_or((f64::NAN, f64::NAN));
                (sweep.since, sweep.shifted) = (0, false);
            }
        }
    }

    /// The numbers and recent shifts of one tag as of `now_ms`; `None` when it is not profiled.
    pub fn observed(&self, device: &str, address: &str, now_ms: i64) -> Option<Observed> {
        let mut key = String::with_capacity(device.len() + address.len() + 1);
        key_into(&mut key, device, address);
        self.tags.get(&key).map(|tag| numbers(tag, now_ms))
    }

    /// The tag's latest shift at or after `since_ms`, if any.
    pub fn shifted_since(&self, device: &str, address: &str, since_ms: i64) -> Option<Onset> {
        self.observed(device, address, since_ms)?
            .onsets
            .into_iter()
            .rev()
            .find(|o| o.at_ms >= since_ms)
    }
}

/// Readings per second, from the mean time between readings.
fn rate(tag: &Tag) -> f64 {
    let elapsed = tag.last_ms.saturating_sub(tag.first_ms);
    if tag.count < 2 || elapsed <= 0 {
        return f64::NAN;
    }
    (tag.count - 1) as f64 * 1000.0 / elapsed as f64
}

fn numbers(tag: &Tag, now_ms: i64) -> Observed {
    let mut out = Observed::default();
    let mut put = |name: &str, value: f64| {
        if value.is_finite() {
            out.numbers.insert(name.to_owned(), value);
        }
    };
    put("refused", tag.refused as f64);
    put("count", tag.count as f64);
    if tag.count > 0 {
        let span = tag.max - tag.min;
        let seconds = tag.last_ms.saturating_sub(tag.first_ms) as f64 / 1000.0;
        let share = |part: u64| {
            if tag.changes == 0 {
                0.0
            } else {
                part as f64 / tag.changes as f64
            }
        };
        put("min", tag.min);
        put("max", tag.max);
        put("span", span);
        put("mean", tag.mean);
        put(
            "deviation",
            (tag.squares / tag.count as f64).max(0.0).sqrt(),
        );
        put("distinct", f64::from(tag.distinct_len));
        put("whole", f64::from(u8::from(tag.whole)));
        put("changes", tag.changes as f64);
        put("change_rate", tag.changes as f64 / seconds);
        put("rises", tag.rises as f64);
        put("falls", tag.falls as f64);
        put("rise_share", share(tag.rises));
        put("resets", tag.resets as f64);
        put("steps", tag.steps as f64);
        put("step_share", share(tag.steps));
        put("jitter", tag.moved / tag.changes.max(1) as f64 / span);
        put("flat_ms", tag.longest_flat_ms as f64);
        put(
            "still_ms",
            now_ms.max(tag.last_ms).saturating_sub(tag.last_change_ms) as f64,
        );
        put("sample_ms", 1000.0 / rate(tag));
        put("shifts", tag.shifts as f64);
    }
    if let Some(best) = tag
        .follows
        .iter()
        .flat_map(|f| f.iter())
        .filter(|f| f.share.is_finite())
        .max_by(|a, b| a.share.total_cmp(&b.share))
    {
        put("track_hz", best.hz);
        put("track_share", best.share);
    }
    if let Some(sweep) = &tag.sweep {
        put("tone_hz", sweep.tone_hz);
        put("tone_share", sweep.tone_share);
    }
    let at = usize::from(tag.onset_at);
    out.onsets = (0..ONSETS)
        .map(|i| tag.onsets[(at + i) % ONSETS])
        .filter(|o| o.set)
        .map(|o| Onset {
            at_ms: o.at_ms,
            rise: o.rise,
        })
        .collect();
    out
}
