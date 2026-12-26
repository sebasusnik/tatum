use crate::math;
use crate::primitives::envelope::EnvStage;
use crate::primitives::fm_operator::{FmOperator, FmWaveform};
use crate::primitives::lfo::{LfoWaveform, LfoSyncMode, LfoTarget, ModulationRouter};
use crate::effects::chorus::Chorus;
use crate::analog::{self, Walk};
use crate::{Module, MAX_VOICES, SAMPLE_RATE};

/// What the `fm` voices' variations are drawn from.
const ANALOG_SEED: u32 = 0x464D_464D;

/// FM Voice: 4 operators with configurable algorithm.
struct FmVoice {
    ops: [FmOperator; 4],
    algorithm: u8,
    note: u8,
    active: bool,
    mod_index: f32,
    age: u32,
    velocity_mod: f32,
    /// `analog` ([`crate::analog`]); as built, none of it does anything.
    /// Each operator's tuning as a ratio and its level as a gain, the voice's
    /// level, the gain on it now and what that moves by a sample.
    tune: [f32; 4],
    op_gain: [f32; 4],
    level: f32,
    amp: f32,
    amp_step: f32,
    loud_walk: Walk,
}

impl FmVoice {
    fn new() -> Self {
        Self {
            ops: core::array::from_fn(|_| FmOperator::new(SAMPLE_RATE)),
            algorithm: 0,
            note: 0,
            active: false,
            mod_index: 1.0,
            age: 0,
            velocity_mod: 1.0,
            tune: [1.0; 4],
            op_gain: [1.0; 4],
            level: 1.0,
            amp: 1.0,
            amp_step: 0.0,
            loud_walk: Walk::new(),
        }
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        let freq = math::midi_to_freq(note);
        self.note = note;
        self.active = true;
        self.velocity_mod = 0.3 + velocity * 0.7; // range 0.3-1.0
        for (op, gain) in self.ops.iter_mut().zip(self.op_gain) {
            op.note_on(freq);
            op.set_amplitude(velocity * gain);
        }
    }

    fn note_off(&mut self) {
        for op in &mut self.ops {
            op.note_off();
        }
    }

    fn next_sample(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }

        // Check if all operators are idle
        let all_idle = self.ops.iter().all(|op| op.is_idle());
        if all_idle {
            self.active = false;
            return 0.0;
        }

        let mi = self.mod_index * self.velocity_mod;

