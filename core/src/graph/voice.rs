extern crate alloc;
use crate::graph::reach::{ArgMoves, ARG_STEP};
use alloc::boxed::Box;

use crate::graph::{GraphTemplate, MAX_GRAPH_NODES};
use crate::graph::node::{BarClock, NodeKind, NodeSpec};
use crate::analog::{self, Walk};
use crate::primitives::oscillator::Waveform;
use crate::math;
use crate::rng::stir;
use crate::{BLOCK_SIZE, MAX_VOICES};

/// Voices kept beyond the ones that play, for a stolen voice to fade out in
/// while the note that took its place starts in another: the new note is not
/// late and the old one is not cut. As many as the voices that play, so a
/// whole chord struck on a full instrument finds every voice it steals a
/// place to fade in. With every spare busy fading (more than `MAX_VOICES`
/// steals inside one fade), the quietest of the fading ones is taken as it
/// is: of notes struck on one sample that is one that has not sounded yet.
pub const SPARE_VOICES: usize = MAX_VOICES;
const POOL: usize = MAX_VOICES + SPARE_VOICES;

/// How long a stolen voice takes to fade: 4 ms, as samples.
const STEAL_FADE: u32 = crate::at_rate(176) as u32;
/// What the measure of a voice's level falls by each sample: 60 dB in 50 ms
/// (0.99687 at 44.1 kHz), so it follows a release and forgets a transient.
const LEVEL_FALL: f32 = crate::per_sample(0.996_872);

/// Who struck a note: the track's own pattern, or a key played into the
/// track live. A note-off ends only a strike of its own source, so a key held
/// on the note the pattern plays is not ended by the pattern, nor the
/// pattern's note by the key coming up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Pattern,
    Live,
}

/// What `analog` makes of a voice for the note it plays: see
/// [`crate::analog`]. Untouched, and unread, on an instrument without it.
struct Loose {
    /// What each oscillator's frequency is multiplied by, in the order of
    /// the template's `osc_nodes`.
    tune: [f32; MAX_GRAPH_NODES],
    /// The voice's level against the others, and this note's against the last.
    level: f32,
    /// The gain on the voice now, `level` and where its walk is, and what it
    /// moves by each sample until the walk's next step.
    amp: f32,
    amp_step: f32,
    /// Samples since the walks last stepped.
    count: u32,
    cutoff: Walk,
    width: Walk,
    loud: Walk,
    /// What the cutoff walk has multiplied the filters' cutoffs by so far.
    cutoff_now: f32,
}

impl Loose {
    const fn new() -> Self {
        Self {
            tune: [1.0; MAX_GRAPH_NODES],
            level: 1.0,
            amp: 1.0,
            amp_step: 0.0,
            count: 0,
            cutoff: Walk::new(),
            width: Walk::new(),
            loud: Walk::new(),
            cutoff_now: 1.0,
        }
    }
}

/// A single voice: owns per-voice DSP node state on the heap.
pub struct Voice {
    pub nodes: [Option<Box<NodeKind>>; MAX_GRAPH_NODES],
    pub note: u8,
    pub velocity: f32,
    pub active: bool,
    pub age: u32,
    /// The key is still down: set by a strike, cleared by its note-off. A
    /// voice that is active and not held is ringing out its release.
    pub held: bool,
    /// Which strike of the instrument this is, to tell the latest of two
    /// voices held on one note.
    pub strike: u32,
    /// Who struck it: only a note-off from the same source releases it.
    pub source: Source,
    /// The pitch the oscillators are at, in Hz, and the slide towards the
    /// next: the ratio it is multiplied by each sample, how many samples are
    /// left, and where it lands.
    freq: f32,
    glide_ratio: f32,
    glide_left: u32,
    glide_to: f32,
    /// Samples left of the fade a stolen voice goes out by; 0 for a voice
    /// that was not stolen.
    fade_left: u32,
    /// How loud the voice is now: the peak of what it put out, falling by
    /// `LEVEL_FALL` a sample. Counted per sample, so the voice a steal picks
    /// does not depend on how the blocks fell.
    level: f32,
    loose: Loose,
    /// Where the note sits with the instrument's `spread`
    /// ([`crate::stereo::seat`]); the middle without one.
    seat: crate::stereo::Seat,
}

impl Default for Voice {
    fn default() -> Self {
        Self::new()
    }
}

impl Voice {
    pub fn new() -> Self {
        Self {
            nodes: core::array::from_fn(|_| None),
            note: 0,
            velocity: 0.0,
            active: false,
            age: 0,
            held: false,
            strike: 0,
            source: Source::Pattern,
            freq: 0.0,
            glide_ratio: 1.0,
            glide_left: 0,
            glide_to: 0.0,
            fade_left: 0,
            level: 0.0,
            loose: Loose::new(),
            seat: crate::stereo::Seat::new(),
        }
    }

    /// Stolen: the voice plays on for a few milliseconds, fading, and is no
    /// longer anybody's note.
    fn steal(&mut self) {
        self.held = false;
        self.fade_left = STEAL_FADE;
    }

    /// True for a voice that counts against the instrument's polyphony: one
    /// that sounds and was not stolen.
    fn sounding(&self) -> bool {
        self.active && self.fade_left == 0
    }

    /// The voice's nodes, allocated once for `template`: a note renews them
    /// in place, so playing never allocates. Each note used to box a fresh
    /// node per node of the graph, running the allocator on the audio thread
    /// thousands of times a minute.
    pub fn allocate(&mut self, template: &GraphTemplate) {
        for i in 0..MAX_GRAPH_NODES {
            self.nodes[i] = (i < template.node_count as usize).then(|| Box::new(template.specs[i].instantiate()));
        }
    }

