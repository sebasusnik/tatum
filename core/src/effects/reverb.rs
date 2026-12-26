extern crate alloc;
use alloc::vec;
use alloc::vec::Vec;
use crate::math;

// ─── Pre-Delay ───

const PRE_DELAY_MAX_SAMPLES: usize = crate::at_rate(4411); // 100ms at 44100Hz

struct PreDelay {
    buffer: [f32; PRE_DELAY_MAX_SAMPLES],
    pos: usize,
    delay_samples: usize,
}

impl PreDelay {
    fn new() -> Self {
        Self { buffer: [0.0; PRE_DELAY_MAX_SAMPLES], pos: 0, delay_samples: 0 }
    }

    fn set_delay_ms(&mut self, ms: f32) {
        let samples = (ms * (crate::SAMPLE_RATE / 1000.0)) as usize;
        self.delay_samples = if samples >= PRE_DELAY_MAX_SAMPLES { PRE_DELAY_MAX_SAMPLES - 1 } else { samples };
    }

    fn process(&mut self, input: f32) -> f32 {
        if self.delay_samples == 0 {
            return input;
        }

        self.buffer[self.pos] = input;

        let read_pos = if self.pos >= self.delay_samples {
            self.pos - self.delay_samples
        } else {
            PRE_DELAY_MAX_SAMPLES - (self.delay_samples - self.pos)
        };
        let output = self.buffer[read_pos];

        self.pos += 1;
        if self.pos >= PRE_DELAY_MAX_SAMPLES {
            self.pos = 0;
        }

        output
    }

    fn reset(&mut self) {
        self.buffer = [0.0; PRE_DELAY_MAX_SAMPLES];
        self.pos = 0;
    }
}

// ─── Dattorro Plate Reverb ───
// Based on Dattorro (1997) "Effect Design Part 1: Reverberator and Other Filters"
// Delay lengths scaled from 29761Hz → 44100Hz (×1.4817)

// ─── Helper: FractionalDelay ───

struct FractionalDelay {
    buffer: Vec<f32>,
    pos: usize,
}

impl FractionalDelay {
    fn new(len: usize) -> Self {
        Self { buffer: vec![0.0; len], pos: 0 }
    }

    fn write(&mut self, input: f32) {
        self.buffer[self.pos] = input;
        self.pos += 1;
        if self.pos >= self.buffer.len() {
            self.pos = 0;
        }
    }

    fn read(&self, delay: f32) -> f32 {
        let len = self.buffer.len();
        let delay_int = delay as usize;
        let frac = delay - delay_int as f32;

        let read_pos_0 = if self.pos > delay_int { self.pos - delay_int - 1 } else { len - 1 - (delay_int - self.pos) };
        let read_pos_1 = if read_pos_0 == 0 { len - 1 } else { read_pos_0 - 1 };

        math::lerp(self.buffer[read_pos_0], self.buffer[read_pos_1], frac)
    }

    fn read_at(&self, index: usize) -> f32 {
        let len = self.buffer.len();
        let read_pos = if self.pos > index { self.pos - index - 1 } else { len - 1 - (index - self.pos) };
        self.buffer[read_pos]
    }

    fn reset(&mut self) {
        for s in self.buffer.iter_mut() {
            *s = 0.0;
        }
        self.pos = 0;
    }
}

// ─── Helper: StaticAllpass ───

struct StaticAllpass {
    buffer: Vec<f32>,
    pos: usize,
    gain: f32,
}

impl StaticAllpass {
    fn new(size: usize, gain: f32) -> Self {
        Self { buffer: vec![0.0; size], pos: 0, gain }
    }

    fn process(&mut self, input: f32) -> f32 {
        let buffered = self.buffer[self.pos];
        // Schroeder allpass: v = x + g*v_d ; y = -g*v + v_d = v_d*(1 - g²) - g*x
        let output = buffered * (1.0 - self.gain * self.gain) - input * self.gain;
        self.buffer[self.pos] = input + buffered * self.gain;
        self.pos += 1;
        if self.pos >= self.buffer.len() {
            self.pos = 0;
        }
        output
    }

    fn reset(&mut self) {
        for s in self.buffer.iter_mut() {
            *s = 0.0;
        }
        self.pos = 0;
    }
}

// ─── Helper: ModAllpass ───

const MOD_AP_HEADROOM: usize = 16;

struct ModAllpass {
    buffer: Vec<f32>,
    pos: usize,
    nominal_len: usize,
    gain: f32,
    lfo_phase: f32,
    lfo_phase_inc: f32,
    mod_depth: f32,
}

