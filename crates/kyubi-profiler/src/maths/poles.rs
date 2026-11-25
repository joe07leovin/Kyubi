//! Row 4, AR poles: a least-squares autoregressive fit over a window of evenly spaced readings
//! of a declared tag; the dominant pole's radius says how close the signal is to sustained or
//! growing oscillation (on or past the unit circle), its angle and the sample time give the
//! natural frequency and the damping ratio.
//!
//! Least squares (the covariance method) is used on purpose: Burg and Yule-Walker always return
//! poles inside the unit circle, so they cannot show a loop going unstable.
use std::f64::consts::TAU;

/// Row 4's numbers, from `[poles]` in config/maths.toml.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoleSettings {
    /// AR order: poles fitted per window.
    pub order: usize,
    /// Readings in one window; windows follow one another without overlap.
    pub window: usize,
    /// Tags declared for a fit at most; more are counted, not followed.
    pub max_tags: usize,
    /// A dominant pole at least this far from the origin is near the unit circle.
    pub near_radius: f64,
    /// A window whose longest (or shortest) interval is this many times the mean (or a
    /// fraction of it) is not evenly sampled and not fitted.
    pub max_interval_ratio: f64,
    /// Iterations at most when finding the roots of the AR polynomial.
    pub root_iterations: usize,
    /// A window whose two halves' means differ by this many standard deviations of the window
    /// moved its level (a step or a ramp): not stationary, not fitted.
    pub level_shift: f64,
}

impl PoleSettings {
    /// Refuse numbers the fit cannot work with.
    ///
    /// # Errors
    /// The setting that is out of range, in words.
    pub fn check(&self) -> Result<(), String> {
        let limits = super::fit_limits()?;
        if self.order == 0 || self.order > limits.max_order {
            return Err(format!("poles.order is 1 to {}", limits.max_order));
        }
        if self.window / self.order < limits.min_readings_per_pole
            || self.window > limits.max_window
        {
            return Err(format!(
                "poles.window needs {} readings per pole and is at most {}",
                limits.min_readings_per_pole, limits.max_window
            ));
        }
        if !(self.near_radius > 0.0 && self.near_radius < 1.0) {
            return Err("poles.near_radius is between 0 and 1".into());
        }
        if !(self.max_interval_ratio.is_finite() && self.max_interval_ratio > 1.0) {
            return Err("poles.max_interval_ratio is more than 1".into());
        }
        if self.root_iterations == 0 || self.root_iterations > limits.max_root_iterations {
            return Err(format!(
                "poles.root_iterations is 1 to {}",
                limits.max_root_iterations
            ));
        }
        if !(self.level_shift.is_finite() && self.level_shift > 0.0) {
            return Err("poles.level_shift is more than 0".into());
        }
        Ok(())
    }
}

/// Where the dominant pole is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoleState {
    /// Inside, short of `near_radius`.
    Inside,
    /// At or past `near_radius`: little damping, oscillation is near.
    Near,
    /// On or past the unit circle: sustained or growing oscillation, or a runaway.
    Outside,
}

impl PoleState {
    /// The byte it is sealed as.
    pub fn code(self) -> u8 {
        match self {
            Self::Inside => 0,
            Self::Near => 1,
            Self::Outside => 2,
        }
    }
    /// From the sealed byte; an unknown byte reads as outside (the cautious reading).
    pub fn from_code(code: u8) -> Self {
        match code {
            0 => Self::Inside,
            1 => Self::Near,
            _ => Self::Outside,
        }
    }
}

/// One window's fit.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    /// Every pole, as (radius, angle in radians), largest radius first.
    pub poles: Vec<(f64, f64)>,
    /// The dominant pole's radius.
    pub radius: f64,
    /// Its damping ratio (1 or more: no oscillation; 0: sustained; below 0: growing).
    pub damping: f64,
    /// Its natural frequency, hertz.
    pub natural_hz: f64,
    /// Where it is.
    pub state: PoleState,
}

/// Why a window was not fitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotFitted {
    /// Every reading the same (or nearly): nothing to fit.
    Flat,
    /// Readings not evenly spaced in time.
    Uneven,
    /// The level moved inside the window (a step or a ramp): not stationary.
    Changed,
    /// A reading of bad quality or one that is not a number fell in the window.
    Broken,
    /// The equations had no single answer.
    Singular,
}

impl NotFitted {
    /// In words.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Flat => "the readings do not move",
            Self::Uneven => "the readings are not evenly spaced in time",
            Self::Changed => "the level moved inside the window",
            Self::Broken => "a bad or non-numeric reading fell inside the window",
            Self::Singular => "the fit has no single answer",
        }
    }
}

/// A full window handed back for its verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// First record.
    pub from_seq: u64,
    /// Last record.
    pub to_seq: u64,
    /// Time of the first reading.
    pub from_ms: i64,
    /// Time of the last reading.
    pub to_ms: i64,
    /// Readings.
    pub readings: u32,
    /// The fit, or why there is none.
    pub fit: Result<Fit, NotFitted>,
    /// The state of the window before (inside when there was none).
    pub before: PoleState,
}

