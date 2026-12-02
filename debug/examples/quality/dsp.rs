//! The measuring tools: spectra, frequency responses, decay times. All in
//! f64, so what is read is the engine's f32 and not the meter's.

use tatum_core::SAMPLE_RATE;
use tatum_debug::fft::fft;

pub const FS: f64 = SAMPLE_RATE as f64;
pub const NYQ: f64 = FS / 2.0;

/// Decibels of an amplitude ratio, floored at -240.
pub fn db(x: f64) -> f64 {
    20.0 * x.abs().max(1e-12).log10()
}

pub fn rms(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / x.len() as f64).sqrt()
}

pub fn peak(x: &[f32]) -> f64 {
    x.iter().fold(0.0f64, |m, &v| m.max((v as f64).abs()))
}

pub fn mean(x: &[f32]) -> f64 {
    x.iter().map(|&v| v as f64).sum::<f64>() / x.len().max(1) as f64
}

/// Largest jump between two samples next to each other.
pub fn max_step(x: &[f32]) -> f64 {
    x.windows(2).fold(0.0f64, |m, w| m.max((w[1] as f64 - w[0] as f64).abs()))
}

/// Largest second difference: a click on a smooth wave stands out of it.
pub fn max_bend(x: &[f32]) -> f64 {
    x.windows(3).fold(0.0f64, |m, w| m.max((w[2] as f64 - 2.0 * w[1] as f64 + w[0] as f64).abs()))
}

