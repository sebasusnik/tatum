//! A hall: the reverb of the send bus (the top-level `reverb` line) and the
//! `hall()` node.
//!
//! It is built the way reverbs have been built since the nineties:
//!
//! - **A diffuser** in front: four steps of eight short delays, each step
//!   mixed by a Hadamard matrix, so one click becomes 8, 64, 512, 4096
//!   echoes inside 70 ms. There is no feedback in it, so it has no notes of
//!   its own: every step is delays and an orthogonal mix, flat at every
//!   frequency. The first echoes leave it under 2 ms after the sound.
//! - **A tank** behind it: eight delay lines of 46 to 144 ms fed back into
//!   each other through another Hadamard mix (a feedback delay network).
//!   Every line loses, on each pass, exactly what its length owes to the
//!   decay time asked for, so the tail falls 60 dB in that time whatever the
//!   line, and through two shelves of its own the lows and the highs fall
//!   faster by the ratios `low` and `damp` ask for.
//! - **Movement**: four of the lines breathe in length, slowly and each at
//!   its own rate, so the tank's resonances never stay on a note.
//!   They are read between samples by a cubic, which costs the highs far
//!   less on every pass than a straight line would.
//! - **Two outputs that share nothing**: each side reads every line at two
//!   places of its own along it, sixteen a side and no place read by both,
//!   plus half of the diffuser's channels for the first milliseconds.
//!
//! Nothing in it can grow: the mix is orthogonal and every line's loss is at
//! most 1 at every frequency. The high shelf is a blend of the signal and a
//! one-pole lowpass of it with weights that add up to one; the low shelf is
//! the signal less a share `c` (0 to under 1) of a one-pole lowpass of it,
//! `x - c*LP(x)`, which is not such a blend but is also at most 1 everywhere
//! (for a pole `1 - a`: `|num|^2 - |den|^2 <= c*a*a*(c - 2) < 0`). Frozen, the
//! lines lose nothing and stop moving, and the tail stands.
//!
//! Three things are asked for by name and change nothing unless they are:
//! `attack` (the tail builds up over a time), `air` (the highs outlast the
//! middle: `high` over 1 in the blend above is `h * (x - c * LP(x))` with
//! `c = 1 - 1/h`, the low shelf's form, and `mid * h` is the highs' own loss,
//! under 1) and `grain` (an early digital box). See their constants.
//!
//! Lengths are written in samples at 44.1 kHz and scaled by `at_rate`;
//! losses and shelves are computed from the lengths the lines really have,
//! so the decay time is the same at every rate.

extern crate alloc;
use crate::math;
use crate::SAMPLE_RATE;
use alloc::vec;
use alloc::vec::Vec;

/// Channels of the diffuser and lines of the tank.
const N: usize = 8;
const STEPS: usize = 4;

/// The diffuser's delays, a row a step, in samples at 44.1 kHz. Each row
/// covers its span (6, 11, 19 and 31 ms) evenly, one delay in each eighth of
/// it, so the echoes of a step fill the time between those of the step
/// before.
const DIFFUSER: [[usize; N]; STEPS] = [
    [13, 47, 83, 113, 151, 179, 223, 251],
    [29, 97, 139, 211, 263, 331, 389, 461],
    [61, 173, 251, 367, 463, 577, 683, 797],
    [101, 277, 433, 599, 757, 941, 1109, 1301],
];

/// Which channels leave each step upside down, so the all-alike first row of
/// the mix is not always fed the same way.
const FLIPS: [[f32; N]; STEPS] = [
    [1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0],
    [-1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0],
    [1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0],
];

/// The tank's lines, in samples at 44.1 kHz: 46 to 144 ms, 733 ms together.
const TANK: [usize; N] = [2053, 2551, 3067, 3613, 4217, 4877, 5591, 6353];

/// The lines that breathe (two of each side's four) and how fast, in Hz.
const MOVING: [usize; 4] = [1, 2, 5, 6];
const MOVE_HZ: [f32; 4] = [0.37, 0.53, 0.71, 0.89];
/// How far a line's length moves either way at `mod` 1, in samples at
/// 44.1 kHz (0.8 ms).
const MOVE_REACH: usize = 35;

/// Each side reads every line at two places along it, sixteen places a
/// side spread evenly from the line's start to its end and no two alike:
/// the sound that has just left the diffuser is heard through them as a
/// tail that has already begun, and what the lines give back arrives under
/// it. A place is this many sixteenths (and a bit) of the line's length
/// back from where it is written.
const fn tap_place(side: usize, line: usize, which: usize) -> f32 {
    let slot = (3 * line + 8 * which + 5 * side) % 16;
    (slot as f32 + 0.25 + 0.5 * side as f32) / 16.5
}
/// The signs the places are summed with.
const TAP_SIGNS: [[f32; 2 * N]; 2] = [
    [1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0],
    [1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0],
];
/// The signs the diffuser's second and third steps are summed with for the
/// first few milliseconds: even channels left, odd ones right.
const OUT_SIGNS: [f32; N] = [1.0, 1.0, 1.0, 1.0, 1.0, -1.0, -1.0, 1.0];

