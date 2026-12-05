//! The song engine: a compiled song, played.
//!
//! [`SongEngine`] owns everything a song needs to sound -- its instruments,
//! one copy per track that names them, the tracks that sequence them, the
//! buses, the two global sends and the master chain -- and renders it block
//! by block. The struct lives here; what it does is split by job across the
//! files below, each adding its own `impl SongEngine` block, so the render
//! loop, the sequencer and the live swap can each be read without the rest.

extern crate alloc;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use crate::dsl::compiler::{CompiledAutomation, CompiledPattern, CompiledScene, PlayPlan};
pub use crate::dsl::error::DslError;
use crate::effects::delay::Delay;
use crate::effects::hall::Hall;
use crate::output::OutputStage;
use crate::rng::Rng;
use crate::BLOCK_SIZE;

mod automation;
mod build;
mod bus;
mod control;
mod fx_chain;
mod held;
mod handover;
mod instrument;
mod looper;
mod meters;
mod mix;
mod scene;
mod sequencer;
mod track;
mod transport;

pub use automation::INLINE_NAME_CAP;
pub use meters::{TapBlock, Taps};
pub use track::MAX_TRACK_LEVEL;

use automation::ActiveAutomation;
use bus::SongBus;
use fx_chain::FxChain;
use instrument::SongInstrument;
use sequencer::PendingTrigger;
use track::TrackPlayback;

/// Self-contained engine for rendering DSL songs.
///
/// Uses graph-based and module-based instruments, named buses, pattern sequencing,
/// and arrangement playback with scene automation.
pub struct SongEngine {
    // Compiled data
    instruments: Vec<SongInstrument>,
    instrument_names: Vec<String>,
    /// Which live instrument a track plays for each compiled module it may
    /// name, flat: `inst_for[track * n_instruments + module]`. Every pair
    /// gets its own instance so no two tracks drive one set of voices.
    inst_for: Vec<usize>,
    n_instruments: usize,
    patterns: Vec<CompiledPattern>,
    /// The `play` plans the tracks and scene tracks index into.
    plays: Vec<PlayPlan>,

    // Playback tracks
    tracks: Vec<TrackPlayback>,
    track_names: Vec<String>,

    // Buses
    buses: Vec<SongBus>,

    // Global send effects (delay + reverb)
    send_delay: Delay,
    send_reverb: Box<Hall>,

    // Master FX chain
    master_fx: FxChain,
    /// `as <name>` per master node, for `auto master <name> <param>`.
    master_labels: Vec<Option<automation::InlineName>>,
    /// Loudness and the true-peak ceiling, after the master chain: see `output`.
    output: OutputStage,
    reverb_return: FxChain,
    delay_return: FxChain,
    reverb_sidechain: f32,
    delay_sidechain: f32,

    // Timing
    tempo: f32,
    samples_per_step: f32,
    sample_counter: f32,
    /// Samples played since the start: the clock every graph instrument is
    /// set to, so that a `wander` is where the song is and not where its
    /// track's rendering got to.
    song_clock: u32,
    current_step_duration: f32, // effective duration of current step (with swing)
    steps_per_bar: usize,

    // Groove / humanization
    swing: f32,             // 0.5 = straight, 0.67 = triplet feel (range 0.5-0.75)
    humanize_velocity: f32, // velocity jitter amount 0.0-1.0
    humanize_timing: f32,   // timing jitter amount 0.0-1.0
    /// Jitter on the step clock, which is one clock for the whole song. Every
    /// other random draw belongs to a track and lives on the track, so that
    /// this stream is not perturbed by how many tracks the song happens to
    /// have. See `TrackPlayback::rng`.
    timing_rng: Rng,

    // Master level (applied before master FX, matching reference Engine's 0.8)
    master_level: f32,

    // Automatic gain compensation for track summing

    // Sidechain compression
    sidechain_amount: f32,
    sc_envelope: f32,
    /// The send envelope at every sample of the block being rendered. The
    /// returns duck by it sample by sample; taking one value per block made
    /// their gain step every 128 samples when the kick hit, and that step
    /// is a click on a reverb tail.
    sc_curve: [f32; BLOCK_SIZE],
    kick_track_idx: Option<usize>,
    /// Song-wide `sidechain ... from=`; `None` falls back to the kick track.
    global_sc_source: Option<String>,
    /// One-pole coefficients for the source envelope. The release is what makes
    /// a duck read as a pump: too fast and the bass snaps back inside the kick,
    /// too slow and it never comes back.
    sc_attack_coeff: f32,
    sc_release_coeff: f32,
    /// Resolved once per scene: the audio path must not search by name.
    global_sc_idx: Option<usize>,

