//! One-frequency and full transforms over evenly sampled values. Pure arithmetic.
use std::f64::consts::PI;

/// One-frequency transform (Goertzel) accumulated a sample at a time.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Follow {
    /// The followed frequency, hertz.
    pub hz: f64,
    s1: f64,
    s2: f64,
    energy: f64,
    samples: u32,
    /// Share of the signal's power at the frequency in the last full block, 0 to 1.
    pub share: f64,
}

impl Follow {
    /// Follow `hz`; no share until a block completes.
    pub fn new(hz: f64) -> Self {
        Self {
            hz,
            share: f64::NAN,
            ..Self::default()
        }
    }

    /// Add one sample taken at `rate` hertz; a block of `block` samples yields a share. A
    /// frequency the rate cannot carry yields none.
    pub fn push(&mut self, sample: f64, rate: f64, block: u32) {
        if !(rate.is_finite() && rate > 0.0 && self.hz < rate / 2.0) {
            *self = Self::new(self.hz);
            return;
        }
        let coefficient = 2.0 * (2.0 * PI * self.hz / rate).cos();
        let s = sample + coefficient * self.s1 - self.s2;
        self.s2 = self.s1;
        self.s1 = s;
        self.energy += sample * sample;
        self.samples += 1;
        if self.samples >= block {
            let power = self.s1 * self.s1 + self.s2 * self.s2 - coefficient * self.s1 * self.s2;
            let total = f64::from(self.samples) * self.energy;
            self.share = if total > 0.0 {
                (2.0 * power / total).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (self.s1, self.s2, self.energy, self.samples) = (0.0, 0.0, 0.0, 0);
        }
    }
}

/// In-place radix-2 transform; `re` and `im` have the same power-of-two length.
pub fn transform(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    if n < 2 || !n.is_power_of_two() || im.len() != n {
        return;
    }
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * PI / len as f64;
        let (step_re, step_im) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(len) {
            let (mut w_re, mut w_im) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (t_re, t_im) = (re[b] * w_re - im[b] * w_im, re[b] * w_im + im[b] * w_re);
                (re[b], im[b]) = (re[a] - t_re, im[a] - t_im);
                (re[a], im[a]) = (re[a] + t_re, im[a] + t_im);
                (w_re, w_im) = (
                    w_re * step_re - w_im * step_im,
                    w_re * step_im + w_im * step_re,
                );
            }
        }
        len <<= 1;
    }
}

/// The strongest frequency of a window sampled at `rate` hertz and its share of the power.
/// `re` holds the samples and is overwritten; `im` is scratch of the same length.
pub fn strongest(re: &mut [f64], im: &mut [f64], rate: f64) -> Option<(f64, f64)> {
    let n = re.len();
    if n < 4 || !n.is_power_of_two() || !(rate.is_finite() && rate > 0.0) {
        return None;
    }
    let mean = re.iter().sum::<f64>() / n as f64;
    let mut energy = 0.0;
    for (r, i) in re.iter_mut().zip(im.iter_mut()) {
        *r -= mean;
        *i = 0.0;
        energy += *r * *r;
    }
    if energy <= 0.0 {
        return None;
    }
    transform(re, im);
    let (bin, power) = (1..n / 2)
        .map(|k| (k, re[k] * re[k] + im[k] * im[k]))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    Some((
        bin as f64 * rate / n as f64,
        (2.0 * power / (n as f64 * energy)).clamp(0.0, 1.0),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(hz: f64, rate: f64, n: usize) -> Vec<f64> {
        (0..n)
            .map(|i| 3.0 * (2.0 * PI * hz * i as f64 / rate).sin())
            .collect()
    }

    #[test]
    fn following_the_right_frequency_takes_the_power_and_another_takes_none() {
        let (mut hit, mut miss) = (Follow::new(50.0), Follow::new(120.0));
        for sample in wave(50.0, 1000.0, 200) {
            hit.push(sample, 1000.0, 200);
            miss.push(sample, 1000.0, 200);
        }
        assert!(hit.share > 0.99, "{}", hit.share);
        assert!(miss.share < 0.01, "{}", miss.share);
    }

    #[test]
    fn a_frequency_the_sample_rate_cannot_carry_gives_no_share() {
        let mut follow = Follow::new(50.0);
        for sample in wave(50.0, 60.0, 400) {
            follow.push(sample, 60.0, 100);
        }
        assert!(follow.share.is_nan());
    }

    #[test]
    fn the_sweep_finds_the_strongest_frequency() {
        let mut re = wave(125.0, 1000.0, 256);
        let mut im = vec![0.0; 256];
        let (hz, share) = strongest(&mut re, &mut im, 1000.0).unwrap();
        assert!((hz - 125.0).abs() < 1.0, "{hz}");
        assert!(share > 0.99, "{share}");
    }

    #[test]
    fn a_flat_or_odd_sized_window_gives_no_answer() {
        assert!(strongest(&mut [1.0; 64], &mut [0.0; 64], 10.0).is_none());
        assert!(strongest(&mut [1.0, 2.0, 3.0], &mut [0.0; 3], 10.0).is_none());
        assert!(strongest(&mut wave(1.0, 10.0, 64), &mut [0.0; 64], f64::NAN).is_none());
    }
}
