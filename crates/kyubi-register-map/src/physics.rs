//! Physics checks of a proposed map against observed values: rule packs as data
//! (context/register-maps/physics.toml). Each check takes the points whose claimed quantity it
//! needs and says whether what was observed agrees: evidence for or against each point's
//! claimed meaning, never a change to the map.
use crate::{MapPoint, Pack, Refused, refused};
use serde::Deserialize;
use std::collections::BTreeMap;

/// One check: a formula over named inputs.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// Its id.
    pub id: String,
    /// What it checks, in plain words.
    pub words: String,
    /// Input name to the point it reads: `quantity`, `quantity phase`, or
    /// `quantity when other_quantity meaning` (the quantity's mean while the other point
    /// means that state).
    pub inputs: BTreeMap<String, String>,
    /// The rules-language formula that is true when the observations agree.
    pub holds: String,
    /// `each` sample, or `all` the observation at once (window `observed`).
    pub over: String,
}

/// A plausible range of engineering values for a unit.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    /// The unit.
    pub unit: String,
    /// Lowest plausible value.
    pub min: f64,
    /// Highest plausible value.
    pub max: f64,
}

/// The checks of a rule pack.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checks {
    /// Formula bounds.
    pub bounds: Bounds,
    /// The checks.
    pub check: Vec<Check>,
    /// Plausible ranges per unit.
    #[serde(default)]
    pub range: Vec<Range>,
}

impl Checks {
    /// The shipped checks.
    ///
    /// # Errors
    /// The shipped file is not valid (a build fault).
    pub fn shipped() -> Result<Self, Refused> {
        Self::parse(include_str!("../../../context/register-maps/physics.toml"))
    }

    /// Checks from strict TOML.
    ///
    /// # Errors
    /// Not valid checks.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let checks: Self = kyubi_strict::load(
            text,
            kyubi_strict::Format::Toml,
            kyubi_strict::Limits::shipped(),
        )
        .map_err(|e| refused(e.to_string()))?;
        if checks
            .range
            .iter()
            .any(|r| !(r.min.is_finite() && r.max.is_finite() && r.min < r.max))
        {
            return Err(refused("a range is min below max, both finite"));
        }
        for c in &checks.check {
            if !matches!(c.over.as_str(), "each" | "all") {
                return Err(refused(format!("{}: over is each or all", c.id)));
            }
            formula(&c.holds).map_err(|e| refused(format!("{}: {e}", c.id)))?;
        }
        Ok(checks)
    }
}

/// Observed values: per sample time (ms), each point's raw value by point name.
pub type Samples = Vec<(i64, BTreeMap<String, f64>)>;

/// What a check concluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The observations agree with the claimed meanings.
    For,
    /// They contradict them.
    Against,
}

/// Evidence for or against points' claimed meanings.
#[derive(Debug, Clone, PartialEq)]
pub struct Evidence {
    /// The check.
    pub check: String,
    /// The points it is about.
    pub points: Vec<String>,
    /// For or against.
    pub verdict: Verdict,
    /// What was seen, in plain words.
    pub words: String,
}

/// How large a check's formula may be and how much work its evaluation may do
/// (physics.toml `[bounds]`).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    /// Longest formula, bytes.
    pub formula_bytes: usize,
    /// Deepest nesting of a formula.
    pub formula_depth: usize,
    /// Work one evaluation may do.
    pub cost: usize,
}

fn bounds() -> Bounds {
    #[derive(Deserialize)]
    struct File {
        bounds: Bounds,
    }
    #[expect(clippy::expect_used, reason = "the shipped file is checked by a test")]
    let file: File = toml::from_str(include_str!("../../../context/register-maps/physics.toml"))
        .expect("the shipped physics bounds");
    file.bounds
}

fn formula(text: &str) -> Result<kyubi_rules_lang::expression::Expression, String> {
    let b = bounds();
    kyubi_rules_lang::expression::parse(text, b.formula_bytes, b.formula_depth)
        .map_err(|e| e.to_string())
}