    /// Initialize this voice for a new note.
    pub fn init(&mut self, template: &GraphTemplate, note: u8, velocity: f32) {
        for i in 0..template.node_count as usize {
            match self.nodes[i] {
                Some(ref mut node) => node.renew(&template.specs[i]),
                // A voice that was never allocated for this template.
                None => self.nodes[i] = Some(Box::new(template.specs[i].instantiate())),
            }
        }
        for node in self.nodes[template.node_count as usize..].iter_mut() {
            *node = None;
        }
        self.note = note;
        self.velocity = velocity;
        self.active = true;
        self.held = true;
        self.age = 0;
        self.fade_left = 0;
        self.level = 0.0;

        self.glide_left = 0;
        self.tune(template, math::midi_to_freq(note));

        for &n in &template.env_nodes[..template.env_count as usize] {
            let idx = n as usize;
            if let Some(ref mut node) = self.nodes[idx] {
                node.gate_on();
            }
        }

        // Gate on + set velocity for filter envelope nodes
        for &n in &template.filter_nodes[..template.filter_count as usize] {
            let idx = n as usize;
            if let Some(ref mut node) = self.nodes[idx] {
                node.set_velocity(velocity);
                node.gate_on();
            }
        }
    }

    /// Put every oscillator on `freq`, each at its own offset from it.
    fn tune(&mut self, template: &GraphTemplate, freq: f32) {
        self.freq = freq;
        for i in 0..template.osc_count as usize {
            let idx = template.osc_nodes[i] as usize;
            if let Some(ref mut node) = self.nodes[idx] {
                let offset = template.osc_pitch_offsets[i];
                let f = if offset != 0.0 { freq * math::pow2(offset / 12.0) } else { freq };
                node.set_frequency(if template.analog > 0.0 { f * self.loose.tune[i] } else { f });
            }
        }
        // A `key` reads the pitch of the voice, a slide included, not any
        // one oscillator's offset or detune.
        let mut keys = template.key_mask;
        while keys != 0 {
            let idx = keys.trailing_zeros() as usize;
            keys &= keys - 1;
            if let Some(ref mut node) = self.nodes[idx] {
                node.set_key(freq);
            }
        }
    }

    /// Make this voice, just struck, the voice `analog` says it is: note
    /// number `hit` of its instrument, on the card that note falls to.
    /// `resonance` is a lock the step put on the filters' resonance, which
    /// the card's own difference is added to as it is to the written one.
    ///
    /// The card gives the tuning of the voice and of each oscillator in it,
    /// each filter's cutoff and resonance, how long the envelopes take and
    /// how loud the voice is. The note gives where each oscillator is in its
    /// cycle and on its drift, a little on the attack and the decay, and its
    /// level. A `kick`, a `hat`, a `snare`, a `clap`, a pitch-swept or a
    /// fixed oscillator are left exactly as they are: a drum's pitch and the
    /// phase it starts on are its sound.
    fn loosen(&mut self, template: &GraphTemplate, hit: u32, resonance: Option<f32>) {
        let a = template.analog;
        let seed = template.seed;
        let card = analog::card_of(hit);
        let note = crate::rng::stir(seed ^ 0x9E37_79B9, hit);

        let voice_cents = analog::spread(seed, 1, card) * analog::TUNE_VOICE_CENTS;
        for i in 0..template.osc_count as usize {
            let idx = template.osc_nodes[i] as usize;
            let locked = template.locked_mask & (1 << idx) != 0;
            // The node's own number, not its place in the graph: a node
            // declared before this one leaves its differences alone.
            let key = template.keys[idx];
            let own = if locked { 0.0 } else { analog::bi(stir(seed, key), 0x100 + card) * analog::TUNE_OSC_CENTS };
            self.loose.tune[i] = analog::cents((voice_cents + own) * a);
            if let Some(NodeKind::Osc(osc)) = self.nodes[idx].as_deref_mut() {
                let phase = (!locked).then(|| crate::rng::stir_unit(stir(note, key), 0x200));
                // Those in step share one drift, and so keep their ratio.
                let walk = if locked { stir(note, 0x2ff) } else { stir(stir(note, key), 0x300) };
                osc.loosen(walk, 1.0 + analog::DRIFT_MORE * a, phase);
            }
        }
        self.tune(template, self.freq);

        self.loose.cutoff.start(crate::rng::stir(note, 1));
        self.loose.width.start(crate::rng::stir(note, 2));
        self.loose.loud.start(crate::rng::stir(note, 3));
        self.loose.count = 0;

        let walk = math::pow2(self.loose.cutoff.value() * analog::CUTOFF_WALK_OCTAVES * a);
        self.loose.cutoff_now = walk;
        let width = self.loose.width.value() * analog::WIDTH_WALK * a;
        for idx in 0..template.node_count as usize {
            let bit = 1u32 << idx;
            let spec = &template.specs[idx];
            if template.pulse_mask & bit != 0 {
                if let (Some(NodeKind::Osc(osc)), NodeSpec::Osc { waveform: Waveform::Pulse(d), .. }) =
                    (self.nodes[idx].as_deref_mut(), spec)
                {
                    osc.set_duty(*d + width);
                }
            }
            // How long this card's envelopes take, and this note's attack and decay.
            let (own, own_note) = (stir(seed, template.keys[idx]), stir(note, template.keys[idx]));
            let times = || {
                let k = 1.0 + analog::spread(own, 0x400, card) * analog::ENV_VOICE * a;
                let attack = k * (1.0 + analog::bi(own_note, 0x500) * analog::ENV_NOTE * a);
                let decay = k * (1.0 + analog::bi(own_note, 0x600) * analog::ENV_NOTE * a);
                (attack, decay, k)
            };
            if let Some(NodeKind::Env(env)) = self.nodes[idx].as_deref_mut() {
                let (ka, kd, kr) = times();
                env.stretch(ka, kd, kr);
            }
            if template.filter_mask & bit == 0 {
                continue;
            }
            let off = math::pow2(analog::spread(own, 0x700, card) * analog::CUTOFF_OCTAVES * a);
            let k = off * walk;
            let more = analog::bi(own, 0x800 + card) * analog::RESONANCE * a;
            // A step's lock reaches the filters it reaches without `analog`:
            // those with an envelope of their own. The others keep what
            // they were written with.
            let lock =
                resonance.filter(|_| template.filter_nodes[..template.filter_count as usize].contains(&(idx as _)));
            // Never over the top of what the filter was written with or
            // locked to, where a filter that was only ringing would start
            // to sing.
            let res = |written: f32| {
                let from = lock.unwrap_or(written);
                math::clamp(from + more, 0.0, from.max(written).max(0.95))
            };
            match (self.nodes[idx].as_deref_mut(), spec) {
                (Some(NodeKind::Ladder(m)), NodeSpec::Ladder { resonance, .. }) => {
                    m.base_cutoff *= k;
                    m.env_depth *= off;
                    m.lfo_depth *= off;
                    m.filter.set_params(m.base_cutoff, res(*resonance));
                    m.filter_r.set_params(m.base_cutoff, res(*resonance));
                    if m.env_depth > 0.0 {
                        let (ka, kd, kr) = times();
                        m.env.stretch(ka, kd, kr);
                    }
                }
                (Some(NodeKind::Biquad(m)), NodeSpec::Biquad { resonance, .. }) => {
                    m.base_cutoff *= k;
                    m.env_depth *= off;
                    m.lfo_depth *= off;
                    m.filter.set_resonance(m.base_cutoff, res(*resonance));
                    m.filter_r.set_resonance(m.base_cutoff, res(*resonance));
                    if m.env_depth > 0.0 {
                        let (ka, kd, kr) = times();
                        m.env.stretch(ka, kd, kr);
                    }
                }
                (Some(NodeKind::Svf(m)), NodeSpec::Svf { resonance, .. }) => {
                    m.base_cutoff *= k;
                    m.env_depth *= off;
                    m.lfo_depth *= off;
                    m.filter.set_params(m.base_cutoff, res(*resonance));
                    m.filter_r.set_params(m.base_cutoff, res(*resonance));
                    if m.env_depth > 0.0 {
                        let (ka, kd, kr) = times();
                        m.env.stretch(ka, kd, kr);
                    }
                }
                _ => {}
            }
        }

        self.loose.level =
            analog::db((analog::spread(seed, 2, card) * analog::LEVEL_DB + analog::bi(note, 4) * analog::NOTE_DB) * a);
        self.loose.amp = self.loose.level * analog::db(self.loose.loud.value() * analog::LEVEL_WALK_DB * a);
        self.loose.amp_step = 0.0;
    }

