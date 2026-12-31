//! What a track plays: a graph instrument or one of the built-in modules,
//! behind one enum so the engine drives them all the same way.

use crate::graph::voice::{Instrument, Source};
use crate::modules::bass::{BassModule, BassParam};
use crate::modules::beats::BeatsModule;
use crate::modules::fm::FmModule;
use crate::modules::input::InputModule;
use crate::modules::keys::KeysModule;
use crate::params::{self, ParamId, ModuleKind};
use crate::Module;

/// Wraps both graph-based instruments and real module instruments.
// large_enum_variant: boxing would put a pointer chase in front of every
// instrument on every sample, the engine's hottest loop, to save memory the
// engine has already reserved off-thread.
#[allow(clippy::large_enum_variant)]
pub(super) enum SongInstrument {
    Graph(Instrument),
    Bass(BassModule),
    Fm(FmModule),
    Keys(KeysModule),
    Beats(BeatsModule),
    /// A live signal: it plays what the engine is handed, not notes.
    Input(InputModule),
}

impl SongInstrument {
    pub(super) fn kind_str(&self) -> &'static str {
        match self {
            Self::Graph(_) => "graph",
            Self::Bass(_) => "bass",
            Self::Fm(_) => "fm",
            Self::Keys(_) => "keys",
            Self::Beats(_) => "beats",
            Self::Input(_) => "input",
        }
    }

    pub(super) fn note_on(&mut self, note: u8, velocity: f32) {
        match self {
            Self::Graph(inst) => inst.note_on(note, velocity),
            Self::Bass(m) => m.note_on(note, velocity),
            Self::Fm(m) => m.note_on(note, velocity),
            Self::Keys(m) => m.note_on(note, velocity),
            Self::Beats(m) => m.note_on(note, velocity),
            Self::Input(_) => {}
        }
    }

    /// A note played live into the track, a key or a pad. On a graph it is
    /// struck as live, so only [`Self::live_note_off`] ends it and the
    /// pattern's note-offs never do. The modules keep no source per voice.
    pub(super) fn live_note_on(&mut self, note: u8, velocity: f32) {
        match self {
            Self::Graph(inst) => inst.note_on_from(note, velocity, Source::Live),
            _ => self.note_on(note, velocity),
        }
    }

    /// End a note struck by [`Self::live_note_on`].
    pub(super) fn live_note_off(&mut self, note: u8) {
        match self {
            Self::Graph(inst) => inst.note_off_from(note, Source::Live),
            _ => self.note_off(note),
        }
    }

    /// Glide to a new note without retriggering envelopes, from the notes
    /// the track holds (`held`, the last one started last). Returns false
    /// when the instrument has no portamento, so the caller falls back to
    /// note_on. A `bass` has one voice and it slides; a graph slides the
    /// voice on the last held note and releases the others.
    pub(super) fn slide_to(&mut self, held: &[u8], note: u8, velocity: f32) -> bool {
        match self {
            Self::Bass(m) => {
                m.slide_to(note, velocity);
                true
            }
            // Only one whose oscillators say `glide=`.
            Self::Graph(inst) => inst.slide_to(held, note),
            _ => false,
        }
    }

    /// Bend every note the instrument plays by `ratio` of its frequency. A
    /// graph instrument or a drum kit has nothing to bend.
    pub(super) fn set_pitch_bend(&mut self, ratio: f32) {
        match self {
            Self::Bass(m) => m.pitch_bend_ratio = ratio,
            Self::Fm(m) => m.pitch_bend_ratio = ratio,
            Self::Keys(m) => m.pitch_bend_ratio = ratio,
            Self::Graph(_) | Self::Beats(_) | Self::Input(_) => {}
        }
    }

    /// True once after a note was struck on a graph instrument; a built-in
    /// module never says so, and chokes nothing.
    pub(super) fn take_struck(&mut self) -> bool {
        match self {
            Self::Graph(inst) => inst.take_struck(),
            _ => false,
        }
    }

    /// Fade out what a graph instrument is sounding; see
    /// [`Instrument::choke`].
    pub(super) fn choke(&mut self) {
        if let Self::Graph(inst) = self {
            inst.choke();
        }
    }

    pub(super) fn note_off(&mut self, note: u8) {
        match self {
            Self::Graph(inst) => inst.note_off(note),
            Self::Bass(m) => m.note_off(note),
            Self::Fm(m) => m.note_off(note),
            Self::Keys(m) => m.note_off(note),
            Self::Beats(m) => m.note_off(note),
            Self::Input(_) => {}
        }
    }

    fn process_block(&mut self, output: &mut [f32]) {
        match self {
            Self::Graph(inst) => inst.process_block(output),
            Self::Bass(m) => Module::process_block(m, output),
            Self::Fm(m) => Module::process_block(m, output),
            Self::Keys(m) => Module::process_block(m, output),
            Self::Beats(m) => Module::process_block(m, output),
            // `render_tracks` plays it, with the block's input at hand.
            Self::Input(_) => output.fill(0.0),
        }
    }

    /// Render into `out_l`/`out_r`, the part of a block that starts `offset`
    /// samples in; true when the instrument wrote both channels. Only the
    /// drum machine cares where the part is: its kick envelope feeds the
    /// sidechain by position in the block.
    pub(super) fn process_block_stereo_at(&mut self, out_l: &mut [f32], out_r: &mut [f32], offset: usize) -> bool {
        match self {
            Self::Beats(m) => {
                m.process_block_stereo_at(out_l, out_r, offset);
                true
            }
            // Keys pans its voices (unison spreads eight of them across the
            // field) and runs the chorus in stereo. Routing it through the mono
            // `process_block` downmixed all of that and then copied one channel
            // into the other.
            Self::Keys(m) => {
                m.process_block_stereo(out_l, out_r);
                true
            }
            Self::Fm(m) => {
                m.process_block_stereo(out_l, out_r);
                true
            }
            // A graph with a `spread` or a `pan` in it: its voices sit across
            // the field. Any other is the mono instrument it always was.
            Self::Graph(inst) if inst.template.stereo => {
                inst.process_block_stereo(out_l, out_r);
                true
            }
            _ => {
                self.process_block(out_l);
                false
            }
        }
    }

    /// True when the instrument is producing nothing and has nothing left
    /// releasing, so the engine can skip it whole.
    pub(super) fn is_idle(&self) -> bool {
        match self {
            Self::Graph(inst) => inst.is_idle(),
            Self::Bass(m) => m.is_idle(),
            Self::Fm(m) => m.is_idle(),
            Self::Keys(m) => m.is_idle(),
            Self::Beats(m) => m.is_idle(),
            Self::Input(m) => m.is_idle(),
        }
    }

    pub(super) fn stage_plock(&mut self, cutoff: Option<f32>, env_depth: Option<f32>, resonance: Option<f32>) {
        match self {
            Self::Graph(inst) => inst.stage_plock(cutoff, env_depth, resonance),
            Self::Bass(m) => {
                // Bass p-lock values are already normalized 0-1 (matching BassParam range)
                if let Some(v) = cutoff {
                    m.set_param(BassParam::Cutoff, v);
                }
                if let Some(v) = env_depth {
                    m.set_param(BassParam::CutoffEnv, v);
                }
                if let Some(r) = resonance {
                    m.set_param(BassParam::Resonance, r);
                }
            }
            // `keys` takes the filter locks per voice; it has no filter
            // envelope for `edepth` to reach. `fm` has no filter and a kit
            // none per drum: `plock_ignored` says so when a song writes them.
            Self::Keys(m) => m.stage_plock(cutoff, resonance),
            Self::Fm(_) | Self::Beats(_) | Self::Input(_) => {}
        }
    }

    pub(super) fn reset(&mut self) {
        match self {
            Self::Graph(inst) => inst.reset(),
            Self::Bass(m) => Module::reset(m),
            Self::Fm(m) => Module::reset(m),
            Self::Keys(m) => Module::reset(m),
            Self::Beats(m) => Module::reset(m),
            Self::Input(m) => m.reset(),
        }
    }

    /// The song's sample count, for what runs on it whether or not the
    /// instrument is rendered: a graph's `wander`.
    pub(super) fn set_clock(&mut self, clock: u32) {
        if let Self::Graph(inst) = self {
            inst.set_clock(clock);
        }
    }

    /// Where the song is in bars: a graph's `lfo(bars=)`.
    pub(super) fn set_beat(&mut self, beat: crate::graph::node::BarClock) {
        if let Self::Graph(inst) = self {
            inst.set_beat(beat);
        }
    }

    pub(super) fn set_bpm(&mut self, bpm: f32) {
        match self {
            Self::Graph(inst) => inst.set_bpm(bpm),
            Self::Bass(m) => m.set_bpm(bpm),
            Self::Fm(m) => m.set_bpm(bpm),
            Self::Keys(m) => m.set_bpm(bpm),
            Self::Beats(m) => m.set_bpm(bpm),
            Self::Input(_) => {}
        }
    }

    /// Set a parameter by name (for automation).
    /// An argument of one node of a graph instrument on its way to `value`
    /// ([`Instrument::move_arg`]); a module has no nodes.
    pub(super) fn move_arg(&mut self, node: usize, arg: &'static str, value: f32) -> bool {
        match self {
            Self::Graph(inst) => inst.move_arg(node, arg, value),
            _ => false,
        }
    }

    pub(super) fn set_arg_now(&mut self, node: usize, arg: &'static str, value: f32) -> bool {
        match self {
            Self::Graph(inst) => inst.set_arg_now(node, arg, value),
            _ => false,
        }
    }

    pub(super) fn home_args(&mut self) {
        if let Self::Graph(inst) = self {
            inst.home_args();
        }
    }

    pub(super) fn set_param_by_name(&mut self, name: &str, value: f32) -> bool {
        let kind = match self.module_kind() {
            Some(k) => k,
            None => return false, // graph instruments have no named params
        };
        match params::lookup(kind, name) {
            Some(spec) => apply_param(self, spec.id, value),
            None => false,
        }
    }

    /// The registry id of a named parameter, for a built-in module.
    pub(super) fn param_id(&self, name: &str) -> Option<ParamId> {
        params::lookup(self.module_kind()?, name).map(|s| s.id)
    }

    /// Registry kind for built-in modules; None for graph instruments.
    fn module_kind(&self) -> Option<ModuleKind> {
        match self {
            Self::Graph(_) => None,
            Self::Bass(_) => Some(ModuleKind::Bass),
            Self::Fm(_) => Some(ModuleKind::Fm),
            Self::Keys(_) => Some(ModuleKind::Keys),
            Self::Beats(_) => Some(ModuleKind::Beats),
            Self::Input(_) => Some(ModuleKind::Input),
        }
    }
}

/// Apply a registry-typed parameter to the right module. False when the id
/// belongs to another module kind: that is a caller bug, not a no-op.
pub(super) fn apply_param(inst: &mut SongInstrument, id: ParamId, value: f32) -> bool {
    match (inst, id) {
        (SongInstrument::Bass(m), ParamId::Bass(p)) => m.set_param(p, value),
        (SongInstrument::Fm(m), ParamId::Fm(p)) => m.set_param(p, value),
        (SongInstrument::Keys(m), ParamId::Keys(p)) => m.set_param(p, value),
        (SongInstrument::Beats(m), ParamId::Beats(p)) => m.set_param(p, value),
        (SongInstrument::Input(m), ParamId::Input(p)) => m.set_param(p, value),
        _ => return false,
    }
    true
}
