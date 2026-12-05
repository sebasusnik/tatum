//! The render loop: one block of the whole song, from the step clock through
//! instruments, inserts, sidechain, buses and sends to the master chain.
//!
//! The song is the same samples whatever sizes it is asked for in. Notes
//! start on their own sample; everything slower -- an `auto` lane, a glide
//! settling, a track going quiet, a dropped track's fade ending -- is worked
//! out once a *period*: the `BLOCK_SIZE` samples between two lines of a grid
//! counted from where the engine started, cut short where a scene changes.
//! A block that starts or ends inside a period is a *part* of it, and a part
//! does nothing a whole period would not have done on the same samples.

use crate::primitives::arp_processor::ArpEvent;
use crate::{math, BLOCK_SIZE};

use super::instrument::SongInstrument;
use super::scene::SCENE_FADE;
use super::sequencer::NO_RELEASE;
use super::track::{glide, settle};
use super::SongEngine;

/// How long an idle track has to put out nothing before it is skipped:
/// about 90 ms of periods, longer than any gap inside a note's own tail.
const QUIET_BLOCKS: u16 = 32;

/// What counts as nothing: -120 dB.
const QUIET_LEVEL: f32 = 1e-6;

impl SongEngine {
    /// Whether anything that reaches an instrument happens on the coming
    /// sample: the step clock, a nudged hit, a gate closing, an arp step.
    /// The same comparisons the loop makes, on the counters it is about to
    /// have, so the two never disagree.
    fn event_due(&self) -> bool {
        if self.sample_counter + 1.0 >= self.current_step_duration {
            return true;
        }
        if self.pending_triggers.iter().any(|t| t.samples - 1.0 <= 0.0) {
            return true;
        }
        self.tracks.iter().any(|t| {
            t.active
                && ((t.gate_samples_remaining > 0.0 && t.gate_samples_remaining - 1.0 <= 0.0)
                    || t.arp.as_ref().is_some_and(|a| a.fires_next()))
        })
    }

    /// Whether anything that reaches an instrument happens on one of the
    /// coming `n` samples, with nothing from outside in between: what
    /// `event_due` will say on each of them, read ahead off the same
    /// counters with the same additions. Until the first of them nothing
    /// can be added to what is counted.
    fn event_within(&self, n: usize) -> bool {
        if n == 0 {
            return false;
        }
        let mut counter = self.sample_counter;
        for _ in 0..n {
            counter += 1.0;
            if counter >= self.current_step_duration {
                return true;
            }
        }
        // These count down by one a sample, which is exact: they reach
        // nothing within `n` samples when they are no more than `n`.
        let n_samples = n as f32;
        if self.pending_triggers.iter().any(|t| t.samples <= n_samples) {
            return true;
        }
        (0..self.tracks.len()).any(|ti| {
            let t = &self.tracks[ti];
            if !t.active {
                return false;
            }
            if t.gate_samples_remaining > 0.0 && t.gate_samples_remaining <= n_samples {
                return true;
            }
            // A muted track's arp stands still: it is not ticked.
            t.arp.as_ref().is_some_and(|a| {
                if self.trigger_instrument(ti) < self.instruments.len() {
                    a.fires_within(n)
                } else {
                    a.fires_next()
                }
            })
        })
    }

