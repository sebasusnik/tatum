use crate::math;
use crate::primitives::halfband::{Halfband, STEEP, WIDE};
use crate::rng::Rng;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Waveform {
    Sine,
    Saw,
    Square,
    Triangle,
    Pulse(f32), // duty cycle 0.0-1.0
}

pub struct Oscillator {
    phase: f32,
    freq: f32,
    waveform: Waveform,
    sample_rate: f32,
    phase_inc: f32,
    // Drift state
    drift_value: f32,
    drift_counter: u32,
    drift_rng: Rng,
    drift_enabled: bool,
    /// The drift's walk: where the stretch it is on started and where it
    /// ends, how many samples long it is and how many of them are gone.
    drift_from: f32,
    drift_to: f32,
    drift_len: u32,
    drift_pos: u32,
    /// How far the walk reaches: `DRIFT_REACH`, unless `start_drift` set more.
    drift_reach: f32,
    /// The two filters that bring a waveform made at four times the rate
    /// back down to it (see `next_sample`).
    down_wide: Halfband<1>,
    down_steep: Halfband<3>,
}

/// Samples between two moves of the drift: 16 at 44.1 kHz, the same 0.36 ms
/// at any rate. One move is a few thousandths of a cent.
const DRIFT_UPDATE_INTERVAL: u32 = crate::every(16);
// ±3 cents = 2^(3/1200) - 1 ≈ 0.001731
const DRIFT_AMOUNT: f32 = 0.001731;
/// How far a stretch of the walk can end from the note, as a share of
/// `DRIFT_AMOUNT`: 2.07 cents. Each end is the mean of two draws, so most
/// fall well inside it, and the walk between them sits 0.73 cents rms from
/// the note: what the drift it replaces measured (2.1 cents at its furthest,
/// 0.7 rms).
const DRIFT_REACH: f32 = 0.689;
/// A stretch takes between 0.4 and 0.9 s.
const DRIFT_SHORTEST: f32 = 0.4;
const DRIFT_SPREAD: f32 = 0.5;

/// Wrap value to [0, 1).
#[inline]
fn fmod_1(x: f32) -> f32 {
    let r = x - math::floor(x);
    if r < 0.0 {
        r + 1.0
    } else {
        r
    }
}

