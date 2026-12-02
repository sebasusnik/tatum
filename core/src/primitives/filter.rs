use crate::math;
use crate::primitives::halfband::Times4;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FilterType {
    LowPass,
    HighPass,
    BandPass,
}

// ─── Biquad Filter (Direct Form II Transposed) ───

pub struct BiquadFilter {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
    sample_rate: f32,
    filter_type: FilterType,
    cutoff: f32,
    resonance: f32,
    /// A bandpass as wide as its Q says at any centre and rate, and not as
    /// the plain design leaves it. See `band_q`.
    analog_band: bool,
}

impl BiquadFilter {
    pub fn new(sample_rate: f32) -> Self {
        let mut f = Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
            sample_rate,
            filter_type: FilterType::LowPass,
            cutoff: 10000.0,
            resonance: 0.5,
            analog_band: false,
        };
        f.recalc();
        f
    }

    pub fn set_params(&mut self, filter_type: FilterType, cutoff: f32, resonance: f32) {
        self.filter_type = filter_type;
        self.cutoff = math::clamp(cutoff, 20.0, self.sample_rate * 0.49);
        self.resonance = math::clamp(resonance, 0.01, 1.0);
        self.recalc();
    }

    fn recalc(&mut self) {
        let w0 = math::TWO_PI * self.cutoff / self.sample_rate;
        let sin_w0 = math::sin(w0);
        // The cosine as 1 - 2 sin²(w0/2): at a low cutoff it sits within a
        // few millionths of 1, the size of the sine table's own error, and
        // read from the table it moved the filter. A `highpass(20hz, 0.05)`,
        // meant as +3.7 dB at 25 Hz, played +6.9 dB at 30 Hz at 44.1 kHz and
        // something else again at 32 kHz. The sine of a small angle reads
        // true off the table, so this lands on the designed filter.
        let half = math::sin(w0 * 0.5);
        let cos_w0 = 1.0 - 2.0 * half * half;
        // Q from resonance: map 0-1 to 0.5-20
        let q = 0.5 + self.resonance * 19.5;
        let alpha = sin_w0 / (2.0 * q);

        let (b0, b1, b2, a0, a1, a2) = match self.filter_type {
            FilterType::LowPass => {
                let b1 = 1.0 - cos_w0;
                let b0 = b1 * 0.5;
                let b2 = b0;
                let a0 = 1.0 + alpha;
                let a1 = -2.0 * cos_w0;
                let a2 = 1.0 - alpha;
                (b0, b1, b2, a0, a1, a2)
            }
            FilterType::HighPass => {
                let b1c = 1.0 + cos_w0;
                let b0 = b1c * 0.5;
                let b1 = -(1.0 + cos_w0);
                let b2 = b0;
                let a0 = 1.0 + alpha;
                let a1 = -2.0 * cos_w0;
                let a2 = 1.0 - alpha;
                (b0, b1, b2, a0, a1, a2)
            }
            FilterType::BandPass => {
                let alpha = sin_w0 / (2.0 * self.band_q(q, w0, sin_w0));
                let b0 = alpha;
                let b1 = 0.0;
                let b2 = -alpha;
                let a0 = 1.0 + alpha;
                let a1 = -2.0 * cos_w0;
                let a2 = 1.0 - alpha;
                (b0, b1, b2, a0, a1, a2)
            }
        };

        let inv_a0 = 1.0 / a0;
        self.b0 = b0 * inv_a0;
        self.b1 = b1 * inv_a0;
        self.b2 = b2 * inv_a0;
        self.a1 = a1 * inv_a0;
        self.a2 = a2 * inv_a0;
    }

    /// The Q to design a bandpass with for it to come out as wide as it
    /// should.
    ///
    /// The design maps the whole frequency axis onto half the sample rate,
    /// squeezing it more and more towards the top (the bilinear transform),
    /// and a band is squeezed with it. Designed with the Q asked for, a
    /// bandpass of Q 6 came out 5% narrow at 4 kHz, 20% at 8 kHz, 42% at
    /// 12 kHz and 67% at 16 kHz at 44.1 kHz, and by other amounts at any
    /// other rate: at 22050 Hz a hat's band at 8.2 kHz was 340 Hz wide for
    /// the 875 written, 9 dB of its noise gone.
    ///
    /// A band is so many octaves wide, `asinh (1 / 2Q)` as a half-width,
    /// and the design squeezes it at its centre by `sin w0 / w0`; stretched
    /// by `w0 / sin w0` first (the cookbook's form), it comes out the width
    /// it was meant.
    ///
    /// Two things ask for a band. One written in a song, `bandpass(...)`,
    /// means the width its Q says (`analog_band`): within 1% of it up to
    /// 16 kHz for a Q of 6, at any rate. One inside a voice of the engine
    /// (a drum's band, a formant) was tuned by ear as it sounds at 44.1 kHz,
    /// narrowing and all: there the design is left as it is, and at any
    /// other rate the band is given the width it has at 44.1 kHz.
    fn band_q(&self, q: f32, w0: f32, sin_w0: f32) -> f32 {
        let half = 0.5 / q;
        // Half the band's width in octaves, as a hyperbolic angle.
        let mut width = math::ln(half + math::sqrt(half * half + 1.0));
        if !self.analog_band {
            if self.sample_rate == 44100.0 {
                return q;
            }
            let w44 = math::TWO_PI * self.cutoff.min(0.49 * 44100.0) / 44100.0;
            width *= math::sin(w44) / w44;
        }
        width *= w0 / sin_w0;
        1.0 / (math::exp(width) - math::exp(-width))
    }

    /// A band of the width its Q says, as the analog filter has it: what a
    /// `bandpass(...)` written in a song is. See `band_q`.
    pub fn match_analog_band(&mut self) {
        self.analog_band = true;
        self.recalc();
    }

    /// Update only the cutoff frequency (skips filter_type/resonance).
    /// Use this for per-sample cutoff modulation after calling set_params once.
    pub fn set_cutoff(&mut self, cutoff: f32) {
        self.cutoff = math::clamp(cutoff, 20.0, self.sample_rate * 0.49);
        self.recalc();
    }

    /// Update cutoff and resonance without changing the filter type.
    pub fn set_resonance(&mut self, cutoff: f32, resonance: f32) {
        self.cutoff = math::clamp(cutoff, 20.0, self.sample_rate * 0.49);
        self.resonance = math::clamp(resonance, 0.01, 1.0);
        self.recalc();
    }

    pub fn process(&mut self, input: f32) -> f32 {
        let out = self.b0 * input + self.z1;
        self.z1 = math::flush(self.b1 * input - self.a1 * out + self.z2);
        self.z2 = math::flush(self.b2 * input - self.a2 * out);
        out
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    /// The share of a sine's power that comes through, for a sine that turns
    /// by the angle these are the cosine and the sine of on every sample: the
    /// filter's response there, squared, read off its coefficients.
    pub fn power_at(&self, cos: f32, sin: f32) -> f32 {
        // One sample back is (cos, -sin); two is that squared.
        let (c2, s2) = (cos * cos - sin * sin, 2.0 * sin * cos);
        let (nr, ni) = (self.b0 + self.b1 * cos + self.b2 * c2, self.b1 * sin + self.b2 * s2);
        let (dr, di) = (1.0 + self.a1 * cos + self.a2 * c2, self.a1 * sin + self.a2 * s2);
        (nr * nr + ni * ni) / (dr * dr + di * di)
    }
}

