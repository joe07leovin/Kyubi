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
//! Row 4, AR poles: declared tags, a least-squares AR fit per window; the dominant pole near or
//! past the unit circle is a verdict naming the window.
//! Row 5, conservation: balances declared as data; a window whose residual is past tolerance,
//! or that misses a term, is a verdict naming the balance, its tags and the window.
use crate::profile::{Findings, Outcome, Profiler};

pub mod balance;
pub mod poles;
use crate::read::Feed;
use balance::{BalanceSettings, BalanceState, Follow};
use poles::{NotFitted, PoleSettings, PoleState, Ring};

use kyubi_core::{DecodeError, Decoder, Encoder, Envelope, QualityClass, Record};
use std::collections::{BTreeMap, HashMap, VecDeque};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FitLimits {
    max_order: usize,
    max_window: usize,
    min_readings_per_pole: usize,
    max_root_iterations: usize,
    max_terms: usize,
}

fn fit_limits() -> Result<&'static FitLimits, &'static str> {
    static LIMITS: std::sync::LazyLock<Result<FitLimits, toml::de::Error>> =
        std::sync::LazyLock::new(|| {
            toml::from_str(include_str!("../../../config/maths-fit-limits.toml"))
        });
    LIMITS.as_ref().map_err(|_| "invalid maths fit limits")
}

fn verdict_limits(kind: &str) -> Result<&'static FitLimits, DecodeError> {
    fit_limits().map_err(|reason| {
        DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
            kind: kind.to_owned(),
            reason: reason.to_owned(),
        })
    })
}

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
    /// Row 4.
    pub poles: PoleSettings,
    /// Row 5.
    pub balances: BalanceSettings,
}

