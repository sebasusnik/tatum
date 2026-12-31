//! Changes made while the song plays, without recompiling it: levels, pan,
//! tempo, patterns, sends, module parameters, notes from outside, groove.

use super::track::HeldVariant;
use super::Place;
use crate::params::ParamId;
use crate::rng::Rng;
use crate::SAMPLE_RATE;

use super::instrument::apply_param;
use super::track::{pan_gains, seed_from_name, MAX_TRACK_LEVEL};
use super::SongEngine;

impl SongEngine {
    // ═══════════════════════════════════════════════════════
    //  Real-time track control (no recompile)
    // ═══════════════════════════════════════════════════════

    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    pub fn track_name(&self, idx: usize) -> &str {
        if idx < self.track_names.len() {
            &self.track_names[idx]
        } else {
            ""
        }
    }

    pub fn track_kind(&self, idx: usize) -> &str {
        self.tracks
            .get(idx)
            .and_then(|t| self.instruments.get(t.instrument_idx))
            .map_or("unknown", |inst| inst.kind_str())
    }

    pub fn track_level(&self, idx: usize) -> f32 {
        self.tracks.get(idx).map_or(0.0, |t| t.level)
    }

    pub fn track_pan(&self, idx: usize) -> f32 {
        self.tracks.get(idx).map_or(0.0, |t| t.pan)
    }

    // Every runtime setter ignores a value that is not a number. They are fed
    // from outside -- a knob, the browser, a MIDI map -- and `clamp` passes a
    // NaN through, which would sit in a filter's state and silence the track
    // until it is rebuilt.
    pub fn set_track_level(&mut self, idx: usize, level: f32) {
        if !level.is_finite() {
            return;
        }
        if let Some(track) = self.tracks.get_mut(idx) {
            track.level = level.clamp(0.0, MAX_TRACK_LEVEL);
        }
    }

    pub fn set_track_pan(&mut self, idx: usize, pan: f32) {
        if !pan.is_finite() {
            return;
        }
        if let Some(track) = self.tracks.get_mut(idx) {
            let p = pan.clamp(-1.0, 1.0);
            track.pan = p;
            let (l, r) = pan_gains(p);
            track.pan_l = l;
            track.pan_r = r;
        }
    }

    // ═══════════════════════════════════════════════════════
    //  Phase 2: Runtime mutations (no recompile)
    // ═══════════════════════════════════════════════════════

    pub fn set_tempo(&mut self, bpm: f32) {
        if !bpm.is_finite() {
            return;
        }
        let bpm = bpm.clamp(20.0, 999.0);
        self.tempo = bpm;
        self.beat.set_bpm(bpm, self.song_now);
        self.samples_per_step = SAMPLE_RATE * 60.0 / bpm / 4.0;
        self.current_step_duration = self.effective_step_samples(self.global_step);
        for inst in self.instruments.iter_mut() {
            inst.set_bpm(bpm);
        }
        for track in self.tracks.iter_mut() {
            if let (Some(arp), Some(cfg)) = (track.arp.as_mut(), track.arp_cfg) {
                arp.set_bpm(bpm * cfg.rate_mult);
            }
        }
        self.send_delay.set_bpm(bpm, SAMPLE_RATE);
        self.retune_fx(bpm);
    }

    /// Pattern index a track is currently playing (for tests and UI).
    pub fn track_pattern(&self, idx: usize) -> usize {
        self.tracks.get(idx).map_or(0, |t| t.pattern_idx)
    }

    /// The note a track is holding, if it is holding one: the latest of a
    /// chord. For the live screen's colours.
    pub fn track_note(&self, idx: usize) -> Option<u8> {
        self.tracks.get(idx).filter(|t| t.current_notes_count > 0).map(|t| t.current_notes[0])
    }

    /// Where a track is in the pattern it plays, as a step index into it.
    pub fn track_step(&self, idx: usize) -> usize {
        let Some(t) = self.tracks.get(idx) else { return 0 };
        let len = self.patterns.get(t.pattern_idx).map_or(1, |p| p.len().max(1));
        // The step about to play has already been counted; the one sounding
        // is the one before it.
        (t.step_in_loop() + len - 1) % len
    }