/// Where the two shelves turn.
const LOW_HZ: f32 = 200.0;
const HIGH_HZ: f32 = 3000.0;

/// The diffuser's second and third steps (64 echoes inside 17 ms, 512
/// inside 36) straight to the output: the first milliseconds of the sound,
/// before the lines' places have any of it.
const EARLY: [f32; 2] = [0.5, 0.7];
/// Output level. Set to that of the comb reverb the send had before this
/// one at the same `size`, so the songs written for it kept their mix.
const LEVEL: f32 = 0.39;

/// Setting glides are computed this often (0.7 ms).
const TICK: u32 = crate::every(32);
/// And reach their target with this time constant, in seconds.
const GLIDE: f32 = 0.05;

pub const DEFAULT_LOW: f32 = 0.0;
pub const DEFAULT_MOD: f32 = 0.3;

/// `attack`: the sound reaches the diffuser as eight copies of itself spread
/// over the time asked for, each stronger than the one before (their powers
/// are as 1, 2 .. 8 and add up to one), so what the tank holds, and with it
/// the tail, builds up over that time instead of standing whole from the
/// first milliseconds. The copies sit unevenly and not alike on the two
/// sides, so they make no note of their own; the diffuser's 70 ms fill the
/// gaps between them. Where each sits, as a share of the time, per side:
const BUILD_AT: [[f32; N - 1]; 2] =
    [[0.13, 0.29, 0.41, 0.57, 0.71, 0.86, 1.0], [0.16, 0.26, 0.45, 0.54, 0.74, 0.83, 1.0]];
/// And their signs; the first, the sound itself, is the weakest.
const BUILD_SIGNS: [f32; N] = [1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0];
/// The longest `attack`, in milliseconds, and its line in samples at 44.1 kHz.
pub const MAX_ATTACK: f32 = 300.0;
const BUILD_LINE: usize = 13231;

/// `air` 1: at `AIR_HZ` the sound lasts `AIR_RATIO` times the middle's time,
/// at whatever rate the engine runs. The shelf is one pole at 3 kHz and
/// rises slowly, so above that place the sound lasts longer still (2.3
/// times at the very top at 44.1 kHz), and never more than `AIR_MOST` times.
const AIR_HZ: f32 = 6000.0;
const AIR_RATIO: f32 = 1.5;
const AIR_MOST: f32 = 3.0;

/// `grain`: the reverb as a box of the early nineties made it.
/// Its output stops at this many Hz, from a little grain to all of it (four
/// poles, and never above 0.45 of the rate the engine runs at).
const GRAIN_TOP: [f32; 2] = [14_000.0, 9_000.0];
/// What goes round the tank keeps, at `grain` 1, this many bits of each
/// number whatever its size (as the gain-ranging converters of those boxes
/// did) and loses the rest towards zero: an error in proportion to the
/// sound, so its noise rides the tail and falls with it. Below 1 the cut is
/// taken in part, as the square of `grain`. A cut towards zero can only take
/// energy away, so the tank still cannot grow.
const GRAIN_KEPT: u32 = 7;
/// And under this (-120 dB) a number is nothing: the tail ends in zeros.
const GRAIN_FLOOR: f32 = 1e-6;

/// Seconds for the tail to fall 60 dB at `size`: 0.6 s at 0, 0.9 at 0.3,
/// 1.8 at 0.65, 4.4 at 0.88, 14.5 at 1. The law is that of the comb reverb
/// the send had before this one (a feedback of `0.7 + 0.285 size` around
/// 31.7 ms), so the songs written for it kept their decay time.
pub fn decay_seconds(size: f32) -> f32 {
    let size = math::clamp(size, 0.0, 1.0);
    -0.0951 / math::log10(0.7 + 0.285 * size)
}

/// How long the highs last against the middle at `damp`: 0.9 at 0, 0.24 at
/// 0.6, 0.1 at 1.
fn high_ratio(damp: f32) -> f32 {
    0.9 * math::pow(0.1 / 0.9, math::clamp(damp, 0.0, 1.0))
}

/// How long the lows last against the middle at `low`: 1 at 0, 0.25 at 1.
fn low_ratio(low: f32) -> f32 {
    1.0 - 0.75 * math::clamp(low, 0.0, 1.0)
}

struct Line {
    buf: Vec<f32>,
    pos: usize,
}

impl Line {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)], pos: 0 }
    }

    /// What was written `delay` writes ago, 1 to the line's length.
    #[inline(always)]
    fn read(&self, delay: usize) -> f32 {
        let len = self.buf.len();
        let mut i = self.pos + len - delay;
        if i >= len {
            i -= len;
        }
        self.buf[i]
    }

    #[inline(always)]
    fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pos = 0;
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }
}

/// The `f32` just under 1 / sqrt(8) (the nearest one is above it).
const HADAMARD_SCALE: f32 = 0.353_553_38;

