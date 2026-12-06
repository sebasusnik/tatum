use crate::primitives::oscillator::{Oscillator, Waveform};
use crate::primitives::envelope::Envelope;
use crate::primitives::filter::{BiquadFilter, FilterType, LadderFilter, SvfFilter};
use crate::primitives::lfo::{Lfo, LfoWaveform};
use crate::primitives::noise::NoiseGen;
use crate::effects::saturator::Saturator;
use crate::effects::tape::Tape;
use crate::effects::chorus::Chorus;
use crate::effects::phaser::Phaser;
use crate::effects::formant::Formant;
use crate::effects::bitcrusher::Bitcrusher;
use crate::effects::compressor::Compressor;
use crate::effects::limiter::Limiter;
use crate::effects::clipper::Clipper;
use crate::effects::eq::{Band, ParamEq, TiltEq, ThreeBandEq};
use crate::effects::transient::Transient;
use crate::effects::delay::Delay;
use crate::effects::glue::Glue;
use crate::effects::hall::Hall;
use crate::effects::reverb::DattorroReverb;
use crate::effects::capture::Capture;
use crate::rng::Rng;
use crate::SAMPLE_RATE;
use super::drums::{ClapState, HatState, SnareState};
extern crate alloc;
use alloc::boxed::Box;

/// Maximum number of inputs a single node can accept.
pub const MAX_NODE_INPUTS: usize = 8;

/// Where a connection lands on the node it goes into. Most carry audio, and a
/// node reads those as its inputs in the order they were wired. The rest are
/// modulation: `lfo(0.3, 0.2) > a.width` does not feed `a` a signal to
/// process, it moves one of its knobs, sample by sample, by the value coming
/// in. Several connections into the same port add up.
pub mod port {
    pub const AUDIO: u8 = 0;
    /// Linear FM on an oscillator: 1.0 swings it a whole carrier frequency
    /// either way, the Oberheim's X-mod. It stops at 0 Hz rather than running
    /// backwards through it.
    pub const FM: u8 = 1;
    /// Exponential pitch on an oscillator, in octaves: 1.0 is an octave up,
    /// 1/12 a semitone. Vibrato, or an envelope bending the note.
    pub const PITCH: u8 = 2;
    /// Hard sync: each time the signal coming in crosses zero going up, the
    /// oscillator starts its cycle again.
    pub const SYNC: u8 = 3;
    /// Pulse width, added to the pulse's own `width=`: PWM.
    pub const WIDTH: u8 = 4;
    /// A filter's cutoff, in octaves on top of wherever it is: 1.0 is an
    /// octave up. An oscillator in here is the cross-mod into the filter.
    pub const CUTOFF: u8 = 5;
    /// The `svf` mode knob, added to its `morph=`.
    pub const MORPH: u8 = 6;
    /// How fast an `lfo` turns or a `dust` fires, in octaves on top of its
    /// own rate: 1.0 is twice as fast. One modulator moving another.
    pub const RATE: u8 = 7;
    /// On a `rand`: each time what comes in rises through zero, it draws a
    /// new value. A `dust` in here gives every impulse a value of its own.
    pub const DRAW: u8 = 8;
    /// A `gain`'s amount, as a share on top of it: 0.1 is 10% more, -1 is
    /// silence. Tremolo, or a level that differs from note to note.
    pub const AMOUNT: u8 = 9;
    /// A `pan` node's position, added to the one it is written with: -1 is
    /// all the way left, 1 right. A `rand` in here puts each note somewhere
    /// of its own, an `lfo` or a `wander` moves it.
    pub const PAN: u8 = 10;
    /// An envelope's times, each in octaves of time on top of what is
    /// written: 1.0 is twice as long, -1.0 half. Read once, as the note
    /// starts. `DECAY` is also a drum node's: how long the hit rings.
    pub const ATTACK: u8 = 11;
    pub const DECAY: u8 = 12;
    pub const RELEASE: u8 = 13;
    /// An `svf`'s `ring=`, in octaves of time on top of it.
    pub const RING: u8 = 14;
    pub const COUNT: usize = 15;

    pub const NAMES: [(&str, u8); 14] = [
        ("fm", FM),
        ("pitch", PITCH),
        ("sync", SYNC),
        ("width", WIDTH),
        ("cutoff", CUTOFF),
        ("morph", MORPH),
        ("rate", RATE),
        ("draw", DRAW),
        ("amount", AMOUNT),
        ("pan", PAN),
        ("attack", ATTACK),
        ("decay", DECAY),
        ("release", RELEASE),
        ("ring", RING),
    ];

    pub fn from_name(name: &str) -> Option<u8> {
        NAMES.iter().find(|(n, _)| *n == name).map(|&(_, p)| p)
    }

    pub const fn bit(port: u8) -> u16 {
        1 << port
    }
}

/// One step of an FX chain: what to build, and how much of it to hear.
///
/// `wet` is the universal bypass. At 0 the engine skips the node's processing
/// entirely rather than multiplying its output by zero, so a chain of effects
/// that are switched off costs nothing -- the same reasoning as a muted track.
/// At 1 the node replaces the signal; in between it is blended against the dry.
/// It is deliberately separate from the `mix` some nodes declare, which is
/// those nodes' own internal wet amount and has nothing to do with bypassing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChainStep {
    pub spec: NodeSpec,
    pub wet: f32,
}

impl ChainStep {
    pub fn full(spec: NodeSpec) -> Self {
        Self { spec, wet: 1.0 }
    }
}

// ── NodeSpec: lightweight description for creating nodes ──

/// Describes how to create a node. Stored in GraphTemplate.
/// Small, Copy-able, no heap allocations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeSpec {
    Osc {
        waveform: Waveform,
        freq: f32,
        drift_seed: u32,
        fixed: bool,
        pitch_semitones: f32,
        /// Hz added to the note at its start, falling away with `pitch_decay`:
        /// the click of pitch a plucked bass or a lead has on its attack.
        pitch_env: f32,
        /// How long that fall lasts, in seconds, timed as an envelope stage is.
        pitch_decay: f32,
    },
    /// Oscillator with built-in pitch envelope (exponential sweep from start→end).
    /// Used for drum body synthesis (kick, tom). Not MIDI-note tracked.
    /// With `mid_freq` under `start_freq` the sweep has two stages: a fast
    /// drop from start to mid at `fast`, laid over the slow one from mid to
    /// end at `decay` -- the snap of a kick's hit, then its body falling.
    PitchOsc {
        waveform: Waveform,
        start_freq: f32,
        end_freq: f32,
        decay: f32,
        mid_freq: f32,
        fast: f32,
    },
    /// A whole kick: a two-stage sweep onto `note`, a level held and then
    /// released, a click and a saturator, timed in milliseconds. Not
    /// MIDI-note tracked, and deaf to the note's end: every hit plays whole.
    Kick {
        /// Hz the body settles on.
        note: f32,
        /// Hz at the hit.
        start: f32,
        /// Hz where the snap hands over to the body.
        knee: f32,
        /// ms the snap takes to fall to 10% of its span.
        snap_ms: f32,
        /// Hz of a third, fastest stage over the start: the tick of pitch a
        /// hit has in its first milliseconds. Equal to `start`, none.
        chirp: f32,
        /// ms the chirp takes to fall to 10% of its span.
        chirp_ms: f32,
        /// ms until the pitch is within 10% of `note`.
        body_ms: f32,
        attack_ms: f32,
        hold_ms: f32,
        /// dB the level sinks across the hold (0 or negative): a top that
        /// leans before the release takes it.
        sag_db: f32,
        /// ms from the end of the hold to -60 dB.
        release_ms: f32,
        /// Where the sine starts, in cycles: 0 at the zero crossing, 0.25 at the top.
        phase: f32,
        /// Linear level of the click against the body; 0 is none.
        click: f32,
        /// Hz the click is centred on.
        tone: f32,
        /// 0 clean to 1 heavy.
        drive: f32,
        /// Share the hold and the release sway by, hit to hit; 0, none.
        vary: f32,
        /// Share the pitch sways by, hit to hit; 0, none.
        vary_pitch: f32,
    },
    /// A whole hat: six inharmonic square partials and noise through a band
    /// and a highpass, falling 60 dB in `decay_ms`. Deaf to the note and to
    /// its end, like the kick.
    Hat {
        /// ms from the hit to -60 dB.
        decay_ms: f32,
        /// Hz the band is centred on.
        band: f32,
        /// Hz under which it is cut.
        floor: f32,
        /// Share of noise against the metal, 0..1.
        noise: f32,
        /// Hz of the lowest of the six partials.
        pitch: f32,
        /// What brings the hat these arguments make to the level every hat
        /// has, found when it is compiled (`drums::hat_gain`); 1, as it is.
        gain: f32,
        /// Share the decay sways by, hit to hit; 0, none.
        vary: f32,
    },
    /// A whole snare: a body of two modes dropping onto `note`, and noise
    /// through a band for the wires, each with its own decay.
    Snare {
        /// Hz the body's lower mode settles on.
        note: f32,
        /// ms the drop takes to come within 10% of the note.
        snap_ms: f32,
        /// ms the body takes to fall 60 dB.
        body_ms: f32,
        /// ms the wires take to fall 60 dB.
        wires_ms: f32,
        /// Hz the wires' band is centred on.
        band: f32,
        /// Share of wires against body, 0..1.
        balance: f32,
        /// 0 clean to 1 heavy.
        drive: f32,
        /// Share the two decays sway by, hit to hit; 0, none.
        vary: f32,
    },
    /// A whole clap: `bursts` short bursts of noise in a band, `spacing_ms`
    /// apart, the last one falling 60 dB in `tail_ms`.
    Clap {
        /// How many bursts, the one that rings out included; a whole number.
        bursts: f32,
        spacing_ms: f32,
        tail_ms: f32,
        /// Hz the band is centred on.
        band: f32,
        /// Share the spacing and the tail sway by, hit to hit; 0, none.
        vary: f32,
    },
    Noise {
        seed: u32,
    },
    /// `bars` > 0: a cycle that many bars long, read off the song's position
    /// (see [`BarLfo`]); `phase` is where in the cycle a bar line falls.
    Lfo {
        rate: f32,
        depth: f32,
        bars: f32,
        phase: f32,
        shape: LfoWaveform,
        /// What a sample-and-hold draws its values from.
        seed: u32,
    },
    /// The note's velocity (0..1) times `depth`, held for the note.
    Vel {
        depth: f32,
    },
    /// The note's pitch, in octaves over `from` Hz, times `depth`; it follows
    /// a slide as the oscillators do.
    Key {
        depth: f32,
        from: f32,
    },
    /// One random value per note, held; drawn again on each impulse into its
    /// `draw` port. See [`RandState`].
    Rand {
        /// How far from zero it can land, in whatever the port it goes into counts in.
        spread: f32,
        /// -1 only downwards, 0 both ways, 1 only upwards.
        bias: f32,
        /// ms a newly drawn value takes to arrive from the one before; 0, at once.
        glide_ms: f32,
        seed: u32,
    },
    /// A smooth random curve that never repeats, the same for every voice of
    /// the instrument. See [`WanderState`].
    Wander {
        /// New destinations a second, on average.
        rate: f32,
        depth: f32,
        /// 0 a steady clock, 1 as uneven as it gets.
        jitter: f32,
        seed: u32,
    },
    /// Impulses at random moments. See [`DustState`].
    Dust {
        /// Impulses a second, on average.
        density: f32,
        /// 0 a steady clock, 1 gaps as random as a Geiger counter's.
        jitter: f32,
        /// dB between the loudest impulse and the quietest.
        spread_db: f32,
        /// dB of the loudest against one sample at full scale.
        level_db: f32,
        seed: u32,
    },
    Env {
        a: f32,
        d: f32,
        s: f32,
        r: f32,
    },
    Biquad {
        filter_type: FilterType,
        cutoff: f32,
        resonance: f32,
        env_attack: f32,
        env_decay: f32,
        env_sustain: f32,
        env_release: f32,
        env_depth: f32,
        lfo: FilterLfo,
    },
    Ladder {
        cutoff: f32,
        resonance: f32,
        env_attack: f32,
        env_decay: f32,
        env_sustain: f32,
        env_release: f32,
        env_depth: f32,
        lfo: FilterLfo,
    },
    /// SEM-style state-variable filter: `morph` 0 lowpass, 0.5 notch, 1
    /// highpass, or the bandpass when `bandpass` is set.
    Svf {
        cutoff: f32,
        resonance: f32,
        morph: f32,
        bandpass: bool,
        /// `ring=`, ms: the ring asked for in place of the resonance; 0, none.
        ring: f32,
        env_attack: f32,
        env_decay: f32,
        env_sustain: f32,
        env_release: f32,
        env_depth: f32,
        lfo: FilterLfo,
    },
    /// Stereo auto-panner: slow LFO moves the signal between L and R.
    AutoPan {
        hz: f32,
        bars: f32,
        depth: f32,
    },
    /// Stereo panner driven by the signal's own envelope rather than an LFO.
    PanEnv {
        depth: f32,
        attack_ms: f32,
        release_ms: f32,
    },
    /// Envelope filter: a resonant filter whose cutoff the signal's own
    /// envelope sweeps. `mode` is 0 lowpass, 1 bandpass, 2 highpass.
    AutoWah {
        sens: f32,
        base: f32,
        range: f32,
        q: f32,
        attack_ms: f32,
        release_ms: f32,
        mode: u8,
        down: bool,
        wobble: f32,
        wobble_hz: f32,
    },
    /// Swept allpass phaser.
    Phaser {
        mix: f32,
        hz: f32,
        bars: f32,
        stages: u8,
        feedback: f32,
        depth: f32,
    },
    /// Vowel formant filter morphing between two vowels.
    Vowel {
        from: u8,
        to: u8,
        hz: f32,
        bars: f32,
        mix: f32,
    },
    Mix,
    Gain {
        amount: f32,
    },
    Vca,
    /// Puts what goes through it somewhere between the speakers
    /// ([`crate::stereo`]): what makes an instrument's voice stereo.
    Pan {
        /// -1 left to 1 right.
        pos: f32,
    },
    Saturator {
        drive: f32,
    },
    /// A tape machine: each of its arguments at its value, and what its hiss
    /// is drawn from (the name of what it stands in, not its place there).
    Tape {
        set: crate::effects::tape::Settings,
        seed: u32,
    },
    Chorus {
        mix: f32,
        /// Hz of the sweep.
        rate: f32,
        /// ms the tap sweeps each way, and ms where it rests.
        depth: f32,
        delay: f32,
        /// The bucket-brigade character, 0 to 1.
        bbd: f32,
    },
    Bitcrusher {
        bits: f32,
        rate: f32,
    },
    Compressor {
        threshold_db: f32,
        ratio: f32,
        attack_ms: f32,
        release_ms: f32,
        makeup: f32,
    },
    Limiter {
        threshold: f32,
    },
    TiltEq {
        amount: f32,
    },
    ThreeBandEq {
        low: f32,
        mid: f32,
        high: f32,
    },
    /// One parametric band: a bell or a shelf at any frequency.
    ParamEq {
        band: Band,
        freq: f32,
        gain_db: f32,
        q: f32,
    },
    /// Antialiased hard clipper.
    Clip {
        drive: f32,
        ceiling: f32,
        /// Cut again at the sample rate itself: nothing tops the ceiling.
        exact: bool,
    },
    /// Transient shaper: attack and sustain in dB.
    Transient {
        attack_db: f32,
        sustain_db: f32,
    },
    /// The bus compressor that sets itself against the song's level.
    Glue {
        amount: f32,
        ratio: f32,
        attack_ms: f32,
        /// 0: the release that follows the programme.
        release_ms: f32,
        /// The detector's highpass, Hz; 0 for none.
        hp: f32,
    },
    /// Everything under `freq` to the middle.
    BassMono {
        freq: f32,
    },
    /// Delay: its time is `sync_div` of a whole note at the song's tempo.
    /// `damp`, `low` and `drive` work on what is fed back; all 0 leaves it be.
    Delay {
        sync_div: f32,
        feedback: f32,
        wow: f32,
        flutter: f32,
        damp: f32,
        low: f32,
        drive: f32,
        /// Share the time is off the grid by: 0.011 plays 1.1% long.
        offset: f32,
    },
    /// Reverb (bus/master chain only, not per-voice).
    Reverb {
        room_size: f32,
    },
    /// The hall (the send's reverb, as a node), wet only.
    Hall {
        size: f32,
        damp: f32,
        low: f32,
        /// `mod`: how far the tank's lines breathe.
        depth: f32,
        /// Milliseconds.
        predelay: f32,
        /// Milliseconds over which the tail builds up.
        attack: f32,
        /// How far the highs outlast the middle.
        air: f32,
        /// How much of an early digital box it is.
        grain: f32,
    },
    /// Record a window of the chain's output and loop it back. The window is
    /// already in samples: the compiler resolves `bars` against the song's
    /// slowest tempo so the buffer can be allocated when the chain is built.
    Capture {
        samples: u32,
        start_samples: u32,
        speed: f32,
        reverse: bool,
        mix: f32,
    },
    Output,
}