    /// Which of the patterns its `play` line goes through a track is on,
    /// counted as written: 1 on the second chord of `on Gm9 Gm9 Cm9`.
    pub fn track_alternative(&self, idx: usize) -> usize {
        let Some(t) = self.tracks.get(idx) else { return 0 };
        let Some(plan) = t.play.and_then(|p| self.plays.get(p)) else { return 0 };
        (t.loop_index % plan.alternatives.max(1) as u64) as usize
    }

    /// Whether a track whose `play` line changes loop by loop is on one of
    /// its transformed loops -- `every 4 rev` on the fourth, say -- for the
    /// live screen to light up.
    pub fn track_transformed(&self, idx: usize) -> bool {
        let Some(t) = self.tracks.get(idx) else { return false };
        let Some(plan) = t.play.and_then(|p| self.plays.get(p)) else { return false };
        let per = (plan.variants.len() / plan.alternatives.max(1)).max(1);
        plan.variants.iter().position(|&v| v == t.pattern_idx).is_some_and(|i| i % per != 0)
    }

    pub fn set_track_pattern(&mut self, track_idx: usize, pattern_idx: usize) {
        if let Some(track) = self.tracks.get_mut(track_idx) {
            if pattern_idx < self.patterns.len() {
                track.pattern_idx = pattern_idx;
                track.play = None;
                track.written = (pattern_idx, None);
                track.current_step = 0;
            }
        }
    }

    pub fn set_track_velocity(&mut self, track_idx: usize, velocity: f32) {
        if !velocity.is_finite() {
            return;
        }
        if let Some(track) = self.tracks.get_mut(track_idx) {
            track.velocity = velocity.clamp(0.0, 1.0);
        }
    }

    /// Switch one node of a track's insert chain in or out. `wet` 0 bypasses
    /// it and stops it being processed, 1 is the node alone. Returns false if
    /// there is no such track or node, so a live edit can tell a no-op from a
    /// real one. This is a fast-path edit: the node is already built, so it
    /// applies inside the bar with no swap and no voice restart.
    pub fn set_node_wet(&mut self, track_idx: usize, node_idx: usize, wet: f32) -> bool {
        if !wet.is_finite() {
            return false;
        }
        self.tracks.get_mut(track_idx).is_some_and(|t| t.insert_fx.set_wet(node_idx, wet))
    }

    /// The `as` name of each node in a track's insert chain, in chain order;
    /// `None` for a node nobody named.
    pub fn track_node_labels(&self, track_idx: usize) -> impl Iterator<Item = Option<&str>> {
        self.tracks.get(track_idx).into_iter().flat_map(|t| t.fx_labels.iter().map(|l| l.as_ref().map(|l| l.as_str())))
    }

    /// A note played from outside the pattern -- a key, a pad -- on the
    /// instrument track `track_idx` plays. A muted track does not sound it,
    /// the same as its own pattern: bring the fader up to hear what you play.
    pub fn live_note_on(&mut self, track_idx: usize, note: u8, velocity: f32) {
        if track_idx >= self.tracks.len() {
            return;
        }
        let inst = self.trigger_instrument(track_idx);
        if let Some(i) = self.instruments.get_mut(inst) {
            i.live_note_on(note, velocity.clamp(0.0, 1.0));
        }
    }

    /// Release a note played with [`Self::live_note_on`]. Reaches the
    /// instrument even on a muted track, so a note held while the fader
    /// came down still lets go.
    pub fn live_note_off(&mut self, track_idx: usize, note: u8) {
        let Some(inst) = self.tracks.get(track_idx).map(|t| t.instrument_idx) else { return };
        if let Some(i) = self.instruments.get_mut(inst) {
            i.live_note_off(note);
        }
    }

    /// Roll `note` on `track` in place of its pattern, from the next
    /// sixteenth: the three after each beat, and on the beat the kick of
    /// `kick` (track, drum note) if given. `None` stops it, and the pattern
    /// plays on from where it has got to.
    pub fn set_roll(&mut self, track: usize, roll: Option<(u8, f32)>, kick: Option<(usize, u8)>) {
        if let Some(t) = self.tracks.get_mut(track) {
            t.roll =
                roll.map(|(note, velocity)| super::track::LiveRoll { note, velocity: velocity.clamp(0.0, 1.0), kick });
        }
    }