impl ModAllpass {
    fn new(nominal_len: usize, lfo_rate: f32, mod_depth: f32) -> Self {
        let buf_len = nominal_len + MOD_AP_HEADROOM;
        Self {
            buffer: vec![0.0; buf_len],
            pos: 0,
            nominal_len,
            gain: 0.7,
            lfo_phase: 0.0,
            lfo_phase_inc: lfo_rate / crate::SAMPLE_RATE,
            mod_depth,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let mod_offset = math::sin(self.lfo_phase * math::TWO_PI) * self.mod_depth;
        let delay_f = self.nominal_len as f32 + mod_offset;
        let delay_int = delay_f as usize;
        let frac = delay_f - delay_int as f32;

        let buf_len = self.buffer.len();

        let read_pos_0 = if self.pos >= delay_int { self.pos - delay_int } else { buf_len - (delay_int - self.pos) };
        let read_pos_1 = if read_pos_0 == 0 { buf_len - 1 } else { read_pos_0 - 1 };

        let buffered = math::lerp(self.buffer[read_pos_0], self.buffer[read_pos_1], frac);
        let output = buffered * (1.0 - self.gain * self.gain) - input * self.gain;
        self.buffer[self.pos] = input + buffered * self.gain;

        self.pos += 1;
        if self.pos >= buf_len {
            self.pos = 0;
        }

        self.lfo_phase += self.lfo_phase_inc;
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= 1.0;
        }

        output
    }

    fn reset(&mut self) {
        for s in self.buffer.iter_mut() {
            *s = 0.0;
        }
        self.pos = 0;
    }
}

// ─── Dattorro Plate Reverb ───

// Input diffusion allpass lengths (scaled from 29761Hz to 44100Hz)
const DATTORRO_INPUT_AP: [usize; 4] =
    [crate::at_rate(311), crate::at_rate(234), crate::at_rate(831), crate::at_rate(607)];

// Tank delay line lengths
const DATTORRO_DELAY_L: [usize; 2] = [crate::at_rate(3163), crate::at_rate(3289)];
const DATTORRO_DELAY_R: [usize; 2] = [crate::at_rate(3187), crate::at_rate(3533)];

// Modulated allpass lengths
const DATTORRO_MOD_AP_L: usize = crate::at_rate(1800);
const DATTORRO_MOD_AP_R: usize = crate::at_rate(2053);

// Static tank allpass lengths
const DATTORRO_STATIC_AP_L: usize = crate::at_rate(2389);
const DATTORRO_STATIC_AP_R: usize = crate::at_rate(1973);

pub struct DattorroReverb {
    pre_delay: PreDelay,
    // Input diffusion
    diff: [StaticAllpass; 4],
    // Tank L
    delay_l: [FractionalDelay; 2],
    mod_ap_l: ModAllpass,
    lp_l: f32, // one-pole LP state
    static_ap_l: StaticAllpass,
    // Tank R
    delay_r: [FractionalDelay; 2],
    mod_ap_r: ModAllpass,
    lp_r: f32,
    static_ap_r: StaticAllpass,
    // Cross-feedback
    feedback_l: f32,
    feedback_r: f32,
    // Parameters
    decay: f32,
    damping: f32,
    mix: f32,
}

impl DattorroReverb {
    pub fn new(_sample_rate: f32) -> Self {
        Self {
            pre_delay: PreDelay::new(),
            diff: [
                StaticAllpass::new(DATTORRO_INPUT_AP[0], 0.75),
                StaticAllpass::new(DATTORRO_INPUT_AP[1], 0.75),
                StaticAllpass::new(DATTORRO_INPUT_AP[2], 0.625),
                StaticAllpass::new(DATTORRO_INPUT_AP[3], 0.625),
            ],
            delay_l: [FractionalDelay::new(DATTORRO_DELAY_L[0]), FractionalDelay::new(DATTORRO_DELAY_L[1])],
            mod_ap_l: ModAllpass::new(DATTORRO_MOD_AP_L, 0.1, 8.0),
            lp_l: 0.0,
            static_ap_l: StaticAllpass::new(DATTORRO_STATIC_AP_L, 0.5),
            delay_r: [FractionalDelay::new(DATTORRO_DELAY_R[0]), FractionalDelay::new(DATTORRO_DELAY_R[1])],
            mod_ap_r: ModAllpass::new(DATTORRO_MOD_AP_R, 0.143, 8.0),
            lp_r: 0.0,
            static_ap_r: StaticAllpass::new(DATTORRO_STATIC_AP_R, 0.5),
            feedback_l: 0.0,
            feedback_r: 0.0,
            decay: 0.7,
            damping: 0.5,
            mix: 0.3,
        }
    }

    pub fn set_room_size(&mut self, size: f32) {
        self.decay = math::clamp(size, 0.0, 1.0) * 0.5 + 0.45; // 0.45..0.95
    }

    pub fn set_damping(&mut self, damp: f32) {
        self.damping = math::clamp(damp, 0.0, 1.0);
    }

    pub fn set_mix(&mut self, mix: f32) {
        self.mix = math::clamp(mix, 0.0, 1.0);
    }

    pub fn set_pre_delay(&mut self, ms: f32) {
        self.pre_delay.set_delay_ms(ms);
    }

