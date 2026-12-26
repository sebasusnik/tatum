//! Width that is born in the voice.
//!
//! An instrument graph is mono: every voice of a chord comes out of both
//! speakers alike, and whatever width a part has is added after it by a
//! chorus, an autopan or a reverb. `spread` places the voices of a chord
//! across the field, a `pan` node (or `pan=` on a source) places one sound,
//! and a control source wired into a `pan` node's port moves it.
//!
//! One law for all of them: a sound `x` at position `p`, from -1 (left) to
//! 1 (right), is `x * (1 - p)` on the left and `x * (1 + p)` on the right.
//! The middle of it, `(L + R) / 2`, is `x` wherever it is put: the mono sum
//! of an instrument with `spread` is the instrument without it, to the last
//! bit of rounding. Placing a sound only adds a side signal, `p * x`, and
//! never takes anything from the mid, so nothing is lost and nothing combs
//! when the two channels are summed, and the two channels of one sound never
//! have opposite signs. What it costs is that a sound put all the way to one
//! side is 3 dB up in that speaker against the equal-power law a mixing desk
//! (and a track's `pan`) uses, where it would instead be 3 dB down in mono.
//!
//! The side signal an instrument puts out is high-passed at [`SIDE_FLOOR_HZ`]
//! on its way out ([`SideFloor`]), so a spread chord's low notes, a panned
//! drone or a sub stay near the middle. The floor is one whose phase never
//! turns past a quarter of a cycle: what it lets through under its corner is
//! beside the sound in time, not against it, so a sound put to one side is
//! never louder on the other, at any pitch. The mid is not touched by any of
//! it.

use crate::{MAX_VOICES, SAMPLE_RATE};

/// How many places there are: the middle and eight pairs.
pub const SEATS: usize = 2 * MAX_VOICES + 1;

/// Where a note can sit at `spread 100%`: the middle, then pairs left and
/// right, each further out until the third reaches the edges; the pairs
/// after it fall between those. The notes held together are always in the
/// places of [`seat`]: an odd number of them in the first of these, an even
/// number in the first after the middle, so whatever is held is as far left
/// as it is right. Every other pair is the other way round (left then
/// right, right then left): a chord is mostly struck low to high, low notes
/// are seldom as loud as high ones and the floor takes more of their side,
/// and with every pair's lower note on the left all of that would add up on
/// one side.
pub const PLACES: [f32; SEATS] =
    [0.0, -0.4, 0.4, 0.7, -0.7, -1.0, 1.0, 0.2, -0.2, -0.55, 0.55, 0.85, -0.85, -0.3, 0.3, 0.9, -0.9];

/// Seconds a sounding note takes to another place when a note joining it
/// asks for one.
const MOVE_SECONDS: f32 = 0.05;

/// Hz under which the side falls away: it is 3 dB down here.
pub const SIDE_FLOOR_HZ: f32 = 120.0;

/// A sound, mono or already stereo, put at `pos` (-1 left to 1 right).
#[inline]
pub fn place(l: f32, r: f32, pos: f32) -> (f32, f32) {
    (l * (1.0 - pos), r * (1.0 + pos))
}

/// Give the notes held together their places. `places` are the places
/// ([`PLACES`]) of the notes held now, oldest first, and last the note just
/// struck, whose entry is not read.
///
/// One note is in the middle. Notes held together fill a set that is the
/// same on both sides: an odd number the middle and pairs, an even number
/// pairs only. A note already in one of those places stays; one that is not
/// (the middle note when a second joins it) goes to the nearest free one,
/// the left one of two as near, and the new note takes what is left. So a
/// chord balances whatever its count, the only notes that ever move are the
/// ones the count leaves no place for, and a chord struck with nothing else
/// held sits the same way every time it is struck: nothing but the notes
/// held and their order is read, no count of what was played before.
pub fn seat(places: &mut [u8]) {
    let n = places.len();
    if n == 0 {
        return;
    }
    if n == 1 {
        places[0] = 0;
        return;
    }
    if n >= SEATS {
        // More than there are places for: nobody asked, everything central.
        places.fill(0);
        return;
    }
    let low = (n + 1) % 2;
    let allowed = ((1u32 << n) - 1) << low;
    let mut taken = 0u32;
    let mut moved = 0u32;
    for (i, &p) in places[..n - 1].iter().enumerate() {
        let bit = if (p as usize) < SEATS { 1u32 << p } else { 0 };
        if bit & allowed & !taken != 0 {
            taken |= bit;
        } else {
            moved |= 1 << i;
        }
    }
    for (i, place) in places[..n - 1].iter_mut().enumerate() {
        if moved & (1 << i) == 0 {
            continue;
        }
        let from = PLACES.get(*place as usize).copied().unwrap_or(0.0);
        let mut best = (0usize, f32::INFINITY);
        for (s, &at) in PLACES.iter().enumerate() {
            let far = crate::math::abs(at - from);
            if allowed & !taken & (1 << s) != 0 && far < best.1 {
                best = (s, far);
            }
        }
        taken |= 1 << best.0;
        *place = best.0 as u8;
    }
    places[n - 1] = (allowed & !taken).trailing_zeros() as u8;
}