/// LFO settings on a filter node. `bars` > 0 syncs one cycle to that many
/// bars (needs the chain's tempo); otherwise `hz` is used. `depth` in Hz.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FilterLfo {
    pub hz: f32,
    pub bars: f32,
    pub depth: f32,
}

/// How fast the peak reference forgets, per sample: about four seconds, long
/// enough to span the gap between two chords.
const PANENV_PEAK_FALL: f32 = crate::per_sample(0.999996);
/// Below this the follower is dividing noise by noise; hold the last position.
const PANENV_FLOOR: f32 = 1.0e-4;
/// One-pole on the pan position itself, about 30 ms, so it can never jump.
const PANENV_SLEW: f32 = 0.0007;

/// One-pole coefficient for a time constant in milliseconds.
fn coeff(ms: f32) -> f32 {
    let t = (ms * 0.001 * SAMPLE_RATE).max(1.0);
    1.0 - crate::math::exp(-1.0 / t)
}

fn make_lfo(hz: f32) -> Lfo {
    let mut lfo = Lfo::new(SAMPLE_RATE);
    lfo.set_rate(if hz > 0.0 { hz } else { 0.25 });
    lfo.set_depth(1.0);
    lfo.set_waveform(crate::primitives::lfo::LfoWaveform::Sine);
    lfo
}

impl NodeSpec {
    /// Convenience: ladder with no filter envelope (backward compat).
    pub fn ladder(cutoff: f32, resonance: f32) -> Self {
        NodeSpec::Ladder {
            cutoff,
            resonance,
            env_attack: 0.005,
            env_decay: 0.2,
            env_sustain: 0.0,
            env_release: 0.1,
            env_depth: 0.0,
            lfo: FilterLfo::default(),
        }
    }

    /// Convenience: biquad with no filter envelope (backward compat).
    pub fn biquad(filter_type: FilterType, cutoff: f32, resonance: f32) -> Self {
        NodeSpec::Biquad {
            filter_type,
            cutoff,
            resonance,
            env_attack: 0.005,
            env_decay: 0.2,
            env_sustain: 0.0,
            env_release: 0.1,
            env_depth: 0.0,
            lfo: FilterLfo::default(),
        }
    }

    /// Create a fresh NodeKind from this spec.
    pub fn instantiate(&self) -> NodeKind {
        match *self {
            NodeSpec::Osc { waveform, freq, drift_seed, pitch_env, pitch_decay, .. } => {
                let mut osc = Oscillator::new(waveform, SAMPLE_RATE);
                osc.set_drift_seed(drift_seed);
                let mut note_osc = NoteOsc {
                    osc,
                    base: freq,
                    env: pitch_env,
                    env_coeff: crate::primitives::envelope::stage_coeff(pitch_decay.max(1e-4), SAMPLE_RATE),
                    duty: if let Waveform::Pulse(d) = waveform { d } else { 0.5 },
                    mods: OscMods::default(),
                };
                note_osc.set_frequency(freq);
                NodeKind::Osc(note_osc)
            }
            NodeSpec::PitchOsc { waveform, start_freq, end_freq, decay, mid_freq, fast } => {
                let mut osc = Oscillator::new(waveform, SAMPLE_RATE);
                osc.set_frequency(start_freq);
                osc.set_drift_enabled(false); // drums don't need drift
                NodeKind::PitchOsc(PitchOscState {
                    osc,
                    current_freq: mid_freq,
                    end_freq,
                    // Written per sample at 44.1 kHz, as the docs say: the
                    // same sweep at any rate.
                    decay: crate::per_sample(decay),
                    fast_part: start_freq - mid_freq,
                    fast: crate::per_sample(fast),
                })
            }
            NodeSpec::Kick { .. } => NodeKind::Kick(KickState::new(self)),
            NodeSpec::Hat { .. } => NodeKind::Hat(HatState::new(self)),
            NodeSpec::Snare { .. } => NodeKind::Snare(SnareState::new(self)),
            NodeSpec::Clap { .. } => NodeKind::Clap(ClapState::new(self)),
            NodeSpec::Noise { seed } => NodeKind::Noise(NoiseGen::new(seed)),
            NodeSpec::Lfo { depth, bars, phase, shape, seed, .. } if bars > 0.0 => NodeKind::BarLfo(BarLfo {
                beat: BarClock::new(),
                clock: 0,
                per_bar: 1.0 / bars as f64,
                phase,
                depth,
                shape,
                seed,
            }),
            NodeSpec::Vel { depth } => NodeKind::Vel { depth, value: depth },
            NodeSpec::Key { depth, from } => NodeKind::Key { depth, from, value: 0.0 },
            NodeSpec::Lfo { rate, depth, shape, seed, .. } => {
                let mut lfo = Lfo::new(SAMPLE_RATE);
                lfo.set_rate(rate);
                lfo.set_swing(depth);
                if shape != LfoWaveform::Sine {
                    lfo.set_waveform(shape);
                    lfo.seed(seed);
                }
                NodeKind::Lfo(lfo)
            }
            NodeSpec::Rand { .. } => NodeKind::Rand(RandState::new(self, 0)),
            NodeSpec::Wander { .. } => NodeKind::Wander(WanderState::new(self, 0)),
            NodeSpec::Dust { .. } => NodeKind::Dust(DustState::new(self, 0)),
            NodeSpec::Env { a, d, s, r } => {
                let mut env = Envelope::new(SAMPLE_RATE);
                env.set_adsr_long(a, d, s, r);
                NodeKind::Env(env)
            }
            NodeSpec::Biquad {
                filter_type,
                cutoff,
                resonance,
                env_attack,
                env_decay,
                env_sustain,
                env_release,
                env_depth,
                lfo,
            } => {
                let mut f = BiquadFilter::new(SAMPLE_RATE);
                f.set_params(filter_type, cutoff, resonance);
                let mut fr = BiquadFilter::new(SAMPLE_RATE);
                fr.set_params(filter_type, cutoff, resonance);
                // A band written in a song is as wide as its Q says.
                f.match_analog_band();
                fr.match_analog_band();
                let mut env = Envelope::new(SAMPLE_RATE);
                env.set_adsr(env_attack, env_decay, env_sustain, env_release);
                NodeKind::Biquad(ModBiquad {
                    filter: f,
                    filter_r: fr,
                    env,
                    base_cutoff: cutoff,
                    env_depth,
                    velocity: 1.0,
                    lfo: make_lfo(lfo.hz),
                    lfo_depth: lfo.depth,
                    lfo_bars: lfo.bars,
                    lfo_tick: 0,
                    glide_to: 0.0,
                })
            }
            NodeSpec::AutoPan { hz, bars, depth } => NodeKind::AutoPan { lfo: make_lfo(hz), bars, depth },
            NodeSpec::AutoWah { sens, base, range, q, attack_ms, release_ms, mode, down, wobble, wobble_hz } => {
                let ft = match mode {
                    1 => FilterType::BandPass,
                    2 => FilterType::HighPass,
                    _ => FilterType::LowPass,
                };
                let mut fl = BiquadFilter::new(SAMPLE_RATE);
                fl.set_params(ft, base, q);
                let mut fr = BiquadFilter::new(SAMPLE_RATE);
                fr.set_params(ft, base, q);
                NodeKind::AutoWah {
                    left: fl,
                    right: fr,
                    sens,
                    base,
                    range,
                    q,
                    atk: coeff(attack_ms),
                    rel: coeff(release_ms),
                    down,
                    env: 0.0,
                    peak: 0.0,
                    cutoff: base,
                    tick: 0,
                    wobble,
                    wob_inc: wobble_hz / SAMPLE_RATE,
                    wob_phase: 0.0,
                }
            }
            NodeSpec::PanEnv { depth, attack_ms, release_ms } => {
                NodeKind::PanEnv { depth, atk: coeff(attack_ms), rel: coeff(release_ms), env: 0.0, peak: 0.0, pos: 0.0 }
            }
            NodeSpec::Phaser { mix, hz, bars, stages, feedback, depth } => {
                NodeKind::Phaser(Phaser::new(mix, hz, bars, stages as usize, feedback, depth))
            }
            NodeSpec::Capture { samples, start_samples, speed, reverse, mix } => {
                NodeKind::Capture(Capture::new(samples, start_samples, speed, reverse, mix))
            }
            NodeSpec::Vowel { from, to, hz, bars, mix } => NodeKind::Vowel(Formant::new(from, to, hz, bars, mix)),
            NodeSpec::Ladder { cutoff, resonance, env_attack, env_decay, env_sustain, env_release, env_depth, lfo } => {
                let mut f = LadderFilter::new(SAMPLE_RATE);
                f.set_params(cutoff, resonance);
                let mut fr = LadderFilter::new(SAMPLE_RATE);
                fr.set_params(cutoff, resonance);
                let mut env = Envelope::new(SAMPLE_RATE);
                env.set_adsr(env_attack, env_decay, env_sustain, env_release);
                NodeKind::Ladder(ModLadder {
                    filter: f,
                    filter_r: fr,
                    env,
                    base_cutoff: cutoff,
                    env_depth,
                    velocity: 1.0,
                    lfo: make_lfo(lfo.hz),
                    lfo_depth: lfo.depth,
                    lfo_bars: lfo.bars,
                    lfo_tick: 0,
                    glide_to: 0.0,
                    cut_mod: None,
                })
            }
            NodeSpec::Svf {
                cutoff,
                resonance,
                morph,
                bandpass,
                ring,
                env_attack,
                env_decay,
                env_sustain,
                env_release,
                env_depth,
                lfo,
            } => {
                let mut f = SvfFilter::new(SAMPLE_RATE);
                f.set_params(cutoff, resonance);
                f.set_ring(ring * 0.001);
                let mut fr = SvfFilter::new(SAMPLE_RATE);
                fr.set_params(cutoff, resonance);
                fr.set_ring(ring * 0.001);
                let mut env = Envelope::new(SAMPLE_RATE);
                env.set_adsr(env_attack, env_decay, env_sustain, env_release);
                NodeKind::Svf(ModSvf {
                    filter: f,
                    filter_r: fr,
                    env,
                    base_cutoff: cutoff,
                    env_depth,
                    velocity: 1.0,
                    lfo: make_lfo(lfo.hz),
                    lfo_depth: lfo.depth,
                    lfo_bars: lfo.bars,
                    lfo_tick: 0,
                    glide_to: 0.0,
                    cut_mod: None,
                    morph,
                    morph_mod: 0.0,
                    bandpass,
                    ring: ring * 0.001,
                    ring_mod: 0.0,
                })
            }
            NodeSpec::Mix => NodeKind::Mix,
            NodeSpec::Gain { amount } => NodeKind::Gain(amount),
            NodeSpec::Vca => NodeKind::Vca,
            NodeSpec::Pan { pos } => NodeKind::Pan { pos, by: 0.0 },
            NodeSpec::Saturator { drive } => NodeKind::Saturator(Saturator::new(drive)),
            NodeSpec::Tape { set, seed } => NodeKind::Tape(Box::new(Tape::new(set, seed))),
            NodeSpec::Chorus { mix, rate, depth, delay, bbd } => {
                let mut c = Box::new(Chorus::new());
                c.set_mix(mix);
                c.set_rate(rate);
                c.set_delay_ms(delay);
                c.set_depth_ms(depth);
                c.set_bbd(bbd);
                NodeKind::Chorus(c)
            }
            NodeSpec::Bitcrusher { bits, rate } => {
                let mut bc = Bitcrusher::new();
                bc.set_bit_depth(bits);
                bc.set_rate_reduce(rate);
                NodeKind::Bitcrusher(bc)
            }
            NodeSpec::Compressor { threshold_db, ratio, attack_ms, release_ms, makeup } => {
                let mut c = Compressor::new(SAMPLE_RATE);
                c.set_threshold(threshold_db);
                c.set_ratio(ratio);
                c.set_attack(attack_ms);
                c.set_release(release_ms);
                c.set_makeup(makeup);
                NodeKind::Compressor(c)
            }
            NodeSpec::Limiter { threshold } => {
                let mut l = Limiter::new(SAMPLE_RATE);
                l.set_threshold(threshold);
                NodeKind::Limiter(l)
            }
            NodeSpec::TiltEq { amount } => {
                let mut eq = TiltEq::new(SAMPLE_RATE);
                eq.set_tilt(amount);
                NodeKind::TiltEq(eq)
            }
            NodeSpec::ThreeBandEq { low, mid, high } => {
                let mut eq = ThreeBandEq::new(SAMPLE_RATE);
                eq.set_low(low);
                eq.set_mid(mid);
                eq.set_high(high);
                NodeKind::ThreeBandEq(eq)
            }
            NodeSpec::ParamEq { band, freq, gain_db, q } => {
                NodeKind::ParamEq(ParamEq::new(band, freq, gain_db, q, SAMPLE_RATE))
            }
            NodeSpec::Clip { drive, ceiling, exact } => {
                let mut c = Clipper::new(drive, ceiling);
                c.set_exact(exact);
                NodeKind::Clip(c)
            }
            NodeSpec::Transient { attack_db, sustain_db } => {
                NodeKind::Transient(Transient::new(attack_db, sustain_db, SAMPLE_RATE))
            }
            NodeSpec::Glue { amount, ratio, attack_ms, release_ms, hp } => {
                let mut g = Glue::new(amount);
                g.set_ratio(ratio);
                g.set_attack(attack_ms);
                g.set_release(release_ms);
                g.set_hp(hp);
                NodeKind::Glue(g)
            }
            NodeSpec::BassMono { freq } => NodeKind::BassMono(crate::stereo::BassMono::new(freq)),
            NodeSpec::Delay { .. } => {
                // A line for each voice, so two seconds and not the four of
                // a chain: 16 voices of it are 11.3 MB a track at 44.1 kHz.
                // The same length whatever the song's tempo, so a division
                // is halved only when it is over two seconds at the tempo
                // playing, live as in a render.
                // A voice is told the tempo when a note starts it; until
                // then the division is taken at 120 BPM.
                let mut d = Delay::new(SAMPLE_RATE, crate::effects::delay::VOICE_MAX_SECONDS);
                self.set_delay(&mut d, 120.0);
                NodeKind::Delay(d)
            }
            NodeSpec::Reverb { room_size } => {
                let mut r = Box::new(DattorroReverb::new(SAMPLE_RATE));
                r.set_room_size(room_size);
                r.set_mix(1.0); // wet-only for sends
                NodeKind::Reverb(r)
            }
            NodeSpec::Hall { .. } => {
                let mut h = Box::new(Hall::new());
                self.set_hall(&mut h);
                NodeKind::Hall(h)
            }
            NodeSpec::Output => NodeKind::Output,
        }
    }

    /// As `instantiate`, for a chain (a track's, a bus's, the master's, a
    /// return's): a delay gets the whole four seconds a chain delay may
    /// have, whatever tempo the song declares. A line made to the measure of
    /// the tempo it was built at would halve a division that a slower tempo
    /// reached later (an edit of the `tempo` line, a set's step entered at
    /// the tempo of the one before it, a blend) and that the same text built
    /// at that tempo would play whole; with one length for every chain delay
    /// a division is halved only when it is over four seconds at the tempo
    /// playing, the same live and in a render. `bpm` is the tempo it starts
    /// at, until the engine tells it its own (`set_bpm`).
    pub fn instantiate_in_chain(&self, bpm: f32) -> NodeKind {
        match *self {
            NodeSpec::Delay { .. } => {
                let mut d = Delay::new(SAMPLE_RATE, crate::effects::delay::CHAIN_MAX_SECONDS);
                self.set_delay(&mut d, bpm.max(20.0));
                NodeKind::Delay(d)
            }
            _ => self.instantiate(),
        }
    }