    /// The note a track is rolling, if a key holds one.
    pub fn track_roll(&self, track: usize) -> Option<u8> {
        self.tracks.get(track).and_then(|t| t.roll).map(|r| r.note)
    }

    /// Bend instrument `inst_idx` by `ratio` of its frequency (1.0 is none).
    pub fn set_pitch_bend(&mut self, inst_idx: usize, ratio: f32) {
        if !ratio.is_finite() {
            return;
        }
        if let Some(i) = self.instruments.get_mut(inst_idx) {
            i.set_pitch_bend(ratio);
        }
    }

    /// Wet level of the global reverb return, 0..1 of what `reverb` sets up.
    /// The same value `reverb_mix =` and `auto reverb_mix` write, so a scene
    /// that sets it takes over again when it starts.
    pub fn set_reverb_mix(&mut self, mix: f32) {
        if !mix.is_finite() {
            return;
        }
        self.reverb_wet_level = mix.clamp(0.0, 1.0);
    }

    /// Wet level of the global delay return, like [`Self::set_reverb_mix`].
    pub fn set_delay_mix(&mut self, mix: f32) {
        if !mix.is_finite() {
            return;
        }
        self.delay_wet_level = mix.clamp(0.0, 1.0);
    }

    /// Hold the reverb tail: no decay and no new input while frozen.
    pub fn set_reverb_freeze(&mut self, frozen: bool) {
        self.freeze_set = frozen;
        self.apply_freeze();
    }

    pub fn set_track_gate(&mut self, track_idx: usize, gate: f32) {
        if !gate.is_finite() {
            return;
        }
        if let Some(track) = self.tracks.get_mut(track_idx) {
            track.gate = gate.clamp(0.0, 1.0);
        }
    }

    pub fn pattern_count(&self) -> usize {
        self.patterns.len()
    }

    pub fn pattern_name(&self, idx: usize) -> &str {
        self.patterns.get(idx).map_or("", |p| &p.name)
    }

    /// Set a named module parameter at runtime. Returns false if the
    /// instrument does not exist or the name is not in the registry.
    pub fn set_module_param(&mut self, inst_idx: usize, name: &str, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        match self.instruments.get_mut(inst_idx) {
            Some(inst) => inst.set_param_by_name(name, value),
            None => false,
        }
    }

    pub fn instrument_count(&self) -> usize {
        self.instruments.len()
    }

    pub fn instrument_name(&self, idx: usize) -> &str {
        self.instrument_names.get(idx).map_or("", |n| n.as_str())
    }

    pub fn instrument_index(&self, name: &str) -> Option<usize> {
        self.instrument_names.iter().position(|n| n == name)
    }

