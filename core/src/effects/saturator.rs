//! A `tanh`: the wave rounded off as it gets loud.
//!
//! It runs at four times the sample rate. A `tanh` driven hard makes
//! harmonics far past the top of the band, and made at the sample rate they
//! fold back as tones that are no harmonic of anything: -23 dBc from a sine
//! at 5 kHz at drive 3, -15 dBc at drive 10. Made at four times the rate and
//! filtered down they are 60 dB lower.

use crate::math;
use crate::primitives::halfband::Shaped;

pub struct Saturator {
    drive: f32,
    inv_tanh_drive: f32, // 1.0 / tanh(drive)
    /// Left (or the only channel) and right.
    channels: [Shaped; 2],
}

impl Saturator {
    pub fn new(drive: f32) -> Self {
        let d = if drive < 0.1 { 0.1 } else { drive };
        Self { drive: d, inv_tanh_drive: 1.0 / math::tanh(d), channels: [Shaped::new(); 2] }
    }

    pub fn set_drive(&mut self, drive: f32) {
        self.drive = if drive < 0.1 { 0.1 } else { drive };
        self.inv_tanh_drive = 1.0 / math::tanh(self.drive);
    }

    /// output = tanh(input * drive) / tanh(drive)
    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        let drive = self.drive;
        self.channels[0].run(input, |x| math::tanh(x * drive)) * self.inv_tanh_drive
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let drive = self.drive;
        let l = self.channels[0].run(l, |x| math::tanh(x * drive));
        let r = self.channels[1].run(r, |x| math::tanh(x * drive));
        (l * self.inv_tanh_drive, r * self.inv_tanh_drive)
    }

    /// What `process_stereo` was last given, as late as what it returned:
    /// what a dry/wet blend takes for the dry.
    #[inline]
    pub fn dry_stereo(&mut self) -> (f32, f32) {
        (self.channels[0].dry(), self.channels[1].dry())
    }

    pub fn reset(&mut self) {
        self.channels = [Shaped::new(); 2];
    }
}
