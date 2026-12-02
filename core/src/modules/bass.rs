use crate::math;
use crate::primitives::oscillator::{Oscillator, Waveform};
use crate::primitives::envelope::Envelope;
use crate::primitives::filter::LadderFilter;
use crate::primitives::lfo::{LfoWaveform, LfoSyncMode, LfoTarget, ModulationRouter};
use crate::analog::{self, Walk};
use crate::{Module, SAMPLE_RATE};

/// What the `bass` voice's variations are drawn from.
const ANALOG_SEED: u32 = 0x4241_5353;

#[inline]
fn semitone_ratio(semitones: f32) -> f32 {
    math::pow2(semitones / 12.0)
}

/// `lfo_depth 1.0` sweeps the cutoff this many octaves either way.
pub const LFO_CUTOFF_OCTAVES: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BassParam {
    Cutoff,
    CutoffEnv,
    Resonance,
    Glide,
    Attack,
    LfoRate,
    LfoDepth,
    LfoWaveform,
    LfoTarget,
    LfoSync,
    Osc2Pitch,
    Osc3Pitch,
    Osc1Wave,
    Osc2Wave,
    Osc3Wave,
    Decay,
    Sustain,
    Release,
    Keytrack,
    VibratoRate,
    VibratoDepth,
    VelEnv,
    Analog,
}

pub struct BassModule {
    oscs: [Oscillator; 3],
    /// Semitones, fractions included: `osc2_pitch 0.3st` is a detune. These
    /// used to be whole semitones cut with `as i8`, which dropped every
    /// fraction and truncated toward zero -- `0.288st` played at 0 and
    /// `11.92st` at 11, a major seventh instead of the octave.
    osc_pitch_offsets: [f32; 3],
    amp_env: Envelope,
    filter_env: Envelope,
    filter: LadderFilter,
    // Glide
    current_freq: f32,
    target_freq: f32,
    glide_rate: f32, // 0-1, higher = faster glide
    // Filter params
    cutoff_base: f32,
    cutoff_env_amount: f32,
    resonance: f32,
    keytrack: f32,
    vel_env: f32, // velocity-to-filter-envelope scaling (0=none, 1=full)
    // State
    velocity: f32,
    /// The velocity the voice plays at, gliding to `velocity` over a few ms.
    /// A slide or a legato note keeps the envelope running, so a new
    /// velocity taken at once is a step in level and in filter depth: a click
    /// on every accent change in a 303 line.
    vel_now: f32,
    vel_coef: f32,
    // LFO
    lfo_router: ModulationRouter,
    // Pitch bend (set by engine)
    pub pitch_bend_ratio: f32,
    // Vibrato
    vibrato_phase: f32,
    vibrato_rate: f32,
    vibrato_depth: f32,
    vibrato_delay: f32,
    vibrato_onset: f32,
    /// `analog`, 0 to 1 ([`crate::analog`]). A bass is one voice, so there
    /// is no voice for it to differ from: what it has is its three
    /// oscillators a hair off each other, walks on the cutoff and the level,
    /// a drift that reaches further, and notes that are not all alike.
    analog: f32,
    analog_count: u32,
    analog_hits: u32,
    /// Each oscillator's tuning as a ratio, the cutoff's walk as one, the
    /// note's level, the gain now and what it moves by a sample. As built,
    /// all of it does nothing.
    tune: [f32; 3],
    cut: f32,
    level: f32,
    amp: f32,
    amp_step: f32,
    cut_walk: Walk,
    loud_walk: Walk,
}

impl Default for BassModule {
    fn default() -> Self {
        Self::new()
    }
}

