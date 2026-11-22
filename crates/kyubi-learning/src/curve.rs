//! Step 2: relation curves, the target against one input (pump flow against speed). Power sums
//! of x and y fit a straight line and a quadratic by least squares, each with its R²; the
//! quadratic is kept only when it explains clearly more. A binned mean over x is kept for the
//! screen. Fixed size, whatever the history.

/// The fitted curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// y = a + b·x + c·x²  (c is zero for a straight line).
    pub a: f64,
    /// Slope term.
    pub b: f64,
    /// Curvature term.
    pub c: f64,
    /// Share of the target's variation the curve explains, 0 to 1.
    pub r2: f64,
    /// Samples it was fitted on.
    pub samples: u64,
}

impl Fit {
    /// The curve's value at `x`.
    pub fn at(&self, x: f64) -> f64 {
        self.a + self.b * x + self.c * x * x
    }
}

/// A relation being learned.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    n: f64,
    /// Σx^k, k = 1..4.
    sx: [f64; 4],
    /// Σx^k·y, k = 0..2.
    sxy: [f64; 3],
    syy: f64,
    /// The binned span starts here, each bin `width` wide; it doubles when a sample falls
    /// outside, merging neighbouring bins, so the bins always cover every sample seen.
    lo: f64,
    width: f64,
    /// (count, Σy) per bin.
    bins: Vec<(u64, f64)>,
}

impl Curve {
    /// An empty relation with `bins` bins for the screen.
    pub fn new(bins: usize) -> Self {
        Self {
            n: 0.0,
            sx: [0.0; 4],
            sxy: [0.0; 3],
            syy: 0.0,
            lo: f64::NAN,
            width: 0.0,
            bins: vec![(0, 0.0); bins.max(2) & !1],
        }
    }