// ─── Ladder Filter (Moog-style 4-pole) ───

/// Four one-pole stages in a row with the last fed back, inverted, into the
/// first, each stage through a `tanh`: the transistor ladder.
///
/// It runs at four times the sample rate, and that is real: the input is
/// brought up through two halfbands and the output down through two, so what
/// the `tanh`s make past half the sample rate is filtered off instead of
/// folding (it used to step the stages four times on one held input and
/// keep the last value, with no filter either way).
///
/// It is tuned: `cutoff` is where its four poles are, 12 dB down with no
/// resonance, and where it resonates and sings. The stages are stepped
/// forward (`y += g (x - y)`) and the feedback comes round one step late, so
/// neither is quite the analog stage it stands for; `g` is solved for the
/// loop as it really is, each stage and the late step together turning the
/// phase by exactly half a turn at the cutoff (see `retune`). The filter
/// this replaces took `g` from a formula for one stage alone and multiplied
/// it by 1.873, which put the poles and the resonance at about 1.87 times
/// the cutoff written, more towards the top (a peak 1045 cents sharp at
/// 100 Hz, 1450 at 8 kHz), and its loop never reached the gain it rings
/// forever at.
pub struct LadderFilter {
    stage: [f32; 4],
    delay: [f32; 4],
    /// Where it rings: the cutoff as written, held under half the sample rate.
    cutoff: f32,
    /// The cutoff as written, which is what opens it at the top (`place`).
    written: f32,
    resonance: f32,
    sample_rate_4x: f32,
    tune: f32,
    res_scale: f32,
    gain_comp: f32,
    over: Times4,
    /// The resonance feedback path leaves a DC offset behind: measured at 1.5%
    /// of peak on a bass at the default resonance, against 0.3% with resonance
    /// off. It is inaudible on its own and eats headroom once tracks sum, so a
    /// 5 Hz blocker takes it out below anything anyone can hear.
    dc_x1: f32,
    dc_y1: f32,
}