impl MathsSettings {
    /// Refuse numbers the rows cannot work with.
    ///
    /// # Errors
    /// The setting that is out of range, in words.
    pub fn check(&self) -> Result<(), String> {
        if self
            .units
            .iter()
            .any(|(_, [low, high])| !(low.is_finite() && high.is_finite() && low <= high))
        {
            return Err("units: each range is two numbers, low first".into());
        }
        self.poles.check()?;
        self.balances.check()
    }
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

/// The dominant AR pole of a declared tag near or past the unit circle in a sealed window, or
/// back inside after one that was.
#[derive(Debug, Clone, PartialEq)]
pub struct PoleVerdict {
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
    /// Every pole as (radius, angle in radians), largest radius first.
    pub poles: Vec<(f64, f64)>,
    /// The dominant pole's radius.
    pub radius: f64,
    /// Its damping ratio (0: sustained oscillation; below 0: growing).
    pub damping: f64,
    /// Its natural frequency, hertz.
    pub natural_hz: f64,
    /// Inside, near or outside.
    pub state: PoleState,
}

/// A balance's window whose residual is past tolerance or that misses a term (a gap, with its
/// reason), or the first window that holds again after one of those.
#[derive(Debug, Clone, PartialEq)]
pub struct BalanceVerdict {
    /// The balance, as declared.
    pub name: String,
    /// Its unit.
    pub unit: String,
    /// Its terms' tags, `device/address`, as declared.
    pub tags: Vec<String>,
    /// Window start.
    pub from_ms: i64,
    /// Window end (exclusive).
    pub to_ms: i64,
    /// First record read for the window.
    pub from_seq: u64,
    /// Last record read for the window.
    pub to_seq: u64,
    /// What flows in (0 for a gap).
    pub inflow: f64,
    /// What flows out (0 for a gap).
    pub outflow: f64,
    /// What is stored, per second (0 for a gap).
    pub stored: f64,
    /// in - out - stored (0 for a gap).
    pub residual: f64,
    /// Residual allowed in this window.
    pub allowed: f64,
    /// Holds, off or gap.
    pub state: BalanceState,
    /// Why it is a gap; empty otherwise.
    pub reason: String,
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
    /// Row 4.
    PoleVerdict(PoleVerdict),
    /// Row 5.
    BalanceVerdict(BalanceVerdict),
}

fn put_tag(enc: &mut Encoder, device: &str, address: &str) {
    enc.text(device).text(address);
}

impl kyubi_core::RecordKind for MathsRecord {
    const NAMES: &'static [&'static str] = &[
        "ReadingVerdict",
        "ChangeOnset",
        "SpectrumVerdict",
        "PoleVerdict",
        "BalanceVerdict",
    ];
    fn name(&self) -> &'static str {
        match self {
            Self::ReadingVerdict(_) => "ReadingVerdict",
            Self::ChangeOnset(_) => "ChangeOnset",
            Self::SpectrumVerdict(_) => "SpectrumVerdict",
            Self::PoleVerdict(_) => "PoleVerdict",
            Self::BalanceVerdict(_) => "BalanceVerdict",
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
            Self::PoleVerdict(v) => {
                put_tag(enc, &v.device, &v.address);
                enc.u64(v.from_seq)
                    .u64(v.to_seq)
                    .i64(v.from_ms)
                    .i64(v.to_ms)
                    .u32(v.readings)
                    .u32(u32::try_from(v.poles.len()).unwrap_or(u32::MAX));
                for (radius, angle) in &v.poles {
                    enc.u64(radius.to_bits()).u64(angle.to_bits());
                }
                enc.u64(v.radius.to_bits())
                    .u64(v.damping.to_bits())
                    .u64(v.natural_hz.to_bits())
                    .u8(v.state.code());
            }
            Self::BalanceVerdict(v) => {
                put_tag(enc, &v.name, &v.unit);
                enc.u32(u32::try_from(v.tags.len()).unwrap_or(u32::MAX));
                for tag in &v.tags {
                    enc.text(tag);
                }
                enc.i64(v.from_ms)
                    .i64(v.to_ms)
                    .u64(v.from_seq)
                    .u64(v.to_seq)
                    .u64(v.inflow.to_bits())
                    .u64(v.outflow.to_bits())
                    .u64(v.stored.to_bits())
                    .u64(v.residual.to_bits())
                    .u64(v.allowed.to_bits())
                    .u8(v.state.code())
                    .text(&v.reason);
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
            "PoleVerdict" => {
                let (from_seq, to_seq, from_ms, to_ms, readings) =
                    (dec.u64()?, dec.u64()?, dec.i64()?, dec.i64()?, dec.u32()?);
                let count = dec.u32()?;
                let limit = verdict_limits(name)?.max_order;
                if count as usize > limit {
                    return Err(DecodeError::Oversized {
                        field: "pole verdict poles",
                        limit: limit.saturating_mul(size_of::<(f64, f64)>()),
                    });
                }
                let mut poles = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    poles.push((f64::from_bits(dec.u64()?), f64::from_bits(dec.u64()?)));
                }
                Self::PoleVerdict(PoleVerdict {
                    device,
                    address,
                    from_seq,
                    to_seq,
                    from_ms,
                    to_ms,
                    readings,
                    poles,
                    radius: f64::from_bits(dec.u64()?),
                    damping: f64::from_bits(dec.u64()?),
                    natural_hz: f64::from_bits(dec.u64()?),
                    state: PoleState::from_code(dec.u8()?),
                })
            }
            "BalanceVerdict" => {
                let count = dec.u32()?;
                let limit = verdict_limits(name)?.max_terms;
                if count as usize > limit {
                    return Err(DecodeError::Oversized {
                        field: "balance verdict tags",
                        limit,
                    });
                }
                let mut tags = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    tags.push(dec.text()?.to_owned());
                }
                Self::BalanceVerdict(BalanceVerdict {
                    name: device,
                    unit: address,
                    tags,
                    from_ms: dec.i64()?,
                    to_ms: dec.i64()?,
                    from_seq: dec.u64()?,
                    to_seq: dec.u64()?,
                    inflow: f64::from_bits(dec.u64()?),
                    outflow: f64::from_bits(dec.u64()?),
                    stored: f64::from_bits(dec.u64()?),
                    residual: f64::from_bits(dec.u64()?),
                    allowed: f64::from_bits(dec.u64()?),
                    state: BalanceState::from_code(dec.u8()?),
                    reason: dec.text()?.to_owned(),
                })
            }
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
            Self::PoleVerdict(v) => (&v.device, &v.address),
            Self::BalanceVerdict(v) => (&v.name, &v.unit),
        };
        if device.is_empty() || address.is_empty() {
            return Err("a maths result names its tag (a balance its name and unit)".into());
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
    /// Tags fitted for poles at most, and the bytes each holds.
    pub pole_tags: usize,
    /// Bytes one pole tag holds.
    pub pole_tag_bytes: usize,
    /// Balances at most.
    pub balances: usize,
    /// Bytes the declared balances hold at most.
    pub balance_bytes: usize,
}

