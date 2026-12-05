use crate::math;
use crate::primitives::oscillator::{Oscillator, Waveform};
use crate::primitives::envelope::{Envelope, EnvStage};
use crate::primitives::filter::{BiquadFilter, FilterType};
use crate::primitives::lfo::{LfoWaveform, LfoSyncMode, LfoTarget, ModulationRouter};
use crate::effects::chorus::Chorus;
use crate::analog::{self, Walk};
use crate::{Module, MAX_VOICES, SAMPLE_RATE};

/// What the `keys` voices' variations are drawn from.
const ANALOG_SEED: u32 = 0x4B45_5953;

#[derive(Clone, Copy, PartialEq)]
pub enum VoiceMode {
    Poly,
    Unison,
    Octave,
    Fifth,
    RingMod,
}

pub struct KeysVoice {
    osc1: Oscillator,
    osc2: Oscillator,
    pub env: Envelope,
    filter: BiquadFilter,
    pub note: u8,
    pub root_note: u8,
    pub active: bool,
    detune: f32,
    age: u32,
    pan: f32,
    freq_mult: f32,
    pub ring_mod: bool,
    /// A per-step lock from the pattern: this voice's own cutoff (Hz) and
    /// resonance, held for the note it was struck with. `None` follows the
    /// module.
    cutoff_lock: Option<f32>,
    res_lock: Option<f32>,
    /// `analog` ([`crate::analog`]); as they are built, none of these does
    /// anything. Each oscillator's tuning, as a ratio.
    tune: [f32; 2],
    /// What this voice's cutoff is multiplied by: its card's, and with it
    /// where the walk is now.
    card_cut: f32,
    cut: f32,
    /// What is added to its resonance.
    res_off: f32,
    /// Its level against the others and this note's against the last, the
    /// gain on it now and what that moves by a sample.
    level: f32,
    amp: f32,
    amp_step: f32,
    cut_walk: Walk,
    loud_walk: Walk,
    /// The last note started this voice from silence.
    fresh: bool,
}

impl KeysVoice {
    fn new(seed_offset: u32) -> Self {
        let mut osc1 = Oscillator::new(Waveform::Saw, SAMPLE_RATE);
        osc1.set_drift_seed(100 + seed_offset);
        let mut osc2 = Oscillator::new(Waveform::Saw, SAMPLE_RATE);
        osc2.set_drift_seed(200 + seed_offset);

        let mut env = Envelope::new(SAMPLE_RATE);
        env.set_adsr(0.3, 0.5, 0.7, 1.0);

        let mut filter = BiquadFilter::new(SAMPLE_RATE);
        filter.set_params(FilterType::LowPass, 3000.0, 0.2);

        Self {
            osc1,
            osc2,
            env,
            filter,
            note: 0,
            root_note: 0,
            active: false,
            detune: 0.003, // ~5 cents
            age: 0,
            pan: 0.0,
            freq_mult: 1.0,
            ring_mod: false,
            cutoff_lock: None,
            res_lock: None,
            tune: [1.0; 2],
            card_cut: 1.0,
            cut: 1.0,
            res_off: 0.0,
            level: 1.0,
            amp: 1.0,
            amp_step: 0.0,
            cut_walk: Walk::new(),
            loud_walk: Walk::new(),
            fresh: true,
        }
    }

    fn note_on(&mut self, note: u8, velocity: f32, root_note: u8, freq_mult: f32, pan: f32, ring_mod: bool) {
        let freq = math::midi_to_freq(note) * freq_mult;
        // Restart the oscillators only from silence. A voice taken over while
        // it still sounds -- stolen in its release, or retriggered -- keeps
        // its phase: jumping it to zero cut the wave mid-cycle, and a held
        // chord that retriggered every bar clicked every bar (`tatum debug`
        // counted 50 on one pad).
        self.fresh = !self.active;
        if !self.active {
            self.osc1.reset();
            self.osc2.reset();
        }
        self.note = note;
        self.root_note = root_note;
        self.active = true;
        self.freq_mult = freq_mult;
        self.pan = pan;
        self.ring_mod = ring_mod;
        self.osc1.set_frequency(freq * (1.0 - self.detune) * self.tune[0]);
        self.osc2.set_frequency(freq * (1.0 + self.detune) * self.tune[1]);
        self.env.gate_on();
        let _ = velocity;
    }

    fn note_off(&mut self) {
        self.env.gate_off();
    }

    fn next_sample(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }

