//! The maths engine's first rows over the sealed log, shaped for the engine bus: it subscribes
//! to sealed records (`Feed`), keeps its own state with a checkpoint (the last record taken;
//! the state is rebuilt from the log, as every read side here), hands out sealed results of its
//! own kinds (`MathsRecord`), answers a Look (`look`) and declares its budget (`budget`).
//! Report by exception: a clean reading produces nothing; a run of readings with the same
//! findings becomes one verdict when the findings change.
//!
//! Row 1, fast checks: quality, units, rate, range, spikes (a provisional verdict per run).
//! Row 2, change detection: the profiler's CUSUM onsets (they also feed the event clues).
//! Row 3, spectrum: the profiler's FFT sweep of fast tags, its verdict naming its window.
use crate::profile::{Findings, Outcome, Profiler};
use crate::read::Feed;

use kyubi_core::{DecodeError, Decoder, Encoder, Envelope, QualityClass, Record};
use std::collections::{BTreeMap, HashMap, VecDeque};

/// The maths engine's own numbers: the units table, its result queue and open runs.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MathsSettings {
    /// Unit -> the range any reading in it can have (`"%" = [0, 100]`).
    #[serde(default)]
    pub units: BTreeMap<String, [f64; 2]>,
    /// Results waiting to be sealed; more are counted as dropped (a consumer drains each step).
    pub max_results: usize,
    /// Tags with an open run of findings at once; more are counted, not followed.
    pub max_runs: usize,
}

/// A run of readings of one tag with the same findings, sealed as one provisional verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadingVerdict {
    /// The tag's source.
    pub device: String,
    /// Its address there.
    pub address: String,
    /// The findings, `Findings` flags.
    pub findings: u8,
    /// First record of the run.
    pub from_seq: u64,
    /// Last record of the run.
    pub to_seq: u64,
    /// Time of the first reading.
    pub from_ms: i64,
    /// Time of the last reading.
    pub to_ms: i64,
    /// Readings in the run.
    pub readings: u64,
}

/// A change of level (or of pace, for a tag that only counts up) began with record `seq`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeOnset {
    /// The tag's source.
    pub device: String,
    /// Its address there.
    pub address: String,
    /// The record it began with.
    pub seq: u64,
    /// Its time.
    pub at_ms: i64,
    /// Up (`true`) or down.
    pub rise: bool,
}

/// What a spectrum sweep found in a sealed window of one tag.
#[derive(Debug, Clone, PartialEq)]
pub struct SpectrumVerdict {
    /// The tag's source.
    pub device: String,
    /// Its address there.
    pub address: String,
    /// First record of the window.
    pub from_seq: u64,
    /// Last record of the window.
    pub to_seq: u64,
    /// Time of the first reading.
    pub from_ms: i64,
    /// Time of the last reading.
    pub to_ms: i64,
    /// Readings in the window.
    pub readings: u32,
    /// Strongest frequency, hertz.
    pub hz: f64,
    /// Its share of the window's power, 0 to 1.
    pub share: f64,
    /// The sweep ran because a change began, not on schedule.
    pub on_change: bool,
}

/// The maths engine's sealed results: named kinds, owned here (no row in config/kinds.toml).
#[derive(Debug, Clone, PartialEq)]
pub enum MathsRecord {
    /// Row 1.
    ReadingVerdict(ReadingVerdict),
    /// Row 2.
    ChangeOnset(ChangeOnset),
    /// Row 3.
    SpectrumVerdict(SpectrumVerdict),
}

fn put_tag(enc: &mut Encoder, device: &str, address: &str) {
    enc.text(device).text(address);
}