    /// One sample of an `analog` voice's life: the gain on it now. Every
    /// [`analog::TICK`] samples its walks take a step, and the filters, the
    /// pulses and the level follow them.
    #[inline]
    fn wander(&mut self, template: &GraphTemplate) -> f32 {
        self.loose.count += 1;
        if self.loose.count >= analog::TICK {
            self.loose.count = 0;
            self.wander_step(template);
        }
        self.loose.amp += self.loose.amp_step;
        self.loose.amp
    }

    fn wander_step(&mut self, template: &GraphTemplate) {
        let a = template.analog;
        let l = &mut self.loose;
        let to = l.level * analog::db(l.loud.step() * analog::LEVEL_WALK_DB * a);
        l.amp_step = (to - l.amp) / analog::TICK as f32;

        let walk = math::pow2(l.cutoff.step() * analog::CUTOFF_WALK_OCTAVES * a);
        // Multiplied onto wherever the cutoff is, so a lock, a knob or an
        // automation that moved it meanwhile keeps what it set.
        let by = walk / l.cutoff_now;
        l.cutoff_now = walk;
        let mut filters = template.filter_mask;
        while filters != 0 {
            let idx = filters.trailing_zeros() as usize;
            filters &= filters - 1;
            // A filter something already moves reads its new base on its
            // own; one that stands still has to be told.
            match self.nodes[idx].as_deref_mut() {
                Some(NodeKind::Ladder(m)) => {
                    m.base_cutoff *= by;
                    if m.env_depth <= 0.0 && m.lfo_depth <= 0.0 && m.cut_mod.is_none() && m.glide_to <= 0.0 {
                        m.filter.set_cutoff(m.base_cutoff);
                        m.filter_r.set_cutoff(m.base_cutoff);
                    }
                }
                Some(NodeKind::Biquad(m)) => {
                    m.base_cutoff *= by;
                    if m.env_depth <= 0.0 && m.lfo_depth <= 0.0 && m.glide_to <= 0.0 {
                        m.filter.set_cutoff(m.base_cutoff);
                        m.filter_r.set_cutoff(m.base_cutoff);
                    }
                }
                Some(NodeKind::Svf(m)) => {
                    m.base_cutoff *= by;
                    if m.env_depth <= 0.0 && m.lfo_depth <= 0.0 && m.cut_mod.is_none() && m.glide_to <= 0.0 {
                        m.filter.set_cutoff(m.base_cutoff);
                        m.filter_r.set_cutoff(m.base_cutoff);
                    }
                }
                _ => {}
            }
        }

        let mut pulses = template.pulse_mask;
        if pulses != 0 {
            let width = self.loose.width.step() * analog::WIDTH_WALK * a;
            while pulses != 0 {
                let idx = pulses.trailing_zeros() as usize;
                pulses &= pulses - 1;
                if let (Some(NodeKind::Osc(osc)), NodeSpec::Osc { waveform: Waveform::Pulse(d), .. }) =
                    (self.nodes[idx].as_deref_mut(), &template.specs[idx])
                {
                    osc.set_duty(*d + width);
                }
            }
        }
    }