/// PolyBLEP residual for anti-aliased waveforms.
/// `t` is the phase position relative to a discontinuity (0.0 at the edge),
/// `dt` is the phase increment per sample.
#[inline]
fn polyblep(t: f32, dt: f32) -> f32 {
    if t < dt {
        // t/dt is in [0, 1)
        let t = t / dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        // (t-1)/dt is in (-1, 0]
        let t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

/// PolyBLAMP: what `polyblep` is to a jump, for a corner. The residual of a
/// slope that changes by one a sample at phase 0, to be scaled by how much
/// it changes.
#[inline]
fn polyblamp(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = 1.0 - t / dt;
        x * x * x * (1.0 / 6.0)
    } else if t > 1.0 - dt {
        let x = 1.0 + (t - 1.0) / dt;
        x * x * x * (1.0 / 6.0)
    } else {
        0.0
    }
}

impl Oscillator {
    pub fn new(waveform: Waveform, sample_rate: f32) -> Self {
        Self {
            phase: 0.0,
            freq: 440.0,
            waveform,
            sample_rate,
            phase_inc: 440.0 / sample_rate,
            drift_value: 0.0,
            drift_counter: 0,
            drift_rng: Rng::new(42),
            drift_enabled: true,
            drift_from: 0.0,
            drift_to: 0.0,
            drift_len: 0,
            drift_pos: 0,
            drift_reach: DRIFT_REACH,
            down_wide: Halfband::new(),
            down_steep: Halfband::new(),
        }
    }

    pub fn set_frequency(&mut self, freq: f32) {
        self.freq = freq;
        self.update_phase_inc();
    }

    pub fn set_waveform(&mut self, waveform: Waveform) {
        self.waveform = waveform;
    }

    pub fn set_drift_enabled(&mut self, enabled: bool) {
        self.drift_enabled = enabled;
    }

    pub fn set_drift_seed(&mut self, seed: u32) {
        self.drift_rng = Rng::new(seed);
    }

    /// Begin the drift `seed` describes somewhere along its walk instead of on
    /// the note, reaching `more` times as far as it does by itself: what a
    /// voice gives each oscillator of each note, so that a short note is not
    /// still at the start of the walk (50 ms in, it had moved 0.015 cents)
    /// and no two notes bend along the same curve; and what an instrument
    /// with `analog` gives it again with a seed of the voice's own and more
    /// reach, so that two voices do not walk the same path. Nothing happens
    /// on an oscillator whose drift is off.
    pub fn start_drift(&mut self, seed: u32, more: f32) {
        if !self.drift_enabled {
            return;
        }
        let mut rng = Rng::new(seed);
        rng.next_u32();
        rng.next_u32();
        self.drift_reach = DRIFT_REACH * more;
        self.drift_from = 0.5 * (rng.next_bipolar() + rng.next_bipolar()) * self.drift_reach;
        self.drift_to = 0.5 * (rng.next_bipolar() + rng.next_bipolar()) * self.drift_reach;
        let secs = DRIFT_SHORTEST + DRIFT_SPREAD * rng.next_f32();
        self.drift_len = ((secs * self.sample_rate) as u32).max(DRIFT_UPDATE_INTERVAL);
        let steps = self.drift_len / DRIFT_UPDATE_INTERVAL;
        self.drift_pos = (rng.next_f32() * steps as f32) as u32 * DRIFT_UPDATE_INTERVAL;
        self.drift_counter = 0;
        let t = self.drift_pos as f32 / self.drift_len as f32;
        self.drift_value = self.drift_from + (self.drift_to - self.drift_from) * t * t * (3.0 - 2.0 * t);
        self.drift_rng = rng;
        self.update_phase_inc();
    }

    /// The drift back to its own reach after [`start_drift`](Self::start_drift)
    /// gave it more. The stretch it is on ends where it was going (under a
    /// second away), so the pitch does not step; every end after that is
    /// within the usual reach.
    pub fn calm_drift(&mut self) {
        self.drift_reach = DRIFT_REACH;
    }

    /// How many times its own reach the drift has: 1 unless `start_drift`
    /// gave it more.
    pub fn drift_more(&self) -> f32 {
        self.drift_reach / DRIFT_REACH
    }

    fn update_phase_inc(&mut self) {
        let drift_mult = if self.drift_enabled { 1.0 + self.drift_value * DRIFT_AMOUNT } else { 1.0 };
        self.phase_inc = (self.freq * drift_mult) / self.sample_rate;
    }

    /// The drift: a slow walk of the pitch around the note, a few cents
    /// wide, as an analog oscillator's is.
    ///
    /// It walks from one random place to the next in a smooth curve, each
    /// stretch 0.4 to 0.9 s long, and the pitch follows every 0.36 ms. It
    /// used to be drawn again every 11.6 ms and held between: the same reach,
    /// but 77% of its movement was faster than 2 Hz, each move was up to 1.4
    /// cents at once, and on a sine it stood as noise 38 dB under the note
    /// from 8 to 60 Hz either side of it -- a grain on the note, where two
    /// analog oscillators beat slowly against each other.
    fn update_drift(&mut self) {
        self.drift_counter += 1;
        if self.drift_counter >= DRIFT_UPDATE_INTERVAL {
            self.drift_counter = 0;
            self.drift_pos += DRIFT_UPDATE_INTERVAL;
            if self.drift_pos >= self.drift_len {
                self.drift_from = self.drift_to;
                let end = 0.5 * (self.drift_rng.next_bipolar() + self.drift_rng.next_bipolar());
                self.drift_to = end * self.drift_reach;
                let secs = DRIFT_SHORTEST + DRIFT_SPREAD * self.drift_rng.next_f32();
                self.drift_len = ((secs * self.sample_rate) as u32).max(DRIFT_UPDATE_INTERVAL);
                self.drift_pos = 0;
            }
            // A smooth step from one end to the other: no corner where two
            // stretches meet.
            let t = self.drift_pos as f32 / self.drift_len as f32;
            self.drift_value = self.drift_from + (self.drift_to - self.drift_from) * t * t * (3.0 - 2.0 * t);
            self.update_phase_inc();
        }
    }

    /// The next sample. Every waveform with an edge or a corner is made at
    /// four times the sample rate and filtered down.
    ///
    /// A polyBLEP rounds an edge over the two samples either side of it,
    /// which is a gentle lowpass and not a steep one: at the sample rate
    /// itself it let a saw at 880 Hz fold to -55 dBc under 10 kHz (-38 dBc
    /// at 7 kHz) and took 6.5 dB off its harmonics at 20 kHz, and the
    /// triangle had nothing at all (-34 dBc under a high note). At four
    /// times the rate the same two-sample rounding is a quarter as wide: what
    /// folds lands -96 dBc under 10 kHz at 880 Hz and the top of the band
    /// loses 0.8 dB. The halfbands add a sample and a half of delay, and
    /// ring past each edge on one side (their phase is not linear): a saw or
    /// a square is as loud as it was, to 0.13 dB, and peaks about 3 dB
    /// higher (1.37 for a saw, 1.4 for a square, 1.66 for a square at
    /// 7 kHz, where the old ones peaked at 1). A sine
    /// has no harmonics to fold and is made as it always was, bit for bit.
    pub fn next_sample(&mut self) -> f32 {
        self.next_sample_with_pm(0.0)
    }

    /// Generate sample with phase modulation (for FM synthesis).
    pub fn next_sample_with_pm(&mut self, phase_mod: f32) -> f32 {
        let out =
            if self.waveform == Waveform::Sine { self.compute_sample(phase_mod) } else { self.oversampled(phase_mod) };
        self.advance_phase();
        if self.drift_enabled {
            self.update_drift();
        }
        out
    }

    /// The next sample made at the sample rate itself, with the two-point
    /// polyBLEP alone: for a hard sync, whose own smoothing of the reset is
    /// worked out around this one's.
    pub fn next_sample_plain(&mut self) -> f32 {
        let out = self.compute_sample(0.0);
        self.advance_phase();
        if self.drift_enabled {
            self.update_drift();
        }
        out
    }

    /// Four samples a quarter of a step apart from the phase, and the one
    /// they become.
    #[inline]
    fn oversampled(&mut self, phase_mod: f32) -> f32 {
        let dt = self.phase_inc * 0.25;
        let mut p = self.phase + phase_mod / math::TWO_PI;
        let mut four = [0.0f32; 4];
        for v in four.iter_mut() {
            p -= math::floor(p);
            *v = self.wave(p, dt);
            p += dt;
        }
        let a = self.down_wide.down(&WIDE, four[0], four[1]);
        let b = self.down_wide.down(&WIDE, four[2], four[3]);
        self.down_steep.down(&STEEP, a, b)
    }

    fn advance_phase(&mut self) {
        self.phase += self.phase_inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        if self.phase < 0.0 {
            self.phase += 1.0;
        }
    }

    fn compute_sample(&self, phase_mod: f32) -> f32 {
        // phase_mod is in radians; convert to normalized phase offset
        let pm_offset = phase_mod / math::TWO_PI;
        let mut p = self.phase + pm_offset;
        p = p - math::floor(p); // wrap to [0, 1)
        if p < 0.0 {
            p += 1.0;
        }
        if self.waveform == Waveform::Triangle {
            // At the rate itself the triangle is the plain one it was.
            return self.naive_at(p);
        }
        self.wave(p, self.phase_inc)
    }

    /// The waveform at phase `p` (0..1) when the phase moves `dt` a sample,
    /// its edges rounded over a sample either side and its corners too.
    #[inline]
    fn wave(&self, p: f32, dt: f32) -> f32 {
        match self.waveform {
            Waveform::Sine => math::sin(p * math::TWO_PI),
            Waveform::Saw => {
                let naive = 2.0 * p - 1.0;
                naive - polyblep(p, dt)
            }
            Waveform::Square => {
                let naive = if p < 0.5 { 1.0 } else { -1.0 };
                // Rising edge at p=0, falling edge at p=0.5
                naive + polyblep(p, dt) - polyblep(fmod_1(p + 0.5), dt)
            }
            Waveform::Triangle => {
                let naive = if p < 0.25 {
                    p * 4.0
                } else if p < 0.75 {
                    2.0 - p * 4.0
                } else {
                    p * 4.0 - 4.0
                };
                // The slope is 4 a cycle and turns round at a quarter and at
                // three quarters: a change of 8 dt a sample each time.
                naive - 8.0 * dt * (polyblamp(fmod_1(p + 0.75), dt) - polyblamp(fmod_1(p + 0.25), dt))
            }
            Waveform::Pulse(duty) => {
                let naive = if p < duty { 1.0 } else { -1.0 };
                // Rising edge at p=0, falling edge at p=duty. A duty other
                // than a half spends longer on one side, which averages to
                // 2*duty - 1 rather than zero; that offset is taken back out.
                naive + polyblep(p, dt) - polyblep(fmod_1(p + 1.0 - duty), dt) - (2.0 * duty - 1.0)
            }
        }
    }

    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// How far the phase moves each sample, drift included.
    pub fn phase_inc(&self) -> f32 {
        self.phase_inc
    }

    /// Put the phase anywhere in the cycle: what a hard sync does when the
    /// master starts a cycle of its own.
    pub fn set_phase(&mut self, phase: f32) {
        self.phase = fmod_1(phase);
    }

    /// The waveform at a phase with nothing band-limiting it: the value either
    /// side of a jump the caller is about to smooth over itself.
    pub fn naive_at(&self, p: f32) -> f32 {
        match self.waveform {
            Waveform::Sine => math::sin(p * math::TWO_PI),
            Waveform::Saw => 2.0 * p - 1.0,
            Waveform::Square => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            Waveform::Triangle => {
                if p < 0.25 {
                    p * 4.0
                } else if p < 0.75 {
                    2.0 - p * 4.0
                } else {
                    p * 4.0 - 4.0
                }
            }
            Waveform::Pulse(duty) => {
                if p < duty {
                    1.0
                } else {
                    -1.0
                }
            }
        }
    }

    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.drift_value = 0.0;
        self.drift_counter = 0;
        // The walk starts again from the note itself.
        self.drift_from = 0.0;
        self.drift_to = 0.0;
        self.drift_len = 0;
        self.drift_pos = 0;
        self.drift_reach = DRIFT_REACH;
        self.down_wide.reset();
        self.down_steep.reset();
    }

    /// Back to the start of the cycle, keeping the drift where it is: the
    /// pitch carries on moving as it was, only the phase lines up.
    pub fn reset_phase(&mut self) {
        self.phase = 0.0;
    }
}
