//! What a probe saw, when a device does not say what it is: each register's shape over a few
//! read rounds (present, changing, constant, monotonic, a small set of states), and from the
//! values themselves a proposed type and word order (a float that only reads plausibly one way
//! round, a counter that only grows one way round). Proposals a person confirms.
/// One register's shape over the rounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    /// The register.
    pub register: u16,
    /// It answered in every round.
    pub present: bool,
    /// Its value changed between rounds.
    pub changing: bool,
    /// It never grew smaller (and changed).
    pub monotonic: bool,
    /// The distinct values it took, when few and small (a state).
    pub states: Option<Vec<u16>>,
}

/// A proposed reading of one or two registers.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    /// The first register.
    pub register: u16,
    /// The proposed type (`float32`, `uint32`, `uint16`, `int16`).
    pub kind: &'static str,
    /// The proposed order (`ABCD`, `CDAB`) for two registers.
    pub order: Option<&'static str>,
    /// Why, in plain words.
    pub reason: String,
    /// The values it reads as, round by round.
    pub values: Vec<f64>,
}

/// Rounds of a probe: each the range's words from `start`, or `None` when the round failed.
pub type Rounds = [Option<Vec<u16>>];

fn column(rounds: &Rounds, i: usize) -> Option<Vec<u16>> {
    rounds.iter().map(|r| r.as_ref()?.get(i).copied()).collect()
}

/// Each register's shape.
pub fn fingerprint(start: u16, rounds: &Rounds) -> Vec<Shape> {
    let width = rounds.iter().flatten().map(Vec::len).max().unwrap_or(0);
    (0..width)
        .map(|i| {
            let register = start.saturating_add(u16::try_from(i).unwrap_or(u16::MAX));
            let Some(v) = column(rounds, i) else {
                return Shape {
                    register,
                    present: false,
                    changing: false,
                    monotonic: false,
                    states: None,
                };
            };
            let changing = v.windows(2).any(|w| w[0] != w[1]);
            let mut distinct = v.clone();
            distinct.sort_unstable();
            distinct.dedup();
            Shape {
                register,
                present: true,
                changing,
                monotonic: changing && v.windows(2).all(|w| w[0] <= w[1]),
                states: (distinct.len() <= 8 && distinct.iter().all(|s| *s <= 16))
                    .then_some(distinct),
            }
        })
        .collect()
}

fn pair(a: u16, b: u16) -> [u8; 4] {
    let (a, b) = (a.to_be_bytes(), b.to_be_bytes());
    [a[0], a[1], b[0], b[1]]
}

/// A float that reads like a measurement: finite, zero or of a plausible magnitude.
fn plausible(v: f32) -> bool {
    v.is_finite() && (v == 0.0 || (1e-3..=1e9).contains(&v.abs()))
}

fn spread(v: &[f64]) -> f64 {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64;
    var.sqrt() / mean.abs().max(1e-9)
}

/// Proposed types from what the registers held.
pub fn propose(start: u16, rounds: &Rounds) -> Vec<Proposal> {
    let shapes = fingerprint(start, rounds);
    let mut out = Vec::new();
    let mut taken = vec![false; shapes.len()];
    for i in 0..shapes.len() {
        if taken[i] || !shapes[i].present {
            continue;
        }
        let register = shapes[i].register;
        // Two registers: a float or a 32-bit counter, whichever way round reads plausibly.
        if i + 1 < shapes.len()
            && shapes[i + 1].present
            && (shapes[i].changing || shapes[i + 1].changing)
            && let (Some(a), Some(b)) = (column(rounds, i), column(rounds, i + 1))
        {
            let mut best: Option<Proposal> = None;
            for (order, swap) in [("ABCD", false), ("CDAB", true)] {
                let floats: Vec<f32> = a
                    .iter()
                    .zip(&b)
                    .map(|(x, y)| {
                        f32::from_be_bytes(if swap { pair(*y, *x) } else { pair(*x, *y) })
                    })
                    .collect();
                let values: Vec<f64> = floats.iter().map(|f| f64::from(*f)).collect();
                if floats.iter().all(|f| plausible(*f)) && floats.iter().any(|f| *f != 0.0) {
                    let candidate = Proposal {
                        register,
                        kind: "float32",
                        order: Some(order),
                        reason: format!("reads as plausible measurements {order}"),
                        values: values.clone(),
                    };
                    if best
                        .as_ref()
                        .is_none_or(|b| spread(&values) < spread(&b.values))
                    {
                        best = Some(candidate);
                    }
                }
                let counts: Vec<u32> = a
                    .iter()
                    .zip(&b)
                    .map(|(x, y)| {
                        u32::from_be_bytes(if swap { pair(*y, *x) } else { pair(*x, *y) })
                    })
                    .collect();
                if best.is_none()
                    && counts.windows(2).all(|w| w[0] <= w[1])
                    && counts.windows(2).any(|w| w[0] < w[1])
                    && counts.windows(2).all(|w| w[1] - w[0] < 1 << 16)
                {
                    best = Some(Proposal {
                        register,
                        kind: "uint32",
                        order: Some(order),
                        reason: format!("a counter that only grows, {order}"),
                        values: counts.iter().map(|c| f64::from(*c)).collect(),
                    });
                }
            }
            if let Some(p) = best {
                taken[i] = true;
                taken[i + 1] = true;
                out.push(p);
                continue;
            }
        }
        let Some(v) = column(rounds, i) else { continue };
        if !shapes[i].changing {
            continue;
        }
        let (kind, reason, values): (&str, String, Vec<f64>) =
            if let Some(states) = &shapes[i].states {
                (
                    "uint16",
                    format!("a state taking {states:?}"),
                    v.iter().map(|x| f64::from(*x)).collect(),
                )
            } else if v.iter().all(|x| *x >= 0x8000) || v.iter().any(|x| *x >= 0xFF00) {
                (
                    "int16",
                    "values near 65535 read as small negatives".into(),
                    v.iter()
                        .map(|x| f64::from(i16::from_be_bytes(x.to_be_bytes())))
                        .collect(),
                )
            } else {
                (
                    "uint16",
                    "a changing word".into(),
                    v.iter().map(|x| f64::from(*x)).collect(),
                )
            };
        taken[i] = true;
        out.push(Proposal {
            register,
            kind,
            order: None,
            reason,
            values,
        });
    }
    out
}
