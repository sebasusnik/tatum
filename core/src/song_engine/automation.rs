//! Automation lanes: `auto` targets resolved once when a scene starts, and
//! evaluated once per period (see `mix.rs`) while it plays.
//!
//! A song without scenes has its lanes at the top level, each `over` its own
//! number of bars. They have no scene to span, so they are counted from the
//! step the engine started on (`lane_origin`): bar 0 for a render, the swap
//! bar for an engine that took over from another, which is what makes a set
//! step's build start on the step's own first bar. Past its length a lane
//! holds its last value for as long as the text keeps looping.

use super::track::MAX_TRACK_LEVEL;
use super::SongEngine;

/// The longest name in the parameter registry is 13 bytes; this leaves room.
/// `inline_name_holds_every_registry_param` keeps that true as params are added.
pub const INLINE_NAME_CAP: usize = 24;

/// A parameter name stored inline. Automation targets are resolved when a scene
/// starts, which happens on the audio thread, where a `String` would allocate.
#[derive(Clone, Copy)]
pub(super) struct InlineName {
    bytes: [u8; INLINE_NAME_CAP],
    len: u8,
}

impl InlineName {
    /// `None` when the name does not fit. No registry name is that long.
    pub(super) fn new(s: &str) -> Option<Self> {
        let src = s.as_bytes();
        if src.len() > INLINE_NAME_CAP {
            return None;
        }
        let mut bytes = [0u8; INLINE_NAME_CAP];
        bytes[..src.len()].copy_from_slice(src);
        Some(Self { bytes, len: src.len() as u8 })
    }

    pub(super) fn as_str(&self) -> &str {
        // Always built from a &str, so the prefix is valid UTF-8.
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }
}

/// A running automation lane. The keyframes stay where they were compiled,
/// in a scene or in the song's top-level lanes, and the lane points back at
/// them rather than copying: starting one happens on the audio thread.
pub(super) struct ActiveAutomation {
    pub(super) target: AutoTarget,
    pub(super) source: LaneSource,
}

pub(super) enum LaneSource {
    /// `scenes[scene].automations[lane]`, over the scene.
    Scene { scene: usize, lane: usize },
    /// `lanes[lane]`, over its own `over N` bars from `lane_origin`.
    Top { lane: usize },
}

/// Resolved automation target.
pub(super) enum AutoTarget {
    InstrumentParam {
        instrument_idx: usize,
        param_name: InlineName,
    },
    MasterParam {
        param_name: InlineName,
    },
    /// `master <node> <param>`: the named node, resolved to its position.
    MasterNodeParam {
        node_idx: usize,
        param_name: InlineName,
    },
    TrackLevel {
        track_idx: usize,
    },
    /// Dry/wet of one named node in a track's insert chain, resolved to its
    /// position at compile time so the audio thread never looks up a name.
    TrackNodeWet {
        track_idx: usize,
        node_idx: usize,
    },
    ReverbMix,
    DelayMix,
    ReverbFreeze,
}

/// Where a lane's value lands, which says when in a period it is worked
/// out. Both read the clock as it stands when the period ends, which is
/// where a whole block has always read it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Reach {
    /// An instrument, or a node of a track's chain: both have run by the
    /// time a period's lanes are read, so the value is theirs from the top
    /// of the next period, and that is where it is worked out.
    Sources,
    /// The mix that follows in the same period -- a track's level, the
    /// sends, the master chain: worked out in the period's first part, for
    /// the clock as it will stand at the period's end.
    Mix,
}

impl AutoTarget {
    fn reach(&self) -> Reach {
        match self {
            AutoTarget::InstrumentParam { .. } | AutoTarget::TrackNodeWet { .. } => Reach::Sources,
            _ => Reach::Mix,
        }
    }
}

impl SongEngine {
    /// How long the step after `step - 1` lasts: its swing, and the jitter
    /// `humanize timing` draws for it from `rng`.
    pub(super) fn step_duration(&self, step: usize, rng: &mut crate::rng::Rng) -> f32 {
        let mut duration = self.effective_step_samples(step);
        // Apply timing humanization as micro-offset on step duration
        if self.humanize_timing > 0.0 {
            let max_offset = self.samples_per_step * 0.04; // max ±4% of step
            let offset = rng.next_bipolar() * self.humanize_timing * max_offset;
            duration += offset;
        }
        duration
    }