/// The 8 by 8 Hadamard mix, orthogonal and scaled by the `f32` just under
/// 1 / sqrt(8): what goes in comes out with the same energy to 4 parts in
/// 10^8 and never with more, spread evenly over every channel. (The `f32`
/// nearest to 1 / sqrt(8) is above it, and the mix then gained a hair on
/// every pass.)
#[inline(always)]
fn hadamard(v: &mut [f32; N]) {
    let mut h = 1;
    while h < N {
        let mut i = 0;
        while i < N {
            for j in i..i + h {
                let (a, b) = (v[j], v[j + h]);
                v[j] = a + b;
                v[j + h] = a - b;
            }
            i += 2 * h;
        }
        h *= 2;
    }
    for x in v.iter_mut() {
        *x *= HADAMARD_SCALE;
    }
}

/// A pre-delay line: up to 100 ms.
///
/// Moved under a sound it crosses from one place of the line to the other
/// so that every sample that went in comes out once: with a weight of one,
/// shared between the two places for the 30 ms of sound the crossing falls
/// on. A longer delay lets the old place fade and brings the new one in
/// only when the sound the old one was on reaches it, so the gap the new
/// delay asks for opens and nothing is heard twice. A shorter one brings
/// the new place in at once and holds the old one until it has given what
/// the new one is already past, so nothing is lost.
struct Wait {
    line: Line,
    delay: usize,
    /// The delay it is leaving, the samples since it began to, and how many
    /// each place waits before its fade starts. `crossing` is 0 at rest.
    from: usize,
    crossing: u32,
    since: u32,
    old_holds: u32,
    new_holds: u32,
    /// A delay asked for while another crossing was on its way: taken when
    /// that one ends.
    next: Option<usize>,
}

/// How long the fade of a moved pre-delay takes, in seconds.
const WAIT_CROSS: f32 = 0.03;

impl Wait {
    fn new() -> Self {
        Self {
            line: Line::new(crate::at_rate(4411)),
            delay: 0,
            from: 0,
            crossing: 0,
            since: 0,
            old_holds: 0,
            new_holds: 0,
            next: None,
        }
    }

    #[inline(always)]
    fn at(&self, delay: usize, x: f32) -> f32 {
        if delay == 0 {
            x
        } else {
            self.line.read(delay)
        }
    }

    /// Ask for `samples` of delay: at once before any sound (`fresh`),
    /// crossing under one.
    fn set(&mut self, samples: usize, fresh: bool) {
        if fresh {
            self.delay = samples;
            self.crossing = 0;
            self.next = None;
        } else if self.crossing > 0 {
            self.next = Some(samples);
        } else if samples != self.delay {
            let fade = ((WAIT_CROSS * SAMPLE_RATE) as u32).max(1);
            let gap = samples.abs_diff(self.delay) as u32;
            (self.old_holds, self.new_holds) = if samples > self.delay { (0, gap) } else { (gap, 0) };
            self.from = self.delay;
            self.delay = samples;
            self.since = 0;
            self.crossing = fade;
        }
    }

    #[inline(always)]
    fn process(&mut self, x: f32) -> f32 {
        let out = if self.crossing == 0 {
            self.at(self.delay, x)
        } else {
            let fade = self.crossing as f32;
            let risen = |held: u32| (self.since.saturating_sub(held) as f32 / fade).min(1.0);
            let (new, old) = (risen(self.new_holds), 1.0 - risen(self.old_holds));
            let out = self.at(self.delay, x) * new + self.at(self.from, x) * old;
            self.since += 1;
            if self.since >= self.old_holds.max(self.new_holds) + self.crossing {
                self.crossing = 0;
                if let Some(next) = self.next.take() {
                    self.set(next, false);
                }
            }
            out
        };
        // Written whatever the delay, so a pre-delay asked for later finds
        // the sound that came before it.
        self.line.write(x);
        out
    }

    fn reset(&mut self) {
        self.line.reset();
        self.crossing = 0;
        self.next = None;
    }
}

/// What a tank line loses on a pass.
#[derive(Clone, Copy)]
struct Loss {
    /// Gain of the middle of the spectrum.
    mid: f32,
    /// Gain of the highs against the middle: over 1 when `air` makes them
    /// outlast it, and then `mid * high`, the highs' own gain, is under 1.
    high: f32,
    /// Gain of the lows against the middle, less one.
    low_less_one: f32,
}

impl Loss {
    /// A line that gives back all it was given.
    const NONE: Loss = Loss { mid: 1.0, high: 1.0, low_less_one: 0.0 };
}

