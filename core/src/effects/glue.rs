//! `glue`: a bus compressor for the master, set against the song's own level.
//!
//! The master chain runs before the engine levels the song, so a threshold
//! written in dB there means something different in every file: the mixes of
//! the examples arrive anywhere from 13 to 22 dB under full scale. This one
//! has no threshold to write. It keeps a reference, the loudest fifth of a
//! second the song has had lately, and works on what stands over that: the
//! same file mixed 12 dB quieter comes out the same, 12 dB quieter (down to
//! a mix at about -85 dBFS, where the level nears `FLOOR`).
//!
//! What it is otherwise is the usual bus compressor: it reads the level
//! (mean square over a few milliseconds) and not the peak, through a highpass
//! so that the kick's body does not duck the mix; a soft knee, a low ratio, an
//! attack slow enough to let a hit's front through, and a release that is
//! quick after one hit and slow after a loud passage. It never takes more
//! than its range and it adds no gain of its own: the output stage levels the
//! song after it.

use crate::math;
use crate::stereo::SideFloor;
use crate::SAMPLE_RATE;

pub const DEFAULT_AMOUNT: f32 = 0.5;
pub const DEFAULT_RATIO: f32 = 2.0;
pub const DEFAULT_ATTACK_MS: f32 = 30.0;
/// Hz the detector's highpass sits at. 0 takes it out.
pub const DEFAULT_HP: f32 = 120.0;

/// The knee's width, in dB, centred on the threshold.
const KNEE_DB: f32 = 6.0;
/// Mean square under which there is nothing to measure: -90 dB.
const FLOOR: f32 = 1.0e-9;
/// Seconds the level is read over.
const LEVEL_S: f32 = 0.005;
/// Seconds of song the reference is the loudest of.
const BODY_S: f32 = 0.2;
/// Seconds the reference takes to fall 4.3 dB towards a quieter song (one
/// time constant of a mean square: 8 dB of gap take about a minute). Long: a
/// break is under the threshold, as with a threshold set for the drop.
const FALL_S: f32 = 20.0;
/// The release when none is written: this after a single hit ...
const QUICK_RELEASE_S: f32 = 0.12;
/// ... and this after a loud passage, which the slow stage has followed.
const SLOW_UP_S: f32 = 0.8;
const SLOW_DOWN_S: f32 = 1.5;

fn rate(seconds: f32) -> f32 {
    1.0 - math::exp(-1.0 / (seconds.max(1.0e-5) * SAMPLE_RATE))
}

pub struct Glue {
    /// dB the threshold sits over the reference.
    offset: f32,
    /// The most it takes, dB.
    range: f32,
    /// `1 - 1/ratio`.
    slope: f32,
    k_attack: f32,
    k_release: f32,
    /// No release written: the quick one and the slow stage together.
    auto: bool,
    filtered: bool,
    /// Where the detector's highpass sits, 0 for none: what a kept glue
    /// compares to know whether it heard what this one hears.
    hp_hz: f32,
    hp: [SideFloor; 2],

    /// Mean square over `LEVEL_S`.
    level: f32,
    /// Mean square over `BODY_S`, and how many samples of sound it has seen
    /// while it is younger than that.
    body: f32,
    age: u32,
    reference: f32,
    /// Gain reduction in dB, 0 or more: the quick stage and the slow one.
    quick: f32,
    slow: f32,
}

impl Glue {
    pub fn new(amount: f32) -> Self {
        let mut g = Glue {
            offset: 0.0,
            range: 0.0,
            slope: 1.0 - 1.0 / DEFAULT_RATIO,
            k_attack: rate(DEFAULT_ATTACK_MS * 0.001),
            k_release: rate(QUICK_RELEASE_S),
            auto: true,
            filtered: true,
            hp_hz: DEFAULT_HP,
            hp: [SideFloor::at(DEFAULT_HP), SideFloor::at(DEFAULT_HP)],
            level: 0.0,
            body: 0.0,
            age: 0,
            reference: 0.0,
            quick: 0.0,
            slow: 0.0,
        };
        g.set_amount(amount);
        g
    }

    /// 0 does nothing; 0.5 takes about a dB on average and three off what
    /// stands out most (measured on four of the examples); 1 is heavy. The
    /// threshold goes from 3 dB over the reference to 9 dB under it, and the
    /// range from nothing to 8 dB.
    pub fn set_amount(&mut self, amount: f32) {
        let a = math::clamp(amount, 0.0, 1.0);
        self.offset = 3.0 - 12.0 * a;
        self.range = 8.0 * a;
    }

    pub fn set_ratio(&mut self, ratio: f32) {
        self.slope = 1.0 - 1.0 / math::clamp(ratio, 1.0, 20.0);
    }

    pub fn set_attack(&mut self, ms: f32) {
        self.k_attack = rate(math::clamp(ms, 0.1, 300.0) * 0.001);
    }

    /// Milliseconds, or 0 for the release that follows the programme. A
    /// written one is at least 10 ms.
    pub fn set_release(&mut self, ms: f32) {
        self.auto = ms <= 0.0;
        self.k_release = rate(if self.auto { QUICK_RELEASE_S } else { math::clamp(ms, 10.0, 3000.0) * 0.001 });
    }

