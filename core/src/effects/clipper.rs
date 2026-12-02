//! A hard clipper: the signal pushed into a ceiling and cut flat there.
//!
//! The density of a club master is largely clipping: the kick's peak, which
//! carries little loudness, is shaved off so everything else can come up.
//! `saturate` is a tanh, which rounds the peak over a wide range and
//! thickens what it touches; a clipper leaves everything under the ceiling
//! exactly alone and only cuts what goes over it.
//!
//! A flat cut has corners, and corners at 44.1 kHz alias: the harmonics they
//! make above Nyquist fold back down as tones that are not in the signal.
//! The clipper is antialiased twice over. It runs at four times the sample
//! rate, where most of what a corner makes has room; and there it outputs
//! the average of the clip function over the step between two samples (a
//! first-order antiderivative, ADAA) instead of the clip of one sample,
//! which takes down what would still fold at that rate.
//!
//! The average over a step is also a lowpass, half a sample wide. At the
//! sample rate itself, where this used to run, that took 2.4 dB off 10 kHz
//! and 6.4 dB off 15 kHz of everything that passed, clipped or not. At four
//! times the rate it is 0.14 dB at 10 kHz and 0.3 dB at 15 kHz, and three
//! samples there even that out (`EVEN`): what passes under the ceiling
//! keeps its level to a hundredth of a decibel up to 15 kHz.
//!
//! What comes back down is the clipped wave with nothing over half the
//! sample rate in it, and such a wave is not quite flat on top; and the
//! halfbands on the way up and down turn the phase of the top of the band
//! (they are allpass chains, not linear-phase), which moves where the
//! peaks of anything bright fall. So the ceiling is where the wave is cut,
//! not a bound on the samples that come out:
//! - a low wave with its peaks shaved (a kick, a bass, driven 2 to 10
//!   times) stays within 0.15 dB of it, 0.3 dB at 20 times;
//! - a sine driven to a square tops it by 1.8 dB at 1 kHz, 3.2 dB at 3 kHz,
//!   2.8 dB at 5 kHz, 2.2 dB at 10 kHz;
//! - white noise by 5.9 dB with nothing cut at all (drive 1, peaks at the
//!   ceiling) and 8.7 dB driven 20 times. The bound for any input is what
//!   the way down can add up to, 10.9 dB.
//!
//! Cutting it flat again at the sample rate holds every sample, and folds
//! back what that cut makes: a 5 kHz sine at drive 4 goes from -73 dBc of
//! folded tones to -24 dBc, where a plain clip is at -17. That is `exact`,
//! off unless asked for (`clip(2, exact=1)`); a low wave loses nothing by
//! it. Without it the engine's output stage is what holds the peak of a
//! song.

use crate::math;
use crate::primitives::halfband::Shaped;

pub struct Clipper {
    drive: f32,
    ceiling: f32,
    /// Previous input, scaled, per channel, at four times the rate.
    last: [f32; 2],
    /// The last two outputs of the step, per channel, for `EVEN`.
    even: [[f32; 2]; 2],
    channels: [Shaped; 2],
    /// Cut again at the sample rate itself, so no sample tops the ceiling.
    exact: bool,
}

/// The mean of two samples passes `cos (w/2)` of a sine that turns by `w` a
/// sample, `1 - w^2/8` while `w` is small. `-EVEN, 1 + 2 EVEN, -EVEN` over
/// three samples passes `1 + 2 EVEN (1 - cos w)`, `1 + EVEN w^2`: with an
/// eighth the two make 1 to the fourth power of `w`.
const EVEN: f32 = 0.125;

impl Clipper {
    /// `drive` is the gain into the ceiling, `ceiling` its level (linear).
    pub fn new(drive: f32, ceiling: f32) -> Self {
        Self {
            drive: math::clamp(drive, 0.01, 100.0),
            ceiling: math::clamp(ceiling, 0.01, 1.0),
            last: [0.0; 2],
            even: [[0.0; 2]; 2],
            channels: [Shaped::new(); 2],
            exact: false,
        }
    }

    /// Hold every sample under the ceiling with one more cut after the way
    /// down, at the price of folding back what that cut makes.
    pub fn set_exact(&mut self, exact: bool) {
        self.exact = exact;
    }

    pub fn set_drive(&mut self, drive: f32) {
        self.drive = math::clamp(drive, 0.01, 100.0);
    }

