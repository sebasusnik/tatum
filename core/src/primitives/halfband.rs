//! Running a part of the engine at two or four times the sample rate.
//!
//! What makes harmonics -- an oscillator's edge, a `tanh`, a clip -- makes
//! them past half the sample rate too, and those fold back down as tones
//! that belong to no note. Made at a multiple of the rate they land past the
//! band that is heard, and a filter takes them out on the way back down.
//!
//! The filter is a halfband of two allpass chains (a "polyphase IIR"): one
//! chain takes the even samples, the other the odd, and their mean is a
//! lowpass at a quarter of the rate it runs at. It is as cheap as filters
//! come (a multiply a coefficient a sample), flat to under a hundredth of a
//! decibel up to 20 kHz, and it delays by a sample or two, not the dozen a
//! linear-phase FIR of the same depth would. The coefficients were found by
//! minimising the highest point of the stopband over 400 points from its
//! edge to half the rate (Nelder-Mead from 60 random starts); the test below
//! holds them to what they were designed for.

/// One halfband with `N` allpass sections a chain.
#[derive(Clone, Copy)]
pub struct Halfband<const N: usize> {
    even: [f32; N],
    odd: [f32; N],
    // Each section's last input and output, the even chain then the odd.
    x: [[f32; N]; 2],
    y: [[f32; N]; 2],
    /// The odd sample of the pair before: the odd chain runs a sample late.
    held: f32,
}

/// The first stage down from four times the rate, where what has to go is far
/// from what has to stay: -56 dB from 0.36 of its rate (63.5 kHz at 4 x 44.1).
pub const WIDE: ([f32; 1], [f32; 1]) = ([0.148_827_95], [0.601_651_8]);

/// The last stage, down to the rate itself: -70 dB from 0.28 of its rate
/// (24.7 kHz at 2 x 44.1, so nothing folds under 19.4 kHz), flat to 20 kHz.
pub const STEEP: ([f32; 3], [f32; 3]) =
    ([0.076_118_1, 0.480_368_7, 0.822_988_7], [0.263_383_13, 0.671_180_7, 0.944_298_4]);

impl<const N: usize> Halfband<N> {
    pub const fn new(coefficients: ([f32; N], [f32; N])) -> Self {
        Self { even: coefficients.0, odd: coefficients.1, x: [[0.0; N]; 2], y: [[0.0; N]; 2], held: 0.0 }
    }

    #[inline(always)]
    fn chain(&mut self, which: usize, mut v: f32) -> f32 {
        let a = if which == 0 { &self.even } else { &self.odd };
        for i in 0..N {
            let y = a[i] * (v - self.y[which][i]) + self.x[which][i];
            self.x[which][i] = v;
            self.y[which][i] = y;
            v = y;
        }
        v
    }

    /// Two samples at twice the rate in, one out.
    #[inline(always)]
    pub fn down(&mut self, first: f32, second: f32) -> f32 {
        let odd = self.held;
        self.held = second;
        0.5 * (self.chain(0, first) + self.chain(1, odd))
    }

    /// One sample in, two at twice the rate out.
    #[inline(always)]
    pub fn up(&mut self, v: f32) -> (f32, f32) {
        (self.chain(0, v), self.chain(1, v))
    }

    pub fn reset(&mut self) {
        self.x = [[0.0; N]; 2];
        self.y = [[0.0; N]; 2];
        self.held = 0.0;
    }
}

/// Four times the rate and back: `up` gives the four samples a sample
/// becomes, `down` takes four and gives the one they become.
#[derive(Clone, Copy)]
pub struct Times4 {
    up_steep: Halfband<3>,
    up_wide: Halfband<1>,
    down_wide: Halfband<1>,
    down_steep: Halfband<3>,
}

impl Default for Times4 {
    fn default() -> Self {
        Self::new()
    }
}

impl Times4 {
    pub const fn new() -> Self {
        Self {
            up_steep: Halfband::new(STEEP),
            up_wide: Halfband::new(WIDE),
            down_wide: Halfband::new(WIDE),
            down_steep: Halfband::new(STEEP),
        }
    }

    #[inline(always)]
    pub fn up(&mut self, v: f32) -> [f32; 4] {
        let (a, b) = self.up_steep.up(v);
        let (a0, a1) = self.up_wide.up(a);
        let (b0, b1) = self.up_wide.up(b);
        [a0, a1, b0, b1]
    }

    #[inline(always)]
    pub fn down(&mut self, v: [f32; 4]) -> f32 {
        let a = self.down_wide.down(v[0], v[1]);
        let b = self.down_wide.down(v[2], v[3]);
        self.down_steep.down(a, b)
    }

    pub fn reset(&mut self) {
        self.up_steep.reset();
        self.up_wide.reset();
        self.down_wide.reset();
        self.down_steep.reset();
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use super::*;
    use alloc::vec::Vec;

    /// How much of a sine at `f` (a fraction of the rate the pairs come at)
    /// is left after the halfband: its amplitude out, in dB.
    fn through<const N: usize>(c: ([f32; N], [f32; N]), f: f64) -> f64 {
        let mut h = Halfband::new(c);
        let n = 8192;
        let w = core::f64::consts::TAU * f;
        let out: Vec<f64> = (0..n)
            .map(|i| h.down(libm_sin(w * (2 * i) as f64) as f32, libm_sin(w * (2 * i + 1) as f64) as f32) as f64)
            .collect();
        // By its power: a sine does not land on its own peak every cycle.
        let power = out[n / 2..].iter().map(|v| v * v).sum::<f64>() / (n / 2) as f64;
        10.0 * (2.0 * power).max(1e-24).log10()
    }

    fn libm_sin(x: f64) -> f64 {
        x.sin()
    }

    #[test]
    fn the_halfbands_pass_the_band_and_stop_what_folds() {
        // In fractions of the rate the halfband runs at.
        for f in [0.01, 0.05, 0.1, 0.2] {
            assert!(through(STEEP, f).abs() < 0.01, "steep: {} dB at {f}", through(STEEP, f));
        }
        assert!(through(STEEP, 20000.0 / 88200.0).abs() < 0.01, "steep at 20 kHz of 88.2");
        for f in [0.28, 0.3, 0.35, 0.4, 0.45, 0.49] {
            assert!(through(STEEP, f) < -68.0, "steep: {} dB at {f}", through(STEEP, f));
        }
        for f in [0.01, 0.05, 0.11] {
            assert!(through(WIDE, f).abs() < 0.01, "wide: {} dB at {f}", through(WIDE, f));
        }
        for f in [0.36, 0.4, 0.45, 0.49] {
            assert!(through(WIDE, f) < -54.0, "wide: {} dB at {f}", through(WIDE, f));
        }
    }

    #[test]
    fn up_and_down_again_is_the_same_signal_a_little_late() {
        // A sine at 1 kHz and one at 15 kHz of 44.1 through four times the
        // rate and back: the same level, to a hundredth of a decibel.
        for hz in [1000.0f64, 15000.0] {
            let mut t = Times4::new();
            let w = core::f64::consts::TAU * hz / 44100.0;
            let out: Vec<f32> = (0..8192)
                .map(|i| {
                    let four = t.up((w * i as f64).sin() as f32);
                    t.down(four)
                })
                .collect();
            let power = out[4096..].iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / 4096.0;
            let db = 10.0 * (2.0 * power).log10();
            assert!(db.abs() < 0.02, "{hz} Hz comes back at {db} dB");
        }
    }
}