    // Scene effect overrides
    reverb_wet_level: f32,
    delay_wet_level: f32,
    /// The wet levels as heard, gliding like a track's level does.
    reverb_wet_heard: f32,
    delay_wet_heard: f32,

    // Automation state
    active_automations: Vec<ActiveAutomation>,
    /// The reverb's freeze as the text, a scene, `auto` or a knob set it,
    /// and as a pad holds it: frozen while either is.
    freeze_set: bool,
    freeze_pad: bool,
    /// What the hands hold: see `held.rs`.
    held: [crate::live::FastOp; held::MAX_HELD],
    held_count: usize,
    scene_step: usize,
    scene_total_steps: usize,
    /// Top-level `auto ... over N` lanes, of a song without scenes.
    lanes: Vec<CompiledAutomation>,
    /// The step they started on: 0 for a render, the swap bar's first step
    /// when this engine took over from another. See `automation.rs`.
    lane_origin: usize,

    // Arrangement
    scenes: Vec<CompiledScene>,
    arrangement: Vec<(usize, u32)>,
    arrangement_idx: usize,
    arrangement_bar_count: u32,
    current_bar: usize,
    global_step: usize,
    /// A loop of bars caught by hand. See `looper.rs`.
    looper: looper::Looper,

    // Pending nudge triggers: (samples_remaining, instrument_idx, midi_note, velocity)
    // Capacity is reserved up front; see `push_trigger` for what happens when it fills.
    pending_triggers: Vec<PendingTrigger>,

    // Band metering costs nine one-poles per track per sample, so it is off
    // unless a render report asks for it.
    band_metering: bool,
    master_in_peak: f32,
    master_in_sum_sq: f64,
    master_in_samples: u64,

    // Per-track render buffers, allocated once. The audio path takes them with
    // `mem::take` and puts them back, so a block never touches the allocator.
    track_bufs_l: Vec<[f32; BLOCK_SIZE]>,
    track_bufs_r: Vec<[f32; BLOCK_SIZE]>,
    /// Recomputed every period: a track that is muted and has nothing left
    /// ringing has its instrument skipped. Allocated once, like the buffers
    /// above.
    track_silent: Vec<bool>,
    /// Per track, how many blocks in a row it has had nothing playing and
    /// its chain has put out nothing: past `QUIET_BLOCKS` it is skipped too,
    /// fader up or not, until a note comes.
    track_quiet: Vec<u16>,
    /// Per track, whether its patterns play no notes at all: a voice only
    /// the keys or a pad play. Only such a track is skipped while idle, so a
    /// track of the song never has its chain's modulation stopped.
    track_rests: Vec<bool>,
    /// Per track, whether its chain and its place in the mix are skipped
    /// for the period being rendered: at rest when the period's first
    /// sample had passed. A note wakes it on its own sample.
    track_asleep: Vec<bool>,
    /// Whether the period being rendered has had its tracks put to rest
    /// (`track_silent` recomputed), which is done where its last stretch
    /// without an event begins.
    period_rested: bool,
    /// Per track, the loudest it got in the period being rendered, after
    /// its chain; -1 until it is heard in it. Counted into `track_quiet`
    /// when the period is over.
    track_peak: Vec<f32>,
    /// Per track, where in the part being rendered its chain and its mix
    /// start: 0, or the sample a sleeping track woke on.
    track_from: Vec<u8>,
    /// Samples since the last line of the grid periods are counted on:
    /// every `BLOCK_SIZE` from where the engine started.
    grid_pos: usize,
    /// Whether a period is under way: one that began with the engine
    /// running is played out even if the arrangement ends inside it.
    in_period: bool,
    /// Samples of the period being rendered that earlier parts covered.
    since_period: usize,
    /// What the parts of this period did that `start_period` finishes: the
    /// sidechain ran, the sends ran, the lanes were read.
    ducked: bool,
    sent: bool,
    lanes_ran: bool,

    /// What `tatum debug` listens to: every part of the last block on its own.
    /// `None` unless asked for; see [`Taps`].
    taps: Option<Box<Taps>>,
    taps_first: Option<Box<Taps>>,

    running: bool,
}