    /// Antiderivative of the clip at 1: x²/2 inside, |x| - 1/2 outside.
    #[inline]
    fn integral(x: f32) -> f32 {
        if math::abs(x) <= 1.0 {
            0.5 * x * x
        } else {
            math::abs(x) - 0.5
        }
    }

    /// One sample: up to four times the rate, the clip there, and down again.
    #[inline]
    fn run(&mut self, ch: usize, input: f32) -> f32 {
        let (scale, ceiling) = (self.drive / self.ceiling, self.ceiling);
        let (mut last, mut even) = (self.last[ch], self.even[ch]);
        let y = self.channels[ch].run(input, |v| {
            let y = Self::step(&mut last, v * scale);
            let out = (1.0 + 2.0 * EVEN) * even[0] - EVEN * (y + even[1]);
            even = [y, even[0]];
            out
        });
        (self.last[ch], self.even[ch]) = (last, even);
        if self.exact {
            math::clamp(y, -1.0, 1.0) * ceiling
        } else {
            y * ceiling
        }
    }

    /// The clip at 1 averaged over the step from the sample before to `x`,
    /// the input as a fraction of the ceiling.
    #[inline(always)]
    fn step(last: &mut f32, x: f32) -> f32 {
        let prev = *last;
        *last = x;
        let dx = x - prev;
        // Where both samples sit on one piece of the clip, its average over
        // the step is known outright: the midpoint under the ceiling, the
        // ceiling over it. The difference quotient is only needed across a
        // corner; between two close samples it cancels in f32, and a slow
        // wave under the ceiling came out a percent off through it.
        if math::abs(x) <= 1.0 && math::abs(prev) <= 1.0 {
            0.5 * (x + prev)
        } else if x > 1.0 && prev > 1.0 {
            1.0
        } else if x < -1.0 && prev < -1.0 {
            -1.0
        } else if math::abs(dx) < 1e-5 {
            math::clamp(0.5 * (x + prev), -1.0, 1.0)
        } else {
            (Self::integral(x) - Self::integral(prev)) / dx
        }
    }

    /// What `process_stereo` was last given, as late as what it returned:
    /// what a dry/wet blend takes for the dry.
    #[inline]
    pub fn dry_stereo(&mut self) -> (f32, f32) {
        (self.channels[0].dry_late(), self.channels[1].dry_late())
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        self.run(0, x)
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        (self.run(0, l), self.run(1, r))
    }

