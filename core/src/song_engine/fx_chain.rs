//! A chain of effects in series, with a dry/wet per node: what a track's
//! inserts, a bus, the master and the send returns are all made of.

use alloc::vec::Vec;

use crate::graph::node::{ChainStep, NodeKind, NodeSpec};
use crate::graph::reach::{ArgMoves, ARG_STEP};

/// How far a wet moves in a sample: across its whole travel in 10 ms.
const WET_STEP: f32 = 1.0 / (0.010 * crate::SAMPLE_RATE);

/// How far a shaper's dry side moves in a sample between the sound itself
/// and its late copy: all the way in 5 ms. See `FxChain::late`.
const LATE_STEP: f32 = 1.0 / (0.005 * crate::SAMPLE_RATE);

/// How long a shaper's wet has to rest at nothing before its dry side
/// starts back to the sound itself: a quarter of a second, in samples. Each
/// crossing is a blend of the sound with a copy a few samples late, a notch
/// in the top for as long as it lasts (22 dB down at 6.4 kHz at its middle),
/// and a wet that only touches nothing, a knob jittering between its two
/// lowest values or an `auto` that grazes zero, crossed again every time: a
/// 6.4 kHz sine 3 dB down on average with the wet turned on and off every
/// 5 ms. Until the rest is over the node runs on with no wet, in step.
const LATE_REST: u32 = (0.25 * crate::SAMPLE_RATE) as u32;

/// FX chain processing helper: a chain of NodeKind applied in series.
pub(super) struct FxChain {
    pub(super) nodes: Vec<NodeKind>,
    /// What each node was made from, as written: how `keep` tells whether
    /// the nodes in front of a `glue` are the ones the old chain had there,
    /// or those but for a `gain`.
    /// (A `glue` is also told what enters the chain, sample by sample: see
    /// `Glue::hear`.)
    steps: Vec<ChainStep>,
    /// Dry/wet per node. 0 bypasses: the node is not processed at all, which
    /// is what makes a rig of switched-off effects free rather than merely
    /// silent. Kept beside the nodes rather than inside them so every node
    /// type gets it without knowing about it.
    wet: Vec<f32>,
    /// Where each wet is going: a knob or the wheel sets this, and `wet`
    /// follows it over a few milliseconds, so a fast sweep does not step.
    target: Vec<f32>,
    /// True while a node is bypassed, so entering bypass can clear it once.
    /// Without this a delay or reverb resumes with whatever it was holding
    /// when it was switched out, which arrives as a stale burst.
    bypassed: Vec<bool>,
    /// For a node that is a few samples late (`saturate`, `clip`: they run
    /// at four times the rate): how much of the dry side of its blend is the
    /// late copy of the sound, 0 to 1. At any wet above nothing the dry side
    /// has to be that copy whole, or the two comb; bypassed, the sound passes
    /// as it is. So this crosses from one to the other over 5 ms as the node
    /// leaves bypass, and back before it enters it, by time and not by how
    /// much wet there is: a wet held at 1% is as much in step as one at 50%.
    /// (It used to follow the wet, all the way at 2%: a knob resting under
    /// that left the track through a comb, 39 dB down at 6.4 kHz at 1%.)
    /// 0 for every other kind of node, always.
    late: Vec<f32>,
    /// For the same nodes: how many samples the wet has been at nothing with
    /// the dry side still the late copy. See `LATE_REST`.
    rested: Vec<u32>,
    /// For a node that is late by more than a few samples (a `tape`: see
    /// `NodeKind::latency`): above 0 while it comes out of bypass. It was
    /// cleared going in, so for as long as it is late nothing comes out of
    /// it, wet or dry: it is run that long with the sound passing as it is
    /// (counted down to 1), then its dry side crosses to the late copy, and
    /// only then (0) does the wet start up. Without this the crossing was to
    /// a line still empty, and the sound arrived in it as a step.
    /// 0 for every other kind of node, always.
    arming: Vec<u32>,
    /// Each node's spec with its arguments where a lane or a knob has them
    /// now. `steps` stays what was written: that is what `keep` compares.
    live: Vec<NodeSpec>,
    /// The arguments on their way somewhere: see `move_arg`.
    moves: ArgMoves,
    /// Samples since the moves last stepped.
    since: usize,
}

