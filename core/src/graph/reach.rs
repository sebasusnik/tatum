//! Arguments of a node that can be moved while it plays: what an `auto` lane
//! or a knob reaches inside a chain node or a node of an instrument, beyond
//! its `wet`.
//!
//! One path for all of them. An argument is named as the node's table names
//! it (`feedback`, `resonance`, `damp`), its value is in the units the table
//! gives, and it is kept in two places: the node's [`NodeSpec`], which is
//! what a voice makes its node from on the next note, and the node that is
//! sounding. [`NodeSpec::arg_slot`] is the first, [`NodeKind::set_arg`] the
//! second, and a value arriving from a lane or a knob goes through an
//! [`ArgMove`], which takes it there over a few milliseconds.
//!
//! Only the arguments whose value the spec holds as written are here; the
//! compiler refuses the rest by name (see `dsl::compiler::reach`).

use super::node::{NodeKind, NodeSpec};
use crate::SAMPLE_RATE;

/// The most arguments any one node has here: what a chain or an instrument
/// reserves a node, so that starting a move never allocates.
/// `no_node_has_more_arguments_than_are_reserved` holds it true.
pub const MAX_NODE_ARGS: usize = 8;

/// Samples between two steps of a move: what a swept filter is retuned
/// every, 8 at 44.1 kHz. The first and tallest step of a move is then 1.8%
/// of the way it has to go.
pub const ARG_STEP: usize = crate::every(8) as usize;

/// How far a move closes on its target each step: a 10 ms time constant,
/// the one a filter's cutoff glides with and a `wet` crosses its travel in.
/// A knob sends a new value every few milliseconds and a lane one a block
/// (2.9 ms); each is a step, and a step in a feedback, a gain or a resonance
/// is a click. Ten milliseconds takes the edge off the largest step there is
/// (a scene that starts with the argument at its other end) and is still
/// short of what a hand or a bar can tell from at once.
fn arg_coeff() -> f32 {
    1.0 - crate::math::exp(-(ARG_STEP as f32) / (0.010 * SAMPLE_RATE))
}

/// One argument of one node on its way to a value.
#[derive(Clone, Copy, Debug)]
pub struct ArgMove {
    pub node: usize,
    pub arg: &'static str,
    pub now: f32,
    pub to: f32,
    /// What the text gives it: where it set out from the first time.
    home: f32,
    /// How near is there: a thousandth of the way it set out to go.
    near: f32,
}

impl ArgMove {
    pub fn new(node: usize, arg: &'static str, now: f32) -> Self {
        Self { node, arg, now, to: now, home: now, near: 0.0 }
    }

    pub fn aim(&mut self, to: f32) {
        if to != self.to {
            self.to = to;
            self.near = crate::math::abs(to - self.now) * 1.0e-3;
        }
    }

    #[inline]
    pub fn moving(&self) -> bool {
        self.now != self.to
    }

    /// One step nearer; the value it is at now.
    #[inline]
    pub fn step(&mut self, coeff: f32) -> f32 {
        let d = self.to - self.now;
        let next = self.now + d * coeff;
        // There when within a thousandth of the way it set out to go, and
        // also when a step no longer changes the number: a lane re-aims
        // every block, so its last way is tiny, and a float stops moving
        // before it is inside so small a margin. Without this the move was
        // stepped, and its node set, for the rest of the scene.
        self.now = if crate::math::abs(d) <= self.near || next == self.now { self.to } else { next };
        self.now
    }
}

/// The moves of one chain or one instrument: at most one per argument of
/// each node, kept once made so the next value sets out from where the last
/// one got to.
pub struct ArgMoves {
    moves: alloc::vec::Vec<ArgMove>,
    coeff: f32,
    /// Moves still on their way.
    live: usize,
}

impl ArgMoves {
    /// Room for every argument of `nodes` nodes, taken now.
    pub fn for_nodes(nodes: usize) -> Self {
        Self { moves: alloc::vec::Vec::with_capacity(nodes * MAX_NODE_ARGS), coeff: arg_coeff(), live: 0 }
    }