    pub fn process_stereo_in(&mut self, input_l: f32, input_r: f32) -> (f32, f32) {
        let mono = (input_l + input_r) * 0.5;
        let pd = self.pre_delay.process(mono);

        // Input diffusion
        let mut x = pd;
        for ap in &mut self.diff {
            x = ap.process(x);
        }

        let damp_coeff = self.damping * 0.4 + 0.1;

        // Tank L: feedback from R → delay1 → mod_allpass → LP → delay2 → static_allpass
        let tank_in_l = x + self.feedback_r * self.decay;
        self.delay_l[0].write(tank_in_l);
        let d1_l = self.delay_l[0].read((DATTORRO_DELAY_L[0] - 1) as f32);
        let ma_l = self.mod_ap_l.process(d1_l);
        self.lp_l = ma_l * (1.0 - damp_coeff) + self.lp_l * damp_coeff;
        let lp_out_l = self.lp_l * self.decay;
        self.delay_l[1].write(lp_out_l);
        let d2_l = self.delay_l[1].read((DATTORRO_DELAY_L[1] - 1) as f32);
        let tank_out_l = self.static_ap_l.process(d2_l);
        self.feedback_l = tank_out_l;

        // Tank R: feedback from L → delay1 → mod_allpass → LP → delay2 → static_allpass
        let tank_in_r = x + self.feedback_l * self.decay;
        self.delay_r[0].write(tank_in_r);
        let d1_r = self.delay_r[0].read((DATTORRO_DELAY_R[0] - 1) as f32);
        let ma_r = self.mod_ap_r.process(d1_r);
        self.lp_r = ma_r * (1.0 - damp_coeff) + self.lp_r * damp_coeff;
        let lp_out_r = self.lp_r * self.decay;
        self.delay_r[1].write(lp_out_r);
        let d2_r = self.delay_r[1].read((DATTORRO_DELAY_R[1] - 1) as f32);
        let tank_out_r = self.static_ap_r.process(d2_r);
        self.feedback_r = tank_out_r;

        // Output: cross-channel taps for stereo width
        // L output taps from R tank, R output taps from L tank
        let tap_l = self.delay_r[0].read_at(const { crate::at_rate(266) })
            + self.delay_r[0].read_at(const { crate::at_rate(1913) })
            - self.delay_r[1].read_at(const { crate::at_rate(1066) })
            + self.delay_l[1].read_at(const { crate::at_rate(353) });
        let tap_r = self.delay_l[0].read_at(const { crate::at_rate(266) })
            + self.delay_l[0].read_at(const { crate::at_rate(1913) })
            - self.delay_l[1].read_at(const { crate::at_rate(1066) })
            + self.delay_r[1].read_at(const { crate::at_rate(353) });

        let wet_l = tap_l * 0.3;
        let wet_r = tap_r * 0.3;

        let dry = 1.0 - self.mix;
        let wet = self.mix;
        (input_l * dry + wet_l * wet, input_r * dry + wet_r * wet)
    }

    pub fn process_stereo(&mut self, input: f32) -> (f32, f32) {
        self.process_stereo_in(input, input)
    }

    pub fn process(&mut self, input: f32) -> f32 {
        let (l, r) = self.process_stereo(input);
        (l + r) * 0.5
    }

    pub fn reset(&mut self) {
        self.pre_delay.reset();
        for ap in &mut self.diff {
            ap.reset();
        }
        for d in &mut self.delay_l {
            d.reset();
        }
        for d in &mut self.delay_r {
            d.reset();
        }
        self.mod_ap_l.reset();
        self.mod_ap_r.reset();
        self.static_ap_l.reset();
        self.static_ap_r.reset();
        self.lp_l = 0.0;
        self.lp_r = 0.0;
        self.feedback_l = 0.0;
        self.feedback_r = 0.0;
    }
}

// ─── Tests ───

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pre_delay_bypass() {
        let mut pd = PreDelay::new();
        // 0ms delay → returns input immediately
        pd.set_delay_ms(0.0);
        assert!((pd.process(1.0) - 1.0).abs() < 0.0001);
        assert!((pd.process(0.5) - 0.5).abs() < 0.0001);
        assert!((pd.process(0.0) - 0.0).abs() < 0.0001);
    }

    #[test]
    fn test_pre_delay_impulse() {
        let mut pd = PreDelay::new();
        pd.set_delay_ms(20.0); // ~882 samples

        let delay_samples = (20.0 * crate::SAMPLE_RATE / 1000.0) as usize; // 882 at 44.1 kHz

        // Feed impulse then silence
        let _ = pd.process(1.0);
        for _ in 1..delay_samples {
            let out = pd.process(0.0);
            assert!(out.abs() < 0.0001, "Should be silent before delay");
        }
        // At the delay point, impulse should appear
        let out = pd.process(0.0);
        assert!((out - 1.0).abs() < 0.0001, "Impulse should appear after {} samples, got {}", delay_samples, out);
    }
}