pub struct Hall {
    wait: [Wait; 2],
    diffuser: [[Line; N]; STEPS],
    diffuser_len: [[usize; N]; STEPS],
    tank: [Line; N],
    tank_len: [usize; N],
    taps: [[usize; 2 * N]; 2],
    loss: [Loss; N],
    /// Where the losses are going, and their step a sample on the way: a
    /// loss is a gain on what goes round, and a gain that jumps is heard.
    goal: [Loss; N],
    step: [Loss; N],
    ramping: bool,
    /// Something other than a gliding setting changed the goal (freeze).
    dirty: bool,
    /// One-pole lowpass states of the two shelves of each line.
    high_lp: [f32; N],
    low_lp: [f32; N],
    high_a: f32,
    low_a: f32,
    /// The high shelf's lowpass at `AIR_HZ`: one less its real part, and
    /// its imaginary part.
    air_lp: [f32; 2],

    /// Where each moving line is off its length, in samples, and its step a
    /// sample until the next tick.
    moved: [f32; 4],
    moving: [f32; 4],
    phase: [f32; 4],

    /// `attack`: the line the copies are read from (empty until an attack
    /// is asked for: 103 KB at 44.1 kHz), where each copy sits, and their
    /// gains. `build_span` is the attack in samples, 0 without one.
    build: [Line; 2],
    build_at: [[usize; N - 1]; 2],
    build_gain: [f32; N],
    build_span: usize,

    /// `grain`, from the setting as it is now. How much of the cut to
    /// `GRAIN_KEPT` bits is taken; how much of the tank's feed is the
    /// diffuser's and how much the sound as it came (one echo, not 4096);
    /// how loud the four places a side that stay are heard, and the rest;
    /// and the two stages of the output's lowpass (b0, a1, a2) with their
    /// states, a pair a side.
    grainy: bool,
    cut: f32,
    feed: [f32; 2],
    heard: [f32; 2],
    top: [[f32; 3]; 2],
    top_z: [[f32; 4]; 2],

    /// The settings as asked for and as they are now, gliding: size, damp,
    /// low, mod, air, grain.
    asked: [f32; 6],
    now: [f32; 6],
    glide: f32,
    until_tick: u32,
    /// Nothing has been processed since it was made or reset: a setting
    /// lands at once instead of gliding.
    fresh: bool,
    frozen: bool,
}

const SIZE: usize = 0;
const DAMP: usize = 1;
const LOW: usize = 2;
const MOD: usize = 3;
const AIR: usize = 4;
const GRAIN: usize = 5;

impl Hall {
    pub fn new() -> Self {
        let diffuser_len: [[usize; N]; STEPS] =
            core::array::from_fn(|s| core::array::from_fn(|i| crate::at_rate(DIFFUSER[s][i])));
        let tank_len: [usize; N] = core::array::from_fn(|i| crate::at_rate(TANK[i]));
        let reach = crate::at_rate(MOVE_REACH);
        let one_pole = |hz: f32| 1.0 - math::exp(-math::TWO_PI * hz / SAMPLE_RATE);
        let mut hall = Self {
            wait: [Wait::new(), Wait::new()],
            diffuser: core::array::from_fn(|s| core::array::from_fn(|i| Line::new(diffuser_len[s][i]))),
            diffuser_len,
            // Room for the furthest a moving line reaches and the two
            // samples after it the interpolation reads.
            tank: core::array::from_fn(|i| Line::new(tank_len[i] + reach + 3)),
            tank_len,
            taps: core::array::from_fn(|side| {
                core::array::from_fn(|k| {
                    let at = (tap_place(side, k / 2, k % 2) * tank_len[k / 2] as f32) as usize;
                    at.clamp(1, tank_len[k / 2])
                })
            }),
            loss: [Loss::NONE; N],
            goal: [Loss::NONE; N],
            step: [Loss::NONE; N],
            ramping: false,
            dirty: false,
            high_lp: [0.0; N],
            low_lp: [0.0; N],
            high_a: one_pole(HIGH_HZ),
            low_a: one_pole(LOW_HZ),
            air_lp: {
                // `a / (1 - (1 - a) z^-1)` at `w`.
                let (a, w) = (one_pole(HIGH_HZ), math::TWO_PI * AIR_HZ / SAMPLE_RATE);
                let (re, im) = (1.0 - (1.0 - a) * math::cos(w), (1.0 - a) * math::sin(w));
                [1.0 - a * re / (re * re + im * im), -a * im / (re * re + im * im)]
            },
            moved: [0.0; 4],
            moving: [0.0; 4],
            phase: [0.0, 0.25, 0.5, 0.75],
            build: [Line { buf: Vec::new(), pos: 0 }, Line { buf: Vec::new(), pos: 0 }],
            build_at: [[1; N - 1]; 2],
            build_gain: core::array::from_fn(|k| BUILD_SIGNS[k] * math::sqrt((k + 1) as f32 / 36.0)),
            build_span: 0,
            grainy: false,
            cut: 0.0,
            feed: [1.0, 0.0],
            heard: [1.0; 2],
            top: [[1.0, 0.0, 0.0]; 2],
            top_z: [[0.0; 4]; 2],
            asked: [0.3, 0.6, DEFAULT_LOW, DEFAULT_MOD, 0.0, 0.0],
            now: [0.3, 0.6, DEFAULT_LOW, DEFAULT_MOD, 0.0, 0.0],
            glide: 1.0 - math::exp(-(TICK as f32) / (GLIDE * SAMPLE_RATE)),
            until_tick: 0,
            fresh: true,
            frozen: false,
        };
        hall.settle();
        hall
    }

