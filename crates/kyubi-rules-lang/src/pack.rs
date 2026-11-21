//! Data-owned UCUM catalogue, attribute units, kind values and state maps.
use kyubi_rules_contract::rules::{Finite, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Precise catalogue refusal; no vocabulary is compiled into the checker.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Unknown code or alias.
    #[error("unknown UCUM code: {0}")]
    Unknown(String),
    /// Two dimensions do not have a declared conversion.
    #[error("incompatible units: {0} and {1}")]
    Incompatible(String, String),
    /// Catalogue byte bound exceeded.
    #[error("pack byte budget exceeded")]
    Budget,
    /// Invalid affine unit declaration.
    #[error("invalid unit {0}")]
    Unit(String),
    /// Empty or repeated unit/alias name.
    #[error("duplicate or empty unit/alias {0}")]
    Alias(String),
    /// Missing number/code delimiter.
    #[error("quantity must be '<number> <UCUM code>': {0}")]
    Quantity(String),
    /// Integer literal outside the exact storage range.
    #[error("integer quantity exceeds i64 range")]
    IntegerRange,
    /// Unsupported kind literal representation.
    #[error("kind values must be quantities, text or booleans")]
    Literal,
    /// Invalid numeric literal, retaining the standard parser cause.
    #[error("invalid quantity number {value}: {source}")]
    Number {
        /// Exact numeric token, bounded by the proposal budget.
        value: String,
        /// Numeric parser failure.
        #[source]
        source: std::num::ParseFloatError,
    },
    /// Non-finite conversion or malformed core value.
    #[error(transparent)]
    Value(#[from] kyubi_core::ValueError),
    /// A rules value its owner refuses.
    #[error("{0}")]
    Rules(#[from] kyubi_rules_contract::rules::RulesError),
    /// Retains the underlying document parser cause.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// Strict duplicate-key refusal with the original parser cause.
    #[error(transparent)]
    Strict(#[from] serde_saphyr::Error),
}
/// One affine conversion to a pack-defined dimension's base unit.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    /// Open dimension identity; currencies/annotated counts use distinct dimensions unless declared convertible.
    pub dimension: String,
    /// Multiplicative conversion to base.
    pub factor: f64,
    /// Additive conversion to base.
    pub offset: f64,
    /// Display aliases, resolved before sealing.
    pub aliases: Vec<String>,
    /// Human-facing name; not a unit identity.
    pub display: Option<String>,
}
/// Complete immutable rules pack; independent of context packs and snapshots.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    /// Edition of this complete pack.
    pub edition: String,
    /// UCUM code to conversion, no built-in unit vocabulary.
    pub units: BTreeMap<String, Unit>,
    /// Kind, then attribute, to canonical UCUM code.
    pub attribute_units: BTreeMap<String, BTreeMap<String, String>>,
    /// Kind, then attribute, to literal quantity/text/boolean.
    pub kind_values: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    /// Kind, then measure, then raw value, to state name.
    pub state_maps: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>>,
}
impl Pack {
    /// Parse a bounded standalone pack and validate all references.
    /// # Errors
    /// Refuses oversized input, malformed JSON, ambiguous aliases or unknown attribute units.
    pub fn parse(bytes: &[u8], max_bytes: usize) -> Result<Self, Error> {
        if bytes.len() > max_bytes {
            return Err(Error::Budget);
        }
        let _: serde_json::Value = serde_json::from_slice(bytes)?;
        // JSON's fixed serde recursion limit is checked above; safe YAML decoding
        // adds duplicate-key rejection without maintaining a second parser.
        let pack: Self = serde_saphyr::from_slice(bytes)?;
        pack.validate()?;
        Ok(pack)
    }
    /// Validate the whole catalogue before any proposal uses it; an empty catalogue works.
    /// # Errors
    /// Refuses invalid affine conversions, duplicate aliases and unresolved declared values.
    pub fn validate(&self) -> Result<(), Error> {
        let mut names = std::collections::BTreeSet::new();
        for (code, unit) in &self.units {
            if code.is_empty()
                || !kyubi_core::ucum_well_formed(code)
                || unit.dimension.is_empty()
                || unit.factor <= 0.0
                || !unit.factor.is_finite()
                || !unit.offset.is_finite()
            {
                return Err(Error::Unit(code.clone()));
            }
            if !names.insert(code) {
                return Err(Error::Alias(code.clone()));
            }
            for alias in &unit.aliases {
                if alias.is_empty() || !names.insert(alias) {
                    return Err(Error::Alias(alias.clone()));
                }
            }
        }
        for values in self.attribute_units.values() {
            for unit in values.values() {
                self.resolve(unit)?;
            }
        }
        for values in self.kind_values.values() {
            for value in values.values() {
                self.literal(value)?;
            }
        }
        Ok(())
    }
    /// Resolve an exact code or declared alias to its canonical code and conversion.
    /// # Errors
    /// Returns Unknown for an undeclared UCUM code.
    pub fn resolve<'a>(&'a self, code: &str) -> Result<(&'a str, &'a Unit), Error> {
        if let Some((key, unit)) = self.units.get_key_value(code) {
            return Ok((key, unit));
        }
        self.units
            .iter()
            .find(|(_, u)| u.aliases.iter().any(|a| a == code))
            .map(|(k, u)| (k.as_str(), u))
            .ok_or_else(|| Error::Unknown(code.into()))
    }
    /// Convert only within a declared dimension, normalizing zero and checking overflow.
    /// # Errors
    /// Refuses unknown/incompatible units and non-finite input/output.
    pub fn convert(&self, value: f64, from: &str, to: &str) -> Result<Finite, Error> {
        Finite::new(value)?;
        let (_, a) = self.resolve(from)?;
        let (_, b) = self.resolve(to)?;
        if a.dimension != b.dimension {
            return Err(Error::Incompatible(from.into(), to.into()));
        }
        Ok(Finite::new(
            (value * a.factor + a.offset - b.offset) / b.factor,
        )?)
    }
    /// Parse a number and UCUM code, preserving exact integers above 2^53.
    /// # Errors
    /// Refuses missing numbers/codes, non-finite numbers and unknown units.
    pub fn quantity(&self, text: &str) -> Result<Value, Error> {
        let (number, code) = text
            .split_once(' ')
            .ok_or_else(|| Error::Quantity(text.into()))?;
        let (canonical, _) = self.resolve(code)?;
        if let Ok(integer) = number.parse::<i64>() {
            return Ok(Value::Integer(integer, canonical.into()));
        }
        if number
            .trim_start_matches(['+', '-'])
            .bytes()
            .all(|b| b.is_ascii_digit())
        {
            return Err(Error::IntegerRange);
        }
        let value = number.parse::<f64>().map_err(|source| Error::Number {
            value: number.into(),
            source,
        })?;
        Ok(Value::Quantity(Finite::new(value)?, canonical.into()))
    }
    fn literal(&self, value: &serde_json::Value) -> Result<Value, Error> {
        match value {
            serde_json::Value::Bool(v) => Ok(Value::Bool(*v)),
            serde_json::Value::String(v)
                if v.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+') =>
            {
                self.quantity(v)
            }
            serde_json::Value::String(v) => Ok(Value::Text(v.clone())),
            _ => Err(Error::Literal),
        }
    }
    /// Full replay payload; display names are presentation only and never sealed as unit identities.
    /// # Errors
    /// Refuses any invalid catalogue value before constructing evidence.
    pub fn revision(
        &self,
        previous: Option<kyubi_core::Hash32>,
    ) -> Result<kyubi_rules_contract::rules::RulesPackRevision, Error> {
        self.validate()?;
        let mut units = Vec::new();
        for (code, u) in &self.units {
            let mut aliases = u.aliases.clone();
            aliases.sort();
            units.push(kyubi_rules_contract::rules::Unit {
                code: code.clone(),
                dimension: u.dimension.clone(),
                factor: Finite::new(u.factor)?,
                offset: Finite::new(u.offset)?,
                aliases,
            });
        }
        let mut attribute_units = Vec::new();
        for (kind, attrs) in &self.attribute_units {
            for (attribute, unit) in attrs {
                attribute_units.push(kyubi_rules_contract::rules::AttributeUnit {
                    kind: kind.clone(),
                    attribute: attribute.clone(),
                    unit: self.resolve(unit)?.0.into(),
                });
            }
        }
        let mut kind_values = Vec::new();
        for (kind, attrs) in &self.kind_values {
            for (attribute, value) in attrs {
                kind_values.push(kyubi_rules_contract::rules::KindValue {
                    kind: kind.clone(),
                    attribute: attribute.clone(),
                    value: self.literal(value)?,
                });
            }
        }
        let mut state_maps = Vec::new();
        for (kind, measures) in &self.state_maps {
            for (measure, values) in measures {
                for (raw, state) in values {
                    state_maps.push(kyubi_rules_contract::rules::StateMap {
                        kind: kind.clone(),
                        measure: measure.clone(),
                        raw: raw.clone(),
                        state: state.clone(),
                    });
                }
            }
        }
        let mut revision = kyubi_rules_contract::rules::RulesPackRevision {
            edition: self.edition.clone(),
            previous,
            units,
            attribute_units,
            kind_values,
            state_maps,
            digest: kyubi_core::Hash32::from_bytes([0; 32]),
        };
        revision.digest = kyubi_rules_contract::rules::pack_digest(&revision);
        Ok(revision)
    }
}