/// Up to here a cutoff is where the ladder's poles are, to the cent.
const LADDER_KNEE: f32 = 10_000.0;
/// The top of the range a cutoff is written in (the node table's, and the
/// `bass` knob's).
const LADDER_WRITTEN_TOP: f32 = 20_000.0;
/// Where the poles are with the cutoff at that top and no resonance, as a
/// share of the rate the ladder runs at, four times the sample rate: 1.08
/// times the sample rate (47.6 kHz at 44.1 kHz). The stage coefficient is
/// 0.6 there. It can not go much further: the loop sings where its poles
/// are, and from 0.35 of this rate what it sings folds back into the band
/// on the way down (measured: +32 dB at 10 kHz at resonance 1).
const LADDER_OPEN: f32 = 0.27;
/// The resonance from which the poles are where the cutoff is written all
/// the way up, and the filter rings there: under it they go some of the way
/// out towards `LADDER_OPEN`, all of it with no resonance. See `retune`.
const LADDER_OPEN_UNDER: f32 = 0.25;

/// The loop gain at `resonance` 1, against the gain the loop holds a note
/// at for ever: a little over, so it starts by itself from any sound and
/// grows until the `tanh`s hold it.
const LADDER_TOP: f32 = 1.06;

impl LadderFilter {
    pub fn new(sample_rate: f32) -> Self {
        let mut f = Self {
            stage: [0.0; 4],
            delay: [0.0; 4],
            cutoff: 10000.0,
            written: 10000.0,
            resonance: 0.0,
            sample_rate_4x: sample_rate * 4.0,
            dc_x1: 0.0,
            dc_y1: 0.0,
            tune: 0.0,
            res_scale: 0.0,
            gain_comp: 1.0,
            over: Times4::new(),
        };
        f.retune();
        f
    }

    pub fn set_params(&mut self, cutoff: f32, resonance: f32) {
        self.hold(cutoff);
        self.resonance = math::clamp(resonance, 0.0, 1.0);
        self.retune();
    }

    /// Update only the cutoff frequency.
    /// Use this for per-sample cutoff modulation after calling set_params once.
    pub fn set_cutoff(&mut self, cutoff: f32) {
        self.hold(cutoff);
        self.retune();
    }

    fn hold(&mut self, cutoff: f32) {
        self.written = if cutoff < 20.0 { 20.0 } else { cutoff };
        self.cutoff = math::clamp(cutoff, 20.0, self.sample_rate_4x * (0.49 / 4.0));
    }

    /// Where the poles go for a cutoff as it is written, with no resonance.
    ///
    /// Up to 10 kHz, there. Four poles on one frequency are 12 dB down at it
    /// and 3 dB down at less than half of it, so a ladder whose cutoff stops
    /// at the top of the band is never open: held under half the sample rate,
    /// as it was, the knob at its end left it 3 dB down at 6.6 kHz and 12 dB
    /// down at 15 kHz. The ladder runs at four times the rate and has the
    /// room, so from 10 kHz to the 20 kHz the range ends at the poles go
    /// further than written, evenly in pitch, to 1.08 times the sample rate:
    /// wide open it is 0.2 dB down at 3 kHz, 1.0 at 6.6 kHz, 2.3 at 10 kHz,
    /// 4.7 at 15 kHz and 7.5 at 20 kHz (the stages are stepped, not solved,
    /// and each still takes a little off the top; it was 0.7, 3, 6, 12 and
    /// 17 dB).
    fn place(&self, cutoff: f32) -> f32 {
        let open = LADDER_OPEN * self.sample_rate_4x;
        let knee = if LADDER_KNEE < open { LADDER_KNEE } else { open };
        if cutoff <= knee {
            return cutoff;
        }
        let t = math::ln(cutoff / knee) / math::ln(LADDER_WRITTEN_TOP / knee);
        if t >= 1.0 {
            open
        } else {
            knee * math::pow(open / knee, t)
        }
    }