    /// Everything a `hall(...)` is written with, onto a hall.
    fn set_hall(&self, h: &mut Hall) {
        if let NodeSpec::Hall { size, damp, low, depth, predelay, attack, air, grain } = *self {
            h.set_room_size(size);
            h.set_damping(damp);
            h.set_low(low);
            h.set_mod(depth);
            h.set_pre_delay(predelay);
            h.set_attack(attack);
            h.set_air(air);
            h.set_grain(grain);
        }
    }

    /// Everything a `delay(...)` is written with, onto a line: wet only (a
    /// chain's own `wet=` blends it), its division at `bpm`.
    fn set_delay(&self, d: &mut Delay, bpm: f32) {
        if let NodeSpec::Delay { sync_div, feedback, wow, flutter, damp, low, drive, offset } = *self {
            d.set_offset(offset);
            d.set_feedback(feedback);
            d.set_wow(wow);
            d.set_flutter(flutter);
            d.set_damp(damp);
            d.set_low(low);
            d.set_drive(drive);
            d.set_mix(1.0);
            d.set_division(sync_div, bpm);
        }
    }

    pub fn is_oscillator(&self) -> bool {
        matches!(self, NodeSpec::Osc { fixed: false, .. })
    }

    pub fn is_pitch_osc(&self) -> bool {
        matches!(self, NodeSpec::PitchOsc { .. })
    }

    /// The nodes a note has to be told its number, its moment and how hard
    /// it was struck: what they play is drawn from those. See
    /// [`NodeKind::strike`].
    pub fn is_random(&self) -> bool {
        match self {
            NodeSpec::Rand { .. }
            | NodeSpec::Wander { .. }
            | NodeSpec::Dust { .. }
            | NodeSpec::Tape { .. }
            | NodeSpec::Vel { .. } => true,
            NodeSpec::Lfo { bars, shape, .. } => *bars > 0.0 || *shape == LfoWaveform::SampleHold,
            _ => false,
        }
    }

    /// The nodes whose sweep is written in bars (`bars=`, a filter's
    /// `lfo_bars=`): they have to be told the tempo, by every note, since a
    /// note makes them anew. See [`NodeKind::set_bpm`].
    pub fn follows_tempo(&self) -> bool {
        match self {
            NodeSpec::Phaser { bars, .. } | NodeSpec::Vowel { bars, .. } | NodeSpec::AutoPan { bars, .. } => {
                *bars > 0.0
            }
            NodeSpec::Biquad { lfo, .. } | NodeSpec::Ladder { lfo, .. } | NodeSpec::Svf { lfo, .. } => lfo.bars > 0.0,
            // A delay's time is a note division: always.
            NodeSpec::Delay { .. } => true,
            _ => false,
        }
    }

    /// A node the voice waits on: it ends when every one of these is idle.
    /// A kick carries its own level, so it is one, though it brings no VCA;
    /// so do a hat, a snare and a clap.
    pub fn is_envelope(&self) -> bool {
        matches!(
            self,
            NodeSpec::Env { .. }
                | NodeSpec::Kick { .. }
                | NodeSpec::Hat { .. }
                | NodeSpec::Snare { .. }
                | NodeSpec::Clap { .. }
        )
    }

    /// A drum node with `vary=`: it is made again for each hit by the hit's
    /// number ([`NodeKind::renew_hit`]).
    pub fn sways(&self) -> bool {
        match *self {
            NodeSpec::Kick { vary, vary_pitch, .. } => vary > 0.0 || vary_pitch > 0.0,
            NodeSpec::Hat { vary, .. } | NodeSpec::Snare { vary, .. } | NodeSpec::Clap { vary, .. } => vary > 0.0,
            _ => false,
        }
    }

    /// A node whose two channels differ whatever goes in: a `pan`, and the
    /// effects that are stereo by nature. In an instrument a `pan` node or a
    /// `pan=` made stereo these run both their channels; in any other, one
    /// with `spread` alone too, they are the mono nodes they always were.
    pub fn makes_stereo(&self) -> bool {
        matches!(
            self,
            NodeSpec::Pan { .. }
                | NodeSpec::AutoPan { .. }
                | NodeSpec::PanEnv { .. }
                | NodeSpec::Chorus { .. }
                | NodeSpec::Phaser { .. }
                | NodeSpec::Delay { .. }
                | NodeSpec::Reverb { .. }
                | NodeSpec::Hall { .. }
        )
    }

    pub fn is_filter(&self) -> bool {
        matches!(self, NodeSpec::Ladder { .. } | NodeSpec::Biquad { .. } | NodeSpec::Svf { .. })
    }

    pub fn has_filter_env(&self) -> bool {
        match self {
            NodeSpec::Ladder { env_depth, .. }
            | NodeSpec::Biquad { env_depth, .. }
            | NodeSpec::Svf { env_depth, .. } => *env_depth > 0.0,
            _ => false,
        }
    }
}

// ── Modulated filter wrappers ──

/// Ladder filter with built-in filter envelope for per-note cutoff sweeps.
///
/// Two filters, one per channel. A single one processed twice per stereo frame
/// runs at twice its design rate — a `lowpass(3400)` measured its -3 dB corner
/// at 7681 Hz — and mixes the channels through one set of state registers.
pub struct ModLadder {
    pub filter: LadderFilter,
    pub filter_r: LadderFilter,
    pub env: Envelope,
    pub base_cutoff: f32,
    pub env_depth: f32,
    pub velocity: f32,
    pub lfo: Lfo,
    pub lfo_depth: f32,
    pub lfo_bars: f32,
    pub lfo_tick: u32,
    /// Where a knob is taking the cutoff, while it gets there; 0 when still.
    /// See [`glide_cutoff`].
    pub glide_to: f32,
    /// Octaves the `cutoff` port moves it by this sample, when something is
    /// wired there.
    pub cut_mod: Option<f32>,
}

impl ModLadder {
    pub fn gate_on(&mut self) {
        if self.env_depth > 0.0 {
            self.env.gate_on();
        }
    }

    pub fn gate_off(&mut self) {
        if self.env_depth > 0.0 {
            self.env.gate_off();
        }
    }

    pub fn set_velocity(&mut self, vel: f32) {
        self.velocity = vel;
    }

    /// Advance the envelope and LFO one frame and retune both filters. Called
    /// once per frame, mono or stereo, so the modulation runs at the same rate
    /// either way.
    #[inline]
    fn tick_cutoff(&mut self) {
        if let Some(cutoff) = next_cutoff(
            &mut self.base_cutoff,
            &mut self.glide_to,
            &mut self.lfo_tick,
            &mut self.env,
            self.env_depth,
            &mut self.lfo,
            self.lfo_depth,
            self.cut_mod,
        ) {
            self.filter.set_cutoff(cutoff);
            self.filter_r.set_cutoff(cutoff);
        }
    }

    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        self.tick_cutoff();
        self.filter.process(input)
    }

    /// One filter per channel: see the note on the struct.
    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.tick_cutoff();
        (self.filter.process(l), self.filter_r.process(r))
    }

    /// Retune a bar-synced LFO to the song tempo (4/4).
    pub fn set_bpm(&mut self, bpm: f32) {
        if self.lfo_bars > 0.0 {
            self.lfo.set_rate(bpm / 60.0 / 4.0 / self.lfo_bars);
        }
    }

    pub fn reset(&mut self) {
        self.filter.reset();
        self.filter_r.reset();
        self.env.reset();
    }
}

/// One frame of a filter's cutoff modulation: the envelope, the LFO and a
/// knob gliding, shared by every filter node. Returns the cutoff to retune to,
/// or `None` when it stays where it is.
///
/// With nothing wired into its `cutoff` port a filter retunes every 8 samples
/// for an LFO alone, which is plenty for a sweep. With something wired there
/// it retunes every sample, because what comes in may be an oscillator: the
/// cross-mod into the filter is a sound at audio rate, not a sweep.
#[allow(clippy::too_many_arguments)]
#[inline]
fn next_cutoff(
    base: &mut f32,
    glide_to: &mut f32,
    tick: &mut u32,
    env: &mut Envelope,
    env_depth: f32,
    lfo: &mut Lfo,
    lfo_depth: f32,
    cut_mod: Option<f32>,
) -> Option<f32> {
    let has_env = env_depth > 0.0;
    let has_lfo = lfo_depth > 0.0;
    let gliding = *glide_to > 0.0;
    if let Some(octaves) = cut_mod {
        if gliding {
            *tick = tick.wrapping_add(1);
            if tick.is_multiple_of(RETUNE) {
                glide_cutoff(base, glide_to);
            }
        }
        let mut cutoff = *base;
        if has_env {
            cutoff += env.next_sample() * env_depth;
        }
        if has_lfo {
            cutoff += lfo.next_sample() * lfo_depth;
        }
        return Some(cutoff * crate::math::pow2(octaves));
    }
    if !(has_env || has_lfo || gliding) {
        return None;
    }
    if gliding {
        *tick = tick.wrapping_add(if has_lfo { 0 } else { 1 });
        if !has_lfo && !has_env && !tick.is_multiple_of(RETUNE) {
            return None;
        }
        if tick.is_multiple_of(RETUNE) {
            glide_cutoff(base, glide_to);
        }
    }
    let mut cutoff = *base;
    if has_env {
        cutoff += env.next_sample() * env_depth;
    }
    if has_lfo {
        // Cheap: advance the LFO every sample, retune the filter every 8.
        let v = lfo.next_sample();
        *tick = tick.wrapping_add(1);
        if !tick.is_multiple_of(RETUNE) && !has_env {
            return None;
        }
        cutoff += v * lfo_depth;
    }
    Some(cutoff)
}

/// Samples between two retunes of a filter that is swept: 8 at 44.1 kHz, the
/// same 0.18 ms at any rate.
const RETUNE: u32 = crate::every(8);

/// How far a gliding cutoff moves every retune: a 10 ms time constant.
const CUTOFF_GLIDE: f32 = RETUNE as f32 / (0.010 * SAMPLE_RATE);

/// Move `base` a step towards `to`, along the octaves rather than the Hz, and
/// stop there. A knob sends a few dozen values across a sweep; set straight,
/// each one retunes the filter at once, and the steps are heard as a crackle
/// on anything bright, like something being snapped.
fn glide_cutoff(base: &mut f32, to: &mut f32) {
    let ratio = *to / base.max(1.0);
    if crate::math::abs(ratio - 1.0) < 0.001 {
        *base = *to;
        *to = 0.0;
    } else {
        *base *= crate::math::pow(ratio, CUTOFF_GLIDE);
    }
}

/// Biquad filter with built-in filter envelope for per-note cutoff sweeps.
pub struct ModBiquad {
    pub filter: BiquadFilter,
    pub filter_r: BiquadFilter,
    pub env: Envelope,
    pub base_cutoff: f32,
    pub env_depth: f32,
    pub velocity: f32,
    pub lfo: Lfo,
    pub lfo_depth: f32,
    pub lfo_bars: f32,
    pub lfo_tick: u32,
    /// Where a knob is taking the cutoff, while it gets there; 0 when still.
    /// See [`glide_cutoff`].
    pub glide_to: f32,
}

impl ModBiquad {
    pub fn gate_on(&mut self) {
        if self.env_depth > 0.0 {
            self.env.gate_on();
        }
    }

    pub fn gate_off(&mut self) {
        if self.env_depth > 0.0 {
            self.env.gate_off();
        }
    }

    pub fn set_velocity(&mut self, vel: f32) {
        self.velocity = vel;
    }

    /// Advance the envelope and LFO one frame and retune both filters. Called
    /// once per frame, mono or stereo, so the modulation runs at the same rate
    /// either way.
    #[inline]
    fn tick_cutoff(&mut self) {
        if let Some(cutoff) = next_cutoff(
            &mut self.base_cutoff,
            &mut self.glide_to,
            &mut self.lfo_tick,
            &mut self.env,
            self.env_depth,
            &mut self.lfo,
            self.lfo_depth,
            // No `cutoff` port on a biquad: retuned every sample its state
            // no longer fits its coefficients, and it blows up.
            None,
        ) {
            self.filter.set_cutoff(cutoff);
            self.filter_r.set_cutoff(cutoff);
        }
    }

    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        self.tick_cutoff();
        self.filter.process(input)
    }

    /// One filter per channel: see the note on the struct.
    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.tick_cutoff();
        (self.filter.process(l), self.filter_r.process(r))
    }

    /// Retune a bar-synced LFO to the song tempo (4/4).
    pub fn set_bpm(&mut self, bpm: f32) {
        if self.lfo_bars > 0.0 {
            self.lfo.set_rate(bpm / 60.0 / 4.0 / self.lfo_bars);
        }
    }

    pub fn reset(&mut self) {
        self.filter.reset();
        self.filter_r.reset();
        self.env.reset();
    }
}

/// The SEM-style state-variable filter with the same envelope, LFO and knob
/// glide as the other filters, plus its mode knob.
pub struct ModSvf {
    pub filter: SvfFilter,
    pub filter_r: SvfFilter,
    pub env: Envelope,
    pub base_cutoff: f32,
    pub env_depth: f32,
    pub velocity: f32,
    pub lfo: Lfo,
    pub lfo_depth: f32,
    pub lfo_bars: f32,
    pub lfo_tick: u32,
    pub glide_to: f32,
    pub cut_mod: Option<f32>,
    /// 0 lowpass, 0.5 notch, 1 highpass.
    pub morph: f32,
    /// What the `morph` port adds this sample.
    pub morph_mod: f32,
    pub bandpass: bool,
    /// `ring=` in seconds, and the octaves its port last put on top.
    pub ring: f32,
    pub ring_mod: f32,
}

impl ModSvf {
    pub fn gate_on(&mut self) {
        if self.env_depth > 0.0 {
            self.env.gate_on();
        }
    }

    pub fn gate_off(&mut self) {
        if self.env_depth > 0.0 {
            self.env.gate_off();
        }
    }

    #[inline]
    fn tick_cutoff(&mut self) {
        if let Some(cutoff) = next_cutoff(
            &mut self.base_cutoff,
            &mut self.glide_to,
            &mut self.lfo_tick,
            &mut self.env,
            self.env_depth,
            &mut self.lfo,
            self.lfo_depth,
            self.cut_mod,
        ) {
            self.filter.set_cutoff(cutoff);
            self.filter_r.set_cutoff(cutoff);
        }
    }

    #[inline]
    fn output(&self, filter: &SvfFilter, out: crate::primitives::filter::SvfOut) -> f32 {
        if self.bandpass {
            filter.band(out)
        } else {
            SvfFilter::morph(out, self.morph + self.morph_mod)
        }
    }

    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        self.tick_cutoff();
        let out = self.filter.process(input);
        self.output(&self.filter, out)
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.tick_cutoff();
        let ol = self.filter.process(l);
        let or = self.filter_r.process(r);
        (self.output(&self.filter, ol), self.output(&self.filter_r, or))
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        if self.lfo_bars > 0.0 {
            self.lfo.set_rate(bpm / 60.0 / 4.0 / self.lfo_bars);
        }
    }

    /// `ring=` at `seconds`, with what its port says still on top.
    pub fn set_ring(&mut self, seconds: f32) {
        self.ring = seconds;
        self.swing_ring(self.ring_mod);
    }

    /// The `ring` port: `octaves` of time on top of `ring=`, within
    /// [`RING_PORT_OCTAVES`] and the times the filter takes. Worked out only
    /// when the port's value changes, so one held for the note costs once.
    #[inline]
    fn ring_port(&mut self, octaves: f32) {
        if octaves != self.ring_mod && octaves.is_finite() {
            self.swing_ring(octaves);
        }
    }

    fn swing_ring(&mut self, octaves: f32) {
        self.ring_mod = octaves;
        let k = crate::math::pow2(crate::math::clamp(octaves, -RING_PORT_OCTAVES, RING_PORT_OCTAVES));
        // 0 stays 0: with no `ring=` the resonance keeps its say.
        let seconds = if self.ring > 0.0 { (self.ring * k).max(RING_PORT_FLOOR) } else { 0.0 };
        self.filter.set_ring(seconds);
        self.filter_r.set_ring(seconds);
    }

    pub fn reset(&mut self) {
        self.filter.reset();
        self.filter_r.reset();
        self.env.reset();
    }
}

