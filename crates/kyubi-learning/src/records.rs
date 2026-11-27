//! The learning engine's sealed results: named kinds owned here (open records; no row in
//! config/kinds.toml, no change to the core). A model version carries its weights and biases,
//! its data window and scores; a training run what was done; a decision who approved or refused
//! a version and when.
use crate::model::{ModelVersion, Score, TrainingRun};
use crate::pack::Kind;
use kyubi_core::{DecodeError, Decoder, Encoder};

/// A person's decision on a model version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDecision {
    /// The version decided on.
    pub model: String,
    /// The pack.
    pub pack: String,
    /// Approved for rules to use, or refused.
    pub approved: bool,
    /// Who decided.
    pub by: String,
    /// When, by the engine's clock.
    pub at_ms: i64,
}

/// The learning engine's results.
#[derive(Debug, Clone, PartialEq)]
pub enum LearningRecord {
    /// An operator classified an outside-normal reading in this pack.
    ReadingAnswer {
        /// Pack that classified the reading.
        pack: String,
        /// Sealed reading sequence.
        seq: u64,
        /// Operator classification.
        fault: bool,
        /// Person who supplied the answer.
        by: String,
        /// Time in milliseconds.
        at_ms: i64,
    },
    /// A trained model version.
    ModelVersion(ModelVersion),
    /// A training run.
    TrainingRun(TrainingRun),
    /// A decision on a version.
    ModelDecision(ModelDecision),
}

fn kind_code(kind: Kind) -> u8 {
    match kind {
        Kind::NormalRange => 0,
        Kind::RelationCurve => 1,
        Kind::Linear => 2,
        Kind::Logistic => 3,
        Kind::TinyNet => 4,
    }
}

fn kind_of(code: u8, offset: usize) -> Result<Kind, DecodeError> {
    Ok(match code {
        0 => Kind::NormalRange,
        1 => Kind::RelationCurve,
        2 => Kind::Linear,
        3 => Kind::Logistic,
        4 => Kind::TinyNet,
        tag => return Err(DecodeError::InvalidOptionTag { offset, tag }),
    })
}

fn put_f64s(enc: &mut Encoder, values: &[f64]) {
    enc.u32(u32::try_from(values.len()).unwrap_or(u32::MAX));
    for v in values {
        enc.u64(v.to_bits());
    }
}

fn get_f64s(dec: &mut Decoder<'_>) -> Result<Vec<f64>, DecodeError> {
    let n = dec.u32()?;
    (0..n).map(|_| Ok(f64::from_bits(dec.u64()?))).collect()
}

fn get_f64(dec: &mut Decoder<'_>) -> Result<f64, DecodeError> {
    Ok(f64::from_bits(dec.u64()?))
}

fn put_texts(enc: &mut Encoder, values: &[String]) {
    enc.u32(u32::try_from(values.len()).unwrap_or(u32::MAX));
    for v in values {
        enc.text(v);
    }
}

fn get_texts(dec: &mut Decoder<'_>) -> Result<Vec<String>, DecodeError> {
    let n = dec.u32()?;
    (0..n).map(|_| Ok(dec.text()?.to_owned())).collect()
}