    #[inline]
    pub fn any(&self) -> bool {
        self.live > 0
    }

    /// Aim `arg` of `node` at `to`, setting out from `from()` if it has
    /// never moved. False when there is no room left, which cannot happen
    /// while no node has more than [`MAX_NODE_ARGS`]: the caller then sets
    /// the value at once.
    pub fn aim(&mut self, node: usize, arg: &'static str, to: f32, from: impl FnOnce() -> f32) -> bool {
        let at = match self.moves.iter().position(|m| m.node == node && m.arg == arg) {
            Some(at) => at,
            None if self.moves.len() < self.moves.capacity() => {
                self.moves.push(ArgMove::new(node, arg, from()));
                self.moves.len() - 1
            }
            None => return false,
        };
        self.moves[at].aim(to);
        self.count();
        true
    }

    /// `arg` of `node` at `value` now, with no way to go: a lane's value
    /// where it starts. False when there is no room to keep it (see `aim`).
    pub fn put(&mut self, node: usize, arg: &'static str, value: f32, from: impl FnOnce() -> f32) -> bool {
        if !self.aim(node, arg, value, from) {
            return false;
        }
        if let Some(m) = self.moves.iter_mut().find(|m| m.node == node && m.arg == arg) {
            m.now = value;
            m.to = value;
        }
        self.count();
        true
    }

    /// Whether `arg` of `node` has ever been moved.
    pub fn has(&self, node: usize, arg: &str) -> bool {
        self.moves.iter().any(|m| m.node == node && m.arg == arg)
    }

    fn count(&mut self) {
        self.live = self.moves.iter().filter(|m| m.moving()).count();
    }

