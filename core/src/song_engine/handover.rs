//! The engine's half of a live swap (see `live.rs`): finding the next bar
//! line, starting just before it, and taking over from the engine it replaces
//! whatever the edit did not change.

use crate::{math, SAMPLE_RATE};

use super::instrument::SongInstrument;
use super::sequencer::{pick, PendingTrigger, MAX_PENDING_TRIGGERS};
use super::SongEngine;

impl SongEngine {
    // ═══════════════════════════════════════════════════════
    //  Live session support (see live.rs)
    // ═══════════════════════════════════════════════════════

    /// Samples this engine will render before the next step fires: the trigger
    /// happens on the first sample where the step clock reaches the step
    /// duration. Zero means the next sample rendered is that step.
    fn samples_until_step(&self) -> f32 {
        let k = -math::floor(-(self.current_step_duration - self.sample_counter));
        (k - 1.0).max(0.0)
    }

    /// Samples this engine will render before the first step of the next bar
    /// fires. Exact within the current step; across the remaining steps it
    /// assumes no timing humanization, which a caller absorbs by asking again
    /// every block. `usize::MAX` when not running.
    pub fn samples_until_bar(&self) -> usize {
        if !self.running || self.steps_per_bar == 0 {
            return usize::MAX;
        }
        let mut total = self.samples_until_step();
        let mut step = self.global_step;
        while !step.is_multiple_of(self.steps_per_bar) {
            step += 1;
            total += self.effective_step_samples(step);
        }
        total as usize
    }

    /// Samples until the next line of a grid `sixteenths` long: a quarter
    /// note is 4, a thirty-second 0.5. A beat repeat starts on one. Assumes
    /// no timing humanization, like [`Self::samples_until_bar`].
    pub fn samples_until_grid(&self, sixteenths: f32) -> usize {
        if !self.running {
            return usize::MAX;
        }
        let until_step = self.samples_until_step();
        if sixteenths < 1.0 {
            // Half a step: the middle of the one sounding, or the next step.
            let half = self.current_step_duration * 0.5;
            let to_half = half - self.sample_counter - 1.0;
            return if to_half >= 0.0 { to_half as usize } else { until_step as usize };
        }
        let n = (sixteenths as usize).max(1);
        let mut total = until_step;
        let mut step = self.global_step;
        while !step.is_multiple_of(n) {
            step += 1;
            total += self.effective_step_samples(step);
        }
        total as usize
    }

    /// A sixteenth as it plays now, in samples, and how far into the bar
    /// the engine is: what keeps an effect on the grid. Counted from the bar
    /// and not the sixteenth, so a grid longer than one (a gate on eighths)
    /// knows which half of it is playing.
    pub fn step_timing(&self) -> (f32, f32) {
        let sounding = self.global_step.saturating_sub(1) % self.steps_per_bar.max(1);
        (self.samples_per_step, sounding as f32 * self.samples_per_step + self.sample_counter)
    }

    /// The bar that starts on the next bar line: the one the next step
    /// begins, when that step is a downbeat, else the one after.
    pub fn next_bar_line(&self) -> usize {
        let spb = self.steps_per_bar.max(1);
        self.global_step.div_ceil(spb)
    }

    /// Bar the next step to fire belongs to. On a bar line this is the bar
    /// about to start, while `current_bar` still reads the one that ended.
    pub fn bar_of_next_step(&self) -> usize {
        self.global_step.checked_div(self.steps_per_bar).unwrap_or(0)
    }

    /// Position the engine as if it had just played through bar `bar - 1`
    /// and were about to fire the downbeat of `bar`: the previous entry's
    /// scene is active, the bar line has not been crossed. A live swap starts
    /// the new engine here so that it crosses the line itself, on the same
    /// sample and with the same consequences (scene change, arrangement end,
    /// automation progress) as the engine it replaces would have.
    pub fn start_before_bar(&mut self, bar: usize) {
        if bar == 0 {
            self.start_from_bar(0);
            return;
        }
        self.start_from_bar(bar - 1);
        self.global_step = bar * self.steps_per_bar;
        // Its lanes start on the bar it takes over on, not the one before.
        self.lane_origin = self.global_step;
        if !self.arrangement.is_empty() {
            self.scene_step = (self.arrangement_bar_count as usize + 1) * self.steps_per_bar;
        }
        self.put_node_lanes();
        self.current_step_duration = self.effective_step_samples(self.global_step);
        self.sample_counter = self.current_step_duration;
        self.set_song_clock(self.samples_at_bar(bar));
    }