    /// Resolve an automation target string to an AutoTarget.
    pub(super) fn resolve_auto_target(&self, target: &str) -> Option<AutoTarget> {
        match target {
            "reverb_mix" => Some(AutoTarget::ReverbMix),
            "reverb_freeze" => Some(AutoTarget::ReverbFreeze),
            "delay_mix" => Some(AutoTarget::DelayMix),
            _ => {
                // Check for "instrument.param" or "track.level"
                if let Some(dot_pos) = target.find('.') {
                    let name = &target[..dot_pos];
                    let param = &target[dot_pos + 1..];

                    if name == "master" {
                        if let Some((label, p)) = param.split_once('.') {
                            let node_idx = self
                                .master_labels
                                .iter()
                                .position(|l| l.as_ref().is_some_and(|l| l.as_str() == label))?;
                            return InlineName::new(p)
                                .map(|param_name| AutoTarget::MasterNodeParam { node_idx, param_name });
                        }
                        return InlineName::new(param).map(|param_name| AutoTarget::MasterParam { param_name });
                    }

                    // `<track>.<node> wet`: two dots, because the node is
                    // named inside a track. Resolved to a position here, once,
                    // so the audio thread never compares a string.
                    if let Some(inner) = param.strip_suffix(".wet") {
                        if let Some(ti) = self.track_names.iter().position(|n| n == name) {
                            if let Some(ni) = self.tracks[ti]
                                .fx_labels
                                .iter()
                                .position(|l| l.as_ref().is_some_and(|l| l.as_str() == inner))
                            {
                                return Some(AutoTarget::TrackNodeWet { track_idx: ti, node_idx: ni });
                            }
                        }
                    }

                    if param == "level" {
                        // `<track> level` by track name, else by the instrument a track uses
                        let track_idx = self.track_names.iter().position(|n| n == name).or_else(|| {
                            self.instrument_names.iter().position(|n| n == name).and_then(|inst_idx| {
                                self.tracks.iter().position(|t| t.instrument_idx == inst_idx && t.active)
                            })
                        });
                        if let Some(ti) = track_idx {
                            return Some(AutoTarget::TrackLevel { track_idx: ti });
                        }
                    }

                    // Try as instrument.param
                    if let Some(inst_idx) = self.instrument_names.iter().position(|n| n == name) {
                        return InlineName::new(param)
                            .map(|param_name| AutoTarget::InstrumentParam { instrument_idx: inst_idx, param_name });
                    }
                }
                None
            }
        }
    }

    /// Resolve the top-level lanes and start them. Called where the engine
    /// starts, which may be on the audio thread: the list reuses its capacity.
    pub(super) fn start_lanes(&mut self) {
        let mut active = core::mem::take(&mut self.active_automations);
        active.clear();
        for lane in 0..self.lanes.len() {
            if let Some(target) = self.resolve_auto_target(&self.lanes[lane].target) {
                active.push(ActiveAutomation { target, source: LaneSource::Top { lane } });
            }
        }
        self.active_automations = active;
    }

