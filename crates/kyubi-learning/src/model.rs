//! Step 3: small trainable models. Linear, logistic and a one-hidden-layer net (tanh), trained
//! by plain gradient steps from a fixed seed on a bounded window of samples; inputs and target
//! are standardised and the scaling kept with the model. The newest `held_out_percent` of the
//! window is held back and scores the version. Each result is a model version (weights, biases,
//! data window, settings digest, scores) plus a training run (when, how many, how the loss went).
use crate::pack::{Kind, Pack};
use sha2::{Digest as _, Sha256};
use std::collections::VecDeque;

/// One training sample: the inputs and the target, with where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Input values, in the pack's order.
    pub x: Vec<f64>,
    /// Target value.
    pub y: f64,
    /// The target reading's record.
    pub seq: u64,
    /// Its time.
    pub at_ms: i64,
}

/// The newest samples, at most `max`.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    samples: VecDeque<Sample>,
    max: usize,
    /// Samples dropped because the window was full.
    pub dropped: u64,
}

impl Window {
    /// An empty window of at most `max` samples.
    pub fn new(max: usize) -> Self {
        Self {
            samples: VecDeque::new(),
            max,
            dropped: 0,
        }
    }

    /// Add a sample; the oldest goes when full.
    pub fn push(&mut self, sample: Sample) {
        if self.samples.len() >= self.max {
            self.samples.pop_front();
            self.dropped += 1;
        }
        self.samples.push_back(sample);
    }

    /// Samples held.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// No sample yet.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// How a version scored on the data held back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Score {
    /// Mean loss on the training part at the end (squared error in target units, or log-loss).
    pub train_loss: f64,
    /// The same on the held-back part.
    pub held_out_loss: f64,
    /// R² on the held-back part (regression), or the share answered right (logistic).
    pub held_out_fit: f64,
    /// Samples held back.
    pub held_out: u64,
}

/// One trained model version.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelVersion {
    /// Its identity: a digest of everything below.
    pub id: String,
    /// The pack it was trained for.
    pub pack: String,
    /// 1 for the pack's first version, then up.
    pub version: u32,
    /// What it is.
    pub kind: Kind,
    /// Input words, in order.
    pub inputs: Vec<String>,
    /// The target word.
    pub target: String,
    /// Each input's mean and spread used to standardise it.
    pub scale: Vec<(f64, f64)>,
    /// The target's mean and spread (regression); (0, 1) for logistic.
    pub target_scale: (f64, f64),
    /// Weights per layer, row-major (outputs × inputs).
    pub weights: Vec<Vec<f64>>,
    /// Biases per layer.
    pub biases: Vec<Vec<f64>>,
    /// First and last record of the data it learned from.
    pub from_seq: u64,
    /// Last record.
    pub to_seq: u64,
    /// First and last time.
    pub from_ms: i64,
    /// Last time.
    pub to_ms: i64,
    /// Digest of the pack's settings it was trained with.
    pub settings: String,
    /// Its scores.
    pub score: Score,
}

/// One training run, recorded whatever it gave.
#[derive(Debug, Clone, PartialEq)]
pub struct TrainingRun {
    /// The version it made.
    pub model: String,
    /// The pack.
    pub pack: String,
    /// Started, by the engine's clock.
    pub started_ms: i64,
    /// Finished.
    pub finished_ms: i64,
    /// Samples used (training and held back).
    pub samples: u64,
    /// Passes over the training part.
    pub epochs: u32,
    /// Training loss after the first pass.
    pub first_loss: f64,
    /// After the last.
    pub last_loss: f64,
}

/// Why a model was not trained.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotTrained {
    /// The pack is not a model pack.
    NotAModel,
    /// Too few samples to train and score (at least 20).
    TooFewSamples(usize),
}

/// The fewest samples a version is trained on.
pub const MIN_SAMPLES: usize = 20;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        // xorshift64*, enough for starting weights and shuffling.
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let bits = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11;
        bits as f64 / (1u64 << 53) as f64
    }
}

fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z).exp())
}