        match self.algorithm {
            // Algorithm 0: Op3 -> Op2 -> Op1 -> Out (+ Op4 -> Out)
            // Classic FM: serial modulation chain
            0 => {
                let op3 = self.ops[2].next_sample(0.0);
                let op2 = self.ops[1].next_sample(op3 * mi * math::TWO_PI);
                let op1 = self.ops[0].next_sample(op2 * mi * math::TWO_PI);
                let op4 = self.ops[3].next_sample(0.0);
                (op1 + op4) * 0.5
            }
            // Algorithm 1: (Op2 -> Op1) -> Out, (Op4 -> Op3) -> Out
            // Two parallel 2-op stacks
            1 => {
                let op2 = self.ops[1].next_sample(0.0);
                let op1 = self.ops[0].next_sample(op2 * mi * math::TWO_PI);
                let op4 = self.ops[3].next_sample(0.0);
                let op3 = self.ops[2].next_sample(op4 * mi * math::TWO_PI);
                (op1 + op3) * 0.5
            }
            // Algorithm 2: Op2 -> Op1 -> Out (single carrier, single modulator)
            2 => {
                let op2 = self.ops[1].next_sample(0.0);
                let op1 = self.ops[0].next_sample(op2 * mi * math::TWO_PI);
                // Advance other ops to keep envelopes in sync
                let _ = self.ops[2].next_sample(0.0);
                let _ = self.ops[3].next_sample(0.0);
                op1
            }
            // Algorithm 3: All carriers (additive)
            3 => {
                let mut sum = 0.0;
                for op in &mut self.ops {
                    sum += op.next_sample(0.0);
                }
                sum * 0.25
            }
            // Algorithm 4: Op4 -> Op3 -> Op2 -> Op1 -> Out (full serial chain)
            // Brassy/metallic
            4 => {
                let op4 = self.ops[3].next_sample(0.0);
                let op3 = self.ops[2].next_sample(op4 * mi * math::TWO_PI);
                let op2 = self.ops[1].next_sample(op3 * mi * math::TWO_PI);
                self.ops[0].next_sample(op2 * mi * math::TWO_PI)
            }
            // Algorithm 5: (Op3 + Op4) -> Op2 -> Op1 -> Out
            // Dual modulators, complex textures
            5 => {
                let op3 = self.ops[2].next_sample(0.0);
                let op4 = self.ops[3].next_sample(0.0);
                let mod_sum = (op3 + op4) * mi * math::TWO_PI;
                let op2 = self.ops[1].next_sample(mod_sum);
                self.ops[0].next_sample(op2 * mi * math::TWO_PI)
            }
            // Algorithm 6: (Op2 + Op3 + Op4) -> Op1 -> Out
            // Three modulators, one carrier — rich harmonics
            6 => {
                let op2 = self.ops[1].next_sample(0.0);
                let op3 = self.ops[2].next_sample(0.0);
                let op4 = self.ops[3].next_sample(0.0);
                let mod_sum = (op2 + op3 + op4) * mi * math::TWO_PI;
                self.ops[0].next_sample(mod_sum)
            }
            // Algorithm 7: (Op2 -> Op1) -> Out + Op3 -> Out + Op4 -> Out
            // One stack + two carriers — DX7-like layered
            _ => {
                let op2 = self.ops[1].next_sample(0.0);
                let op1 = self.ops[0].next_sample(op2 * mi * math::TWO_PI);
                let op3 = self.ops[2].next_sample(0.0);
                let op4 = self.ops[3].next_sample(0.0);
                (op1 + op3 + op4) / 3.0
            }
        }
    }

    fn reset(&mut self) {
        for op in &mut self.ops {
            op.reset();
        }
        self.active = false;
        self.velocity_mod = 1.0;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FmParam {
    Algorithm,
    ModIndex,
    LfoRate,
    LfoDepth,
    LfoWaveform,
    LfoTarget,
    LfoSync,
    Feedback, // Global feedback (all ops)
    Waveform,
    ChorusMix,
    VibratoRate,
    VibratoDepth,
    Attack,  // Carrier (op 0) attack
    Decay,   // Carrier (op 0) decay
    Sustain, // Carrier (op 0) sustain
    Release, // Carrier (op 0) release
    // Per-operator ADSR (op 0-3) — IDs 80-95
    Op0Attack,
    Op0Decay,
    Op0Sustain,
    Op0Release,
    Op1Attack,
    Op1Decay,
    Op1Sustain,
    Op1Release,
    Op2Attack,
    Op2Decay,
    Op2Sustain,
    Op2Release,
    Op3Attack,
    Op3Decay,
    Op3Sustain,
    Op3Release,
    // Per-operator feedback — IDs 96 would collide with beats, use after ops
    Op0Feedback,
    Op1Feedback,
    Op2Feedback,
    Op3Feedback,
    // Per-operator ratio
    Op0Ratio,
    Op1Ratio,
    Op2Ratio,
    Op3Ratio,
    Level,
    Analog,
    Spread,
}

pub struct FmModule {
    voices: [FmVoice; MAX_VOICES],
    voice_counter: u32,
    algorithm: u8,
    mod_index: f32,
    /// Output gain. FM voices sum lower than the other modules; `level 2.0`
    /// puts a single voice in the same range as keys. Default 1.0 keeps
    /// existing songs unchanged.
    level: f32,
    // LFO
    lfo_router: ModulationRouter,
    // Chorus
    chorus: Chorus,
    chorus_mix: f32,
    // Pitch bend (set by engine)
    pub pitch_bend_ratio: f32,
    /// One-pole DC blocker state; see the comment in `process_block`.
    dc_x1: f32,
    dc_y1: f32,
    // Vibrato
    vibrato_phase: f32,
    vibrato_rate: f32,
    vibrato_depth: f32,
    vibrato_delay: f32,
    vibrato_onset: f32,
    /// `analog`, 0 to 1, the samples since its walks last stepped and the
    /// notes struck so far.
    analog: f32,
    analog_count: u32,
    analog_hits: u32,
    /// `spread`, 0 to 1 ([`crate::stereo`]): the side signal of the block
    /// being made and the highpass it leaves through.
    spread: f32,
    /// Where each voice sits with it.
    seats: [crate::stereo::Seat; MAX_VOICES],
    /// Whether there is a side to put out: `spread` is over 0, or was and
    /// a note placed with it still sounds.
    wide: bool,
    side: [f32; crate::BLOCK_SIZE],
    side_floor: crate::stereo::SideFloor,
}

impl Default for FmModule {
    fn default() -> Self {
        Self::new()
    }
}

impl FmModule {
    /// True when nothing is sounding and nothing is still releasing. A track
    /// whose level is 0 and whose instrument is idle is skipped whole by the
    /// song engine: no voices, no insert chain, no mix. That is what makes a
    /// rig of muted voices waiting to be brought in affordable, since `level`
    /// is a fast-path edit while scene membership is a structural one.
    pub fn is_idle(&self) -> bool {
        !self.voices.iter().any(|v| v.active)
    }
    pub fn new() -> Self {
        Self {
            voices: core::array::from_fn(|_| FmVoice::new()),
            voice_counter: 0,
            algorithm: 0,
            mod_index: 1.0,
            level: 1.0,
            lfo_router: ModulationRouter::new(SAMPLE_RATE, 5003),
            chorus: Chorus::new(),
            chorus_mix: 0.0,
            pitch_bend_ratio: 1.0,
            dc_x1: 0.0,
            dc_y1: 0.0,
            vibrato_phase: 0.0,
            vibrato_rate: 5.0,
            vibrato_depth: 0.0,
            vibrato_delay: 0.3,
            vibrato_onset: 0.0,
            analog: 0.0,
            analog_count: 0,
            analog_hits: 0,
            spread: 0.0,
            seats: [crate::stereo::Seat::new(); MAX_VOICES],
            wide: false,
            side: [0.0; crate::BLOCK_SIZE],
            side_floor: crate::stereo::SideFloor::new(),
        }
    }

    /// `analog` on an FM voice is the least of it, an FM instrument being a
    /// digital one: each voice a few cents off, each operator a cent or so
    /// off its ratio and a fraction of a dB off its level, the envelopes a
    /// few percent longer or shorter. The operators keep their phase: the
    /// phase between a modulator and its carrier is the timbre.
    fn set_analog(&mut self, a: f32) {
        self.analog = a;
        for (i, v) in self.voices.iter_mut().enumerate() {
            let card = i as u32;
            if a > 0.0 {
                let whole = analog::spread(ANALOG_SEED, 1, card) * analog::FM_TUNE_CENTS;
                for k in 0..4 {
                    let own = analog::bi(ANALOG_SEED, 0x100 + k as u32 * 8 + card) * analog::FM_OP_CENTS;
                    v.tune[k] = analog::cents((whole + own) * a);
                    v.op_gain[k] =
                        analog::db(analog::bi(ANALOG_SEED, 0x900 + k as u32 * 8 + card) * analog::FM_OP_DB * a);
                }
            } else {
                v.tune = [1.0; 4];
                v.op_gain = [1.0; 4];
                v.level = 1.0;
                v.amp = 1.0;
                v.amp_step = 0.0;
                for op in &mut v.ops {
                    op.env.stretch(1.0, 1.0, 1.0);
                }
            }
        }
    }

    /// `spread` taken back to 0 while notes placed with it sounded: once
    /// the last of them has ended there is no side any more.
    fn narrow(&mut self) {
        if self.wide
            && self.spread <= 0.0
            && !self.voices.iter().zip(&self.seats).any(|(v, s)| v.active && s.pos() != 0.0)
        {
            self.wide = false;
            self.side_floor.reset();
        }
    }

    /// What `analog` gives the note voice `idx` is about to be struck with.
    fn loosen(&mut self, idx: usize) {
        let a = self.analog;
        let card = idx as u32;
        let note = crate::rng::stir(ANALOG_SEED ^ 0x9E37_79B9, self.analog_hits);
        self.analog_hits = self.analog_hits.wrapping_add(1);
        let v = &mut self.voices[idx];
        let k = 1.0 + analog::spread(ANALOG_SEED, 0x400, card) * analog::ENV_VOICE * a;
        for (i, op) in v.ops.iter_mut().enumerate() {
            op.env.stretch(
                k * (1.0 + analog::bi(note, 0x500 + i as u32) * analog::ENV_NOTE * a),
                k * (1.0 + analog::bi(note, 0x600 + i as u32) * analog::ENV_NOTE * a),
                k,
            );
        }
        v.level = analog::db(
            (analog::spread(ANALOG_SEED, 2, card) * analog::LEVEL_DB + analog::bi(note, 4) * analog::NOTE_DB) * a,
        );
        // A voice taken over while it sounds slides to its new level.
        if !v.active {
            v.loud_walk.start(crate::rng::stir(note, 3));
            v.amp = v.level * analog::db(v.loud_walk.value() * analog::LEVEL_WALK_DB * a);
            v.amp_step = 0.0;
        }
    }

    fn wander(&mut self) {
        let a = self.analog;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let to = v.level * analog::db(v.loud_walk.step() * analog::LEVEL_WALK_DB * a);
            v.amp_step = (to - v.amp) / analog::TICK as f32;
        }
    }

    /// Set a single operator's ratio across all voices.
    fn set_ratios_single(&mut self, op_index: usize, ratio: f32) {
        for voice in &mut self.voices {
            voice.ops[op_index].set_ratio(ratio);
        }
    }

    /// Set operator ratios. Ratios are frequency multipliers relative to the note.
    pub fn set_ratios(&mut self, ratios: [f32; 4]) {
        for voice in &mut self.voices {
            for (i, &r) in ratios.iter().enumerate() {
                voice.ops[i].set_ratio(r);
            }
        }
    }

    /// Set individual operator envelope.
    pub fn set_op_envelope(&mut self, op_index: usize, a: f32, d: f32, s: f32, r: f32) {
        if op_index >= 4 {
            return;
        }
        for voice in &mut self.voices {
            voice.ops[op_index].env.set_adsr(a, d, s, r);
        }
    }

    /// Set feedback for a specific operator across all voices.
    pub fn set_op_feedback(&mut self, op_index: usize, feedback: f32) {
        if op_index >= 4 {
            return;
        }
        for voice in &mut self.voices {
            voice.ops[op_index].set_feedback(feedback);
        }
    }

    pub fn set_param(&mut self, param: FmParam, value: f32) {
        match param {
            FmParam::Algorithm => {
                self.algorithm = (value * 7.0) as u8;
                for v in &mut self.voices {
                    v.algorithm = self.algorithm;
                }
            }
            FmParam::ModIndex => {
                self.mod_index = 0.1 * math::pow(40.0, value); // 0.1-4.0 exponential
                for v in &mut self.voices {
                    v.mod_index = self.mod_index;
                }
            }
            FmParam::LfoRate => {
                self.lfo_router.lfo.set_rate(0.1 + value * 19.9);
            }
            FmParam::LfoDepth => {
                self.lfo_router.lfo.set_depth(value);
                self.lfo_router.enabled = value > 0.001;
            }
            FmParam::LfoWaveform => {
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
            FmParam::LfoTarget => {
                let idx = (value * 2.0) as u8;
                let target = match idx {
                    0 => LfoTarget::Pitch,
                    1 => LfoTarget::Amplitude,
                    _ => LfoTarget::ModIndex,
                };
                self.lfo_router.set_target(target);
            }
            FmParam::LfoSync => {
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
            FmParam::Feedback => {
                let clamped = value * 0.7;
                for v in &mut self.voices {
                    for op in &mut v.ops {
                        op.set_feedback(clamped);
                    }
                }
            }
            FmParam::Waveform => {
                let wf = match (value * 3.0) as u8 {
                    0 => FmWaveform::Sine,
                    1 => FmWaveform::HalfSine,
                    2 => FmWaveform::AbsSine,
                    _ => FmWaveform::QuarterSine,
                };
                for v in &mut self.voices {
                    for op in &mut v.ops {
                        op.set_waveform(wf);
                    }
                }
            }
            FmParam::Level => self.level = value,
            FmParam::Analog => self.set_analog(math::clamp(value, 0.0, 1.0)),
            FmParam::Spread => {
                // For the notes to come: one that sounds stays where it is,
                // so the side does not step.
                self.spread = math::clamp(value, 0.0, 1.0);
                if self.spread > 0.0 && !self.wide {
                    self.wide = true;
                    // What sounds now has been heard, in the middle: a note
                    // joining it moves it, and does not put it elsewhere at once.
                    for (v, seat) in self.voices.iter().zip(self.seats.iter_mut()) {
                        if v.active {
                            seat.step();
                        }
                    }
                }
            }
            FmParam::ChorusMix => {
                self.chorus_mix = value;
                self.chorus.set_mix(value);
            }
            FmParam::VibratoRate => self.vibrato_rate = crate::params::VIBRATO_RATE.to_real(value),
            FmParam::VibratoDepth => self.vibrato_depth = value * 0.5,
            FmParam::Attack => {
                // Carrier (op 0) only — modulators keep their own envelopes
                let a = crate::params::ENV_TIME.to_real(value) * 0.001;
                for v in &mut self.voices {
                    v.ops[0].env.set_attack(a);
                }
            }
            FmParam::Decay => {
                let d = crate::params::ENV_TIME.to_real(value) * 0.001;
                for v in &mut self.voices {
                    v.ops[0].env.set_decay(d);
                }
            }
            FmParam::Sustain => {
                for v in &mut self.voices {
                    v.ops[0].env.set_sustain(value);
                }
            }
            FmParam::Release => {
                let r = crate::params::ENV_TIME.to_real(value) * 0.001;
                for v in &mut self.voices {
                    v.ops[0].env.set_release(r);
                }
            }
            // Per-operator ADSR (logarithmic for A/D/R, raw for S)
            FmParam::Op0Attack => {
                let a = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[0].env.set_attack(a);
                }
            }
            FmParam::Op0Decay => {
                let d = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[0].env.set_decay(d);
                }
            }
            FmParam::Op0Sustain => {
                for v in &mut self.voices {
                    v.ops[0].env.set_sustain(value);
                }
            }
            FmParam::Op0Release => {
                let r = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[0].env.set_release(r);
                }
            }
            FmParam::Op1Attack => {
                let a = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[1].env.set_attack(a);
                }
            }
            FmParam::Op1Decay => {
                let d = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[1].env.set_decay(d);
                }
            }
            FmParam::Op1Sustain => {
                for v in &mut self.voices {
                    v.ops[1].env.set_sustain(value);
                }
            }
            FmParam::Op1Release => {
                let r = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[1].env.set_release(r);
                }
            }
            FmParam::Op2Attack => {
                let a = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[2].env.set_attack(a);
                }
            }
            FmParam::Op2Decay => {
                let d = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[2].env.set_decay(d);
                }
            }
            FmParam::Op2Sustain => {
                for v in &mut self.voices {
                    v.ops[2].env.set_sustain(value);
                }
            }
            FmParam::Op2Release => {
                let r = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[2].env.set_release(r);
                }
            }
            FmParam::Op3Attack => {
                let a = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[3].env.set_attack(a);
                }
            }
            FmParam::Op3Decay => {
                let d = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[3].env.set_decay(d);
                }
            }
            FmParam::Op3Sustain => {
                for v in &mut self.voices {
                    v.ops[3].env.set_sustain(value);
                }
            }
            FmParam::Op3Release => {
                let r = 0.001 * math::pow(2000.0, value);
                for v in &mut self.voices {
                    v.ops[3].env.set_release(r);
                }
            }
            // Per-operator feedback
            FmParam::Op0Feedback => {
                for v in &mut self.voices {
                    v.ops[0].set_feedback(value);
                }
            }
            FmParam::Op1Feedback => {
                for v in &mut self.voices {
                    v.ops[1].set_feedback(value);
                }
            }
            FmParam::Op2Feedback => {
                for v in &mut self.voices {
                    v.ops[2].set_feedback(value);
                }
            }
            FmParam::Op3Feedback => {
                for v in &mut self.voices {
                    v.ops[3].set_feedback(value);
                }
            }
            // Per-operator ratio (0.0-1.0 → 0.5-16.0 range)
            FmParam::Op0Ratio => {
                let r = 0.5 + value * 15.5;
                self.set_ratios_single(0, r);
            }
            FmParam::Op1Ratio => {
                let r = 0.5 + value * 15.5;
                self.set_ratios_single(1, r);
            }
            FmParam::Op2Ratio => {
                let r = 0.5 + value * 15.5;
                self.set_ratios_single(2, r);
            }
            FmParam::Op3Ratio => {
                let r = 0.5 + value * 15.5;
                self.set_ratios_single(3, r);
            }
        }
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        self.lfo_router.set_bpm(bpm);
    }

    fn find_voice(&self) -> usize {
        // 1. Prefer idle voice
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                return i;
            }
        }
        // 2. Prefer voice in release stage (oldest first)
        let mut oldest_release: Option<(usize, u32)> = None;
        for (i, v) in self.voices.iter().enumerate() {
            if v.ops[0].env.stage() == EnvStage::Release {
                match oldest_release {
                    None => oldest_release = Some((i, v.age)),
                    Some((_, age)) if v.age < age => oldest_release = Some((i, v.age)),
                    _ => {}
                }
            }
        }
        if let Some((i, _)) = oldest_release {
            return i;
        }
        // 3. Steal the oldest active voice
        let mut oldest_idx = 0;
        let mut oldest_age = u32::MAX;
        for (i, v) in self.voices.iter().enumerate() {
            if v.age < oldest_age {
                oldest_age = v.age;
                oldest_idx = i;
            }
        }
        oldest_idx
    }
}