impl BassModule {
    /// True when nothing is sounding and nothing is still releasing. A track
    /// whose level is 0 and whose instrument is idle is skipped whole by the
    /// song engine: no voices, no insert chain, no mix. That is what makes a
    /// rig of muted voices waiting to be brought in affordable, since `level`
    /// is a fast-path edit while scene membership is a structural one.
    pub fn is_idle(&self) -> bool {
        self.amp_env.is_idle()
    }
    pub fn new() -> Self {
        let mut osc0 = Oscillator::new(Waveform::Saw, SAMPLE_RATE);
        osc0.set_drift_seed(1337);
        let mut osc1 = Oscillator::new(Waveform::Saw, SAMPLE_RATE);
        osc1.set_drift_seed(1338);
        let mut osc2 = Oscillator::new(Waveform::Saw, SAMPLE_RATE);
        osc2.set_drift_seed(1339);

        let mut amp_env = Envelope::new(SAMPLE_RATE);
        amp_env.set_adsr(0.005, 0.2, 0.8, 0.15);

        let mut filter_env = Envelope::new(SAMPLE_RATE);
        filter_env.set_adsr(0.005, 0.3, 0.0, 0.1);

        Self {
            oscs: [osc0, osc1, osc2],
            osc_pitch_offsets: [0.0, 0.0, 0.0],
            amp_env,
            filter_env,
            filter: LadderFilter::new(SAMPLE_RATE),
            current_freq: 110.0,
            target_freq: 110.0,
            glide_rate: crate::one_pole_step(0.003),
            cutoff_base: 400.0,
            cutoff_env_amount: 4000.0,
            resonance: 0.3,
            keytrack: 0.0,
            vel_env: 0.0,
            velocity: 1.0,
            vel_now: 1.0,
            vel_coef: 1.0 - math::exp(-1.0 / (0.003 * SAMPLE_RATE)),
            lfo_router: ModulationRouter::new(SAMPLE_RATE, 5001),
            pitch_bend_ratio: 1.0,
            vibrato_phase: 0.0,
            vibrato_rate: 5.0,
            vibrato_depth: 0.0,
            vibrato_delay: 0.3,
            vibrato_onset: 0.0,
            analog: 0.0,
            analog_count: 0,
            analog_hits: 0,
            tune: [1.0; 3],
            cut: 1.0,
            level: 1.0,
            amp: 1.0,
            amp_step: 0.0,
            cut_walk: Walk::new(),
            loud_walk: Walk::new(),
        }
    }

    /// `analog`, set or moved. Sending the value it already has changes
    /// nothing (an automation sends it every block), and moving it between
    /// two values over 0 leaves the walks where they are: only their reach
    /// changes, from the next step on.
    fn set_analog(&mut self, a: f32) {
        if a == self.analog {
            return;
        }
        let was = self.analog;
        self.analog = a;
        if a > 0.0 {
            for (k, t) in self.tune.iter_mut().enumerate() {
                *t = analog::cents(analog::bi(ANALOG_SEED, 0x100 + k as u32) * analog::TUNE_OSC_CENTS * a);
            }
            if was <= 0.0 {
                self.start_walks();
            }
        } else {
            self.tune = [1.0; 3];
            self.cut = 1.0;
            self.level = 1.0;
            self.amp = 1.0;
            self.amp_step = 0.0;
            self.amp_env.stretch(1.0, 1.0, 1.0);
            self.filter_env.stretch(1.0, 1.0, 1.0);
            // The drift's reach too: a note only widens it, nothing else
            // would bring it back before the transport is reset.
            for osc in self.oscs.iter_mut() {
                osc.calm_drift();
            }
        }
    }

    /// The walks from their start, and the cutoff where its walk starts.
    fn start_walks(&mut self) {
        self.cut_walk.start(crate::rng::stir(ANALOG_SEED, 1));
        self.loud_walk.start(crate::rng::stir(ANALOG_SEED, 3));
        self.cut = math::pow2(self.cut_walk.value() * analog::CUTOFF_WALK_OCTAVES * self.analog);
    }

    /// What `analog` gives a note as it starts: a little on the attacks and
    /// the decays, its level and, from silence, where the oscillators' drift
    /// is. Their phase is left alone: they start together, for the reason
    /// `note_on` gives.
    fn loosen(&mut self, from_silence: bool) {
        let a = self.analog;
        let note = crate::rng::stir(ANALOG_SEED ^ 0x9E37_79B9, self.analog_hits);
        self.analog_hits = self.analog_hits.wrapping_add(1);
        let k = |which: u32| 1.0 + analog::bi(note, which) * analog::ENV_NOTE * a;
        self.amp_env.stretch(k(0x500), k(0x600), 1.0);
        self.filter_env.stretch(k(0x501), k(0x601), 1.0);
        self.level = analog::db(analog::bi(note, 4) * analog::NOTE_DB * a);
        if from_silence {
            for (i, osc) in self.oscs.iter_mut().enumerate() {
                osc.start_drift(crate::rng::stir(note, 0x300 + i as u32), 1.0 + analog::DRIFT_MORE * a);
            }
            self.amp = self.level * analog::db(self.loud_walk.value() * analog::LEVEL_WALK_DB * a);
            self.amp_step = 0.0;
        }
    }