    /// Render every track's instrument (stereo-aware) over `range` of the
    /// part. Until the period's tracks have been put to rest (`last` false)
    /// a track is skipped when the period before skipped it and it is still
    /// idle; after it, exactly the tracks at rest are skipped. A track whose
    /// chain and mix sleep (`track_asleep`) wakes on the sample a note
    /// reaches it: they run from there (`track_from`). `edges` says whether
    /// the range starts, and ends, where the song has something start, and
    /// not merely where the caller's block happened to: see
    /// [`SongInstrument::process_block_stereo_at`].
    fn render_tracks(
        &mut self,
        track_bufs_l: &mut [[f32; BLOCK_SIZE]],
        track_bufs_r: &mut [[f32; BLOCK_SIZE]],
        range: core::ops::Range<usize>,
        mut taps: Option<&mut super::meters::Taps>,
        edges: (bool, bool),
        last: bool,
    ) {
        let (a, b) = (range.start, range.end);
        if a >= b {
            return;
        }
        for ti in 0..self.tracks.len() {
            let inst_idx = self.tracks[ti].instrument_idx;
            let idle = self.instruments.get(inst_idx).is_none_or(|i| i.is_idle());
            let skip = !self.tracks[ti].sounding() || (self.track_silent[ti] && (last || idle));
            if skip {
                // Its chain and its mix read this when they are awake.
                if self.tracks[ti].sounding() && !self.track_asleep[ti] {
                    track_bufs_l[ti][a..b].fill(0.0);
                    track_bufs_r[ti][a..b].fill(0.0);
                }
                continue;
            }
            if self.track_asleep[ti] && !idle {
                self.track_asleep[ti] = false;
                self.track_from[ti] = a as u8;
            }
            if inst_idx < self.instruments.len() {
                let is_stereo = self.instruments[inst_idx].process_block_stereo_at(
                    &mut track_bufs_l[ti][a..b],
                    &mut track_bufs_r[ti][a..b],
                    a,
                    edges,
                );
                if !is_stereo {
                    // Mono instrument rendered into L; copy to R
                    let (l, r) = (&track_bufs_l[ti], &mut track_bufs_r[ti]);
                    r[a..b].copy_from_slice(&l[a..b]);
                }
                if let Some(t) = taps.as_deref_mut() {
                    t.dry[ti].l[a..b].copy_from_slice(&track_bufs_l[ti][a..b]);
                    t.dry[ti].r[a..b].copy_from_slice(&track_bufs_r[ti][a..b]);
                }
            }
        }
        // Every instrument is now `b` samples into the part, rendered or
        // skipped: a note that starts here reads the song's clock.
        let now = self.song_clock.wrapping_add(b as u32);
        for inst in self.instruments.iter_mut() {
            inst.set_clock(now);
        }
    }

    /// Where in the coming `len` samples the arrangement moves to its next
    /// scene, if it does: the sample the first step of that scene fires on.
    fn scene_change_within(&self, len: usize) -> Option<usize> {
        if !self.running || self.arrangement_idx >= self.arrangement.len() || self.steps_per_bar == 0 {
            return None;
        }
        // The step fires on the first sample where the clock reaches its length.
        let left = self.current_step_duration - self.sample_counter;
        let at = (-math::floor(-left) - 1.0).max(0.0) as usize;
        if at >= len || self.global_step / self.steps_per_bar <= self.current_bar {
            return None;
        }
        let (_, repeat) = self.arrangement[self.arrangement_idx];
        (self.arrangement_bar_count + 1 >= repeat).then_some(at)
    }

    /// How many samples are left of the period the engine is in, and whether
    /// the coming sample is the first of one. A period ends on the grid, or
    /// before the sample a scene starts on.
    fn period_left(&self) -> (usize, bool) {
        let to_grid = BLOCK_SIZE - self.grid_pos;
        match self.scene_change_within(to_grid) {
            Some(0) => (to_grid, true),
            Some(at) => (at, self.grid_pos == 0),
            None => (to_grid, self.grid_pos == 0),
        }
    }

    /// Process a stereo block of any length.
    ///
    /// The block is rendered as the parts of the periods it covers (see the
    /// top of this file): whatever sizes a sound card, a set's steps or a
    /// render ask for, the same samples come out. A scene's first sample
    /// starts a period of its own: everything a scene sets in the mix -- a
    /// track's level, pan and sends gliding to their new values, a dropped
    /// track's fade, the sends' levels -- takes hold on the bar line and not
    /// up to 2.9 ms before it.
    ///
    /// The taps, when they are on, hold the last `BLOCK_SIZE` samples at
    /// the most: ask for no more than that at a time to read them all.
    pub fn process_block_stereo(&mut self, output_l: &mut [f32], output_r: &mut [f32]) {
        let len = output_l.len().min(output_r.len());
        let mut done = 0;
        while done < len {
            let n = (len - done).min(BLOCK_SIZE);
            self.process_parts(&mut output_l[done..done + n], &mut output_r[done..done + n]);
            done += n;
        }
    }