    /// Hz of the detector's highpass, 20 at the least; 0 for none.
    pub fn set_hp(&mut self, hz: f32) {
        self.filtered = hz > 0.0;
        self.hp_hz = 0.0;
        if self.filtered {
            let hz = math::clamp(hz, 20.0, 1000.0);
            self.hp_hz = hz;
            self.hp = [SideFloor::at(hz), SideFloor::at(hz)];
        }
    }

    /// dB it is taking now.
    pub fn reduction_db(&self) -> f32 {
        if self.auto {
            self.quick.max(self.slow)
        } else {
            self.quick
        }
    }

    /// Its reading of the level is exactly nothing: where silence has to
    /// leave it, not on a subnormal.
    pub fn level_is_at_rest(&self) -> bool {
        self.level == 0.0
    }

    #[inline]
    fn gain(&mut self, power: f32) -> f32 {
        // Flushed: in silence it would fall for ever through the subnormals.
        self.level = math::flush(self.level + (power - self.level) * rate_const::LEVEL);
        if power > FLOOR {
            if self.age < rate_const::BODY_LEN {
                // Until there is a fifth of a second of sound to average, the
                // average of what there is, and the reference is that
                // average, up or down: the first hit of a song is its own
                // reference and passes, and at a fifth of a second the
                // reference is the mean of that fifth. (Holding the loudest
                // the average had been, as below, latched the first
                // milliseconds of a hit, 8 dB over where the reference
                // settles, and the song had a fifth of its glue for a minute.)
                self.age += 1;
                self.body += (power - self.body) / self.age as f32;
                self.reference = self.body;
            } else {
                self.body += (power - self.body) * rate_const::BODY;
                if self.body > self.reference {
                    self.reference = self.body;
                } else {
                    self.reference += (self.body - self.reference) * rate_const::FALL;
                }
            }
        }
        let want = if self.reference > FLOOR && self.level > FLOOR {
            let over = 10.0 * math::log10(self.level / self.reference) - self.offset;
            let half = KNEE_DB * 0.5;
            let take = if over <= -half {
                0.0
            } else if over < half {
                self.slope * (over + half) * (over + half) / (2.0 * KNEE_DB)
            } else {
                self.slope * over
            };
            take.min(self.range)
        } else {
            0.0
        };
        let k = if want > self.quick { self.k_attack } else { self.k_release };
        self.quick = math::flush(self.quick + (want - self.quick) * k);
        let taken = if self.auto {
            let k = if want > self.slow { rate_const::SLOW_UP } else { rate_const::SLOW_DOWN };
            self.slow = math::flush(self.slow + (want - self.slow) * k);
            self.quick.max(self.slow)
        } else {
            self.quick
        };
        math::db_to_linear(-taken)
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (sl, sr) = if self.filtered { (self.hp[0].process(l), self.hp[1].process(r)) } else { (l, r) };
        let g = self.gain(0.5 * (sl * sl + sr * sr));
        (l * g, r * g)
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let s = if self.filtered { self.hp[0].process(x) } else { x };
        x * self.gain(s * s)
    }

    /// Go on from where `old` is, with this one's own settings: its
    /// reference and what it is taking now. A live edit of the chain makes a
    /// new node; started from nothing it would give back in one sample what
    /// the old one was taking, and need a fifth of a second to find the
    /// song's level again.
    ///
    /// When the detector hears something else than the old one did (its
    /// `hp` moved), the old readings are on another scale: a reference
    /// read with the kick's body in it, kept, would leave this one weak
    /// for a minute, since a reference falls slowly. Then it keeps what it
    /// is taking and measures the level from the start, as a glue does at
    /// the start of a song, which finds it within a bar.
    pub fn keep(&mut self, old: &Glue) {
        self.hp[0].keep(&old.hp[0]);
        self.hp[1].keep(&old.hp[1]);
        if self.hp_hz == old.hp_hz {
            self.level = old.level;
            self.body = old.body;
            self.age = old.age;
            self.reference = old.reference;
        } else {
            self.level = 0.0;
            self.body = 0.0;
            self.age = 0;
            self.reference = 0.0;
        }
        // What it was taking, whichever stage held it: the new one may have
        // a written release and no slow stage.
        self.quick = old.reduction_db();
        self.slow = old.slow;
    }

    pub fn reset(&mut self) {
        self.hp[0].reset();
        self.hp[1].reset();
        self.level = 0.0;
        self.body = 0.0;
        self.age = 0;
        self.reference = 0.0;
        self.quick = 0.0;
        self.slow = 0.0;
    }
}

/// The rates that no setting moves. `exp` is not a `const fn`, so each is
/// the first-order `1 / (seconds * rate)`, which is within a thousandth of
/// the exact one at these lengths (220 samples and up at 44.1 kHz).
mod rate_const {
    use super::*;
    const fn per(seconds: f32) -> f32 {
        1.0 / (seconds * SAMPLE_RATE)
    }
    pub const LEVEL: f32 = per(LEVEL_S);
    pub const BODY: f32 = per(BODY_S);
    pub const BODY_LEN: u32 = (BODY_S * SAMPLE_RATE) as u32;
    pub const FALL: f32 = per(FALL_S);
    pub const SLOW_UP: f32 = per(SLOW_UP_S);
    pub const SLOW_DOWN: f32 = per(SLOW_DOWN_S);
}