    /// The stage coefficient for poles at `hz`, and what one such stage
    /// takes off a sine at that frequency: one over its gain there, squared
    /// (see `retune`).
    fn stage_at(&self, hz: f32) -> (f32, f32) {
        let w = math::TWO_PI * hz / self.sample_rate_4x;
        let t = (math::PI - w) * 0.25;
        let half = math::sin(w * 0.5);
        let g = 2.0 * math::cos(t + w * 0.5) * half / math::sin(w + t);
        (g, 1.0 + 4.0 * (1.0 - g) * half * half / (g * g))
    }

    /// The stage coefficient and the feedback for this cutoff and resonance.
    ///
    /// One stage is `G(z) = g / (1 - r z^-1)`, `r = 1 - g`, and the loop is
    /// four of them and one step of delay. It resonates where the loop turns
    /// the phase by half a turn: with `w` the cutoff as an angle a step, each
    /// stage has to turn it by `t = (pi - w) / 4`, which it does when
    /// `r = sin t / sin (w + t)`. Written as a difference of sines,
    /// `g = 2 cos (t + w/2) sin (w/2) / sin (w + t)`, so a low cutoff does
    /// not come out of `1 - r` with `r` a hair under one. At that frequency
    /// a stage passes `|G|^2 = g^2 / (g^2 + 4 r sin^2 (w/2))`, and the loop
    /// holds a note when the feedback is `1 / |G|^4`: 4 at a low cutoff, as
    /// the analog ladder's, and more towards the top.
    ///
    /// Over 10 kHz with little resonance the poles are not at the cutoff but
    /// further out (`place`), which is what opens the filter: all the way
    /// with no resonance, less as it rises, `(1 - resonance / 0.25)^4` of the
    /// way in pitch, and from 0.25 up not at all. With resonance the cutoff
    /// has to stay where the filter rings, and poles moved out take the
    /// passband down with them, since the feedback that holds a note there
    /// is larger (12.2 at the far end against 5.5 at 10 kHz) and the passband
    /// is `1 / (1 + feedback)`: moved out at every resonance, as they were
    /// for a while, the last octave of the knob was a fader (200 Hz 5.6 dB
    /// quieter at 20 kHz than at 10 kHz at resonance 0.5, where it had been
    /// 1.8). So the feedback is always the one that belongs to the cutoff as
    /// written, whatever the poles do: the passband at any resonance is what
    /// it is with the poles on the cutoff, and from 0.25 up the whole filter
    /// is.
    fn retune(&mut self) {
        let (mut g, lost) = self.stage_at(self.cutoff);
        if self.resonance < LADDER_OPEN_UNDER {
            let open = self.place(self.written);
            if open > self.cutoff {
                let share = 1.0 - self.resonance / LADDER_OPEN_UNDER;
                let share = share * share;
                let share = share * share;
                g = self.stage_at(self.cutoff * math::pow(open / self.cutoff, share)).0;
            }
        }
        self.tune = g;
        // Resonance scaling: 0-1 maps from nothing to just over self-oscillation.
        self.res_scale = self.resonance * LADDER_TOP * lost * lost;
        // Gain compensation: restore volume lost at high resonance
        self.gain_comp = 1.0 + self.resonance * LADDER_TOP;
    }

    /// Inner processing step (one oversampled tick).
    #[inline]
    fn process_inner(&mut self, input: f32) -> f32 {
        let res_input = input - self.res_scale * self.delay[3];
        // Soft clip the feedback
        let clipped = math::tanh(res_input);

        // Four cascaded one-pole filters with per-stage saturation
        self.stage[0] = self.delay[0] + self.tune * (math::tanh(clipped) - self.delay[0]);
        self.stage[1] = self.delay[1] + self.tune * (math::tanh(self.stage[0]) - self.delay[1]);
        self.stage[2] = self.delay[2] + self.tune * (math::tanh(self.stage[1]) - self.delay[2]);
        self.stage[3] = self.delay[3] + self.tune * (math::tanh(self.stage[2]) - self.delay[3]);

        self.delay[0] = math::flush(self.stage[0]);
        self.delay[1] = math::flush(self.stage[1]);
        self.delay[2] = math::flush(self.stage[2]);
        self.delay[3] = math::flush(self.stage[3]);

        self.stage[3]
    }