    /// At most `BLOCK_SIZE` samples, part by part.
    fn process_parts(&mut self, output_l: &mut [f32], output_r: &mut [f32]) {
        let len = output_l.len();
        let mut done = 0;
        while done < len {
            let (left, first) = if self.running || self.in_period { self.period_left() } else { (len, false) };
            let n = left.min(len - done);
            if done > 0 {
                if let (Some(t), Some(kept)) = (self.taps.as_deref(), self.taps_first.as_deref_mut()) {
                    kept.copy_from(t, done);
                }
            }
            self.process_part(&mut output_l[done..done + n], &mut output_r[done..done + n], first);
            if done > 0 {
                if let (Some(t), Some(kept)) = (self.taps.as_deref_mut(), self.taps_first.as_deref()) {
                    t.put_before(kept, done, n);
                }
            }
            done += n;
        }
    }

    /// What a period leaves to be done when it is over, done as the next
    /// one starts: the glides that got where they were going stop there, the
    /// tracks that put out nothing are counted, a fade that ran out is over,
    /// and the lanes that reach an instrument or a chain move them.
    pub(super) fn start_period(&mut self) {
        for ti in 0..self.tracks.len() {
            // Count the periods each idle track has put out nothing, for
            // `at_rest`.
            let peak = core::mem::replace(&mut self.track_peak[ti], -1.0);
            if peak >= 0.0 {
                let idle = self.instruments.get(self.tracks[ti].instrument_idx).is_some_and(|i| i.is_idle());
                self.track_quiet[ti] =
                    if idle && peak < QUIET_LEVEL { self.track_quiet[ti].saturating_add(1) } else { 0 };
            }
        }
        if core::mem::take(&mut self.ducked) {
            for t in self.tracks.iter_mut() {
                let target = t.sidechain_amount.unwrap_or(self.sidechain_amount);
                if t.sc_source.is_none() {
                    t.heard_duck = target
                } else {
                    settle(&mut t.heard_duck, target)
                }
            }
        }
        for t in self.tracks.iter_mut() {
            if core::mem::take(&mut t.mixed) {
                let target = t.target();
                t.heard.settle(&target);
            }
            // What a lane made of the level is the track's level from here:
            // the step clock reads it to know a muted track.
            if let Some(level) = t.level_due.take() {
                t.level = level;
            }
            t.fading = t.leaving;
        }
        if core::mem::take(&mut self.sent) {
            settle(&mut self.delay_wet_heard, self.delay_wet_level);
            settle(&mut self.reverb_wet_heard, self.reverb_wet_level);
        }
        if self.lanes_ran {
            self.apply_automation(super::automation::Reach::Sources, 0);
        }
        self.since_period = 0;
        self.period_rested = false;
    }

    /// Whether track `ti` has nothing to play: its fader is down and
    /// nothing is left ringing, or it has no notes of its own and has put
    /// out nothing for a while. And whether its fader is down.
    fn at_rest(&self, ti: usize) -> (bool, bool) {
        // A ghost kick -- `level 0` but feeding the sidechain so it ducks the
        // mix without being heard -- is a real idiom, and it has to keep
        // running. Muting the fader does not mute the trigger.
        let muted = self.tracks[ti].active && self.tracks[ti].level <= 0.0 && !self.tracks[ti].is_sc_source;
        let idle = self.instruments.get(self.tracks[ti].instrument_idx).is_some_and(|i| i.is_idle());
        // A track with its fader up but no notes of its own -- a voice
        // kept for the keys or a pad, a pattern of rests -- costs nothing
        // either, once what its chain was still ringing has died away. It
        // comes back on the sample a note arrives. A track of the song is
        // never skipped this way, so its chain's modulation keeps running;
        // nor is the sidechain source. (`fading`: what was left of a fade
        // when the period began.)
        let quiet = idle
            && self.track_rests.get(ti).copied().unwrap_or(false)
            && self.track_quiet[ti] >= QUIET_BLOCKS
            && !self.tracks[ti].is_sc_source
            && self.tracks[ti].fading == 0;
        ((muted && idle) || quiet, muted)
    }