/// How far the `ring` port takes a ring, in octaves of time either way.
pub const RING_PORT_OCTAVES: f32 = 4.0;
/// The shortest ring the port leaves: half a millisecond.
const RING_PORT_FLOOR: f32 = 0.0005;

/// How far a drum node's `decay` and `pitch` ports take a hit, in octaves
/// either way.
pub const DRUM_PORT_OCTAVES: f32 = 4.0;

/// The lowest note a drum's `pitch` port takes it to, in Hz: the lowest a
/// kick can be written on. A drum written under it stays where it is.
pub(super) const DRUM_PITCH_FLOOR: f32 = 20.0;

/// What a drum's port multiplies by: 2 to the `octaves`, held within
/// [`DRUM_PORT_OCTAVES`]; 1 for anything that is not a number.
#[inline]
pub(super) fn drum_port(octaves: f32) -> f32 {
    if octaves.is_finite() {
        crate::math::pow2(crate::math::clamp(octaves, -DRUM_PORT_OCTAVES, DRUM_PORT_OCTAVES))
    } else {
        1.0
    }
}

// ── Note oscillator state ──

/// An oscillator that follows the played note, with an optional pitch
/// envelope: `env` Hz on top of the note at its start, multiplied down every
/// sample until it no longer moves the pitch.
pub struct NoteOsc {
    pub osc: Oscillator,
    base: f32,
    env: f32,
    env_coeff: f32,
    /// The pulse's own `width=`, which the `width` port moves around.
    duty: f32,
    mods: OscMods,
}

/// What is wired into an oscillator's ports, as of this sample. Left at its
/// default the oscillator plays exactly as it did before there were ports.
#[derive(Default)]
struct OscMods {
    /// Something is wired into a port: take the modulated path.
    on: bool,
    fm: f32,
    pitch: f32,
    width: Option<f32>,
    sync: Option<f32>,
    /// The sync input one sample ago, to see it cross zero.
    sync_prev: f32,
    /// The master as it came in, one and two samples ago.
    sync_in: [f32; 2],
    /// A DC blocker on the way out. A synced cycle cut short, or a carrier
    /// sped up and slowed down in step with its own phase, no longer averages
    /// to zero; an analog synth's output is AC-coupled, and this is that.
    /// Only `fm` and `sync` switch it on: it tilts a low square and lifts
    /// its peak, which vibrato or PWM on a bass has no reason to pay for.
    dc_block: bool,
    dc_x1: f32,
    dc_y1: f32,
    /// A synced oscillator runs one sample late: the sample it returns is the
    /// one before, so that when a reset lands between the two it can smooth
    /// the jump on both sides of it.
    pending: f32,
}

/// Below this many Hz the envelope is left out, and the oscillator plays the
/// note it was given as a plain one.
const PITCH_ENV_FLOOR: f32 = 0.01;

/// As high as its ports can push an oscillator, at whatever rate the engine
/// runs: just under half of it.
const MOD_FREQ_TOP: f32 = 0.45 * SAMPLE_RATE;

impl NoteOsc {
    /// Take this sample's values from the ports. `mask` says which are wired.
    #[inline]
    pub fn modulate(&mut self, mods: &[f32; port::COUNT], mask: u16) {
        let m = &mut self.mods;
        m.on = true;
        m.dc_block = mask & (port::bit(port::FM) | port::bit(port::SYNC)) != 0;
        m.fm = mods[port::FM as usize];
        m.pitch = mods[port::PITCH as usize];
        if mask & port::bit(port::WIDTH) != 0 {
            m.width = Some(mods[port::WIDTH as usize]);
        }
        if mask & port::bit(port::SYNC) != 0 {
            m.sync = Some(mods[port::SYNC as usize]);
        }
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if self.mods.on {
            return self.next_modulated();
        }
        if self.env != 0.0 {
            self.env *= self.env_coeff;
            if self.env.abs() < PITCH_ENV_FLOOR {
                self.env = 0.0;
            }
            self.osc.set_frequency((self.base + self.env).max(1.0));
        }
        self.osc.next_sample()
    }

    pub fn set_frequency(&mut self, freq: f32) {
        self.base = freq;
        self.osc.set_frequency((freq + self.env).max(1.0));
    }

    /// What `analog` does to an oscillator when its note starts: its drift
    /// begins somewhere along the walk `drift_seed` describes and reaches
    /// `more` times as far, and with a `phase` the cycle begins there, as an
    /// oscillator that never stopped running would be found.
    pub fn loosen(&mut self, drift_seed: u32, more: f32, phase: Option<f32>) {
        self.osc.start_drift(drift_seed, more);
        if let Some(p) = phase {
            self.osc.set_phase(p);
        }
    }

    /// Move a pulse's own width, the one its `width` port adds to.
    pub fn set_duty(&mut self, duty: f32) {
        self.duty = duty;
        self.osc.set_waveform(Waveform::Pulse(crate::math::clamp(duty, 0.05, 0.95)));
    }

    fn next_modulated(&mut self) -> f32 {
        if self.env != 0.0 {
            self.env *= self.env_coeff;
            if self.env.abs() < PITCH_ENV_FLOOR {
                self.env = 0.0;
            }
        }
        let m = &self.mods;
        let mut freq = (self.base + self.env).max(1.0);
        if m.pitch != 0.0 {
            freq *= crate::math::pow2(m.pitch);
        }
        // Linear FM, as the analog cross-mod is: the modulator adds and takes
        // away Hz in proportion to the carrier. Through-zero would run the
        // phase backwards, which the band-limiting here does not follow, so
        // it stops at standing still.
        freq *= (1.0 + m.fm).max(0.0);
        // Nothing wired into a port takes it past the top: over half the
        // sample rate the phase moves more than a cycle a sample and the
        // band-limiting stops meaning anything. `min` also drops a NaN.
        self.osc.set_frequency(freq.min(MOD_FREQ_TOP));
        if let Some(w) = m.width {
            self.osc.set_waveform(Waveform::Pulse(crate::math::clamp(self.duty + w, 0.05, 0.95)));
        }
        let out = match m.sync {
            Some(sync) => self.next_synced(sync),
            None => self.osc.next_sample(),
        };
        if !self.mods.dc_block {
            return out;
        }
        // One pole at about 5 Hz, as the ladder's.
        const R: f32 = crate::per_sample(0.99929);
        let y = out - self.mods.dc_x1 + R * self.mods.dc_y1;
        self.mods.dc_x1 = out;
        self.mods.dc_y1 = crate::math::flush(y);
        y
    }

    /// Hard sync, band-limited. When the master crosses zero going up between
    /// the last sample and this one, the phase restarts at the moment it
    /// crossed, which falls between two samples. The waveform jumps there by
    /// however far it was from the start of its cycle, and a jump left as it
    /// is aliases into a whine under every note; it is smoothed the way the
    /// oscillator smooths its own edges, a polyBLEP spread over the sample
    /// before and the sample after, which is why this runs one sample late.
    fn next_synced(&mut self, sync: f32) -> f32 {
        // The master is looked at through a three-sample mean (a quarter, a
        // half, a quarter): an oscillator made at four times the rate and
        // filtered down carries a ripple at the very top of the band after
        // each of its edges, a hundredth of its height, and read as it comes
        // that moved the moment it is seen to cross zero by a quarter of a
        // sample, differently every cycle. The mean has nothing left there,
        // keeps a ramp a ramp, and is a sample late, which a sync cannot tell.
        let raw = sync;
        let sync = 0.25 * raw + 0.5 * self.mods.sync_in[0] + 0.25 * self.mods.sync_in[1];
        self.mods.sync_in = [raw, self.mods.sync_in[0]];
        let prev = self.mods.sync_prev;
        self.mods.sync_prev = sync;
        let mut before = self.mods.pending;
        let now = if prev < 0.0 && sync >= 0.0 {
            // Samples since the crossing, 0..1.
            let after = sync / (sync - prev);
            let inc = self.osc.phase_inc();
            let at = self.osc.phase() - after * inc;
            let value = self.osc.naive_at(at - crate::math::floor(at));
            // The sample before never saw a wrap coming, so it takes the
            // whole jump. The sample after starts a cycle, and the oscillator
            // already smooths that as the jump of its own wrap, from the end
            // of a cycle; what is left there is the difference between that
            // jump and this one.
            let jump = self.osc.naive_at(0.0) - value;
            let rest = self.osc.naive_at(0.999_999) - value;
            self.osc.set_phase(after * inc);
            before += 0.5 * jump * after * after;
            let left = 1.0 - after;
            self.osc.next_sample_plain() - 0.5 * rest * left * left
        } else {
            self.osc.next_sample_plain()
        };
        self.mods.pending = now;
        before
    }

    pub fn reset(&mut self) {
        self.osc.reset();
    }
}

// ── Random control sources ──

/// `rand`: one random value for each note, held while it lasts, so that a
/// pitch, a cutoff or a level wired from it differs from note to note. The
/// value comes from the node's seed and the number of the note among those
/// its instrument has played, so a song renders the same every time and two
/// notes do not share one. With something in its `draw` port it draws again
/// each time that rises through zero, and with `glide=` it travels to the new
/// value in a straight line rather than jumping.
pub struct RandState {
    rng: Rng,
    low: f32,
    width: f32,
    value: f32,
    target: f32,
    step: f32,
    left: u32,
    glide: u32,
    /// What came into `draw` one sample ago, to see it rise.
    prev: f32,
}

impl RandState {
    pub fn new(spec: &NodeSpec, hit: u32) -> Self {
        let NodeSpec::Rand { spread, bias, glide_ms, seed } = *spec else {
            unreachable!("RandState::new takes a rand")
        };
        // bias 0: -spread..spread. bias 1: 0..spread. bias -1: -spread..0.
        let half = spread * (1.0 - 0.5 * crate::math::abs(bias));
        let centre = 0.5 * spread * bias;
        let mut s = Self {
            rng: Rng::new(crate::rng::stir(seed, hit)),
            low: centre - half,
            width: 2.0 * half,
            value: 0.0,
            target: 0.0,
            step: 0.0,
            left: 0,
            glide: (glide_ms * 0.001 * SAMPLE_RATE) as u32,
            prev: 0.0,
        };
        s.value = s.draw();
        s.target = s.value;
        s
    }

    #[inline]
    fn draw(&mut self) -> f32 {
        self.low + self.width * self.rng.next_f32()
    }

    /// What is in the `draw` port this sample.
    #[inline]
    pub fn trigger(&mut self, x: f32) {
        if self.prev <= 0.0 && x > 0.0 {
            self.target = self.draw();
            if self.glide > 1 {
                self.left = self.glide;
                self.step = (self.target - self.value) / self.glide as f32;
            } else {
                self.value = self.target;
            }
        }
        self.prev = x;
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.value = if self.left == 0 { self.target } else { self.value + self.step };
        }
        self.value
    }
}

/// `wander`: a smooth random curve between -depth and depth that heads for a
/// new destination `rate` times a second on average and never repeats. For a
/// sweep that is not an LFO's.
///
/// It runs free: the curve is a function of the node's seed and of the time
/// since the song started, not of the note and not of whether its track was
/// playing, so every voice reads the same curve and a new note finds it
/// where the song is -- one filter sweep over a whole chord, as one hand on
/// one knob, that goes on moving while the track sits out a scene. Each stretch
/// between two destinations is an S-curve, level at both ends; where each
/// begins and where it heads come from stirring the seed with its number, so
/// no state is kept between notes and none is shared between voices.
pub struct WanderState {
    seed: u32,
    /// Stretches per sample, before the jitter.
    per_sample: f64,
    depth: f32,
    jitter: f32,
    /// The stretch being played.
    k: u32,
    /// Samples since the song started: the instrument's clock.
    clock: u32,
    /// Samples into the stretch when it was entered, and those played since:
    /// counted, not added up, so a long curve does not creep.
    base: f32,
    n: u32,
    /// One over the stretch's length in samples.
    inc: f32,
    from: f32,
    to: f32,
}

impl WanderState {
    /// How far a destination can sit from its place on a steady clock, in
    /// stretches, at `jitter=1`: just under half, so that two never swap.
    const SWAY: f32 = 0.45;

    pub fn new(spec: &NodeSpec, clock: u32) -> Self {
        let NodeSpec::Wander { rate, depth, jitter, seed } = *spec else {
            unreachable!("WanderState::new takes a wander")
        };
        let mut s = Self {
            seed,
            per_sample: rate as f64 / SAMPLE_RATE as f64,
            depth,
            jitter,
            k: 0,
            clock,
            base: 0.0,
            n: 0,
            inc: 0.0,
            from: 0.0,
            to: 0.0,
        };
        // The stretch `clock` falls in: the one a steady clock says, or a
        // neighbour when the jitter has moved the border past it.
        let u = clock as f64 * s.per_sample;
        let mut k = u as u32;
        if u < s.knot(k) {
            k = k.wrapping_sub(1);
        } else if u >= s.knot(k.wrapping_add(1)) {
            k = k.wrapping_add(1);
        }
        s.enter(k);
        s
    }

    /// When stretch `k` begins, in stretches.
    #[inline]
    fn knot(&self, k: u32) -> f64 {
        // Signed, so that the stretch before the first is at -1 and not at
        // four thousand million.
        k as i32 as f64 + (Self::SWAY * self.jitter * (crate::rng::stir_unit(self.seed, k) * 2.0 - 1.0)) as f64
    }

    /// Where the curve is when stretch `k` begins, -1..1.
    #[inline]
    fn at(&self, k: u32) -> f32 {
        crate::rng::stir_unit(self.seed ^ 0x5bd1_e995, k) * 2.0 - 1.0
    }

    /// Start on stretch `k`, at the sample the clock is on.
    fn enter(&mut self, k: u32) {
        let next = k.wrapping_add(1);
        let begins = self.knot(k);
        self.k = k;
        self.inc = (self.per_sample / (self.knot(next) - begins)) as f32;
        self.base = (self.clock as f64 - begins / self.per_sample) as f32;
        self.n = 0;
        self.from = self.at(k);
        self.to = self.at(next);
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        let p = crate::math::clamp((self.base + self.n as f32) * self.inc, 0.0, 1.0);
        let out = self.from + (self.to - self.from) * p * p * (3.0 - 2.0 * p);
        self.n += 1;
        self.clock = self.clock.wrapping_add(1);
        if (self.base + self.n as f32) * self.inc >= 1.0 {
            self.enter(self.k.wrapping_add(1));
        }
        out * self.depth
    }
}

/// Where the song is, in bars: so many at sample `from` of the clock, and
/// `per_sample` more with each one since. The song engine and every graph
/// instrument keep one, moved on together at a change of tempo, so the
/// position is the bars that have gone by whatever tempos they went by at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarClock {
    bars: f64,
    from: u32,
    per_sample: f64,
    /// Beats in the song's bar: 4 in 4/4, 3 in 3/4.
    beats: f32,
}

impl Default for BarClock {
    fn default() -> Self {
        Self::new()
    }
}

impl BarClock {
    /// At the top of the song, at 120 BPM until somebody says.
    pub fn new() -> Self {
        Self::from_top(120.0, 4.0)
    }

    /// A song at `bpm`, `beats` to the bar, whose clock counts its samples
    /// from the top.
    pub fn from_top(bpm: f32, beats: f32) -> Self {
        let beats = Self::sane(beats);
        Self { bars: 0.0, from: 0, per_sample: Self::rate(bpm, beats), beats }
    }

    fn sane(beats: f32) -> f32 {
        if beats.is_finite() && beats > 0.0 {
            beats
        } else {
            4.0
        }
    }

    /// Bars a sample: the song's bar is `beats` beats long, as the
    /// sequencer's (`steps_per_bar / 4`).
    fn rate(bpm: f32, beats: f32) -> f64 {
        bpm as f64 / (60.0 * beats as f64 * SAMPLE_RATE as f64)
    }

    /// Beats in the bar.
    pub fn beats(&self) -> f32 {
        self.beats
    }