/// Where one voice sits: its place and how far along it is on its way there.
#[derive(Clone, Copy)]
pub struct Seat {
    place: u8,
    pos: f32,
    to: f32,
    step: f32,
    left: u32,
    /// Struck and not heard yet: it can still be put anywhere at once.
    unheard: bool,
}

impl Default for Seat {
    fn default() -> Self {
        Self::new()
    }
}

impl Seat {
    /// In the middle.
    pub const fn new() -> Self {
        Self { place: 0, pos: 0.0, to: 0.0, step: 0.0, left: 0, unheard: true }
    }

    /// A note is struck in this voice. `silent`: the voice was not sounding,
    /// so the note can be put anywhere at once; one taken over while it
    /// sounds is moved instead.
    pub fn strike(&mut self, silent: bool) {
        self.unheard = silent;
    }

    /// Which of [`PLACES`] the voice has.
    pub fn place(&self) -> u8 {
        self.place
    }

    /// Take `place` at `spread`: at once for a note nobody has heard yet,
    /// over [`MOVE_SECONDS`] for one that sounds.
    pub fn sit(&mut self, place: u8, spread: f32) {
        self.place = place;
        self.to = PLACES.get(place as usize).copied().unwrap_or(0.0) * spread;
        if self.unheard {
            self.pos = self.to;
            self.left = 0;
        } else {
            self.left = ((MOVE_SECONDS * SAMPLE_RATE) as u32).max(1);
            self.step = (self.to - self.pos) / self.left as f32;
        }
    }

    /// Where the voice is, -1 left to 1 right.
    pub fn pos(&self) -> f32 {
        self.pos
    }

    /// Where the voice is for this sample, and a sample further on its way.
    #[inline]
    pub fn step(&mut self) -> f32 {
        self.unheard = false;
        if self.left > 0 {
            self.left -= 1;
            self.pos = if self.left == 0 { self.to } else { self.pos + self.step };
        }
        self.pos
    }
}

/// [`seat`] for an instrument that keeps its voices in a row (`keys`,
/// `fm`): voice `idx` was just struck, `silent` if it was not sounding.
/// `held[i]` is when voice `i` was struck if its key is still down (a
/// count that only grows), and is not read for `idx`.
pub fn seat_voice(seats: &mut [Seat], held: &[Option<u32>], idx: usize, silent: bool, spread: f32) {
    let mut order = [(0usize, 0u32); SEATS];
    let mut n = 0;
    for (i, &when) in held.iter().enumerate().take(seats.len().min(SEATS - 1)) {
        let Some(when) = when else { continue };
        if i == idx {
            continue;
        }
        let mut at = n;
        while at > 0 && order[at - 1].1 > when {
            order[at] = order[at - 1];
            at -= 1;
        }
        order[at] = (i, when);
        n += 1;
    }
    order[n] = (idx, 0);
    n += 1;
    let mut places = [0u8; SEATS];
    for (place, &(i, _)) in places.iter_mut().zip(order[..n].iter()) {
        *place = seats[i].place;
    }
    seat(&mut places[..n]);
    seats[idx].strike(silent);
    for (&place, &(i, _)) in places.iter().zip(order[..n].iter()) {
        if i == idx || place != seats[i].place {
            seats[i].sit(place, spread);
        }
    }
}