    /// Once a period, after whatever its first sample brought (a scene,
    /// above all): the tracks with nothing to play have their chain and
    /// their place in the mix skipped for the period. A muted track with
    /// nothing left ringing costs nothing: no voices, no insert chain, no
    /// sidechain read, no mix. `level` is a fast-path edit while scene
    /// membership is a structural one, so this is what lets a live set keep
    /// a rig of voices loaded and bring them in without a swap.
    fn doze_tracks(&mut self) {
        for ti in 0..self.tracks.len() {
            let (asleep, muted) = self.at_rest(ti);
            // Clear the chain on the way in, so a delay or reverb sitting in it
            // does not come back stale when the track is brought back.
            if muted && asleep && !self.track_asleep[ti] {
                self.tracks[ti].insert_fx.reset();
            }
            self.track_asleep[ti] = asleep;
        }
    }

    /// Once a period, where its last stretch without an event begins: the
    /// tracks with nothing to play stop having their instrument rendered,
    /// until the same point of a later period finds them something. (An
    /// instrument runs on while idle -- its oscillators and LFOs turn -- so
    /// where this falls is heard in the phase of its next note. It falls
    /// where a block of `BLOCK_SIZE` has always had it.)
    fn rest_tracks(&mut self) {
        for ti in 0..self.tracks.len() {
            let (_, muted) = self.at_rest(ti);
            // Pulling the fader releases what is held, the way a mute does.
            // Without this a tied note never ends: the tie branch extends the
            // gate every step whether or not the track fired the note, so a
            // held chord would keep one voice alive forever and the track
            // would never become idle enough to skip.
            if muted && self.tracks[ti].current_notes_count > 0 {
                Self::release_track_notes(&mut self.tracks[ti], &mut self.instruments);
            }
            let (silent, _) = self.at_rest(ti);
            if !self.instruments.get(self.tracks[ti].instrument_idx).is_some_and(|i| i.is_idle()) {
                self.track_quiet[ti] = 0;
            }
            self.track_silent[ti] = silent;
        }
    }