pub fn correlation(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len().min(b.len());
    let (ma, mb) = (mean(&a[..n]), mean(&b[..n]));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let (x, y) = (a[i] as f64 - ma, b[i] as f64 - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    if aa == 0.0 || bb == 0.0 {
        return 1.0;
    }
    ab / (aa * bb).sqrt()
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-18 * sum {
        term *= (x / (2.0 * k)) * (x / (2.0 * k));
        sum += term;
        k += 1.0;
    }
    sum
}

/// Kaiser window, beta 20: side lobes under -150 dB, so a line 100 dB under
/// its neighbour is read and not the neighbour's skirt. The main lobe is 6.5
/// bins either side; `LOBE` is the room left around a line.
pub const LOBE: usize = 10;
fn kaiser(n: usize) -> Vec<f64> {
    let beta = 20.0;
    let d = bessel_i0(beta);
    (0..n)
        .map(|i| {
            let r = 2.0 * i as f64 / (n - 1) as f64 - 1.0;
            bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / d
        })
        .collect()
}

/// A magnitude spectrum in which a sine of amplitude 1 reads 1 at its peak.
pub struct Spectrum {
    pub mag: Vec<f64>,
    pub n: usize,
}

impl Spectrum {
    /// Of the end of `buf`: the largest power of two that fits, at most 2^16.
    pub fn of(buf: &[f32]) -> Spectrum {
        let n = (1usize << (usize::BITS - 1 - buf.len().leading_zeros())).min(1 << 16);
        let x = &buf[buf.len() - n..];
        let w = kaiser(n);
        let norm = 2.0 / w.iter().sum::<f64>();
        let mut re: Vec<f64> = x.iter().zip(&w).map(|(&v, &w)| v as f64 * w).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let mag = (0..n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt() * norm).collect();
        Spectrum { mag, n }
    }

    pub fn hz(&self, bin: usize) -> f64 {
        bin as f64 * FS / self.n as f64
    }

    pub fn bin(&self, hz: f64) -> usize {
        ((hz * self.n as f64 / FS).round().max(0.0) as usize).min(self.mag.len() - 1)
    }

    /// The strongest line between two frequencies: (amplitude, Hz), the
    /// frequency read between the bins.
    pub fn max_in(&self, lo: f64, hi: f64) -> (f64, f64) {
        let (a, b) = (self.bin(lo), self.bin(hi));
        let mut best = a;
        for k in a..=b {
            if self.mag[k] > self.mag[best] {
                best = k;
            }
        }
        let mut hz = self.hz(best);
        if best > 0 && best + 1 < self.mag.len() && self.mag[best] > 0.0 {
            // A parabola through the log of the three bins around the top.
            let (l, c, r) =
                (self.mag[best - 1].max(1e-300).ln(), self.mag[best].ln(), self.mag[best + 1].max(1e-300).ln());
            let den = l - 2.0 * c + r;
            if den != 0.0 {
                hz += 0.5 * (l - r) / den * FS / self.n as f64;
            }
        }
        (self.mag[best], hz)
    }

    /// Amplitude of the line at `hz`, looked for within the window's lobe.
    pub fn at(&self, hz: f64) -> f64 {
        let w = LOBE as f64 * FS / self.n as f64;
        self.max_in(hz - w, hz + w).0
    }
}

/// What a periodic wave carries that is not a harmonic of it.
pub struct Partials {
    /// The fundamental as found, Hz, and its amplitude.
    pub f0: f64,
    pub fund: f64,
    /// The strongest line that is no harmonic, in dB against the
    /// fundamental, and where it is.
    pub stray_dbc: f64,
    pub stray_hz: f64,
    /// The same, among the lines under the fundamental only: those nothing
    /// masks.
    pub stray_below_dbc: f64,
    /// And among those under 10 kHz (or 60% of Nyquist), where the ear is
    /// keenest: a line folded to 21 kHz is not heard, one at 3 kHz is.
    pub stray_heard_dbc: f64,
    /// Every harmonic but the first, summed, against the first.
    pub thd_db: f64,
    pub spectrum: Spectrum,
}

/// Split the spectrum of a wave whose fundamental is near `f0` into its
/// harmonics and everything else. `spread` widens the room left around each
/// harmonic by that share of its frequency, for a pitch that drifts.
pub fn partials(buf: &[f32], f0: f64, spread: f64) -> Partials {
    let s = Spectrum::of(buf);
    let bw = FS / s.n as f64;
    // The fundamental from the top down: each harmonic found places the next
    // more closely than the one before it could.
    let mut f = f0;
    let mut n = 1.0;
    while n * f < 0.9 * NYQ {
        let w = (LOBE as f64 * bw).max(spread * n * f);
        let (m, hz) = s.max_in(n * f - w, n * f + w);
        if m > 1e-4 {
            f = hz / n;
        }
        n *= 3.0;
    }
    let fund = s.at(f);
    let mut is_harmonic = vec![false; s.mag.len()];
    let mut harm_power = 0.0;
    let mut k = 0.0;
    while k * f < NYQ + LOBE as f64 * bw {
        let w = (LOBE as f64 * bw).max(spread * k * f) + 0.02 * k * bw;
        let (a, b) = (s.bin((k * f - w).max(0.0)), s.bin((k * f + w).min(NYQ)));
        if k >= 2.0 {
            let top = s.mag[a..=b].iter().cloned().fold(0.0, f64::max);
            harm_power += top * top;
        }
        for h in is_harmonic[a..=b].iter_mut() {
            *h = true;
        }
        k += 1.0;
    }
    let (mut stray, mut stray_bin, mut below, mut heard) = (0.0f64, 0usize, 0.0f64, 0.0f64);
    let heard_top = 10000f64.min(0.6 * NYQ);
    for bin in s.bin(20.0)..s.mag.len() {
        if is_harmonic[bin] {
            continue;
        }
        if s.mag[bin] > stray {
            stray = s.mag[bin];
            stray_bin = bin;
        }
        if s.hz(bin) < f && s.mag[bin] > below {
            below = s.mag[bin];
        }
        if s.hz(bin) < heard_top && s.mag[bin] > heard {
            heard = s.mag[bin];
        }
    }
    Partials {
        f0: f,
        fund,
        stray_dbc: db(stray / fund),
        stray_hz: s.hz(stray_bin),
        stray_below_dbc: db(below / fund),
        stray_heard_dbc: db(heard / fund),
        thd_db: db(harm_power.sqrt() / fund),
        spectrum: s,
    }
}

/// The response of a linear block at `hz`, from its impulse response.
pub fn response(ir: &[f32], hz: f64) -> f64 {
    let w = std::f64::consts::TAU * hz / FS;
    let (c, s) = (w.cos(), w.sin());
    // Clenshaw-free and plain: a rotating phasor, renormalised by nothing,
    // good for the few thousand samples an impulse response runs.
    let (mut pr, mut pi) = (1.0f64, 0.0f64);
    let (mut re, mut im) = (0.0, 0.0);
    for &x in ir {
        re += x as f64 * pr;
        im -= x as f64 * pi;
        let npr = pr * c - pi * s;
        pi = pr * s + pi * c;
        pr = npr;
    }
    (re * re + im * im).sqrt()
}

/// A log-spaced grid of `n` frequencies.
pub fn log_grid(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    (0..n).map(|i| lo * (hi / lo).powf(i as f64 / (n - 1) as f64)).collect()
}

/// Where `f` first crosses `target` between `lo` and `hi`, going whichever
/// way: scanned on a log grid, then bisected.
pub fn crossing(f: &dyn Fn(f64) -> f64, lo: f64, hi: f64, target: f64) -> Option<f64> {
    let grid = log_grid(lo, hi, 600);
    let mut prev = f(grid[0]) - target;
    for w in grid.windows(2) {
        let cur = f(w[1]) - target;
        if prev == 0.0 {
            return Some(w[0]);
        }
        if prev.signum() != cur.signum() {
            let (mut a, mut b, mut fa) = (w[0], w[1], prev);
            for _ in 0..40 {
                let m = (a * b).sqrt();
                let fm = f(m) - target;
                if fm.signum() == fa.signum() {
                    a = m;
                    fa = fm;
                } else {
                    b = m;
                }
            }
            return Some((a * b).sqrt());
        }
        prev = cur;
    }
    None
}

/// The frequency where `f` is highest between `lo` and `hi`, and its value.
pub fn top(f: &dyn Fn(f64) -> f64, lo: f64, hi: f64) -> (f64, f64) {
    let grid = log_grid(lo, hi, 1200);
    let mut best = (grid[0], f(grid[0]));
    for &hz in &grid {
        let v = f(hz);
        if v > best.1 {
            best = (hz, v);
        }
    }
    // Refine around it.
    let (mut a, mut b) = (best.0 / 1.01, best.0 * 1.01);
    for _ in 0..30 {
        let (m1, m2) = (a + (b - a) / 3.0, b - (b - a) / 3.0);
        if f(m1) < f(m2) {
            a = m1;
        } else {
            b = m2;
        }
    }
    let hz = 0.5 * (a + b);
    (hz, f(hz))
}

pub fn cents(ratio: f64) -> f64 {
    1200.0 * ratio.max(1e-12).log2()
}

/// A band of the signal an octave wide around `hz`: a two-pole bandpass run
/// twice, in f64.
pub fn octave_band(x: &[f32], hz: f64) -> Vec<f64> {
    let w0 = std::f64::consts::TAU * hz / FS;
    let alpha = w0.sin() / (2.0 * std::f64::consts::SQRT_2);
    let a0 = 1.0 + alpha;
    let (b0, b2, a1, a2) = (alpha / a0, -alpha / a0, -2.0 * w0.cos() / a0, (1.0 - alpha) / a0);
    let mut y: Vec<f64> = x.iter().map(|&v| v as f64).collect();
    for _ in 0..2 {
        let (mut z1, mut z2) = (0.0, 0.0);
        for v in y.iter_mut() {
            let out = b0 * *v + z1;
            z1 = -a1 * out + z2;
            z2 = b2 * *v - a2 * out;
            *v = out;
        }
    }
    y
}

/// Seconds to fall 60 dB, from the slope of the energy left (Schroeder's
/// integral) between 5 and 25 dB down. `None` when what was rendered does not
/// fall that far.
pub fn t60(x: &[f64]) -> Option<f64> {
    let mut left = vec![0.0f64; x.len()];
    let mut acc = 0.0;
    for i in (0..x.len()).rev() {
        acc += x[i] * x[i];
        left[i] = acc;
    }
    if acc <= 0.0 {
        return None;
    }
    let at = |down: f64| left.iter().position(|&e| 10.0 * (e / acc).log10() <= -down);
    let (a, b) = (at(5.0)?, at(25.0)?);
    // The last tenth of the render holds the integral's own end, not a decay.
    if b <= a || b > x.len() * 9 / 10 {
        return None;
    }
    Some((b - a) as f64 / FS * 3.0)
}

/// How dense the echoes are around sample `at`: the share of samples in a
/// 20 ms window that stand more than one deviation out, against what noise
/// would show (Abel and Huang). 1 is as dense as noise; a few separate
/// echoes read near 0.
pub fn echo_density(x: &[f32], at: usize) -> f64 {
    let half = (0.010 * FS) as usize;
    let (a, b) = (at.saturating_sub(half), (at + half).min(x.len()));
    let w = &x[a..b];
    let sd = rms(w);
    if sd == 0.0 {
        return 0.0;
    }
    let out = w.iter().filter(|&&v| (v as f64).abs() > sd).count() as f64 / w.len() as f64;
    out / 0.3173
}

/// The highest the wave gets between its samples too, by a windowed sinc 16
/// times finer.
pub fn true_peak(x: &[f32]) -> f64 {
    const HALF: isize = 32;
    let mut top = 0.0f64;
    for i in HALF as usize..x.len() - HALF as usize {
        for sub in 0..16 {
            let frac = sub as f64 / 16.0;
            let mut y = 0.0;
            for k in -HALF + 1..=HALF {
                let t = k as f64 - frac;
                let sinc = if t == 0.0 { 1.0 } else { (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t) };
                let win = 0.5 + 0.5 * (std::f64::consts::PI * t / HALF as f64).cos();
                y += x[(i as isize + k) as usize] as f64 * sinc * win;
            }
            top = top.max(y.abs());
        }
    }
    top
}

/// A sine in f64, as f32 samples.
pub fn sine(hz: f64, amp: f64, n: usize) -> Vec<f32> {
    (0..n).map(|i| (amp * (std::f64::consts::TAU * hz * i as f64 / FS).sin()) as f32).collect()
}

/// White noise in -1..1 that is the same on every run.
pub fn noise(n: usize, seed: u64) -> Vec<f32> {
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            ((s >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) as f32
        })
        .collect()
}
