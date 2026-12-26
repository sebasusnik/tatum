use crate::math;

pub struct Compressor {
    gain: f32,
    threshold: f32,
    ratio: f32,
    attack_coeff: f32,
    release_coeff: f32,
    makeup_gain: f32,
    sample_rate: f32,
}

impl Compressor {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            gain: 1.0,
            threshold: math::db_to_linear(-3.0), // ~0.7
            ratio: 3.0,
            attack_coeff: math::exp(-1.0 / (0.020 * sample_rate)),
            release_coeff: math::exp(-1.0 / (0.1 * sample_rate)),
            makeup_gain: 1.0,
            sample_rate,
        }
    }

    // The ranges below are the node table's (`nodes::NODES`, "compressor").
    // They were tighter here -- threshold from -40 dB, attack 0.1..100 ms,
    // release 10..500 ms -- so `attack=300` played 100 ms, `release=1500`
    // played 500 and a threshold of -50 dB played -40, without a word.

    pub fn set_threshold(&mut self, db: f32) {
        let db = math::clamp(db, -60.0, 0.0);
        self.threshold = math::db_to_linear(db);
    }

    pub fn set_ratio(&mut self, ratio: f32) {
        self.ratio = math::clamp(ratio, 1.0, 20.0);
    }

    pub fn set_attack(&mut self, ms: f32) {
        // At 0 the coefficient is 0: the gain is on the peak in one sample.
        let ms = math::clamp(ms, 0.0, 500.0);
        self.attack_coeff = math::exp(-1.0 / (ms * 0.001 * self.sample_rate));
    }

    pub fn set_release(&mut self, ms: f32) {
        let ms = math::clamp(ms, 1.0, 2000.0);
        self.release_coeff = math::exp(-1.0 / (ms * 0.001 * self.sample_rate));
    }

    pub fn set_makeup(&mut self, gain: f32) {
        self.makeup_gain = math::clamp(gain, 0.0, 6.0);
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        // Stereo-linked peak detection
        let abs_l = math::abs(l);
        let abs_r = math::abs(r);
        let peak = if abs_l > abs_r { abs_l } else { abs_r };

        // Gain computation in linear domain (equivalent to dB-domain ratio)
        let target_gain = if peak > self.threshold {
            // target = (threshold / peak)^(1 - 1/ratio)
            let reduction = self.threshold / peak;
            math::pow(reduction, 1.0 - 1.0 / self.ratio)
        } else {
            1.0
        };

        // Smoothing: attack when compressing more, release when compressing less
        if target_gain < self.gain {
            self.gain = self.attack_coeff * self.gain + (1.0 - self.attack_coeff) * target_gain;
        } else {
            self.gain = self.release_coeff * self.gain + (1.0 - self.release_coeff) * target_gain;
        }

        (l * self.gain * self.makeup_gain, r * self.gain * self.makeup_gain)
    }

    pub fn reset(&mut self) {
        self.gain = 1.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SAMPLE_RATE;

    /// Milliseconds the gain takes to cover 63% of the way after the input
    /// steps over the threshold (`attack`) or back under it.
    fn time_ms(c: &mut Compressor, attack: bool) -> f32 {
        let (loud, quiet) = (0.9, 0.001);
        let settle = (SAMPLE_RATE * 12.0) as usize;
        let level = |c: &mut Compressor, x: f32| c.process_stereo(x, x).0 / x;
        let (from, to) = if attack { (quiet, loud) } else { (loud, quiet) };
        let mut start = 1.0;
        for _ in 0..settle {
            start = level(c, from);
        }
        let mut probe = Compressor::new(SAMPLE_RATE);
        probe.threshold = c.threshold;
        probe.ratio = c.ratio;
        let mut end = 1.0;
        for _ in 0..settle {
            end = level(&mut probe, to);
        }
        // The first sample at or past 63% of the way: an instant attack reads 0.
        for i in 0..settle {
            let g = level(c, to);
            if (g - start) / (end - start) >= 1.0 - (-1.0f32).exp() {
                return i as f32 * 1000.0 / SAMPLE_RATE;
            }
        }
        f32::MAX
    }

    #[test]
    fn attack_release_and_threshold_play_what_the_node_table_allows() {
        let table = crate::nodes::lookup("compressor").unwrap();
        let range = |name: &str| {
            let a = table.positional.iter().chain(table.named).find(|a| a.name == name).unwrap();
            (a.min, a.max)
        };
        for (name, attack) in [("attack", true), ("release", false)] {
            let (min, max) = range(name);
            for ms in [min, 20.0, 100.0, 300.0, max] {
                let mut c = Compressor::new(SAMPLE_RATE);
                c.set_threshold(-20.0);
                // The other one out of the way.
                if attack {
                    c.set_attack(ms);
                } else {
                    c.set_attack(0.0);
                    c.set_release(ms);
                }
                let got = time_ms(&mut c, attack);
                assert!(
                    (got - ms).abs() <= ms * 0.1 + 0.2,
                    "{name}={ms} ms plays {got} ms (the table allows {min}..{max})"
                );
            }
        }
        // The threshold: a steady tone well over it comes out `over / ratio` over it.
        let (min, max) = range("threshold");
        for db in [min, -50.0, -20.0, max] {
            let mut c = Compressor::new(SAMPLE_RATE);
            c.set_threshold(db);
            c.set_ratio(20.0);
            let x = 1.0;
            let mut y = 0.0;
            for _ in 0..(SAMPLE_RATE as usize) {
                y = c.process_stereo(x, x).0;
            }
            let want = db + (0.0 - db) / 20.0;
            let got = 20.0 * crate::math::log10(y);
            assert!((got - want).abs() < 0.2, "threshold {db} dB: a 0 dB tone comes out at {got} dB, not {want}");
        }
    }
}