    fn ask(&mut self, which: usize, value: f32) {
        self.asked[which] = math::clamp(value, 0.0, 1.0);
        if self.fresh {
            self.now[which] = self.asked[which];
            self.settle();
        }
    }

    /// Decay time: see [`decay_seconds`].
    pub fn set_room_size(&mut self, size: f32) {
        self.ask(SIZE, size);
    }

    /// How much sooner the highs die than the middle.
    pub fn set_damping(&mut self, damp: f32) {
        self.ask(DAMP, damp);
    }

    /// How much sooner the lows die than the middle.
    pub fn set_low(&mut self, low: f32) {
        self.ask(LOW, low);
    }

    /// How far the lines breathe.
    pub fn set_mod(&mut self, depth: f32) {
        self.ask(MOD, depth);
    }

    /// How much longer the highs last: at 1, 1.5 times the middle's time at
    /// 6 kHz whatever `damp` says.
    pub fn set_air(&mut self, air: f32) {
        self.ask(AIR, air);
    }

    /// How much of an early digital box it is: a top that stops at 14 to
    /// 9 kHz, few bits round the tank, a tank fed with few echoes, and
    /// lines that breathe further, faster and are read by a straight line.
    pub fn set_grain(&mut self, grain: f32) {
        self.ask(GRAIN, grain);
    }

    /// Milliseconds over which the tail builds up, up to 300; 0 is none.
    /// The first attack asked of a hall makes its line (the only memory
    /// this takes), so it is asked for where the hall is made, not while it
    /// plays; moved under a sound, the copies jump to their new places.
    pub fn set_attack(&mut self, ms: f32) {
        let span =
            ((math::clamp(ms, 0.0, MAX_ATTACK) * (SAMPLE_RATE / 1000.0)) as usize).min(crate::at_rate(BUILD_LINE) - 1);
        if span > 0 && self.build[0].buf.is_empty() {
            self.build = [Line::new(crate::at_rate(BUILD_LINE)), Line::new(crate::at_rate(BUILD_LINE))];
        }
        self.build_span = span;
        self.build_at =
            core::array::from_fn(|side| core::array::from_fn(|k| ((BUILD_AT[side][k] * span as f32) as usize).max(1)));
    }

    /// Silence before the reverb, in milliseconds, up to 100. Given before
    /// any sound it lands at once; under a sound it crosses (see `Wait`).
    pub fn set_pre_delay(&mut self, ms: f32) {
        let longest = self.wait[0].line.buf.len();
        self.set_wait(((ms.max(0.0) * (SAMPLE_RATE / 1000.0)) as usize).min(longest));
    }

    fn set_wait(&mut self, samples: usize) {
        let fresh = self.fresh;
        for w in &mut self.wait {
            w.set(samples, fresh);
        }
    }

    /// Take the settings of `wanted` and keep the sound: what a song's
    /// reverb does when its `reverb` line is edited while it plays. Size,
    /// damp, low, mod, air and grain glide to the new line's, the pre-delay
    /// crosses, and the tail goes on. An attack this one never had comes
    /// with the line `wanted` made for it, so nothing is allocated here.
    pub fn adopt(&mut self, wanted: &mut Hall) {
        for (which, &value) in wanted.asked.iter().enumerate() {
            self.ask(which, value);
        }
        self.set_wait(wanted.wait[0].delay);
        if self.build[0].buf.is_empty() {
            core::mem::swap(&mut self.build, &mut wanted.build);
        }
        self.build_span = wanted.build_span;
        self.build_at = wanted.build_at;
    }