/// One tag as the Look shows it: the profiler's numbers and the run still open.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The profiler's numbers and recent onsets.
    pub observed: kyubi_context::behaviour::Observed,
    /// The open run of findings, provisional until it closes.
    pub open: Option<ReadingVerdict>,
}

/// One declared tag's poles as the Look shows them.
#[derive(Debug, Clone, PartialEq)]
pub struct PoleLook {
    /// The last window's fit, or why there was none (none before the first window is full).
    pub last: Option<Result<poles::Fit, NotFitted>>,
    /// Readings in the window being filled.
    pub filled: usize,
    /// Readings per window.
    pub window: usize,
}

/// One balance as the Look shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct BalanceLook {
    /// The last closed window (holds included), none before the first closes.
    pub last: Option<balance::Closed>,
    /// Windows waiting for late readings.
    pub open: usize,
}

/// Counters of what was not kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MathsHealth {
    /// Results beyond `max_results`, not kept.
    pub dropped: u64,
    /// Readings of tags beyond `max_runs` with findings, not followed.
    pub not_followed: u64,
    /// Tags declared for poles beyond `poles.max_tags`, not fitted.
    pub pole_tags_refused: u64,
    /// Pole windows not fitted (flat, uneven, changed, broken, singular).
    pub windows_not_fitted: u64,
    /// Readings for a balance window already closed (or past the open windows): not counted.
    pub late_readings: u64,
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
    rings: HashMap<(String, String), Ring>,
    balances: Vec<Follow>,
    terms: HashMap<(String, String), Vec<(usize, usize)>>,
}

impl Maths {
    /// The engine over `profiler`.
    ///
    /// # Errors
    /// A setting out of range, in words.
    pub fn new(profiler: Profiler, settings: MathsSettings) -> Result<Self, String> {
        settings.check()?;
        Ok(Self {
            profiler,
            settings,
            units: HashMap::new(),
            limits: HashMap::new(),
            runs: HashMap::new(),
            results: VecDeque::new(),
            position: None,
            health: MathsHealth::default(),
            rings: HashMap::new(),
            balances: Vec::new(),
            terms: HashMap::new(),
        })
    }

    /// Follow the balances declared in `text` (config/maths-balances.toml), in place of any
    /// followed before; returns how many.
    ///
    /// # Errors
    /// What is wrong with the file; the balances followed before are kept.
    pub fn declare_balances(&mut self, text: &str) -> Result<usize, String> {
        let declared = balance::parse(text, &self.settings.balances)?;
        let mut terms: HashMap<(String, String), Vec<(usize, usize)>> = HashMap::new();
        for (b, declared) in declared.iter().enumerate() {
            for (t, term) in declared.terms.iter().enumerate() {
                terms
                    .entry((term.device.clone(), term.address.clone()))
                    .or_default()
                    .push((b, t));
            }
        }
        self.balances = declared.into_iter().map(Follow::new).collect();
        self.terms = terms;
        Ok(self.balances.len())
    }

    /// The Look of one balance.
    pub fn balance_look(&self, name: &str) -> Option<BalanceLook> {
        let follow = self.balances.iter().find(|f| f.balance.name == name)?;
        Some(BalanceLook {
            last: follow.last().cloned(),
            open: follow.open_windows(),
        })
    }

