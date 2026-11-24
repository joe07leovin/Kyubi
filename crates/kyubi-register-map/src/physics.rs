//! Physics checks of a proposed map against observed values: rule packs as data
//! (context/register-maps/physics.toml). Each check takes the points whose claimed quantity it
//! needs and says whether what was observed agrees: evidence for or against each point's
//! claimed meaning, never a change to the map.
use crate::{MapPoint, Pack, Refused, refused};
use serde::Deserialize;
use std::collections::BTreeMap;

/// One check.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// Its id.
    pub id: String,
    /// What it checks, in plain words.
    pub words: String,
    /// `power_product`, `energy_integral`, `near_nominal`, `phases_balanced`,
    /// `rises_with_state`.
    pub kind: String,
    /// Allowed relative difference.
    pub tolerance: f64,
    /// Nominal values (`near_nominal`).
    #[serde(default)]
    pub nominal: Vec<f64>,
    /// The quantity (`phases_balanced`).
    #[serde(default)]
    pub quantity: Option<String>,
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
    /// The checks.
    pub check: Vec<Check>,
    /// Plausible ranges per unit.
    #[serde(default)]
    pub range: Vec<Range>,
}

const KINDS: [&str; 5] = [
    "power_product",
    "energy_integral",
    "near_nominal",
    "phases_balanced",
    "rises_with_state",
];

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
            if !KINDS.contains(&c.kind.as_str()) || !(0.0..=1.0).contains(&c.tolerance) {
                return Err(refused(format!(
                    "{}: unknown kind or tolerance outside 0..1",
                    c.id
                )));
            }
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

fn with<'p>(pack: &'p Pack, quantity: &str) -> Vec<&'p MapPoint> {
    pack.point
        .iter()
        .filter(|p| p.quantity.as_deref() == Some(quantity))
        .collect()
}

fn value(sample: &BTreeMap<String, f64>, p: &MapPoint) -> Option<f64> {
    sample
        .get(&p.name)
        .map(|raw| p.engineering(*raw))
        .filter(|v| v.is_finite())
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    let scale = a.abs().max(b.abs()).max(f64::EPSILON);
    (a - b).abs() / scale <= tolerance
}

fn names(points: &[&MapPoint]) -> Vec<String> {
    points.iter().map(|p| p.name.clone()).collect()
}

/// Run the checks over the observations. A check whose quantities the map lacks, or that saw
/// too little, says nothing.
pub fn verify(pack: &Pack, checks: &Checks, samples: &Samples) -> Vec<Evidence> {
    let mut out = Vec::new();
    for c in &checks.check {
        let found = match c.kind.as_str() {
            "power_product" => power_product(pack, c, samples),
            "energy_integral" => energy_integral(pack, c, samples),
            "near_nominal" => near_nominal(pack, c, samples),
            "phases_balanced" => phases_balanced(pack, c, samples),
            _ => rises_with_state(pack, c, samples),
        };
        out.extend(found);
    }
    out
}

fn evidence(c: &Check, points: Vec<String>, agree: bool, words: String) -> Evidence {
    Evidence {
        check: c.id.clone(),
        points,
        verdict: if agree {
            Verdict::For
        } else {
            Verdict::Against
        },
        words: format!("{}: {words}", c.words),
    }
}

fn power_product(pack: &Pack, c: &Check, samples: &Samples) -> Option<Evidence> {
    let (volts, amps, pf, power) = (
        with(pack, "voltage"),
        with(pack, "current"),
        with(pack, "power_factor"),
        with(pack, "power"),
    );
    let total = *power.first()?;
    let pf = *pf.first()?;
    // Pair each phase's voltage with its current.
    let pairs: Vec<(&MapPoint, &MapPoint)> = volts
        .iter()
        .filter_map(|v| amps.iter().find(|a| a.phase == v.phase).map(|a| (*v, *a)))
        .collect();
    if pairs.is_empty() {
        return None;
    }
    let (mut agree, mut seen) = (0, 0);
    let mut worst = 0.0f64;
    for (_, s) in samples {
        let Some(p) = value(s, total) else { continue };
        let Some(f) = value(s, pf) else { continue };
        let sum: Option<f64> = pairs
            .iter()
            .map(|(v, a)| Some(value(s, v)? * value(s, a)? * f))
            .sum();
        let Some(sum) = sum else { continue };
        seen += 1;
        if close(sum, p, c.tolerance) {
            agree += 1;
        }
        worst = worst.max((sum - p).abs() / p.abs().max(f64::EPSILON));
    }
    if seen == 0 {
        return None;
    }
    let mut points: Vec<&MapPoint> = pairs.iter().flat_map(|(v, a)| [*v, *a]).collect();
    points.extend([pf, total]);
    Some(evidence(
        c,
        names(&points),
        agree == seen,
        format!(
            "{agree} of {seen} samples within {:.0}% (worst {:.1}%)",
            c.tolerance * 100.0,
            worst * 100.0
        ),
    ))
}

