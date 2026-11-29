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

pub struct Chorus {
    buffer: [f32; 4096],
    buffer_r: [f32; 4096],
    write_pos: usize,
    lfo: Lfo,
    base_delay: f32, // in samples (~25ms)
    depth: f32,      // in samples (~5ms)
    pub mix: f32,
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
            base_delay: if crate::SAMPLE_RATE == 44100.0 { 1100.0 } else { 1100.0 * crate::SAMPLE_RATE / 44100.0 }, // ~25ms
            depth: depth_samples(),
            mix: 0.3,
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
        let wl = Self::read_interp(&self.buffer, self.write_pos, dl);
        let wr = Self::read_interp(&self.buffer_r, self.write_pos, dr);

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
        let delayed = Self::read_interp(&self.buffer, self.write_pos, delay);

        self.write_pos = (self.write_pos + 1) % self.buffer.len();

        input * (1.0 - self.mix) + delayed * self.mix
    }

    pub fn reset(&mut self) {
        self.buffer = [0.0; 4096];
        self.buffer_r = [0.0; 4096];
        self.write_pos = 0;
        self.lfo.reset();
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
