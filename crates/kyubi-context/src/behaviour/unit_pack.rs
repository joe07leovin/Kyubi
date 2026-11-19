//! The unit pack: units and their conversion to one base per measure. `base = value * factor +
//! offset`. Bounded TOML, selected explicitly; no selection means no unit question is asked.
use crate::naming_pack::Selection;
use serde::Deserialize;
use std::{collections::BTreeMap, num::NonZeroUsize};

/// One unit of one measure.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Unit {
    /// The stored code.
    pub code: String,
    /// The measure it belongs to.
    pub measures: String,
    /// Multiplier to the measure's base unit.
    pub factor: f64,
    /// Added after multiplying.
    pub offset: f64,
}

/// A unit pack as written.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pack {
    /// Stable identifier, independent of filename.
    pub id: String,
    /// Units, in the order questions prefer them.
    pub units: Vec<Unit>,
}

/// Validated, captured unit data. The default knows no unit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Units {
    units: Vec<Unit>,
}

impl Units {
    /// Discover bounded regular files and select explicitly; a later pack replaces a unit it
    /// restates. Unknown identifiers fail closed.
    ///
    /// # Errors
    /// The folder cannot be read within its budget, or a pack is malformed.
    pub fn load(selection: &Selection, budget: NonZeroUsize) -> Result<Self, String> {
        if selection.packs.is_empty() {
            return Ok(Self::default());
        }
        let directory = selection
            .directory
            .as_deref()
            .ok_or("unit packs are selected without a folder")?;
        let mut catalog = BTreeMap::new();
        for text in crate::pack_files::read(directory, budget, "unit")? {
            let pack: Pack = toml::from_str(&text).map_err(|_| "invalid unit declaration")?;
            if pack.id.is_empty() || catalog.insert(pack.id.clone(), pack).is_some() {
                return Err("empty or duplicate unit identifier".into());
            }
        }
        let mut chosen = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for id in &selection.packs {
            if !seen.insert(id) {
                return Err("duplicate unit selection".into());
            }
            chosen.push(catalog.get(id).ok_or("unknown unit pack")?.clone());
        }
        Self::from_packs(chosen)
    }

    /// Merge packs in precedence order and validate the result.
    ///
    /// # Errors
    /// A unit has no code or measure, or a factor that is not finite and positive.
    pub fn from_packs(packs: Vec<Pack>) -> Result<Self, String> {
        let mut units: Vec<Unit> = Vec::new();
        for unit in packs.into_iter().flat_map(|p| p.units) {
            if unit.code.is_empty()
                || unit.measures.is_empty()
                || !unit.factor.is_finite()
                || unit.factor <= 0.0
                || !unit.offset.is_finite()
            {
                return Err("a unit needs a code, a measure and a finite positive factor".into());
            }
            match units
                .iter_mut()
                .find(|u| u.code == unit.code && u.measures == unit.measures)
            {
                Some(slot) => *slot = unit,
                None => units.push(unit),
            }
        }
        Ok(Self { units })
    }

    /// The units of one measure.
    pub fn of<'a, 'b>(&'a self, measure: &'b str) -> impl Iterator<Item = &'a Unit> + use<'a, 'b> {
        self.units.iter().filter(move |u| u.measures == measure)
    }

    /// The first pair of different units of `measure` whose scale ratio explains a spread
    /// ratio of `ratio` (the first tag's spread over the second's), within `tolerance`.
    pub fn explain(&self, measure: &str, ratio: f64, tolerance: f64) -> Option<(&Unit, &Unit)> {
        if !ratio.is_finite() || ratio <= 0.0 {
            return None;
        }
        self.of(measure).find_map(|a| {
            self.of(measure)
                .filter(|b| b.code != a.code && b.factor != a.factor)
                .find(|b| {
                    // A value in unit `a` spreads by 1/factor_a per base step.
                    let expected = b.factor / a.factor;
                    ((ratio - expected) / expected).abs() <= tolerance
                })
                .map(|b| (a, b))
        })
    }
}