    /// The bar is `beats` beats from sample `clock` on (a swap into a song
    /// of another meter keeps the count of bars and goes on from it).
    pub fn set_beats(&mut self, beats: f32, clock: u32) {
        let beats = Self::sane(beats);
        if beats != self.beats {
            let bpm = self.per_sample * 60.0 * self.beats as f64 * SAMPLE_RATE as f64;
            *self = Self { bars: self.at(clock), from: clock, per_sample: Self::rate(bpm as f32, beats), beats };
        }
    }

    /// The song's position at sample `clock`, in bars.
    #[inline]
    pub fn at(&self, clock: u32) -> f64 {
        self.bars + clock.wrapping_sub(self.from) as f64 * self.per_sample
    }

    /// The tempo is `bpm` from sample `clock` on. The same tempo again moves
    /// nothing, so the position stays the one sum it was.
    pub fn set_bpm(&mut self, bpm: f32, clock: u32) {
        let per_sample = Self::rate(bpm, self.beats);
        if per_sample != self.per_sample && bpm > 0.0 {
            *self = Self { bars: self.at(clock), from: clock, per_sample, beats: self.beats };
        }
    }
}

/// `lfo(..., bars=)`: a sine whose cycle is so many bars of the song, read
/// off the song's position rather than counted from the note. Every voice
/// and every note reads the same point of the same cycle, a track that sat
/// out a scene comes back to it where the song is, and it turns with the
/// tempo: the timbre repeats every `bars` bars whatever notes play.
///
/// The value is a function of the clock and of where the bars were last
/// counted from, with no state added up between samples, so it is the same
/// however the song is cut into blocks, live or in a render.
pub struct BarLfo {
    beat: BarClock,
    clock: u32,
    /// Cycles a bar.
    per_bar: f64,
    /// Where in the cycle a bar line falls, in cycles.
    phase: f32,
    depth: f32,
    shape: LfoWaveform,
    seed: u32,
}

impl BarLfo {
    pub fn set_depth(&mut self, depth: f32) {
        self.depth = depth;
    }

    #[inline]
    fn next_sample(&mut self) -> f32 {
        let cycles = self.beat.at(self.clock) * self.per_bar;
        self.clock = self.clock.wrapping_add(1);
        // The whole cycles taken off while it is still an f64: an hour in,
        // an f32 would step the phase by a thousandth of a cycle.
        let turn = (cycles - (cycles as i64) as f64) as f32 + self.phase;
        match self.shape {
            LfoWaveform::Sine => {
                crate::math::sin(core::f32::consts::TAU * (turn - crate::math::floor(turn))) * self.depth
            }
            // One value a cycle, drawn from the cycle's own number: every
            // voice holds the same one, and a note finds it where the song is.
            LfoWaveform::SampleHold => {
                let cycle = (cycles as i64).wrapping_add(crate::math::floor(turn) as i64);
                (crate::rng::stir_unit(self.seed, cycle as u32) * 2.0 - 1.0) * self.depth
            }
            shape => shape.at(turn - crate::math::floor(turn)) * self.depth,
        }
    }
}

/// `dust`: impulses one sample long at random moments, `density` a second on
/// average. Into a resonant filter each is a ping, so one held note becomes a
/// stream of them off the grid; into a `rand`'s `draw` port each gives that
/// ping a pitch of its own.
///
/// The gap to the next impulse is drawn when one fires: at `jitter=1` from
/// the exponential law of a Geiger counter (as many short as long, the
/// spread of the gaps equal to their mean), at 0 always the mean, a clock.
/// An impulse is `level=` dB against full scale times the engine's rate over
/// 44100, the same area in time at any rate, so what it rings in a filter is
/// as loud at any of them; `spread=` takes each down by a random share of
/// that many dB. The stream
/// is drawn from the node's seed and the note's number, as `rand` is.
pub struct DustState {
    rng: Rng,
    /// Samples between impulses, on average.
    mean: f32,
    jitter: f32,
    spread_db: f32,
    /// How tall the loudest impulse is.
    height: f32,
    /// Samples to the next impulse, in `ONE`ths of a sample. A whole number:
    /// an `f32` stops changing when one is taken from it past 2^24, and a
    /// gap that long -- six minutes at 44.1 kHz, which a hundredth of a Hz
    /// draws one time in forty -- never ended.
    wait: i64,
    /// How fast `wait` runs down, in the same unit: one sample a sample, or
    /// what the `rate` port says.
    speed: i64,
    /// How far the `rate` port may take the speed: to the ends of the range
    /// a density can be written in, and no further.
    slowest: f32,
    fastest: f32,
    /// An impulse went out one sample ago, so this one is silent whatever
    /// the port has done to the speed since.
    fired: bool,
}

impl DustState {
    /// An exponential gap is cut off at this many times the mean (one in
    /// three thousand would be longer), so a silence has an end.
    const LONGEST: f32 = 8.0;
    /// The densities a `dust` can be written with, in Hz, and so the ones
    /// its `rate` port can reach. Past the top the impulses run into each
    /// other and the node puts out a level, not dust.
    pub const DENSITY: (f32, f32) = (0.01, 2000.0);
    /// One sample of `wait`: 32 bits under the point. The longest gap, eight
    /// means at a hundredth of a Hz, is under 2^27 samples at 96 kHz.
    const ONE: f64 = 4_294_967_296.0;

    pub fn new(spec: &NodeSpec, hit: u32) -> Self {
        let NodeSpec::Dust { density, jitter, spread_db, level_db, seed } = *spec else {
            unreachable!("DustState::new takes a dust")
        };
        let mut s = Self {
            rng: Rng::new(crate::rng::stir(seed, hit)),
            mean: SAMPLE_RATE / density,
            jitter,
            spread_db,
            height: crate::math::db_to_linear(level_db) * (SAMPLE_RATE / 44100.0),
            wait: 0,
            speed: Self::ONE as i64,
            slowest: (Self::DENSITY.0 / density).min(1.0),
            fastest: (Self::DENSITY.1 / density).max(1.0),
            fired: false,
        };
        // The first one comes part of a gap in, not on the note's first
        // sample: a note is not an impulse.
        s.wait = Self::samples(s.gap() * s.rng.next_f32());
        s
    }

    /// Samples as `wait` counts them.
    #[inline]
    fn samples(n: f32) -> i64 {
        (n as f64 * Self::ONE) as i64
    }

    /// What is in the `rate` port, in octaves: the density times two to
    /// that, kept inside the range a density has.
    #[inline]
    pub fn set_rate(&mut self, octaves: f32) {
        let ratio = crate::math::pow2(octaves);
        // Not a number: as if nothing were in the port.
        let ratio = if ratio.is_nan() { 1.0 } else { crate::math::clamp(ratio, self.slowest, self.fastest) };
        self.speed = Self::samples(ratio);
    }

    #[inline]
    fn gap(&mut self) -> f32 {
        let random = (-crate::math::ln(1.0 - self.rng.next_f32())).min(Self::LONGEST);
        self.mean * (1.0 - self.jitter + self.jitter * random)
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        self.wait -= self.speed;
        // Never two in one sample, whatever the density, and a silent
        // sample between any two: the gap is two samples at the least at
        // its own rate, and with the port speeding it up the sample after
        // an impulse waits its turn.
        if self.wait > 0 || self.fired {
            self.fired = false;
            return 0.0;
        }
        self.fired = true;
        self.wait = (self.wait + Self::samples(self.gap())).max(Self::samples(2.0));
        let level =
            if self.spread_db > 0.0 { crate::math::db_to_linear(-self.spread_db * self.rng.next_f32()) } else { 1.0 };
        level * self.height
    }
}

// ── Pitch-envelope oscillator state ──

/// Oscillator with built-in exponential pitch sweep (start_freq → end_freq).
/// Used for drum body synthesis. Fresh instance per note (re-triggers from start_freq).
pub struct PitchOscState {
    pub osc: Oscillator,
    /// The slow stage: from the mid frequency (the start, with one stage)
    /// towards `end_freq`.
    pub current_freq: f32,
    pub end_freq: f32,
    pub decay: f32,
    /// The fast stage, on top: start minus mid, falling at `fast`. Zero with
    /// one stage, and adding zero leaves the sweep as it always was.
    pub fast_part: f32,
    pub fast: f32,
}

impl PitchOscState {
    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        let out = self.osc.next_sample();
        // Exponential pitch sweep toward end_freq
        self.current_freq = self.end_freq + (self.current_freq - self.end_freq) * self.decay;
        self.fast_part *= self.fast;
        self.osc.set_frequency(self.current_freq + self.fast_part);
        out
    }

    pub fn reset(&mut self) {
        self.osc.reset();
    }
}

// ── Kick state ──

/// Below this the release has reached -60 dB and the kick is over.
const KICK_FLOOR: f32 = 1.0e-3;
/// The click lasts this long to -60 dB: a beater, not a tick and not a hiss.
const KICK_CLICK_MS: f32 = 4.0;
/// The noise is seeded the same on every hit, so every click is the same.
const KICK_CLICK_SEED: u32 = 0x4b49_434b;
/// The highest the kick's pitch goes, as a share of the sample rate.
const KICK_TOP: f32 = 0.45;

/// Per-sample factor that takes a level down by `db` (a negative number) in
/// `ms` milliseconds.
pub(super) fn fall_per_sample(db: f32, ms: f32) -> f32 {
    let samples = (ms * 0.001 * SAMPLE_RATE).max(1.0);
    crate::math::exp(db * (core::f32::consts::LN_10 / 20.0) / samples)
}

/// The `kick` node at run time. The pitch is the note plus two decaying
/// parts, the body (knee to note) and the snap (start to knee), each falling
/// on its own time constant; the level is attack, hold, then an exponential
/// release to -60 dB. Everything is set when the hit starts, so two hits of
/// the same kick are the same samples.
pub struct KickState {
    /// Where the sine is, in cycles.
    phase: f32,
    note: f32,
    body_part: f32,
    body_mul: f32,
    snap_part: f32,
    snap_mul: f32,
    chirp_part: f32,
    chirp_mul: f32,
    /// Samples of attack left, and how much each one adds.
    attack_left: u32,
    attack_step: f32,
    hold_left: u32,
    /// Where the hold has sunk to, and how much more each sample of it.
    held: f32,
    sag_mul: f32,
    release_mul: f32,
    level: f32,
    drive_gain: f32,
    /// 1 / tanh(drive_gain): the saturated peak stays where the clean one was.
    drive_norm: f32,
    click: f32,
    click_mul: f32,
    click_filter: BiquadFilter,
    rng: crate::rng::Rng,
    done: bool,
    /// Its ports have had their say for this hit.
    swung: bool,
}

impl KickState {
    /// What the `decay` and `pitch` ports read as the hit starts, each in
    /// octaves: the hold and the release that many times as long (as
    /// `vary=` sways them), the whole sweep that far up or down (as
    /// `vary_pitch=` does), its top still under [`KICK_TOP`] of the rate.
    /// Only the first call of a hit counts.
    pub fn swing(&mut self, decay: f32, pitch: f32) {
        if core::mem::replace(&mut self.swung, true) {
            return;
        }
        let k = drum_port(decay);
        if k != 1.0 {
            self.hold_left = (self.hold_left as f32 * k) as u32;
            if self.sag_mul < 1.0 {
                self.sag_mul = crate::math::pow(self.sag_mul, 1.0 / k);
            }
            self.release_mul = crate::math::pow(self.release_mul, 1.0 / k);
        }
        // Not under the lowest note a kick is written on either: further
        // down it is no pitch but an offset under the hit.
        let floor = (DRUM_PITCH_FLOOR / self.note.max(1.0)).min(1.0);
        let p = drum_port(pitch).max(floor).min(KICK_TOP * SAMPLE_RATE / self.freq().max(1.0));
        if p != 1.0 {
            self.note *= p;
            self.body_part *= p;
            self.snap_part *= p;
            self.chirp_part *= p;
        }
    }

    fn new(spec: &NodeSpec) -> Self {
        let NodeSpec::Kick {
            note,
            start,
            knee,
            snap_ms,
            chirp,
            chirp_ms,
            body_ms,
            attack_ms,
            hold_ms,
            sag_db,
            release_ms,
            phase,
            click,
            tone,
            drive,
            ..
        } = *spec
        else {
            unreachable!("KickState::new takes a kick")
        };
        let ms = |t: f32| t * 0.001 * SAMPLE_RATE;
        // A sine over half the rate folds back down: at 22.05 kHz a 12 kHz
        // chirp would play as a 10 kHz one. The top of the sweep is held
        // under 0.45 of the rate, which at 44.1 kHz is over anything the
        // arguments allow, so only a smaller machine hears a difference.
        let top = KICK_TOP * SAMPLE_RATE;
        let chirp = chirp.min(top);
        let start = start.min(chirp);
        let knee = knee.min(start);
        // The body is within 10% of the note when its part is down to a tenth
        // of the note: from knee - note to 0.1 * note in `body_ms`, which is
        // how `tatum analyze` times a sweep. The compiler keeps the knee over
        // 1.1 times the note, so the ratio is over 1.
        let body_part = knee - note;
        let body_ratio = (body_part / (0.1 * note)).max(1.0001);
        let body_tau = ms(body_ms).max(1.0) / crate::math::ln(body_ratio);
        // The snap falls by 10x in `snap_ms`.
        let snap_tau = ms(snap_ms).max(1.0) / core::f32::consts::LN_10;
        let chirp_tau = ms(chirp_ms).max(1.0) / core::f32::consts::LN_10;
        let hold = ms(hold_ms) as u32;
        let attack_left = ms(attack_ms) as u32;
        let drive_gain = 1.0 + 5.0 * drive;
        let mut click_filter = BiquadFilter::new(SAMPLE_RATE);
        click_filter.set_params(FilterType::BandPass, tone, 0.01);
        Self {
            phase,
            note,
            body_part,
            body_mul: crate::math::exp(-1.0 / body_tau),
            snap_part: start - knee,
            snap_mul: crate::math::exp(-1.0 / snap_tau),
            chirp_part: chirp - start,
            chirp_mul: crate::math::exp(-1.0 / chirp_tau),
            attack_left,
            attack_step: 1.0 / (attack_left.max(1) as f32),
            hold_left: hold,
            held: 1.0,
            // 0 dB is exactly 1: an unsagged hold stays at full level.
            sag_mul: if sag_db < 0.0 && hold > 0 { fall_per_sample(sag_db, hold_ms) } else { 1.0 },
            release_mul: fall_per_sample(-60.0, release_ms),
            level: if attack_left > 0 { 0.0 } else { 1.0 },
            drive_gain,
            drive_norm: 1.0 / crate::math::tanh(drive_gain),
            click,
            click_mul: fall_per_sample(-60.0, KICK_CLICK_MS),
            click_filter,
            rng: crate::rng::Rng::new(KICK_CLICK_SEED),
            done: false,
            swung: false,
        }
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if self.done {
            return 0.0;
        }
        self.step_level();
        let body = crate::math::sin(self.phase * crate::math::TWO_PI) * self.level;
        // Saturated with its level, so the hit drives harder than the tail.
        let body =
            if self.drive_gain > 1.0 { crate::math::tanh(body * self.drive_gain) * self.drive_norm } else { body };
        let click = if self.click > 0.0 {
            let c = self.click_filter.process(self.rng.next_bipolar()) * self.click;
            self.click *= self.click_mul;
            if self.click < KICK_FLOOR * KICK_FLOOR {
                self.click = 0.0;
            }
            c
        } else {
            0.0
        };

        let freq = self.freq();
        self.phase += freq / SAMPLE_RATE;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.step_pitch();

        if self.level < KICK_FLOOR && self.attack_left == 0 && self.hold_left == 0 && self.click == 0.0 {
            self.done = true;
        }
        body + click
    }

    pub fn is_idle(&self) -> bool {
        self.done
    }

