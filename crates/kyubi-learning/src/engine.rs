//! The learning engine as one read side: fed every sealed record in order (the shared follower),
//! it keeps the normal ranges, relation curves and training windows of its packs, trains a pack
//! when asked, and holds each model version and its decision. A rule may use a version only once
//! a person approved it. Shaped for the engine bus: it subscribes to readings and to its own
//! kinds, its state is rebuilt from the log (checkpoint: the last record taken), its new results
//! are taken by whoever seals them, `look` is its read side and `budget` what it may hold.
use crate::curve::{Curve, Fit};
use crate::model::{self, ModelVersion, NotTrained, Sample, TrainingRun, Window};
use crate::pack::{Kind, Pack};
use crate::range::{self, Ranges, Stats, Verdict};
use crate::records::{LearningRecord, ModelDecision};
use kyubi_core::Envelope;
use kyubi_profiler::read::{Feed, number};
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Debug)]
struct OutsideSample {
    input: usize,
    state: i64,
    evidence: RangeEvidence,
}

/// Evidence retained with a bounded outside-normal reading.
#[derive(Clone, Debug, PartialEq)]
pub struct RangeEvidence {
    /// Sealed reading sequence.
    pub seq: u64,
    /// Time in milliseconds.
    pub at_ms: i64,
    /// Measured value.
    pub value: f64,
    /// Source of the measurement.
    pub device: String,
    /// Signal address.
    pub address: String,
    /// Lowest earlier value.
    pub observed_low: f64,
    /// Highest earlier value.
    pub observed_high: f64,
    /// Operator classification.
    pub fault: Option<bool>,
    /// Agreement of the updated band with the operator, excluding this reading from the fit.
    pub agrees: Option<bool>,
}

/// Why the engine refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// No such pack.
    UnknownPack,
    /// No such model version.
    UnknownModel,
    /// The version was not approved by a person (or was refused): no rule may use it.
    NotApproved,
    /// The version was decided on already.
    AlreadyDecided,
    /// Training could not run.
    NotTrained(NotTrained),
}

/// What the engine holds at most, declared for the engine bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Packs loaded.
    pub packs: usize,
    /// Samples the training windows may hold in all.
    pub samples: usize,
    /// Bytes the ranges, curves and windows may hold at most.
    pub bytes: usize,
}

/// One state's learned range, for the read side.
#[derive(Debug, Clone, PartialEq)]
pub struct RangeLook {
    /// The input word.
    pub input: String,
    /// The operating state.
    pub state: i64,
    /// Its statistics.
    pub stats: Stats,
    /// Recent outliers: sealed sequence, observed time, and value.
    pub outside: Vec<RangeEvidence>,
}

/// One version and its decision, for the read side.
#[derive(Debug, Clone, PartialEq)]
pub struct VersionLook {
    /// The version.
    pub model: ModelVersion,
    /// Its decision, if one was made.
    pub decision: Option<ModelDecision>,
}

/// One bin of a curve on screen: its centre, the mean target there, samples.
pub type Bin = (f64, f64, u64);

/// One pack as the read side shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct PackLook {
    /// The pack.
    pub pack: Pack,
    /// Normal ranges per input and state (normal-range packs).
    pub ranges: Vec<RangeLook>,
    /// Readings judged outside their state's range so far.
    pub outside: u64,
    /// The curve and its bins (relation-curve packs).
    pub curve: Option<(Fit, Vec<Bin>)>,
    /// Samples in the training window (model packs).
    pub samples: usize,
    /// Versions, oldest first, with their decisions.
    pub versions: Vec<VersionLook>,
    /// The last training run.
    pub last_run: Option<TrainingRun>,
}

/// The learning engine.
#[derive(Debug, Clone)]
pub struct Learning {
    packs: Vec<Pack>,
    /// (source, address) → word, from the mapping.
    bindings: HashMap<(String, String), String>,
    /// Each word's latest value, time and record (only words a pack reads).
    latest: HashMap<String, (f64, i64, u64)>,
    ranges: HashMap<(usize, usize), Ranges>,
    outside: HashMap<usize, u64>,
    outside_samples: HashMap<usize, VecDeque<OutsideSample>>,
    curves: HashMap<usize, Curve>,
    windows: HashMap<usize, Window>,
    versions: Vec<ModelVersion>,
    runs: Vec<TrainingRun>,
    decisions: HashMap<String, ModelDecision>,
    produced: Vec<LearningRecord>,
    last_seq: Option<u64>,
    /// Versions kept per pack (oldest go; their decisions stay sealed in the log).
    max_versions: usize,
}