impl FxChain {
    /// `slowest_bpm` is the song's slowest tempo: where a delay's division
    /// is taken until the engine tells the chain its tempo. It sizes nothing:
    /// a chain delay's line is the same length in every song.
    pub(super) fn new(steps: &[ChainStep], slowest_bpm: f32) -> Self {
        let nodes = steps.iter().map(|s| s.spec.instantiate_in_chain(slowest_bpm)).collect();
        let wet: Vec<f32> = steps.iter().map(|s| s.wet).collect();
        let bypassed = steps.iter().map(|s| s.wet <= 0.0).collect();
        let nodes: Vec<NodeKind> = nodes;
        // A node that starts with some wet starts in step: there is no sound
        // yet for its dry side to cross over.
        let late = nodes.iter().zip(&wet).map(|(n, w)| if n.is_late() && *w > 0.0 { 1.0 } else { 0.0 }).collect();
        let rested = alloc::vec![0; nodes.len()];
        let arming = alloc::vec![0; nodes.len()];
        let live = steps.iter().map(|s| s.spec).collect();
        let moves = ArgMoves::for_nodes(steps.len());
        Self {
            nodes,
            steps: steps.to_vec(),
            target: wet.clone(),
            wet,
            bypassed,
            late,
            rested,
            arming,
            live,
            moves,
            since: 0,
        }
    }

    /// Take `arg` of the node at `idx` to `value`, over a few milliseconds
    /// (`graph::reach`): what an `auto` lane and a knob both do to an
    /// argument of a chain node. False if there is no such node, or it has
    /// no such argument: nothing is touched then.
    pub(super) fn move_arg(&mut self, idx: usize, arg: &'static str, value: f32) -> bool {
        let (Some(spec), Some(node)) = (self.live.get_mut(idx), self.nodes.get_mut(idx)) else { return false };
        let Some(from) = spec.arg(arg) else { return false };
        let value = spec.arg_within(arg, value);
        // With no room left to keep a move in (there always is: see
        // `MAX_NODE_ARGS`), the value is set as it comes.
        if !self.moves.aim(idx, arg, value, || from) {
            if let Some(slot) = spec.arg_slot(arg) {
                *slot = value;
            }
            node.set_arg(spec, arg);
        }
        true
    }

    /// `arg` of the node at `idx` at `value` from this sample on: where a
    /// lane starts. False as [`Self::move_arg`].
    pub(super) fn put_arg(&mut self, idx: usize, arg: &'static str, value: f32) -> bool {
        let (Some(spec), Some(node)) = (self.live.get_mut(idx), self.nodes.get_mut(idx)) else { return false };
        let Some(from) = spec.arg(arg) else { return false };
        let value = spec.arg_within(arg, value);
        self.moves.put(idx, arg, value, || from);
        if let Some(slot) = spec.arg_slot(arg) {
            *slot = value;
        }
        node.put_arg(spec, arg);
        true
    }

    /// Whether a lane or a knob has ever moved `arg` of the node at `idx`
    /// through [`Self::move_arg`].
    pub(super) fn has_moved(&self, idx: usize, arg: &str) -> bool {
        self.moves.has(idx, arg)
    }

    /// Every argument that was moved, back on its way to what is written.
    pub(super) fn home_args(&mut self) {
        self.moves.home();
    }

    /// One step of every argument on its way, onto its node.
    #[inline(never)]
    fn step_args(&mut self) {
        let (live, nodes) = (&mut self.live, &mut self.nodes);
        self.moves.step(|idx, arg, value| {
            if let (Some(spec), Some(node)) = (live.get_mut(idx), nodes.get_mut(idx)) {
                if let Some(slot) = spec.arg_slot(arg) {
                    *slot = value;
                }
                node.set_arg(spec, arg);
            }
        });
    }