    /// Slide to `note` over the template's glide, in a straight line in
    /// pitch, with nothing started again: the envelopes carry on.
    fn slide(&mut self, template: &GraphTemplate, note: u8) {
        self.note = note;
        self.glide_to = math::midi_to_freq(note);
        self.glide_left = template.glide_samples.max(1);
        self.glide_ratio = math::pow(self.glide_to / self.freq.max(1.0), 1.0 / self.glide_left as f32);
    }

    /// One sample of a slide.
    #[inline]
    fn glide(&mut self, template: &GraphTemplate) {
        self.glide_left -= 1;
        let freq = if self.glide_left == 0 { self.glide_to } else { self.freq * self.glide_ratio };
        self.tune(template, freq);
    }

    /// The tempo, to the nodes of `mask` (one bit a node): those whose sweep
    /// is written in bars.
    fn set_bpm(&mut self, mask: u32, bpm: f32) {
        for (i, node) in self.nodes.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                if let Some(node) = node.as_deref_mut() {
                    node.set_bpm(bpm);
                }
            }
        }
    }

    /// Stop at once and forget everything: every node as it was built, with
    /// none of what the note left in it. No allocation, as for a new note.
    pub fn clear(&mut self, template: &GraphTemplate) {
        for (node, spec) in self.nodes.iter_mut().zip(template.specs[..template.node_count as usize].iter()) {
            if let Some(node) = node {
                node.renew(spec);
            }
        }
        self.active = false;
        self.held = false;
        self.fade_left = 0;
    }

    pub fn release(&mut self, template: &GraphTemplate) {
        self.held = false;
        for &n in &template.env_nodes[..template.env_count as usize] {
            let idx = n as usize;
            if let Some(ref mut node) = self.nodes[idx] {
                node.gate_off();
            }
        }
        for &n in &template.filter_nodes[..template.filter_count as usize] {
            let idx = n as usize;
            if let Some(ref mut node) = self.nodes[idx] {
                node.gate_off();
            }
        }
    }

    pub fn all_envelopes_idle(&self, template: &GraphTemplate) -> bool {
        if template.env_count == 0 {
            return true;
        }
        for &n in &template.env_nodes[..template.env_count as usize] {
            let idx = n as usize;
            if template.hold_mask & (1 << n) == 0 {
                continue;
            }
            if let Some(ref node) = self.nodes[idx] {
                if !node.is_idle() {
                    return false;
                }
            }
        }
        true
    }
}

/// Polyphonic instrument: template + voice pool + shared processing buffers.
pub struct Instrument {
    pub template: GraphTemplate,
    voices: [Voice; POOL],
    /// Per-node sample buffer, heap-allocated to avoid stack overflow.
    node_bufs: Box<[[f32; BLOCK_SIZE]; MAX_GRAPH_NODES]>,
    /// The right channel of each node, for an instrument some of whose
    /// nodes are stereo; none for any other.
    node_bufs_r: Option<Box<[[f32; BLOCK_SIZE]; MAX_GRAPH_NODES]>>,
    /// A stereo instrument's side signal for the block being made, and the
    /// highpass it leaves through.
    side: [f32; BLOCK_SIZE],
    side_floor: crate::stereo::SideFloor,
    /// Staged p-lock values, applied on next note_on().
    staged_cutoff: Option<f32>,
    staged_env_depth: Option<f32>,
    staged_resonance: Option<f32>,
    /// Notes started so far: the hit number a drum node with `vary=` sways
    /// by, and a `rand` or a `dust` draws from.
    hits: u32,
    /// A note was struck since [`Self::take_struck`] last asked: what a
    /// track that chokes another goes by.
    struck: bool,
    /// Samples since the start: where a `wander` is on its curve. The song
    /// engine sets it to the song's own count, so it runs on while the
    /// track is not rendered; alone, an instrument counts what it plays.
    clock: u32,
    /// Where the song is in bars, for an `lfo` with `bars=`. The song engine
    /// hands its own over ([`Self::set_beat`]); alone, an instrument counts
    /// from its first sample at the tempo it is told.
    beat: BarClock,
    /// The song's tempo, for the nodes whose sweep is written in bars; 0
    /// until somebody says, and they keep the rate they were built with.
    bpm: f32,
    /// Arguments of its nodes on their way somewhere: see [`Self::move_arg`].
    moves: ArgMoves,
    /// Samples rendered since the moves last stepped.
    since: usize,
}

impl Instrument {
    /// True when nothing is sounding and nothing is still releasing. A track
    /// whose level is 0 and whose instrument is idle is skipped whole by the
    /// song engine: no voices, no insert chain, no mix. That is what makes a
    /// rig of muted voices waiting to be brought in affordable, since `level`
    /// is a fast-path edit while scene membership is a structural one.
    pub fn is_idle(&self) -> bool {
        !self.voices.iter().any(|v| v.active)
    }
    pub fn new(template: GraphTemplate) -> Self {
        let mut voices: [Voice; POOL] = core::array::from_fn(|_| Voice::new());
        for v in voices.iter_mut() {
            v.allocate(&template);
        }
        let node_bufs_r = template.runs_stereo().then(|| Box::new([[0.0; BLOCK_SIZE]; MAX_GRAPH_NODES]));
        let moves = ArgMoves::for_nodes(template.node_count as usize);
        Self {
            template,
            voices,
            node_bufs: Box::new([[0.0; BLOCK_SIZE]; MAX_GRAPH_NODES]),
            node_bufs_r,
            side: [0.0; BLOCK_SIZE],
            side_floor: crate::stereo::SideFloor::new(),
            staged_cutoff: None,
            staged_env_depth: None,
            staged_resonance: None,
            hits: 0,
            struck: false,
            clock: 0,
            beat: BarClock::new(),
            bpm: 0.0,
            moves,
            since: 0,
        }
    }