    /// A step of the walks, every [`analog::TICK`] samples while `analog` is on.
    fn wander(&mut self) {
        let a = self.analog;
        let to = self.level * analog::db(self.loud_walk.step() * analog::LEVEL_WALK_DB * a);
        self.amp_step = (to - self.amp) / analog::TICK as f32;
        self.cut = math::pow2(self.cut_walk.step() * analog::CUTOFF_WALK_OCTAVES * a);
    }

    pub fn set_param(&mut self, param: BassParam, value: f32) {
        match param {
            BassParam::Cutoff => {
                // Exponential scaling: 20Hz at 0.0, ~800Hz at 0.5, ~20kHz at 1.0
                // This gives more resolution in the bass/mid range where it matters
                self.cutoff_base = crate::params::BASS_CUTOFF.to_real(value);
            }
            BassParam::CutoffEnv => {
                // Envelope amount also exponential for more musical sweep
                self.cutoff_env_amount = crate::params::BASS_CUTOFF_ENV.to_real(value);
            }
            BassParam::Resonance => self.resonance = value,
            BassParam::Glide => self.glide_rate = crate::one_pole_step(0.0001 + value * 0.05),
            BassParam::Attack => self.amp_env.set_attack(crate::params::ENV_TIME.to_real(value) * 0.001),
            BassParam::Decay => self.amp_env.set_decay(crate::params::ENV_TIME.to_real(value) * 0.001),
            BassParam::Sustain => self.amp_env.set_sustain(value),
            BassParam::Release => self.amp_env.set_release(crate::params::ENV_TIME.to_real(value) * 0.001),
            BassParam::LfoRate => {
                self.lfo_router.lfo.set_rate(crate::params::LFO_RATE.to_real(value));
            }
            BassParam::LfoDepth => {
                self.lfo_router.lfo.set_depth(value);
                self.lfo_router.enabled = value > 0.001;
            }
            BassParam::LfoWaveform => {
                let idx = (value * 4.0) as u8;
                let wf = match idx {
                    0 => LfoWaveform::Sine,
                    1 => LfoWaveform::Triangle,
                    2 => LfoWaveform::Saw,
                    3 => LfoWaveform::Square,
                    _ => LfoWaveform::SampleHold,
                };
                self.lfo_router.lfo.set_waveform(wf);
            }
            BassParam::LfoTarget => {
                let idx = (value * 2.0) as u8;
                let target = match idx {
                    0 => LfoTarget::Cutoff,
                    1 => LfoTarget::Pitch,
                    _ => LfoTarget::Amplitude,
                };
                self.lfo_router.set_target(target);
            }
            BassParam::LfoSync => {
                let idx = (value * 11.0) as u8;
                let mode = match idx {
                    0 => LfoSyncMode::FreeHz,
                    1 => LfoSyncMode::Quarter,
                    2 => LfoSyncMode::Eighth,
                    3 => LfoSyncMode::Sixteenth,
                    4 => LfoSyncMode::DottedEighth,
                    5 => LfoSyncMode::TripletEighth,
                    6 => LfoSyncMode::Bar,
                    7 => LfoSyncMode::Bars2,
                    8 => LfoSyncMode::Bars4,
                    9 => LfoSyncMode::Bars8,
                    10 => LfoSyncMode::Bars12,
                    _ => LfoSyncMode::Bars16,
                };
                self.lfo_router.lfo.set_sync_mode(mode);
            }
            BassParam::Osc2Pitch => {
                self.osc_pitch_offsets[1] = (value * 48.0) - 24.0;
                self.oscs[1].set_frequency(self.current_freq * semitone_ratio(self.osc_pitch_offsets[1]));
            }
            BassParam::Osc3Pitch => {
                self.osc_pitch_offsets[2] = (value * 48.0) - 24.0;
                self.oscs[2].set_frequency(self.current_freq * semitone_ratio(self.osc_pitch_offsets[2]));
            }
            BassParam::Osc1Wave => {
                self.oscs[0].set_waveform(if value < 0.5 { Waveform::Saw } else { Waveform::Square });
            }
            BassParam::Osc2Wave => {
                self.oscs[1].set_waveform(if value < 0.5 { Waveform::Saw } else { Waveform::Square });
            }
            BassParam::Osc3Wave => {
                self.oscs[2].set_waveform(if value < 0.5 { Waveform::Saw } else { Waveform::Square });
            }
            BassParam::Keytrack => self.keytrack = math::clamp(value, 0.0, 1.0),
            BassParam::VibratoRate => self.vibrato_rate = crate::params::VIBRATO_RATE.to_real(value),
            BassParam::VibratoDepth => self.vibrato_depth = value * 0.5,
            BassParam::VelEnv => self.vel_env = math::clamp(value, 0.0, 1.0),
            BassParam::Analog => self.set_analog(math::clamp(value, 0.0, 1.0)),
        }
    }

