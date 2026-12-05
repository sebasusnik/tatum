//! What a tape machine does to what passes through it, one knob for the
//! whole and an argument for each part.
//!
//! In the order the sound meets them: a soft ceiling that is a little
//! lopsided and that the highs reach first (they are lifted on the way in
//! and brought back after it, as a recorder's emphasis does), the transport
//! (wow and flutter, the `delay` node's own, on the whole signal and nearly
//! the same on both sides), the head (a low cut with a bump over it, and a
//! gentle roll-off at the top), and hiss.
//!
//! The hiss is written against the signal, not against full scale: a track
//! sits at whatever level its mix gives it and the song is levelled after
//! the master, so a number against full scale would be a different hiss in
//! every place. It stands a number of decibels under the peaks the signal
//! has had lately, stays there between notes as a machine's does, and is
//! shut once the signal has fallen under the hiss itself: silence in is
//! silence out, half a second later.

use crate::effects::delay::{Delay, Drift, FLUTTER_SECONDS, MIN_MOD_DELAY, WOW_SECONDS};
use crate::math;
use crate::primitives::halfband::Shaped;
use crate::rng::{stir, Rng};
use crate::SAMPLE_RATE;

/// The arguments that follow `amount` when they are not written, in the
/// order `Settings::values` holds them.
pub const ARGS: [&str; 6] = ["drive", "top", "low", "wow", "flutter", "hiss"];
/// `hiss` at or under this many dB is no hiss.
pub const HISS_OFF_DB: f32 = -100.0;

/// What a `tape(...)` is written with, each argument at its value: the one
/// written, or the one `amount` gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub amount: f32,
    pub values: [f32; 6],
    /// Bit `i`: `ARGS[i]` was written, and no longer follows `amount`.
    pub written: u8,
}

impl Settings {
    /// What `amount` gives `ARGS[i]`: at 0 a wire but for a 20 Hz low cut,
    /// at 1 a tired cassette.
    pub fn follow(amount: f32, i: usize) -> f32 {
        match i {
            0 => 1.5 * amount,
            1 => 20_000.0 * math::pow(0.3, amount),
            2 => 20.0 + 30.0 * amount,
            3 => 0.25 * amount,
            4 => 0.2 * amount,
            _ if amount > 0.0 => -78.0 + 30.0 * amount,
            _ => HISS_OFF_DB,
        }
    }

    pub fn new(amount: f32, written: [Option<f32>; 6]) -> Self {
        let mut s = Self { amount, values: [0.0; 6], written: 0 };
        for (i, w) in written.iter().enumerate() {
            s.values[i] = w.unwrap_or_else(|| Self::follow(amount, i));
            s.written |= (w.is_some() as u8) << i;
        }
        s
    }
}

/// The line the transport reads: the furthest the wow and flutter swing
/// (4 ms), each way from where the read point rests, and the cubic read's
/// taps.
const LINE: usize = (SAMPLE_RATE * 0.0085) as usize + 8;
/// How often the wow and flutter are worked out, in samples (0.36 ms); the
/// read point goes straight from one to the next. They move at 17 Hz at most.
const CONTROL: usize = (SAMPLE_RATE / 2756.0) as usize;
/// How much of the swing is not the same on both sides: one tape carries
/// both channels, and what differs is the little the tape skews. Half a
/// percent of the swing is at most 9 microseconds between the sides at
/// `wow=25%`, where `tape(100%)` puts it, and 36 at `wow=1`. There a mono
/// sound's two sides differ by something 20 dB under it, and their sum is
/// 0.04 dB under either (noise falling from 2 kHz; white noise 14 and 0.19).
const STEREO: f32 = 0.005;
/// The emphasis: what is over `EMPHASIS_HZ` goes into the ceiling this many
/// times louder again (8 dB), and is brought back after it.
const EMPHASIS: f32 = 1.5;
const EMPHASIS_HZ: f32 = 4_000.0;
/// What makes the ceiling lopsided: the wave is rounded from a little off
/// its middle, so it grows even harmonics too.
const BIAS: f32 = 0.05;
/// The hiss is white with what is under `TILT_HZ` 10 dB down.
const TILT_HZ: f32 = 1_000.0;
const TILT: f32 = 0.7;
/// What brings that to a level of 1 at 44.1 kHz (measured: the test holds it).
const HISS_UNIT: f32 = 1.907;
/// Under this the signal is nothing (-120 dB), whatever the hiss is set to.
const NOTHING: f32 = 1.0e-6;
/// Inside an instrument the level the hiss stands under falls with the note,
/// in this many seconds, instead of staying for the next one.
const VOICE_SINK: f32 = 0.03;