/// One declared tag's window being filled.
#[derive(Debug, Clone)]
pub struct Ring {
    values: Vec<f64>,
    from_seq: u64,
    to_seq: u64,
    from_ms: i64,
    last_ms: i64,
    min_step: i64,
    max_step: i64,
    broken: Option<NotFitted>,
    last_state: PoleState,
    last: Option<Result<Fit, NotFitted>>,
}

impl Ring {
    /// An empty window for `settings.window` readings.
    pub fn new(settings: &PoleSettings) -> Self {
        Self {
            values: Vec::with_capacity(settings.window),
            from_seq: 0,
            to_seq: 0,
            from_ms: 0,
            last_ms: 0,
            min_step: i64::MAX,
            max_step: 0,
            broken: None,
            last_state: PoleState::Inside,
            last: None,
        }
    }

    /// Bytes this window holds.
    pub fn bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.values.capacity() * std::mem::size_of::<f64>()
    }

    /// The last window's fit (or why there was none), for the Look.
    pub fn last(&self) -> Option<&Result<Fit, NotFitted>> {
        self.last.as_ref()
    }

    /// Readings in the window being filled.
    pub fn filled(&self) -> usize {
        self.values.len()
    }

    /// The window cannot be fitted (a bad reading fell in it): it is still filled, so the
    /// window it names is the one that was read, then reported as not fitted.
    pub fn spoil(&mut self, why: NotFitted) {
        self.broken.get_or_insert(why);
    }

    /// Take one reading; a full window comes back with its fit.
    pub fn push(
        &mut self,
        settings: &PoleSettings,
        seq: u64,
        at_ms: i64,
        value: f64,
    ) -> Option<Window> {
        if !value.is_finite() {
            self.spoil(NotFitted::Broken);
            return None;
        }
        if self.values.is_empty() {
            (self.from_seq, self.from_ms) = (seq, at_ms);
        } else {
            let step = at_ms.saturating_sub(self.last_ms);
            self.min_step = self.min_step.min(step);
            self.max_step = self.max_step.max(step);
        }
        (self.to_seq, self.last_ms) = (seq, at_ms);
        self.values.push(value);
        if self.values.len() < settings.window {
            return None;
        }
        let fit = match self.broken.take() {
            Some(why) => Err(why),
            None => self.fit(settings),
        };
        let window = Window {
            from_seq: self.from_seq,
            to_seq: self.to_seq,
            from_ms: self.from_ms,
            to_ms: self.last_ms,
            readings: u32::try_from(self.values.len()).unwrap_or(u32::MAX),
            fit: fit.clone(),
            before: self.last_state,
        };
        if let Ok(fit) = &fit {
            self.last_state = fit.state;
        }
        self.last = Some(fit);
        self.values.clear();
        (self.min_step, self.max_step) = (i64::MAX, 0);
        Some(window)
    }

    fn fit(&self, settings: &PoleSettings) -> Result<Fit, NotFitted> {
        let n = self.values.len();
        let span = self.last_ms.saturating_sub(self.from_ms);
        if span <= 0 {
            return Err(NotFitted::Uneven);
        }
        let mean_step = span as f64 / (n - 1) as f64;
        let ratio = settings.max_interval_ratio;
        if self.max_step as f64 > ratio * mean_step || (self.min_step as f64) * ratio < mean_step {
            return Err(NotFitted::Uneven);
        }
        let coefficients = ar_least_squares(&self.values, settings.order, settings.level_shift)?;
        let mut poles = roots(&coefficients, settings.root_iterations);
        poles.sort_by(|a, b| b.abs().total_cmp(&a.abs()));
        let dominant = poles.first().copied().ok_or(NotFitted::Singular)?;
        let radius = dominant.abs();
        if !radius.is_finite() {
            return Err(NotFitted::Singular);
        }
        // s = ln(z) / dt: the continuous-time pole the sampled one stands for.
        let dt = mean_step / 1000.0;
        let (sr, si) = (radius.ln() / dt, dominant.arg().abs() / dt);
        let wn = sr.hypot(si);
        let damping = if wn > 0.0 { -sr / wn } else { 1.0 };
        let state = if radius >= 1.0 {
            PoleState::Outside
        } else if radius >= settings.near_radius {
            PoleState::Near
        } else {
            PoleState::Inside
        };
        Ok(Fit {
            poles: poles.iter().map(|p| (p.abs(), p.arg())).collect(),
            radius,
            damping,
            natural_hz: wn / TAU,
            state,
        })
    }
}