    pub fn reset(&mut self) {
        self.last = [0.0; 2];
        self.even = [[0.0; 2]; 2];
        self.channels = [Shaped::new(); 2];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn sine(hz: f32, amp: f32, n: usize) -> impl Iterator<Item = f32> {
        (0..n).map(move |i| amp * math::sin(math::TWO_PI * hz * i as f32 / 44100.0))
    }

    /// A sine's amplitude by its power over the second half of `x`.
    fn level(x: &[f32]) -> f32 {
        let h = &x[x.len() / 2..];
        math::sqrt(2.0 * h.iter().map(|v| v * v).sum::<f32>() / h.len() as f32)
    }

    #[test]
    fn under_the_ceiling_nothing_changes_and_over_it_nothing_passes() {
        // Under the ceiling a sine comes out at the level it went in, at any
        // pitch. (Averaging two samples at the sample rate itself, it lost
        // 0.6 dB at 5 kHz, 2.4 at 10 kHz and 6.4 at 15 kHz.)
        for hz in [100.0, 1000.0, 5000.0, 10000.0, 15000.0] {
            let mut c = Clipper::new(1.0, 0.5);
            let ys: Vec<f32> = sine(hz, 0.3, 8820).map(|x| c.process(x)).collect();
            let db = 20.0 * math::log10(level(&ys) / 0.3);
            assert!(db.abs() < 0.05, "a {hz} Hz sine under the ceiling comes out {db:+.2} dB");
        }
        // And it is the same wave, a few samples late: at 100 Hz, against
        // the sine itself moved by the delay that fits best.
        let mut c = Clipper::new(1.0, 0.5);
        let ys: Vec<f32> = sine(100.0, 0.3, 4410).map(|x| c.process(x)).collect();
        let off = |late: f32| {
            (2205..4410)
                .map(|i| (ys[i] - 0.3 * math::sin(math::TWO_PI * 100.0 * (i as f32 - late) / 44100.0)).abs())
                .fold(0.0f32, f32::max)
        };
        let best = (0..80).map(|k| off(k as f32 * 0.1)).fold(f32::MAX, f32::min);
        assert!(best < 3e-4, "a 100 Hz sine under the ceiling is off by {best} at best");

        // Over it nothing passes: a low wave driven 2 and 4 times into the
        // ceiling stays within a hundredth of it, and the top is flat.
        // Driven 20 times it is a square, whose edges ring 8% past it.
        for (drive, over) in [(2.0, 0.01), (4.0, 0.012), (20.0, 0.09)] {
            let mut c = Clipper::new(drive, 0.5);
            let ys: Vec<f32> = sine(100.0, 0.9, 4410).map(|x| c.process(x)).collect();
            let top = ys.iter().fold(0.0f32, |m, y| m.max(y.abs()));
            assert!(top <= 0.5 * (1.0 + over), "drive {drive}: a 100 Hz sine reaches {top} over a ceiling of 0.5");
            let flat = ys[2205..].iter().filter(|y| (y.abs() - 0.5).abs() < 0.5 * 0.015).count();
            assert!(flat > 2205 / 2, "drive {drive}: only {flat} of 2205 samples are on the ceiling");
        }
        // A bright wave driven to a square has only its first harmonics
        // left under half the sample rate, and that wave is not flat: it
        // tops the ceiling by what those harmonics add up to (4/pi of the
        // ceiling for one alone, 2.1 dB; 2.2 is measured).
        let mut c = Clipper::new(20.0, 0.5);
        let top = sine(10000.0, 1.0, 4410).map(|x| c.process(x)).skip(2205).fold(0.0f32, |m, y| m.max(y.abs()));
        assert!(top < 0.5 * 1.30, "a 10 kHz sine driven to a square reaches {top} over a ceiling of 0.5");
    }

    fn noise(n: usize) -> impl Iterator<Item = f32> {
        let mut rng = 12345u32;
        (0..n).map(move |_| {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (rng >> 8) as f32 / (1 << 23) as f32 - 1.0
        })
    }

    /// The ceiling is where the wave is cut, not a bound on the samples:
    /// what tops it, and by how much at most. These are the numbers the
    /// reference gives; a square from 1 kHz up and anything noisy are well
    /// over the "2.2 dB at most" this used to say.
    #[test]
    fn what_tops_the_ceiling_is_what_the_reference_says() {
        let top = |c: &mut Clipper, x: &mut dyn Iterator<Item = f32>| {
            let ys: Vec<f32> = x.map(|v| c.process(v)).collect();
            20.0 * math::log10(ys[ys.len() / 2..].iter().fold(0.0f32, |m, y| m.max(y.abs())) / 0.5)
        };
        for (hz, drive, least, most) in [
            (100.0, 10.0, 0.0, 0.2),
            (100.0, 20.0, 0.0, 0.35),
            (1000.0, 10.0, 1.0, 2.2),
            (3000.0, 10.0, 2.5, 3.6),
            (5000.0, 10.0, 2.0, 3.2),
        ] {
            // Half the level into half the ceiling: the wave is `0.9 drive` times the ceiling.
            let db = top(&mut Clipper::new(drive, 0.5), &mut sine(hz, 0.45, 8820));
            assert!(db > least && db < most, "a {hz} Hz sine at drive {drive} tops the ceiling by {db:+.2} dB");
        }
        // Noise that peaks at the ceiling, with nothing to cut, and driven hard.
        for (drive, least, most) in [(1.0, 4.0, 7.0), (20.0, 7.0, 10.9)] {
            let db = top(&mut Clipper::new(drive, 0.5), &mut noise(88200).map(|v| 0.5 * v));
            assert!(db > least && db < most, "noise at drive {drive} tops the ceiling by {db:+.2} dB");
        }
    }

    /// With `exact` no sample tops the ceiling, whatever comes in; and a low
    /// wave, which was within a hair of it anyway, is not changed by more
    /// than that hair.
    #[test]
    fn exact_holds_every_sample_under_the_ceiling() {
        for drive in [1.0, 2.0, 4.0, 20.0] {
            let mut c = Clipper::new(drive, 0.5);
            c.set_exact(true);
            let top = noise(88200).map(|v| c.process(0.5 * v)).fold(0.0f32, |m, y| m.max(y.abs()));
            assert!(top <= 0.5, "noise at drive {drive} reaches {top} over an exact ceiling of 0.5");
            for hz in [100.0, 1000.0, 5000.0, 10000.0, 15000.0] {
                let mut c = Clipper::new(drive, 0.5);
                c.set_exact(true);
                let top = sine(hz, 0.9, 8820).map(|x| c.process(x)).fold(0.0f32, |m, y| m.max(y.abs()));
                assert!(top <= 0.5, "a {hz} Hz sine at drive {drive} reaches {top} over an exact ceiling of 0.5");
            }
        }
        let (mut a, mut b) = (Clipper::new(4.0, 0.5), Clipper::new(4.0, 0.5));
        b.set_exact(true);
        let off = sine(60.0, 0.9, 8820).map(|x| (a.process(x) - b.process(x)).abs()).fold(0.0f32, f32::max);
        assert!(off < 0.5 * 0.012, "a 60 Hz wave is {off} off with the exact ceiling");
    }

    /// A slow wave, 0.5 Hz, driven 20 times into a ceiling at -24 dB,
    /// against the clip of the same wave worked out in f64: from one that
    /// stays under the ceiling to one 50 dB over it. Two samples this close
    /// are a few hundred-thousandths apart, where the difference quotient of
    /// the antiderivative cancels in f32: under the ceiling it once came out
    /// about a percent off. The output is a few samples late, which on a
    /// wave this slow is the wave's own slope times that delay: the delay
    /// that fits best is taken out.
    #[test]
    fn a_slow_wave_comes_out_as_the_exact_clip() {
        let ceiling = math::db_to_linear(-24.0);
        // The peak of the driven wave, as a fraction of the ceiling.
        for peak in [0.5f32, 0.9, 0.999, 1.5, 316.0] {
            let amp = peak * ceiling / 20.0;
            let mut c = Clipper::new(20.0, ceiling);
            let ys: Vec<f64> = (0..88200)
                .map(|i| c.process(amp * math::sin(math::TWO_PI * 0.5 * i as f32 / 44100.0)) as f64 / ceiling as f64)
                .collect();
            let ideal = |t: f64| (peak as f64 * (core::f64::consts::TAU * 0.5 * t / 44100.0).sin()).clamp(-1.0, 1.0);
            let worst = |late: f64| {
                ys.iter().enumerate().skip(100).map(|(i, y)| (y - ideal(i as f64 - late)).abs()).fold(0.0f64, f64::max)
            };
            let best = (0..80).map(|k| worst(k as f64 * 0.1)).fold(f64::MAX, f64::min);
            std::println!("peak {peak}: worst deviation {best:.3e} of the ceiling");
            // Driven 50 dB over, the wave crosses from one ceiling to the
            // other in 90 samples: there a tenth of a sample of delay is a
            // thousandth of the ceiling, and the corners ring.
            let limit = if peak > 100.0 { 5e-3 } else { 1e-4 };
            assert!(best < limit, "at a peak of {peak}: {best:.3e} of the ceiling");
        }
    }

    /// The energy a clipped 3.1 kHz sine puts where none of its harmonics
    /// are: what folded back from above Nyquist. The antialiased clipper
    /// leaves far less there than clipping each sample does.
    #[test]
    fn it_folds_back_far_less_than_a_naive_clip() {
        let n = 8192;
        let hz = 44100.0 * 577.0 / 8192.0; // on a bin: 3106 Hz
                                           // Two rounds of the sine, the second listened to: the filters have
                                           // settled by then, and the round is whole cycles of the sine.
        let input: Vec<f32> = sine(hz, 1.0, 2 * n).collect();
        let mut c = Clipper::new(8.0, 1.0);
        let adaa: Vec<f32> = input.iter().map(|&x| c.process(x)).skip(n).collect();
        let naive: Vec<f32> = input.iter().map(|&x| math::clamp(8.0 * x, -1.0, 1.0)).skip(n).collect();
        // Odd harmonics of bin 577 that stay under Nyquist land on bins
        // 577 * k; everything else is aliasing.
        let alias = |x: &[f32]| -> f64 {
            let mut total = 0.0f64;
            // Every fifth bin is plenty to weigh the floor between harmonics.
            for bin in (1..n / 2).step_by(5) {
                if bin % 577 == 0 {
                    continue;
                }
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for (i, v) in x.iter().enumerate() {
                    let a = -2.0 * core::f64::consts::PI * (bin * i) as f64 / n as f64;
                    re += *v as f64 * a.cos();
                    im += *v as f64 * a.sin();
                }
                total += re * re + im * im;
            }
            total
        };
        let (a, b) = (alias(&adaa), alias(&naive));
        // 7 dB under at the sample rate itself; at four times it, over 40.
        assert!(a < b * 1e-3, "adaa {a:.3e} against naive {b:.3e}");
    }
}
