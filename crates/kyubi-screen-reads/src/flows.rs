//! Per source flow from the raw log: readings in the last seconds, reconnects and gaps over the
//! last 24 hours, connected since. Each sealed record touches one source's counters (a second
//! slot or an hour slot); a view sums bounded rings. Sources beyond `max_sources` and channels
//! beyond `max_channels` are counted, never kept.
use kyubi_core::{ChannelId, Envelope, Record, source_lifecycle::SourceTransition};
use kyubi_profiler::read::Feed;
use std::collections::HashMap;

const SECOND_MS: i64 = 1_000;
const HOUR_MS: i64 = 3_600_000;
/// Hours a "last 24 h" figure covers.
pub const HOURS: usize = 24;

/// Bounds of the flows read side (screens settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowSettings {
    /// Seconds a readings-per-second figure averages over.
    pub rate_window_s: u32,
    /// Sources kept; more are counted as not tracked.
    pub max_sources: usize,
    /// Channels whose source is remembered (gaps name a channel, not its source).
    pub max_channels: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Hour {
    /// Hour since the epoch this slot holds; another hour clears it.
    hour: i64,
    reconnects: u64,
    gaps: u64,
    missing_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Source {
    /// (second since the epoch, readings in it); ring of `rate_window_s + 1`.
    seconds: Vec<(i64, u64)>,
    hours: [Hour; HOURS],
    connected_since_ms: Option<i64>,
    /// Down after a fault (failed, read failed, still down); the next open is a reconnect.
    faulted: bool,
    last_reading_ms: Option<i64>,
    /// The second of the first reading seen: a source reading for less than the window is
    /// rated over the seconds it has read, not over the whole window.
    first_second: Option<i64>,
}

impl Source {
    fn new(window: u32) -> Self {
        Self {
            seconds: vec![(i64::MIN, 0); window as usize + 1],
            hours: [Hour::default(); HOURS],
            connected_since_ms: None,
            faulted: false,
            last_reading_ms: None,
            first_second: None,
        }
    }

    fn hour(&mut self, at_ms: i64) -> &mut Hour {
        let hour = at_ms.div_euclid(HOUR_MS);
        let slot = &mut self.hours[hour.rem_euclid(HOURS as i64) as usize];
        if slot.hour != hour {
            *slot = Hour {
                hour,
                ..Hour::default()
            };
        }
        slot
    }

    fn reading(&mut self, at_ms: i64, count: u64) {
        let second = at_ms.div_euclid(SECOND_MS);
        let len = self.seconds.len() as i64;
        let slot = &mut self.seconds[second.rem_euclid(len) as usize];
        if slot.0 != second {
            *slot = (second, 0);
        }
        slot.1 = slot.1.saturating_add(count);
        self.first_second = Some(self.first_second.map_or(second, |first| first.min(second)));
        self.last_reading_ms = Some(self.last_reading_ms.map_or(at_ms, |last| last.max(at_ms)));
    }
}

/// One source's flow as a view shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFlow {
    /// The configured source (device).
    pub source: String,
    /// Readings sealed in the last `window_s` whole seconds.
    pub window_readings: u64,
    /// The whole seconds `window_readings` covers: the window, or fewer for a source that has
    /// read for less than it; 0 before its first whole second (no rate yet).
    pub window_s: u32,
    /// Reopened after a fault in the last 24 hours.
    pub reconnects_24h: u64,
    /// Gaps opened in the last 24 hours.
    pub gaps_24h: u64,
    /// Time those gaps had missing at least, in milliseconds.
    pub missing_ms_24h: u64,
    /// Open since then, if open now.
    pub connected_since_ms: Option<i64>,
    /// The newest reading's receive time.
    pub last_reading_ms: Option<i64>,
}

/// The flows read side as kept between starts.
#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    settings: FlowSettings,
    sources: Vec<(String, Source)>,
    channels: Vec<([u8; 32], String)>,
    not_tracked: u64,
    unplaced_gaps: u64,
}

/// The flows read side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flows {
    settings: FlowSettings,
    sources: HashMap<String, Source>,
    channels: HashMap<ChannelId, String>,
    /// Records about sources beyond `max_sources`.
    not_tracked: u64,
    /// Gaps whose channel was never seen reading (its source is unknown).
    unplaced_gaps: u64,
}

impl Flows {
    /// An empty read side.
    pub fn new(settings: FlowSettings) -> Self {
        Self {
            settings,
            sources: HashMap::new(),
            channels: HashMap::new(),
            not_tracked: 0,
            unplaced_gaps: 0,
        }
    }

    fn source(&mut self, device: &str) -> Option<&mut Source> {
        if !self.sources.contains_key(device) {
            if self.sources.len() >= self.settings.max_sources {
                self.not_tracked += 1;
                return None;
            }
            self.sources
                .insert(device.to_owned(), Source::new(self.settings.rate_window_s));
        }
        self.sources.get_mut(device)
    }

    /// What a later start resumes from instead of reading the log again (audit N11).
    pub fn save(&self) -> Vec<u8> {
        let saved = Saved {
            settings: self.settings,
            sources: self
                .sources
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            channels: self
                .channels
                .iter()
                .map(|(k, v)| (*k.as_hash().as_bytes(), v.clone()))
                .collect(),
            not_tracked: self.not_tracked,
            unplaced_gaps: self.unplaced_gaps,
        };
        serde_json::to_vec(&saved).unwrap_or_default()
    }