        let env = self.env.next_sample();
        if self.env.is_idle() {
            self.active = false;
            return 0.0;
        }

        let mix = if self.ring_mod {
            self.osc1.next_sample() * self.osc2.next_sample()
        } else {
            (self.osc1.next_sample() + self.osc2.next_sample()) * 0.5
        };
        let filtered = self.filter.process(mix);
        self.amp += self.amp_step;
        filtered * env * self.amp
    }

    fn next_sample_stereo(&mut self) -> (f32, f32) {
        let mono = self.next_sample();
        let r = (self.pan + 1.0) * 0.5;
        (mono * math::sqrt(1.0 - r), mono * math::sqrt(r))
    }

    fn reset(&mut self) {
        self.osc1.reset();
        self.osc2.reset();
        self.env.reset();
        self.filter.reset();
        self.active = false;
        self.root_note = 0;
        self.pan = 0.0;
        self.freq_mult = 1.0;
        self.cutoff_lock = None;
        self.res_lock = None;
        self.ring_mod = false;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeysParam {
    Cutoff,
    Detune,
    ChorusMix,
    Level,
    LfoRate,
    LfoDepth,
    LfoWaveform,
    LfoTarget,
    LfoSync,
    Analog,
    Spread,
    VoiceMode,
    VibratoRate,
    VibratoDepth,
    Attack,
    Decay,
    Sustain,
    Release,
    Resonance,
}

pub struct KeysModule {
    pub voices: [KeysVoice; MAX_VOICES],
    voice_counter: u32,
    chorus: Chorus,
    level: f32,
    // LFO
    lfo_router: ModulationRouter,
    cutoff_base: f32,
    resonance: f32,
    /// Filter locks staged by the sequencer for the notes of the next step,
    /// already in Hz and 0..1. Restaged, or cleared, on every step.
    staged_cutoff: Option<f32>,
    staged_resonance: Option<f32>,
    voice_mode: VoiceMode,
    // Pitch bend (set by engine)
    pub pitch_bend_ratio: f32,
    // Vibrato
    vibrato_phase: f32,
    vibrato_rate: f32,
    vibrato_depth: f32,
    vibrato_delay: f32,
    vibrato_onset: f32,
    /// `analog`, 0 to 1, and the samples since its walks last stepped.
    analog: f32,
    analog_count: u32,
    /// Notes struck since the start, for what `analog` draws per note.
    analog_hits: u32,
    /// `spread`, 0 to 1 ([`crate::stereo`]), and the highpass the side
    /// signal leaves through.
    spread: f32,
    /// Where each voice sits with it.
    seats: [crate::stereo::Seat; MAX_VOICES],
    /// Whether there is a side to put out: `spread` is over 0, or was and
    /// a note placed with it still sounds.
    wide: bool,
    side_floor: crate::stereo::SideFloor,
}

impl Default for KeysModule {
    fn default() -> Self {
        Self::new()
    }
}

impl KeysModule {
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
            voices: core::array::from_fn(|i| KeysVoice::new(i as u32)),
            voice_counter: 0,
            chorus: Chorus::new(),
            level: 0.5,
            lfo_router: ModulationRouter::new(SAMPLE_RATE, 5002),
            cutoff_base: 3000.0,
            resonance: 0.2,
            staged_cutoff: None,
            staged_resonance: None,
            voice_mode: VoiceMode::Poly,
            pitch_bend_ratio: 1.0,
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
            side_floor: crate::stereo::SideFloor::new(),
        }
    }

    /// Voice `idx`, just struck, takes its place among the voices whose key
    /// is down, and whichever of those the new count leaves no place for
    /// moves to one ([`crate::stereo::seat`]): a chord is as far left as it
    /// is right whatever its count. Unison pans its voices itself.
    fn place(&mut self, idx: usize) {
        if self.voice_mode == VoiceMode::Unison || self.spread <= 0.0 {
            self.seats[idx] = crate::stereo::Seat::new();
            return;
        }
        let held: [Option<u32>; MAX_VOICES] = core::array::from_fn(|i| {
            let v = &self.voices[i];
            (v.active && v.env.stage() != EnvStage::Release).then_some(v.age)
        });
        let silent = self.voices[idx].fresh;
        crate::stereo::seat_voice(&mut self.seats, &held, idx, silent, self.spread);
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

    /// `analog`: give each of the eight voices what its card has of its own
    /// -- tuning, cutoff, resonance -- at this setting. At 0 every voice is
    /// the voice it was built as.
    fn set_analog(&mut self, a: f32) {
        // The value it already has changes nothing: an automation sends it
        // every block, and the walks must carry on under it.
        if a == self.analog {
            return;
        }
        self.analog = a;
        let (base, res) = (self.cutoff_base, self.resonance);
        for (i, v) in self.voices.iter_mut().enumerate() {
            let card = i as u32;
            if a > 0.0 {
                let whole = analog::spread(ANALOG_SEED, 1, card) * analog::TUNE_VOICE_CENTS;
                for (k, t) in v.tune.iter_mut().enumerate() {
                    let own = analog::bi(ANALOG_SEED, 0x100 + k as u32 * 8 + card) * analog::TUNE_OSC_CENTS;
                    *t = analog::cents((whole + own) * a);
                }
                v.card_cut = math::pow2(analog::spread(ANALOG_SEED, 0x700, card) * analog::CUTOFF_OCTAVES * a);
                v.res_off = analog::bi(ANALOG_SEED, 0x800 + card) * analog::RESONANCE * a;
            } else {
                v.tune = [1.0; 2];
                v.card_cut = 1.0;
                v.res_off = 0.0;
                v.level = 1.0;
                v.amp = 1.0;
                v.amp_step = 0.0;
                v.env.stretch(1.0, 1.0, 1.0);
            }
            // Where the voice's walk is stays in its cutoff: only the card's
            // share and the walk's reach are new.
            v.cut = if a > 0.0 {
                v.card_cut * math::pow2(v.cut_walk.value() * analog::CUTOFF_WALK_OCTAVES * a)
            } else {
                1.0
            };
            v.filter.set_params(
                FilterType::LowPass,
                v.cutoff_lock.unwrap_or(base) * v.cut,
                v.res_lock.unwrap_or(res) + v.res_off,
            );
        }
    }

    /// What `analog` gives the note voice `idx` was just struck with: where
    /// its oscillators are in their cycle and on their drift when it starts
    /// from silence, a little on its attack and its decay, its level.
    fn loosen(&mut self, idx: usize) {
        let a = self.analog;
        if a <= 0.0 {
            return;
        }
        let card = idx as u32;
        let note = crate::rng::stir(ANALOG_SEED ^ 0x9E37_79B9, self.analog_hits);
        self.analog_hits = self.analog_hits.wrapping_add(1);
        let base = self.cutoff_base;
        let v = &mut self.voices[idx];
        let k = 1.0 + analog::spread(ANALOG_SEED, 0x400, card) * analog::ENV_VOICE * a;
        v.env.stretch(
            k * (1.0 + analog::bi(note, 0x500) * analog::ENV_NOTE * a),
            k * (1.0 + analog::bi(note, 0x600) * analog::ENV_NOTE * a),
            k,
        );
        v.level = analog::db(
            (analog::spread(ANALOG_SEED, 2, card) * analog::LEVEL_DB + analog::bi(note, 4) * analog::NOTE_DB) * a,
        );
        // A voice taken over while it sounds keeps its phase, its drift and
        // its walks, as it keeps its phase without `analog`: its level slides
        // to the new note's at the walks' next step.
        if !v.fresh {
            return;
        }
        let more = 1.0 + analog::DRIFT_MORE * a;
        v.osc1.set_phase(crate::rng::stir_unit(note, 0x200));
        v.osc2.set_phase(crate::rng::stir_unit(note, 0x201));
        v.osc1.start_drift(crate::rng::stir(note, 0x300), more);
        v.osc2.start_drift(crate::rng::stir(note, 0x301), more);
        v.cut_walk.start(crate::rng::stir(note, 1));
        v.loud_walk.start(crate::rng::stir(note, 3));
        v.cut = v.card_cut * math::pow2(v.cut_walk.value() * analog::CUTOFF_WALK_OCTAVES * a);
        v.filter.set_cutoff(v.cutoff_lock.unwrap_or(base) * v.cut);
        v.amp = v.level * analog::db(v.loud_walk.value() * analog::LEVEL_WALK_DB * a);
        v.amp_step = 0.0;
    }

    /// A step of every sounding voice's walks: its cutoff and its level
    /// follow. Called every [`analog::TICK`] samples while `analog` is on.
    fn wander(&mut self) {
        let a = self.analog;
        let swept = self.lfo_router.target == LfoTarget::Cutoff && self.lfo_router.enabled;
        let base = self.cutoff_base;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let to = v.level * analog::db(v.loud_walk.step() * analog::LEVEL_WALK_DB * a);
            v.amp_step = (to - v.amp) / analog::TICK as f32;
            v.cut = v.card_cut * math::pow2(v.cut_walk.step() * analog::CUTOFF_WALK_OCTAVES * a);
            // Under the LFO the filter is retuned every few samples anyway.
            if !swept {
                v.filter.set_cutoff(v.cutoff_lock.unwrap_or(base) * v.cut);
            }
        }
    }

    /// Find `count` voices to use as a group. Prefers idle voices; falls back to stealing oldest.
    fn find_voice_group(&self, count: usize) -> [usize; MAX_VOICES] {
        let mut result = [0usize; MAX_VOICES];
        let mut found = 0;

        // 1. Prefer idle voices
        for (i, v) in self.voices.iter().enumerate() {
            if found >= count {
                break;
            }
            if !v.active {
                result[found] = i;
                found += 1;
            }
        }

        if found >= count {
            return result;
        }

        // 2. Fill remaining by stealing oldest voices (by age)
        let mut age_sorted: [(usize, u32); MAX_VOICES] = [(0, u32::MAX); MAX_VOICES];
        for (i, v) in self.voices.iter().enumerate() {
            age_sorted[i] = (i, v.age);
        }
        // Simple selection sort by age ascending
        for i in 0..MAX_VOICES {
            let mut min_idx = i;
            for j in (i + 1)..MAX_VOICES {
                if age_sorted[j].1 < age_sorted[min_idx].1 {
                    min_idx = j;
                }
            }
            age_sorted.swap(i, min_idx);
        }

        // Pick from oldest, skipping any already selected
        for &(idx, _) in age_sorted.iter() {
            if found >= count {
                break;
            }
            if !result[..found].contains(&idx) {
                result[found] = idx;
                found += 1;
            }
        }

        result
    }

    pub fn set_param(&mut self, param: KeysParam, value: f32) {
        match param {
            KeysParam::Cutoff => {
                // Exponential: 200Hz at 0.0, ~2kHz at 0.5, ~20kHz at 1.0
                let freq = crate::params::KEYS_CUTOFF.to_real(value);
                self.cutoff_base = freq;
                for voice in &mut self.voices {
                    voice.filter.set_params(
                        FilterType::LowPass,
                        voice.cutoff_lock.unwrap_or(freq) * voice.cut,
                        voice.res_lock.unwrap_or(self.resonance) + voice.res_off,
                    );
                }
            }
            KeysParam::Detune => {
                for voice in &mut self.voices {
                    voice.detune = value * 0.02;
                }
            }
            KeysParam::ChorusMix => self.chorus.mix = value,
            KeysParam::Level => self.level = value,
            KeysParam::LfoRate => {
                self.lfo_router.lfo.set_rate(crate::params::LFO_RATE.to_real(value));
            }
            KeysParam::LfoDepth => {
                self.lfo_router.lfo.set_depth(value);
                self.lfo_router.enabled = value > 0.001;
            }
            KeysParam::LfoWaveform => {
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
            KeysParam::LfoTarget => {
                let idx = (value * 2.0) as u8;
                let target = match idx {
                    0 => LfoTarget::Cutoff,
                    1 => LfoTarget::Pitch,
                    _ => LfoTarget::Amplitude,
                };
                self.lfo_router.set_target(target);
            }
            KeysParam::LfoSync => {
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
            KeysParam::Analog => self.set_analog(math::clamp(value, 0.0, 1.0)),
            KeysParam::Spread => {
                // For the notes to come: one that sounds stays where it is
                // (`place`), so the side does not step.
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
            KeysParam::VoiceMode => {
                let idx = (value * 4.0) as u8;
                self.voice_mode = match idx {
                    0 => VoiceMode::Poly,
                    1 => VoiceMode::Unison,
                    2 => VoiceMode::Octave,
                    3 => VoiceMode::Fifth,
                    _ => VoiceMode::RingMod,
                };
            }
            KeysParam::VibratoRate => self.vibrato_rate = crate::params::VIBRATO_RATE.to_real(value),
            KeysParam::VibratoDepth => self.vibrato_depth = value * 0.5,
            KeysParam::Attack => {
                let a = crate::params::ENV_TIME.to_real(value) * 0.001;
                for voice in &mut self.voices {
                    voice.env.set_attack(a);
                }
            }
            KeysParam::Decay => {
                let d = 0.001 * crate::math::pow(2000.0, value);
                for voice in &mut self.voices {
                    voice.env.set_decay(d);
                }
            }
            KeysParam::Sustain => {
                for voice in &mut self.voices {
                    voice.env.set_sustain(value);
                }
            }
            KeysParam::Release => {
                let r = crate::params::ENV_TIME.to_real(value) * 0.001;
                for voice in &mut self.voices {
                    voice.env.set_release(r);
                }
            }
            KeysParam::Resonance => {
                self.resonance = value;
                for voice in &mut self.voices {
                    voice.filter.set_params(
                        FilterType::LowPass,
                        voice.cutoff_lock.unwrap_or(self.cutoff_base) * voice.cut,
                        voice.res_lock.unwrap_or(self.resonance) + voice.res_off,
                    );
                }
            }
        }
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        self.lfo_router.set_bpm(bpm);
    }

    /// Stage the filter locks of the next step, as normalized 0..1 values the
    /// way a pattern writes them. `keys` has no filter envelope, so an
    /// `edepth=` lock has nothing to reach and is not taken here.
    pub fn stage_plock(&mut self, cutoff: Option<f32>, resonance: Option<f32>) {
        self.staged_cutoff = cutoff.map(|v| crate::params::KEYS_CUTOFF.to_real(v));
        self.staged_resonance = resonance;
    }

    /// Give a voice just struck the staged locks. A voice that had none and
    /// gets none is left alone, so a song without locks renders exactly as it
    /// did before locks reached `keys`.
    fn apply_locks(&mut self, idx: usize) {
        let (cut, res) = (self.staged_cutoff, self.staged_resonance);
        let v = &mut self.voices[idx];
        if cut.is_none() && res.is_none() && v.cutoff_lock.is_none() && v.res_lock.is_none() {
            return;
        }
        v.cutoff_lock = cut;
        v.res_lock = res;
        v.filter.set_params(
            FilterType::LowPass,
            cut.unwrap_or(self.cutoff_base) * v.cut,
            res.unwrap_or(self.resonance) + v.res_off,
        );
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
            if v.env.stage() == EnvStage::Release {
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

impl KeysModule {
    /// Process a stereo block with internal per-voice panning.
    pub fn process_block_stereo(&mut self, output_l: &mut [f32], output_r: &mut [f32]) {
        let is_unison = self.voice_mode == VoiceMode::Unison;
        self.narrow();

        for i in 0..output_l.len() {
            if self.analog > 0.0 {
                self.analog_count += 1;
                if self.analog_count >= analog::TICK {
                    self.analog_count = 0;
                    self.wander();
                }
            }
            let lfo_val = self.lfo_router.next_sample();
            let mut amp_mod = 1.0;

            // Cutoff modulation: apply every 4 samples to reduce overhead
            if self.lfo_router.target == LfoTarget::Cutoff
                && self.lfo_router.enabled
                && i.is_multiple_of(crate::every(4) as usize)
            {
                // Relative (octaves), like the bass: see LFO_CUTOFF_OCTAVES.
                let ratio = crate::math::pow2(lfo_val * crate::modules::bass::LFO_CUTOFF_OCTAVES);
                for voice in &mut self.voices {
                    voice.filter.set_cutoff(voice.cutoff_lock.unwrap_or(self.cutoff_base) * ratio * voice.cut);
                }
            }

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
                    let freq = math::midi_to_freq(voice.note) * voice.freq_mult;
                    voice.osc1.set_frequency(freq * (1.0 - voice.detune) * combined_pitch * voice.tune[0]);
                    voice.osc2.set_frequency(freq * (1.0 + voice.detune) * combined_pitch * voice.tune[1]);
                }
            }

            // Amplitude modulation
            if self.lfo_router.target == LfoTarget::Amplitude && self.lfo_router.enabled {
                amp_mod = 1.0 + lfo_val;
            }

            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            let mut sum_side = 0.0f32;
            // The places are only read, and only move, when there is a side.
            let wide = self.wide && !is_unison;
            let mut active_count = 0u32;
            for (voice, seat) in self.voices.iter_mut().zip(self.seats.iter_mut()) {
                let (vl, vr) = voice.next_sample_stereo();
                sum_l += vl;
                sum_r += vr;
                if wide {
                    sum_side += (vl + vr) * seat.step();
                }
                if voice.active {
                    active_count += 1;
                }
            }

            if is_unison {
                // Skip chorus for Unison — 8 detuned voices already create thickness
                output_l[i] = sum_l * self.level * amp_mod * 0.35;
                output_r[i] = sum_r * self.level * amp_mod * 0.35;
            } else {
                // Equal-power scaling: 1/sqrt(N) prevents clipping with multiple voices
                let voice_scaler = if active_count > 1 { 1.0 / math::sqrt(active_count as f32) } else { 1.0 };
                // Non-Unison: the chord is centred, and the chorus is what opens
                // it out. Summing to mono and copying L into R made `chorus_mix`
                // a comb filter on one channel instead of the width the docs
                // promise it is.
                let mono = (sum_l + sum_r) * voice_scaler * self.level * amp_mod;
                let (cl, cr) = if self.wide {
                    // Each voice at its place: the chord's middle as it is,
                    // and a side beside it that has nothing under 120 Hz.
                    let side = self.side_floor.process(sum_side * voice_scaler * self.level * amp_mod);
                    self.chorus.process_stereo(mono - side, mono + side)
                } else {
                    self.chorus.process_stereo(mono, mono)
                };
                output_l[i] = cl;
                output_r[i] = cr;
            }
        }
    }
}

impl Module for KeysModule {
    fn process_block(&mut self, output: &mut [f32]) {
        // Delegate to stereo and downmix
        let len = output.len();
        let mut buf_l = [0.0f32; 128];
        let mut buf_r = [0.0f32; 128];
        self.process_block_stereo(&mut buf_l[..len], &mut buf_r[..len]);
        for i in 0..len {
            output[i] = (buf_l[i] + buf_r[i]) * 0.5;
        }
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        self.vibrato_onset = 0.0;
        match self.voice_mode {
            VoiceMode::Poly => {
                let idx = self.find_voice();
                self.voice_counter += 1;
                self.voices[idx].age = self.voice_counter;
                self.voices[idx].note_on(note, velocity, note, 1.0, 0.0, false);
                self.place(idx);
                self.loosen(idx);
                self.apply_locks(idx);
            }
            VoiceMode::Unison => {
                // Release all active voices first
                for voice in &mut self.voices {
                    if voice.active {
                        voice.note_off();
                    }
                }
                // Trigger all 8 voices with spread
                let cents: [f32; 8] = [-12.0, -8.0, -5.0, -2.0, 2.0, 5.0, 8.0, 12.0];
                for (i, &cent) in cents.iter().enumerate() {
                    self.voice_counter += 1;
                    self.voices[i].age = self.voice_counter;
                    let freq_mult = math::pow2(cent / 1200.0);
                    let pan = -1.0 + 2.0 * (i as f32) / 7.0;
                    self.voices[i].note_on(note, velocity, note, freq_mult, pan, false);
                    self.place(i);
                    self.loosen(i);
                    self.apply_locks(i);
                }
            }
            VoiceMode::Octave => {
                // 3 voices: note-12, note, note+12
                let group = self.find_voice_group(3);
                let notes = [note.saturating_sub(12), note, note.saturating_add(12).min(127)];
                let mults = [0.5f32, 1.0, 2.0];
                for k in 0..3 {
                    let idx = group[k];
                    self.voice_counter += 1;
                    self.voices[idx].age = self.voice_counter;
                    self.voices[idx].note_on(notes[k], velocity, note, mults[k], 0.0, false);
                    self.place(idx);
                    self.loosen(idx);
                    self.apply_locks(idx);
                }
            }
            VoiceMode::Fifth => {
                // 2 voices: note, note+7
                let group = self.find_voice_group(2);
                let notes = [note, note.saturating_add(7).min(127)];
                for k in 0..2 {
                    let idx = group[k];
                    self.voice_counter += 1;
                    self.voices[idx].age = self.voice_counter;
                    self.voices[idx].note_on(notes[k], velocity, note, 1.0, 0.0, false);
                    self.place(idx);
                    self.loosen(idx);
                    self.apply_locks(idx);
                }
            }
            VoiceMode::RingMod => {
                let idx = self.find_voice();
                self.voice_counter += 1;
                self.voices[idx].age = self.voice_counter;
                self.voices[idx].note_on(note, velocity, note, 1.0, 0.0, true);
                self.place(idx);
                self.loosen(idx);
                self.apply_locks(idx);
            }
        }
    }

    fn note_off(&mut self, note: u8) {
        // Match on root_note (not voice note) — releases entire group
        for voice in &mut self.voices {
            if voice.active && voice.root_note == note {
                voice.note_off();
                // No break — release all voices in the group
            }
        }
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.reset();
        }
        self.chorus.reset();
        self.lfo_router.reset();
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