    /// Set one node's dry/wet by position. Returns false if there is no such
    /// node, so a caller can tell a no-op from a real change.
    pub(super) fn set_wet(&mut self, idx: usize, value: f32) -> bool {
        let Some(slot) = self.target.get_mut(idx) else { return false };
        *slot = value.clamp(0.0, 1.0);
        // Coming out of bypass: the node was cleared going in, and the wet
        // ramps up from nothing.
        if *slot > 0.0 && self.bypassed[idx] {
            self.bypassed[idx] = false;
            self.wet[idx] = 0.0;
            self.arming[idx] = match self.nodes[idx].latency() {
                0 => 0,
                samples => samples + 1,
            };
        }
        true
    }

    /// Process a stereo pair through the chain (for master bus).
    #[inline]
    pub(super) fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mut vl = l;
        let mut vr = r;
        if self.moves.any() {
            self.since += 1;
            if self.since >= ARG_STEP {
                self.since = 0;
                self.step_args();
            }
        }
        for (i, node) in self.nodes.iter_mut().enumerate() {
            let target = self.target[i];
            if target <= 0.0 {
                self.arming[i] = 0;
            }
            let arming = self.arming[i] > 0;
            if self.wet[i] != target && !arming {
                let d = target - self.wet[i];
                self.wet[i] = if d.abs() <= WET_STEP { target } else { self.wet[i] + WET_STEP * d.signum() };
            }
            let wet = self.wet[i];
            // Bypassed: not processed at all. This is the whole point -- an
            // effect that is switched off has to cost nothing, or a rig with a
            // full chain on every voice is unaffordable. Arriving there, it
            // is cleared, so it does not resume with a stale burst.
            // A late node on its way into bypass runs on with no wet until
            // it has rested and its dry side is back on the sound itself.
            if wet <= 0.0 && self.late[i] <= 0.0 && !arming {
                if target <= 0.0 && !self.bypassed[i] {
                    node.reset();
                    self.bypassed[i] = true;
                }
                continue;
            }
            if let NodeKind::Glue(g) = node {
                g.hear(l, r);
            }
            let (wl, wr) = node.process_stereo(vl, vr);
            if self.arming[i] > 1 {
                self.arming[i] -= 1;
                continue;
            }
            if wet >= 1.0 {
                (vl, vr) = (wl, wr);
                // Fully wet there is no dry side: when the wet comes down
                // again it is the late copy from the first sample.
                if node.is_late() {
                    self.late[i] = 1.0;
                    self.rested[i] = 0;
                }
            } else {
                if let Some((ll, lr)) = node.late_dry() {
                    let by = if wet > 0.0 || arming {
                        self.rested[i] = 0;
                        self.late[i] + LATE_STEP
                    } else if self.late[i] >= 1.0 && self.rested[i] < LATE_REST {
                        // Resting: no wet, and not on its way back yet.
                        self.rested[i] += 1;
                        1.0
                    } else {
                        self.late[i] - LATE_STEP
                    };
                    let by = by.clamp(0.0, 1.0);
                    self.late[i] = by;
                    if by >= 1.0 {
                        self.arming[i] = 0;
                    }
                    // A smooth step, so the crossing has no corner at its ends.
                    let by = by * by * (3.0 - 2.0 * by);
                    (vl, vr) = (vl + (ll - vl) * by, vr + (lr - vr) * by);
                }
                vl += (wl - vl) * wet;
                vr += (wr - vr) * wet;
            }
        }
        (vl, vr)
    }

    /// After a live edit that changed this chain: its first `glue` goes on
    /// from what the first `glue` of `old` held, the second from the second,
    /// and the same for `mono`, wherever in the chain they stand now: a node
    /// written in front of the glue does not start it again.
    ///
    /// What the glue was taking and its reading of the song's level carry
    /// over, and what is done about the scale that reading is on is decided
    /// here, from what is written, wherever it can be:
    /// - everything in front of it is written as it was (the edit was
    ///   behind it, or of its own settings, or of nothing in this chain):
    ///   carried whole, nothing is measured and nothing moves;
    /// - what differs in front is a `gain` (see `gain_between`): carried
    ///   whole and put on the new scale by the ratio as written;
    /// - anything else in front was written in, taken out or turned: the
    ///   glue is told so and finds the scale by listening (`Glue::keep`).
    pub(super) fn keep(&mut self, old: &FxChain) {
        for i in 0..self.nodes.len() {
            if !self.nodes[i].keeps() {
                continue;
            }
            let kind = core::mem::discriminant(&self.nodes[i]);
            let nth = self.nodes[..i].iter().filter(|n| core::mem::discriminant(*n) == kind).count();
            let was = old.nodes.iter().enumerate().filter(|(_, n)| core::mem::discriminant(*n) == kind).nth(nth);
            if let Some((j, was)) = was {
                let (front, front_was) = (&self.steps[..i], &old.steps[..j]);
                if front == front_was {
                    self.nodes[i].keep(was, true);
                    continue;
                }
                match (&mut self.nodes[i], was, gain_between(front_was, front)) {
                    (NodeKind::Glue(g), NodeKind::Glue(o), Some(by)) => g.keep_scaled(o, by),
                    (node, _, _) => node.keep(was, false),
                }
            }
        }
    }

    pub(super) fn reset(&mut self) {
        for node in self.nodes.iter_mut() {
            node.reset();
        }
    }

    pub(super) fn set_bpm(&mut self, bpm: f32) {
        for node in self.nodes.iter_mut() {
            node.set_bpm(bpm);
        }
    }

    /// Set a named parameter on the node at `idx`. False if there is no such
    /// node, or it has no such parameter.
    pub(super) fn set_node_param(&mut self, idx: usize, name: &str, value: f32) -> bool {
        self.nodes.get_mut(idx).is_some_and(|n| n.glide_named(name, value))
    }

    /// Set a named parameter on the first node that has it.
    pub(super) fn set_param(&mut self, name: &str, value: f32) -> bool {
        self.nodes.iter_mut().any(|n| n.set_named(name, value))
    }
}

