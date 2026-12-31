//! A live signal as an instrument: a guitar, a bass or a microphone on the
//! interface's input, playing in a track like any other sound.
//!
//! The core knows nothing of sound cards. Whoever runs the engine hands it
//! the samples ([`SongEngine::set_input`], [`LivePlayer::process_with_input`])
//! and this module takes them from there: which channel, how loud, and a
//! noise gate. So the same module serves a CLI on a laptop, a browser or a
//! board inside an instrument.
//!
//! [`SongEngine::set_input`]: crate::song_engine::SongEngine::set_input
//! [`LivePlayer::process_with_input`]: crate::live::LivePlayer::process_with_input

use crate::{math, SAMPLE_RATE};

/// Parameters of the `input` module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputParam {
    /// Which side of the input pair is heard: left, right or both.
    Source,
    Gain,
    /// Level the noise gate opens at; 0 is no gate.
    Gate,
}

/// How long the signal takes to come in when it starts in the middle of a
/// sound. The length of a swap's fade-out, so the two add up to one.
const FADE_SAMPLES: usize = crate::live::CROSSFADE_SAMPLES;

/// Louder than any interface hands over. A driver that hands over garbage
/// must not be left ringing in the reverb.
const CEILING: f32 = 8.0;

/// The gate closes at half the level it opens at, so a note dying away
/// around the threshold does not flutter.
const CLOSE_AT: f32 = 0.5;

pub struct InputModule {
    /// How much of the right side each output channel takes, 0 or 1.
    from_right: (f32, f32),
    gain: f32,
    threshold: f32,
    /// The same, as heard: they glide, so a knob does not zip.
    heard_from: (f32, f32),
    heard_gain: f32,
    /// Peak follower of the gate, and how open it is.
    env: f32,
    open: bool,
    gate_gain: f32,
    /// Samples of fade-in left.
    fade: usize,
    /// The coming part of the block has something in it.
    present: bool,
    /// The last part did, and nobody rendered it.
    missed: bool,
    /// Another engine took this signal over: see [`Self::hand_over`].
    handed_over: bool,
    /// Per-sample coefficients.
    glide: f32,
    env_release: f32,
    gate_attack: f32,
    gate_release: f32,
}

impl Default for InputModule {
    fn default() -> Self {
        Self::new()
    }
}

impl InputModule {
    pub fn new() -> Self {
        let per_sample = |seconds: f32| 1.0 - math::exp(-1.0 / (seconds * SAMPLE_RATE));
        Self {
            from_right: (0.0, 0.0),
            gain: 1.0,
            threshold: 0.0,
            heard_from: (0.0, 0.0),
            heard_gain: 1.0,
            env: 0.0,
            open: false,
            gate_gain: 0.0,
            fade: 0,
            present: false,
            missed: false,
            handed_over: false,
            glide: per_sample(0.005),
            env_release: 1.0 - per_sample(0.05),
            gate_attack: per_sample(0.0005),
            gate_release: per_sample(0.03),
        }
    }

    /// Set a parameter on a playing module: it glides there.
    pub fn set_param(&mut self, param: InputParam, value: f32) {
        match param {
            InputParam::Source => {
                self.from_right = match (value * 2.0 + 0.5) as usize {
                    0 => (0.0, 0.0),
                    1 => (1.0, 1.0),
                    _ => (0.0, 1.0),
                }
            }
            InputParam::Gain => self.gain = value,
            InputParam::Gate => self.threshold = value,
        }
    }

    /// Be where the parameters say at once, for a module just built.
    pub fn settle(&mut self) {
        self.heard_from = self.from_right;
        self.heard_gain = self.gain;
    }

    pub fn reset(&mut self) {
        self.settle();
        self.env = 0.0;
        self.open = false;
        self.gate_gain = 0.0;
        self.fade = 0;
        self.present = false;
        self.missed = false;
    }

    /// Come in over the length of a swap's fade-out, where another chain is
    /// letting go of the signal: the two add up to one of it. What this
    /// plays is heard [`OUTPUT_DELAY`](crate::output::OUTPUT_DELAY) samples
    /// later, with the fade-out that far along, so it starts that far in.
    pub fn take_over(&mut self) {
        self.fade = FADE_SAMPLES - crate::output::OUTPUT_DELAY;
    }

    /// Carry on with the gate as `old` has it, so a note held through a swap
    /// does not have to open it again.
    pub fn keep_gate_of(&mut self, old: &Self) {
        self.env = old.env;
        self.open = old.open;
        self.gate_gain = old.gate_gain;
    }

    /// Fall silent for good: the engine that took over plays the signal now,
    /// and this one would double it while it fades out.
    pub fn hand_over(&mut self) {
        self.handed_over = true;
    }

    /// Told what the next part of the block brings, before anyone decides
    /// whether to render it. A track that comes back to a signal already
    /// sounding (a scene that brings it in) fades in rather than start in
    /// the middle of a wave.
    pub fn expect(&mut self, l: &[f32], r: &[f32]) {
        if self.missed {
            self.fade = FADE_SAMPLES;
        }
        self.present = l.iter().chain(r).any(|v| *v != 0.0);
        // Until `process` says otherwise.
        self.missed = self.present;
    }

    /// Nothing is coming in.
    pub fn is_idle(&self) -> bool {
        !self.present
    }

    /// Play `in_l`/`in_r` into `out_l`/`out_r`, all of one length.
    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32]) {
        self.missed = false;
        if self.handed_over {
            out_l.fill(0.0);
            out_r.fill(0.0);
            return;
        }
        for (((il, ir), ol), or) in in_l.iter().zip(in_r).zip(out_l.iter_mut()).zip(out_r.iter_mut()) {
            let (il, ir) = (sane(*il), sane(*ir));
            self.heard_from.0 += (self.from_right.0 - self.heard_from.0) * self.glide;
            self.heard_from.1 += (self.from_right.1 - self.heard_from.1) * self.glide;
            self.heard_gain += (self.gain - self.heard_gain) * self.glide;
            let l = il + (ir - il) * self.heard_from.0;
            let r = il + (ir - il) * self.heard_from.1;

            // The gate listens before the gain, so its threshold is a level
            // of the input and turning the gain does not move it.
            let gate = if self.threshold > 0.0 {
                self.env = math::abs(l).max(math::abs(r)).max(self.env * self.env_release);
                if self.env >= self.threshold {
                    self.open = true;
                } else if self.env < self.threshold * CLOSE_AT {
                    self.open = false;
                }
                let (to, by) = if self.open { (1.0, self.gate_attack) } else { (0.0, self.gate_release) };
                self.gate_gain += (to - self.gate_gain) * by;
                self.gate_gain
            } else {
                self.gate_gain += (1.0 - self.gate_gain) * self.gate_attack;
                1.0
            };

            let mut g = self.heard_gain * gate;
            if self.fade > 0 {
                g *= 1.0 - self.fade as f32 / FADE_SAMPLES as f32;
                self.fade -= 1;
            }
            *ol = l * g;
            *or = r * g;
        }
    }
}

/// A sample as handed over, or silence where it is not a number.
fn sane(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-CEILING, CEILING)
    } else {
        0.0
    }
}