    /// Slide to a new note without retriggering envelopes (portamento / legato).
    /// The existing glide_rate controls transition speed.
    pub fn slide_to(&mut self, note: u8, velocity: f32) {
        self.velocity = velocity;
        self.target_freq = math::midi_to_freq(note);
        // NO gate_on() — envelopes continue, glide_rate handles the transition
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        self.lfo_router.set_bpm(bpm);
    }
}

impl Module for BassModule {
    fn process_block(&mut self, output: &mut [f32]) {
        // Set resonance once per block (avoids full recalc per sample)
        self.filter.set_params(self.cutoff_base, self.resonance);

        // Pre-compute semitone ratios once per block
        let ratio0 = semitone_ratio(self.osc_pitch_offsets[0]);
        let ratio1 = semitone_ratio(self.osc_pitch_offsets[1]);
        let ratio2 = semitone_ratio(self.osc_pitch_offsets[2]);

        for sample in output.iter_mut() {
            if self.analog > 0.0 {
                self.analog_count += 1;
                if self.analog_count >= analog::TICK {
                    self.analog_count = 0;
                    self.wander();
                }
            }
            self.amp += self.amp_step;
            // Glide
            if math::abs(self.current_freq - self.target_freq) > 0.01 {
                self.current_freq += (self.target_freq - self.current_freq) * self.glide_rate;
            }

            self.vel_now += (self.velocity - self.vel_now) * self.vel_coef;
            let env_val = self.filter_env.next_sample();
            // Scale filter envelope by velocity when vel_env > 0
            let env_scale = 1.0 - self.vel_env + self.vel_env * self.vel_now;
            let cutoff = self.cutoff_base + self.cutoff_env_amount * env_val * env_scale;

            // LFO modulation
            let lfo_val = self.lfo_router.next_sample();
            // Cutoff modulation is relative (in octaves), not an absolute Hz
            // offset: an offset large enough to hear on a bright sound slams a
            // dark one into the 20 Hz floor and then sweeps back up across the
            // whole spectrum, which rasps.
            let mut cutoff_mult = 1.0;
            let mut pitch_mult = 1.0;
            let mut amp_mod = 1.0;

            match self.lfo_router.target {
                LfoTarget::Cutoff => cutoff_mult = math::pow2(lfo_val * LFO_CUTOFF_OCTAVES),
                LfoTarget::Pitch => pitch_mult = math::pow2(lfo_val),
                LfoTarget::Amplitude => amp_mod = 1.0 + lfo_val,
                _ => {}
            }

            // Vibrato with delayed onset
            let delay_samples = self.vibrato_delay * SAMPLE_RATE;
            if self.vibrato_onset < delay_samples {
                self.vibrato_onset += 1.0;
            }
            let onset_amt = if delay_samples > 0.0 { (self.vibrato_onset / delay_samples).min(1.0) } else { 1.0 };
            if self.vibrato_depth > 0.0 {
                let vib = math::sin(self.vibrato_phase * math::TWO_PI) * self.vibrato_depth * onset_amt;
                self.vibrato_phase += self.vibrato_rate / SAMPLE_RATE;
                if self.vibrato_phase >= 1.0 {
                    self.vibrato_phase -= 1.0;
                }
                pitch_mult *= math::pow2(vib / 12.0);
            }

            self.filter.set_cutoff((cutoff + self.current_freq * self.keytrack) * cutoff_mult * self.cut);

            let base = self.current_freq * pitch_mult * self.pitch_bend_ratio;
            self.oscs[0].set_frequency(base * ratio0 * self.tune[0]);
            self.oscs[1].set_frequency(base * ratio1 * self.tune[1]);
            self.oscs[2].set_frequency(base * ratio2 * self.tune[2]);

            let raw = (self.oscs[0].next_sample() + self.oscs[1].next_sample() + self.oscs[2].next_sample()) / 3.0;
            let filtered = self.filter.process(raw);
            let amp = self.amp_env.next_sample();

            *sample = filtered * amp * self.vel_now * amp_mod * 1.8 * self.amp;
        }
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        use crate::primitives::envelope::EnvStage;
        self.velocity = velocity;
        self.target_freq = math::midi_to_freq(note);

        let is_legato = !self.amp_env.is_idle() && self.amp_env.stage() != EnvStage::Release;

        if is_legato {
            // Legato: glide to new note without retriggering amp envelope.
            // Filter envelope always retriggered for expression (classic acid behavior).
            self.filter_env.gate_on();
        } else {
            // First note or note after release: snap frequency and velocity,
            // retrigger both envelopes. The amp envelope starts from silence,
            // so the velocity can too.
            self.current_freq = self.target_freq;
            self.vel_now = velocity;
            // From silence the oscillators start together. Each drifts by a few
            // cents on its own, and the phase between two of them at the same
            // pitch is the sum of that drift: a walk with nothing pulling it
            // back. Left free over a song, two unison oscillators moved slowly
            // from adding up to cancelling and the bass wandered by several dB
            // (a sub lost 4.6 dB over 128 bars). Restarting them only from
            // silence keeps the drift inside each note, and a voice still
            // sounding keeps its phase, so nothing clicks -- as `keys` does.
            let from_silence = self.amp_env.is_idle();
            for i in 0..3 {
                if from_silence {
                    self.oscs[i].reset_phase();
                }
                self.oscs[i].set_frequency(self.current_freq * semitone_ratio(self.osc_pitch_offsets[i]));
            }
            self.amp_env.gate_on();
            self.filter_env.gate_on();
            if self.analog > 0.0 {
                self.loosen(from_silence);
            }
        }
        self.vibrato_onset = 0.0;
    }