    /// Hold the tail: the lines lose nothing, stop moving and take no new
    /// sound.
    pub fn set_freeze(&mut self, frozen: bool) {
        if self.frozen != frozen {
            self.frozen = frozen;
            if self.fresh {
                self.settle();
            } else {
                self.dirty = true;
            }
        }
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    /// Every line's loss a pass, from the settings as they are now.
    fn losses(&self) -> [Loss; N] {
        if self.frozen {
            return [Loss::NONE; N];
        }
        let seconds = decay_seconds(self.now[SIZE]);
        let (high, low) = (high_ratio(self.now[DAMP]), low_ratio(self.now[LOW]));
        let (air, [re, im]) = (self.now[AIR], self.air_lp);
        core::array::from_fn(|i| {
            // 60 dB in `seconds` is e^-6.9078 over that time.
            let passes = -6.907_755 * self.tank_len[i] as f32 / SAMPLE_RATE / seconds;
            let mut high = math::exp(passes * (1.0 / high - 1.0));
            if air > 0.0 {
                // The shelf gain `1 + u` whose blend, `1 + u (1 - LP)`, is at
                // `AIR_HZ` what the ratio asks: `|1 + u (re - j im)| = want`,
                // a quadratic in `u`. Then towards it by `air`: between two
                // gains that cannot grow, neither can one in between.
                let want = math::exp(passes * (1.0 / AIR_RATIO - 1.0));
                let d = re * re + im * im;
                let u = (math::sqrt(re * re + d * (want * want - 1.0)) - re) / d;
                let aired = (1.0 + u).min(math::exp(passes * (1.0 / AIR_MOST - 1.0)));
                high += (aired - high) * air;
            }
            Loss { mid: math::exp(passes), high, low_less_one: math::exp(passes * (1.0 / low - 1.0)) - 1.0 }
        })
    }

    /// The losses where the settings put them, at once.
    fn settle(&mut self) {
        self.goal = self.losses();
        self.loss = self.goal;
        self.ramping = false;
        self.dirty = false;
        self.grain();
    }

    /// What `grain` as it is now asks of the tank's feed, its steps and the
    /// output's top.
    fn grain(&mut self) {
        let grain = self.now[GRAIN];
        self.grainy = grain > 0.0;
        if !self.grainy {
            return;
        }
        self.cut = grain * grain;
        // Two feeds that share no echo: their powers add, to one.
        let turn = grain * 0.25 * math::TWO_PI;
        self.feed = [math::cos(turn), math::sin(turn)];
        // Of the sixteen places a side, four at `kept` and twelve at `rest`:
        // 4 kept^2 + 12 rest^2 = 16, and `rest` is nothing at `grain` 1.
        let rest = (1.0 - grain) * (1.0 - grain);
        let kept = 4.0 / math::sqrt(4.0 + 12.0 * rest * rest);
        self.heard = [kept, kept * rest];
        let hz = (GRAIN_TOP[0] * math::pow(GRAIN_TOP[1] / GRAIN_TOP[0], grain)).min(0.45 * SAMPLE_RATE);
        let w = math::TWO_PI * hz / SAMPLE_RATE;
        let (sin, cos) = (math::sin(w), math::cos(w));
        // A fourth-order Butterworth lowpass: two stages, of Q 0.541 and 1.307.
        for (stage, q) in [0.541_196_1, 1.306_563].into_iter().enumerate() {
            let alpha = sin / (2.0 * q);
            let a0 = 1.0 + alpha;
            self.top[stage] = [(1.0 - cos) * 0.5 / a0, -2.0 * cos / a0, (1.0 - alpha) / a0];
        }
    }

    /// The output through the two stages of `grain`'s lowpass.
    #[inline(always)]
    fn under_the_top(&mut self, side: usize, mut x: f32) -> f32 {
        for stage in 0..2 {
            let [b0, a1, a2] = self.top[stage];
            let z = &mut self.top_z[side];
            let y = b0 * x + z[2 * stage];
            let (first, second) = (2.0 * b0 * x - a1 * y + z[2 * stage + 1], b0 * x - a2 * y);
            // Emptied together or not at all: with the second alone gone
            // the first is `-a1 y`, which grows when `a1` is over 1 (a top
            // near half the rate), and the stage would hum at 1e-20 for ever.
            let live = math::abs(first) + math::abs(second) >= 1e-20;
            (z[2 * stage], z[2 * stage + 1]) = if live { (first, second) } else { (0.0, 0.0) };
            x = y;
        }
        x
    }

    /// `attack`: the sound and its seven later copies.
    #[inline(always)]
    fn built_up(&mut self, side: usize, x: f32) -> f32 {
        let line = &mut self.build[side];
        let mut sum = self.build_gain[0] * x;
        for k in 1..N {
            sum += self.build_gain[k] * line.read(self.build_at[side][k - 1]);
        }
        line.write(x);
        sum
    }

    /// Once a tick: the settings glide towards what was asked, and the
    /// moving lines get their next stretch.
    fn tick(&mut self) {
        let mut changed = false;
        for k in 0..self.asked.len() {
            let to = if k == MOD && self.frozen { 0.0 } else { self.asked[k] };
            let gap = to - self.now[k];
            if gap != 0.0 {
                self.now[k] = if math::abs(gap) < 1e-4 { to } else { self.now[k] + gap * self.glide };
                changed |= k != MOD;
            }
        }
        if changed || self.dirty {
            // A tick's worth of straight line to the new losses. Between two
            // sets of losses that cannot grow, neither can any mix of them.
            self.goal = self.losses();
            let per = 1.0 / TICK as f32;
            for i in 0..N {
                let (at, to) = (self.loss[i], self.goal[i]);
                self.step[i] = Loss {
                    mid: (to.mid - at.mid) * per,
                    high: (to.high - at.high) * per,
                    low_less_one: (to.low_less_one - at.low_less_one) * per,
                };
            }
            self.ramping = true;
            self.dirty = false;
            self.grain();
        } else if self.ramping {
            self.loss = self.goal;
            self.ramping = false;
        }
        // `grain` moves the lines up to three times as far (never past the
        // reach they have room for) and up to twice as fast.
        let grain = self.now[GRAIN];
        let reach = (self.now[MOD] * (1.0 + 2.0 * grain)).min(1.0) * crate::at_rate(MOVE_REACH) as f32;
        for k in 0..4 {
            self.phase[k] += MOVE_HZ[k] * (1.0 + grain) * TICK as f32 / SAMPLE_RATE;
            if self.phase[k] >= 1.0 {
                self.phase[k] -= 1.0;
            }
            let to = reach * math::sin(self.phase[k] * math::TWO_PI);
            self.moving[k] = (to - self.moved[k]) / TICK as f32;
        }
    }

    /// One sample in, the wet sound out: left and right.
    pub fn process(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        self.fresh = false;
        if self.until_tick == 0 {
            self.until_tick = TICK;
            self.tick();
        }
        self.until_tick -= 1;

        let (in_l, in_r) = if self.frozen { (0.0, 0.0) } else { (in_l, in_r) };
        let (mut l, mut r) = (self.wait[0].process(in_l) * 0.5, self.wait[1].process(in_r) * 0.5);
        if self.build_span > 0 {
            (l, r) = (self.built_up(0, l), self.built_up(1, r));
        } else if !self.build[0].buf.is_empty() {
            // An attack taken away may be asked for again: it then finds
            // the sound that came before it, not what it last held.
            self.build[0].write(l);
            self.build[1].write(r);
        }
        // With `grain`, and not while frozen (a tail cut on every pass
        // would not stand).
        let grainy = self.grainy && !self.frozen;

        // The diffuser: left into the even channels, right into the odd.
        let mut v = [l, r, l, r, l, r, l, r];
        // What `grain` feeds the tank beside the diffuser's sound: the sound
        // itself, one echo a line where the diffuser gives 4096.
        let sparse: [f32; N] = core::array::from_fn(|i| v[i] * FLIPS[0][i]);
        let mut early = (0.0, 0.0);
        for s in 0..STEPS {
            for i in 0..N {
                let line = &mut self.diffuser[s][i];
                let out = line.read(self.diffuser_len[s][i]);
                line.write(v[i]);
                v[i] = out * FLIPS[s][i];
            }
            hadamard(&mut v);
            if s == 1 || s == 2 {
                let level = if s == 1 { EARLY[0] } else { EARLY[1] };
                early.0 +=
                    level * (v[0] * OUT_SIGNS[0] + v[2] * OUT_SIGNS[2] + v[4] * OUT_SIGNS[4] + v[6] * OUT_SIGNS[6]);
                early.1 +=
                    level * (v[1] * OUT_SIGNS[1] + v[3] * OUT_SIGNS[3] + v[5] * OUT_SIGNS[5] + v[7] * OUT_SIGNS[7]);
            }
        }

        // The tank: what each line gives back, less what it loses.
        let mut y: [f32; N] = core::array::from_fn(|i| self.tank[i].read(self.tank_len[i]));
        for k in 0..4 {
            let i = MOVING[k];
            self.moved[k] += self.moving[k];
            // The line's length is the middle of its travel; `moved` is
            // within the reach either side of it.
            let at = self.tank_len[i] as f32 + self.moved[k];
            let whole = at as usize;
            let t = at - whole as f32;
            // Between samples by a cubic through the four around the place
            // (Catmull-Rom). A straight line between two would do, and
            // would take 0.8 dB off 6 kHz on a bad pass (3.6 dB at
            // 22050 Hz): a loss the tail pays on every pass, at every rate
            // differently, on top of what `damp` asks for.
            let line = &self.tank[i];
            let (a, b, c, d) = (line.read(whole - 1), line.read(whole), line.read(whole + 1), line.read(whole + 2));
            // `grain` reads by the straight line, and pays that loss as
            // the boxes it stands for did: the highs waver as the line moves.
            y[i] = if grainy {
                b + t * (c - b)
            } else {
                b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
            };
        }
        if self.ramping {
            for i in 0..N {
                self.loss[i].mid += self.step[i].mid;
                self.loss[i].high += self.step[i].high;
                self.loss[i].low_less_one += self.step[i].low_less_one;
            }
        }
        for i in 0..N {
            let loss = self.loss[i];
            let x = y[i];
            self.high_lp[i] = math::flush(self.high_lp[i] + self.high_a * (x - self.high_lp[i]));
            let x = loss.high * x + (1.0 - loss.high) * self.high_lp[i];
            self.low_lp[i] = math::flush(self.low_lp[i] + self.low_a * (x - self.low_lp[i]));
            y[i] = (x + loss.low_less_one * self.low_lp[i]) * loss.mid;
        }

        // Back into the lines through the mix, with the diffuser's sound.
        hadamard(&mut y);
        if grainy {
            let (cut, [dense, few]) = (self.cut, self.feed);
            for i in 0..N {
                let x = y[i] + dense * v[i] + few * sparse[i];
                // The number with the low bits of its mantissa cleared: the
                // same sign, no larger.
                let kept = f32::from_bits(x.to_bits() & !((1 << (23 - GRAIN_KEPT)) - 1));
                let x = x + cut * (kept - x);
                self.tank[i].write(if math::abs(x) < GRAIN_FLOOR { 0.0 } else { x });
            }
        } else {
            for i in 0..N {
                y[i] = math::flush(y[i] + v[i]);
                self.tank[i].write(y[i]);
            }
        }

        // Out: each side reads every line, at its own place along it.
        let (mut l, mut r) = (0.0, 0.0);
        if self.grainy {
            // `grain` hears the tank through fewer places: four a side keep
            // their say, the other twelve lose theirs, at the same power.
            for k in 0..2 * N {
                let heard = self.heard[usize::from(k % 4 != 0)];
                l += self.tank[k / 2].read(self.taps[0][k]) * TAP_SIGNS[0][k] * heard;
                r += self.tank[k / 2].read(self.taps[1][k]) * TAP_SIGNS[1][k] * heard;
            }
            let (l, r) = ((l + early.0) * LEVEL, (r + early.1) * LEVEL);
            return (self.under_the_top(0, l), self.under_the_top(1, r));
        }
        for k in 0..2 * N {
            l += self.tank[k / 2].read(self.taps[0][k]) * TAP_SIGNS[0][k];
            r += self.tank[k / 2].read(self.taps[1][k]) * TAP_SIGNS[1][k];
        }
        ((l + early.0) * LEVEL, (r + early.1) * LEVEL)
    }

    /// Empty and as new, the settings kept.
    pub fn reset(&mut self) {
        for w in &mut self.wait {
            w.reset();
        }
        for step in &mut self.diffuser {
            for line in step {
                line.reset();
            }
        }
        for line in self.tank.iter_mut().chain(&mut self.build) {
            line.reset();
        }
        self.top_z = [[0.0; 4]; 2];
        self.high_lp = [0.0; N];
        self.low_lp = [0.0; N];
        self.moved = [0.0; 4];
        self.moving = [0.0; 4];
        self.phase = [0.0, 0.25, 0.5, 0.75];
        self.until_tick = 0;
        self.now = self.asked;
        self.fresh = true;
        self.settle();
    }
}

impl Default for Hall {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No line gives back more than it was given, at any frequency, at any
    /// setting: the gain of a line's pass (its two shelves and its loss) is
    /// worked out from the numbers the hall runs on, every 1/400 of the band,
    /// for every corner of size, damp, low and air. With the mix orthogonal
    /// that is a loop that cannot grow. The most any line gives back is at
    /// the top with size 1 and air 1: 60 dB in at most 3 times 14.5 s.
    #[test]
    fn no_line_gives_back_more_at_any_frequency() {
        let mut most = 0.0f64;
        for corner in 0..81 {
            let at = |k: u32| [0.0, 0.5, 1.0][(corner / 3usize.pow(k)) % 3];
            let mut h = Hall::new();
            (h.asked[SIZE], h.asked[DAMP], h.asked[LOW], h.asked[AIR]) = (at(0), at(1), at(2), at(3));
            h.now = h.asked;
            let (ha, la) = (h.high_a as f64, h.low_a as f64);
            for loss in h.losses() {
                for step in 0..=400 {
                    let w = core::f64::consts::PI * step as f64 / 400.0;
                    // A one-pole lowpass `a / (1 - (1 - a) z^-1)` at `w`, as (re, im).
                    let lp = |a: f64| {
                        let (re, im) = (1.0 - (1.0 - a) * w.cos(), (1.0 - a) * w.sin());
                        (a * re / (re * re + im * im), -a * im / (re * re + im * im))
                    };
                    let (high, low, mid) = (loss.high as f64, loss.low_less_one as f64, loss.mid as f64);
                    let (hr, hi) = (high + (1.0 - high) * lp(ha).0, (1.0 - high) * lp(ha).1);
                    let (lr, li) = (1.0 + low * lp(la).0, low * lp(la).1);
                    let gain = mid * ((hr * hr + hi * hi) * (lr * lr + li * li)).sqrt();
                    assert!(gain < 1.0, "corner {corner}: a line gives back {gain} at {w} rad");
                    most = most.max(gain);
                }
            }
        }
        assert!(most < 0.996, "the most any line gives back: {most}");
    }

    /// The mix never gives back more than it was given: its scale, squared
    /// eight times over, is at most 1 (and within a part in a million of it).
    #[test]
    fn the_mix_never_adds_energy() {
        let c = HADAMARD_SCALE as f64;
        assert!(8.0 * c * c <= 1.0, "8 c^2 = 1 + {:e}", 8.0 * c * c - 1.0);
        assert!(8.0 * c * c > 1.0 - 1e-6);
        let mut v = [0.0f32; N];
        v[3] = 1.0;
        hadamard(&mut v);
        let out: f64 = v.iter().map(|x| (*x as f64) * (*x as f64)).sum();
        assert!(out <= 1.0 && out > 1.0 - 1e-6, "energy out of the mix for 1 in: {out}");
    }
}