impl Learning {
    /// An engine over `packs`, reading signals bound to words by `bindings`.
    pub fn new(
        packs: Vec<Pack>,
        bindings: HashMap<(String, String), String>,
        max_versions: usize,
    ) -> Self {
        let words: std::collections::HashSet<String> = packs
            .iter()
            .flat_map(|p| p.words().map(str::to_owned).collect::<Vec<_>>())
            .collect();
        let bindings = bindings
            .into_iter()
            .filter(|(_, word)| words.contains(word))
            .collect();
        let mut engine = Self {
            packs,
            bindings,
            latest: HashMap::new(),
            ranges: HashMap::new(),
            outside: HashMap::new(),
            outside_samples: HashMap::new(),
            curves: HashMap::new(),
            windows: HashMap::new(),
            versions: Vec::new(),
            runs: Vec::new(),
            decisions: HashMap::new(),
            produced: Vec::new(),
            last_seq: None,
            max_versions: max_versions.max(1),
        };
        for (i, pack) in engine.packs.iter().enumerate() {
            match pack.kind {
                Kind::NormalRange => {
                    for input in 0..pack.inputs.len() {
                        engine
                            .ranges
                            .insert((i, input), Ranges::new(pack.settings.max_states));
                    }
                }
                Kind::RelationCurve => {
                    engine.curves.insert(i, Curve::new(pack.settings.bins));
                }
                _ => {
                    engine
                        .windows
                        .insert(i, Window::new(pack.settings.max_samples));
                }
            }
        }
        engine
    }

    fn reading(&mut self, word: &str, value: f64, at_ms: i64, seq: u64, origin: (&str, &str)) {
        self.latest.insert(word.to_owned(), (value, at_ms, seq));
        for (i, pack) in self.packs.iter().enumerate() {
            let s = &pack.settings;
            let fresh = |latest: &HashMap<String, (f64, i64, u64)>, w: &str| {
                latest
                    .get(w)
                    .filter(|(_, at, _)| (at_ms - at).abs() <= s.pair_ms)
                    .map(|(v, _, _)| *v)
            };
            match pack.kind {
                Kind::NormalRange => {
                    let Some(input) = pack.inputs.iter().position(|w| w == word) else {
                        continue;
                    };
                    let state = match &pack.state {
                        None => 0,
                        Some(w) => match fresh(&self.latest, w) {
                            Some(v) => range::state_of(v, s.state_above),
                            None => continue,
                        },
                    };
                    let Some(ranges) = self.ranges.get_mut(&(i, input)) else {
                        continue;
                    };
                    let prior = ranges
                        .states()
                        .find(|(key, _)| *key == state)
                        .map(|(_, stats)| (stats.low, stats.high));
                    let verdict = ranges.observe(state, value, s.band_spreads, s.warm_up);
                    if let Some(answers) = self.outside_samples.get_mut(&i)
                        && let Some((_, stats)) = ranges.states().find(|(key, _)| *key == state)
                    {
                        for answer in answers
                            .iter_mut()
                            .filter(|a| a.input == input && a.state == state)
                        {
                            if let Some(fault) = answer.evidence.fault {
                                answer.evidence.agrees = stats
                                    .outside_without(
                                        answer.evidence.value,
                                        s.band_spreads,
                                        s.warm_up,
                                    )
                                    .map(|predicted| predicted == fault);
                            }
                        }
                    }
                    if verdict == Verdict::Outside {
                        *self.outside.entry(i).or_default() += 1;
                        if let Some((observed_low, observed_high)) = prior
                            && s.outside_preview > 0
                        {
                            let kept = self.outside_samples.entry(i).or_default();
                            if kept.len() == s.outside_preview {
                                kept.pop_front();
                            }
                            kept.push_back(OutsideSample {
                                input,
                                state,
                                evidence: RangeEvidence {
                                    seq,
                                    at_ms,
                                    value,
                                    device: origin.0.to_owned(),
                                    address: origin.1.to_owned(),
                                    observed_low,
                                    observed_high,
                                    fault: None,
                                    agrees: None,
                                },
                            });
                        }
                    }
                }
                Kind::RelationCurve => {
                    if pack.target.as_deref() != Some(word) {
                        continue;
                    }
                    if let (Some(x), Some(curve)) = (
                        fresh(&self.latest, &pack.inputs[0]),
                        self.curves.get_mut(&i),
                    ) {
                        curve.add(x, value);
                    }
                }
                Kind::Linear | Kind::Logistic | Kind::TinyNet => {
                    if pack.target.as_deref() != Some(word) {
                        continue;
                    }
                    let x: Option<Vec<f64>> =
                        pack.inputs.iter().map(|w| fresh(&self.latest, w)).collect();
                    if let (Some(x), Some(window)) = (x, self.windows.get_mut(&i)) {
                        window.push(Sample {
                            x,
                            y: value,
                            seq,
                            at_ms,
                        });
                    }
                }
            }
        }
    }