/// What the floor under a side signal is made of.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// Two poles, maximally flat: 12 dB an octave under the corner, the
    /// most it can take away. Its phase goes past a quarter of a cycle at
    /// the corner and towards a half below, so what it leaves there is
    /// AGAINST the sound: a sound put right is up to 3.3 dB louder on the
    /// left (at 0.61 of the corner). What `mono()` on a chain is.
    TwoPole,
    /// One pole: 6 dB an octave. Its phase never passes a quarter of a
    /// cycle, so nothing leans the wrong way, but it is the softest corner
    /// there is: 1 dB down still at twice the corner. Built for the tests
    /// only, to be measured beside the other two.
    #[cfg(test)]
    OnePole,
    /// Two poles and a zero: `s (s + w/k) / (s^2 + k w s + w^2)`, with
    /// `k^2 = 1 + sqrt 2`. Its real part works out as `f^4` over
    /// `f^4 + (k^2 - 2) f^2 w^2 + w^4`, which is never under zero: what is in
    /// step with the sound (the part that makes one speaker louder than the
    /// other) falls at 24 dB an octave and never changes sign, and what is
    /// left is a quarter of a cycle beside the sound, in both speakers
    /// alike. Its level falls at 6 dB an octave far under the corner, as
    /// that of any floor whose phase stays within a quarter of a cycle must.
    /// `k` is the least that lifts nothing at any pitch, the sharpest corner
    /// this form has: flatter over the corner than one pole (0.5 dB down at
    /// 220 Hz against 1.1) and lower under it (9.5 dB down at 60 Hz against
    /// 7.0; the two poles alone are 12.3 down there).
    Even,
}

/// The floor under a voice's side. Private: the others are kept to be
/// measured against it (`the_three_floors_measured`), not to be chosen from
/// a song.
const VOICE_FLOOR: Shape = Shape::Even;

/// `k` of [`Shape::Even`]: sqrt(1 + sqrt 2).
const EVEN_K: f32 = 1.553_774;
/// Where [`Shape::Even`] is 3 dB down, against its own `w`.
const EVEN_CORNER: f32 = 0.902_28;

/// The highpass an instrument's side signal leaves through, 3 dB down at
/// [`SIDE_FLOOR_HZ`] ([`Shape::Even`]). It never lifts anything, and it
/// never turns what it lets through against the sound.
pub struct SideFloor {
    #[cfg(test)]
    one_pole: bool,
    a1: f32,
    a2: f32,
    a3: f32,
    /// How much of the band between is taken from what comes out.
    band: f32,
    ic1: f32,
    ic2: f32,
}

impl Default for SideFloor {
    fn default() -> Self {
        Self::new()
    }
}

impl SideFloor {
    /// The floor of a voice's side.
    pub fn new() -> Self {
        Self::shaped(VOICE_FLOOR, SIDE_FLOOR_HZ)
    }

    /// The two-pole highpass with its corner at `hz`: `mono()`'s.
    pub fn at(hz: f32) -> Self {
        Self::shaped(Shape::TwoPole, hz)
    }

    fn shaped(shape: Shape, hz: f32) -> Self {
        // A state-variable filter, which stays exact this far under the rate.
        let (hz, k, band) = match shape {
            Shape::TwoPole => (hz, core::f32::consts::SQRT_2, core::f32::consts::SQRT_2),
            #[cfg(test)]
            Shape::OnePole => (hz, 0.0, 0.0),
            Shape::Even => (hz / EVEN_CORNER, EVEN_K, EVEN_K - 1.0 / EVEN_K),
        };
        let w = core::f32::consts::PI * hz / SAMPLE_RATE;
        let g = crate::math::sin(w) / crate::math::cos(w);
        #[cfg(test)]
        if shape == Shape::OnePole {
            return Self { one_pole: true, a1: g / (1.0 + g), a2: 0.0, a3: 0.0, band, ic1: 0.0, ic2: 0.0 };
        }
        let a1 = 1.0 / (1.0 + g * (g + k));
        Self {
            #[cfg(test)]
            one_pole: false,
            a1,
            a2: g * a1,
            a3: g * g * a1,
            band,
            ic1: 0.0,
            ic2: 0.0,
        }
    }