    /// Fit the tag's poles window by window; `false` (and counted) past `poles.max_tags`.
    pub fn declare_poles(&mut self, device: &str, address: &str) -> bool {
        let key = (device.to_owned(), address.to_owned());
        if self.rings.contains_key(&key) {
            return true;
        }
        if self.rings.len() >= self.settings.poles.max_tags {
            self.health.pole_tags_refused += 1;
            return false;
        }
        self.rings.insert(key, Ring::new(&self.settings.poles));
        true
    }

    /// The Look of one declared tag's poles.
    pub fn pole_look(&self, device: &str, address: &str) -> Option<PoleLook> {
        let ring = self.rings.get(&(device.to_owned(), address.to_owned()))?;
        Some(PoleLook {
            last: ring.last().cloned(),
            filled: ring.filled(),
            window: self.settings.poles.window,
        })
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
            pole_tags: self.settings.poles.max_tags,
            pole_tag_bytes: Ring::new(&self.settings.poles).bytes(),
            balances: self.settings.balances.max_balances,
            balance_bytes: self
                .balances
                .iter()
                .map(|f| f.bytes(&self.settings.balances))
                .sum(),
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

    /// Row 4: the reading into its tag's window; a full window may become a verdict.
    fn poles(&mut self, key: &(String, String), seq: u64, at_ms: i64, value: f64) {
        let Some(ring) = self.rings.get_mut(key) else {
            return;
        };
        let Some(window) = ring.push(&self.settings.poles, seq, at_ms, value) else {
            return;
        };
        let fit = match window.fit {
            Ok(fit) => fit,
            Err(_) => {
                self.health.windows_not_fitted += 1;
                return;
            }
        };
        // By exception: near or outside, and once when back inside.
        if fit.state == PoleState::Inside && window.before == PoleState::Inside {
            return;
        }
        self.push(MathsRecord::PoleVerdict(PoleVerdict {
            device: key.0.clone(),
            address: key.1.clone(),
            from_seq: window.from_seq,
            to_seq: window.to_seq,
            from_ms: window.from_ms,
            to_ms: window.to_ms,
            readings: window.readings,
            poles: fit.poles,
            radius: fit.radius,
            damping: fit.damping,
            natural_hz: fit.natural_hz,
            state: fit.state,
        }));
    }

    /// Row 5: a good reading into its balances' windows; windows past their settle time close.
    fn balances(&mut self, key: &(String, String), value: Option<f64>, seq: u64, at_ms: i64) {
        let Some(terms) = self.terms.get(key) else {
            return;
        };
        let mut closed = Vec::new();
        for &(b, t) in terms {
            let follow = &mut self.balances[b];
            for window in follow.close(&self.settings.balances, at_ms, &self.units) {
                closed.push((b, window));
            }
            if let Some(value) = value
                && !follow.take(&self.settings.balances, t, seq, at_ms, value)
            {
                self.health.late_readings += 1;
            }
        }
        for (b, window) in closed {
            // By exception: off or a gap, and once when it holds again.
            if window.state == BalanceState::Holds && window.before == BalanceState::Holds {
                continue;
            }
            let declared = &self.balances[b].balance;
            let record = MathsRecord::BalanceVerdict(BalanceVerdict {
                name: declared.name.clone(),
                unit: declared.unit.clone(),
                tags: declared
                    .terms
                    .iter()
                    .map(|t| format!("{}/{}", t.device, t.address))
                    .collect(),
                from_ms: window.from_ms,
                to_ms: window.to_ms,
                from_seq: window.from_seq,
                to_seq: window.to_seq,
                inflow: window.inflow,
                outflow: window.outflow,
                stored: window.stored,
                residual: window.residual,
                allowed: window.allowed,
                state: window.state,
                reason: window.reason,
            });
            self.push(record);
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
        let good = !reading
            .source_quality
            .is_some_and(|q| q.class == QualityClass::Bad);
        self.balances(&key, good.then_some(value), seq, at_ms);
        if reading
            .source_quality
            .is_some_and(|q| q.class == QualityClass::Bad)
        {
            // Kept and sealed as every reading; not profiled, and said once per run.
            if let Some(ring) = self.rings.get_mut(&key) {
                ring.spoil(NotFitted::Broken);
            }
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
        self.poles(&key, seq, at_ms, value);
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