    fn restore(&mut self, record: LearningRecord) {
        match record {
            LearningRecord::ReadingAnswer {
                pack, seq, fault, ..
            } => {
                if let Some(sample) = self.outlier_mut(&pack, seq) {
                    sample.fault = Some(fault);
                }
            }
            LearningRecord::ModelVersion(m) => self.keep(m),
            LearningRecord::TrainingRun(r) => self.runs.push(r),
            LearningRecord::ModelDecision(d) => {
                self.decisions.insert(d.model.clone(), d);
            }
        }
    }

    fn keep(&mut self, model: ModelVersion) {
        let pack = model.pack.clone();
        self.versions.push(model);
        let of_pack = self.versions.iter().filter(|v| v.pack == pack).count();
        if of_pack > self.max_versions
            && let Some(oldest) = self.versions.iter().position(|v| v.pack == pack)
        {
            self.versions.remove(oldest);
        }
    }

    /// Train the next version of `pack` on its window now.
    ///
    /// # Errors
    /// The pack is unknown, or it cannot be trained (not a model, too few samples).
    pub fn train(&mut self, pack: &str, now_ms: i64) -> Result<ModelVersion, Refused> {
        let i = self
            .packs
            .iter()
            .position(|p| p.id == pack)
            .ok_or(Refused::UnknownPack)?;
        let window = self
            .windows
            .get(&i)
            .ok_or(Refused::NotTrained(NotTrained::NotAModel))?;
        let version = self
            .versions
            .iter()
            .filter(|v| v.pack == pack)
            .map(|v| v.version)
            .max()
            .unwrap_or(0)
            + 1;
        let (model, run) = model::train(&self.packs[i], window, version, now_ms, now_ms)
            .map_err(Refused::NotTrained)?;
        self.produced
            .push(LearningRecord::ModelVersion(model.clone()));
        self.produced.push(LearningRecord::TrainingRun(run.clone()));
        self.runs.push(run);
        self.keep(model.clone());
        Ok(model)
    }

    fn outlier_mut(&mut self, pack: &str, seq: u64) -> Option<&mut RangeEvidence> {
        let index = self.packs.iter().position(|p| p.id == pack)?;
        self.outside_samples
            .get_mut(&index)?
            .iter_mut()
            .map(|s| &mut s.evidence)
            .find(|s| s.seq == seq)
    }

    /// Classify one retained reading and emit its replayable decision.
    pub fn answer(
        &mut self,
        pack: &str,
        seq: u64,
        fault: bool,
        by: &str,
        at_ms: i64,
    ) -> Result<(), Refused> {
        let sample = self.outlier_mut(pack, seq).ok_or(Refused::UnknownPack)?;
        if sample.fault.is_some() {
            return Err(Refused::AlreadyDecided);
        }
        sample.fault = Some(fault);
        self.produced.push(LearningRecord::ReadingAnswer {
            pack: pack.to_owned(),
            seq,
            fault,
            by: by.to_owned(),
            at_ms,
        });
        Ok(())
    }

    /// A person's decision on a version (approve or refuse); once per version.
    ///
    /// # Errors
    /// The version is unknown or was decided on already.
    pub fn decide(
        &mut self,
        model: &str,
        approved: bool,
        by: &str,
        at_ms: i64,
    ) -> Result<(), Refused> {
        let version = self
            .versions
            .iter()
            .find(|v| v.id == model)
            .ok_or(Refused::UnknownModel)?;
        if self.decisions.contains_key(model) {
            return Err(Refused::AlreadyDecided);
        }
        let decision = ModelDecision {
            model: model.to_owned(),
            pack: version.pack.clone(),
            approved,
            by: by.to_owned(),
            at_ms,
        };
        self.produced
            .push(LearningRecord::ModelDecision(decision.clone()));
        self.decisions.insert(model.to_owned(), decision);
        Ok(())
    }

    /// The version a rule may use: only an approved one.
    ///
    /// # Errors
    /// Unknown, not approved yet, or refused.
    pub fn usable(&self, model: &str) -> Result<&ModelVersion, Refused> {
        let version = self
            .versions
            .iter()
            .find(|v| v.id == model)
            .ok_or(Refused::UnknownModel)?;
        match self.decisions.get(model) {
            Some(d) if d.approved => Ok(version),
            _ => Err(Refused::NotApproved),
        }
    }

    /// Results made since the last call, for whoever seals them.
    pub fn take(&mut self) -> Vec<LearningRecord> {
        std::mem::take(&mut self.produced)
    }

    /// The last record taken: where to resume after a restart (state is rebuilt from the log).
    pub fn checkpoint(&self) -> Option<u64> {
        self.last_seq
    }

