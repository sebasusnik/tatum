use crate::primitives::lfo::Lfo;
use crate::SAMPLE_RATE;

/// Simple chorus using a modulated delay line with cubic Hermite interpolation.
///
/// Stereo by way of one delay line per channel reading opposite sides of the
/// same LFO: when the left tap is long the right one is short. A single line
/// shared by both channels is not a chorus at all — with L == R it is a comb,
/// nulls every 40 Hz at a 25 ms tap, and it leaves the two channels identical.
/// Delay-line sweep, in samples at 44.1 kHz (5 ms), and how fast it sweeps.
pub const DEPTH_SAMPLES: f32 = 220.0;

/// The sweep in samples at the engine's rate: the same 5 ms. It was 220
/// samples at any rate, so the wet copy was detuned by 64 cents at 44.1 kHz,
/// 87 at 32 kHz and 126 at 22.05 kHz.
pub fn depth_samples() -> f32 {
    if SAMPLE_RATE == 44100.0 {
        DEPTH_SAMPLES
    } else {
        DEPTH_SAMPLES * SAMPLE_RATE / 44100.0
    }
}
pub const LFO_HZ: f32 = 1.2;

/// How far the wet copy is detuned at the steepest point of the sweep.
///
/// Reading a delay line whose length is moving is a resampling: the copy comes
/// out pitch-shifted by the rate of change, which is Doppler. With the values
/// above that is about 3.8%, or 64 cents — a lot for a chorus, and the reason
/// the wet copy beats audibly against the dry one.
///
/// The beat is at `f * detune`, so it scales with the note. Below a few
/// hundred Hz it is width; by the time the note is around C5 the beat has
/// crossed ~20 Hz and the ear stops hearing two tones and starts hearing
/// roughness. `ROUGHNESS_ABOVE_HZ` is where that happens.
pub fn max_detune_ratio() -> f32 {
    depth_samples() * 2.0 * core::f32::consts::PI * LFO_HZ / SAMPLE_RATE
}

/// The lowest fundamental whose chorus beat lands in the roughness band.
pub fn roughness_above_hz() -> f32 {
    20.0 / max_detune_ratio()
}

/// The node's `rate=`, `depth=` and `delay=` when none is written: what the
/// chorus has always done.
pub const DEPTH_MS: f32 = 5.0;
pub const DELAY_MS: f32 = 25.0;

/// The tap's resting place in samples at the engine's rate: 1100 at 44.1 kHz.
fn base_samples() -> f32 {
    if SAMPLE_RATE == 44100.0 {
        1100.0
    } else {
        1100.0 * SAMPLE_RATE / 44100.0
    }
}

/// The steepest detune of a chorus with this rate and sweep, as a ratio: the
/// default's [`max_detune_ratio`] scaled, so the default is that number itself.
pub fn detune_ratio(rate_hz: f32, depth_ms: f32) -> f32 {
    max_detune_ratio() * (rate_hz / LFO_HZ) * (depth_ms / DEPTH_MS)
}

/// Where the bucket-brigade character puts the wet path's lowpass: wide open
/// (18 kHz) as the amount leaves 0, 10.4 kHz at a half, 6 kHz at 1, and never
/// past 0.45 of the engine's rate.
pub fn bbd_lowpass_hz(amount: f32) -> f32 {
    let hz = 18000.0 * crate::math::pow(1.0 / 3.0, amount);
    hz.min(0.45 * SAMPLE_RATE)
}

/// And its low cut, one pole: 100 Hz at 1, 50 Hz at a half.
pub fn bbd_highpass_hz(amount: f32) -> f32 {
    100.0 * amount
}

/// What a bucket-brigade line does to the copy it carries, one channel of it:
/// a soft ceiling (the compander and the buckets themselves), the
/// reconstruction lowpass, and a little low cut. Both filters are
/// trapezoidal, their corners warped to the engine's rate.
#[derive(Clone, Copy)]
struct Colour {
    // Two-pole lowpass, maximally flat.
    a1: f32,
    a2: f32,
    a3: f32,
    ic1: f32,
    ic2: f32,
    // One-pole highpass.
    hg: f32,
    hs: f32,
}

impl Colour {
    const fn new() -> Self {
        Self { a1: 1.0, a2: 0.0, a3: 0.0, ic1: 0.0, ic2: 0.0, hg: 0.0, hs: 0.0 }
    }