    /// The kick for hit number `hit` of its instrument: with `vary=` or
    /// `vary_pitch=`, its hold and release, or its whole sweep, swayed by a
    /// share that drifts slowly from hit to hit -- two slow sines of periods
    /// that do not divide, 37 and 13.7 hits, so the pulse breathes over bars
    /// and does not repeat soon. The same hit number is always the same kick.
    pub fn new_hit(spec: &NodeSpec, hit: u32) -> Self {
        let NodeSpec::Kick { vary, vary_pitch, .. } = *spec else { unreachable!("KickState::new_hit takes a kick") };
        if vary <= 0.0 && vary_pitch <= 0.0 {
            return Self::new(spec);
        }
        let mut s = *spec;
        let n = hit as f32;
        let sway = |a: f32, pa: f32, b: f32, pb: f32| {
            0.6 * crate::math::sin(crate::math::TWO_PI * n / a + pa)
                + 0.4 * crate::math::sin(crate::math::TWO_PI * n / b + pb)
        };
        if let NodeSpec::Kick { note, start, knee, chirp, hold_ms, release_ms, .. } = &mut s {
            let decay = 1.0 + vary * sway(37.0, 0.3, 13.7, 1.1);
            *hold_ms *= decay;
            *release_ms *= decay;
            let pitch = 1.0 + vary_pitch * sway(29.0, 2.0, 11.1, 0.5);
            *note *= pitch;
            *start *= pitch;
            *knee *= pitch;
            *chirp *= pitch;
        }
        Self::new(&s)
    }

    /// The level: attack, then hold, then release.
    #[inline]
    fn step_level(&mut self) {
        if self.attack_left > 0 {
            self.attack_left -= 1;
            self.level = (self.level + self.attack_step).min(1.0);
        } else if self.hold_left > 0 {
            self.hold_left -= 1;
            self.level = self.held;
            self.held *= self.sag_mul;
        } else {
            self.level *= self.release_mul;
        }
    }

    /// The pitch parts alone, to look one sample ahead.
    fn shape(&self) -> KickPitch {
        KickPitch {
            note: self.note,
            body_part: self.body_part,
            body_mul: self.body_mul,
            snap_part: self.snap_part,
            snap_mul: self.snap_mul,
            chirp_part: self.chirp_part,
            chirp_mul: self.chirp_mul,
        }
    }

    #[inline]
    fn freq(&self) -> f32 {
        self.note + self.body_part + self.snap_part + self.chirp_part
    }

    /// The peak of a cycle at this level once `drive` has saturated it.
    fn sounding_level(&self) -> f32 {
        if self.drive_gain > 1.0 {
            crate::math::tanh(self.level * self.drive_gain) * self.drive_norm
        } else {
            self.level
        }
    }

    #[inline]
    fn step_pitch(&mut self) {
        self.body_part *= self.body_mul;
        self.snap_part *= self.snap_mul;
        self.chirp_part *= self.chirp_mul;
    }
}

/// A kick's pitch, without its level or its sound.
struct KickPitch {
    note: f32,
    body_part: f32,
    body_mul: f32,
    snap_part: f32,
    snap_mul: f32,
    chirp_part: f32,
    chirp_mul: f32,
}

impl KickPitch {
    fn step(&mut self) {
        self.body_part *= self.body_mul;
        self.snap_part *= self.snap_mul;
        self.chirp_part *= self.chirp_mul;
    }

    fn freq(&self) -> f32 {
        self.note + self.body_part + self.snap_part + self.chirp_part
    }
}

/// From here a kick's sweep is heard as pitch; before it, as the click of
/// the hit.
pub const HEARD_FROM_MS: f32 = 5.0;
/// Under this, against the hit's top, it no longer counts.
pub const HEARD_DOWN_DB: f32 = -30.0;
/// Semitones per millisecond at which a falling pitch counts half: the ear
/// needs a few steady cycles to hear a pitch, and a sweep moving faster than
/// this is heard more as a fall than as a note.
pub const HEARD_STEADY_ST_PER_MS: f32 = 0.1;

/// How much a moment counts towards the note heard: its energy, times how
/// steady its pitch is.
#[inline]
pub fn heard_weight(level: f32, st_per_ms: f32) -> f32 {
    let r = st_per_ms / HEARD_STEADY_ST_PER_MS;
    level * level / (1.0 + r * r)
}

/// The note a kick is heard as, in Hz. A sweep that is still falling while
/// the kick is loud is heard over the note it lands on: a kick tuned to A1
/// with a slow body reads as a C or a D. This is a model of that, not a
/// law of the ear: the mean of the pitch on a log scale, each moment weighted
/// by its energy and by how steady its pitch is ([`heard_weight`]), from
/// [`HEARD_FROM_MS`] until the level is [`HEARD_DOWN_DB`] under its top.
/// The level is the one that sounds, after `drive`: saturation flattens the
/// top and lifts the tail against it, so a driven kick is heard nearer the
/// note it lands on. `tatum analyze` reads a record's kick the same way, from
/// its averaged hit.
pub fn kick_heard_hz(spec: &NodeSpec) -> f32 {
    let NodeSpec::Kick { note, .. } = *spec else {
        return 0.0;
    };
    let mut k = KickState::new(spec);
    let from = (HEARD_FROM_MS * 0.001 * SAMPLE_RATE) as u32;
    let floor = crate::math::pow(10.0, HEARD_DOWN_DB / 20.0);
    let (mut sum, mut weight) = (0.0f32, 0.0f32);
    let mut top = 0.0f32;
    // Until it is `HEARD_DOWN_DB` down, which the release sees to; eight
    // seconds at most, over the longest attack, hold and release together.
    for i in 0..(8 * SAMPLE_RATE as u32) {
        k.step_level();
        let level = k.sounding_level();
        top = top.max(level);
        if i >= from {
            if level < floor * top && k.attack_left == 0 && k.hold_left == 0 {
                break;
            }
            let f = k.freq();
            let mut next = k.shape();
            next.step();
            // Semitones the pitch falls in this sample, per ms.
            let st_per_ms = 12.0 / core::f32::consts::LN_2 * crate::math::ln(f / next.freq()) * SAMPLE_RATE * 0.001;
            let w = heard_weight(level, crate::math::abs(st_per_ms));
            sum += w * crate::math::ln(f);
            weight += w;
        }
        k.step_pitch();
    }
    if weight > 0.0 {
        crate::math::exp(sum / weight)
    } else {
        note
    }
}

// ── NodeKind: runtime DSP node with full state ──

/// Every DSP primitive and effect as a first-class node.
/// No trait objects, no dynamic dispatch.
// large_enum_variant: boxing the big variant would allocate per voice on every
// note-on, which is the audio thread. Voices hold these inline by design.
#[allow(clippy::large_enum_variant)]
pub enum NodeKind {
    // ── Sources ──
    Osc(NoteOsc),
    PitchOsc(PitchOscState),
    Kick(KickState),
    Hat(HatState),
    Snare(SnareState),
    Clap(ClapState),
    Noise(NoiseGen),
    Lfo(Lfo),
    BarLfo(BarLfo),
    /// The note's velocity times `depth`: `value` is the two multiplied.
    Vel {
        depth: f32,
        value: f32,
    },
    /// The note's pitch in octaves over `from` Hz, times `depth`.
    Key {
        depth: f32,
        from: f32,
        value: f32,
    },
    Rand(RandState),
    Wander(WanderState),
    Dust(DustState),

    // ── Envelopes ──
    Env(Envelope),

    // ── Filters (with optional modulation envelope) ──
    Biquad(ModBiquad),
    Ladder(ModLadder),
    Svf(ModSvf),

    // ── Mixing / routing ──
    Mix,
    Gain(f32),
    /// A `gain` with something in its `amount` port: `amount`, and the share
    /// the port adds to it this sample. A plain `Gain` becomes one the first
    /// time it is modulated, so one that never is stays what it was.
    SwungGain {
        amount: f32,
        by: f32,
    },
    Vca,
    /// `pos` as written and what its `pan` port adds this sample.
    Pan {
        pos: f32,
        by: f32,
    },

    // ── Effects ──
    AutoPan {
        lfo: Lfo,
        bars: f32,
        depth: f32,
    },
    /// `env` follows the input, `peak` is a slowly falling reference so the
    /// follower reads 0..1 whatever the level going in.
    PanEnv {
        depth: f32,
        atk: f32,
        rel: f32,
        env: f32,
        peak: f32,
        pos: f32,
    },
    /// A resonant filter the signal sweeps by its own envelope. At high `q` the
    /// filter rings near self-oscillation and every attack excites it, so what
    /// you hear is a narrow resonant peak sliding -- which is what a thin sheet
    /// does when you flex it and its modes shift.
    AutoWah {
        left: BiquadFilter,
        right: BiquadFilter,
        sens: f32,
        base: f32,
        range: f32,
        q: f32,
        atk: f32,
        rel: f32,
        down: bool,
        env: f32,
        peak: f32,
        cutoff: f32,
        tick: u32,
        wobble: f32,
        wob_inc: f32,
        wob_phase: f32,
    },
    Phaser(Phaser),
    Vowel(Formant),
    Saturator(Saturator),
    /// Boxed, with the reverb: their buffers live inline (32 KB, 18 KB), and
    /// every node is as large as the largest kind. Boxed, a node is a few
    /// hundred bytes, which is what lets a voice keep its nodes allocated.
    Chorus(Box<Chorus>),
    /// Boxed for the same reason: its lines live inline (6 KB).
    Tape(Box<Tape>),
    Bitcrusher(Bitcrusher),
    Compressor(Compressor),
    Limiter(Limiter),
    TiltEq(TiltEq),
    ThreeBandEq(ThreeBandEq),
    ParamEq(ParamEq),
    Clip(Clipper),
    Transient(Transient),
    Glue(Glue),
    BassMono(crate::stereo::BassMono),
    Delay(Delay),
    Reverb(Box<DattorroReverb>),
    Hall(Box<Hall>),
    Capture(Capture),

    // ── Output ──
    Output,
}

impl AsMut<NodeKind> for NodeKind {
    fn as_mut(&mut self) -> &mut NodeKind {
        self
    }
}

impl NodeKind {
    /// True for the nodes that run at four times the rate (`saturate`,
    /// `clip`): the way up and down again makes their output a few samples
    /// late, and not the same few at every frequency.
    #[inline]
    pub fn is_late(&self) -> bool {
        matches!(self, NodeKind::Saturator(_) | NodeKind::Clip(_) | NodeKind::Tape(_))
    }

    /// For such a node, the sound it was last given brought down the same
    /// way with nothing done to it: as late as its output at every
    /// frequency. Blended with the sound as it went in the output would comb
    /// (half and half: a notch at 6.5 kHz), so a chain's dry/wet blend takes
    /// this for its dry side, at any wet. `None` for every other node, whose
    /// dry side is the sound itself.
    #[inline]
    pub fn late_dry(&mut self) -> Option<(f32, f32)> {
        match self {
            NodeKind::Saturator(s) => Some(s.dry_stereo()),
            NodeKind::Clip(c) => Some(c.dry_stereo()),
            NodeKind::Tape(t) => Some(t.dry_stereo()),
            _ => None,
        }
    }

    /// How many samples late a node is when that is more than a chain's
    /// crossing can take for nothing: a `tape`, whose read point rests a
    /// swing behind (0.3 to 4 ms). 0 for every other node, the few samples of
    /// a `saturate` among them.
    #[inline]
    pub fn latency(&self) -> u32 {
        match self {
            NodeKind::Tape(t) => t.latency(),
            _ => 0,
        }
    }

    /// Process one sample. Reads from `inputs` (gathered from connected nodes).
    #[inline]
    pub fn process(&mut self, inputs: &[f32; MAX_NODE_INPUTS], input_count: u8) -> f32 {
        match self {
            NodeKind::Osc(osc) => osc.next_sample(),
            NodeKind::PitchOsc(po) => po.next_sample(),
            NodeKind::Kick(k) => k.next_sample(),
            NodeKind::Hat(h) => h.next_sample(),
            NodeKind::Snare(s) => s.next_sample(),
            NodeKind::Clap(c) => c.next_sample(),
            NodeKind::Noise(noise) => noise.next_sample(),
            NodeKind::Lfo(lfo) => lfo.next_sample(),
            NodeKind::BarLfo(l) => l.next_sample(),
            NodeKind::Vel { value, .. } | NodeKind::Key { value, .. } => *value,
            NodeKind::Rand(r) => r.next_sample(),
            NodeKind::Wander(w) => w.next_sample(),
            NodeKind::Dust(d) => d.next_sample(),
            NodeKind::Capture(c) => c.process(inputs[0]),
            NodeKind::Env(env) => env.next_sample(),
            NodeKind::Biquad(m) => m.process(inputs[0]),
            NodeKind::Ladder(m) => m.process(inputs[0]),
            NodeKind::Svf(m) => m.process(inputs[0]),
            NodeKind::AutoPan { lfo, .. } => {
                let _ = lfo.next_sample();
                inputs[0]
            }
            // Panning is a stereo gesture; in mono the signal passes.
            NodeKind::PanEnv { .. } => inputs[0],
            NodeKind::AutoWah { left, .. } => left.process(inputs[0]),
            NodeKind::Phaser(p) => p.process(inputs[0]),
            NodeKind::Vowel(v) => v.process(inputs[0]),

            NodeKind::Mix => inputs[..input_count as usize].iter().sum(),

            NodeKind::Gain(g) => inputs[0] * *g,
            NodeKind::SwungGain { amount, by } => inputs[0] * *amount * (1.0 + *by).max(0.0),
            NodeKind::Vca => inputs[0] * inputs[1],
            // A place between two speakers; with one channel the sound passes.
            NodeKind::Pan { .. } => inputs[0],

            NodeKind::Saturator(sat) => sat.process(inputs[0]),
            NodeKind::Chorus(chorus) => chorus.process(inputs[0]),
            NodeKind::Tape(t) => t.process(inputs[0]),
            NodeKind::Bitcrusher(bc) => {
                let (l, _) = bc.process_stereo(inputs[0], inputs[0]);
                l
            }
            NodeKind::Compressor(comp) => {
                let (l, _) = comp.process_stereo(inputs[0], inputs[0]);
                l
            }
            NodeKind::Limiter(lim) => {
                let (l, _) = lim.process_stereo(inputs[0], inputs[0]);
                l
            }
            NodeKind::TiltEq(eq) => {
                let (l, _) = eq.process_stereo(inputs[0], inputs[0]);
                l
            }
            NodeKind::ThreeBandEq(eq) => {
                let (l, _) = eq.process_stereo(inputs[0], inputs[0]);
                l
            }
            NodeKind::ParamEq(eq) => eq.process(inputs[0]),
            NodeKind::Clip(c) => c.process(inputs[0]),
            NodeKind::Transient(t) => t.process(inputs[0]),
            NodeKind::Glue(g) => g.process(inputs[0]),
            // One channel has no side to take the lows out of.
            NodeKind::BassMono(_) => inputs[0],
            NodeKind::Delay(d) => d.process(inputs[0]),
            NodeKind::Reverb(r) => r.process(inputs[0]),
            NodeKind::Hall(h) => {
                let (l, r) = h.process(inputs[0], inputs[0]);
                (l + r) * 0.5
            }

            NodeKind::Output => inputs[0],
        }
    }

    /// Several connections into a node that reads one input add up there, as
    /// they do into `mix` and into a port. Each node reads `inputs[0]`, so
    /// without this the first connection was the node's whole input and the
    /// rest were dropped in silence: `a > out` and `b > out` played `a`. A
    /// VCA keeps its envelope, wired first, apart from the sound it shapes.
    /// Called only on a node with more than one connection.
    #[inline]
    pub fn add_up(&self, inputs: &mut [f32; MAX_NODE_INPUTS], input_count: u8) {
        let n = (input_count as usize).min(MAX_NODE_INPUTS);
        match self {
            NodeKind::Mix => {}
            NodeKind::Vca => {
                if n > 2 {
                    inputs[1] = inputs[1..n].iter().sum();
                }
            }
            _ => inputs[0] = inputs[..n].iter().sum(),
        }
    }

