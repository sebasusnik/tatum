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

use crate::math;

/// One halfband with `N` allpass sections a chain: its state, a number a
/// section. The coefficients are handed in with each call ([`WIDE`],
/// [`STEEP`]), so that a node which holds several of these holds only what
/// moves.
#[derive(Clone, Copy)]
pub struct Halfband<const N: usize> {
    // Each section's state, the even chain then the odd.
    s: [[f32; N]; 2],
    /// The odd sample of the pair before: the odd chain runs a sample late.
    held: f32,
}

/// The coefficients of a halfband: the even chain's, then the odd chain's.
pub type Coefficients<const N: usize> = ([f32; N], [f32; N]);

/// The first stage down from four times the rate, where what has to go is far
/// from what has to stay: -56 dB from 0.36 of its rate (63.5 kHz at 4 x 44.1).
pub const WIDE: Coefficients<1> = ([0.148_827_95], [0.601_651_8]);

/// The last stage, down to the rate itself: -70 dB from 0.28 of its rate
/// (24.7 kHz at 2 x 44.1, so nothing folds under 19.4 kHz), flat to 20 kHz.
pub const STEEP: Coefficients<3> = ([0.076_118_1, 0.480_368_7, 0.822_988_7], [0.263_383_13, 0.671_180_7, 0.944_298_4]);

impl<const N: usize> Default for Halfband<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Halfband<N> {
    pub const fn new() -> Self {
        Self { s: [[0.0; N]; 2], held: 0.0 }
    }

    /// One chain: `N` allpasses `(a + z^-1) / (1 + a z^-1)` in a row, each
    /// in the form that keeps one number.
    #[inline(always)]
    fn chain(s: &mut [f32; N], a: &[f32; N], mut v: f32) -> f32 {
        for i in 0..N {
            let y = a[i] * v + s[i];
            // Flushed: in the gaps between hits it would sit on denormals,
            // and what is run at four times the rate pays for them four times.
            s[i] = math::flush(v - a[i] * y);
            v = y;
        }
        v
    }

    /// Two samples at twice the rate in, one out.
    #[inline(always)]
    pub fn down(&mut self, c: &Coefficients<N>, first: f32, second: f32) -> f32 {
        let odd = self.held;
        self.held = second;
        0.5 * (Self::chain(&mut self.s[0], &c.0, first) + Self::chain(&mut self.s[1], &c.1, odd))
    }

    /// One sample in, two at twice the rate out.
    #[inline(always)]
    pub fn up(&mut self, c: &Coefficients<N>, v: f32) -> (f32, f32) {
        (Self::chain(&mut self.s[0], &c.0, v), Self::chain(&mut self.s[1], &c.1, v))
    }

    pub fn reset(&mut self) {
        self.s = [[0.0; N]; 2];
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
            up_steep: Halfband::new(),
            up_wide: Halfband::new(),
            down_wide: Halfband::new(),
            down_steep: Halfband::new(),
        }
    }

    #[inline(always)]
    pub fn up(&mut self, v: f32) -> [f32; 4] {
        let (a, b) = self.up_steep.up(&STEEP, v);
        let (a0, a1) = self.up_wide.up(&WIDE, a);
        let (b0, b1) = self.up_wide.up(&WIDE, b);
        [a0, a1, b0, b1]
    }

    #[inline(always)]
    pub fn down(&mut self, v: [f32; 4]) -> f32 {
        let a = self.down_wide.down(&WIDE, v[0], v[1]);
        let b = self.down_wide.down(&WIDE, v[2], v[3]);
        self.down_steep.down(&STEEP, a, b)
    }

    pub fn reset(&mut self) {
        self.up_steep.reset();
        self.up_wide.reset();
        self.down_wide.reset();
        self.down_steep.reset();
    }
}

/// One channel of something that bends the wave (a `tanh`, a clip), run at
/// four times the rate so that what it makes past half the sample rate is
/// filtered off and not folded.
///
/// The way up and down again is a few samples long, and not the same few
/// at every frequency, so the sound that went in cannot be mixed with what
/// comes out as it is: the two would comb. [`dry`](Self::dry) is the sound
/// that went in brought down the same way with nothing done to it, in step
/// with what comes out at every frequency; a chain blends with that.
#[derive(Clone, Copy)]
pub struct Shaped {
    over: Times4,
    /// The last four samples that went into the shaper, for `dry`, and the
    /// one before them.
    four: [f32; 4],
    before: f32,
    dry_wide: Halfband<1>,
    dry_steep: Halfband<3>,
}

impl Default for Shaped {
    fn default() -> Self {
        Self::new()
    }
}

impl Shaped {
    pub const fn new() -> Self {
        Self { over: Times4::new(), four: [0.0; 4], before: 0.0, dry_wide: Halfband::new(), dry_steep: Halfband::new() }
    }

    /// One sample through `shape`, which is called four times.
    #[inline(always)]
    pub fn run(&mut self, v: f32, mut shape: impl FnMut(f32) -> f32) -> f32 {
        self.before = self.four[3];
        self.four = self.over.up(v);
        let mut out = self.four;
        for o in out.iter_mut() {
            *o = shape(*o);
        }
        self.over.down(out)
    }

    /// The sample `run` was last given, as late as what `run` returned.
    #[inline(always)]
    pub fn dry(&mut self) -> f32 {
        let a = self.dry_wide.down(&WIDE, self.four[0], self.four[1]);
        let b = self.dry_wide.down(&WIDE, self.four[2], self.four[3]);
        self.dry_steep.down(&STEEP, a, b)
    }

    /// The same a quarter of a sample later still, for a shaper that is
    /// itself that much late (the clipper's step and what evens it out).
    #[inline(always)]
    pub fn dry_late(&mut self) -> f32 {
        let a = self.dry_wide.down(&WIDE, self.before, self.four[0]);
        let b = self.dry_wide.down(&WIDE, self.four[1], self.four[2]);
        self.dry_steep.down(&STEEP, a, b)
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use super::*;
    use alloc::vec::Vec;

    /// How much of a sine at `f` (a fraction of the rate the pairs come at)
    /// is left after the halfband: its amplitude out, in dB.
    fn through<const N: usize>(c: Coefficients<N>, f: f64) -> f64 {
        let mut h = Halfband::new();
        let n = 8192;
        let w = core::f64::consts::TAU * f;
        let out: Vec<f64> = (0..n)
            .map(|i| h.down(&c, libm_sin(w * (2 * i) as f64) as f32, libm_sin(w * (2 * i + 1) as f64) as f32) as f64)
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