    /// One part of a period; `first` when it starts one.
    fn process_part(&mut self, output_l: &mut [f32], output_r: &mut [f32], first: bool) {
        let len = output_l.len().min(BLOCK_SIZE);

        // Clear output
        for i in 0..len {
            output_l[i] = 0.0;
            output_r[i] = 0.0;
        }

        // An arrangement that ends inside a period stops the engine there,
        // and the period is still played out: what the output stage holds
        // of the song's last samples comes out for as long as a block of
        // `BLOCK_SIZE` has always let it, however this one is cut.
        if !self.running && (first || !self.in_period) {
            self.in_period = false;
            return;
        }
        if first {
            self.in_period = true;
            self.start_period();
        }
        let mut taps = self.taps.take();
        if let Some(t) = taps.as_deref_mut() {
            t.len = len;
            for b in t.tracks.iter_mut().chain(t.dry.iter_mut()).chain(t.buses.iter_mut()) {
                b.clear(len);
            }
            t.delay.clear(len);
            t.reverb.clear(len);
        }
        // Where in this part each track's chain and mix start: at its top,
        // unless the track wakes inside it.
        for (from, asleep) in self.track_from.iter_mut().zip(self.track_asleep.iter()) {
            *from = if *asleep { len as u8 } else { 0 };
        }

        // Per-track instrument render buffers (L and R), borrowed from the engine so
        // the block allocates nothing. Instruments write the whole slice they are
        // given, so no clearing is needed between blocks.
        let track_count = self.tracks.len();
        let mut track_bufs_l = core::mem::take(&mut self.track_bufs_l);
        let mut track_bufs_r = core::mem::take(&mut self.track_bufs_r);

        // Step sequencer, sample by sample. The instruments are rendered up
        // to each sample where something is about to change -- a step, a
        // nudged hit, a gate closing, an arp step -- and then it changes, so
        // a note starts on its own sample. Rendering the whole block after
        // the clock started every note of the block on its first sample: up
        // to 2.9 ms early, so hits a beat apart came 22016 and 22144 samples
        // apart instead of 22050.
        let mut rendered = 0;
        // Whether the range being gathered starts where the song has one
        // start: a period, or a sample something happens on.
        let mut edge = first || self.event_due();
        for s in 0..len {
            if s > rendered && self.event_due() {
                let edges = (edge, true);
                self.render_tracks(
                    &mut track_bufs_l,
                    &mut track_bufs_r,
                    rendered..s,
                    taps.as_deref_mut(),
                    edges,
                    false,
                );
                rendered = s;
                edge = true;
            }
            self.sample_counter += 1.0;

            // Step advance FIRST — so Tie can extend gate before gate-off check
            if self.sample_counter >= self.current_step_duration {
                self.sample_counter -= self.current_step_duration;
                self.advance_step();
                // Pre-compute next step's duration
                let mut rng = crate::rng::Rng::from_state(self.timing_rng.state());
                self.current_step_duration = self.step_duration(self.global_step, &mut rng);
                self.timing_rng = rng;
            }

            // Process pending nudge triggers (delayed drum hits from groove blocks)
            let mut i = 0;
            while i < self.pending_triggers.len() {
                self.pending_triggers[i].samples -= 1.0;
                if self.pending_triggers[i].samples <= 0.0 {
                    let t = self.pending_triggers.swap_remove(i);
                    if t.inst_idx < self.instruments.len() {
                        if t.slide && self.instruments[t.inst_idx].slide_to(&[t.from], t.midi_note, t.velocity) {
                            // glided, nothing to release
                        } else if t.velocity <= 0.0 {
                            // A gap in a run: the note before it stops, nothing starts.
                            if t.release != NO_RELEASE {
                                self.instruments[t.inst_idx].note_off(t.release);
                            }
                        } else {
                            if t.release != NO_RELEASE {
                                self.instruments[t.inst_idx].note_off(t.release);
                            }
                            self.instruments[t.inst_idx].note_on(t.midi_note, t.velocity);
                        }
                    }
                } else {
                    i += 1;
                }
            }

            // Gate-off handling (after step advance, so Tie extends before expiry)
            for ti in 0..track_count {
                if !self.tracks[ti].active {
                    continue;
                }
                if self.tracks[ti].gate_samples_remaining > 0.0 {
                    self.tracks[ti].gate_samples_remaining -= 1.0;
                    if self.tracks[ti].gate_samples_remaining <= 0.0 {
                        let inst_idx = self.tracks[ti].instrument_idx;
                        if self.tracks[ti].arp.is_some() {
                            Self::release_track_notes(&mut self.tracks[ti], &mut self.instruments);
                            continue;
                        }
                        let count = self.tracks[ti].current_notes_count as usize;
                        if count > 0 && inst_idx < self.instruments.len() {
                            for ni in 0..count {
                                self.instruments[inst_idx].note_off(self.tracks[ti].current_notes[ni]);
                            }
                            self.tracks[ti].current_notes_count = 0;
                        }
                    }
                }
            }

            // Arpeggiators: one tick per sample, events go straight to the instrument
            for ti in 0..track_count {
                if !self.tracks[ti].active {
                    continue;
                }
                let inst_idx = self.trigger_instrument(ti);
                if inst_idx >= self.instruments.len() {
                    continue;
                }
                if let Some(arp) = self.tracks[ti].arp.as_mut() {
                    match arp.tick() {
                        Some(ArpEvent::NoteOn(n, v)) => self.instruments[inst_idx].note_on(n, v),
                        Some(ArpEvent::NoteOff(n)) => self.instruments[inst_idx].note_off(n),
                        None => {}
                    }
                }
            }
            if first && s == 0 {
                self.doze_tracks();
                for (from, asleep) in self.track_from.iter_mut().zip(self.track_asleep.iter()) {
                    *from = if *asleep { len as u8 } else { 0 };
                }
            }
        }

        // What is left of the period once this part is done (it ends on
        // the grid, or before a scene's first sample), and with it whether
        // the period's last stretch without an event starts here.
        let left = (BLOCK_SIZE - self.grid_pos).saturating_sub(len);
        let left = self.scene_change_within(left).unwrap_or(left);
        if !self.period_rested && !self.event_within(left) {
            self.rest_tracks();
            self.period_rested = true;
        }

        // Render what is left of the part. It ends where the song has an
        // end if the period does, or if something happens on the next sample.
        let edges = (edge, left == 0 || self.event_due());
        let last = self.period_rested;
        self.render_tracks(&mut track_bufs_l, &mut track_bufs_r, rendered..len, taps.as_deref_mut(), edges, last);
        self.song_clock = self.song_clock.wrapping_add(len as u32);

        // Apply insert FX per track (mono processing applied to both channels)
        for ti in 0..track_count {
            if !self.tracks[ti].sounding() || self.track_asleep[ti] {
                continue;
            }
            if self.tracks[ti].insert_fx.nodes.is_empty() {
                continue;
            }
            for s in self.track_from[ti] as usize..len {
                let (fl, fr) = self.tracks[ti].insert_fx.process_stereo(track_bufs_l[ti][s], track_bufs_r[ti][s]);
                track_bufs_l[ti][s] = fl;
                track_bufs_r[ti][s] = fr;
            }
        }

        // How loud each track got in this period, for `start_period` to
        // count the ones that put out nothing.
        for ti in 0..track_count {
            if self.track_asleep[ti] || !self.tracks[ti].sounding() {
                continue;
            }
            let from = self.track_from[ti] as usize;
            let out = track_bufs_l[ti][from..len]
                .iter()
                .chain(track_bufs_r[ti][from..len].iter())
                .fold(0.0f32, |m, v| m.max(crate::math::abs(*v)));
            self.track_peak[ti] = self.track_peak[ti].max(out);
        }

        // Sidechain ducking: use kick track to duck other tracks
        // A track's own amount overrides the song's, zero included.
        let has_any_sidechain = self.sidechain_amount > 0.0
            || self.reverb_sidechain > 0.0
            || self.delay_sidechain > 0.0
            || self
                .tracks
                .iter()
                .any(|t| t.active && (t.sidechain_amount.is_some_and(|a| a > 0.0) || t.heard_duck > 0.0));
        let (sc_attack, sc_release) = (self.sc_attack_coeff, self.sc_release_coeff);
        if has_any_sidechain {
            for s in 0..len {
                // Each source keeps its own envelope, so `sidechain from=bass`
                // breathes with the bass while the drums still duck the pads.
                for (si, buf_l) in track_bufs_l[..track_count].iter().enumerate() {
                    if !self.tracks[si].is_sc_source || !self.tracks[si].active {
                        continue;
                    }
                    // A Beats track uses its kick envelope rather than the raw
                    // signal, so hats and snares do not duck the mix.
                    let level = if let SongInstrument::Beats(ref m) = self.instruments[self.tracks[si].instrument_idx] {
                        if s < m.kick_env.len() {
                            m.kick_env[s]
                        } else {
                            0.0
                        }
                    } else {
                        math::abs(buf_l[s])
                    };
                    let env = self.tracks[si].sc_env;
                    self.tracks[si].sc_env =
                        if level > env { env + (level - env) * sc_attack } else { sc_release * env };
                }
                // The sends follow the kick, or the song's named source.
                self.sc_envelope = self.global_sc_idx.map_or(0.0, |si| self.tracks[si].sc_env);
                self.sc_curve[s] = self.sc_envelope;
                for ti in 0..track_count {
                    if !self.tracks[ti].active {
                        continue;
                    }
                    let Some(si) = self.tracks[ti].sc_source else { continue };
                    let target = self.tracks[ti].sidechain_amount.unwrap_or(self.sidechain_amount);
                    let amount = glide(&mut self.tracks[ti].heard_duck, target);
                    if amount > 0.0 {
                        let duck = 1.0 - amount * self.tracks[si].sc_env;
                        track_bufs_l[ti][s] *= duck;
                        track_bufs_r[ti][s] *= duck;
                    }
                }
            }
            // The amounts settle when the period is over: `start_period`.
            self.ducked = true;
        } else {
            self.sc_curve[..len].fill(self.sc_envelope);
        }

        // Clear bus buffers
        for bus in self.buses.iter_mut() {
            bus.clear(len);
        }

        // Send effect accumulation buffers
        let mut delay_in_l = [0.0f32; BLOCK_SIZE];
        let mut delay_in_r = [0.0f32; BLOCK_SIZE];
        let mut reverb_in_l = [0.0f32; BLOCK_SIZE];
        let mut reverb_in_r = [0.0f32; BLOCK_SIZE];

        // Mix tracks into master + bus sends + global sends with level and panning
        // NOTE: velocity is already baked into the instrument output (via voice.velocity
        // which = step_vel * track_vel, set in note_on). Only apply track level here.
        // The lanes that reach the mix, once a period and as they will stand
        // at its end, which is where a whole block has always read them.
        if first {
            self.apply_automation(super::automation::Reach::Mix, left);
            self.lanes_ran = true;
        }

        let band_metering = self.band_metering;
        for ti in 0..track_count {
            if !self.tracks[ti].sounding() || self.track_asleep[ti] {
                continue;
            }
            // A leaving track fades from where it is; the fade is linear,
            // which over ten milliseconds is inaudible as a shape and only
            // removes the corner. It is counted from the top of the period,
            // where `fading` was what was left of it, so that a part gives
            // each sample the gain the whole period would; and the track
            // goes on, at nothing, to the end of the period the fade ends in.
            let from = self.track_from[ti] as usize;
            if self.tracks[ti].fading > 0 {
                let (fade_from, fade_step) =
                    (self.tracks[ti].fading as f32 / SCENE_FADE as f32, 1.0 / SCENE_FADE as f32);
                let n = self.tracks[ti].leaving.min(len as u32);
                self.tracks[ti].leaving -= n;
                for s in from..len {
                    let g = (fade_from - (self.since_period + s) as f32 * fade_step).max(0.0);
                    track_bufs_l[ti][s] *= g;
                    track_bufs_r[ti][s] *= g;
                }
            }
            let target = self.tracks[ti].target();
            let mut heard = self.tracks[ti].heard;
            self.tracks[ti].mixed = true;
            let mut tap = taps.as_deref_mut().map(|t| (&mut t.dry[ti], &mut t.tracks[ti]));
            for s in from..len {
                heard.glide(&target);
                let (gain_l, gain_r, d_send, r_send) = (heard.left, heard.right, heard.delay, heard.reverb);
                if let Some((dry, wet)) = tap.as_mut() {
                    dry.l[s] *= gain_l;
                    dry.r[s] *= gain_r;
                    wet.l[s] = track_bufs_l[ti][s] * gain_l;
                    wet.r[s] = track_bufs_r[ti][s] * gain_r;
                }
                // Both channels always: mono sources were copied to R before the
                // insert chain, and stereo inserts (autopan, chorus) rely on R.
                let (sample_l, sample_r) = (track_bufs_l[ti][s] * gain_l, track_bufs_r[ti][s] * gain_r);
                let t = &mut self.tracks[ti];
                t.meter_peak = t.meter_peak.max(sample_l.abs()).max(sample_r.abs());
                t.meter_sum_sq += (sample_l * sample_l + sample_r * sample_r) as f64;
                t.meter_samples += 2;
                let (mid, side) = ((sample_l + sample_r) as f64, (sample_l - sample_r) as f64);
                t.meter_mid_sq += mid * mid;
                t.meter_side_sq += side * side;
                if band_metering {
                    t.band.push_stereo(sample_l, sample_r);
                }

                // Bus send (mono sum to bus)
                if let Some((bus_idx, amount)) = self.tracks[ti].bus_send {
                    if bus_idx < self.buses.len() {
                        self.buses[bus_idx].buffer[s] += sample_l * amount;
                        self.buses[bus_idx].buffer_r[s] += sample_r * amount;
                    }
                }

                // Global delay/reverb sends (post-pan)
                if d_send > 0.0 {
                    delay_in_l[s] += sample_l * d_send;
                    delay_in_r[s] += sample_r * d_send;
                }
                if r_send > 0.0 {
                    reverb_in_l[s] += sample_l * r_send;
                    reverb_in_r[s] += sample_r * r_send;
                }

                // Direct to master with stereo panning
                if self.tracks[ti].to_master {
                    output_l[s] += sample_l;
                    output_r[s] += sample_r;
                }
            }
            // It settles when the period is over: `start_period`.
            self.tracks[ti].heard = heard;
        }

        // Process bus FX chains and mix into master
        // Always, even on silence. Gating on a non-zero input truncated the
        // tail of any reverb or delay on a bus the instant its tracks stopped,
        // and made `capture(start=N)` count processed samples rather than bars,
        // so its window landed on the wrong music. The global sends have always
        // been ticked unconditionally for the same reason.
        for (bi, bus) in self.buses.iter_mut().enumerate() {
            let mut tap = taps.as_deref_mut().and_then(|t| t.buses.get_mut(bi));
            for s in 0..len {
                let (pl, pr) = bus.fx_chain.process_stereo(bus.buffer[s], bus.buffer_r[s]);
                if let Some(b) = tap.as_deref_mut() {
                    b.l[s] = pl;
                    b.r[s] = pr;
                }
                bus.meter_peak = bus.meter_peak.max(math::abs(pl)).max(math::abs(pr));
                bus.meter_sum_sq += ((pl * pl + pr * pr) * 0.5) as f64;
                bus.meter_samples += 1;
                output_l[s] += pl;
                output_r[s] += pr;
            }
        }

        // Process global send effects (wet-only returns, scaled by wet levels)
        let (dwet_to, rwet_to) = (self.delay_wet_level, self.reverb_wet_level);
        // Always tick the sends: their tails must ring out (and freeze must
        // hold) after every track has gone silent.
        let duck_delay = self.delay_sidechain;
        let duck_reverb = self.reverb_sidechain;
        for s in 0..len {
            let sc = self.sc_curve[s];
            let dwet = glide(&mut self.delay_wet_heard, dwet_to);
            let rwet = glide(&mut self.reverb_wet_heard, rwet_to);
            let (mut dl, mut dr) = self.send_delay.process_stereo_wet(delay_in_l[s], delay_in_r[s]);
            if !self.delay_return.nodes.is_empty() {
                (dl, dr) = self.delay_return.process_stereo(dl, dr);
            }
            if duck_delay > 0.0 {
                let g = 1.0 - duck_delay * sc;
                dl *= g;
                dr *= g;
            }
            output_l[s] += dl * dwet;
            output_r[s] += dr * dwet;
            if let Some(t) = taps.as_deref_mut() {
                t.delay.l[s] = dl * dwet;
                t.delay.r[s] = dr * dwet;
            }
            let (mut rl, mut rr) = self.send_reverb.process(reverb_in_l[s], reverb_in_r[s]);
            if !self.reverb_return.nodes.is_empty() {
                (rl, rr) = self.reverb_return.process_stereo(rl, rr);
            }
            if duck_reverb > 0.0 {
                let g = 1.0 - duck_reverb * sc;
                rl *= g;
                rr *= g;
            }
            output_l[s] += rl * rwet;
            output_r[s] += rr * rwet;
            if let Some(t) = taps.as_deref_mut() {
                t.reverb.l[s] = rl * rwet;
                t.reverb.r[s] = rr * rwet;
            }
        }
        // They settle when the period is over: `start_period`.
        self.sent = true;

        // Master level and the master chain. There used to be a gain here too
        // that scaled each scene by 1/sqrt(its active tracks), so a breakdown
        // of two tracks played 4 dB over a drop of five at the same levels.
        // It kept full scenes from clipping before the engine levelled and
        // limited every song; after that, all it did was bend the shape a
        // song wrote, and make `level` mean something different per scene.
        let g = self.master_level;
        let chain = !self.master_fx.nodes.is_empty();
        for s in 0..len {
            let (in_l, in_r) = (output_l[s] * g, output_r[s] * g);
            self.master_in_peak = self.master_in_peak.max(math::abs(in_l)).max(math::abs(in_r));
            self.master_in_sum_sq += (in_l * in_l + in_r * in_r) as f64;
            self.master_in_samples += 2;
            (output_l[s], output_r[s]) = if chain { self.master_fx.process_stereo(in_l, in_r) } else { (in_l, in_r) };
        }

        for s in 0..len {
            (output_l[s], output_r[s]) = self.output.process(output_l[s], output_r[s]);
        }

        self.track_bufs_l = track_bufs_l;
        self.track_bufs_r = track_bufs_r;
        self.grid_pos = (self.grid_pos + len) % BLOCK_SIZE;
        self.since_period += len;
        if left == 0 {
            self.in_period = false;
        }
        if let Some(t) = taps.as_deref_mut() {
            for (h, tr) in t.held.iter_mut().zip(self.tracks.iter()) {
                *h = tr.active && (tr.current_notes_count > 0 || tr.gate_samples_remaining > 0.0);
            }
        }
        self.taps = taps;
    }
}