    /// Take `arg` of node `node` to `value` over a few milliseconds
    /// ([`crate::graph::reach`]), in the template every note from here on
    /// is made from and in the voices sounding now. False if there is no
    /// such node or it has no such argument: nothing is touched then.
    pub fn move_arg(&mut self, node: usize, arg: &'static str, value: f32) -> bool {
        if node >= self.template.node_count as usize {
            return false;
        }
        let Some(from) = self.template.specs[node].arg(arg) else { return false };
        let value = self.template.specs[node].arg_within(arg, value);
        if !self.moves.aim(node, arg, value, || from) {
            self.put_arg(node, arg, value);
        }
        true
    }

    /// `arg` of `node` at `value` from this sample on, with no slide:
    /// where a lane starts. False as [`Self::move_arg`].
    pub fn set_arg_now(&mut self, node: usize, arg: &'static str, value: f32) -> bool {
        if node >= self.template.node_count as usize {
            return false;
        }
        let Some(from) = self.template.specs[node].arg(arg) else { return false };
        let value = self.template.specs[node].arg_within(arg, value);
        self.moves.put(node, arg, value, || from);
        self.put_arg(node, arg, value);
        true
    }

    /// `arg` of `node` at `value` now: in the template, and in every voice.
    fn put_arg(&mut self, node: usize, arg: &'static str, value: f32) {
        let Some(spec) = self.template.specs.get_mut(node) else { return };
        if let Some(slot) = spec.arg_slot(arg) {
            *slot = value;
        }
        let spec = *spec;
        for voice in self.voices.iter_mut().filter(|v| v.active) {
            if let Some(n) = voice.nodes.get_mut(node).and_then(|n| n.as_deref_mut()) {
                n.put_arg(&spec, arg);
            }
        }
    }

    /// Every argument that was moved, back on its way to what is written.
    pub fn home_args(&mut self) {
        self.moves.home();
    }

    /// True once for every sample a note was struck on, a slide not counted.
    pub fn take_struck(&mut self) -> bool {
        core::mem::take(&mut self.struck)
    }

    /// Choked, as an open hat is by the closed one: every voice that has
    /// sounded fades out over the 4 ms a stolen voice does, where it is, and
    /// is nobody's note any more. A note struck on this very sample has not
    /// sounded yet and plays whole, and so does every note after it.
    pub fn choke(&mut self) {
        for voice in self.voices.iter_mut() {
            if voice.sounding() && voice.age > 0 {
                voice.steal();
            }
        }
    }

    /// The song's tempo: a sweep written in bars (`phaser(bars=4)`) takes
    /// its rate from it, in the voices that are sounding now and in every
    /// note from here on. Nothing told a voice before, and such a node swept
    /// at the rate it has with no `bars=` at all, whatever the tempo.
    pub fn set_bpm(&mut self, bpm: f32) {
        self.bpm = bpm;
        self.beat.set_bpm(bpm, self.clock);
        let mask = self.template.tempo_mask;
        if mask == 0 {
            return;
        }
        for voice in self.voices.iter_mut() {
            voice.set_bpm(mask, bpm);
        }
    }

    /// Stage per-step parameter locks to be applied on the next note_on().
    pub fn stage_plock(&mut self, cutoff: Option<f32>, env_depth: Option<f32>, resonance: Option<f32>) {
        self.staged_cutoff = cutoff;
        self.staged_env_depth = env_depth;
        self.staged_resonance = resonance;
    }

    /// Strike `note` from the track's pattern.
    pub fn note_on(&mut self, note: u8, velocity: f32) {
        self.note_on_from(note, velocity, Source::Pattern);
    }