    /// The live instrument a track plays right now. With one copy per track
    /// that names a module this is not the compiled index.
    /// The note a track's patterns sound most often, over every pattern its
    /// `play` line can choose: where its register is. `None` for a track
    /// whose patterns play no notes.
    pub fn track_home_note(&self, idx: usize) -> Option<u8> {
        use crate::dsl::compiler::CompiledStep;
        let t = self.tracks.get(idx)?;
        let mut patterns = alloc::vec![t.pattern_idx];
        if let Some(plan) = t.play.and_then(|p| self.plays.get(p)) {
            patterns.extend(plan.variants.iter().copied());
        }
        let mut count = [0u32; 128];
        for p in patterns.iter().filter_map(|&i| self.patterns.get(i)) {
            for step in &p.steps {
                match *step {
                    CompiledStep::NoteOn { midi_note, velocity, .. } if velocity > 0.0 => {
                        count[midi_note as usize & 127] += 1
                    }
                    CompiledStep::Chord { notes, count: n, .. } => {
                        for c in &notes[..n as usize] {
                            count[c.midi_note as usize & 127] += 1;
                        }
                    }
                    CompiledStep::Subdiv { notes, count: n, .. } => {
                        for c in notes[..n as usize].iter().filter(|c| c.velocity > 0.0) {
                            count[c.midi_note as usize & 127] += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
        let (note, n) = count.iter().enumerate().max_by_key(|(i, n)| (**n, core::cmp::Reverse(*i)))?;
        (*n > 0).then_some(note as u8)
    }

    pub fn track_instrument(&self, idx: usize) -> Option<usize> {
        self.tracks.get(idx).map(|t| t.instrument_idx)
    }

    /// Set a parameter already resolved to a registry id. False if the
    /// instrument does not exist or the id belongs to another module kind.
    pub fn set_module_param_id(&mut self, inst_idx: usize, id: ParamId, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        match self.instruments.get_mut(inst_idx) {
            Some(inst) => apply_param(inst, id, value),
            None => false,
        }
    }

    /// Swing 0.5 (straight) ..= 0.75 (hard shuffle). Takes effect on the next step.
    pub fn set_swing(&mut self, swing: f32) {
        if !swing.is_finite() {
            return;
        }
        self.swing = swing.clamp(0.5, 0.75);
    }

    /// Put every track's random stream back to its seed. Called wherever the
    /// clock stream is reset, so a render is reproducible start to start.
    pub(super) fn reseed_tracks(&mut self) {
        for (i, t) in self.tracks.iter_mut().enumerate() {
            let name = self.track_names.get(i).map(|s| s.as_str()).unwrap_or("");
            t.rng = Rng::new(seed_from_name(name));
        }
    }

    pub fn set_humanize(&mut self, velocity: f32, timing: f32) {
        if !(velocity.is_finite() && timing.is_finite()) {
            return;
        }
        self.humanize_velocity = velocity.clamp(0.0, 1.0);
        self.humanize_timing = timing.clamp(0.0, 1.0);
    }

    /// Freeze the reverb while a pad is held. Letting go returns it to what
    /// the scene or a knob says, rather than unfreezing a scene that froze.
    pub fn set_freeze_pad(&mut self, held: bool) {
        self.freeze_pad = held;
        self.apply_freeze();
    }

    pub(super) fn apply_freeze(&mut self) {
        self.send_reverb.set_freeze(self.freeze_set || self.freeze_pad);
    }

    /// What the variant pads can have a track play, by name: what a pad line
    /// is resolved against.
    pub fn variants(&self) -> &[crate::dsl::compiler::CompiledVariant] {
        &self.variants
    }

    /// What a variant pad has track `idx` play, if one does: a pattern and
    /// the plan that picks its loops.
    pub fn track_variant(&self, idx: usize) -> Option<(usize, Option<usize>)> {
        self.tracks.get(idx).and_then(|t| t.variant)
    }

    /// From a `latch` variant pad: what it leaves on track `track`, the
    /// `play` put in (`put`) or the transforms added, by its number among
    /// the track's; `None` takes that kind off. Only what the track reads
    /// changes: it keeps its place in time, its instrument, its chain and
    /// whatever note is sounding, which ends at its own gate. What the track
    /// plays is put together here, when the pad lands, from everything the
    /// pads have on it by then: nothing is decided when the pad is hit.
    pub fn latch_track_variant(&mut self, track: usize, put: bool, id: Option<u16>) {
        let Some(t) = self.tracks.get_mut(track) else { return };
        t.latch[if put { 0 } else { 1 }] = id;
        self.resolve_variant(track);
    }

    /// From a `hold` variant pad: `pad` went down (`on`) or came up, with
    /// what it puts on the track and the count of its press. A press older
    /// than the one the engine has for that pad changes nothing, so a press
    /// and a release that land out of order leave what the hand left.
    pub fn hold_track_variant(&mut self, track: usize, pad: u8, put: bool, id: u16, seq: u32, on: bool) {
        let Some(t) = self.tracks.get_mut(track) else { return };
        let same = |h: &Option<HeldVariant>| h.is_some_and(|h| h.pad == pad && h.put == put && h.id == id);
        let at = t.held.iter().position(same);
        if at.is_some_and(|i| t.held[i].is_some_and(|h| h.seq > seq)) {
            return;
        }
        if let Some(i) = at {
            t.held[i] = None;
        }
        if on {
            // Full: the oldest press gives its place.
            let free = t
                .held
                .iter()
                .position(|h| h.is_none())
                .unwrap_or_else(|| (0..t.held.len()).min_by_key(|&i| t.held[i].map_or(0, |h| h.seq)).unwrap_or(0));
            t.held[free] = Some(HeldVariant { pad, put, id, seq });
        }
        self.resolve_variant(track);
    }

    /// What the pads have on a track, put together: of each kind the newest
    /// pad held, else what is latched; and the pattern compiled for that
    /// pair. Something the engine was not compiled with is nothing.
    fn resolve_variant(&mut self, track: usize) {
        let Some(t) = self.tracks.get_mut(track) else { return };
        let newest = |put: bool| t.held.iter().flatten().filter(|h| h.put == put).max_by_key(|h| h.seq).map(|h| h.id);
        let (put, add) = (newest(true).or(t.latch[0]), newest(false).or(t.latch[1]));
        let found = self
            .variant_at
            .iter()
            .find(|v| v.0 == track && v.1 == put && v.2 == add && (put.is_some() || add.is_some()))
            .map(|v| (v.3, v.4))
            .filter(|&(pattern, plan)| {
                pattern < self.patterns.len()
                    && plan.is_none_or(|i| {
                        self.plays.get(i).is_some_and(|p| {
                            !p.variants.is_empty() && p.variants.iter().all(|&v| v < self.patterns.len())
                        })
                    })
            });
        t.variant = found;
        t.varied = true;
        self.retake_play(track, false);
        self.refresh_track_rests();
    }

    /// Point a track at what it should be playing now: the variant the pads
    /// have on it, else what is written. With `again`, even when it seems
    /// to be there already. While a variant plays in place of a written
    /// line whose loops differ, that line's loops go on being counted
    /// (`advance_home`), and the track comes back to them; a variant's own
    /// loops are counted from where the track is.
    pub(super) fn retake_play(&mut self, track: usize, again: bool) {
        let Some(t) = self.tracks.get_mut(track) else { return };
        let (pattern, plan) = t.variant.unwrap_or(t.written);
        if t.variant.is_some() {
            if !t.home_live && t.written.1.is_some() && t.play == t.written.1 {
                t.home = (t.loop_start, t.loop_index, t.pattern_idx);
                t.home_live = true;
            }
        } else if t.home_live {
            t.home_live = false;
            if plan.is_some() && plan == t.written.1 {
                (t.loop_start, t.loop_index, t.pattern_idx) = t.home;
                t.fresh |= t.play != plan;
                t.play = plan;
                return;
            }
        }
        match plan.and_then(|i| Some((i, self.plays.get(i)?))) {
            Some((i, p)) => {
                if t.play == Some(i) && !again {
                    return;
                }
                let first = p.variants.first().and_then(|&v| self.patterns.get(v));
                let len = first.map_or(1, |p| p.len().max(1));
                t.fresh |= t.play != Some(i);
                t.play = Some(i);
                t.loop_index = (t.current_step / len) as u64;
                t.loop_start = t.current_step - t.current_step % len;
                if !p.variants.is_empty() {
                    t.pattern_idx = super::sequencer::pick(p, t.loop_index, &mut t.rng);
                }
            }
            None => {
                if pattern >= self.patterns.len() {
                    return;
                }
                t.fresh |= t.play.is_some() || t.pattern_idx != pattern;
                t.play = None;
                t.pattern_idx = pattern;
            }
        }
    }

    /// Silence a track without touching its level, from a pad.
    pub fn set_track_muted(&mut self, track: usize, muted: bool) {
        if let Some(t) = self.tracks.get_mut(track) {
            t.muted = muted;
        }
    }

    pub fn reverb_frozen(&self) -> bool {
        self.send_reverb.is_frozen()
    }

    pub fn track_thrown(&self, track: usize) -> bool {
        self.tracks.get(track).is_some_and(|t| t.thrown)
    }

    pub fn track_muted(&self, track: usize) -> bool {
        self.tracks.get(track).is_some_and(|t| t.muted)
    }

    /// Send a whole track into the delay while a pad is held.
    pub fn set_track_thrown(&mut self, track: usize, thrown: bool) {
        if let Some(t) = self.tracks.get_mut(track) {
            t.thrown = thrown;
        }
    }

    /// A track's send into the reverb (`reverb`) or the delay, 0..1.
    pub fn set_track_send(&mut self, track: usize, reverb: bool, amount: f32) {
        if !amount.is_finite() {
            return;
        }
        if let Some(t) = self.tracks.get_mut(track) {
            let amount = amount.clamp(0.0, 1.0);
            if reverb {
                t.reverb_send = amount;
            } else {
                t.delay_send = amount;
            }
        }
    }

    /// A named parameter (`cutoff`, `tilt`, `drive`...) of one node of a
    /// track's insert chain, or of the master chain when `track` is `None`.
    /// Take an argument of one node, named as the node table names it, to
    /// `value` over a few milliseconds: a node of a track's chain, a bus's,
    /// the master's, or of an instrument's graph (every copy of that
    /// instrument). `wet` is the chain node's own dry/wet. This is where an
    /// `auto` lane on a node and a knob on one meet. False when there is no
    /// such node or it has no such argument; nothing is touched then.
    pub fn set_node_arg(&mut self, place: Place, node: usize, arg: &'static str, value: f32) -> bool {
        self.node_arg(place, node, arg, value, false)
    }

    /// [`Self::set_node_arg`] with no slide: the argument is at `value` from
    /// the next sample. Where a lane starts, at the top of its scene or of
    /// the song, there is nothing to slide from: the scene before, or the
    /// text, had the node somewhere else, and that is not part of this one.
    pub fn put_node_arg(&mut self, place: Place, node: usize, arg: &'static str, value: f32) -> bool {
        self.node_arg(place, node, arg, value, true)
    }

    fn node_arg(&mut self, place: Place, node: usize, arg: &'static str, value: f32, now: bool) -> bool {
        if !value.is_finite() {
            return false;
        }
        let chain = match place {
            Place::Track(t) => self.tracks.get_mut(t).map(|t| &mut t.insert_fx),
            Place::Bus(b) => self.buses.get_mut(b).map(|b| &mut b.fx_chain),
            Place::Master => Some(&mut self.master_fx),
            Place::Instrument(i) => {
                let Some(name) = self.instrument_names.get(i) else { return false };
                let mut moved = false;
                for (inst, n) in self.instruments.iter_mut().zip(self.instrument_names.iter()) {
                    if n == name {
                        moved |= if now { inst.set_arg_now(node, arg, value) } else { inst.move_arg(node, arg, value) };
                    }
                }
                return moved;
            }
        };
        chain.is_some_and(|c| match (arg == crate::nodes::WET, now) {
            (true, _) => c.set_wet(node, value),
            (false, true) => c.put_arg(node, arg, value),
            (false, false) => c.move_arg(node, arg, value),
        })
    }

    /// Every argument a lane or a knob moved, back on its way to what the
    /// text gives it.
    pub(super) fn home_node_args(&mut self) {
        for t in self.tracks.iter_mut() {
            t.insert_fx.home_args();
        }
        for b in self.buses.iter_mut() {
            b.fx_chain.home_args();
        }
        self.master_fx.home_args();
        for i in self.instruments.iter_mut() {
            i.home_args();
        }
    }

    pub fn set_node_param(&mut self, track: Option<usize>, node: usize, param: &str, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        let chain = match track {
            None => &mut self.master_fx,
            Some(t) => match self.tracks.get_mut(t) {
                Some(t) => &mut t.insert_fx,
                None => return false,
            },
        };
        // The same argument by its table name, once a lane has moved it:
        // the knob then takes the lane's path, so there is one state for
        // the two and the hand's value is not slid away from under it.
        match super::held::arg_of_param(param) {
            Some(arg) if chain.has_moved(node, arg) => chain.move_arg(node, arg, value),
            _ => chain.set_node_param(node, param, value),
        }
    }

    /// How much of the reverb return is heard, 0..1: a scene's
    /// `reverb_mix`, or where a knob left it.
    pub fn reverb_mix(&self) -> f32 {
        self.reverb_wet_level
    }

    pub fn delay_mix(&self) -> f32 {
        self.delay_wet_level
    }

    pub fn swing(&self) -> f32 {
        self.swing
    }

    pub fn humanize(&self) -> (f32, f32) {
        (self.humanize_velocity, self.humanize_timing)
    }
}