    /// Whether the bar this engine is about to cross into is frozen: the
    /// scene that bar opens when it is the first of the next entry of the
    /// arrangement, else what holds now.
    fn starts_frozen(&self) -> bool {
        if let Some(&(_, repeat)) = self.arrangement.get(self.arrangement_idx) {
            if self.arrangement_bar_count + 1 >= repeat {
                if let Some(&(scene, _)) = self.arrangement.get(self.arrangement_idx + 1) {
                    return self.freeze_pad || self.scenes[scene].reverb_freeze.unwrap_or(false);
                }
            }
        }
        self.send_reverb.is_frozen()
    }

    /// Carry on counting the song's samples where `old`, the engine this
    /// one takes over from, has got to: a `wander` goes on from where it
    /// is across a swap, in an instrument that was edited as in one that
    /// was not.
    /// The bars go on from where `old` had counted them to, at this
    /// engine's tempo from here: an `lfo(bars=)` stays on the bar line
    /// through tempos the new text may not have.
    pub fn keep_clock_of(&mut self, old: &SongEngine) {
        self.set_song_clock(old.song_clock);
        self.beat = old.beat;
        self.beat.set_beats(self.steps_per_bar as f32 / 4.0, self.song_now);
        self.beat.set_bpm(self.tempo, self.song_now);
        for inst in self.instruments.iter_mut() {
            inst.set_beat(self.beat);
        }
    }

    /// Stop sequencing but keep rendering: what sounds decays, nothing new
    /// fires. The retiring half of a swap runs like this under a fade-out.
    pub fn coast(&mut self) {
        self.current_step_duration = f32::MAX;
        self.sample_counter = 0.0;
        self.pending_triggers.clear();
        self.active_automations.clear();
        self.scene_total_steps = 0;
        for t in self.tracks.iter_mut() {
            t.arp = None;
            t.gate_samples_remaining = 0.0;
        }
    }

    /// A live signal does not stop for a swap the way a note does: both
    /// engines hear it while the old one fades out. Where the track carries
    /// over, the module goes on here and falls silent there, or it would be
    /// heard twice. Where it does not (its chain was edited), it fades in
    /// here while the old chain fades out. False for any other instrument.
    fn take_input(&mut self, old: &mut SongEngine, i: usize, j: Option<usize>, map: &crate::live::Inherit) -> bool {
        let Some(SongInstrument::Input(new)) = self.instruments.get_mut(i) else { return false };
        let continued = self.tracks.iter().zip(&map.tracks).any(|(t, m)| t.instrument_idx == i && m.is_some());
        match j.and_then(|j| old.instruments.get_mut(j)) {
            Some(SongInstrument::Input(o)) if continued => {
                core::mem::swap(new, o);
                o.hand_over();
            }
            Some(SongInstrument::Input(o)) => {
                new.keep_gate_of(o);
                new.take_over();
            }
            _ => new.take_over(),
        }
        true
    }