    /// Take this sample's modulation, from the ports `mask` says are wired.
    /// Called before [`process`](Self::process), and only on a node that has
    /// something wired into a port.
    #[inline]
    pub fn modulate(&mut self, mods: &[f32; port::COUNT], mask: u16) {
        let cut = (mask & port::bit(port::CUTOFF) != 0).then(|| mods[port::CUTOFF as usize]);
        match self {
            NodeKind::Osc(osc) => osc.modulate(mods, mask),
            NodeKind::Lfo(lfo) => lfo.bend_rate(crate::math::pow2(mods[port::RATE as usize])),
            NodeKind::Dust(d) => d.set_rate(mods[port::RATE as usize]),
            NodeKind::Rand(r) => r.trigger(mods[port::DRAW as usize]),
            NodeKind::Gain(g) => *self = NodeKind::SwungGain { amount: *g, by: mods[port::AMOUNT as usize] },
            NodeKind::SwungGain { by, .. } => *by = mods[port::AMOUNT as usize],
            NodeKind::Pan { by, .. } => *by = mods[port::PAN as usize],
            NodeKind::Ladder(m) => m.cut_mod = cut,
            NodeKind::Svf(m) => {
                m.cut_mod = cut;
                m.morph_mod = mods[port::MORPH as usize];
                if mask & port::bit(port::RING) != 0 {
                    m.ring_port(mods[port::RING as usize]);
                }
            }
            NodeKind::Env(e) => {
                e.swing([port::ATTACK, port::DECAY, port::RELEASE].map(|p| mods[p as usize]));
            }
            NodeKind::Kick(k) => k.swing(mods[port::DECAY as usize], mods[port::PITCH as usize]),
            NodeKind::Hat(h) => h.swing(mods[port::DECAY as usize], mods[port::PITCH as usize]),
            NodeKind::Snare(d) => d.swing(mods[port::DECAY as usize], mods[port::PITCH as usize]),
            NodeKind::Clap(c) => c.swing(mods[port::DECAY as usize]),
            _ => {}
        }
    }

    /// Process a stereo pair through this node.
    /// Effects with native stereo support use it; others fall back to dual-mono.
    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        match self {
            NodeKind::Compressor(comp) => comp.process_stereo(l, r),
            NodeKind::Limiter(lim) => lim.process_stereo(l, r),
            NodeKind::TiltEq(eq) => eq.process_stereo(l, r),
            NodeKind::ThreeBandEq(eq) => eq.process_stereo(l, r),
            // Each holds state per channel, or follows both channels together:
            // the dual-mono fallback would run both through one state.
            NodeKind::ParamEq(eq) => eq.process_stereo(l, r),
            NodeKind::Clip(c) => c.process_stereo(l, r),
            NodeKind::Transient(t) => t.process_stereo(l, r),
            NodeKind::Glue(g) => g.process_stereo(l, r),
            NodeKind::BassMono(m) => m.process_stereo(l, r),
            NodeKind::Bitcrusher(bc) => bc.process_stereo(l, r),
            NodeKind::Saturator(sat) => sat.process_stereo(l, r),
            NodeKind::Gain(g) => (l * *g, r * *g),
            NodeKind::SwungGain { amount, by } => {
                let g = *amount * (1.0 + *by).max(0.0);
                (l * g, r * g)
            }
            NodeKind::Pan { pos, by } => crate::stereo::place(l, r, crate::math::clamp(*pos + *by, -1.0, 1.0)),
            NodeKind::Phaser(p) => p.process_stereo(l, r),
            // Filters and the chorus each hold a delay line or state registers.
            // The dual-mono fallback below clocks them twice per stereo frame
            // and runs both channels through one copy of that state.
            NodeKind::Biquad(m) => m.process_stereo(l, r),
            NodeKind::Ladder(m) => m.process_stereo(l, r),
            NodeKind::Svf(m) => m.process_stereo(l, r),
            NodeKind::Chorus(c) => c.process_stereo(l, r),
            NodeKind::Tape(t) => t.process_stereo(l, r),
            // Explicit, because the dual-mono fallback would step the capture's
            // read position twice per stereo sample.
            NodeKind::Capture(c) => c.process_stereo(l, r),
            // Same reason, and it matters more here: calling a delay line twice
            // per stereo sample double-clocks it and runs both channels through
            // one state. A bus reverb came out as wind and rain.
            NodeKind::Delay(d) => d.process_stereo(l, r),
            NodeKind::Reverb(rv) => rv.process_stereo_in(l, r),
            NodeKind::Hall(h) => h.process(l, r),
            NodeKind::Vowel(v) => v.process_stereo(l, r),
            // approx_constant: the pan law is tuned at this precision; SQRT_2 is a
            // different f32 and would shift every auto-panned gain.
            #[allow(clippy::approx_constant)]
            NodeKind::AutoPan { lfo, depth, .. } => {
                // Equal-power pan driven by the LFO: p in -1..1
                let p = lfo.next_sample() * *depth;
                let angle = (p + 1.0) * 0.25 * crate::math::PI; // 0..pi/2
                let gl = crate::math::cos(angle) * 1.4142;
                let gr = crate::math::sin(angle) * 1.4142;
                // Pan the channels where they are. Blending half the mono sum
                // back in fed a quarter of each channel into the other, which on
                // a reverb return — the one place the signal is already wide —
                // took the correlation of a 100% wet bus from 0.37 to 0.77. With
                // a mono source the two forms are the same expression.
                (l * gl, r * gr)
            }
            NodeKind::AutoWah {
                left,
                right,
                sens,
                base,
                range,
                atk,
                rel,
                down,
                env,
                peak,
                cutoff,
                tick,
                wobble,
                wob_inc,
                wob_phase,
                ..
            } => {
                let level = crate::math::abs(l) + crate::math::abs(r);
                let c = if level > *env { *atk } else { *rel };
                *env += (level - *env) * c;
                // The pedal's Gain knob: how much signal reaches the detector,
                // against a fixed threshold. Normalising against a rolling peak
                // instead leaves the filter open for as long as a chord rings,
                // and the sweep stops following the playing.
                *peak = *sens * 40.0 + 0.5;
                // Retune every 8 samples and glide there gently. A biquad at
                // Q 18 whose coefficients jump is a zipper: the ring is what we
                // want, the grit on the way is not.
                *tick = tick.wrapping_add(1);
                if (*tick).is_multiple_of(RETUNE) {
                    let norm = (*env * *peak).min(1.0);
                    let mut target = if *down { *base + *range * (1.0 - norm) } else { *base + *range * norm };
                    // Bending a sheet and letting go does not move the resonance
                    // once: it rings back and forth and settles. The wobble
                    // rides on the envelope, so a fresh hit swings wide and the
                    // swing dies with the note.
                    if *wobble > 0.0 {
                        *wob_phase += *wob_inc * RETUNE as f32;
                        if *wob_phase >= 1.0 {
                            *wob_phase -= 1.0;
                        }
                        target += *wobble * norm * crate::math::sin(*wob_phase * crate::math::TWO_PI);
                    }
                    // Asymmetric on purpose: the sweep opens with the attack
                    // and closes slowly. Gliding up as gently as it comes down
                    // puts the bright part of the hit after the transient
                    // instead of on it, which reads as a late attack.
                    let slew = if target > *cutoff { 0.55 } else { 0.06 };
                    *cutoff += (target - *cutoff) * slew;
                    let hz = crate::math::clamp(*cutoff, 30.0, 16000.0);
                    left.set_cutoff(hz);
                    right.set_cutoff(hz);
                }
                (left.process(l), right.process(r))
            }
            NodeKind::PanEnv { depth, atk, rel, env, peak, pos } => {
                // Follow the input, then place it by how loud it is against its
                // own recent peak: the hit lands to one side and the decay walks
                // back across. A struck chord sweeps as it rings out.
                let level = crate::math::abs(l) + crate::math::abs(r);
                let c = if level > *env { *atk } else { *rel };
                *env += (level - *env) * c;
                *peak = if *env > *peak { *env } else { *peak * PANENV_PEAK_FALL };
                // Below the floor the ratio is two small numbers dividing each
                // other, which chatters at sample rate and reads as a crushed,
                // grainy tail. There, hold the last position instead.
                if *peak > PANENV_FLOOR {
                    let norm = (*env / *peak).min(1.0);
                    let target = *depth * (2.0 * norm - 1.0);
                    *pos += (target - *pos) * PANENV_SLEW;
                }
                // A balance law, not a pan law: one channel holds at unity and
                // the other gives way. Constant-power panning boosts a channel
                // by 3 dB at the extremes, and this node is reached for on
                // signals that are already near the ceiling.
                let p = *pos;
                let gl = if p > 0.0 { 1.0 - p } else { 1.0 };
                let gr = if p < 0.0 { 1.0 + p } else { 1.0 };
                (l * gl, r * gr)
            }
            // Dual-mono fallback for everything else
            _ => {
                let mut inp = [0.0f32; MAX_NODE_INPUTS];
                inp[0] = l;
                let ol = self.process(&inp, 1);
                inp[0] = r;
                let or = self.process(&inp, 1);
                (ol, or)
            }
        }
    }

    /// One frame of a node whose inputs are stereo, in a stereo instrument:
    /// what arrives on the left and on the right, each already added up.
    /// The nodes that only combine their inputs do so a channel at a time
    /// (a VCA's envelope is the same on both); everything else has its own
    /// state per channel behind [`Self::process_stereo`].
    #[inline]
    pub fn process_pair(
        &mut self,
        left: &[f32; MAX_NODE_INPUTS],
        right: &[f32; MAX_NODE_INPUTS],
        input_count: u8,
    ) -> (f32, f32) {
        match self {
            NodeKind::Mix | NodeKind::Vca | NodeKind::Output => {
                (self.process(left, input_count), self.process(right, input_count))
            }
            _ => self.process_stereo(left[0], right[0]),
        }
    }

    /// Whether this is a node [`Self::keep`] carries across a live edit.
    pub fn keeps(&self) -> bool {
        matches!(self, NodeKind::Glue(_))
    }

    /// Take over what `old`, the node of this kind in the chain before a
    /// live edit, holds of the song so far. Only for the nodes that would
    /// otherwise step the level as they start again: `glue`. (Not a filter
    /// such as `mono`: the old engine plays on for the crossfade through
    /// its own chain and rings out what its filters hold, so a new one
    /// started from nothing adds up with it to the filter that never
    /// stopped, where a copy of the old one's memory is heard twice.)
    ///
    /// `same_input` is whether what stands in front of this node in its
    /// chain is what stood in front of `old`: where it is, a `glue` carries
    /// over whole; where it is not, it keeps its reading of the song and
    /// finds the scale the sound now arrives on by listening. (A `gain`
    /// edited in front is neither: the chain knows the ratio and calls
    /// `Glue::keep_scaled` itself.)
    pub fn keep(&mut self, old: &NodeKind, same_input: bool) {
        if let (NodeKind::Glue(g), NodeKind::Glue(o)) = (self, old) {
            g.keep(o, same_input)
        }
    }

    /// Runtime automation of effect parameters by name (master / bus chains).
    /// Returns false when this node has no such parameter.
    pub fn set_named(&mut self, name: &str, value: f32) -> bool {
        match (self, name) {
            (NodeKind::TiltEq(eq), "tilt") => {
                eq.set_tilt(value);
                true
            }
            (NodeKind::ThreeBandEq(eq), "eq_low") => {
                eq.set_low(value);
                true
            }
            (NodeKind::ThreeBandEq(eq), "eq_mid") => {
                eq.set_mid(value);
                true
            }
            (NodeKind::ThreeBandEq(eq), "eq_high") => {
                eq.set_high(value);
                true
            }
            (NodeKind::Saturator(s), "drive") => {
                s.set_drive(value);
                true
            }
            (NodeKind::Clip(c), "drive") => {
                c.set_drive(value);
                true
            }
            (NodeKind::Gain(g), "gain") => {
                *g = value;
                true
            }
            (NodeKind::Vowel(v), "position") => {
                v.set_position(value);
                true
            }
            (NodeKind::Capture(c), n) => c.set_named(n, value),
            (NodeKind::Limiter(l), "limiter") => {
                l.set_threshold(value);
                true
            }
            (NodeKind::Compressor(c), "comp_threshold") => {
                c.set_threshold(value);
                true
            }
            (NodeKind::Biquad(m), "cutoff") => {
                m.base_cutoff = value;
                m.filter.set_cutoff(value);
                m.filter_r.set_cutoff(value);
                true
            }
            (NodeKind::Ladder(m), "cutoff") => {
                m.base_cutoff = value;
                m.filter.set_cutoff(value);
                m.filter_r.set_cutoff(value);
                true
            }
            (NodeKind::Svf(m), "cutoff") => {
                m.base_cutoff = value;
                m.filter.set_cutoff(value);
                m.filter_r.set_cutoff(value);
                true
            }
            // Not the bandpass, which has no mode to turn: it passes the knob
            // on to the next `svf` of the chain.
            (NodeKind::Svf(m), "morph") if !m.bandpass => {
                m.morph = crate::math::clamp(value, 0.0, 1.0);
                true
            }
            _ => false,
        }
    }

    /// Like [`set_named`](Self::set_named), for a value arriving from a knob:
    /// a cutoff glides there over a few milliseconds instead of jumping, so a
    /// turn is heard as a sweep rather than a run of steps. Anything else is
    /// set at once.
    pub fn glide_named(&mut self, name: &str, value: f32) -> bool {
        match (self, name) {
            (NodeKind::Biquad(m), "cutoff") => {
                m.glide_to = value.max(1.0);
                true
            }
            (NodeKind::Ladder(m), "cutoff") => {
                m.glide_to = value.max(1.0);
                true
            }
            (NodeKind::Svf(m), "cutoff") => {
                m.glide_to = value.max(1.0);
                true
            }
            (node, _) => node.set_named(name, value),
        }
    }

    /// Retune bar-synced modulation to the song tempo.
    pub fn set_bpm(&mut self, bpm: f32) {
        match self {
            NodeKind::Biquad(m) => m.set_bpm(bpm),
            NodeKind::Ladder(m) => m.set_bpm(bpm),
            NodeKind::Svf(m) => m.set_bpm(bpm),
            NodeKind::AutoPan { lfo, bars, .. } => {
                if *bars > 0.0 {
                    lfo.set_rate(bpm / 60.0 / 4.0 / *bars);
                }
            }
            NodeKind::Phaser(p) => p.set_bpm(bpm),
            NodeKind::Vowel(v) => v.set_bpm(bpm),
            NodeKind::Delay(d) => d.set_bpm(bpm, SAMPLE_RATE),
            _ => {}
        }
    }

    pub fn gate_on(&mut self) {
        match self {
            NodeKind::Env(env) => env.gate_on(),
            NodeKind::Ladder(m) => m.gate_on(),
            NodeKind::Biquad(m) => m.gate_on(),
            NodeKind::Svf(m) => m.gate_on(),
            _ => {}
        }
    }

    pub fn gate_off(&mut self) {
        match self {
            NodeKind::Env(env) => env.gate_off(),
            NodeKind::Ladder(m) => m.gate_off(),
            NodeKind::Biquad(m) => m.gate_off(),
            NodeKind::Svf(m) => m.gate_off(),
            _ => {}
        }
    }

    pub fn set_frequency(&mut self, freq: f32) {
        if let NodeKind::Osc(osc) = self {
            osc.set_frequency(freq);
        }
    }

    /// The pitch the voice is at, in Hz, to a `key`: the note, and every
    /// sample of a slide.
    #[inline]
    pub fn set_key(&mut self, freq: f32) {
        if let NodeKind::Key { depth, from, value } = self {
            *value = *depth * crate::math::ln(freq.max(1.0) / *from) / core::f32::consts::LN_2;
        }
    }

    pub fn set_velocity(&mut self, vel: f32) {
        match self {
            NodeKind::Ladder(m) => m.set_velocity(vel),
            NodeKind::Biquad(m) => m.set_velocity(vel),
            NodeKind::Svf(m) => m.velocity = vel,
            NodeKind::Vel { depth, value } => *value = *depth * vel,
            _ => {}
        }
    }

    pub fn is_idle(&self) -> bool {
        match self {
            NodeKind::Env(env) => env.is_idle(),
            NodeKind::Kick(k) => k.is_idle(),
            NodeKind::Hat(h) => h.is_idle(),
            NodeKind::Snare(s) => s.is_idle(),
            NodeKind::Clap(c) => c.is_idle(),
            _ => false,
        }
    }

    /// Tell a random node which note this is: `hit`, the number of the note
    /// among those the instrument has played, and `clock`, the samples since
    /// the instrument started. A `rand` and a `dust` draw from the first, so
    /// each note gets its own; a `wander` goes to the second, so every note
    /// finds the one curve where it is, and an `lfo` with `bars=` to the
    /// second and to `beat`, where the song is in bars. Anything else has
    /// nothing to hear.
    pub fn strike(&mut self, spec: &NodeSpec, hit: u32, clock: u32, beat: &BarClock) {
        match self {
            NodeKind::BarLfo(l) => (l.clock, l.beat) = (clock, *beat),
            NodeKind::Rand(r) => *r = RandState::new(spec, hit),
            // A free sample-and-hold draws other values on every note.
            NodeKind::Lfo(l) => {
                if let NodeSpec::Lfo { shape: LfoWaveform::SampleHold, seed, .. } = spec {
                    l.seed(crate::rng::stir(*seed, hit));
                }
            }
            NodeKind::Dust(d) => *d = DustState::new(spec, hit),
            NodeKind::Wander(w) => *w = WanderState::new(spec, clock),
            NodeKind::Tape(t) => t.strike(hit),
            _ => {}
        }
    }

    /// Become the drum `spec` describes for hit number `hit` of its
    /// instrument, in place: what a node that sways ([`NodeSpec::sways`]) is
    /// on that hit. Anything else is left as it is.
    pub fn renew_hit(&mut self, spec: &NodeSpec, hit: u32) {
        match self {
            NodeKind::Kick(k) => *k = KickState::new_hit(spec, hit),
            NodeKind::Hat(h) => *h = HatState::new_hit(spec, hit),
            NodeKind::Snare(s) => *s = SnareState::new_hit(spec, hit),
            NodeKind::Clap(c) => *c = ClapState::new_hit(spec, hit),
            _ => {}
        }
    }

    /// Put a `wander` back on its curve at `clock` if it is anywhere else:
    /// a voice that was not run while its track sat out a scene. A voice
    /// that has run every sample is there already and nothing is done.
    /// An `lfo` with `bars=` is told where the song is, clock and bars: a
    /// tempo may have changed since the block before.
    #[inline]
    pub fn keep_time(&mut self, spec: &NodeSpec, clock: u32, beat: &BarClock) {
        match self {
            NodeKind::Wander(w) if w.clock != clock => *w = WanderState::new(spec, clock),
            NodeKind::BarLfo(l) => (l.clock, l.beat) = (clock, *beat),
            _ => {}
        }
    }

    /// Become what `spec` instantiates, reusing this node's memory: a voice
    /// does this on every note. The kinds that own a buffer (a delay line, a
    /// capture window, the chorus) are cleared and set again in place, which
    /// plays exactly as a fresh one does; the rest are small and simply made
    /// again. The reverb is made again too: its `reset` leaves state behind,
    /// and it lives on buses and the master, never in a voice.
    pub fn renew(&mut self, spec: &NodeSpec) {
        match (&mut *self, spec) {
            (NodeKind::Delay(d), NodeSpec::Delay { .. }) => {
                d.reset();
                spec.set_delay(d, 120.0);
            }
            (NodeKind::Capture(c), NodeSpec::Capture { .. }) => c.reset(),
            (NodeKind::Hall(h), NodeSpec::Hall { .. }) => {
                h.reset();
                spec.set_hall(h);
            }
            (NodeKind::Tape(t), NodeSpec::Tape { set, seed }) => t.renew(*set, *seed),
            (NodeKind::Chorus(c), NodeSpec::Chorus { mix, rate, depth, delay, bbd }) => {
                c.reset();
                c.set_mix(*mix);
                c.set_rate(*rate);
                c.set_delay_ms(*delay);
                c.set_depth_ms(*depth);
                c.set_bbd(*bbd);
            }
            _ => *self = spec.instantiate(),
        }
    }

    pub fn reset(&mut self) {
        match self {
            NodeKind::Osc(osc) => osc.reset(),
            NodeKind::PitchOsc(po) => po.reset(),
            // A kick is made again on every hit (`renew`); reset only stops it.
            NodeKind::Kick(k) => k.done = true,
            NodeKind::Hat(h) => h.done = true,
            NodeKind::Snare(s) => s.done = true,
            NodeKind::Clap(c) => c.done = true,
            NodeKind::Noise(_) => {}
            // Made again for each note (`renew`, then `strike`).
            NodeKind::Rand(_) | NodeKind::Wander(_) | NodeKind::Dust(_) => {}
            NodeKind::BarLfo(_) | NodeKind::Vel { .. } | NodeKind::Key { .. } => {}
            NodeKind::Lfo(lfo) => lfo.reset(),
            NodeKind::AutoPan { lfo, .. } => lfo.reset(),
            NodeKind::Capture(c) => c.reset(),
            NodeKind::Phaser(p) => p.reset(),
            NodeKind::Vowel(v) => v.reset(),
            NodeKind::Env(env) => env.reset(),
            NodeKind::PanEnv { env, peak, pos, .. } => {
                *env = 0.0;
                *peak = 0.0;
                *pos = 0.0;
            }
            NodeKind::AutoWah { left, right, env, peak, cutoff, base, wob_phase, .. } => {
                left.reset();
                right.reset();
                *env = 0.0;
                *peak = 0.0;
                *cutoff = *base;
                *wob_phase = 0.0;
            }
            NodeKind::Biquad(m) => m.reset(),
            NodeKind::Ladder(m) => m.reset(),
            NodeKind::Svf(m) => m.reset(),
            NodeKind::Mix
            | NodeKind::Gain(_)
            | NodeKind::SwungGain { .. }
            | NodeKind::Vca
            | NodeKind::Pan { .. }
            | NodeKind::Output => {}
            NodeKind::Saturator(s) => s.reset(),
            NodeKind::Chorus(c) => c.reset(),
            NodeKind::Tape(t) => t.reset(),
            NodeKind::Bitcrusher(bc) => bc.reset(),
            NodeKind::Compressor(comp) => comp.reset(),
            NodeKind::Limiter(lim) => lim.reset(),
            NodeKind::TiltEq(eq) => eq.reset(),
            NodeKind::ThreeBandEq(eq) => eq.reset(),
            NodeKind::ParamEq(eq) => eq.reset(),
            NodeKind::Clip(c) => c.reset(),
            NodeKind::Transient(t) => t.reset(),
            NodeKind::Glue(g) => g.reset(),
            NodeKind::BassMono(m) => m.reset(),
            NodeKind::Delay(d) => d.reset(),
            NodeKind::Reverb(r) => r.reset(),
            NodeKind::Hall(h) => h.reset(),
        }
    }
}