    /// One sample: up to four times the rate, four steps of the ladder, and
    /// back down.
    pub fn process(&mut self, input: f32) -> f32 {
        let mut four = self.over.up(input);
        for v in four.iter_mut() {
            *v = self.process_inner(*v);
        }
        let out = self.over.down(four) * self.gain_comp;
        // One-pole DC blocker at about 5 Hz.
        const R: f32 = crate::per_sample(0.99929);
        let y = out - self.dc_x1 + R * self.dc_y1;
        self.dc_x1 = out;
        self.dc_y1 = math::flush(y);
        // Gone quiet with nothing coming in: everything it holds is let go,
        // long before the halfbands' states shrink into denormals.
        if input == 0.0 && math::abs(y) < 1e-20 && math::abs(out) < 1e-20 {
            self.reset();
        }
        y
    }

    pub fn reset(&mut self) {
        self.stage = [0.0; 4];
        self.delay = [0.0; 4];
        self.over.reset();
        self.dc_x1 = 0.0;
        self.dc_y1 = 0.0;
    }
}

// ─── State-variable filter (SEM-style multimode, 12 dB) ───

/// A two-pole state-variable filter in the trapezoidal (zero-delay feedback)
/// form, with its lowpass, bandpass and highpass taken from one pair of
/// integrators. The Oberheim SEM is this circuit: one knob crossfades the
/// lowpass into the highpass and passes through a notch on the way, and a
/// switch picks the bandpass instead.
///
/// The trapezoidal form is what lets the cutoff move at audio rate. A biquad
/// whose coefficients change every sample is not the filter its coefficients
/// describe, and pushed hard by an oscillator it rings or blows up; this one
/// keeps its state in the integrators and stays the same filter at any speed.
pub struct SvfFilter {
    ic1eq: f32,
    ic2eq: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
    cutoff: f32,
    resonance: f32,
    sample_rate: f32,
    /// `tan(pi fc / fs)`, kept for the range over resonance 1, where the
    /// damping moves with the sound.
    g: f32,
    /// The power of the bandpass over the last hundredth of a second or
    /// so, which that damping is worked out from.
    band_was: f32,
}

/// The top of the svf's resonance. Up to 1 it reads as it always did,
/// Q = 0.5 + 19.5 r, 20 at the most: a ring of 44 ms at 1 kHz, which is why
/// a ping needed two filters in a row to ring like a drop. From 1 to 1.2 the
/// damping `k = 1/Q` carries on down from 0.05 and through zero,
/// `0.05 (1 - t)^2 - 0.02 t^2` with `t` from 0 to 1 across that stretch:
/// Q 37 at 1.05, 133 at 1.1, past any Q at 1.12, and from there to 1.2 the
/// filter sings by itself at its cutoff, the sooner the nearer the top.
pub const SVF_RESONANCE_TOP: f32 = 1.2;
/// The damping at resonance 1, where the stretch above starts.
const SVF_K_AT_ONE: f32 = 0.05;
/// How far under zero the damping goes at the top.
const SVF_SING: f32 = 0.02;
/// Over resonance 1 the damping grows with the square of the bandpass, as a
/// resonance driven hard does in a circuit: it is what holds a Q of
/// hundreds to a level, and what a note it sings settles at (a bandpass of
/// 0.35 at the top, its power `SVF_SING / SVF_HOLD`).
const SVF_HOLD: f32 = 0.32;
/// How fast the bandpass's power is followed: a time constant of 10 ms.
/// Followed faster the damping turns with the wave itself, a little late,
/// and that pulls the note it sings sharp (7 cents at 5 kHz read sample by
/// sample, 3.5 cents at 110 Hz with 1 ms).
const SVF_FOLLOW: f32 = 1.0 - crate::per_sample(0.997_735);

/// The three outputs of one step.
#[derive(Clone, Copy, Debug)]
pub struct SvfOut {
    pub low: f32,
    pub band: f32,
    pub high: f32,
}