/// AR coefficients `a` of x[t] = a1 x[t-1] + ... + ap x[t-p], mean removed, by least squares.
fn ar_least_squares(values: &[f64], order: usize, level_shift: f64) -> Result<Vec<f64>, NotFitted> {
    let n = values.len();
    let mean = values.iter().sum::<f64>() / n as f64;
    let x: Vec<f64> = values.iter().map(|v| v - mean).collect();
    let energy: f64 = x.iter().map(|v| v * v).sum();
    let scale = mean.abs().max(1.0);
    if !(energy.is_finite() && energy / n as f64 > (scale * f64::EPSILON).powi(2) * 1e6) {
        return Err(NotFitted::Flat);
    }
    // Stationary enough: the halves' means within `level_shift` deviations of each other.
    let half = n / 2;
    let first = x[..half].iter().sum::<f64>() / half as f64;
    let second = x[half..].iter().sum::<f64>() / (n - half) as f64;
    if (first - second).abs() > level_shift * (energy / n as f64).sqrt() {
        return Err(NotFitted::Changed);
    }
    // Normal equations R a = r, R[i][j] = sum x[t-1-i] x[t-1-j], r[i] = sum x[t] x[t-1-i].
    let mut m = vec![vec![0.0; order + 1]; order];
    for t in order..n {
        for i in 0..order {
            let xi = x[t - 1 - i];
            for j in 0..order {
                m[i][j] += xi * x[t - 1 - j];
            }
            m[i][order] += x[t] * xi;
        }
    }
    solve(m)
}

/// Gaussian elimination with partial pivoting on an augmented matrix.
fn solve(mut m: Vec<Vec<f64>>) -> Result<Vec<f64>, NotFitted> {
    let p = m.len();
    let size = (0..p).map(|i| m[i][i].abs()).fold(0.0, f64::max);
    if size <= 0.0 {
        return Err(NotFitted::Singular);
    }
    for col in 0..p {
        let pivot = (col..p)
            .max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))
            .unwrap_or(col);
        if m[pivot][col].abs() <= size * 1e-12 {
            return Err(NotFitted::Singular);
        }
        m.swap(col, pivot);
        let (top, rest) = m.split_at_mut(col + 1);
        let pivot_row = &top[col];
        for row in rest.iter_mut() {
            let factor = row[col] / pivot_row[col];
            for (cell, above) in row[col..].iter_mut().zip(&pivot_row[col..]) {
                *cell -= factor * above;
            }
        }
    }
    let mut a = vec![0.0; p];
    for row in (0..p).rev() {
        let tail: f64 = (row + 1..p).map(|k| m[row][k] * a[k]).sum();
        a[row] = (m[row][p] - tail) / m[row][row];
    }
    if a.iter().all(|v| v.is_finite()) {
        Ok(a)
    } else {
        Err(NotFitted::Singular)
    }
}

/// A complex number, only as far as the root finder needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Complex {
    /// Real part.
    pub re: f64,
    /// Imaginary part.
    pub im: f64,
}

impl Complex {
    fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
    fn add(self, o: Self) -> Self {
        Self::new(self.re + o.re, self.im + o.im)
    }
    fn sub(self, o: Self) -> Self {
        Self::new(self.re - o.re, self.im - o.im)
    }
    fn mul(self, o: Self) -> Self {
        Self::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
    fn div(self, o: Self) -> Self {
        let d = o.re * o.re + o.im * o.im;
        Self::new(
            (self.re * o.re + self.im * o.im) / d,
            (self.im * o.re - self.re * o.im) / d,
        )
    }
    /// Distance from the origin.
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
    /// Angle, radians.
    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }
}

/// Roots of z^p - a1 z^(p-1) - ... - ap (Durand-Kerner, at most `iterations` rounds).
fn roots(a: &[f64], iterations: usize) -> Vec<Complex> {
    let p = a.len();
    // Monic coefficients, highest power first.
    let c: Vec<f64> = std::iter::once(1.0).chain(a.iter().map(|v| -v)).collect();
    let eval = |z: Complex| {
        c.iter().fold(Complex::new(0.0, 0.0), |acc, &k| {
            acc.mul(z).add(Complex::new(k, 0.0))
        })
    };
    let bound = 1.0 + a.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    let seed = Complex::new(0.4, 0.9);
    let mut z: Vec<Complex> = (0..p)
        .scan(Complex::new(bound.min(2.0) / 2.0, 0.0), |acc, _| {
            *acc = acc.mul(seed);
            Some(*acc)
        })
        .collect();
    for _ in 0..iterations {
        let mut moved = 0.0_f64;
        for i in 0..p {
            let denominator = (0..p)
                .filter(|&j| j != i)
                .fold(Complex::new(1.0, 0.0), |acc, j| acc.mul(z[i].sub(z[j])));
            if denominator.abs() == 0.0 {
                continue;
            }
            let step = eval(z[i]).div(denominator);
            z[i] = z[i].sub(step);
            moved = moved.max(step.abs());
        }
        if moved <= f64::EPSILON * bound {
            break;
        }
    }
    z
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn roots_of_a_known_quadratic() {
        // z^2 - 1.2 z + 0.81: radius 0.9, angle acos(0.6/0.9).
        let r = roots(&[1.2, -0.81], 200);
        for z in r {
            assert!((z.abs() - 0.9).abs() < 1e-9, "{z:?}");
            assert!((z.arg().abs() - (0.6_f64 / 0.9).acos()).abs() < 1e-9);
        }
    }

    #[test]
    fn singular_equations_are_refused() {
        assert_eq!(
            solve(vec![vec![1.0, 2.0, 3.0], vec![2.0, 4.0, 6.0]]),
            Err(NotFitted::Singular)
        );
    }
}