impl kyubi_core::RecordKind for MathsRecord {
    const NAMES: &'static [&'static str] = &["ReadingVerdict", "ChangeOnset", "SpectrumVerdict"];
    fn name(&self) -> &'static str {
        match self {
            Self::ReadingVerdict(_) => "ReadingVerdict",
            Self::ChangeOnset(_) => "ChangeOnset",
            Self::SpectrumVerdict(_) => "SpectrumVerdict",
        }
    }
    fn encode_body(&self, enc: &mut Encoder) {
        match self {
            Self::ReadingVerdict(v) => {
                put_tag(enc, &v.device, &v.address);
                enc.u8(v.findings)
                    .u64(v.from_seq)
                    .u64(v.to_seq)
                    .i64(v.from_ms)
                    .i64(v.to_ms)
                    .u64(v.readings);
            }
            Self::ChangeOnset(v) => {
                put_tag(enc, &v.device, &v.address);
                enc.u64(v.seq).i64(v.at_ms).u8(u8::from(v.rise));
            }
            Self::SpectrumVerdict(v) => {
                put_tag(enc, &v.device, &v.address);
                enc.u64(v.from_seq)
                    .u64(v.to_seq)
                    .i64(v.from_ms)
                    .i64(v.to_ms)
                    .u32(v.readings)
                    .u64(v.hz.to_bits())
                    .u64(v.share.to_bits())
                    .u8(u8::from(v.on_change));
            }
        }
    }
    fn decode_body(name: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let device = dec.text()?.to_owned();
        let address = dec.text()?.to_owned();
        let flag = |b: u8| b != 0;
        Ok(match name {
            "ReadingVerdict" => Self::ReadingVerdict(ReadingVerdict {
                device,
                address,
                findings: dec.u8()?,
                from_seq: dec.u64()?,
                to_seq: dec.u64()?,
                from_ms: dec.i64()?,
                to_ms: dec.i64()?,
                readings: dec.u64()?,
            }),
            "ChangeOnset" => Self::ChangeOnset(ChangeOnset {
                device,
                address,
                seq: dec.u64()?,
                at_ms: dec.i64()?,
                rise: flag(dec.u8()?),
            }),
            _ => Self::SpectrumVerdict(SpectrumVerdict {
                device,
                address,
                from_seq: dec.u64()?,
                to_seq: dec.u64()?,
                from_ms: dec.i64()?,
                to_ms: dec.i64()?,
                readings: dec.u32()?,
                hz: f64::from_bits(dec.u64()?),
                share: f64::from_bits(dec.u64()?),
                on_change: flag(dec.u8()?),
            }),
        })
    }
    fn check(&self) -> Result<(), String> {
        let (device, address) = match self {
            Self::ReadingVerdict(v) => (&v.device, &v.address),
            Self::ChangeOnset(v) => (&v.device, &v.address),
            Self::SpectrumVerdict(v) => (&v.device, &v.address),
        };
        if device.is_empty() || address.is_empty() {
            return Err("a maths result names its tag".into());
        }
        Ok(())
    }
}

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<MathsRecord>()]
}

/// What the maths engine holds at most and does per reading, declared for the engine bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Memory for tags, from the profiler's settings.
    pub memory_bytes: usize,
    /// Readings in one sweep window (a sweep costs one transform of it).
    pub sweep_samples: usize,
    /// Results waiting to be sealed at most.
    pub max_results: usize,
    /// Open runs at most.
    pub max_runs: usize,
}

/// One tag as the Look shows it: the profiler's numbers and the run still open.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The profiler's numbers and recent onsets.
    pub observed: kyubi_context::behaviour::Observed,
    /// The open run of findings, provisional until it closes.
    pub open: Option<ReadingVerdict>,
}

/// Counters of what was not kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MathsHealth {
    /// Results beyond `max_results`, not kept.
    pub dropped: u64,
    /// Readings of tags beyond `max_runs` with findings, not followed.
    pub not_followed: u64,
}

/// The maths engine over the profiler.
pub struct Maths {
    profiler: Profiler,
    settings: MathsSettings,
    units: HashMap<(String, String), String>,
    limits: HashMap<(String, String), (f64, f64)>,
    runs: HashMap<(String, String), ReadingVerdict>,
    results: VecDeque<MathsRecord>,
    position: Option<u64>,
    health: MathsHealth,
}

impl Maths {
    /// The engine over `profiler`.
    pub fn new(profiler: Profiler, settings: MathsSettings) -> Self {
        Self {
            profiler,
            settings,
            units: HashMap::new(),
            limits: HashMap::new(),
            runs: HashMap::new(),
            results: VecDeque::new(),
            position: None,
            health: MathsHealth::default(),
        }
    }

    /// The tag's unit (from its mapping), checked against the units table.
    pub fn declare_unit(&mut self, device: &str, address: &str, unit: &str) {
        self.units
            .insert((device.into(), address.into()), unit.into());
    }

    /// The tag's declared limits; without them the learnt span is used.
    pub fn declare_limits(&mut self, device: &str, address: &str, low: f64, high: f64) {
        self.limits
            .insert((device.into(), address.into()), (low, high));
    }