    /// Automation, evaluated once per period. It used to run in `advance_step`,
    /// which meant a sweep moved in sixteenth-note stairs: eight jumps a second
    /// on a resonant filter, which is heard as steps rather than a sweep.
    ///
    /// Only the lanes that land in `reach`, and for the clock as it will
    /// stand `ahead` samples from now: the step clock is run that far on
    /// paper, the same additions and the same draws the render loop makes,
    /// so a part of a period reads the value the whole period would. A
    /// scene never changes inside a period, so nothing else can move.
    pub(super) fn apply_automation(&mut self, reach: Reach, ahead: usize) {
        if self.active_automations.is_empty() {
            return;
        }
        let (mut counter, mut duration) = (self.sample_counter, self.current_step_duration);
        let (mut scene_step, mut global_step, mut origin) = (self.scene_step, self.global_step, self.lane_origin);
        if ahead > 0 {
            let mut rng = crate::rng::Rng::from_state(self.timing_rng.state());
            for _ in 0..ahead {
                counter += 1.0;
                if counter >= duration {
                    counter -= duration;
                    // What `advance_step` does to the counters the lanes read.
                    if let Some((o, s)) = self.loop_wraps_to(global_step) {
                        (origin, scene_step) = (o, s);
                    }
                    scene_step += 1;
                    global_step += 1;
                    duration = self.step_duration(global_step, &mut rng);
                }
            }
        }
        let within_step = if duration > 0.0 { (counter / duration).clamp(0.0, 1.0) } else { 0.0 };
        let scene_progress = if self.scene_total_steps > 0 {
            Some(((scene_step as f32 + within_step) / self.scene_total_steps as f32).clamp(0.0, 1.0))
        } else {
            None
        };
        // Steps played since the lanes started. `global_step` is the next
        // step to fire, so while step `k` sounds it reads `k + 1`; before the
        // first one fires (an engine waiting on a swap's bar line) nothing
        // has elapsed.
        let top_elapsed = match global_step.checked_sub(origin + 1) {
            Some(steps) => steps as f32 + within_step,
            None => 0.0,
        };
        let lanes = core::mem::take(&mut self.active_automations);
        for auto_lane in &lanes {
            if auto_lane.target.reach() != reach || self.holds_auto(&auto_lane.target) {
                continue;
            }
            let (keyframes, progress) = match auto_lane.source {
                LaneSource::Scene { scene, lane } => match scene_progress {
                    Some(p) => (&self.scenes[scene].automations[lane].keyframes, p),
                    None => continue,
                },
                LaneSource::Top { lane } => {
                    let l = &self.lanes[lane];
                    let steps = (l.over.unwrap_or(1).max(1) as usize * self.steps_per_bar).max(1);
                    (&l.keyframes, (top_elapsed / steps as f32).clamp(0.0, 1.0))
                }
            };
            let value = interpolate_automation(keyframes, progress);
            match &auto_lane.target {
                AutoTarget::InstrumentParam { instrument_idx, param_name } => {
                    // `auto cloud cutoff` means the module, so it reaches every
                    // copy of it — one per track that named it.
                    if *instrument_idx < self.instruments.len() {
                        let names = &self.instrument_names;
                        for (i, inst) in self.instruments.iter_mut().enumerate() {
                            let same = match (names.get(*instrument_idx), names.get(i)) {
                                (Some(a), Some(b)) => a == b,
                                _ => i == *instrument_idx,
                            };
                            if same {
                                inst.set_param_by_name(param_name.as_str(), value);
                            }
                        }
                    }
                }
                AutoTarget::MasterParam { param_name } => {
                    self.master_fx.set_param(param_name.as_str(), value);
                }
                AutoTarget::MasterNodeParam { node_idx, param_name } => {
                    self.master_fx.set_node_param(*node_idx, param_name.as_str(), value);
                }
                AutoTarget::TrackNodeWet { track_idx, node_idx } => {
                    if let Some(t) = self.tracks.get_mut(*track_idx) {
                        t.insert_fx.set_wet(*node_idx, value);
                    }
                }
                AutoTarget::TrackLevel { track_idx } => {
                    // Heard in this period's mix; the track's level, which
                    // the step clock reads, from the top of the next one.
                    if *track_idx < self.tracks.len() {
                        self.tracks[*track_idx].level_due = Some(value.clamp(0.0, MAX_TRACK_LEVEL));
                    }
                }
                AutoTarget::ReverbMix => self.reverb_wet_level = value,
                AutoTarget::ReverbFreeze => {
                    self.freeze_set = value >= 0.5;
                    self.apply_freeze();
                }
                AutoTarget::DelayMix => self.delay_wet_level = value,
            }
        }
        self.active_automations = lanes;
    }
}

/// Interpolate automation keyframes at a given progress (0.0 - 1.0).
///
/// The keyframes are spaced evenly over the scene and joined by straight
/// lines: two are a ramp, three a triangle peaking at the midpoint, and more
/// draw a curve, so `a > a > b > b` holds, rises through the middle half and
/// holds again. The parser has always taken any number; the engine used to
/// play a lane of four or more as its first value, flat.
fn interpolate_automation(keyframes: &[f32], progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    match keyframes.len() {
        0 => 0.0,
        1 => keyframes[0],
        n => {
            let pos = p * (n - 1) as f32;
            let i = (pos as usize).min(n - 2);
            let t = pos - i as f32;
            keyframes[i] + (keyframes[i + 1] - keyframes[i]) * t
        }
    }
}

#[cfg(test)]
mod tests {
    use super::interpolate_automation;

    #[test]
    fn two_and_three_keyframes_are_a_ramp_and_a_triangle() {
        assert_eq!(interpolate_automation(&[0.2, 0.6], 0.25), 0.2 + 0.4 * 0.25);
        assert_eq!(interpolate_automation(&[0.0, 1.0, 0.0], 0.5), 1.0);
        assert_eq!(interpolate_automation(&[0.0, 1.0, 0.0], 0.75), 0.5);
    }

    #[test]
    fn more_keyframes_draw_a_curve() {
        let lane = [0.1, 0.1, 0.9, 0.9, 0.3];
        assert_eq!(interpolate_automation(&lane, 0.0), 0.1);
        assert_eq!(interpolate_automation(&lane, 0.2), 0.1);
        assert!((interpolate_automation(&lane, 0.375) - 0.5).abs() < 1e-6);
        assert_eq!(interpolate_automation(&lane, 0.6), 0.9);
        assert_eq!(interpolate_automation(&lane, 1.0), 0.3);
    }
}