fn energy_integral(pack: &Pack, c: &Check, samples: &Samples) -> Option<Evidence> {
    let power = *with(pack, "power").first()?;
    let energy = *with(pack, "energy").first()?;
    let rows: Vec<(i64, f64, f64)> = samples
        .iter()
        .filter_map(|(t, s)| Some((*t, value(s, power)?, value(s, energy)?)))
        .collect();
    if rows.len() < 3 {
        return None;
    }
    // Trapezoids of power (W) over hours give Wh; the energy point is in kWh.
    let mut integral_wh = 0.0;
    for w in rows.windows(2) {
        let hours = (w[1].0 - w[0].0) as f64 / 3_600_000.0;
        integral_wh += (w[0].1 + w[1].1) / 2.0 * hours;
    }
    let grown_kwh = rows[rows.len() - 1].2 - rows[0].2;
    let unit = energy.unit.as_deref().unwrap_or("kWh");
    let integral = if unit.eq_ignore_ascii_case("Wh") {
        integral_wh
    } else {
        integral_wh / 1000.0
    };
    Some(evidence(
        c,
        vec![power.name.clone(), energy.name.clone()],
        close(grown_kwh, integral, c.tolerance) && grown_kwh >= 0.0,
        format!(
            "energy grew {grown_kwh:.4} {unit}, power over the time gives {integral:.4} {unit}"
        ),
    ))
}

fn near_nominal(pack: &Pack, c: &Check, samples: &Samples) -> Option<Evidence> {
    let f = *with(pack, "frequency").first()?;
    let values: Vec<f64> = samples.iter().filter_map(|(_, s)| value(s, f)).collect();
    if values.is_empty() || c.nominal.is_empty() {
        return None;
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let agree = c.nominal.iter().any(|n| close(mean, *n, c.tolerance));
    Some(evidence(
        c,
        vec![f.name.clone()],
        agree,
        format!("mean {mean:.2} against {:?}", c.nominal),
    ))
}

fn phases_balanced(pack: &Pack, c: &Check, samples: &Samples) -> Option<Evidence> {
    let points = with(pack, c.quantity.as_deref()?);
    if points.len() < 2 {
        return None;
    }
    let means: Vec<f64> = points
        .iter()
        .map(|p| {
            let v: Vec<f64> = samples.iter().filter_map(|(_, s)| value(s, p)).collect();
            (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
        })
        .collect::<Option<Vec<f64>>>()?;
    let (lo, hi) = means
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), m| (lo.min(*m), hi.max(*m)));
    Some(evidence(
        c,
        names(&points),
        close(lo, hi, c.tolerance),
        format!("phase means from {lo:.1} to {hi:.1}"),
    ))
}

fn rises_with_state(pack: &Pack, c: &Check, samples: &Samples) -> Option<Evidence> {
    let state = *with(pack, "run_state").first()?;
    let current = *with(pack, "current").first()?;
    let (mut running, mut stopped) = (Vec::new(), Vec::new());
    for (_, s) in samples {
        let (Some(raw), Some(i)) = (s.get(&state.name), value(s, current)) else {
            continue;
        };
        match state.meaning(*raw) {
            Some("running") => running.push(i),
            Some("stopped") => stopped.push(i),
            _ => {}
        }
    }
    if running.is_empty() || stopped.is_empty() {
        return None;
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let (r, s) = (mean(&running), mean(&stopped));
    Some(evidence(
        c,
        vec![state.name.clone(), current.name.clone()],
        r > s * (1.0 + c.tolerance),
        format!("current {r:.2} running, {s:.2} stopped"),
    ))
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
            if lo < r.min || hi > r.max {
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