    /// Strike `note` from `source`: its note-off has to come from the same one.
    pub fn note_on_from(&mut self, note: u8, velocity: f32, source: Source) {
        self.struck = true;
        // At the limit, a voice gives way: of those already releasing the
        // quietest, else the oldest (the first of the oldest). It is not cut:
        // it fades out where it is while the note starts in another voice.
        if self.voices.iter().filter(|v| v.sounding()).count() >= MAX_VOICES {
            let mut quietest: Option<(usize, f32)> = None;
            // The oldest by the order they were struck in: notes struck on
            // one sample are as old as each other by `age`.
            let mut oldest: Option<(usize, u32)> = None;
            for (i, v) in self.voices.iter().enumerate() {
                if !v.sounding() {
                    continue;
                }
                if !v.held && quietest.is_none_or(|(_, l)| v.level < l) {
                    quietest = Some((i, v.level));
                }
                let back = self.hits.wrapping_sub(v.strike);
                if oldest.is_none_or(|(_, b)| back > b) {
                    oldest = Some((i, back));
                }
            }
            let victim = quietest.map(|(i, _)| i).or(oldest.map(|(i, _)| i)).unwrap_or(0);
            self.voices[victim].steal();
        }
        // A free voice; with none, the quietest of the fading ones (the
        // first of equals): what is cut is the least there is to cut.
        let idx = self.voices.iter().position(|v| !v.active).unwrap_or_else(|| {
            let mut quietest = (0usize, f32::INFINITY);
            for (i, v) in self.voices.iter().enumerate() {
                if v.fade_left > 0 && v.level < quietest.1 {
                    quietest = (i, v.level);
                }
            }
            quietest.0
        });
        self.voices[idx].init(&self.template, note, velocity);
        self.voices[idx].seat = crate::stereo::Seat::new();
        if self.template.spread > 0.0 {
            self.seat(idx);
        }
        let hit = self.hits;
        self.voices[idx].strike = hit;
        self.voices[idx].source = source;
        self.hits = self.hits.wrapping_add(1);
        // Each oscillator somewhere along its drift, another place for each
        // note: made anew with the note, it would begin the walk again from
        // the note itself, the same curve every time. The place goes by the
        // moment of the song and the note, not by how many notes came
        // before: a track that sat out a scene comes back to the drift a
        // track that never left has. Oscillators in step with each other
        // (one modulating or syncing another) share one walk: a ratio a few
        // cents off is another timbre, not a detune.
        let moment = crate::rng::stir(self.clock, note as u32);
        for i in 0..self.template.osc_count as usize {
            let n = self.template.osc_nodes[i] as usize;
            if let (Some(NodeKind::Osc(osc)), NodeSpec::Osc { drift_seed, .. }) =
                (self.voices[idx].nodes[n].as_deref_mut(), &self.template.specs[n])
            {
                let walk = if self.template.locked_mask & (1 << n) != 0 { 0x2ff } else { *drift_seed };
                osc.osc.start_drift(crate::rng::stir(walk, moment), 1.0);
            }
        }

        // A drum node that sways is made again for its hit number, in its own box.
        for i in 0..self.template.node_count as usize {
            let spec = &self.template.specs[i];
            if spec.sways() {
                if let Some(node) = self.voices[idx].nodes[i].as_deref_mut() {
                    node.renew_hit(spec, hit);
                }
            }
        }

        // A node that sweeps in bars was made anew with the note: the tempo again.
        let tempo = self.template.tempo_mask;
        if tempo != 0 && self.bpm > 0.0 {
            self.voices[idx].set_bpm(tempo, self.bpm);
        }

        // A random node is made again for this note's number and moment.
        let random = self.template.random_mask;
        if random != 0 {
            for i in 0..self.template.node_count as usize {
                if random & (1 << i) != 0 {
                    if let Some(node) = self.voices[idx].nodes[i].as_deref_mut() {
                        node.strike(&self.template.specs[i], hit, self.clock, &self.beat);
                        node.set_velocity(velocity);
                    }
                }
            }
        }

        let locked_resonance = self.staged_resonance;

        // Apply staged p-lock values to filter nodes on the newly initialized
        // voice: both channels' filters, for a voice that runs stereo.
        let has_plocks =
            self.staged_cutoff.is_some() || self.staged_env_depth.is_some() || self.staged_resonance.is_some();

        if has_plocks {
            for i in 0..self.template.filter_count as usize {
                let node_idx = self.template.filter_nodes[i] as usize;
                if let Some(ref mut node) = self.voices[idx].nodes[node_idx] {
                    match node.as_mut() {
                        NodeKind::Ladder(m) => {
                            if let Some(cutoff) = self.staged_cutoff {
                                m.base_cutoff = cutoff;
                            }
                            if let Some(depth) = self.staged_env_depth {
                                m.env_depth = depth;
                            }
                            if let Some(res) = self.staged_resonance {
                                let cutoff = self.staged_cutoff.unwrap_or(m.base_cutoff);
                                m.filter.set_params(cutoff, res);
                                m.filter_r.set_params(cutoff, res);
                            }
                        }
                        NodeKind::Biquad(m) => {
                            if let Some(cutoff) = self.staged_cutoff {
                                m.base_cutoff = cutoff;
                            }
                            if let Some(depth) = self.staged_env_depth {
                                m.env_depth = depth;
                            }
                            if let Some(res) = self.staged_resonance {
                                let cutoff = self.staged_cutoff.unwrap_or(m.base_cutoff);
                                m.filter.set_resonance(cutoff, res);
                                m.filter_r.set_resonance(cutoff, res);
                            }
                        }
                        NodeKind::Svf(m) => {
                            if let Some(cutoff) = self.staged_cutoff {
                                m.base_cutoff = cutoff;
                            }
                            if let Some(depth) = self.staged_env_depth {
                                m.env_depth = depth;
                            }
                            if let Some(res) = self.staged_resonance {
                                let cutoff = self.staged_cutoff.unwrap_or(m.base_cutoff);
                                m.filter.set_params(cutoff, res);
                                m.filter_r.set_params(cutoff, res);
                            }
                        }
                        _ => {}
                    }
                }
            }

            // Clear staging
            self.staged_cutoff = None;
            self.staged_env_depth = None;
            self.staged_resonance = None;
        }

        // Last, so that what the card adds is added to the note as it stands.
        if self.template.analog > 0.0 {
            self.voices[idx].loosen(&self.template, hit, locked_resonance);
        }
    }

    /// Slide to `note` instead of starting one: what `~note` asks for.
    /// `held` is what the track holds, in the order it started them. A slide
    /// is one line, so the last of them slides -- the newest voice still held
    /// on it -- and the others are released: after a chord, one note travels
    /// and the rest end, as on a `bass`, which only ever had the last. False
    /// when the instrument has no `glide=` or no voice holds that note, and
    /// the caller starts a note as it always did.
    pub fn slide_to(&mut self, held: &[u8], note: u8) -> bool {
        if self.template.glide_samples == 0 {
            return false;
        }
        let Some((&from, others)) = held.split_last() else {
            return false;
        };
        let mut newest: Option<usize> = None;
        for (i, v) in self.voices.iter().enumerate() {
            if v.active && v.held && v.note == from && newest.is_none_or(|n| v.age < self.voices[n].age) {
                newest = Some(i);
            }
        }
        let Some(slides) = newest else {
            return false;
        };
        for &n in others {
            let other =
                self.voices.iter().enumerate().position(|(i, v)| i != slides && v.active && v.held && v.note == n);
            if let Some(i) = other {
                self.voices[i].release(&self.template);
            }
        }
        self.voices[slides].slide(&self.template, note);
        true
    }