    fn note_off(&mut self, _note: u8) {
        self.amp_env.gate_off();
        self.filter_env.gate_off();
    }

    fn reset(&mut self) {
        for osc in self.oscs.iter_mut() {
            osc.reset();
        }
        self.amp_env.reset();
        self.filter_env.reset();
        self.filter.reset();
        self.current_freq = 110.0;
        self.target_freq = 110.0;
        self.velocity = 1.0;
        self.vel_now = 1.0;
        self.lfo_router.reset();
        self.pitch_bend_ratio = 1.0;
        self.vibrato_phase = 0.0;
        self.vibrato_onset = 0.0;
        self.analog_count = 0;
        self.analog_hits = 0;
        if self.analog > 0.0 {
            self.start_walks();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `analog` turned off under a bass that has played with it: the
    /// oscillators' drift is back at its own reach, not left at the three
    /// times a note with `analog 100%` gave it.
    #[test]
    fn analog_taken_away_after_playing_leaves_the_drift_as_it_was() {
        let mut m = BassModule::new();
        let mut buf = [0.0f32; crate::BLOCK_SIZE];
        m.set_param(BassParam::Analog, 1.0);
        m.note_on(33, 0.9);
        for _ in 0..40 {
            m.process_block(&mut buf);
        }
        assert!(m.oscs.iter().all(|o| o.drift_more() > 2.9), "analog 100% did not widen the drift");
        m.set_param(BassParam::Analog, 0.0);
        for (i, o) in m.oscs.iter().enumerate() {
            assert_eq!(o.drift_more(), 1.0, "oscillator {i} still drifts {} times as far", o.drift_more());
        }
    }
}