impl kyubi_core::RecordKind for LearningRecord {
    const NAMES: &'static [&'static str] = &[
        "ModelVersion",
        "TrainingRun",
        "ModelDecision",
        "ReadingAnswer",
    ];
    fn name(&self) -> &'static str {
        match self {
            Self::ReadingAnswer { .. } => "ReadingAnswer",
            Self::ModelVersion(_) => "ModelVersion",
            Self::TrainingRun(_) => "TrainingRun",
            Self::ModelDecision(_) => "ModelDecision",
        }
    }
    fn encode_body(&self, enc: &mut Encoder) {
        match self {
            Self::ReadingAnswer {
                pack,
                seq,
                fault,
                by,
                at_ms,
            } => {
                enc.text(pack)
                    .u64(*seq)
                    .u8(u8::from(*fault))
                    .text(by)
                    .i64(*at_ms);
            }
            Self::ModelVersion(m) => {
                enc.text(&m.id)
                    .text(&m.pack)
                    .u32(m.version)
                    .u8(kind_code(m.kind));
                put_texts(enc, &m.inputs);
                enc.text(&m.target);
                let (means, spreads): (Vec<f64>, Vec<f64>) = m.scale.iter().copied().unzip();
                put_f64s(enc, &means);
                put_f64s(enc, &spreads);
                enc.u64(m.target_scale.0.to_bits())
                    .u64(m.target_scale.1.to_bits());
                enc.u32(u32::try_from(m.weights.len()).unwrap_or(u32::MAX));
                for w in &m.weights {
                    put_f64s(enc, w);
                }
                enc.u32(u32::try_from(m.biases.len()).unwrap_or(u32::MAX));
                for b in &m.biases {
                    put_f64s(enc, b);
                }
                enc.u64(m.from_seq)
                    .u64(m.to_seq)
                    .i64(m.from_ms)
                    .i64(m.to_ms)
                    .text(&m.settings);
                enc.u64(m.score.train_loss.to_bits())
                    .u64(m.score.held_out_loss.to_bits())
                    .u64(m.score.held_out_fit.to_bits())
                    .u64(m.score.held_out);
            }
            Self::TrainingRun(r) => {
                enc.text(&r.model)
                    .text(&r.pack)
                    .i64(r.started_ms)
                    .i64(r.finished_ms)
                    .u64(r.samples)
                    .u32(r.epochs)
                    .u64(r.first_loss.to_bits())
                    .u64(r.last_loss.to_bits());
            }
            Self::ModelDecision(d) => {
                enc.text(&d.model)
                    .text(&d.pack)
                    .u8(u8::from(d.approved))
                    .text(&d.by)
                    .i64(d.at_ms);
            }
        }
    }
    fn decode_body(name: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(match name {
            "ReadingAnswer" => Self::ReadingAnswer {
                pack: dec.text()?.to_owned(),
                seq: dec.u64()?,
                fault: dec.u8()? != 0,
                by: dec.text()?.to_owned(),
                at_ms: dec.i64()?,
            },
            "ModelVersion" => {
                let id = dec.text()?.to_owned();
                let pack = dec.text()?.to_owned();
                let version = dec.u32()?;
                let kind = kind_of(dec.u8()?, 0)?;
                let inputs = get_texts(dec)?;
                let target = dec.text()?.to_owned();
                let means = get_f64s(dec)?;
                let spreads = get_f64s(dec)?;
                let target_scale = (get_f64(dec)?, get_f64(dec)?);
                let layers = dec.u32()?;
                let weights = (0..layers)
                    .map(|_| get_f64s(dec))
                    .collect::<Result<_, _>>()?;
                let layers = dec.u32()?;
                let biases = (0..layers)
                    .map(|_| get_f64s(dec))
                    .collect::<Result<_, _>>()?;
                Self::ModelVersion(ModelVersion {
                    id,
                    pack,
                    version,
                    kind,
                    inputs,
                    target,
                    scale: means.into_iter().zip(spreads).collect(),
                    target_scale,
                    weights,
                    biases,
                    from_seq: dec.u64()?,
                    to_seq: dec.u64()?,
                    from_ms: dec.i64()?,
                    to_ms: dec.i64()?,
                    settings: dec.text()?.to_owned(),
                    score: Score {
                        train_loss: get_f64(dec)?,
                        held_out_loss: get_f64(dec)?,
                        held_out_fit: get_f64(dec)?,
                        held_out: dec.u64()?,
                    },
                })
            }
            "TrainingRun" => Self::TrainingRun(TrainingRun {
                model: dec.text()?.to_owned(),
                pack: dec.text()?.to_owned(),
                started_ms: dec.i64()?,
                finished_ms: dec.i64()?,
                samples: dec.u64()?,
                epochs: dec.u32()?,
                first_loss: get_f64(dec)?,
                last_loss: get_f64(dec)?,
            }),
            _ => Self::ModelDecision(ModelDecision {
                model: dec.text()?.to_owned(),
                pack: dec.text()?.to_owned(),
                approved: dec.u8()? != 0,
                by: dec.text()?.to_owned(),
                at_ms: dec.i64()?,
            }),
        })
    }
    fn check(&self) -> Result<(), String> {
        let (model, pack) = match self {
            Self::ReadingAnswer { pack, by, .. } => (by, pack),
            Self::ModelVersion(m) => (&m.id, &m.pack),
            Self::TrainingRun(r) => (&r.model, &r.pack),
            Self::ModelDecision(d) => (&d.model, &d.pack),
        };
        if model.is_empty() || pack.is_empty() {
            return Err("a learning result names its model and pack".into());
        }
        if let Self::ModelDecision(d) = self
            && d.by.is_empty()
        {
            return Err("a decision names who decided".into());
        }
        Ok(())
    }
}

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<LearningRecord>()]
}