    /// Release `note` struck by the track's pattern.
    pub fn note_off(&mut self, note: u8) {
        self.note_off_from(note, Source::Pattern);
    }

    /// With a `spread`, the note just struck in voice `idx` takes its place
    /// among the notes held, and whichever of those the new count leaves no
    /// place for moves to one ([`crate::stereo::seat`]). By the notes held
    /// and the order they were struck in, never by which voice of the pool a
    /// note landed in or by whether a released one has rung out yet.
    fn seat(&mut self, idx: usize) {
        let mut order = [(0usize, 0u32); POOL];
        let mut n = 0;
        for (i, v) in self.voices.iter().enumerate() {
            if i != idx && v.active && v.held {
                // Oldest first: the furthest back from this strike.
                let back = self.hits.wrapping_sub(v.strike);
                let mut at = n;
                while at > 0 && order[at - 1].1 < back {
                    order[at] = order[at - 1];
                    at -= 1;
                }
                order[at] = (i, back);
                n += 1;
            }
        }
        order[n] = (idx, 0);
        n += 1;
        let mut places = [0u8; POOL];
        for (place, &(i, _)) in places.iter_mut().zip(order[..n].iter()) {
            *place = self.voices[i].seat.place();
        }
        crate::stereo::seat(&mut places[..n]);
        for (&place, &(i, _)) in places.iter().zip(order[..n].iter()) {
            if i == idx || place != self.voices[i].seat.place() {
                self.voices[i].seat.sit(place, self.template.spread);
            }
        }
    }

    /// Release `note` struck by `source`: the latest strike of it from that
    /// source that is still held. A voice already releasing is never the one,
    /// nor one another source struck. A note struck again while its last
    /// strike still rings has two voices on it, the old one keeps releasing as
    /// a re-struck key does, and taking the first match by note number used to
    /// hand the new strike's note-off to the old voice: the new one was then
    /// held until it was stolen, ringing through every rest after it.
    pub fn note_off_from(&mut self, note: u8, source: Source) {
        let mut latest: Option<(usize, u32)> = None;
        for (i, v) in self.voices.iter().enumerate() {
            if v.active && v.held && v.note == note && v.source == source {
                // The distance back from the next strike, so the count wrapping changes nothing.
                let back = self.hits.wrapping_sub(v.strike);
                if latest.is_none_or(|(_, b)| back < b) {
                    latest = Some((i, back));
                }
            }
        }
        if let Some((i, _)) = latest {
            self.voices[i].release(&self.template);
        }
    }

    /// Process one block. Sums all active voices into `output`.
    pub fn process_block(&mut self, output: &mut [f32]) {
        self.render(output, false);
    }

    /// Process one block of an instrument that is stereo
    /// ([`GraphTemplate::stereo`]): the voices' middle as
    /// [`Self::process_block`] makes it, bit for bit when no node of it is
    /// stereo, and beside it their side signal -- each voice at its place,
    /// and what its own `pan`s put aside -- high-passed, so that nothing low
    /// leaves the middle. Left is the middle less the side, right the middle
    /// and the side: summed, the two are the middle twice and nothing else.
    pub fn process_block_stereo(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        let len = out_l.len().min(out_r.len()).min(BLOCK_SIZE);
        self.render(&mut out_l[..len], true);
        for ((l, r), &side) in out_l[..len].iter_mut().zip(out_r[..len].iter_mut()).zip(self.side[..len].iter()) {
            let side = self.side_floor.process(side);
            let mid = *l;
            *l = mid - side;
            *r = mid + side;
        }
    }