    /// Take one sample.
    pub fn add(&mut self, x: f64, y: f64) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        self.n += 1.0;
        let mut p = 1.0;
        for k in 0..4 {
            p *= x;
            self.sx[k] += p;
        }
        self.sxy[0] += y;
        self.sxy[1] += x * y;
        self.sxy[2] += x * x * y;
        self.syy += y * y;
        self.place(x, y);
    }

    fn place(&mut self, x: f64, y: f64) {
        let len = self.bins.len();
        if self.lo.is_nan() {
            self.lo = x;
        }
        if self.width == 0.0 && x != self.lo {
            // The second distinct value sets the first span, with room on both sides.
            let first_x = self.lo;
            let span = (x - first_x).abs() * 2.0;
            self.lo = first_x.min(x) - span / 4.0;
            self.width = span / len as f64;
            let first = std::mem::replace(&mut self.bins, vec![(0, 0.0); len]);
            let seen = first.iter().fold((0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
            let at = self.index(first_x);
            self.bins[at] = seen;
        }
        if self.width > 0.0 {
            while x >= self.lo + self.width * len as f64 {
                self.merge(false);
            }
            while x < self.lo {
                self.merge(true);
            }
        }
        let at = if self.width > 0.0 { self.index(x) } else { 0 };
        self.bins[at].0 += 1;
        self.bins[at].1 += y;
    }

    fn index(&self, x: f64) -> usize {
        (((x - self.lo) / self.width).floor() as usize).min(self.bins.len() - 1)
    }

    /// Double the span: pairs of bins become one; the new half goes right, or left when
    /// `leftward`.
    fn merge(&mut self, leftward: bool) {
        let len = self.bins.len();
        let mut merged = vec![(0, 0.0); len];
        let offset = if leftward { len / 2 } else { 0 };
        for i in 0..len / 2 {
            let (a, b) = (self.bins[2 * i], self.bins[2 * i + 1]);
            merged[offset + i] = (a.0 + b.0, a.1 + b.1);
        }
        if leftward {
            self.lo -= self.width * len as f64;
        }
        self.width *= 2.0;
        self.bins = merged;
    }

    fn r2(&self, fit: (f64, f64, f64)) -> f64 {
        let (a, b, c) = fit;
        let mean = self.sxy[0] / self.n;
        let total = self.syy - self.n * mean * mean;
        // Σ(y - ŷ)² expanded over the power sums.
        let s = |k: usize| if k == 0 { self.n } else { self.sx[k - 1] };
        let yhat2 = a * a * s(0)
            + b * b * s(2)
            + c * c * s(4)
            + 2.0 * a * b * s(1)
            + 2.0 * a * c * s(2)
            + 2.0 * b * c * s(3);
        let cross = a * self.sxy[0] + b * self.sxy[1] + c * self.sxy[2];
        let residual = self.syy - 2.0 * cross + yhat2;
        if total <= f64::EPSILON {
            1.0
        } else {
            (1.0 - residual / total).clamp(0.0, 1.0)
        }
    }

    /// The straight line, the quadratic, and the one kept (`quadratic_gain`); none below 3
    /// samples or when x never varied.
    pub fn fit(&self, quadratic_gain: f64) -> Option<Fit> {
        if self.n < 3.0 {
            return None;
        }
        let s = |k: usize| if k == 0 { self.n } else { self.sx[k - 1] };
        let line = solve2([[s(0), s(1)], [s(1), s(2)]], [self.sxy[0], self.sxy[1]])
            .map(|(a, b)| (a, b, 0.0))?;
        let quad = solve3(
            [[s(0), s(1), s(2)], [s(1), s(2), s(3)], [s(2), s(3), s(4)]],
            [self.sxy[0], self.sxy[1], self.sxy[2]],
        );
        let line_r2 = self.r2(line);
        let (best, r2) = match quad {
            Some(q) if self.r2(q) > line_r2 + quadratic_gain => (q, self.r2(q)),
            _ => (line, line_r2),
        };
        Some(Fit {
            a: best.0,
            b: best.1,
            c: best.2,
            r2,
            samples: self.n as u64,
        })
    }

    /// The binned mean over x: (bin centre, mean y, samples) for each bin with samples.
    pub fn binned(&self) -> Vec<(f64, f64, u64)> {
        let width = self.width;
        self.bins
            .iter()
            .enumerate()
            .filter(|(_, (n, _))| *n > 0)
            .map(|(i, (n, sum))| (self.lo + width * (i as f64 + 0.5), sum / *n as f64, *n))
            .collect()
    }
}

fn solve2(m: [[f64; 2]; 2], v: [f64; 2]) -> Option<(f64, f64)> {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    if det.abs() < 1e-12 * m[0][0].abs().max(1.0) * m[1][1].abs().max(1.0) {
        return None;
    }
    Some((
        (v[0] * m[1][1] - m[0][1] * v[1]) / det,
        (m[0][0] * v[1] - v[0] * m[1][0]) / det,
    ))
}

/// Gaussian elimination with partial pivoting on a 3×3 system.
pub(crate) fn solve3(mut m: [[f64; 3]; 3], mut v: [f64; 3]) -> Option<(f64, f64, f64)> {
    for col in 0..3 {
        let pivot = (col..3).max_by(|a, b| m[*a][col].abs().total_cmp(&m[*b][col].abs()))?;
        if m[pivot][col].abs() < 1e-12 {
            return None;
        }
        m.swap(col, pivot);
        v.swap(col, pivot);
        for row in col + 1..3 {
            let f = m[row][col] / m[col][col];
            let pivot_row = m[col];
            for (cell, above) in m[row].iter_mut().zip(pivot_row).skip(col) {
                *cell -= f * above;
            }
            v[row] -= f * v[col];
        }
    }
    let c = v[2] / m[2][2];
    let b = (v[1] - m[1][2] * c) / m[1][1];
    let a = (v[0] - m[0][1] * b - m[0][2] * c) / m[0][0];
    Some((a, b, c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linear_relation_is_a_straight_line() {
        let mut curve = Curve::new(10);
        for i in 0..500 {
            let x = f64::from(i) / 10.0;
            let noise = f64::from(i % 5) * 0.02 - 0.04;
            curve.add(x, 2.0 * x + 1.0 + noise);
        }
        let fit = curve.fit(0.02).unwrap_or_else(|| panic!("no fit"));
        assert!((fit.b - 2.0).abs() < 0.01, "{fit:?}");
        assert!((fit.a - 1.0).abs() < 0.05, "{fit:?}");
        assert_eq!(fit.c, 0.0);
        assert!(fit.r2 > 0.999);
        // The bins cover every sample: none lost, and the binned means follow the line.
        let binned = curve.binned();
        assert_eq!(binned.iter().map(|b| b.2).sum::<u64>(), 500);
        assert!(
            binned
                .iter()
                .all(|(x, y, _)| (y - (2.0 * x + 1.0)).abs() < 2.0 * curve.width),
            "{binned:?}"
        );
    }

    #[test]
    fn a_curved_relation_keeps_the_quadratic() {
        // A pump's flow against speed is close to a parabola here.
        let mut curve = Curve::new(10);
        for i in 0..500 {
            let x = f64::from(i) / 50.0;
            curve.add(x, 3.0 * x * x - x + 4.0);
        }
        let fit = curve.fit(0.02).unwrap_or_else(|| panic!("no fit"));
        assert!(
            (fit.c - 3.0).abs() < 1e-6 && (fit.b + 1.0).abs() < 1e-6,
            "{fit:?}"
        );
        assert!((fit.at(5.0) - 74.0).abs() < 1e-6);
        assert!(fit.r2 > 0.999_999);
    }

    #[test]
    fn too_few_or_unvarying_samples_give_no_curve() {
        let mut curve = Curve::new(4);
        curve.add(1.0, 2.0);
        curve.add(2.0, 3.0);
        assert!(curve.fit(0.02).is_none());
        let mut flat = Curve::new(4);
        for _ in 0..10 {
            flat.add(5.0, 1.0);
        }
        assert!(flat.fit(0.02).is_none());
        flat.add(f64::NAN, 1.0);
    }
}