/// What a `gain` does to the sound as the chain blends it: `wet` of the way
/// from the sound to the sound times `amount`.
fn gain_of(step: &ChainStep) -> Option<f32> {
    match step.spec {
        NodeSpec::Gain { amount } => Some(1.0 + (amount - 1.0) * step.wet),
        _ => None,
    }
}

/// If the steps `now` differ from the steps `was` only by `gain`s, written
/// in, taken out or turned, with nothing between the first of them and the
/// end but nodes that do the same to a sound at any level (eqs, filters,
/// `mono`): how many times what came out of `was` comes out of `now`, in
/// amplitude. None when anything else differs, when a node that works by the
/// level stands behind the `gain` (a saturator, a compressor, a first
/// `glue`: 6 dB more into it is not 6 dB more out of it), or when either
/// side lets nothing through (`gain(0)`): no ratio to speak of.
fn gain_between(was: &[ChainStep], now: &[ChainStep]) -> Option<f32> {
    let same = was.iter().zip(now).take_while(|(a, b)| a == b).count();
    let (was, now) = (&was[same..], &now[same..]);
    let level_blind = |s: &ChainStep| {
        matches!(
            s.spec,
            NodeSpec::Gain { .. }
                | NodeSpec::Biquad { .. }
                | NodeSpec::TiltEq { .. }
                | NodeSpec::ThreeBandEq { .. }
                | NodeSpec::ParamEq { .. }
                | NodeSpec::BassMono { .. }
        )
    };
    if !was.iter().chain(now).all(level_blind) {
        return None;
    }
    if !was.iter().filter(|s| gain_of(s).is_none()).eq(now.iter().filter(|s| gain_of(s).is_none())) {
        return None;
    }
    let all = |steps: &[ChainStep]| steps.iter().filter_map(gain_of).product::<f32>();
    let by = all(now) / all(was);
    (by.is_finite() && by.abs() > 1.0e-3 && by.abs() < 1.0e3).then_some(by)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::glue::Glue;
    use crate::SAMPLE_RATE;
    use std::format;

    /// The steps of a master chain as written.
    fn steps(master: &str) -> Vec<ChainStep> {
        let src = format!(
            "tempo 126\ninstrument i {{\n  osc saw(110) > out\n}}\npattern p {{ C3 }}\ntrack t {{ play p using i out > master }}\nmaster {{ {master} }}\n"
        );
        let song = crate::dsl::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
        crate::dsl::compiler::compile(&song).unwrap_or_else(|e| panic!("{e:?}")).master.fx_chain
    }

    /// A kick every two beats at 126 BPM over a quiet bed, the same every run.
    fn sound(n: usize) -> Vec<f32> {
        let beat = (SAMPLE_RATE * 60.0 / 126.0) as usize;
        (0..n)
            .map(|i| {
                let t = (i % (2 * beat)) as f32 / SAMPLE_RATE;
                let at = i as f32 / SAMPLE_RATE;
                let kick = (core::f32::consts::TAU * (50.0 + 150.0 * (-t / 0.03).exp()) * t).sin() * (-t / 0.12).exp();
                let bed: f32 =
                    [220.0f32, 466.9, 1244.7, 2489.3].iter().map(|f| (core::f32::consts::TAU * f * at).sin()).sum();
                0.5 * kick + 0.02 * bed
            })
            .collect()
    }

    /// dB each glue of the chain is taking after each sample of `x`.
    fn taken(chain: &mut FxChain, x: &[f32]) -> Vec<Vec<f32>> {
        x.iter()
            .map(|&v| {
                chain.process_stereo(v, v);
                chain
                    .nodes
                    .iter()
                    .filter_map(|n| if let NodeKind::Glue(g) = n { Some(g.reduction_db()) } else { None })
                    .collect()
            })
            .collect()
    }

    /// The chain `now` with each glue taking over from the glue of `old` in
    /// the same place among glues by `how`, and nothing decided by the chain.
    fn kept(now: &[ChainStep], old: &FxChain, how: impl Fn(&mut Glue, &Glue)) -> FxChain {
        let mut chain = FxChain::new(now, 126.0);
        let mut olds = old.nodes.iter().filter_map(|n| if let NodeKind::Glue(g) = n { Some(g) } else { None });
        for node in chain.nodes.iter_mut() {
            if let NodeKind::Glue(g) = node {
                how(g, olds.next().unwrap());
            }
        }
        chain
    }

    fn apart(a: &[Vec<f32>], b: &[Vec<f32>]) -> f32 {
        a.iter().flatten().zip(b.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }

    const FRONT: &str =
        "in > eq(low=1.5, mid=-1.0, high=0.5) > highpass(300hz) > delay(1/16, 0.8, wet=0.5) > glue(60%)";

    /// An edit that leaves the steps in front of a glue as they were does not
    /// touch its reading of the song, whatever those steps are: behind an eq,
    /// a filter in the band, a feedback echo and a first glue, the second
    /// glue (and the first) is the glue carried whole, to the bit, sample by
    /// sample for eight seconds, when the edit is of a node behind it, of its
    /// own amount, attack and ratio, or of nothing in the chain. Nothing is
    /// measured. (Told that its input had changed, it reads its scale again
    /// on a second that is not the one before, and stands up to 1 dB from
    /// that for bars: the last assertion.)
    #[test]
    fn a_glue_with_the_same_steps_in_front_is_carried_whole() {
        let x = sound((14.3 * SAMPLE_RATE) as usize);
        let at = (6.2 * SAMPLE_RATE) as usize;
        let was = steps(&format!("{FRONT} > glue(50%) > out"));
        let mut old = FxChain::new(&was, 126.0);
        taken(&mut old, &x[..at]);
        for (what, tail) in [
            ("nothing", "glue(50%) > out"),
            ("a node behind it", "glue(50%) > highshelf(10khz, 1.5db) > gain(0.8) > out"),
            ("its own amount, attack and ratio", "glue(70%, ratio=3, attack=10ms) > out"),
        ] {
            let now = steps(&format!("{FRONT} > {tail}"));
            let mut edited = FxChain::new(&now, 126.0);
            edited.keep(&old);
            let t = taken(&mut edited, &x[at..]);
            let whole = taken(&mut kept(&now, &old, |g, o| g.keep(o, true)), &x[at..]);
            assert!(
                t.iter().flatten().fold(0.0f32, |m, v| m.max(*v)) > 1.0,
                "an edit of {what}: the glues take nothing"
            );
            assert!(t == whole, "an edit of {what}: {} dB from the glue carried whole", apart(&t, &whole));
            let told = taken(&mut kept(&now, &old, |g, o| g.keep(o, false)), &x[at..]);
            assert!(apart(&told, &whole) > 0.1, "an edit of {what}: the test would not see a glue that measured");
        }
    }

    /// A `gain` written in, taken out or turned in front of a glue, alone or
    /// with eqs and filters around it: the glue is carried whole and put on
    /// the new scale by the ratio as written, with nothing measured. It is
    /// the glue that `Glue::keep_scaled` makes, to the bit.
    ///
    /// Not so when a node that works by the level stands between the `gain`
    /// and the glue (a first glue, a saturator), nor when something else in
    /// front moved with it: then the scale is found by listening.
    #[test]
    fn a_gain_edited_in_front_of_a_glue_is_taken_as_written() {
        let x = sound((10.0 * SAMPLE_RATE) as usize);
        let at = (6.2 * SAMPLE_RATE) as usize;
        for (was, now, by) in [
            ("in > glue(50%) > out", "in > gain(0.5) > glue(50%) > out", Some(0.5)),
            ("in > gain(0.5) > glue(50%) > out", "in > glue(50%) > out", Some(2.0)),
            (
                "in > highpass(25hz) > gain(0.5) > mono(120hz) > glue(50%) > out",
                "in > highpass(25hz) > gain(0.8) > mono(120hz) > glue(50%) > out",
                Some(1.6),
            ),
            (
                "in > gain(0.5) > eq(low=1.5, mid=-1.0, high=0.5) > glue(50%) > out",
                "in > eq(low=1.5, mid=-1.0, high=0.5) > gain(0.25) > glue(50%) > out",
                Some(0.5),
            ),
            ("in > gain(0.5, wet=0.5) > glue(50%) > out", "in > gain(0.5) > glue(50%) > out", Some(0.5 / 0.75)),
            (
                "in > gain(0.5) > saturate(0.3) > glue(50%) > out",
                "in > gain(0.8) > saturate(0.3) > glue(50%) > out",
                None,
            ),
            (
                "in > gain(0.5) > highpass(25hz) > glue(50%) > out",
                "in > gain(0.8) > highpass(30hz) > glue(50%) > out",
                None,
            ),
            ("in > gain(0.5) > glue(50%) > out", "in > gain(0) > glue(50%) > out", None),
        ] {
            let (was_steps, now_steps) = (steps(was), steps(now));
            let glue = now_steps.len() - 1;
            let found = gain_between(&was_steps[..was_steps.len() - 1], &now_steps[..glue]);
            match (found, by) {
                (Some(f), Some(b)) => {
                    assert!((f / b - 1.0).abs() < 1.0e-6, "{was} to {now}: {f} times, {b} as written")
                }
                (None, None) => {}
                _ => panic!("{was} to {now}: {found:?}, {by:?} expected"),
            }
            let mut old = FxChain::new(&was_steps, 126.0);
            taken(&mut old, &x[..at]);
            let mut edited = FxChain::new(&now_steps, 126.0);
            edited.keep(&old);
            let t = taken(&mut edited, &x[at..]);
            let how = |g: &mut Glue, o: &Glue| match by {
                Some(by) => g.keep_scaled(o, by),
                None => g.keep(o, false),
            };
            let same = taken(&mut kept(&now_steps, &old, how), &x[at..]);
            assert!(t == same, "{was} to {now}: {} dB from the glue kept by {by:?}", apart(&t, &same));
        }
        // Two glues: the `gain` is in front of both, but the second has the
        // first between it and the `gain`, and listens.
        let (was, now) =
            (steps("in > glue(60%) > glue(50%) > out"), steps("in > gain(0.5) > glue(60%) > glue(50%) > out"));
        assert_eq!(gain_between(&was[..0], &now[..1]), Some(0.5));
        assert_eq!(gain_between(&was[..1], &now[..2]), None);
    }
}