impl SvfFilter {
    pub fn new(sample_rate: f32) -> Self {
        let mut f = Self {
            ic1eq: 0.0,
            ic2eq: 0.0,
            a1: 1.0,
            a2: 0.0,
            a3: 0.0,
            k: 2.0,
            cutoff: 10000.0,
            resonance: 0.0,
            sample_rate,
            g: 0.0,
            band_was: 0.0,
        };
        f.recalc();
        f
    }

    /// Resonance reads as the biquads' does up to 1, Q = 0.5 + resonance *
    /// 19.5, so a patch moved from `lowpass` to `svf` keeps its peak; from 1
    /// to [`SVF_RESONANCE_TOP`] it goes on to self-oscillation.
    pub fn set_params(&mut self, cutoff: f32, resonance: f32) {
        self.cutoff = math::clamp(cutoff, 20.0, self.sample_rate * 0.49);
        self.resonance = math::clamp(resonance, 0.0, SVF_RESONANCE_TOP);
        self.recalc();
    }

    pub fn set_cutoff(&mut self, cutoff: f32) {
        self.cutoff = math::clamp(cutoff, 20.0, self.sample_rate * 0.49);
        self.recalc();
    }

    fn recalc(&mut self) {
        // g = tan(pi * fc / fs), with the cosine written as the biquad writes
        // it, 1 - 2 sin²(w/2), so a low cutoff reads true off the sine table.
        let w = math::PI * self.cutoff / self.sample_rate;
        let half = math::sin(w * 0.5);
        let g = math::sin(w) / (1.0 - 2.0 * half * half);
        self.g = g;
        self.k = if self.resonance <= 1.0 {
            1.0 / (0.5 + self.resonance * 19.5)
        } else {
            let t = (self.resonance - 1.0) / (SVF_RESONANCE_TOP - 1.0);
            SVF_K_AT_ONE * (1.0 - t) * (1.0 - t) - SVF_SING * t * t
        };
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    #[inline]
    pub fn process(&mut self, input: f32) -> SvfOut {
        if self.resonance > 1.0 {
            return self.process_ringing(input);
        }
        let v3 = input - self.ic2eq;
        let v1 = self.a1 * self.ic1eq + self.a2 * v3;
        let v2 = self.ic2eq + self.a2 * self.ic1eq + self.a3 * v3;
        self.ic1eq = math::flush(2.0 * v1 - self.ic1eq);
        self.ic2eq = math::flush(2.0 * v2 - self.ic2eq);
        SvfOut { low: v2, band: v1, high: input - self.k * v1 - v2 }
    }

    /// The SEM's mode knob: 0 lowpass, 0.5 notch, 1 highpass, crossfaded in
    /// between. Halfway the two halves sum to a notch at half the level, so
    /// the crossfade is scaled back up by the louder side: the passband holds
    /// at unity all the way across.
    #[inline]
    pub fn morph(out: SvfOut, morph: f32) -> f32 {
        let m = math::clamp(morph, 0.0, 1.0);
        let lp = 1.0 - m;
        (lp * out.low + m * out.high) / lp.max(m)
    }

    /// One step over resonance 1: the same filter, its damping the one the
    /// resonance asks for plus what the level of the bandpass adds.
    #[inline]
    fn process_ringing(&mut self, input: f32) -> SvfOut {
        let g = self.g;
        let k = self.k + SVF_HOLD * self.band_was;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = input - self.ic2eq;
        let v1 = a1 * self.ic1eq + a2 * v3;
        let v2 = self.ic2eq + a2 * self.ic1eq + a3 * v3;
        self.ic1eq = math::flush(2.0 * v1 - self.ic1eq);
        self.ic2eq = math::flush(2.0 * v2 - self.ic2eq);
        self.band_was += (v1 * v1 - self.band_was) * SVF_FOLLOW;
        SvfOut { low: v2, band: v1, high: input - k * v1 - v2 }
    }

    /// The bandpass at unity on its peak, as the biquad bandpass is. Over
    /// resonance 1 it keeps the scale it has at 1, so a longer ring is a
    /// louder one and a note it sings is not scaled away to nothing.
    #[inline]
    pub fn band(&self, out: SvfOut) -> f32 {
        out.band * if self.resonance <= 1.0 { self.k } else { SVF_K_AT_ONE }
    }

    pub fn reset(&mut self) {
        self.ic1eq = 0.0;
        self.ic2eq = 0.0;
        self.band_was = 0.0;
    }
}