fn scale_of(values: impl Iterator<Item = f64> + Clone) -> (f64, f64) {
    let n = values.clone().count().max(1) as f64;
    let mean = values.clone().sum::<f64>() / n;
    let var = values.map(|v| (v - mean) * (v - mean)).sum::<f64>() / n;
    (mean, var.sqrt().max(1e-12))
}

impl ModelVersion {
    fn forward(&self, x: &[f64]) -> (Vec<f64>, f64) {
        let z: Vec<f64> = x
            .iter()
            .zip(&self.scale)
            .map(|(v, (m, s))| (v - m) / s)
            .collect();
        match self.kind {
            Kind::TinyNet => {
                let n = z.len();
                let hidden: Vec<f64> = self.biases[0]
                    .iter()
                    .enumerate()
                    .map(|(h, b)| {
                        (b + (0..n)
                            .map(|i| self.weights[0][h * n + i] * z[i])
                            .sum::<f64>())
                        .tanh()
                    })
                    .collect();
                let out = self.biases[1][0]
                    + hidden
                        .iter()
                        .zip(&self.weights[1])
                        .map(|(a, w)| a * w)
                        .sum::<f64>();
                (hidden, out)
            }
            _ => {
                let out = self.biases[0][0]
                    + z.iter()
                        .zip(&self.weights[0])
                        .map(|(a, w)| a * w)
                        .sum::<f64>();
                (Vec::new(), out)
            }
        }
    }

    /// The model's answer for `inputs`: the target value, or the chance of "on" (logistic).
    pub fn predict(&self, inputs: &[f64]) -> f64 {
        let (_, out) = self.forward(inputs);
        match self.kind {
            Kind::Logistic => sigmoid(out),
            _ => out * self.target_scale.1 + self.target_scale.0,
        }
    }

    /// Weights and biases in all.
    pub fn parameters(&self) -> usize {
        self.weights.iter().chain(&self.biases).map(Vec::len).sum()
    }
}