fn warp(hz: f32) -> f32 {
    let w = core::f32::consts::PI * hz.min(0.45 * SAMPLE_RATE) / SAMPLE_RATE;
    math::sin(w) / math::cos(w)
}

/// How far a one-pole goes in a sample towards what it follows, for a time
/// in seconds.
fn per_sample(seconds: f32) -> f32 {
    1.0 - math::exp(-1.0 / (seconds * SAMPLE_RATE))
}

/// A two-pole filter, trapezoidal, its corner warped to the engine's rate.
#[derive(Clone, Copy, Default)]
struct Svf {
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    ic1: f32,
    ic2: f32,
}

impl Svf {
    fn set(&mut self, hz: f32, q: f32) {
        let g = warp(hz);
        self.k = 1.0 / q;
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    /// What is under the corner, and what is over it.
    #[inline(always)]
    fn run(&mut self, x: f32) -> (f32, f32) {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        // Both taken to zero together, and only together: one flushed
        // alone leaves the other with no way down but a slow leak (0.65 s
        // for a 50 Hz corner), a DC at 1e-19 for seconds after a sound.
        let (ic1, ic2) = (2.0 * v1 - self.ic1, 2.0 * v2 - self.ic2);
        (self.ic1, self.ic2) = if math::abs(ic1) + math::abs(ic2) < 1.0e-20 { (0.0, 0.0) } else { (ic1, ic2) };
        (v2, x - self.k * v1 - v2)
    }
}

pub struct Tape {
    set: Settings,
    seed: u32,
    // The ceiling.
    drive: f32,
    offset: f32,
    norm: f32,
    emphasis: f32,
    back: f32,
    shaped: [Shaped; 2],
    pre: [f32; 2],
    de: [f32; 2],
    // The transport: what was recorded, and the sound as it came in, on a
    // line of its own that the same read point plays.
    line: [[f32; LINE]; 2],
    dry: [[f32; LINE]; 2],
    de_dry: [f32; 2],
    pos: usize,
    read: [(usize, f32); 2],
    drift: [Drift; 2],
    from: [f32; 2],
    to: [f32; 2],
    tick: usize,
    /// The swings, in samples.
    wow: f32,
    flutter: f32,
    rest: (usize, f32),
    // The head.
    low: [Svf; 2],
    top: [Svf; 2],
    // The hiss.
    hiss: f32,
    shut: f32,
    rng: [Rng; 2],
    tilt: [f32; 2],
    tilt_g: f32,
    fast: f32,
    held: f32,
    gate: f32,
    rates: [f32; 5],
}

impl Tape {
    pub fn new(set: Settings, seed: u32) -> Self {
        let g = warp(EMPHASIS_HZ);
        let emphasis = g / (1.0 + g);
        let mut t = Self {
            set,
            seed,
            drive: 0.0,
            offset: math::tanh(BIAS),
            norm: 1.0,
            emphasis,
            back: 1.0 / (1.0 + EMPHASIS - EMPHASIS * emphasis),
            shaped: [Shaped::new(); 2],
            pre: [0.0; 2],
            de: [0.0; 2],
            line: [[0.0; LINE]; 2],
            dry: [[0.0; LINE]; 2],
            de_dry: [0.0; 2],
            pos: 0,
            read: [(MIN_MOD_DELAY, 0.0); 2],
            drift: [Drift::new(0), Drift::new(1)],
            from: [0.0; 2],
            to: [0.0; 2],
            tick: 0,
            wow: 0.0,
            flutter: 0.0,
            rest: (MIN_MOD_DELAY, 0.0),
            low: [Svf::default(); 2],
            top: [Svf::default(); 2],
            hiss: 0.0,
            shut: 0.0,
            rng: [Rng::new(1), Rng::new(1)],
            tilt: [0.0; 2],
            tilt_g: {
                let g = warp(TILT_HZ);
                g / (1.0 + g)
            },
            fast: 0.0,
            held: 0.0,
            gate: 0.0,
            // The signal's level falls back in 20 ms; the level the hiss
            // stands under rises in 30 ms and sinks in 3 s; the hiss opens
            // in 20 ms and shuts in 0.4 s.
            rates: [
                per_sample(0.02),
                per_sample(0.03),
                per_sample(3.0),
                1.0 / (0.02 * SAMPLE_RATE),
                1.0 / (0.4 * SAMPLE_RATE),
            ],
        };
        t.apply();
        t.seed_hiss(0);
        t
    }

