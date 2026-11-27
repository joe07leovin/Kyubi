//! Learning packs: what to learn, in ontology words, with its settings. Data, an open list
//! (config/learning/*.toml and a site's own); a pack that fails its checks is left out with its
//! reason.
use serde::Deserialize;

/// What a pack learns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Normal range of each input per operating state.
    NormalRange,
    /// The target against one input: a straight line or a quadratic.
    RelationCurve,
    /// Linear model of the target from the inputs.
    Linear,
    /// Logistic model: the probability the target is on (above `on_above`).
    Logistic,
    /// One hidden layer (tanh) predicting the target.
    TinyNet,
}

/// A pack's numbers; every limit is a setting.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    /// A reading this many spreads from its state's mean is outside the normal range.
    pub band_spreads: f64,
    /// Readings of a state before its range is used.
    pub warm_up: u64,
    /// The state signal's value above which the machine is in state 1 (else 0); none: the
    /// state is the state signal's value rounded.
    pub state_above: Option<f64>,
    /// Most operating states kept per input.
    pub max_states: usize,
    /// Recent out-of-band readings retained per pack.
    pub outside_preview: usize,
    /// Bins of the binned curve shown on screen.
    pub bins: usize,
    /// R² the quadratic must add over the straight line to be kept.
    pub quadratic_gain: f64,
    /// A pair of readings is one sample only if they are this close in time.
    pub pair_ms: i64,
    /// Training passes over the window.
    pub epochs: u32,
    /// Gradient step size.
    pub rate: f64,
    /// Hidden units of a tiny net.
    pub hidden: usize,
    /// Share of the window held back to score a version, in percent.
    pub held_out_percent: u8,
    /// Samples kept in the training window (newest kept).
    pub max_samples: usize,
    /// The fewest samples a version is trained on.
    pub min_samples: usize,
    /// Most weights and biases one model may have.
    pub max_parameters: usize,
    /// The target value above which a logistic model's answer is "on".
    pub on_above: f64,
    /// Seed of the starting weights, so a run can be repeated exactly.
    pub seed: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            band_spreads: 4.0,
            warm_up: 100,
            state_above: None,
            max_states: 8,
            outside_preview: 32,
            bins: 20,
            quadratic_gain: 0.02,
            pair_ms: 5_000,
            epochs: 200,
            rate: 0.05,
            hidden: 8,
            held_out_percent: 20,
            max_samples: 5_000,
            min_samples: 20,
            max_parameters: 4_096,
            on_above: 0.5,
            seed: 1,
        }
    }
}

/// One learning pack.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    /// Stable id.
    pub id: String,
    /// Its name on screen.
    pub label: String,
    /// What it learns, in a line.
    pub description: String,
    /// What it learns.
    pub kind: Kind,
    /// Input words (ontology paths or measure words), in order.
    pub inputs: Vec<String>,
    /// The word whose value says the operating state (normal ranges).
    #[serde(default)]
    pub state: Option<String>,
    /// Operator labels indexed by nonnegative operating state.
    #[serde(default)]
    pub state_labels: Vec<String>,
    /// The word a model or curve predicts.
    #[serde(default)]
    pub target: Option<String>,
    /// Its numbers.
    #[serde(default)]
    pub settings: Settings,
}

impl Pack {
    /// Read and check one pack; `Err` names why it is left out.
    ///
    /// # Errors
    /// Not a pack, or it fails [`Pack::check`].
    pub fn parse(text: &str) -> Result<Self, String> {
        let pack: Self = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        pack.check()?;
        Ok(pack)
    }

    /// Weights and biases a model of this pack has.
    pub fn parameters(&self) -> usize {
        let n = self.inputs.len();
        match self.kind {
            Kind::NormalRange | Kind::RelationCurve => 0,
            Kind::Linear | Kind::Logistic => n + 1,
            Kind::TinyNet => self.settings.hidden * (n + 1) + self.settings.hidden + 1,
        }
    }