    /// Take over state from `old`, the engine this one replaces at the start
    /// of the block in which the next bar line falls, `until` samples in.
    /// What the source text did not change keeps sounding: instruments keep
    /// their voices, sends and buses keep their tails, inherited tracks keep
    /// their place in the pattern and their held notes. Everything moves with
    /// `mem::swap`, so this allocates nothing. Call after `start_before_bar`.
    pub fn inherit_from(&mut self, old: &mut SongEngine, map: &crate::live::Inherit, until: usize) {
        // Old tracks nobody continues release their notes now, on the old
        // instruments, before an instrument moves over with a note that no
        // track in the new engine would ever release.
        for j in 0..old.tracks.len() {
            let continued = map.tracks.contains(&Some(j));
            if !continued {
                Self::release_track_notes(&mut old.tracks[j], &mut old.instruments);
                old.tracks[j].gate_samples_remaining = 0.0;
            }
        }
        for (i, m) in map.instruments.iter().enumerate() {
            if self.take_input(old, i, *m, map) {
                continue;
            }
            if let Some(j) = *m {
                if i < self.instruments.len() && j < old.instruments.len() {
                    core::mem::swap(&mut self.instruments[i], &mut old.instruments[j]);
                    self.instruments[i].set_bpm(self.tempo);
                    // A strike nobody asked about in the old song is not
                    // one of this song's: it chokes nothing here.
                    self.instruments[i].take_struck();
                }
            }
        }
        for (i, m) in map.tracks.iter().enumerate() {
            let Some(j) = *m else { continue };
            if i >= self.tracks.len() || j >= old.tracks.len() {
                continue;
            }
            let n = &mut self.tracks[i];
            let o = &mut old.tracks[j];
            core::mem::swap(&mut n.current_step, &mut o.current_step);
            // A track that transforms by the loop keeps counting its loops
            // across a save, so `every 4` does not start over on an edit.
            core::mem::swap(&mut n.loop_start, &mut o.loop_start);
            core::mem::swap(&mut n.loop_index, &mut o.loop_index);
            if let Some(pi) = n.play {
                if let Some(plan) = self.plays.get(pi) {
                    n.pattern_idx = pick(plan, n.loop_index, &mut n.rng);
                }
            }
            // A variant pad has the track playing something else: the count
            // of its written line's loops comes over too, from where the old
            // engine kept it, or from the old track itself if it was still
            // on that line (its count is what was just taken above).
            if n.home_live {
                let (start, index) = if o.home_live { (o.home.0, o.home.1) } else { (n.loop_start, n.loop_index) };
                if let Some(plan) = n.written.1.and_then(|pi| self.plays.get(pi)) {
                    n.home = (start, index, pick(plan, index, &mut n.rng));
                }
            }
            // Whether a switch a pad made is still waiting for its first note.
            n.fresh = o.fresh;
            core::mem::swap(&mut n.current_notes, &mut o.current_notes);
            core::mem::swap(&mut n.current_notes_count, &mut o.current_notes_count);
            core::mem::swap(&mut n.gate_samples_remaining, &mut o.gate_samples_remaining);
            core::mem::swap(&mut n.arp, &mut o.arp);
            core::mem::swap(&mut n.insert_fx, &mut o.insert_fx);
            n.insert_fx.set_bpm(self.tempo);
            if let (Some(arp), Some(cfg)) = (n.arp.as_mut(), n.arp_cfg) {
                arp.set_bpm(self.tempo * cfg.rate_mult);
            }
        }
        // Nudged hits still in flight follow their instrument. The queue's
        // capacity is reserved, so this cannot allocate.
        for &t in old.pending_triggers.iter() {
            if let Some(i) = map.instruments.iter().position(|m| *m == Some(t.inst_idx)) {
                if self.pending_triggers.len() < MAX_PENDING_TRIGGERS {
                    self.pending_triggers.push(PendingTrigger { inst_idx: i, ..t });
                }
            }
        }
        old.pending_triggers.clear();
        // The sidechain follower of a track is the envelope of whatever it
        // plays: it continues by name even where the track itself does not.
        for i in 0..self.tracks.len() {
            if let Some(j) = old.track_names.iter().position(|n| *n == self.track_names[i]) {
                self.tracks[i].sc_env = old.tracks[j].sc_env;
                // Same name, same voice: it keeps the point it had reached in
                // its own random stream, so a swap does not rewind its feel.
                core::mem::swap(&mut self.tracks[i].rng, &mut old.tracks[j].rng);
            }
        }
        for (i, m) in map.buses.iter().enumerate() {
            if i >= self.buses.len() {
                continue;
            }
            if let Some(j) = *m {
                if j < old.buses.len() {
                    core::mem::swap(&mut self.buses[i].fx_chain, &mut old.buses[j].fx_chain);
                    self.buses[i].fx_chain.set_bpm(self.tempo);
                }
            } else if let Some(j) = (0..old.buses.len()).find(|&j| old.bus_name(j) == self.bus_name(i)) {
                // An edited bus, as the master below: by its name.
                self.buses[i].fx_chain.keep(&old.buses[j].fx_chain);
            }
        }
        // The sends, a piece at a time: what its own text did not change
        // keeps what it holds.
        //
        // The reverb crosses with its tail even when the `reverb` line
        // changed: it takes the new line's settings, which glide, so an
        // edit to the line bends the tail that is sounding instead of
        // cutting it. Two things stop it. A return chain that was edited
        // is a new chain, its filters at rest, and a tail arriving in it
        // at full level would step: the reverb then starts with its chain.
        // And a scene that starts frozen under a new `reverb` line would
        // hold the tail of another reverb's settings for as long as it is
        // frozen: that freeze starts from its own reverb. Freeze itself
        // belongs to the scene this engine is starting, not to the reverb
        // that carried the tail here.
        let frozen = self.send_reverb.is_frozen();
        if map.reverb_return && (map.reverb || !self.starts_frozen()) {
            old.send_reverb.adopt(&mut self.send_reverb);
            core::mem::swap(&mut self.send_reverb, &mut old.send_reverb);
            self.send_reverb.set_freeze(frozen);
        }
        if map.reverb_return {
            core::mem::swap(&mut self.reverb_return, &mut old.reverb_return);
            self.reverb_return.set_bpm(self.tempo);
        }
        // The delay keeps its echoes when its line is the same, and for
        // the same reason only into a return chain that is the same.
        if map.delay && map.delay_return {
            core::mem::swap(&mut self.send_delay, &mut old.send_delay);
            self.send_delay.set_bpm(self.tempo, SAMPLE_RATE);
        }
        if map.delay_return {
            core::mem::swap(&mut self.delay_return, &mut old.delay_return);
            self.delay_return.set_bpm(self.tempo);
        }
        if map.master {
            core::mem::swap(&mut self.master_fx, &mut old.master_fx);
            self.master_fx.set_bpm(self.tempo);
        } else {
            // An edited master chain is a new one. Its `glue` carries on
            // from the old one's state, so a turn of `glue(40%)` to
            // `glue(60%)` moves the level over its attack and not at once.
            // (Its filters start from nothing: see `NodeKind::keep`.)
            self.master_fx.keep(&old.master_fx);
        }
        // The output stage always carries over: an edit does not re-measure
        // the song, so the level does not move while it is being played, and
        // the limiter's look-ahead holds the old engine's last 1.7 ms.
        core::mem::swap(&mut self.output, &mut old.output);
        // Lanes the edit did not touch keep their progress: a save in the
        // middle of an eight-bar sweep does not start it again. `lanes` is
        // false for a set's steps, whose lanes start with the step.
        if map.lanes {
            self.lane_origin = old.lane_origin;
        }
        // The lanes on node arguments, where the song is now: a chain made
        // new for this engine starts on its lane's value, not as written.
        self.put_node_lanes();
        // Smoothed and random state continues regardless of what changed: a
        // gain ramp restarting or the humanize sequence rewinding is audible.
        core::mem::swap(&mut self.timing_rng, &mut old.timing_rng);
        self.sc_envelope = old.sc_envelope;
        // The downbeat fires `until` samples into this block, on the old
        // clock; the new clock is set so it fires there too, carrying the
        // fractional residue (5512.5 samples per step at 120 BPM) with it.
        if old.running {
            let until = until as f32;
            let residue = (old.sample_counter + until + 1.0 - old.current_step_duration).clamp(0.0, 1.0);
            self.sample_counter = self.current_step_duration - until - 1.0 + residue;
        }
    }
}