    /// The settings onto the machine; nothing it holds of the sound moves.
    fn apply(&mut self) {
        let [drive, top, low, wow, flutter, hiss] = self.set.values;
        self.drive = if drive > 0.0 { drive.clamp(0.05, 10.0) } else { 0.0 };
        self.norm = if self.drive > 0.0 { 1.0 / (self.drive * (1.0 - self.offset * self.offset)) } else { 1.0 };
        let bump = core::f32::consts::FRAC_1_SQRT_2 + 0.6 * math::clamp(self.set.amount, 0.0, 1.0);
        for c in 0..2 {
            self.top[c].set(top.max(20.0), core::f32::consts::FRAC_1_SQRT_2);
            self.low[c].set(low.max(1.0), bump);
        }
        self.wow = math::clamp(wow, 0.0, 1.0) * WOW_SECONDS * SAMPLE_RATE;
        self.flutter = math::clamp(flutter, 0.0, 1.0) * FLUTTER_SECONDS * SAMPLE_RATE;
        let swing = (self.wow + 3.0 * self.flutter) * (1.0 + STEREO);
        self.rest = ((MIN_MOD_DELAY + swing as usize + 1).min(LINE / 2 - 2), 0.0);
        let ratio = if hiss > HISS_OFF_DB { math::pow(10.0, hiss.min(0.0) / 20.0) } else { 0.0 };
        self.hiss = ratio * HISS_UNIT * math::sqrt(SAMPLE_RATE / 44_100.0);
        self.shut = math::clamp(ratio, 1.0e-5, 0.1);
    }

    /// How many samples late what comes out is, at the most: where the read
    /// point rests, and the way up to four times the rate and down again.
    pub fn latency(&self) -> u32 {
        self.rest.0 as u32 + 8
    }

    fn seed_hiss(&mut self, hit: u32) {
        self.rng = [Rng::new(stir(self.seed, hit)), Rng::new(stir(self.seed ^ 0x7A9E_0001, hit))];
    }

    /// Which note of its instrument this is, inside a voice, told as the
    /// note starts: each gets a hiss of its own, so a chord's do not add up
    /// as one, and finds the transport at a place of its own in its turn, so
    /// the notes are not all bent along one curve. And the hiss of a voice
    /// goes down with its note: the voice ends with its envelope, and a hiss
    /// that stayed as a machine's does would be cut off there.
    pub fn strike(&mut self, hit: u32) {
        self.seed_hiss(hit);
        let mut turn = Rng::new(stir(self.seed ^ 0x51ED_0003, hit));
        for d in self.drift.iter_mut() {
            d.start_at(&mut turn);
        }
        self.rates[2] = per_sample(VOICE_SINK);
        // The read point starts where the transport is, not on its way there.
        self.tick = 0;
        self.to = self.swing();
    }

    /// As new, in place.
    pub fn renew(&mut self, set: Settings, seed: u32) {
        *self = Self::new(set, seed);
    }

    pub fn reset(&mut self) {
        self.renew(self.set, self.seed);
    }

    /// The de-emphasis: the exact way back from `x + EMPHASIS * (x - low)`.
    #[inline(always)]
    fn decode(state: &mut f32, y: f32, g: f32, back: f32) -> f32 {
        let s = *state;
        let w = (y + EMPHASIS * (1.0 - g) * s) * back;
        let low = s + g * (w - s);
        *state = math::flush(2.0 * low - s);
        w
    }

    /// Where each side reads the line this sample: whole samples back, and
    /// the fraction of one more.
    #[inline]
    fn reads(&mut self) -> [(usize, f32); 2] {
        if self.wow == 0.0 && self.flutter == 0.0 && self.to == [0.0; 2] && self.from == [0.0; 2] {
            return [self.rest; 2];
        }
        if self.tick == 0 {
            self.from = self.to;
            self.to = self.swing();
        }
        let k = self.tick as f32 / CONTROL as f32;
        self.tick = (self.tick + 1) % CONTROL;
        let mut out = [(0, 0.0); 2];
        for c in 0..2 {
            let at = self.rest.0 as f32 + self.from[c] + (self.to[c] - self.from[c]) * k;
            let whole = math::floor(at);
            out[c] = if whole < MIN_MOD_DELAY as f32 {
                (MIN_MOD_DELAY, 0.0)
            } else if whole >= (LINE - 3) as f32 {
                (LINE - 3, 0.0)
            } else {
                (whole as usize, at - whole)
            };
        }
        out
    }

    /// How far from its rest each side's read point is, in samples, one
    /// control step on.
    fn swing(&mut self) -> [f32; 2] {
        let (rate, on) = (SAMPLE_RATE / CONTROL as f32, self.flutter > 0.0);
        let (w0, f0) = self.drift[0].next(rate, on);
        let (w1, f1) = self.drift[1].next(rate, on);
        let both = w0 * self.wow + f0 * self.flutter;
        let apart = STEREO * (w1 * self.wow + f1 * self.flutter);
        [both + apart, both - apart]
    }

