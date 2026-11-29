//! `analog`: what makes two voices of one instrument two voices.
//!
//! A polysynth of the seventies is eight copies of one circuit, built from
//! parts that are each a few percent off what is printed on them and that
//! move as they warm. No two voices are tuned alike, open their filter at the
//! same place or take the same time over an attack, and none of them holds
//! still. One setting, `analog`, 0 to 1, scales all of it. At 0 none of this
//! code runs and an instrument plays as it always did.
//!
//! What is written here is the size of each variation at `analog 100%`, a
//! tired instrument nobody has calibrated in years; everything scales in a
//! straight line down to nothing, so `analog 25%` is a quarter of each: a
//! well-kept one. The sizes are chosen, not copied from a service manual:
//! the tuning and the cutoff are the two figures the owner asked for (15 to
//! 20 cents and 8% between the voices of an old poly, 3 to 5 cents and 2% for
//! one in good order), the rest are in proportion to them.
//!
//! Three kinds of variation:
//! - per voice card, fixed: a graph instrument plays its notes round its
//!   eight cards in turn (note number `n` on card `n mod 8`), a `keys` or an
//!   `fm` voice is its own card;
//! - per note, drawn when it is struck;
//! - over time, a slow walk each voice takes on its own ([`Walk`]).
//!
//! Everything is drawn from the instrument's seed, the card and the note's
//! number with [`crate::rng::stir`]: a song renders the same every time.

use crate::rng::{stir, stir_unit, Rng};
use crate::{MAX_VOICES, SAMPLE_RATE};

/// Cents a whole voice sits off the note, either way.
pub const TUNE_VOICE_CENTS: f32 = 14.0;
/// Cents each oscillator of a voice sits off the others, either way: with
/// the voice's own, 18 at the most.
pub const TUNE_OSC_CENTS: f32 = 4.0;
/// Octaves a filter's cutoff sits off what is written, either way: 8%.
pub const CUTOFF_OCTAVES: f32 = 0.111;
/// What is added to or taken from a filter's resonance (written 0 to 1).
pub const RESONANCE: f32 = 0.04;
/// Share an envelope's times are longer or shorter by, card to card.
pub const ENV_VOICE: f32 = 0.10;
/// Share an attack and a decay differ by from one note to the next.
pub const ENV_NOTE: f32 = 0.05;
/// dB a voice is louder or quieter than the others.
pub const LEVEL_DB: f32 = 0.8;
/// dB a note is louder or quieter than the one before, struck alike.
pub const NOTE_DB: f32 = 0.4;
/// How many times further the oscillators' own drift reaches: three times
/// the 2 cents it has without `analog`, 6 cents.
pub const DRIFT_MORE: f32 = 2.0;
/// Octaves the cutoff wanders over time, either way: 3%.
pub const CUTOFF_WALK_OCTAVES: f32 = 0.0426;
/// How far a pulse's width wanders, as a share of the cycle.
pub const WIDTH_WALK: f32 = 0.02;
/// dB the level wanders over time, either way.
pub const LEVEL_WALK_DB: f32 = 0.5;
/// `fm`: cents a voice sits off the note. A third of an analog voice's: an
/// FM instrument is a digital one, and what it has is the least of this.
pub const FM_TUNE_CENTS: f32 = 5.0;
/// `fm`: cents each operator sits off its ratio. Small on purpose: an
/// operator off its ratio beats inside the timbre itself.
pub const FM_OP_CENTS: f32 = 1.5;
/// `fm`: dB an operator's level differs by, voice to voice. On a modulator
/// that is a difference in brightness.
pub const FM_OP_DB: f32 = 0.3;

/// Samples between two steps of a walk: 32 at 44.1 kHz, 0.73 ms at any rate.
pub const TICK: u32 = crate::every(32);
/// Seconds the shortest stretch of a walk lasts, and how much longer the
/// longest is: 0.6 to 2.4 s, so nothing in it is faster than about 1 Hz.
const WALK_SHORTEST: f32 = 0.6;
const WALK_SPREAD: f32 = 1.8;

/// A number from -1 to 1 out of a seed and which draw of it this is.
#[inline]
pub fn bi(seed: u32, which: u32) -> f32 {
    stir_unit(seed, which) * 2.0 - 1.0
}

/// A number from -1 to 1 for `card`, such that an instrument's eight cards
/// are spread over the whole span rather than wherever eight draws happen to
/// fall: each card gets its own eighth of it, in an order the seed shuffles,
/// and lands somewhere inside that eighth.
#[inline]
pub fn spread(seed: u32, which: u32, card: u32) -> f32 {
    let n = MAX_VOICES as u32;
    let h = stir(seed, which);
    // An odd step walks all eight places before it repeats.
    let step = 1 + 2 * ((h >> 8) % (n / 2));
    let place = (card.wrapping_mul(step).wrapping_add(h)) % n;
    let within = stir_unit(h, card);
    (place as f32 + within) / n as f32 * 2.0 - 1.0
}