#[allow(
    clippy::needless_range_loop,
    reason = "the hidden layer's weights are one row-major array indexed by unit and input"
)]
/// Train one version of `pack` on `window`; `version` is its number, `now` the clock reading at
/// start and end (training is short: one clock reading for both is passed by the caller).
///
/// # Errors
/// The pack is not a model pack, or the window holds too few samples.
pub fn train(
    pack: &Pack,
    window: &Window,
    version: u32,
    started_ms: i64,
    finished_ms: i64,
) -> Result<(ModelVersion, TrainingRun), NotTrained> {
    let s = &pack.settings;
    if !matches!(pack.kind, Kind::Linear | Kind::Logistic | Kind::TinyNet) {
        return Err(NotTrained::NotAModel);
    }
    if window.len() < MIN_SAMPLES {
        return Err(NotTrained::TooFewSamples(window.len()));
    }
    let data: Vec<&Sample> = window.samples.iter().collect();
    let held = (data.len() * usize::from(s.held_out_percent) / 100).max(1);
    let (train_part, held_part) = data.split_at(data.len() - held);
    let n = pack.inputs.len();
    let scale: Vec<(f64, f64)> = (0..n)
        .map(|i| scale_of(train_part.iter().map(move |d| d.x[i])))
        .collect();
    let logistic = pack.kind == Kind::Logistic;
    let target_scale = if logistic {
        (0.0, 1.0)
    } else {
        scale_of(train_part.iter().map(|d| d.y))
    };
    let label = |y: f64| {
        if logistic {
            f64::from(u8::from(y > s.on_above))
        } else {
            (y - target_scale.0) / target_scale.1
        }
    };
    let mut rng = Rng(s.seed.max(1));
    let hidden = s.hidden;
    let mut model = ModelVersion {
        id: String::new(),
        pack: pack.id.clone(),
        version,
        kind: pack.kind,
        inputs: pack.inputs.clone(),
        target: pack.target.clone().unwrap_or_default(),
        scale,
        target_scale,
        weights: if pack.kind == Kind::TinyNet {
            let limit = 1.0 / (n as f64).sqrt();
            vec![
                (0..hidden * n)
                    .map(|_| (rng.next() * 2.0 - 1.0) * limit)
                    .collect(),
                (0..hidden)
                    .map(|_| (rng.next() * 2.0 - 1.0) / (hidden as f64).sqrt())
                    .collect(),
            ]
        } else {
            vec![vec![0.0; n]]
        },
        biases: if pack.kind == Kind::TinyNet {
            vec![vec![0.0; hidden], vec![0.0]]
        } else {
            vec![vec![0.0]]
        },
        from_seq: data[0].seq,
        to_seq: data[data.len() - 1].seq,
        from_ms: data[0].at_ms,
        to_ms: data[data.len() - 1].at_ms,
        settings: digest(&format!("{s:?}")),
        score: Score {
            train_loss: 0.0,
            held_out_loss: 0.0,
            held_out_fit: 0.0,
            held_out: held as u64,
        },
    };
    let loss = |model: &ModelVersion, part: &[&Sample]| {
        part.iter()
            .map(|d| {
                let (_, out) = model.forward(&d.x);
                let t = label(d.y);
                if logistic {
                    let p = sigmoid(out).clamp(1e-12, 1.0 - 1e-12);
                    -(t * p.ln() + (1.0 - t) * (1.0 - p).ln())
                } else {
                    let e = (out - t) * target_scale.1;
                    e * e
                }
            })
            .sum::<f64>()
            / part.len().max(1) as f64
    };
    let mut order: Vec<usize> = (0..train_part.len()).collect();
    let mut first_loss = f64::NAN;
    for epoch in 0..s.epochs {
        // Shuffle (Fisher-Yates), then one gradient step per sample.
        for i in (1..order.len()).rev() {
            let j = (rng.next() * (i + 1) as f64) as usize;
            order.swap(i, j.min(i));
        }
        for &k in &order {
            let d = train_part[k];
            let z: Vec<f64> =
                d.x.iter()
                    .zip(&model.scale)
                    .map(|(v, (m, sd))| (v - m) / sd)
                    .collect();
            let (hidden_out, out) = model.forward(&d.x);
            let t = label(d.y);
            // d(loss)/d(out): squared error on standardised target, or log-loss through sigmoid.
            let g = if logistic { sigmoid(out) - t } else { out - t };
            let rate = s.rate;
            if model.kind == Kind::TinyNet {
                for h in 0..hidden {
                    let w_out = model.weights[1][h];
                    model.weights[1][h] -= rate * g * hidden_out[h];
                    let back = g * w_out * (1.0 - hidden_out[h] * hidden_out[h]);
                    for i in 0..n {
                        model.weights[0][h * n + i] -= rate * back * z[i];
                    }
                    model.biases[0][h] -= rate * back;
                }
                model.biases[1][0] -= rate * g;
            } else {
                for (w, zi) in model.weights[0].iter_mut().zip(&z) {
                    *w -= rate * g * zi;
                }
                model.biases[0][0] -= rate * g;
            }
        }
        if epoch == 0 {
            first_loss = loss(&model, train_part);
        }
    }
    let last_loss = loss(&model, train_part);
    let held_out_loss = loss(&model, held_part);
    let held_out_fit = if logistic {
        held_part
            .iter()
            .filter(|d| (model.predict(&d.x) > 0.5) == (d.y > s.on_above))
            .count() as f64
            / held_part.len() as f64
    } else {
        let (mean, _) = scale_of(held_part.iter().map(|d| d.y));
        let total: f64 = held_part.iter().map(|d| (d.y - mean) * (d.y - mean)).sum();
        let resid: f64 = held_part
            .iter()
            .map(|d| (d.y - model.predict(&d.x)).powi(2))
            .sum();
        if total <= f64::EPSILON {
            if resid <= f64::EPSILON { 1.0 } else { 0.0 }
        } else {
            1.0 - resid / total
        }
    };
    model.score = Score {
        train_loss: last_loss,
        held_out_loss,
        held_out_fit,
        held_out: held as u64,
    };
    model.id = digest(&format!("{model:?}"));
    let run = TrainingRun {
        model: model.id.clone(),
        pack: pack.id.clone(),
        started_ms,
        finished_ms,
        samples: data.len() as u64,
        epochs: s.epochs,
        first_loss,
        last_loss,
    };
    Ok((model, run))
}