impl Module for FmModule {
    fn process_block(&mut self, output: &mut [f32]) {
        self.render_dry(output);
        if self.chorus_mix > 0.001 {
            for sample in output.iter_mut() {
                *sample = self.chorus.process(*sample);
            }
        }
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        self.vibrato_onset = 0.0;
        let idx = self.find_voice();
        self.voice_counter += 1;
        self.voices[idx].algorithm = self.algorithm;
        self.voices[idx].mod_index = self.mod_index;
        self.voices[idx].age = self.voice_counter;
        if self.analog > 0.0 {
            self.loosen(idx);
        }
        // Its place among the voices whose key is down ([`crate::stereo::seat`]).
        if self.spread > 0.0 {
            let held: [Option<u32>; MAX_VOICES] = core::array::from_fn(|i| {
                let v = &self.voices[i];
                (v.active && v.ops[0].env.stage() != EnvStage::Release).then_some(v.age)
            });
            let silent = !self.voices[idx].active;
            crate::stereo::seat_voice(&mut self.seats, &held, idx, silent, self.spread);
        } else {
            self.seats[idx] = crate::stereo::Seat::new();
        }
        self.voices[idx].note_on(note, velocity);
    }

    fn note_off(&mut self, note: u8) {
        // Release the voices still held on this note. One already releasing
        // is skipped: a note struck again while its last strike is still
        // fading has two voices on it, and taking the first match used to
        // release the fading one again and leave the new one held forever.
        for voice in &mut self.voices {
            if voice.active && voice.note == note && voice.ops[0].env.stage() != EnvStage::Release {
                voice.note_off();
            }
        }
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.reset();
        }
        self.voice_counter = 0;
        self.lfo_router.reset();
        self.chorus.reset();
        self.dc_x1 = 0.0;
        self.dc_y1 = 0.0;
        self.pitch_bend_ratio = 1.0;
        self.vibrato_phase = 0.0;
        self.vibrato_onset = 0.0;
        self.analog_count = 0;
        self.analog_hits = 0;
        self.side_floor.reset();
        self.seats = [crate::stereo::Seat::new(); MAX_VOICES];
        self.wide = self.spread > 0.0;
    }
}