    /// The hiss of this sample, a side, under a signal at `level`.
    #[inline]
    fn hisses(&mut self, level: f32) -> [f32; 2] {
        if self.hiss <= 0.0 {
            return [0.0; 2];
        }
        let [fall, rise, sink, up, down] = self.rates;
        self.fast = if level > self.fast { level } else { math::flush(self.fast + fall * (level - self.fast)) };
        let k = if self.fast > self.held { rise } else { sink };
        self.held = math::flush(self.held + k * (self.fast - self.held));
        let open = self.fast > self.held * self.shut && self.fast > NOTHING;
        self.gate = math::clamp(self.gate + if open { up } else { -down }, 0.0, 1.0);
        if self.gate <= 0.0 {
            self.tilt = [0.0; 2];
            // Shut, and nothing coming in: the next sound finds a machine
            // that has heard nothing, not the level of what played before.
            // (A track that sleeps is not run, and the level would not sink
            // in its sleep: it woke to the hiss of its last loud note.)
            if self.fast <= NOTHING {
                self.held = 0.0;
            }
            return [0.0; 2];
        }
        let amp = self.hiss * self.held * self.gate * self.gate;
        let mut out = [0.0; 2];
        for c in 0..2 {
            let white = self.rng[c].next_bipolar();
            let s = self.tilt[c];
            let low = s + self.tilt_g * (white - s);
            self.tilt[c] = 2.0 * low - s;
            out[c] = (white - TILT * low) * amp;
        }
        out
    }

    /// The level the hiss goes by: the signal's, and never more than the
    /// ceiling lets through (`1 / drive`), so that the hiss is held as the
    /// signal is, whatever comes in.
    #[inline(always)]
    fn held_level(&self, level: f32) -> f32 {
        if self.drive > 0.0 {
            level.min(self.norm)
        } else {
            level
        }
    }

    #[inline(always)]
    fn side(&mut self, c: usize, x: f32, read: (usize, f32), hiss: f32) -> f32 {
        let s = self.pre[c];
        let low = s + self.emphasis * (x - s);
        self.pre[c] = math::flush(2.0 * low - s);
        let lifted = x + EMPHASIS * (x - low);
        let (drive, offset) = (self.drive, self.offset);
        let y = if drive > 0.0 {
            self.shaped[c].run(lifted, |v| math::tanh(v * drive + BIAS) - offset) * self.norm
        } else {
            self.shaped[c].run(lifted, |v| v)
        };
        let y = Self::decode(&mut self.de[c], y, self.emphasis, self.back);
        let dry = Self::decode(&mut self.de_dry[c], self.shaped[c].dry(), self.emphasis, self.back);
        // With nothing going in, the way down from four times the rate does
        // not come to rest by itself: it is left turning over the smallest
        // numbers there are. Taken to zero whole, both ways down together.
        let (y, dry) = if lifted == 0.0 && math::abs(y) + math::abs(dry) < 1.0e-20 {
            if y != 0.0 || dry != 0.0 {
                self.shaped[c].reset();
            }
            (0.0, 0.0)
        } else {
            (y, dry)
        };
        let played = Delay::read_cubic(&self.line[c], self.pos, read);
        self.line[c][self.pos] = y;
        // The sound as it came in goes onto a line of its own, every sample:
        // a blend that starts finds it there.
        self.dry[c][self.pos] = dry;
        let (_, over) = self.low[c].run(played);
        self.top[c].run(over + hiss).0
    }

    #[inline]
    fn step(&mut self, reads: [(usize, f32); 2]) {
        self.pos = (self.pos + 1) % LINE;
        self.read = reads;
    }

    /// One channel: the left of `process_stereo`.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let hiss = self.hisses(self.held_level(math::abs(x)));
        let reads = self.reads();
        let out = self.side(0, x, reads[0], hiss[0]);
        self.step(reads);
        out
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let hiss = self.hisses(self.held_level(math::abs(l).max(math::abs(r))));
        let reads = self.reads();
        let out = (self.side(0, l, reads[0], hiss[0]), self.side(1, r, reads[1], hiss[1]));
        self.step(reads);
        out
    }

    /// What `process_stereo` was last given, played by the transport as what
    /// it returned was: as late, and bent by the same wow and flutter. It is
    /// what a dry/wet blend takes for the dry, so the two never comb: a blend
    /// is the tape's colour (ceiling, head, hiss) against the clean sound,
    /// and the transport carries both.
    #[inline]
    pub fn dry_stereo(&mut self) -> (f32, f32) {
        let at = (self.pos + LINE - 1) % LINE;
        (Delay::read_cubic(&self.dry[0], at, self.read[0]), Delay::read_cubic(&self.dry[1], at, self.read[1]))
    }
}