    /// Step every move that is on its way and hand each new value over.
    #[inline]
    pub fn step(&mut self, mut set: impl FnMut(usize, &'static str, f32)) {
        let coeff = self.coeff;
        for m in self.moves.iter_mut().filter(|m| m.moving()) {
            let v = m.step(coeff);
            set(m.node, m.arg, v);
        }
        self.count();
    }

    /// What each move on its way will be `k` steps on from the next, with
    /// nothing changed: for a voice that is run through a block by itself.
    #[inline]
    pub fn at_step(&self, k: usize, mut set: impl FnMut(usize, &'static str, f32)) {
        for m in self.moves.iter().filter(|m| m.moving()) {
            let mut m = *m;
            for _ in 0..k {
                m.step(self.coeff);
            }
            set(m.node, m.arg, m.step(self.coeff));
        }
    }

    /// Aim every argument that was ever moved back at what the text gives
    /// it: a scene that starts finds the nodes as they are written, not as
    /// the lanes of the scene before left them.
    pub fn home(&mut self) {
        for m in self.moves.iter_mut() {
            let home = m.home;
            m.aim(home);
        }
        self.count();
    }

    /// Every move at its target, at once.
    pub fn settle(&mut self, mut set: impl FnMut(usize, &'static str, f32)) {
        for m in self.moves.iter_mut().filter(|m| m.moving()) {
            m.now = m.to;
            set(m.node, m.arg, m.now);
        }
        self.live = 0;
    }
}

impl NodeSpec {
    /// Where this node keeps `arg`, named as its table names it, when the
    /// value kept is the value written. `None` for an argument that is not
    /// a number that can move (a division, a count of stages, a seed), one
    /// the spec keeps in another form, or one this kind of node has not got.
    pub fn arg_slot(&mut self, arg: &str) -> Option<&mut f32> {
        // An lfo on the song's bars has no rate of its own.
        if matches!((&*self, arg), (NodeSpec::Lfo { bars, .. }, "rate") if *bars > 0.0) {
            return None;
        }
        Some(match (self, arg) {
            (
                NodeSpec::Biquad { cutoff, .. } | NodeSpec::Ladder { cutoff, .. } | NodeSpec::Svf { cutoff, .. },
                "cutoff",
            ) => cutoff,
            (
                NodeSpec::Biquad { resonance, .. }
                | NodeSpec::Ladder { resonance, .. }
                | NodeSpec::Svf { resonance, .. },
                "resonance",
            ) => resonance,
            (
                NodeSpec::Biquad { env_depth, .. }
                | NodeSpec::Ladder { env_depth, .. }
                | NodeSpec::Svf { env_depth, .. },
                "edepth",
            ) => env_depth,
            (NodeSpec::Biquad { lfo, .. } | NodeSpec::Ladder { lfo, .. } | NodeSpec::Svf { lfo, .. }, "lfo_depth") => {
                &mut lfo.depth
            }
            (NodeSpec::Svf { morph, bandpass: false, .. }, "morph") => morph,
            (NodeSpec::Svf { ring, .. }, "ring") => ring,
            (NodeSpec::Lfo { rate, .. }, "rate") => rate,
            (NodeSpec::Lfo { depth, .. }, "depth") => depth,
            (NodeSpec::Env { a, .. }, "attack") => a,
            (NodeSpec::Env { d, .. }, "decay") => d,
            (NodeSpec::Env { s, .. }, "sustain") => s,
            (NodeSpec::Env { r, .. }, "release") => r,
            (NodeSpec::Gain { amount }, "amount") => amount,
            (NodeSpec::Pan { pos }, "position") => pos,
            (NodeSpec::Saturator { drive } | NodeSpec::Clip { drive, .. }, "drive") => drive,
            (NodeSpec::TiltEq { amount }, "amount") => amount,
            (NodeSpec::ThreeBandEq { low, .. }, "low") => low,
            (NodeSpec::ThreeBandEq { mid, .. }, "mid") => mid,
            (NodeSpec::ThreeBandEq { high, .. }, "high") => high,
            (NodeSpec::ParamEq { freq, .. }, "freq") => freq,
            (NodeSpec::ParamEq { gain_db, .. }, "gain") => gain_db,
            (NodeSpec::ParamEq { q, .. }, "q") => q,
            (NodeSpec::Compressor { threshold_db, .. }, "threshold") => threshold_db,
            (NodeSpec::Compressor { ratio, .. }, "ratio") => ratio,
            (NodeSpec::Compressor { attack_ms, .. }, "attack") => attack_ms,
            (NodeSpec::Compressor { release_ms, .. }, "release") => release_ms,
            (NodeSpec::Compressor { makeup, .. }, "makeup") => makeup,
            (NodeSpec::Glue { amount, .. }, "amount") => amount,
            (NodeSpec::Glue { ratio, .. }, "ratio") => ratio,
            (NodeSpec::Glue { attack_ms, .. }, "attack") => attack_ms,
            (NodeSpec::Glue { release_ms, .. }, "release") => release_ms,
            (NodeSpec::Bitcrusher { bits, .. }, "bits") => bits,
            (NodeSpec::Bitcrusher { rate, .. }, "rate") => rate,
            (NodeSpec::Chorus { mix, .. }, "mix") => mix,
            (NodeSpec::Chorus { rate, .. }, "rate") => rate,
            (NodeSpec::Chorus { depth, .. }, "depth") => depth,
            (NodeSpec::Chorus { delay, .. }, "delay") => delay,
            (NodeSpec::Chorus { bbd, .. }, "bbd") => bbd,
            (NodeSpec::Delay { feedback, .. }, "feedback") => feedback,
            (NodeSpec::Delay { wow, .. }, "wow") => wow,
            (NodeSpec::Delay { flutter, .. }, "flutter") => flutter,
            (NodeSpec::Delay { damp, .. }, "damp") => damp,
            (NodeSpec::Delay { low, .. }, "low") => low,
            (NodeSpec::Delay { drive, .. }, "drive") => drive,
            (NodeSpec::Reverb { room_size }, "size") => room_size,
            (NodeSpec::Hall { size, .. }, "size") => size,
            (NodeSpec::Hall { damp, .. }, "damp") => damp,
            (NodeSpec::Hall { low, .. }, "low") => low,
            (NodeSpec::Hall { depth, .. }, "mod") => depth,
            (NodeSpec::Hall { air, .. }, "air") => air,
            (NodeSpec::Phaser { mix, .. }, "mix") => mix,
            (NodeSpec::Phaser { feedback, .. }, "feedback") => feedback,
            (NodeSpec::Phaser { depth, .. }, "depth") => depth,
            (NodeSpec::Vowel { mix, .. }, "mix") => mix,
            (NodeSpec::AutoPan { depth, .. } | NodeSpec::PanEnv { depth, .. }, "depth") => depth,
            (NodeSpec::AutoWah { sens, .. }, "sens") => sens,
            (NodeSpec::AutoWah { base, .. }, "base") => base,
            (NodeSpec::AutoWah { range, .. }, "range") => range,
            (NodeSpec::AutoWah { q, .. }, "peak") => q,
            (NodeSpec::AutoWah { wobble, .. }, "wobble") => wobble,
            _ => return None,
        })
    }

    /// The row of the node table this kind of node reads its arguments by:
    /// only for the kinds [`Self::arg_slot`] knows.
    fn table_name(&self) -> Option<&'static str> {
        Some(match self {
            NodeSpec::Biquad { .. } => "lowpass",
            NodeSpec::Ladder { .. } => "ladder",
            NodeSpec::Svf { .. } => "svf",
            NodeSpec::Lfo { .. } => "lfo",
            NodeSpec::Env { .. } => "adsr",
            NodeSpec::Gain { .. } => "gain",
            NodeSpec::Pan { .. } => "pan",
            NodeSpec::Saturator { .. } => "saturate",
            NodeSpec::Clip { .. } => "clip",
            NodeSpec::TiltEq { .. } => "tilt",
            NodeSpec::ThreeBandEq { .. } => "eq",
            NodeSpec::ParamEq { .. } => "bell",
            NodeSpec::Compressor { .. } => "compressor",
            NodeSpec::Glue { .. } => "glue",
            NodeSpec::Bitcrusher { .. } => "bitcrush",
            NodeSpec::Chorus { .. } => "chorus",
            NodeSpec::Delay { .. } => "delay",
            NodeSpec::Reverb { .. } => "reverb",
            NodeSpec::Hall { .. } => "hall",
            NodeSpec::Phaser { .. } => "phaser",
            NodeSpec::Vowel { .. } => "vowel",
            NodeSpec::AutoPan { .. } => "autopan",
            NodeSpec::PanEnv { .. } => "panenv",
            NodeSpec::AutoWah { .. } => "autowah",
            _ => return None,
        })
    }

    /// `value` held inside what the node table lets `arg` be. A lane's
    /// keyframes and a knob's range are checked when the song is compiled;
    /// this is for a value that comes from anywhere else, so that nothing
    /// asked of a node while it plays is outside what it was built for.
    pub fn arg_within(&self, arg: &str, value: f32) -> f32 {
        match self.table_name().and_then(|kind| crate::nodes::arg_at(kind, Some(arg), 0)) {
            Some(row) => crate::math::clamp(value, row.min, row.max),
            None => value,
        }
    }

    /// `arg` as this node has it now.
    pub fn arg(&self, arg: &str) -> Option<f32> {
        let mut spec = *self;
        spec.arg_slot(arg).map(|v| *v)
    }
}

impl NodeKind {
    /// [`Self::set_arg`] with nothing left to glide: a cutoff is where the
    /// spec has it from this sample on.
    pub fn put_arg(&mut self, spec: &NodeSpec, arg: &str) -> bool {
        let set = self.set_arg(spec, arg);
        if let (true, "cutoff", Some(cutoff)) = (set, arg, spec.arg("cutoff")) {
            self.set_named("cutoff", cutoff);
        }
        set
    }

    /// Take `arg` from `spec`, the spec this node was made from with that
    /// argument already at its new value, without touching anything the node
    /// is holding: no line is cleared, no envelope struck again. False when
    /// the node keeps nothing for it (a kind that is made again from its
    /// spec on every note has only the spec to change).
    ///
    /// A filter's cutoff glides there by itself, along the octaves, as it
    /// does for a knob on the master.
    pub fn set_arg(&mut self, spec: &NodeSpec, arg: &str) -> bool {
        match (self, *spec, arg) {
            (NodeKind::Biquad(m), NodeSpec::Biquad { cutoff, .. }, "cutoff") => m.glide_to = cutoff.max(1.0),
            (NodeKind::Ladder(m), NodeSpec::Ladder { cutoff, .. }, "cutoff") => m.glide_to = cutoff.max(1.0),
            (NodeKind::Svf(m), NodeSpec::Svf { cutoff, .. }, "cutoff") => m.glide_to = cutoff.max(1.0),
            (NodeKind::Biquad(m), NodeSpec::Biquad { resonance, .. }, "resonance") => {
                m.filter.set_q(resonance);
                m.filter_r.set_q(resonance);
            }
            (NodeKind::Ladder(m), NodeSpec::Ladder { resonance, .. }, "resonance") => {
                m.filter.set_q(resonance);
                m.filter_r.set_q(resonance);
            }
            (NodeKind::Svf(m), NodeSpec::Svf { resonance, .. }, "resonance") => {
                m.filter.set_q(resonance);
                m.filter_r.set_q(resonance);
            }
            (NodeKind::Biquad(m), NodeSpec::Biquad { env_depth, .. }, "edepth") => m.env_depth = env_depth,
            (NodeKind::Ladder(m), NodeSpec::Ladder { env_depth, .. }, "edepth") => m.env_depth = env_depth,
            (NodeKind::Svf(m), NodeSpec::Svf { env_depth, .. }, "edepth") => m.env_depth = env_depth,
            (NodeKind::Biquad(m), NodeSpec::Biquad { lfo, .. }, "lfo_depth") => m.lfo_depth = lfo.depth,
            (NodeKind::Ladder(m), NodeSpec::Ladder { lfo, .. }, "lfo_depth") => m.lfo_depth = lfo.depth,
            (NodeKind::Svf(m), NodeSpec::Svf { lfo, .. }, "lfo_depth") => m.lfo_depth = lfo.depth,
            (NodeKind::Svf(m), NodeSpec::Svf { morph, bandpass: false, .. }, "morph") => m.morph = morph,
            (NodeKind::Svf(m), NodeSpec::Svf { ring, .. }, "ring") => {
                m.filter.set_ring(ring * 0.001);
                m.filter_r.set_ring(ring * 0.001);
            }
            (NodeKind::Lfo(l), NodeSpec::Lfo { rate, .. }, "rate") => l.set_rate(rate),
            (NodeKind::Lfo(l), NodeSpec::Lfo { depth, .. }, "depth") => l.set_depth(depth),
            (NodeKind::BarLfo(l), NodeSpec::Lfo { depth, .. }, "depth") => l.set_depth(depth),
            (NodeKind::Env(e), NodeSpec::Env { a, d, s, r }, "attack" | "decay" | "sustain" | "release") => {
                e.set_adsr_long(a, d, s, r)
            }
            (NodeKind::Gain(g), NodeSpec::Gain { amount }, "amount") => *g = amount,
            (NodeKind::SwungGain { amount: g, .. }, NodeSpec::Gain { amount }, "amount") => *g = amount,
            (NodeKind::Pan { pos: p, .. }, NodeSpec::Pan { pos }, "position") => *p = pos,
            (NodeKind::Saturator(s), NodeSpec::Saturator { drive }, "drive") => s.set_drive(drive),
            (NodeKind::Clip(c), NodeSpec::Clip { drive, .. }, "drive") => c.set_drive(drive),
            (NodeKind::TiltEq(eq), NodeSpec::TiltEq { amount }, "amount") => eq.set_tilt(amount),
            (NodeKind::ThreeBandEq(eq), NodeSpec::ThreeBandEq { low, .. }, "low") => eq.set_low(low),
            (NodeKind::ThreeBandEq(eq), NodeSpec::ThreeBandEq { mid, .. }, "mid") => eq.set_mid(mid),
            (NodeKind::ThreeBandEq(eq), NodeSpec::ThreeBandEq { high, .. }, "high") => eq.set_high(high),
            (NodeKind::ParamEq(eq), NodeSpec::ParamEq { freq, .. }, "freq") => eq.set_freq(freq),
            (NodeKind::ParamEq(eq), NodeSpec::ParamEq { gain_db, .. }, "gain") => eq.set_gain(gain_db),
            (NodeKind::ParamEq(eq), NodeSpec::ParamEq { q, .. }, "q") => eq.set_q(q),
            (NodeKind::Compressor(c), NodeSpec::Compressor { threshold_db, .. }, "threshold") => {
                c.set_threshold(threshold_db)
            }
            (NodeKind::Compressor(c), NodeSpec::Compressor { ratio, .. }, "ratio") => c.set_ratio(ratio),
            (NodeKind::Compressor(c), NodeSpec::Compressor { attack_ms, .. }, "attack") => c.set_attack(attack_ms),
            (NodeKind::Compressor(c), NodeSpec::Compressor { release_ms, .. }, "release") => c.set_release(release_ms),
            (NodeKind::Compressor(c), NodeSpec::Compressor { makeup, .. }, "makeup") => c.set_makeup(makeup),
            (NodeKind::Glue(g), NodeSpec::Glue { amount, .. }, "amount") => g.set_amount(amount),
            (NodeKind::Glue(g), NodeSpec::Glue { ratio, .. }, "ratio") => g.set_ratio(ratio),
            (NodeKind::Glue(g), NodeSpec::Glue { attack_ms, .. }, "attack") => g.set_attack(attack_ms),
            (NodeKind::Glue(g), NodeSpec::Glue { release_ms, .. }, "release") => g.set_release(release_ms),
            (NodeKind::Bitcrusher(b), NodeSpec::Bitcrusher { bits, .. }, "bits") => b.set_bit_depth(bits),
            (NodeKind::Bitcrusher(b), NodeSpec::Bitcrusher { rate, .. }, "rate") => b.set_rate_reduce(rate),
            (NodeKind::Chorus(c), NodeSpec::Chorus { mix, .. }, "mix") => c.set_mix(mix),
            (NodeKind::Chorus(c), NodeSpec::Chorus { rate, .. }, "rate") => c.set_rate(rate),
            (NodeKind::Chorus(c), NodeSpec::Chorus { depth, .. }, "depth") => c.set_depth_ms(depth),
            (NodeKind::Chorus(c), NodeSpec::Chorus { delay, .. }, "delay") => c.set_delay_ms(delay),
            (NodeKind::Chorus(c), NodeSpec::Chorus { bbd, .. }, "bbd") => c.set_bbd(bbd),
            (NodeKind::Delay(d), NodeSpec::Delay { feedback, .. }, "feedback") => d.set_feedback(feedback),
            (NodeKind::Delay(d), NodeSpec::Delay { wow, .. }, "wow") => d.set_wow(wow),
            (NodeKind::Delay(d), NodeSpec::Delay { flutter, .. }, "flutter") => d.set_flutter(flutter),
            (NodeKind::Delay(d), NodeSpec::Delay { damp, .. }, "damp") => d.set_damp(damp),
            (NodeKind::Delay(d), NodeSpec::Delay { low, .. }, "low") => d.set_low(low),
            (NodeKind::Delay(d), NodeSpec::Delay { drive, .. }, "drive") => d.set_drive(drive),
            (NodeKind::Reverb(r), NodeSpec::Reverb { room_size }, "size") => r.set_room_size(room_size),
            (NodeKind::Hall(h), NodeSpec::Hall { size, .. }, "size") => h.set_room_size(size),
            (NodeKind::Hall(h), NodeSpec::Hall { damp, .. }, "damp") => h.set_damping(damp),
            (NodeKind::Hall(h), NodeSpec::Hall { low, .. }, "low") => h.set_low(low),
            (NodeKind::Hall(h), NodeSpec::Hall { depth, .. }, "mod") => h.set_mod(depth),
            (NodeKind::Hall(h), NodeSpec::Hall { air, .. }, "air") => h.set_air(air),
            (NodeKind::Phaser(p), NodeSpec::Phaser { mix, .. }, "mix") => p.set_mix(mix),
            (NodeKind::Phaser(p), NodeSpec::Phaser { feedback, .. }, "feedback") => p.set_feedback(feedback),
            (NodeKind::Phaser(p), NodeSpec::Phaser { depth, .. }, "depth") => p.set_depth(depth),
            (NodeKind::Vowel(v), NodeSpec::Vowel { mix, .. }, "mix") => v.set_mix(mix),
            (NodeKind::AutoPan { depth: d, .. }, NodeSpec::AutoPan { depth, .. }, "depth") => *d = depth,
            (NodeKind::PanEnv { depth: d, .. }, NodeSpec::PanEnv { depth, .. }, "depth") => *d = depth,
            (NodeKind::AutoWah { sens: v, .. }, NodeSpec::AutoWah { sens, .. }, "sens") => *v = sens,
            (NodeKind::AutoWah { base: v, .. }, NodeSpec::AutoWah { base, .. }, "base") => *v = base,
            (NodeKind::AutoWah { range: v, .. }, NodeSpec::AutoWah { range, .. }, "range") => *v = range,
            (NodeKind::AutoWah { q: v, .. }, NodeSpec::AutoWah { q, .. }, "peak") => *v = q,
            (NodeKind::AutoWah { wobble: v, .. }, NodeSpec::AutoWah { wobble, .. }, "wobble") => *v = wobble,
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_arrives_and_stops() {
        let mut moves = ArgMoves::for_nodes(1);
        assert!(moves.aim(0, "feedback", 0.9, || 0.1));
        assert!(moves.any());
        let mut last = 0.1;
        let mut steps = 0;
        while moves.any() {
            moves.step(|_, _, v| {
                assert!(v > last && v <= 0.9, "{v} after {last}");
                last = v;
            });
            steps += 1;
            assert!(steps < 10_000);
        }
        assert_eq!(last, 0.9);
        // 6.9 time constants of 10 ms to a thousandth of the way.
        let ms = steps as f32 * ARG_STEP as f32 / SAMPLE_RATE * 1000.0;
        assert!((60.0..80.0).contains(&ms), "{ms} ms");
        // The next one sets out from there, downwards.
        assert!(moves.aim(0, "feedback", 0.2, || unreachable!()));
        moves.step(|_, _, v| assert!(v < 0.9 && v > 0.2));
    }

    /// A lane re-aims every block, a little further each time, and stops:
    /// the move arrives and is left alone. (Its margin was a thousandth of
    /// the last small way, less than a float can close, and the move was
    /// stepped for ever, its node set every 8 samples to the end of the
    /// scene.)
    #[test]
    fn a_move_a_lane_led_arrives_when_the_lane_stops() {
        for (from, to) in [(300.0f32, 4000.0f32), (0.2, 0.92), (900.0, 901.0)] {
            let mut moves = ArgMoves::for_nodes(1);
            let blocks = if to - from == 1.0 { 1 } else { 5000 };
            for b in 1..=blocks {
                assert!(moves.aim(0, "x", from + (to - from) * b as f32 / blocks as f32, || from));
                for _ in 0..crate::BLOCK_SIZE / ARG_STEP {
                    moves.step(|_, _, _| {});
                }
            }
            let mut last = from;
            let mut steps = 0;
            while moves.any() {
                moves.step(|_, _, v| last = v);
                steps += 1;
                assert!(steps < 5000, "{from} to {to}: still moving, at {last}");
            }
            assert_eq!(last, to, "{from} to {to}");
        }
    }

    #[test]
    fn a_full_list_says_so_and_never_grows() {
        let mut moves = ArgMoves::for_nodes(1);
        const NAMES: [&str; MAX_NODE_ARGS + 1] = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
        for name in &NAMES[..MAX_NODE_ARGS] {
            assert!(moves.aim(0, name, 1.0, || 0.0));
        }
        let room = moves.moves.capacity();
        assert!(!moves.aim(0, NAMES[MAX_NODE_ARGS], 1.0, || 0.0));
        assert_eq!(moves.moves.capacity(), room);
    }
}
