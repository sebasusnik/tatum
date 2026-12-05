//! A chain of effects in series, with a dry/wet per node: what a track's
//! inserts, a bus, the master and the send returns are all made of.

use alloc::vec::Vec;

use crate::graph::node::{ChainStep, NodeKind};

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
    /// the nodes in front of a `glue` are the ones the old chain had there.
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
        Self { nodes, steps: steps.to_vec(), target: wet.clone(), wet, bypassed, late, rested }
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
        }
        true
    }

    /// Process a stereo pair through the chain (for master bus).
    #[inline]
    pub(super) fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mut vl = l;
        let mut vr = r;
        for (i, node) in self.nodes.iter_mut().enumerate() {
            let target = self.target[i];
            if self.wet[i] != target {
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
            if wet <= 0.0 && self.late[i] <= 0.0 {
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
                    let by = if wet > 0.0 {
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
    /// over. Where everything in front of it is written as it was, as they
    /// are; behind a node that is new or was turned (a `gain`, an eq, a
    /// filter) the old reading is on another scale, and the glue is told so
    /// and finds the new one (`Glue::keep`).
    pub(super) fn keep(&mut self, old: &FxChain) {
        for i in 0..self.nodes.len() {
            if !self.nodes[i].keeps() {
                continue;
            }
            let kind = core::mem::discriminant(&self.nodes[i]);
            let nth = self.nodes[..i].iter().filter(|n| core::mem::discriminant(*n) == kind).count();
            let was = old.nodes.iter().enumerate().filter(|(_, n)| core::mem::discriminant(*n) == kind).nth(nth);
            if let Some((j, was)) = was {
                let same_input = self.steps[..i] == old.steps[..j];
                self.nodes[i].keep(was, same_input);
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
