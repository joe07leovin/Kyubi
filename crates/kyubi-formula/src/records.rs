//! The formula engine's sealed results: one named kind, owned here (no row in config/kinds.toml).
use kyubi_core::{DecodeError, Decoder, Encoder, Hash32};

/// A formula's figure for one window, or why there is none.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The figure in the formula's unit; `uncertain` when an input reading was uncertain.
    Value {
        /// The figure.
        value: f64,
        /// Its unit (the formula's).
        unit: String,
        /// Whether an input reading was uncertain.
        uncertain: bool,
    },
    /// No figure: a division by zero, a missing or gapped input, and so on.
    Gap(String),
}

/// One formula for one instance and one window.
#[derive(Debug, Clone, PartialEq)]
pub struct FormulaResult {
    /// The formula.
    pub formula: String,
    /// The formula's digest (what decided this figure).
    pub digest: Hash32,
    /// The machine, line or site.
    pub instance: String,
    /// Window start, milliseconds UTC (inclusive).
    pub from_ms: i64,
    /// Window end, milliseconds UTC (exclusive).
    pub to_ms: i64,
    /// 0 for the first result of the window; each correction by late data adds one.
    pub revision: u32,
    /// The figure, or the gap and its reason.
    pub outcome: Outcome,
    /// Readings of its own inputs in the window.
    pub readings: u64,
    /// The newest sealed record that went into it.
    pub last_seq: u64,
}

/// The formula engine's sealed records.
#[derive(Debug, Clone, PartialEq)]
pub enum FormulaRecord {
    /// A formula's figure for one window.
    Result(FormulaResult),
}

impl kyubi_core::RecordKind for FormulaRecord {
    const NAMES: &'static [&'static str] = &["FormulaResult"];
    fn name(&self) -> &'static str {
        "FormulaResult"
    }
    fn encode_body(&self, enc: &mut Encoder) {
        let Self::Result(r) = self;
        enc.text(&r.formula)
            .hash(&r.digest)
            .text(&r.instance)
            .i64(r.from_ms)
            .i64(r.to_ms)
            .u32(r.revision);
        match &r.outcome {
            Outcome::Value {
                value,
                unit,
                uncertain,
            } => {
                enc.u8(0)
                    .u64(value.to_bits())
                    .text(unit)
                    .u8(u8::from(*uncertain));
            }
            Outcome::Gap(reason) => {
                enc.u8(1).text(reason);
            }
        }
        enc.u64(r.readings).u64(r.last_seq);
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let formula = dec.text()?.to_owned();
        let digest = dec.hash()?;
        let instance = dec.text()?.to_owned();
        let from_ms = dec.i64()?;
        let to_ms = dec.i64()?;
        let revision = dec.u32()?;
        let outcome = match dec.u8()? {
            0 => Outcome::Value {
                value: f64::from_bits(dec.u64()?),
                unit: dec.text()?.to_owned(),
                uncertain: dec.u8()? != 0,
            },
            _ => Outcome::Gap(dec.text()?.to_owned()),
        };
        Ok(Self::Result(FormulaResult {
            formula,
            digest,
            instance,
            from_ms,
            to_ms,
            revision,
            outcome,
            readings: dec.u64()?,
            last_seq: dec.u64()?,
        }))
    }
    fn check(&self) -> Result<(), String> {
        let Self::Result(r) = self;
        if r.formula.is_empty() || r.instance.is_empty() {
            return Err("a formula result names its formula and instance".into());
        }
        if r.from_ms >= r.to_ms {
            return Err("a formula result's window ends after it starts".into());
        }
        match &r.outcome {
            Outcome::Value { value, .. } if !value.is_finite() => {
                Err("a formula result is a finite number or a gap".into())
            }
            Outcome::Gap(reason) if reason.is_empty() => Err("a gap says why".into()),
            _ => Ok(()),
        }
    }
}

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<FormulaRecord>()]
}