    /// The voices summed into `output`; with `wide`, their side signal into
    /// `self.side` as well.
    fn render(&mut self, output: &mut [f32], wide: bool) {
        let len = output.len().min(BLOCK_SIZE);

        for s in output[..len].iter_mut() {
            *s = 0.0;
        }
        if wide {
            self.side[..len].fill(0.0);
        }

        // Arguments on their way move a step every `ARG_STEP` samples,
        // counted across blocks. Each voice is run through the block alone,
        // so each is handed the values at those samples as it gets there
        // (`at_step`), and the moves themselves step once the voices are done.
        let moving = self.moves.any();
        let first_step = (ARG_STEP - self.since % ARG_STEP) % ARG_STEP;
        if moving {
            self.since = (self.since + len) % ARG_STEP;
        }

        let template = &self.template;
        let now = self.clock;
        let beat = self.beat;
        self.clock = self.clock.wrapping_add(len as u32);
        // Both channels of every node only where some node has two.
        let mut right = if wide { self.node_bufs_r.as_deref_mut() } else { None };

        for voice in self.voices.iter_mut() {
            if !voice.active {
                continue;
            }
            // A voice that was not run for a while finds the curve where
            // the clock is, not where it stopped.
            if template.random_mask != 0 {
                for i in 0..template.node_count as usize {
                    if template.random_mask & (1 << i) != 0 {
                        if let Some(node) = voice.nodes[i].as_deref_mut() {
                            node.keep_time(&template.specs[i], now, &beat);
                        }
                    }
                }
            }

            let out_idx = template.output_node as usize;

            // Process voice sample by sample using shared node buffers
            let loose = template.analog > 0.0;
            for s in 0..len {
                if voice.glide_left > 0 {
                    voice.glide(template);
                }
                if moving && s >= first_step && (s - first_step).is_multiple_of(ARG_STEP) {
                    self.moves.at_step((s - first_step) / ARG_STEP, |node, arg, value| {
                        let (Some(spec), Some(n)) = (template.specs.get(node), voice.nodes.get_mut(node)) else {
                            return;
                        };
                        let mut spec = *spec;
                        if let (Some(slot), Some(n)) = (spec.arg_slot(arg), n.as_deref_mut()) {
                            *slot = value;
                            n.set_arg(&spec, arg);
                        }
                    });
                }
                match right.as_deref_mut() {
                    Some(right) => {
                        template.run_frame_stereo(&mut self.node_bufs, right, s, &mut voice.nodes);
                        if loose {
                            let gain = voice.wander(template);
                            self.node_bufs[out_idx][s] *= gain;
                            right[out_idx][s] *= gain;
                        }
                    }
                    None => {
                        template.run_frame(&mut self.node_bufs, s, &mut voice.nodes);
                        if loose {
                            self.node_bufs[out_idx][s] *= voice.wander(template);
                        }
                    }
                }
            }
            // Left and right as the middle and the side, where they are.
            if let Some(right) = right.as_deref_mut() {
                for (l, r) in self.node_bufs[out_idx][..len].iter_mut().zip(right[out_idx][..len].iter_mut()) {
                    let (a, b) = (*l, *r);
                    *l = 0.5 * (a + b);
                    *r = 0.5 * (b - a);
                }
            }

            // Nothing that is not a number leaves a voice. An infinity or a
            // NaN let through would settle in whatever keeps state after it
            // (the track's inserts, the sends, the master) and silence the
            // song until it is rebuilt. Times zero every finite sample is
            // zero and anything else is NaN, so the block is checked with
            // one multiply and add a sample and no branch. A voice that
            // fails is dropped, its block with it, and its nodes made new.
            let mut bad = 0.0f32;
            for &b in self.node_bufs[out_idx][..len].iter() {
                bad += b * 0.0;
            }
            if bad.is_nan() {
                voice.clear(template);
                continue;
            }

            let vel = voice.velocity * template.output_gain;

            // The side: the middle at the voice's place, and whatever side
            // the voice made itself, faded as the middle is below.
            if wide {
                let mut fade = voice.fade_left;
                for s in 0..len {
                    let own = right.as_deref().map_or(0.0, |r| r[out_idx][s]);
                    let mut x = (own + voice.seat.step() * self.node_bufs[out_idx][s]) * vel;
                    if voice.fade_left > 0 {
                        fade -= 1;
                        let t = fade as f32 / STEAL_FADE as f32;
                        x *= t * t * (3.0 - 2.0 * t);
                    }
                    self.side[s] += x;
                    if voice.fade_left > 0 && fade == 0 {
                        break;
                    }
                }
            }

            // Mix output into buffer, keeping count of how loud the voice is.
            let mut level = voice.level;
            if voice.fade_left == 0 {
                for (o, &b) in output[..len].iter_mut().zip(self.node_bufs[out_idx][..len].iter()) {
                    let x = b * vel;
                    *o += x;
                    level = math::abs(x).max(level * LEVEL_FALL);
                }
                voice.level = level;
            } else {
                // A stolen voice on its way out: a smooth step down to nothing.
                for (o, &b) in output[..len].iter_mut().zip(self.node_bufs[out_idx][..len].iter()) {
                    voice.fade_left -= 1;
                    let t = voice.fade_left as f32 / STEAL_FADE as f32;
                    let x = b * vel * (t * t * (3.0 - 2.0 * t));
                    *o += x;
                    level = math::abs(x).max(level * LEVEL_FALL);
                    if voice.fade_left == 0 {
                        break;
                    }
                }
                voice.level = level;
                if voice.fade_left == 0 {
                    voice.active = false;
                    voice.held = false;
                    continue;
                }
            }

            voice.age += 1;

            if voice.all_envelopes_idle(template) {
                voice.active = false;
                voice.held = false;
            }
        }

        // The steps the voices were handed, taken: the template is where
        // the next note starts from.
        if moving && first_step < len {
            let specs = &mut self.template.specs;
            for _ in 0..(len - first_step).div_ceil(ARG_STEP) {
                self.moves.step(|node, arg, value| {
                    if let Some(slot) = specs.get_mut(node).and_then(|s| s.arg_slot(arg)) {
                        *slot = value;
                    }
                });
            }
        }
    }

    /// Where the clock is, from whoever keeps the time: the song engine,
    /// for every sample of the song whether or not this instrument played
    /// it, so a `wander` is a function of the song's position alone.
    pub fn set_clock(&mut self, clock: u32) {
        self.clock = clock;
    }

    /// Where the song is in bars, from whoever keeps the time: after a jump
    /// of the clock, or a swap that carries the position over.
    pub fn set_beat(&mut self, beat: BarClock) {
        self.beat = beat;
    }

    pub fn all_notes_off(&mut self) {
        for voice in self.voices.iter_mut() {
            if voice.active {
                voice.release(&self.template);
            }
        }
    }

    pub fn reset(&mut self) {
        for voice in self.voices.iter_mut() {
            voice.active = false;
            voice.held = false;
            voice.fade_left = 0;
        }
        // The next play counts its hits from the top, as a render does.
        self.hits = 0;
        self.struck = false;
        self.clock = 0;
        self.beat = BarClock::from_top(if self.bpm > 0.0 { self.bpm } else { 120.0 }, self.beat.beats());
        self.side_floor.reset();
    }
}