    /// Take up what [`Flows::save`] kept, when it was kept with these settings. False (and
    /// nothing changed) for anything else.
    pub fn resume(&mut self, saved: &[u8]) -> bool {
        let Ok(saved) = serde_json::from_slice::<Saved>(saved) else {
            return false;
        };
        let window = self.settings.rate_window_s as usize + 1;
        if saved.settings != self.settings
            || saved.sources.iter().any(|(_, s)| s.seconds.len() != window)
        {
            return false;
        }
        self.sources = saved.sources.into_iter().collect();
        self.channels = saved
            .channels
            .into_iter()
            .map(|(k, v)| (ChannelId::from_hash(kyubi_core::Hash32::from_bytes(k)), v))
            .collect();
        self.not_tracked = saved.not_tracked;
        self.unplaced_gaps = saved.unplaced_gaps;
        true
    }

    /// Records about sources beyond `max_sources`.
    pub fn not_tracked(&self) -> u64 {
        self.not_tracked
    }

    /// Gaps on a channel never seen reading, so not placed on a source.
    pub fn unplaced_gaps(&self) -> u64 {
        self.unplaced_gaps
    }

    /// One source's flow as of `now_ms`, if any record named it.
    pub fn view(&self, source: &str, now_ms: i64) -> Option<SourceFlow> {
        let s = self.sources.get(source)?;
        let now_s = now_ms.div_euclid(SECOND_MS);
        // The whole seconds before this one, at most the window, and only those after the first
        // reading's second (usually begun part way): 20 readings in a source's first 2 whole
        // seconds are 10 a second, not 20 over the whole window.
        let window = s.first_second.map_or(0, |first| {
            (now_s - first - 1).clamp(0, i64::from(self.settings.rate_window_s))
        });
        let window_readings = s
            .seconds
            .iter()
            .filter(|(second, _)| *second < now_s && *second >= now_s - window)
            .map(|(_, n)| n)
            .sum();
        let now_h = now_ms.div_euclid(HOUR_MS);
        let recent = s
            .hours
            .iter()
            .filter(|h| h.hour <= now_h && h.hour > now_h - HOURS as i64);
        let (mut reconnects, mut gaps, mut missing) = (0, 0, 0_u64);
        for h in recent {
            reconnects += h.reconnects;
            gaps += h.gaps;
            missing = missing.saturating_add(h.missing_ms);
        }
        Some(SourceFlow {
            source: source.to_owned(),
            window_readings,
            window_s: u32::try_from(window).unwrap_or(self.settings.rate_window_s),
            reconnects_24h: reconnects,
            gaps_24h: gaps,
            missing_ms_24h: missing,
            connected_since_ms: s.connected_since_ms,
            last_reading_ms: s.last_reading_ms,
        })
    }

    /// Every tracked source's flow, by name.
    pub fn views(&self, now_ms: i64) -> Vec<SourceFlow> {
        let mut names: Vec<_> = self.sources.keys().collect();
        names.sort();
        names
            .into_iter()
            .filter_map(|name| self.view(name, now_ms))
            .collect()
    }
}

impl Feed for Flows {
    fn feed(&mut self, envelope: &Envelope) {
        let Ok(count) = kyubi_observation_contract::message_count(envelope.record()) else {
            return;
        };
        let Ok(view) = kyubi_observation_contract::reading_view(envelope) else {
            return;
        };
        let envelope = &*view;
        match envelope.record() {
            Record::RawPayload(reading) => {
                let device = reading.channel.device.as_str();
                let channel = reading.channel.id();
                if !self.channels.contains_key(&channel)
                    && self.channels.len() < self.settings.max_channels
                {
                    self.channels.insert(channel, device.to_owned());
                }
                let at = reading.t_wall.get();
                if let Some(source) = self.source(device) {
                    source.reading(at, count);
                }
            }
            Record::SourceLifecycle(event) => {
                let at = event.at.get();
                let Some(source) = self.source(event.device.as_str()) else {
                    return;
                };
                match &event.transition {
                    SourceTransition::Opened | SourceTransition::Recovered { .. } => {
                        if source.faulted {
                            source.hour(at).reconnects += 1;
                        }
                        source.faulted = false;
                        source.connected_since_ms.get_or_insert(at);
                    }
                    SourceTransition::Failed(_)
                    | SourceTransition::ReadFailed { .. }
                    | SourceTransition::StillDown { .. } => {
                        source.faulted = true;
                        source.connected_since_ms = None;
                    }
                    SourceTransition::Closed(_) => {
                        source.connected_since_ms = None;
                    }
                    SourceTransition::Revised => {}
                }
            }
            Record::DataGap(gap) => {
                let Some(device) = self.channels.get(&gap.channel).cloned() else {
                    self.unplaced_gaps += 1;
                    return;
                };
                let at = gap.detected_at.get();
                let missing = u64::try_from(at.saturating_sub(gap.last_seen.get())).unwrap_or(0);
                if let Some(source) = self.source(&device) {
                    let hour = source.hour(at);
                    hour.gaps += 1;
                    hour.missing_ms = hour.missing_ms.saturating_add(missing);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