    fn set(&mut self, amount: f32) {
        let tan = |hz: f32| {
            let w = core::f32::consts::PI * hz / SAMPLE_RATE;
            crate::math::sin(w) / crate::math::cos(w)
        };
        let g = tan(bbd_lowpass_hz(amount));
        self.a1 = 1.0 / (1.0 + g * (g + core::f32::consts::SQRT_2));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
        let h = tan(bbd_highpass_hz(amount));
        self.hg = h / (1.0 + h);
    }

    /// `drive` is the amount: `tanh(x * drive) / drive` leaves quiet sound
    /// as it is and never gives more than went in.
    #[inline]
    fn process(&mut self, x: f32, drive: f32) -> f32 {
        let x = crate::math::tanh(x * drive) / drive;
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = crate::math::flush(2.0 * v1 - self.ic1);
        self.ic2 = crate::math::flush(2.0 * v2 - self.ic2);
        let v = (v2 - self.hs) * self.hg;
        let low = v + self.hs;
        self.hs = crate::math::flush(low + v);
        v2 - low
    }

    fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
        self.hs = 0.0;
    }
}

// The line holds the node's longest tap (delay 40 ms + depth 20 ms, 2642
// samples at 44.1 kHz) only up to about 68 kHz of engine rate; above that
// (`TATUM_SAMPLE_RATE` 88200, 96000) the maximum would index past the end.
// The supported rates are 22050, 32000, 44100 (and 48000 fits).
pub struct Chorus {
    buffer: [f32; 4096],
    buffer_r: [f32; 4096],
    write_pos: usize,
    lfo: Lfo,
    base_delay: f32, // in samples (~25ms)
    depth: f32,      // in samples (~5ms)
    /// The sweep as it was asked for; `depth` is this held inside the delay.
    depth_asked: f32,
    pub mix: f32,
    /// The bucket-brigade character, 0 to 1. At 0 the wet copy is the delay
    /// line's own and nothing below runs.
    bbd: f32,
    colour: [Colour; 2],
}

impl Default for Chorus {
    fn default() -> Self {
        Self::new()
    }
}

impl Chorus {
    pub fn new() -> Self {
        let mut lfo = Lfo::new(SAMPLE_RATE);
        lfo.set_rate(LFO_HZ);
        lfo.set_depth(1.0);
        Self {
            buffer: [0.0; 4096],
            buffer_r: [0.0; 4096],
            write_pos: 0,
            lfo,
            base_delay: base_samples(), // ~25ms
            depth: depth_samples(),
            depth_asked: depth_samples(),
            mix: 0.3,
            bbd: 0.0,
            colour: [Colour::new(); 2],
        }
    }

    /// How fast the tap sweeps, in Hz.
    pub fn set_rate(&mut self, hz: f32) {
        self.lfo.set_rate(hz);
    }

    /// How far the tap sweeps each way, in the node's milliseconds: 5 of
    /// them are the 220 samples at 44.1 kHz the chorus has always swept
    /// (4.99 ms), so the default is that to the sample and every other
    /// value is 0.23% short of its name.
    pub fn set_depth_ms(&mut self, ms: f32) {
        self.depth_asked = ms / DEPTH_MS * depth_samples();
        self.fit_depth();
    }

    /// Where the tap rests, in the same milliseconds: 25 are the 1100
    /// samples at 44.1 kHz it has always rested at.
    pub fn set_delay_ms(&mut self, ms: f32) {
        self.base_delay = ms / DELAY_MS * base_samples();
        self.fit_depth();
    }

    /// The sweep never reaches the write head: it stops two samples short of
    /// it, and at the default delay any depth the node takes fits whole.
    fn fit_depth(&mut self) {
        self.depth = self.depth_asked.min(self.base_delay - 2.0).max(0.0);
    }

    /// The bucket-brigade character, 0 (the clean chorus) to 1.
    pub fn set_bbd(&mut self, amount: f32) {
        self.bbd = amount.clamp(0.0, 1.0);
        if self.bbd > 0.0 {
            self.colour[0].set(self.bbd);
            self.colour[1].set(self.bbd);
        }
    }

    #[inline]
    fn tap(buf: &[f32; 4096], write_pos: usize, offset: usize) -> f32 {
        if write_pos >= offset {
            buf[write_pos - offset]
        } else {
            buf[buf.len() - (offset - write_pos)]
        }
    }