#[cfg(test)]
mod renew_tests {
    use super::*;

    /// Feed a node a burst, renew it, and it must then play exactly what a
    /// freshly instantiated one plays: no tail, no state left over.
    fn renews_like_new(spec: NodeSpec) {
        let input = |i: usize| if i % 97 < 40 { ((i as f32) * 0.37).sin() * 0.8 } else { 0.0 };
        let mut used = spec.instantiate();
        for i in 0..20_000 {
            let mut ins = [0.0; MAX_NODE_INPUTS];
            ins[0] = input(i);
            used.process(&ins, 1);
        }
        used.renew(&spec);
        let mut fresh = spec.instantiate();
        for i in 0..20_000 {
            let mut ins = [0.0; MAX_NODE_INPUTS];
            ins[0] = input(i);
            let (a, b) = (used.process(&ins, 1), fresh.process(&ins, 1));
            assert_eq!(a.to_bits(), b.to_bits(), "{spec:?} differs at sample {i}");
        }
    }

    #[test]
    fn a_renewed_node_plays_like_a_new_one() {
        renews_like_new(NodeSpec::Delay {
            sync_div: 0.25,
            feedback: 0.6,
            wow: 0.0,
            flutter: 0.0,
            damp: 0.0,
            low: 0.0,
            drive: 0.0,
            offset: 0.0,
        });
        renews_like_new(NodeSpec::Delay {
            sync_div: 0.25,
            feedback: 0.6,
            wow: 0.7,
            flutter: 0.5,
            damp: 0.0,
            low: 0.0,
            drive: 0.0,
            offset: 0.0,
        });
        renews_like_new(NodeSpec::Delay {
            sync_div: 0.125,
            feedback: 0.6,
            wow: 0.3,
            flutter: 0.0,
            damp: 0.5,
            low: 0.4,
            drive: 3.0,
            offset: 0.011,
        });
        renews_like_new(NodeSpec::Capture { samples: 4_000, start_samples: 0, speed: 0.5, reverse: true, mix: 1.0 });
        renews_like_new(NodeSpec::Chorus { mix: 0.5, rate: 1.2, depth: 5.0, delay: 25.0, bbd: 0.0 });
        renews_like_new(NodeSpec::Chorus { mix: 0.5, rate: 0.5, depth: 1.8, delay: 3.5, bbd: 0.7 });
        renews_like_new(NodeSpec::Hall {
            size: 0.7,
            damp: 0.4,
            low: 0.3,
            depth: 0.8,
            predelay: 12.0,
            attack: 0.0,
            air: 0.0,
            grain: 0.0,
        });
        renews_like_new(NodeSpec::Hall {
            size: 0.7,
            damp: 0.4,
            low: 0.3,
            depth: 0.8,
            predelay: 12.0,
            attack: 120.0,
            air: 0.7,
            grain: 0.6,
        });
        renews_like_new(NodeSpec::Saturator { drive: 2.0 });
        renews_like_new(NodeSpec::Tape { set: crate::effects::tape::Settings::new(0.8, [None; 6]), seed: 7 });
        renews_like_new(NodeSpec::ParamEq { band: Band::Bell, freq: 300.0, gain_db: -6.0, q: 2.0 });
        renews_like_new(NodeSpec::Clip { drive: 4.0, ceiling: 0.7, exact: false });
        renews_like_new(NodeSpec::Clip { drive: 4.0, ceiling: 0.7, exact: true });
        renews_like_new(NodeSpec::Transient { attack_db: 6.0, sustain_db: -6.0 });
        renews_like_new(NodeSpec::Glue { amount: 0.8, ratio: 3.0, attack_ms: 10.0, release_ms: 0.0, hp: 120.0 });
        renews_like_new(NodeSpec::BassMono { freq: 120.0 });
        renews_like_new(NodeSpec::Kick {
            note: 55.0,
            start: 900.0,
            knee: 165.0,
            snap_ms: 4.0,
            chirp: 3000.0,
            chirp_ms: 1.0,
            body_ms: 70.0,
            attack_ms: 1.0,
            hold_ms: 80.0,
            sag_db: -2.0,
            release_ms: 160.0,
            phase: 0.25,
            click: 0.02,
            tone: 3000.0,
            drive: 0.3,
            vary: 0.0,
            vary_pitch: 0.0,
        });
        renews_like_new(NodeSpec::Hat {
            decay_ms: 80.0,
            band: 8000.0,
            floor: 6000.0,
            noise: 0.3,
            pitch: 205.0,
            gain: 1.0,
            vary: 0.0,
        });
        renews_like_new(NodeSpec::Snare {
            note: 185.0,
            snap_ms: 8.0,
            body_ms: 120.0,
            wires_ms: 180.0,
            band: 4500.0,
            balance: 0.5,
            drive: 0.3,
            vary: 0.0,
        });
        renews_like_new(NodeSpec::Clap { bursts: 4.0, spacing_ms: 11.0, tail_ms: 220.0, band: 1200.0, vary: 0.0 });
    }

    /// With `mid` at the start, a sweep plays sample for sample what it did
    /// before there was a second stage, rising or falling: the old sweep,
    /// written out here as it was.
    #[test]
    fn one_stage_plays_the_old_sweep_bit_for_bit() {
        for (start, end) in [(50.0, 300.0), (300.0, 50.0)] {
            let spec = NodeSpec::PitchOsc {
                waveform: Waveform::Sine,
                start_freq: start,
                end_freq: end,
                decay: 0.999,
                mid_freq: start,
                fast: 0.99,
            };
            let mut node = spec.instantiate();
            let mut osc = Oscillator::new(Waveform::Sine, SAMPLE_RATE);
            osc.set_frequency(start);
            osc.set_drift_enabled(false);
            let mut freq = start;
            for i in 0..20_000 {
                let old = osc.next_sample();
                freq = end + (freq - end) * crate::per_sample(0.999);
                osc.set_frequency(freq);
                let new = node.process(&[0.0; MAX_NODE_INPUTS], 1);
                assert_eq!(new.to_bits(), old.to_bits(), "{start} to {end} differs at sample {i}");
            }
        }
    }

    #[test]
    fn a_node_is_small_enough_to_keep_per_voice() {
        assert!(core::mem::size_of::<NodeKind>() <= 512, "NodeKind is {} bytes", core::mem::size_of::<NodeKind>());
    }
}

#[cfg(test)]
mod kick_tests {
    use super::*;

    /// The highest a kick can be asked to start, chirp and all, plays under
    /// half the rate at whatever rate the engine is built for (the CI renders
    /// at 22050 and 32000 Hz too).
    #[test]
    fn the_kick_never_starts_over_half_the_rate() {
        let spec = NodeSpec::Kick {
            note: 200.0,
            start: 5000.0,
            knee: 2000.0,
            snap_ms: 4.0,
            chirp: 12000.0,
            chirp_ms: 1.0,
            body_ms: 70.0,
            attack_ms: 0.0,
            hold_ms: 80.0,
            sag_db: 0.0,
            release_ms: 160.0,
            phase: 0.0,
            click: 0.0,
            tone: 3000.0,
            drive: 0.0,
            vary: 0.0,
            vary_pitch: 0.0,
        };
        let NodeKind::Kick(k) = spec.instantiate() else { panic!("a kick") };
        let top = k.note + k.body_part + k.snap_part + k.chirp_part;
        assert!(top <= 0.45 * SAMPLE_RATE + 0.5, "starts at {top} Hz at {SAMPLE_RATE} Hz");
        assert!(k.snap_part >= 0.0 && k.chirp_part >= 0.0 && k.body_part > 0.0);
    }

    /// The nodes of one voice of the first instrument, after a second of it.
    fn played(body: &str) -> (crate::graph::GraphTemplate, [Option<NodeKind>; crate::graph::MAX_GRAPH_NODES]) {
        let src = alloc::format!(
            "tempo 120\ninstrument i {{\n{body}\n}}\npattern p {{ C3 }}\ntrack t {{ play p using i out > master }}\n"
        );
        let ast = crate::dsl::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
        let song = crate::dsl::compiler::compile(&ast).unwrap_or_else(|e| panic!("{e:?}"));
        let template = song.instruments[0].as_graph().expect("an instrument graph").clone();
        let mut nodes = template.create_nodes();
        let mut bufs = alloc::boxed::Box::new([[0.0f32; crate::BLOCK_SIZE]; crate::graph::MAX_GRAPH_NODES]);
        for i in 0..SAMPLE_RATE as usize {
            template.run_frame(&mut bufs, i % crate::BLOCK_SIZE, &mut nodes);
        }
        (template, nodes)
    }

    /// Whether any node has left the path it took before there were ports.
    fn modulated(nodes: &[Option<NodeKind>]) -> bool {
        nodes.iter().flatten().any(|n| match n {
            NodeKind::Osc(o) => o.mods.on,
            NodeKind::Ladder(m) => m.cut_mod.is_some(),
            NodeKind::Svf(m) => m.cut_mod.is_some() || m.morph_mod != 0.0,
            _ => false,
        })
    }

    /// A graph with no port in it never reaches the modulate step: every
    /// mask is zero, and after a second no oscillator has switched to its
    /// modulated path and no filter has been handed a cutoff to add. This
    /// pins the switch, not the samples: that the path behind it is the one
    /// main plays is checked by comparing renders, not here.
    #[test]
    fn a_graph_without_ports_never_reaches_the_modulate_step() {
        const VOICE: &str = "  osc saw(55) as a\n  osc pulse(55, pitch=7) as b\n  lfo(3, 0.5) as wob\n  a > mix\n  b > mix\n  wob > mix\n  mix > svf(800, 0.5) as f\n  f > ladder(2000, 0.3) as two\n  two > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out";
        let (template, nodes) = played(VOICE);
        assert!(template.mod_masks.iter().all(|&m| m == 0));
        assert!(!modulated(&nodes));
        // The same graph with one port wired does, so the check can fail.
        let (template, nodes) = played(&alloc::format!("{VOICE}\n  lfo(2, 0.1) > a.pitch"));
        assert!(template.mod_masks.iter().any(|&m| m != 0));
        assert!(modulated(&nodes));
    }
}