    #[inline]
    pub fn process(&mut self, side: f32) -> f32 {
        #[cfg(test)]
        if self.one_pole {
            let v = (side - self.ic1) * self.a1;
            let low = v + self.ic1;
            self.ic1 = crate::math::flush(low + v);
            return side - low;
        }
        let v3 = side - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = crate::math::flush(2.0 * v1 - self.ic1);
        self.ic2 = crate::math::flush(2.0 * v2 - self.ic2);
        side - self.band * v1 - v2
    }

    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    /// Go on from where `old` is: what it holds of the sound so far.
    pub fn keep(&mut self, old: &SideFloor) {
        self.ic1 = old.ic1;
        self.ic2 = old.ic2;
    }

    /// What it holds, as if the sound so far had been `by` times what it
    /// was.
    pub fn scale(&mut self, by: f32) {
        self.ic1 *= by;
        self.ic2 *= by;
    }
}

/// `mono(freq)`: what is under `freq` goes to the middle. The sound is taken
/// as its middle and its side, the side goes through the highpass and the
/// middle is not touched, so the mono sum of what comes out is the mono sum
/// of what went in. A sub or a kick's body that a chorus, a reverb or a pan
/// had spread plays from both speakers alike, which is what a club's subs
/// and a record's groove ask for.
pub struct BassMono {
    floor: SideFloor,
}

impl BassMono {
    pub fn new(hz: f32) -> Self {
        Self { floor: SideFloor::at(crate::math::clamp(hz, 20.0, 1000.0)) }
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mid = 0.5 * (l + r);
        let side = self.floor.process(0.5 * (l - r));
        (mid + side, mid - side)
    }

