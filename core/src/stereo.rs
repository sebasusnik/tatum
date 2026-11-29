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
//! on its way out: under that the side falls away at 12 dB an octave,
//! whatever is written, so a spread chord's low notes, a panned drone or a
//! sub stay in the middle. What side is left there is turned in phase by the
//! highpass (90 degrees at the corner, towards 180 below), so between about
//! 40 and 110 Hz a sound put all the way to one side leans to the other by
//! up to 3.3 dB (at 73 Hz); the mid is not touched by any of it.

use crate::{MAX_VOICES, SAMPLE_RATE};

/// Where the notes held together sit at `spread 100%`, in the order they
/// are struck: the first in the middle, then alternately left and right,
/// each pair further out. One note is centred, a triad is centre, left,
/// right, and seven notes reach the edges. An eighth is back in the middle.
pub const PLACES: [f32; MAX_VOICES] = [0.0, -0.4, 0.4, -0.7, 0.7, -1.0, 1.0, 0.0];

/// Hz under which nothing is put to a side.
pub const SIDE_FLOOR_HZ: f32 = 120.0;

/// A sound, mono or already stereo, put at `pos` (-1 left to 1 right).
#[inline]
pub fn place(l: f32, r: f32, pos: f32) -> (f32, f32) {
    (l * (1.0 - pos), r * (1.0 + pos))
}

/// The highpass an instrument's side signal leaves through: two poles,
/// maximally flat, 3 dB down at [`SIDE_FLOOR_HZ`] and 12 dB an octave under
/// it (12 dB down at 60 Hz, 24 at 30). It never lifts anything. It does
/// turn the phase of what it lets through under its corner, which is where
/// the lean to the other side described above comes from.
pub struct SideFloor {
    a1: f32,
    a2: f32,
    a3: f32,
    ic1: f32,
    ic2: f32,
}

impl Default for SideFloor {
    fn default() -> Self {
        Self::new()
    }
}

impl SideFloor {
    pub fn new() -> Self {
        Self::at(SIDE_FLOOR_HZ)
    }

    /// The same highpass with its corner at `hz`.
    pub fn at(hz: f32) -> Self {
        // A state-variable filter, which stays exact this far under the rate.
        let w = core::f32::consts::PI * hz / SAMPLE_RATE;
        let g = crate::math::sin(w) / crate::math::cos(w);
        let a1 = 1.0 / (1.0 + g * (g + core::f32::consts::SQRT_2));
        Self { a1, a2: g * a1, a3: g * g * a1, ic1: 0.0, ic2: 0.0 }
    }

    #[inline]
    pub fn process(&mut self, side: f32) -> f32 {
        let v3 = side - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = crate::math::flush(2.0 * v1 - self.ic1);
        self.ic2 = crate::math::flush(2.0 * v2 - self.ic2);
        side - core::f32::consts::SQRT_2 * v1 - v2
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

    /// Go on from where `old` is, at this one's own corner: a live edit of
    /// the chain does not start the filter again in the middle of a note.
    pub fn keep(&mut self, old: &BassMono) {
        self.floor.keep(&old.floor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_of_a_placed_sound_is_the_sound() {
        for pos in [-1.0f32, -0.4, 0.0, 0.3, 1.0] {
            let (l, r) = place(0.7, 0.7, pos);
            assert!((0.5 * (l + r) - 0.7).abs() < 1e-7);
            assert!(l >= 0.0 && r >= 0.0, "a channel changed sign at {pos}");
        }
        assert_eq!(place(0.5, 0.5, 1.0), (0.0, 1.0));
    }

    #[test]
    fn the_places_balance() {
        // Any odd number of notes held is centred as a whole; an even number
        // leans by its last note.
        for n in [1, 3, 5, 7] {
            assert!(PLACES[..n].iter().sum::<f32>().abs() < 1e-6, "{n} notes lean");
        }
        assert!(PLACES.iter().all(|p| (-1.0..=1.0).contains(p)));
    }

    #[test]
    fn nothing_low_gets_to_a_side() {
        let through = |hz: f32| {
            let mut f = SideFloor::new();
            let n = SAMPLE_RATE as usize;
            let mut top = 0.0f32;
            for i in 0..n {
                let y = f.process(crate::math::sin(core::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE));
                if i > n / 2 {
                    top = top.max(y.abs());
                }
            }
            20.0 * top.log10()
        };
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