    /// Results to seal, oldest first; the queue is empty afterwards.
    pub fn take(&mut self) -> Vec<MathsRecord> {
        self.results.drain(..).collect()
    }

    /// The last record taken in: where a restart's replay can be checked against.
    pub fn checkpoint(&self) -> Option<u64> {
        self.position
    }

    /// What it holds at most.
    pub fn budget(&self) -> Budget {
        let settings = self.profiler.settings();
        Budget {
            memory_bytes: settings.memory_bytes.get(),
            sweep_samples: settings.sweep_samples.get(),
            max_results: self.settings.max_results,
            max_runs: self.settings.max_runs,
        }
    }

    /// Bytes the profiler accounts for its tags now.
    pub fn profiler_bytes(&self) -> usize {
        self.profiler.health().bytes
    }

    /// Counters of what was not kept.
    pub fn health(&self) -> MathsHealth {
        self.health
    }

    /// The Look of one tag as of `now_ms`.
    pub fn look(&self, device: &str, address: &str, now_ms: i64) -> Option<Look> {
        Some(Look {
            observed: self.profiler.observed(device, address, now_ms)?,
            open: self
                .runs
                .get(&(device.to_owned(), address.to_owned()))
                .cloned(),
        })
    }

    fn push(&mut self, record: MathsRecord) {
        if self.results.len() >= self.settings.max_results {
            self.health.dropped += 1;
        } else {
            self.results.push_back(record);
        }
    }

    /// Row 1's run bookkeeping: extend the open run or close it into a verdict.
    fn run(&mut self, key: (String, String), findings: Findings, seq: u64, at_ms: i64) {
        let open = self.runs.get_mut(&key);
        match open {
            Some(run) if run.findings == findings.0 => {
                (run.to_seq, run.to_ms) = (seq, at_ms);
                run.readings += 1;
                return;
            }
            _ => {}
        }
        if let Some(closed) = self.runs.remove(&key) {
            self.push(MathsRecord::ReadingVerdict(closed));
        }
        if findings.clean() {
            return;
        }
        if self.runs.len() >= self.settings.max_runs {
            self.health.not_followed += 1;
            return;
        }
        let (device, address) = key.clone();
        self.runs.insert(
            key,
            ReadingVerdict {
                device,
                address,
                findings: findings.0,
                from_seq: seq,
                to_seq: seq,
                from_ms: at_ms,
                to_ms: at_ms,
                readings: 1,
            },
        );
    }
}

impl Feed for Maths {
    fn feed(&mut self, envelope: &Envelope) {
        let seq = envelope.id().get();
        self.position = Some(seq);
        let Record::RawPayload(reading) = envelope.record() else {
            return;
        };
        let (device, address) = (
            reading.channel.device.as_str(),
            reading.channel.address.as_str(),
        );
        let at_ms = reading.t_origin.unwrap_or(reading.t_wall).get();
        let key = (device.to_owned(), address.to_owned());
        let Some(value) = crate::read::scalar(reading) else {
            return;
        };
        if reading
            .source_quality
            .is_some_and(|q| q.class == QualityClass::Bad)
        {
            // Kept and sealed as every reading; not profiled, and said once per run.
            self.run(key, Findings(Findings::BAD_QUALITY), seq, at_ms);
            return;
        }
        let limits = self.limits.get(&key).copied();
        let Outcome {
            mut findings,
            onset,
            swept,
        } = self
            .profiler
            .observe_at(device, address, seq, at_ms, value, limits);
        if let Some([low, high]) = self
            .units
            .get(&key)
            .and_then(|unit| self.settings.units.get(unit))
            && (value < *low || value > *high)
        {
            findings.0 |= Findings::OUT_OF_UNIT;
        }
        self.run(key, findings, seq, at_ms);
        if let Some(rise) = onset {
            self.push(MathsRecord::ChangeOnset(ChangeOnset {
                device: device.to_owned(),
                address: address.to_owned(),
                seq,
                at_ms,
                rise,
            }));
        }
        if let Some(swept) = swept {
            self.push(MathsRecord::SpectrumVerdict(SpectrumVerdict {
                device: device.to_owned(),
                address: address.to_owned(),
                from_seq: swept.from_seq,
                to_seq: swept.to_seq,
                from_ms: swept.from_ms,
                to_ms: swept.to_ms,
                readings: swept.readings,
                hz: swept.hz,
                share: swept.share,
                on_change: swept.on_change,
            }));
        }
    }
}

#[cfg(test)]
mod tests;