/// The point an input names: by claimed quantity, and phase when given.
fn point<'p>(pack: &'p Pack, quantity: &str, phase: Option<&str>) -> Option<&'p MapPoint> {
    pack.point.iter().find(|p| {
        p.quantity.as_deref() == Some(quantity) && (phase.is_none() || p.phase.as_deref() == phase)
    })
}

/// The inputs a formula reads: per name, a series of engineering values.
struct Inputs {
    series: BTreeMap<String, Vec<(i64, f64)>>,
    first: i64,
}

impl kyubi_expr::evaluate::View for Inputs {
    fn value(&self, name: &str, at: i64) -> kyubi_expr::evaluate::Evaluated {
        let held = self
            .series
            .get(name)
            .and_then(|s| s.iter().rev().find(|(t, _)| *t <= at).or_else(|| s.first()))
            .map(|(_, v)| *v);
        number(held)
    }
    fn samples(&self, name: &str, start: i64, end: i64) -> Vec<kyubi_expr::evaluate::Sample> {
        self.series
            .get(name)
            .map(|s| {
                s.iter()
                    .enumerate()
                    .filter(|(_, (t, _))| (start..=end).contains(t))
                    .map(|(i, (t, v))| kyubi_expr::evaluate::Sample {
                        at: *t,
                        order: u64::try_from(i).unwrap_or(u64::MAX),
                        value: number(Some(*v)),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    fn boundaries(&self, start: i64, end: i64) -> Vec<i64> {
        let mut times: Vec<i64> = self
            .series
            .values()
            .flat_map(|s| s.iter().map(|(t, _)| *t))
            .filter(|t| (start..=end).contains(t))
            .collect();
        times.sort_unstable();
        times.dedup();
        times
    }
    fn window(&self, name: &str, at: i64) -> Option<(i64, i64)> {
        (name == "observed").then_some((self.first, at))
    }
    fn counter(
        &self,
        _name: &str,
    ) -> Option<(
        kyubi_rules_contract::rules::Value,
        kyubi_rules_contract::rules::Value,
    )> {
        None
    }
    fn state(&self, _name: &str, _value: &kyubi_rules_contract::rules::Value) -> Option<String> {
        None
    }
}

fn number(v: Option<f64>) -> kyubi_expr::evaluate::Evaluated {
    v.and_then(|v| kyubi_rules_contract::rules::Finite::new(v).ok())
        .map(|v| {
            kyubi_expr::evaluate::Evaluated::good(kyubi_rules_contract::rules::Value::Quantity(
                v,
                String::new(),
            ))
        })
        .unwrap_or_else(kyubi_expr::evaluate::Evaluated::unknown)
}

/// The series each input of a check reads, and the points they come from; `None` when the map
/// lacks a point the check needs.
fn inputs(pack: &Pack, check: &Check, samples: &Samples) -> Option<(Inputs, Vec<String>)> {
    let mut series = BTreeMap::new();
    let mut points = Vec::new();
    let first = samples.first().map_or(0, |(t, _)| *t);
    for (name, selector) in &check.inputs {
        let words: Vec<&str> = selector.split_whitespace().collect();
        let values: Vec<(i64, f64)> = match words.as_slice() {
            [quantity, "when", other, state] => {
                let p = point(pack, quantity, None)?;
                let by = point(pack, other, None)?;
                points.extend([p.name.clone(), by.name.clone()]);
                let picked: Vec<f64> = samples
                    .iter()
                    .filter(|(_, s)| {
                        s.get(&by.name)
                            .is_some_and(|raw| by.meaning(*raw) == Some(*state))
                    })
                    .filter_map(|(_, s)| s.get(&p.name).map(|raw| p.engineering(*raw)))
                    .collect();
                if picked.is_empty() {
                    return None;
                }
                vec![(first, picked.iter().sum::<f64>() / picked.len() as f64)]
            }
            [quantity] | [quantity, _] => {
                let p = point(pack, quantity, words.get(1).copied())?;
                points.push(p.name.clone());
                samples
                    .iter()
                    .filter_map(|(t, s)| s.get(&p.name).map(|raw| (*t, p.engineering(*raw))))
                    .collect()
            }
            _ => return None,
        };
        series.insert(name.clone(), values);
    }
    points.dedup();
    Some((Inputs { series, first }, points))
}

/// Run the checks over the observations through kyubi-expr. A check whose points the map
/// lacks, or that decided nothing, says nothing.
pub fn verify(pack: &Pack, checks: &Checks, samples: &Samples) -> Vec<Evidence> {
    let units = kyubi_rules_lang::pack::Pack::default();
    let mut out = Vec::new();
    for c in &checks.check {
        let Ok(tree) = formula(&c.holds) else {
            continue;
        };
        let Some((view, points)) = inputs(pack, c, samples) else {
            continue;
        };
        let times: Vec<i64> = if c.over == "all" {
            samples.last().map(|(t, _)| vec![*t]).unwrap_or_default()
        } else {
            samples.iter().map(|(t, _)| *t).collect()
        };
        let (mut agree, mut disagree) = (0usize, 0usize);
        for at in times {
            let mut cost = bounds().cost;
            match kyubi_expr::evaluate::evaluate(&tree, &view, &units, at, &mut cost)
                .map(|e| e.truth())
            {
                Ok(kyubi_rules_contract::rules::Truth::True) => agree += 1,
                Ok(kyubi_rules_contract::rules::Truth::False) => disagree += 1,
                _ => {}
            }
        }
        if agree + disagree == 0 {
            continue;
        }
        out.push(Evidence {
            check: c.id.clone(),
            points,
            verdict: if disagree == 0 {
                Verdict::For
            } else {
                Verdict::Against
            },
            words: format!(
                "{}: holds at {agree} of {} evaluations",
                c.words,
                agree + disagree
            ),
        });
    }
    out
}

/// Each point whose observed values contradict what the map claims for it: values outside its
/// unit's plausible range (a wrong scale, type or word order), non-finite values, or raw values
/// its meanings do not name. Evidence against, with what was seen.
pub fn cross_check(pack: &Pack, checks: &Checks, samples: &Samples) -> Vec<Evidence> {
    let mut out = Vec::new();
    for p in &pack.point {
        let raws: Vec<f64> = samples
            .iter()
            .filter_map(|(_, s)| s.get(&p.name).copied())
            .collect();
        if raws.is_empty() {
            continue;
        }
        let against = |words: String| Evidence {
            check: "claimed-type-scale-unit".into(),
            points: vec![p.name.clone()],
            verdict: Verdict::Against,
            words,
        };
        if raws.iter().any(|r| !r.is_finite()) {
            out.push(against(format!(
                "{} read values that are not numbers: its type or word order is wrong",
                p.name
            )));
            continue;
        }
        let values: Vec<f64> = raws.iter().map(|r| p.engineering(*r)).collect();
        if let Some(unit) = &p.unit
            && let Some(r) = checks.range.iter().find(|r| &r.unit == unit)
        {
            let (lo, hi) = values
                .iter()
                .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
            // The range is a formula like every other check, evaluated by kyubi-expr.
            let inside = format!("lo >= {} and hi <= {}", r.min, r.max);
            let view = Inputs {
                series: BTreeMap::from([
                    ("lo".to_owned(), vec![(0, lo)]),
                    ("hi".to_owned(), vec![(0, hi)]),
                ]),
                first: 0,
            };
            let mut cost = bounds().cost;
            let truth = formula(&inside).ok().and_then(|tree| {
                kyubi_expr::evaluate::evaluate(
                    &tree,
                    &view,
                    &kyubi_rules_lang::pack::Pack::default(),
                    0,
                    &mut cost,
                )
                .ok()
                .map(|e| e.truth())
            });
            if truth == Some(kyubi_rules_contract::rules::Truth::False) {
                out.push(against(format!(
                    "{} read {lo} to {hi} {unit}, outside {} to {}: its scale, type or word order is wrong",
                    p.name, r.min, r.max
                )));
                continue;
            }
        }
        if !p.meanings.is_empty() {
            let unnamed: Vec<f64> = raws
                .iter()
                .copied()
                .filter(|r| p.meaning(*r).is_none())
                .collect();
            if !unnamed.is_empty() {
                out.push(against(format!(
                    "{} read {:?}, which its meanings do not name",
                    p.name,
                    unnamed.iter().take(5).collect::<Vec<_>>()
                )));
            }
        }
    }
    out
}