    /// Check a pack's shape and limits.
    ///
    /// # Errors
    /// Names the first thing wrong.
    pub fn check(&self) -> Result<(), String> {
        let word =
            |w: &str| !w.trim().is_empty() && w.len() <= 256 && !w.chars().any(char::is_control);
        if self.id.is_empty()
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err("its id is not a short lower-case word".into());
        }
        if !word(&self.label) || !word(&self.description) {
            return Err("its label or description is empty".into());
        }
        if self.inputs.is_empty() || !self.inputs.iter().all(|w| word(w)) {
            return Err("it names no input".into());
        }
        let s = &self.settings;
        let positive = s.band_spreads > 0.0
            && s.rate > 0.0
            && s.rate.is_finite()
            && s.epochs > 0
            && s.bins > 0
            && s.max_states > 0
            && s.max_samples >= 10
            && s.min_samples >= 2
            && s.min_samples <= s.max_samples
            && s.held_out_percent > 0
            && s.held_out_percent < 100
            && s.pair_ms > 0;
        if !positive {
            return Err("a setting is out of range".into());
        }
        match self.kind {
            Kind::NormalRange => {}
            Kind::RelationCurve if self.inputs.len() != 1 || self.target.is_none() => {
                return Err("a relation curve has one input and a target".into());
            }
            Kind::Linear | Kind::Logistic | Kind::TinyNet if self.target.is_none() => {
                return Err("a model needs a target".into());
            }
            Kind::TinyNet if s.hidden == 0 => return Err("a tiny net needs hidden units".into()),
            _ => {}
        }
        if self.target.as_deref().is_some_and(|t| !word(t))
            || self.state.as_deref().is_some_and(|t| !word(t))
        {
            return Err("its target or state word is empty".into());
        }
        if self.parameters() > s.max_parameters {
            return Err("the model has more parameters than max_parameters".into());
        }
        Ok(())
    }

    /// Every word the pack reads.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.inputs
            .iter()
            .map(String::as_str)
            .chain(self.state.as_deref())
            .chain(self.target.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_pack_parses_and_hostile_packs_are_refused() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/learning");
        let mut kinds = Vec::new();
        for entry in std::fs::read_dir(folder).unwrap_or_else(|e| panic!("{e}")) {
            let path = entry.unwrap_or_else(|e| panic!("{e}")).path();
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
            let pack = Pack::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            kinds.push(pack.kind);
        }
        for kind in [
            Kind::NormalRange,
            Kind::RelationCurve,
            Kind::Linear,
            Kind::Logistic,
            Kind::TinyNet,
        ] {
            assert!(kinds.contains(&kind), "no shipped pack of {kind:?}");
        }
        let base = "label = \"L\"\ndescription = \"D\"\n";
        for (text, why) in [
            (
                format!("id = \"A\"\n{base}kind = \"linear\"\ninputs = [\"x\"]\ntarget = \"y\"\n"),
                "id",
            ),
            (
                format!("id = \"a\"\n{base}kind = \"linear\"\ninputs = [\"x\"]\n"),
                "target",
            ),
            (
                format!(
                    "id = \"a\"\n{base}kind = \"relation-curve\"\ninputs = [\"x\", \"z\"]\ntarget = \"y\"\n"
                ),
                "one input",
            ),
            (
                format!(
                    "id = \"a\"\n{base}kind = \"tiny-net\"\ninputs = [\"x\"]\ntarget = \"y\"\n[settings]\nhidden = 5000\n"
                ),
                "parameters",
            ),
            (
                format!("id = \"a\"\n{base}kind = \"linear\"\ninputs = []\ntarget = \"y\"\n"),
                "input",
            ),
            (
                format!(
                    "id = \"a\"\n{base}kind = \"linear\"\ninputs = [\"x\"]\ntarget = \"y\"\n[settings]\nrate = -1.0\n"
                ),
                "setting",
            ),
            (
                format!("id = \"a\"\n{base}kind = \"sentient\"\ninputs = [\"x\"]\n"),
                "unknown variant",
            ),
        ] {
            let refused = Pack::parse(&text).expect_err(&text);
            assert!(refused.contains(why), "{why}: {refused}");
        }
    }
}