/// A short hex digest of `text`.
pub(crate) fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(text: &str) -> Pack {
        Pack::parse(text).unwrap_or_else(|e| panic!("{e}"))
    }

    fn window(f: impl Fn(f64, f64) -> f64, n: u32) -> Window {
        let mut w = Window::new(5_000);
        for i in 0..n {
            let a = f64::from(i % 37) / 37.0 * 10.0;
            let b = f64::from((i * 7) % 23) / 23.0 * 4.0;
            w.push(Sample {
                x: vec![a, b],
                y: f(a, b),
                seq: u64::from(i) + 1,
                at_ms: i64::from(i) * 1000,
            });
        }
        w
    }

    #[test]
    fn a_linear_model_learns_a_known_function_and_scores_it_on_held_back_data() {
        let p = pack(
            "id = \"energy\"\nlabel = \"E\"\ndescription = \"D\"\nkind = \"linear\"\ninputs = [\"speed\", \"load\"]\ntarget = \"power\"\n[settings]\nepochs = 60\nrate = 0.01\n",
        );
        let w = window(|a, b| 3.0 * a - 2.0 * b + 5.0, 1_000);
        let (model, run) = train(&p, &w, 1, 10, 20).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(
            (model.predict(&[4.0, 1.0]) - 15.0).abs() < 0.05,
            "{}",
            model.predict(&[4.0, 1.0])
        );
        assert!(model.score.held_out_fit > 0.999, "{:?}", model.score);
        assert_eq!((model.from_seq, model.to_seq), (1, 1_000));
        assert_eq!(model.score.held_out, 200);
        assert_eq!(model.parameters(), 3);
        assert!(run.last_loss < run.first_loss || run.first_loss < 1e-6);
        // The same data and seed give the same version.
        let (again, _) = train(&p, &w, 1, 10, 20).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(again.id, model.id);
    }

    #[test]
    fn a_logistic_model_and_a_tiny_net_learn_known_functions() {
        let logistic = pack(
            "id = \"trip\"\nlabel = \"T\"\ndescription = \"D\"\nkind = \"logistic\"\ninputs = [\"t\", \"c\"]\ntarget = \"state\"\n[settings]\nepochs = 100\n",
        );
        let w = window(|a, b| f64::from(u8::from(a + b > 7.0)), 1_000);
        let (model, _) = train(&logistic, &w, 1, 0, 0).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(model.score.held_out_fit > 0.95, "{:?}", model.score);
        assert!(model.predict(&[9.0, 3.0]) > 0.9 && model.predict(&[1.0, 0.5]) < 0.1);

        let net = pack(
            "id = \"soft\"\nlabel = \"S\"\ndescription = \"D\"\nkind = \"tiny-net\"\ninputs = [\"p\", \"s\"]\ntarget = \"flow\"\n[settings]\nepochs = 300\nrate = 0.01\nhidden = 8\n",
        );
        let w = window(|a, b| (a / 3.0).sin() * 10.0 + b * b, 1_500);
        let (model, run) = train(&net, &w, 1, 0, 0).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(model.score.held_out_fit > 0.9, "{:?}", model.score);
        assert_eq!(model.parameters(), 8 * 3 + 8 + 1);
        assert!(run.last_loss < run.first_loss);
    }

    #[test]
    fn too_few_samples_or_a_range_pack_train_nothing() {
        let p = pack(
            "id = \"e\"\nlabel = \"E\"\ndescription = \"D\"\nkind = \"linear\"\ninputs = [\"a\", \"b\"]\ntarget = \"y\"\n",
        );
        assert_eq!(
            train(&p, &window(|a, _| a, 5), 1, 0, 0).unwrap_err(),
            NotTrained::TooFewSamples(5)
        );
        let range = pack(
            "id = \"r\"\nlabel = \"R\"\ndescription = \"D\"\nkind = \"normal-range\"\ninputs = [\"a\"]\n",
        );
        assert_eq!(
            train(&range, &window(|a, _| a, 50), 1, 0, 0).unwrap_err(),
            NotTrained::NotAModel
        );
        let mut full = Window::new(10);
        for i in 0..15 {
            full.push(Sample {
                x: vec![0.0],
                y: 0.0,
                seq: i,
                at_ms: 0,
            });
        }
        assert_eq!((full.len(), full.dropped), (10, 5));
    }
}