impl FmModule {
    /// Every voice summed, modulated and DC-blocked, before the chorus.
    fn render_dry(&mut self, output: &mut [f32]) {
        for (i, sample) in output.iter_mut().enumerate() {
            if self.analog > 0.0 {
                self.analog_count += 1;
                if self.analog_count >= analog::TICK {
                    self.analog_count = 0;
                    self.wander();
                }
            }
            let lfo_val = self.lfo_router.next_sample();

            // Pitch LFO modulation
            let mut pitch_mult = 1.0;
            if self.lfo_router.target == LfoTarget::Pitch && self.lfo_router.enabled {
                pitch_mult = math::pow2(lfo_val);
            }

            // Vibrato with delayed onset
            let delay_samples = self.vibrato_delay * SAMPLE_RATE;
            if self.vibrato_onset < delay_samples {
                self.vibrato_onset += 1.0;
            }
            let onset_amt = if delay_samples > 0.0 { (self.vibrato_onset / delay_samples).min(1.0) } else { 1.0 };
            let vibrato_mult = if self.vibrato_depth > 0.0 {
                let vib = math::sin(self.vibrato_phase * math::TWO_PI) * self.vibrato_depth * onset_amt;
                self.vibrato_phase += self.vibrato_rate / SAMPLE_RATE;
                if self.vibrato_phase >= 1.0 {
                    self.vibrato_phase -= 1.0;
                }
                math::pow2(vib / 12.0)
            } else {
                1.0
            };

            // Apply pitch to all active voices (always — ensures pitch_bend + vibrato apply)
            let combined_pitch = pitch_mult * vibrato_mult * self.pitch_bend_ratio;
            for voice in &mut self.voices {
                if voice.active {
                    for (op, tune) in voice.ops.iter_mut().zip(voice.tune) {
                        op.osc.set_frequency(op.base_freq() * op.ratio * combined_pitch * tune);
                    }
                }
            }

            // Apply LFO mod_index modulation
            if self.lfo_router.target == LfoTarget::ModIndex && self.lfo_router.enabled {
                let mod_idx = self.mod_index + lfo_val * 4.0;
                for voice in &mut self.voices {
                    if voice.active {
                        voice.mod_index = mod_idx;
                    }
                }
            }

            let mut sum = 0.0;
            let mut side = 0.0;
            // The places are only read, and only move, when there is a side.
            let wide = self.wide;
            for (voice, seat) in self.voices.iter_mut().zip(self.seats.iter_mut()) {
                voice.amp += voice.amp_step;
                let v = voice.next_sample() * voice.amp;
                sum += v;
                if wide {
                    side += v * seat.step();
                }
            }

            // Apply LFO amplitude modulation
            let amp_mod = if self.lfo_router.target == LfoTarget::Amplitude && self.lfo_router.enabled {
                1.0 + lfo_val
            } else {
                1.0
            };

            sum *= amp_mod * self.level;
            if i < crate::BLOCK_SIZE {
                self.side[i] = side * amp_mod * self.level;
            }

            // The rectified operator waveforms are rectifiers, so they carry a
            // DC offset by construction: measured at 32% of peak on half_sine,
            // 64% on abs_sine and 15% on quarter_sine. It eats headroom, it
            // sums across every track that uses one, and it made a C4 note read
            // as 74% sub in the band report -- there was no sub, it was the
            // offset. A 5 Hz blocker takes it out below anything audible.
            const DC_R: f32 = crate::per_sample(0.99929);
            let blocked = sum - self.dc_x1 + DC_R * self.dc_y1;
            self.dc_x1 = sum;
            self.dc_y1 = math::flush(blocked);

            *sample = blocked;
        }
    }

    /// Stereo out. The chorus is the only stereo stage an FM voice has --
    /// the operators themselves are mono -- so `chorus_mix` is the whole
    /// width budget, and one delay line shared by both channels made it a
    /// comb filter instead of width.
    pub fn process_block_stereo(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        self.narrow();
        self.render_dry(out_l);
        if self.wide {
            // Each voice at its place: the middle as it is, and a side
            // beside it that has nothing under 120 Hz (nor any of the offset
            // the rectified waveforms carry).
            let chorus = self.chorus_mix > 0.001;
            for i in 0..out_l.len().min(crate::BLOCK_SIZE) {
                let side = self.side_floor.process(self.side[i]);
                let (l, r) = (out_l[i] - side, out_l[i] + side);
                (out_l[i], out_r[i]) = if chorus { self.chorus.process_stereo(l, r) } else { (l, r) };
            }
            return;
        }
        if self.chorus_mix > 0.001 {
            for i in 0..out_l.len() {
                let (l, r) = self.chorus.process_stereo(out_l[i], out_l[i]);
                out_l[i] = l;
                out_r[i] = r;
            }
        } else {
            out_r.copy_from_slice(out_l);
        }
    }
}