    pub fn reset(&mut self) {
        self.floor.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{eprintln, format, vec::Vec};

    #[test]
    fn the_middle_of_a_placed_sound_is_the_sound() {
        for pos in [-1.0f32, -0.4, 0.0, 0.3, 1.0] {
            let (l, r) = place(0.7, 0.7, pos);
            assert!((0.5 * (l + r) - 0.7).abs() < 1e-7);
            assert!(l >= 0.0 && r >= 0.0, "a channel changed sign at {pos}");
        }
        assert_eq!(place(0.5, 0.5, 1.0), (0.0, 1.0));
    }

    /// The places of the notes held after `n` are struck one after the
    /// other, none let go.
    fn chord(n: usize) -> Vec<u8> {
        let mut held: Vec<u8> = Vec::new();
        for _ in 0..n {
            held.push(u8::MAX);
            seat(&mut held);
        }
        held
    }

    fn lean(places: &[u8]) -> f32 {
        places.iter().map(|&p| PLACES[p as usize]).sum()
    }

    #[test]
    fn a_chord_of_any_count_is_as_far_left_as_right() {
        assert!(PLACES.iter().all(|p| (-1.0..=1.0).contains(p)));
        for pair in PLACES[1..].chunks(2) {
            assert!(pair[0] != 0.0 && pair[1] == -pair[0], "{pair:?} is not a pair");
        }
        for n in 1..SEATS {
            let held = chord(n);
            assert!(lean(&held).abs() < 1e-6, "{n} notes lean: {held:?}");
            let mut seen = held.clone();
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), n, "{n} notes share a place: {held:?}");
            // Equal notes that do not know of each other: the energy of each
            // side, to well under a tenth of a dB at any spread.
            for spread in [0.3f32, 0.6, 1.0] {
                let side =
                    |sign: f32| held.iter().map(|&p| (1.0 + sign * spread * PLACES[p as usize]).powi(2)).sum::<f32>();
                let db = 10.0 * (side(1.0) / side(-1.0)).log10();
                assert!(db.abs() < 0.001, "{n} notes at spread {spread}: right over left {db} dB");
            }
        }
        // As it was for the counts that already balanced.
        assert_eq!(chord(3), [1, 2, 0]);
        assert_eq!(chord(5), [1, 2, 3, 4, 0]);
        assert_eq!(chord(4), [1, 2, 3, 4]);
    }

    #[test]
    fn notes_let_go_and_struck_in_any_order_still_balance_and_few_move() {
        let mut rng = crate::rng::Rng::new(7);
        let mut held: Vec<u8> = Vec::new();
        for _ in 0..4000 {
            let full = held.len() >= SEATS - 1;
            if !held.is_empty() && (full || rng.next_f32() < 0.45) {
                held.remove((rng.next_f32() * held.len() as f32) as usize % held.len());
                continue;
            }
            let before = held.clone();
            held.push(u8::MAX);
            seat(&mut held);
            let n = held.len();
            assert!(lean(&held).abs() < 1e-6, "{before:?} and one more: {held:?} leans");
            // Whoever had a place the new count has stays in it.
            let low = (n + 1) % 2;
            let mut kept = Vec::new();
            for (was, now) in before.iter().zip(&held) {
                if (low..low + n).contains(&(*was as usize)) && !kept.contains(was) {
                    assert_eq!(was, now, "{before:?} -> {held:?}");
                    kept.push(*was);
                }
            }
        }
    }

    #[test]
    fn a_note_alone_is_in_the_middle_and_a_chord_sits_the_same_every_time() {
        // Whatever was held and let go before, and whatever is in the entry
        // of the note being struck.
        for junk in [0u8, 3, 6, u8::MAX] {
            let mut one = [junk];
            seat(&mut one);
            assert_eq!(one, [0]);
            let mut held: Vec<u8> = Vec::new();
            for n in 1..SEATS {
                held.push(junk);
                seat(&mut held);
                assert_eq!(held, chord(n), "{n} notes, the new one's entry {junk}");
            }
        }
    }

    #[test]
    fn a_note_heard_moves_and_one_not_heard_yet_is_put() {
        let mut seat = Seat::new();
        seat.strike(true);
        seat.sit(2, 0.5);
        assert_eq!(seat.pos(), 0.2);
        assert_eq!(seat.step(), 0.2);
        // Heard now: all the way left over a twentieth of a second, evenly.
        seat.sit(5, 0.5);
        let n = (MOVE_SECONDS * SAMPLE_RATE) as usize;
        let mut last = 0.2f32;
        for i in 0..n {
            let at = seat.step();
            assert!(at < last && last - at < 1.5 * 0.7 / n as f32, "sample {i}: {last} -> {at}");
            last = at;
        }
        assert_eq!(last, -0.5);
        assert_eq!(seat.step(), -0.5);
    }

    /// What `shape` at `corner` does to a sine at `hz`: its level in dB, how
    /// much of it is in step with the sine (the real part), and the degrees
    /// it is turned by.
    fn response(shape: Shape, corner: f32, hz: f32) -> (f64, f64, f64) {
        let mut f = SideFloor::shaped(shape, corner);
        let cycles = (hz as f64 * 0.5).ceil().max(8.0);
        let n = (cycles * SAMPLE_RATE as f64 / hz as f64).round() as usize;
        let w = core::f64::consts::TAU * cycles / n as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        // A second to settle, on the same sine.
        let lead = n * ((SAMPLE_RATE as usize / n) + 1);
        for i in 0..lead + n {
            let ph = w * (i % n) as f64;
            let y = f.process(ph.sin() as f32) as f64;
            if i >= lead {
                re += y * ph.sin();
                im += y * ph.cos();
            }
        }
        let (re, im) = (2.0 * re / n as f64, 2.0 * im / n as f64);
        (10.0 * (re * re + im * im).log10(), re, im.atan2(re).to_degrees())
    }

    /// Right over left, in dB, of a sine put all the way right through a floor
    /// that answers `re`, `db`: `1 + H` against `1 - H`.
    fn tilt(db: f64, re: f64) -> f64 {
        let h2 = 10f64.powf(db / 10.0);
        10.0 * ((1.0 + 2.0 * re + h2) / (1.0 - 2.0 * re + h2)).log10()
    }

    #[test]
    fn the_three_floors_measured() {
        // The three floors side by side, as the docs and `Shape` quote them:
        // the level of the side and how far right a sine put all the way
        // right is. Run with --nocapture for the whole table.
        let quoted = [
            (40.0f32, [(-19.1, -1.7), (-10.0, 1.6), (-13.6, 0.1)]),
            (60.0, [(-12.3, -3.0), (-7.0, 3.0), (-9.5, 0.6)]),
            (73.0, [(-9.2, -3.3), (-5.7, 3.9), (-7.5, 1.1)]),
            (80.0, [(-7.8, -3.2), (-5.1, 4.4), (-6.6, 1.5)]),
            (120.0, [(-3.0, 0.0), (-3.0, 7.0), (-3.0, 4.1)]),
            (220.0, [(-0.4, 7.1), (-1.1, 11.6), (-0.5, 10.1)]),
            (440.0, [(0.0, 14.0), (-0.3, 17.4), (0.0, 16.9)]),
        ];
        eprintln!("   Hz |  two poles (was)       |  one pole              |  two poles and a zero (is)");
        eprintln!("      |  side dB  tilt dB  deg |  side dB  tilt dB  deg |  side dB  tilt dB  deg");
        for (hz, want) in quoted {
            let mut row = format!("{hz:5.0} |");
            for (shape, (side, lean)) in [Shape::TwoPole, Shape::OnePole, Shape::Even].into_iter().zip(want) {
                let (db, re, deg) = response(shape, SIDE_FLOOR_HZ, hz);
                row += &format!(" {db:7.2}  {:+7.2} {deg:4.0} |", tilt(db, re));
                assert!((db - side).abs() < 0.1, "{shape:?} at {hz} Hz: side {db:.2} dB, {side} quoted");
                assert!((tilt(db, re) - lean).abs() < 0.1, "{shape:?} at {hz} Hz: tilt {:.2} dB", tilt(db, re));
            }
            eprintln!("{row}");
        }
        assert_eq!(VOICE_FLOOR, Shape::Even);
    }

    #[test]
    fn a_sound_put_to_a_side_is_never_louder_on_the_other() {
        // Every third of an octave from 10 Hz to 12 kHz.
        let pitches = || (0..32).map(|i| 10.0f32 * 2f32.powf(i as f32 / 3.0));
        for shape in [Shape::Even, Shape::OnePole] {
            let mut last = -200.0;
            for hz in pitches() {
                let (db, re, deg) = response(shape, SIDE_FLOOR_HZ, hz);
                assert!(re > 0.0 && deg.abs() < 90.0, "{shape:?} at {hz} Hz: in step {re}, turned {deg} degrees");
                assert!(tilt(db, re) > 0.0, "{shape:?} at {hz} Hz leans {} dB", tilt(db, re));
                // It lifts nothing, and lets more through the higher the pitch.
                assert!(db <= 0.001 && db > last - 0.001, "{shape:?} at {hz} Hz: {db} dB after {last}");
                last = db;
            }
        }
        // The one it replaced did lean: 3.3 dB the wrong way at 73 Hz.
        let (db, re, _) = response(Shape::TwoPole, SIDE_FLOOR_HZ, 73.0);
        assert!((tilt(db, re) + 3.3).abs() < 0.1, "two poles at 73 Hz: {}", tilt(db, re));
        // Where the voices' floor is, and what it leaves under itself.
        let at = |hz: f32| response(Shape::Even, SIDE_FLOOR_HZ, hz).0;
        assert!((at(SIDE_FLOOR_HZ) + 3.0).abs() < 0.1, "the corner is at {} dB", at(SIDE_FLOOR_HZ));
        assert!((at(60.0) + 9.3).abs() < 0.3, "60 Hz is at {} dB", at(60.0));
        assert!((at(40.0) + 13.4).abs() < 0.3, "40 Hz is at {} dB", at(40.0));
        assert!(at(240.0) > -0.35, "240 Hz is cut by {} dB", at(240.0));
        // What is in step with the sound, the part that makes one speaker
        // louder, falls twice as fast as the level does.
        let (db, re, _) = response(Shape::Even, SIDE_FLOOR_HZ, 60.0);
        assert!(tilt(db, re) < 1.0, "60 Hz put right is {} dB over on the right", tilt(db, re));
    }

    #[test]
    fn nothing_low_gets_past_the_two_pole_floor() {
        let through = |hz: f32| response(Shape::TwoPole, SIDE_FLOOR_HZ, hz).0;
        assert!((through(SIDE_FLOOR_HZ) + 3.0).abs() < 0.3, "the corner is at {} dB", through(SIDE_FLOOR_HZ));
        assert!((through(60.0) + 12.3).abs() < 0.5, "60 Hz is at {} dB", through(60.0));
        assert!(through(30.0) < -23.0, "30 Hz gets through at {} dB", through(30.0));
        assert!(through(480.0) > -0.1, "480 Hz is cut by {} dB", through(480.0));
        // It never lifts anything: nothing comes out louder than it went in.
        for hz in [20.0, 90.0, 120.0, 170.0, 300.0, 5000.0] {
            assert!(through(hz) <= 0.01, "{hz} Hz comes out {} dB up", through(hz));
        }
    }
}