/// The card a graph instrument plays its note number `hit` on.
#[inline]
pub fn card_of(hit: u32) -> u32 {
    hit % MAX_VOICES as u32
}

/// Cents as the ratio of two frequencies.
#[inline]
pub fn cents(c: f32) -> f32 {
    crate::math::pow2(c / 1200.0)
}

/// dB as a gain.
#[inline]
pub fn db(d: f32) -> f32 {
    crate::math::pow(10.0, d / 20.0)
}

/// A slow random walk between -1 and 1: smooth stretches of 0.6 to 2.4 s,
/// each ending where the next begins and flat at both ends, so nothing in it
/// moves faster than about once a second. Stepped once every [`TICK`]
/// samples. It starts somewhere along a stretch, not at zero: a short note
/// is already off-centre when it begins.
pub struct Walk {
    rng: Rng,
    from: f32,
    to: f32,
    len: u32,
    pos: u32,
}

impl Default for Walk {
    fn default() -> Self {
        Self::new()
    }
}

impl Walk {
    pub const fn new() -> Self {
        // `Rng::new` is not const; the seed is set by `start` before any use.
        Self { rng: Rng::from_state(1), from: 0.0, to: 0.0, len: 1, pos: 0 }
    }

    fn draw(rng: &mut Rng) -> f32 {
        0.5 * (rng.next_bipolar() + rng.next_bipolar())
    }

    fn stretch(rng: &mut Rng) -> u32 {
        let secs = WALK_SHORTEST + WALK_SPREAD * rng.next_f32();
        ((secs * SAMPLE_RATE / TICK as f32) as u32).max(1)
    }

    /// Begin the walk `seed` describes, part of the way along its first stretch.
    pub fn start(&mut self, seed: u32) {
        let mut rng = Rng::new(seed);
        // The first numbers of two seeds next to each other are next to each
        // other too: throw some away.
        rng.next_u32();
        rng.next_u32();
        self.from = Self::draw(&mut rng);
        self.to = Self::draw(&mut rng);
        self.len = Self::stretch(&mut rng);
        self.pos = (rng.next_f32() * self.len as f32) as u32;
        self.rng = rng;
    }

    /// Where the walk is now.
    #[inline]
    pub fn value(&self) -> f32 {
        let t = self.pos as f32 / self.len as f32;
        self.from + (self.to - self.from) * t * t * (3.0 - 2.0 * t)
    }

    /// One step on, and where that is.
    #[inline]
    pub fn step(&mut self) -> f32 {
        self.pos += 1;
        if self.pos >= self.len {
            self.from = self.to;
            self.to = Self::draw(&mut self.rng);
            self.len = Self::stretch(&mut self.rng);
            self.pos = 0;
        }
        self.value()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_cards_cover_the_span() {
        for seed in 0..200u32 {
            let mut v: [f32; MAX_VOICES] = core::array::from_fn(|c| spread(seed, 7, c as u32));
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            for (i, x) in v.iter().enumerate() {
                let lo = i as f32 / 4.0 - 1.0;
                assert!(*x >= lo && *x < lo + 0.25, "seed {seed}: card {i} at {x}");
            }
        }
    }

    #[test]
    fn a_walk_stays_inside_and_moves_slowly() {
        let mut w = Walk::new();
        w.start(99);
        let mut last = w.value();
        let mut furthest = 0.0f32;
        // A minute of it.
        for _ in 0..(60.0 * SAMPLE_RATE / TICK as f32) as u32 {
            let x = w.step();
            assert!((-1.0..=1.0).contains(&x));
            // The steepest a stretch gets: 1.5 times its span over its length.
            let most = 1.5 * 2.0 / (WALK_SHORTEST * SAMPLE_RATE / TICK as f32);
            assert!((x - last).abs() <= most * 1.01, "a step of {}", x - last);
            furthest = furthest.max(x.abs());
            last = x;
        }
        assert!(furthest > 0.5, "the walk never left the middle: {furthest}");
    }

    #[test]
    fn two_seeds_two_walks_and_one_seed_one() {
        let (mut a, mut b, mut c) = (Walk::new(), Walk::new(), Walk::new());
        a.start(5);
        b.start(6);
        c.start(5);
        assert_ne!(a.value(), b.value());
        for _ in 0..5000 {
            assert_eq!(a.step(), c.step());
        }
    }
}