    /// What the engine may hold.
    pub fn budget(&self) -> Budget {
        let samples: usize = self.packs.iter().map(|p| p.settings.max_samples).sum();
        let sample_bytes: usize = self
            .packs
            .iter()
            .map(|p| p.settings.max_samples * (p.inputs.len() * 8 + 40))
            .sum();
        let origin_bytes = self
            .bindings
            .keys()
            .map(|(device, address)| device.len() + address.len())
            .max()
            .unwrap_or(0);
        let range_bytes: usize = self
            .packs
            .iter()
            .map(|p| {
                p.inputs.len() * p.settings.max_states * 56
                    + p.settings.outside_preview
                        * (std::mem::size_of::<OutsideSample>() + origin_bytes)
            })
            .sum();
        let curve_bytes: usize = self.packs.iter().map(|p| p.settings.bins * 16 + 96).sum();
        Budget {
            packs: self.packs.len(),
            samples,
            bytes: sample_bytes + range_bytes + curve_bytes,
        }
    }

    /// The read side: every pack with what it learned.
    pub fn look(&self) -> Vec<PackLook> {
        self.packs
            .iter()
            .enumerate()
            .map(|(i, pack)| PackLook {
                pack: pack.clone(),
                ranges: pack
                    .inputs
                    .iter()
                    .enumerate()
                    .flat_map(|(n, input)| {
                        self.ranges.get(&(i, n)).into_iter().flat_map(move |r| {
                            r.states().map(move |(state, stats)| RangeLook {
                                input: input.clone(),
                                state,
                                stats: *stats,
                                outside: self
                                    .outside_samples
                                    .get(&i)
                                    .into_iter()
                                    .flatten()
                                    .filter(|sample| sample.input == n && sample.state == state)
                                    .map(|sample| sample.evidence.clone())
                                    .collect(),
                            })
                        })
                    })
                    .collect(),
                outside: self.outside.get(&i).copied().unwrap_or(0),
                curve: self.curves.get(&i).and_then(|c| {
                    c.fit(pack.settings.quadratic_gain)
                        .map(|fit| (fit, c.binned()))
                }),
                samples: self.windows.get(&i).map_or(0, Window::len),
                versions: self
                    .versions
                    .iter()
                    .filter(|v| v.pack == pack.id)
                    .map(|v| VersionLook {
                        model: v.clone(),
                        decision: self.decisions.get(&v.id).cloned(),
                    })
                    .collect(),
                last_run: self.runs.iter().rev().find(|r| r.pack == pack.id).cloned(),
            })
            .collect()
    }
}

impl Feed for Learning {
    fn feed(&mut self, envelope: &Envelope) {
        let Ok(view) = kyubi_observation_contract::reading_view(envelope) else {
            return;
        };
        let envelope = &*view;
        self.last_seq = Some(envelope.id().get());
        if let Some(Ok(own)) = envelope.record().open::<LearningRecord>() {
            self.restore(own);
            return;
        }
        let Some(n) = number(envelope) else {
            return;
        };
        let Some(word) = self
            .bindings
            .get(&(n.device.to_owned(), n.address.to_owned()))
            .cloned()
        else {
            return;
        };
        self.reading(
            &word,
            n.value,
            n.at_ms,
            envelope.id().get(),
            (n.device, n.address),
        );
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod outside_reading_tests {
    use super::*;

    #[test]
    fn retains_only_the_latest_outliers_with_their_sealed_sequence() -> Result<(), String> {
        let mut pack = Pack::parse(include_str!(
            "../../../config/learning/drive-behaviour.toml"
        ))?;
        pack.settings.warm_up = 2;
        pack.settings.outside_preview = 1;
        let mut learning = Learning::new(vec![pack], HashMap::new(), 1);
        learning.reading("state", 1.0, 0, 1, ("drive", "status"));
        for (seq, value) in [(2, 50.0), (3, 50.0), (4, 51.0), (5, 100.0)] {
            learning.reading("frequency", value, 0, seq, ("drive", "hz"));
        }
        let pack = learning.look().remove(0);
        assert_eq!(pack.outside, 2);
        let sample = &pack.ranges[0].outside[0];
        assert_eq!(
            (sample.seq, sample.observed_low, sample.observed_high),
            (5, 50.0, 51.0)
        );
        let mut replay = learning.clone();
        learning
            .answer(&pack.pack.id, 5, true, "operator", 12)
            .unwrap();
        assert_eq!(
            learning.answer(&pack.pack.id, 5, false, "operator", 13),
            Err(Refused::AlreadyDecided)
        );
        assert_eq!(
            (pack.ranges[0].stats.low, pack.ranges[0].stats.high),
            (50.0, 100.0)
        );
        for record in learning.take() {
            replay.restore(record);
        }
        replay.reading("frequency", 50.0, 1, 6, ("drive", "hz"));
        let scored = replay.look().remove(0);
        assert_eq!(scored.ranges[0].outside[0].agrees, Some(true));
        Ok(())
    }
}