    /// Cubic Hermite (Catmull-Rom) read of `buf` at a fractional delay.
    ///
    /// The four points run in the direction the delay grows: from the tap at
    /// `delay_int` towards the older one at `delay_int + 1`. They used to run
    /// the other way, towards the newer sample, so each time the delay crossed
    /// a whole sample the read jumped two samples back; at the sweep's speed
    /// that is hundreds of steps a second, and they sound like a bitcrusher.
    #[inline]
    fn read_interp(buf: &[f32; 4096], write_pos: usize, delay: f32) -> f32 {
        let delay_int = delay as usize;
        let delay_frac = delay - delay_int as f32;
        let s0 = Self::tap(buf, write_pos, delay_int.saturating_sub(1));
        let s1 = Self::tap(buf, write_pos, delay_int);
        let s2 = Self::tap(buf, write_pos, delay_int + 1);
        let s3 = Self::tap(buf, write_pos, delay_int + 2);
        let t = delay_frac;
        let t2 = t * t;
        let t3 = t2 * t;
        s1 + 0.5 * t * (s2 - s0)
            + t2 * (s0 - 2.5 * s1 + 2.0 * s2 - 0.5 * s3)
            + t3 * (-0.5 * s0 + 1.5 * s1 - 1.5 * s2 + 0.5 * s3)
    }

    /// One LFO step per stereo frame; the right tap rides the opposite side of
    /// it, so the two channels decorrelate instead of combing together.
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.buffer[self.write_pos] = l;
        self.buffer_r[self.write_pos] = r;

        let lfo_val = self.lfo.next_sample();
        let dl = self.base_delay + lfo_val * self.depth;
        let dr = self.base_delay - lfo_val * self.depth;
        let mut wl = Self::read_interp(&self.buffer, self.write_pos, dl);
        let mut wr = Self::read_interp(&self.buffer_r, self.write_pos, dr);
        if self.bbd > 0.0 {
            wl = self.colour[0].process(wl, self.bbd);
            wr = self.colour[1].process(wr, self.bbd);
        }

        self.write_pos = (self.write_pos + 1) % self.buffer.len();

        let dry = 1.0 - self.mix;
        (l * dry + wl * self.mix, r * dry + wr * self.mix)
    }

    pub fn set_mix(&mut self, mix: f32) {
        self.mix = mix;
    }

    pub fn process(&mut self, input: f32) -> f32 {
        self.buffer[self.write_pos] = input;

        let lfo_val = self.lfo.next_sample();
        let delay = self.base_delay + lfo_val * self.depth;
        let mut delayed = Self::read_interp(&self.buffer, self.write_pos, delay);
        if self.bbd > 0.0 {
            delayed = self.colour[0].process(delayed, self.bbd);
        }

        self.write_pos = (self.write_pos + 1) % self.buffer.len();

        input * (1.0 - self.mix) + delayed * self.mix
    }

    pub fn reset(&mut self) {
        self.buffer = [0.0; 4096];
        self.buffer_r = [0.0; 4096];
        self.write_pos = 0;
        self.lfo.reset();
        self.colour[0].reset();
        self.colour[1].reset();
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use super::*;

    /// The sweep is a time, so the wet copy's detune is the same at any rate
    /// the engine is built for: 3.76%, 64 cents, by the wave itself. A sine
    /// goes in, and the fastest its wet copy ever turns against it is read
    /// from the copy's phase.
    #[test]
    fn the_wet_copy_is_detuned_by_the_same_64_cents_at_any_rate() {
        let mut c = Chorus::new();
        c.mix = 1.0;
        let hz = 1000.0f64;
        let w = core::f64::consts::TAU * hz / SAMPLE_RATE as f64;
        let n = (SAMPLE_RATE * 2.0) as usize;
        let wet: alloc::vec::Vec<f32> = (0..n).map(|i| c.process(crate::math::sin((w * i as f64) as f32))).collect();
        // The frequency between two rising zero crossings, the highest of them.
        let mut last: Option<f64> = None;
        let mut top = 0.0f64;
        for i in (SAMPLE_RATE as usize / 10)..n - 1 {
            if wet[i] <= 0.0 && wet[i + 1] > 0.0 {
                let at = i as f64 + (wet[i] as f64) / (wet[i] as f64 - wet[i + 1] as f64);
                if let Some(l) = last {
                    top = top.max(SAMPLE_RATE as f64 / (at - l));
                }
                last = Some(at);
            }
        }
        let cents = 1200.0 * (top / hz).log2();
        assert!((cents - 64.0).abs() < 4.0, "the wet copy reaches {cents:.1} cents at {SAMPLE_RATE} Hz");
        assert!((1200.0 * (1.0 + max_detune_ratio() as f64).log2() - 64.0).abs() < 1.5);
    }
}
