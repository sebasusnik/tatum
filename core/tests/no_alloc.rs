//! 8.10: the audio path must not touch the allocator. MIDI input, hardware and
//! any strict real-time use depend on it, and a block that allocates will
//! eventually block on a lock inside the allocator and drop out.
//!
//! A counting allocator is the only way to assert this rather than hope: the
//! per-block allocations that used to be here were invisible in every test.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

// Per thread, not per process. The tests in this file run in parallel, and
// with one counter for the whole process an allocation another test made
// while this one was counting was blamed on this one: a fast edit "freed 123
// times on the audio thread" once in a few runs. The audio path under test
// runs on the thread that counts.
thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    /// Frees, counted separately: a free takes the allocator's lock as much
    /// as an allocation does, but only the fast-edit test asks about them.
    static FREES: Cell<usize> = const { Cell::new(0) };
}

/// Count one on `counter` if this thread is counting. `try_with`: the
/// allocator also runs while a thread's locals are being torn down.
fn tally(counter: &'static std::thread::LocalKey<Cell<usize>>) {
    if COUNTING.try_with(|c| c.get()).unwrap_or(false) {
        let _ = counter.try_with(|n| n.set(n.get() + 1));
    }
}

fn counting(on: bool) {
    COUNTING.with(|c| c.set(on));
}

fn reset() {
    ALLOCS.with(|n| n.set(0));
    FREES.with(|n| n.set(0));
}

fn allocs() -> usize {
    ALLOCS.with(|n| n.get())
}

fn frees() -> usize {
    FREES.with(|n| n.get())
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        tally(&ALLOCS);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        tally(&FREES);
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        tally(&ALLOCS);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static A: Counting = Counting;

use tatum_core::song_engine::SongEngine;
use tatum_core::BLOCK_SIZE;

/// Drums with a nudge, an arpeggiated chord track, two buses, a capture window,
/// both sends and three scenes with automation: every path that used to
/// allocate per block, plus the one node that owns a large buffer.
const SONG: &str = r#"
tempo 128
scale A minor
sidechain 0.4

module beats kit { kick_level 1.0 }
module bass low { cutoff 0.4 }
module keys pad { cutoff 0.5 }

pattern beat  {
    kick:  X - - x  - - X -
    snare: - - - -  X - - -
}
pattern line  { 1.1 - 1.3 -  1.5 - 1.3 - }
pattern hold  { [1.3 3.3 5.3] .. .. .. .. .. .. .. }

bus drums
drums { in > compressor(-8, ratio=4) > master }

bus ghost
ghost { in > capture(1, speed=0.5, reverse=1) > master }

track beat { play beat using kit out > drums }
track bass { play line using low delay_send 0.2 out > ghost }
track pad  { play hold using pad arp up rate=16 octaves=2 reverb_send 0.4 out > master }

master { in > eq(low=2) > gain(0.8) > limiter > out }

scene a { track beat { play beat using kit } track bass { play line using low } }
scene b {
    auto low cutoff 0.2 > 0.8
    auto master gain 0.6 > 0.9
    track beat { play beat using kit }
    track pad  { play hold using pad }
}
scene c { track pad { play hold using pad } }
arrange { a x2 b x2 c x2 a x2 }
"#;

#[test]
fn rendering_blocks_never_allocates() {
    let mut engine = SongEngine::from_source(SONG).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];

    // Warm up outside the count: the first blocks cross the first scene change
    // and settle any lazily built state.
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }

    reset();
    counting(true);
    // Long enough to cross every scene boundary in the arrangement, which is
    // where automation lanes are rebuilt and tracks are reassigned.
    let mut heard = false;
    for _ in 0..8000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);

    let n = allocs();
    assert_eq!(n, 0, "the audio path allocated {} times over 8000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// The `kick` node, swaying from hit to hit and tuned by the note heard: a
/// kick is made again on every hit, in the box its voice already has.
#[test]
fn a_swaying_kick_never_allocates() {
    let src = r#"
tempo 128
instrument deep {
  kick(A1, start=900hz, snap=3ms, chirp=4khz, body=80ms, hold=90ms, sag=-2db, release=200ms, click=-30db, drive=0.3, vary=0.05, vary_pitch=0.02, heard=1) as k
  k > out
}
pattern four { C3 - - -  C3 - - -  C3 - - -  C3 - - - }
track kick { play four using deep }
"#;
    let mut engine = SongEngine::from_source(src).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..4000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "the kick allocated {} times over 4000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// The rest of the kit as nodes, every one swaying: a `tom` (the kick's
/// state), a `hat`, a `snare` and a `clap` are each made again on every hit,
/// by the hit's number, in the box their voice already has. The closed hat
/// chokes the open one: a fade in the voice it is in.
#[test]
fn the_drum_nodes_never_allocate() {
    let src = r#"
tempo 140
instrument low { tom(A2, click=-20db, drive=0.3, vary=10%) as t
  t > out }
instrument tick { hat(decay=90ms, vary=20%) as h
  h > out }
instrument ring { hat(decay=600ms, noise=60%) as h
  h > out }
instrument crack { snare(F#3, drive=0.4, vary=10%) as s
  s > out }
instrument room { clap(bursts=5, tail=400ms, vary=15%) as c
  c > out }
pattern four  { C3 - - -  C3 - - -  C3 - - -  C3 - - - }
pattern eight { C3 - C3 -  C3 - C3 -  C3 - C3 -  C3 C3 C3 C3 }
pattern back  { - - - -  C3 - - -  - - - -  C3 - - C3 }
track tom   { play four using low }
track hat   { play eight using tick choke open }
track open  { play back using ring }
track snare { play back using crack }
track clap  { play back using room }
"#;
    let mut engine = SongEngine::from_source(src).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..4000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "the drum nodes allocated {} times over 4000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// Modulation ports and the `svf`: a note-on renews every node in its box,
/// and gathering what flows into the ports is arrays on the stack.
const PORTS: &str = r#"
tempo 128
instrument abyss {
  osc saw(55) as a
  osc pulse(55, width=0.4, pitch=-12) as b
  osc saw(55, pitch=7) as slave
  lfo(0.25, 0.2) as pwm
  adsr(0.001, 0.2, 0.0, 0.1) as fenv
  b > gain(0.35) > a.fm
  pwm > b.width
  pwm > slave.pitch
  a > slave.sync
  a > mix
  b > mix
  slave > mix
  mix > svf(220, 0.45, morph=0.15) as filt
  fenv > gain(2.5) > filt.cutoff
  pwm > filt.morph
  filt > ladder(3000, 0.2) as lad
  b > gain(0.3) > lad.cutoff
  lad > gain(0.9) as trim
  trim > adsr(0.005, 0.1, 0.6, 0.1) as amp
  amp > out
}
pattern line { C2 - D#2 C2  - G2 - C3  C2 - - D#2  [C2 G2 C3] - A#1 - }
track bass { play line using abyss out > master }
master { in > svf(9000, 0.2, morph=0.0) > out }
"#;

#[test]
fn a_graph_with_ports_and_an_svf_never_allocates() {
    let mut engine = SongEngine::from_source(PORTS).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..4000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "a graph with ports allocated {} times over 4000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// The random sources: a dust pinging a filter and drawing two `rand`s, a
/// `wander` on the cutoff and on the dust's rate, an LFO another LFO speeds
/// up, a gain a `rand` moves. A note makes each of them again for its number
/// and its moment, in place.
const RANDOM: &str = r#"
tempo 140
instrument bubbles {
  dust(12hz, jitter=0.9, spread=14db, level=30db) as d
  rand(1.0) as where
  rand(0.2, glide=70ms) as bend
  rand(0.4) as loud
  wander(0.5hz, 0.5) as tide
  lfo(0.3, 1.0) as slow
  lfo(6, 0.02) as vib
  osc sine(55) as tone
  gain(0.2) as vol
  svf(900, 0.93, bandpass) as ping
  d > where.draw
  d > bend.draw
  d > ping
  where > ping.cutoff
  bend > ping.cutoff
  tide > ping.cutoff
  tide > d.rate
  slow > vib.rate
  vib > tone.pitch
  loud > vol.amount
  tone > vol
  vol > mix
  ping > mix
  mix > adsr(0.005, 0.1, 1.0, 0.3) as amp
  amp > out
}
pattern line { C3 .. D#3 ..  G3 - [C4 G3] ..  C3 - - D#3  .. .. A#2 - }
track t { play line using bubbles out > master }
"#;

#[test]
fn the_random_sources_never_allocate() {
    let mut engine = SongEngine::from_source(RANDOM).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..4000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "the random sources allocated {} times over 4000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// `analog` on a graph instrument and on each module that takes it: every
/// note draws its card's tuning, cutoff, times and level and starts its
/// walks, and the walks step every 0.7 ms, all in place.
const ANALOG: &str = r#"
tempo 132
module keys pad { analog 60%  attack 20ms  release 300ms }
module bass sub { analog 60% }
module fm bell { analog 60% }
instrument lead {
  analog 60%
  osc saw(110) as a
  osc pulse(110, width=0.35, pitch=-0.08) as b
  lfo(0.3, 0.1) as wob
  wob > b.width
  a > mix
  b > mix
  mix > lowpass(2400hz, 0.3, edepth=1500, ea=0.01, ed=0.25) as lp
  lp > svf(5000hz, 0.3) as open
  open > ladder(3000hz, 0.2) as lad
  lad > adsr(0.01, 0.2, 0.7, 0.3) as amp
  amp > out
}
pattern chords { [A3 C4 E4] ...  [F3 A3 C4] ...  [A3 C4 E4 G4] ...  [G3 B3 D4] ... }
pattern line { A1 . A1 A2  . A1 . C2  A1 . A1 A2  . G1 . E1 }
pattern tune { E5 G5 A5 C6  B5 G5 E5 D5  [E5 A5] G5 A5 C6  B5 G5 E5 D5 }
track k { play chords using pad level 0.5 }
track b { play line using sub level 0.6 }
track f { play tune using bell level 0.4 }
track l { play tune using lead level 0.3 }
"#;

#[test]
fn analog_never_allocates() {
    let mut engine = SongEngine::from_source(ANALOG).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..4000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "analog allocated {} times over 4000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// The note as a control, an lfo of every shape, depths and a `gain` under
/// zero, and the ports that are read as a note starts (an envelope's times,
/// a drum's decay and pitch) or all through it (the `svf`'s ring), a slide
/// among the notes.
const SOURCES: &str = r#"
tempo 128
instrument acid {
  osc saw(55, glide=60ms) as a
  key(1, from=F#2) as note
  vel(-0.6) as hard
  rand(0.5) as luck
  lfo(3, 0.3, shape=tri) as tri
  lfo(1, -0.5, bars=0.25, shape=saw) as ramp
  lfo(6, 0.2, shape=square) as gate
  lfo(9, 0.4, shape=sh) as steps
  lfo(1, 0.4, bars=0.5, shape=sh) as bars
  a > svf(700hz, bandpass, ring=30ms) as filt
  note > filt.cutoff
  hard > filt.cutoff
  tri > gain(-1) > filt.cutoff
  ramp > filt.cutoff
  steps > filt.cutoff
  bars > filt.ring
  luck > filt.ring
  filt > gain(1) as vol
  gate > vol.amount
  vol > adsr(0.005, 0.1, 0.4, 0.1) as amp
  hard > amp.attack
  luck > amp.decay
  note > amp.release
  amp > out
}
instrument kit {
  kick(F#1) as k
  hat(decay=60ms) as h
  snare(F#3) as s
  clap() as c
  tom(A2) as t
  vel(1) as hard
  rand(0.3) as luck
  hard > k.decay
  luck > k.pitch
  hard > h.decay
  luck > h.pitch
  luck > s.decay
  hard > s.pitch
  luck > c.decay
  hard > t.decay
  luck > t.pitch
  k > mix
  h > mix
  s > mix
  c > mix
  t > mix
  mix > out
}
pattern line { F#2 - ~A2 F#2  - C#3 - F#3  F#2:0.4 - - A2  [F#2 C#3] - E2 - }
pattern hits { C2 - C2:0.5 - C2 - C2:0.3 C2 }
track bass { play line using acid out > master }
track drums { play hits using kit out > master }
"#;

#[test]
fn control_sources_and_the_ports_read_per_note_never_allocate() {
    let mut engine = SongEngine::from_source(SOURCES).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..4000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "the control sources allocated {} times over 4000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// A voice dropped for a NaN is renewed where it is, and so is the note
/// after it: neither the guard nor what follows touches the allocator.
#[test]
fn dropping_a_voice_never_allocates() {
    drops_without_allocating(PORTS);
}

/// The drum nodes in a voice that is dropped: each is made again from its
/// spec in the box it has (the hat with the level found when it was
/// compiled), and made again for its hit number on the next note. Here they
/// are the sound, and two of them drive ports as well.
#[test]
fn dropping_a_voice_of_drum_nodes_never_allocates() {
    drops_without_allocating(
        r#"
tempo 140
instrument kit {
  kick(A1, body=40ms, hold=30ms, release=80ms, vary=0.2, vary_pitch=0.05) as k
  tom(A2, click=-20db, drive=0.3, vary=10%) as t
  hat(decay=90ms, band=6khz, noise=60%, vary=20%) as h
  snare(F#3, drive=0.4, vary=10%) as s
  clap(bursts=5, tail=200ms, vary=15%) as c
  osc pulse(110, width=0.4) as a
  s > gain(0.5) > a.fm
  c > gain(0.2) > a.width
  k > mix
  t > mix
  h > mix
  s > mix
  c > mix
  a > gain(0.2) > mix
  mix > svf(4000, 0.2) as filt
  h > gain(2) > filt.cutoff
  filt > gain(0.9) as trim
  trim > out
}
pattern four { C3 - - -  C3 - - -  C3 - - -  C3 - - - }
track kit { play four using kit }
"#,
    );
}

/// The first instrument of `src`, whose way out is a `gain(0.9)`: eight
/// notes with that gain a NaN, each dropped on its first block, then the
/// instrument mended and played on, all of it under the counting allocator.
fn drops_without_allocating(src: &str) {
    use tatum_core::graph::node::NodeSpec;
    use tatum_core::graph::voice::Instrument;

    let ast = tatum_core::dsl::parse(src).expect("parses");
    let song = tatum_core::dsl::compiler::compile(&ast).expect("compiles");
    let mut template = song.instruments[0].as_graph().expect("a graph").clone();
    let gain = (0..template.node_count as usize)
        .find(|&i| matches!(template.specs[i], NodeSpec::Gain { amount } if amount == 0.9))
        .expect("the gain on the way out");
    let good = template.specs[gain];
    template.specs[gain] = NodeSpec::Gain { amount: f32::NAN };
    let mut inst = Instrument::new(template);
    let mut block = [0.0f32; BLOCK_SIZE];

    reset();
    counting(true);
    let mut silent = true;
    for n in 0..8 {
        inst.note_on(36 + n, 1.0);
        inst.process_block(&mut block);
        silent &= block.iter().all(|v| *v == 0.0) && inst.is_idle();
    }
    inst.template.specs[gain] = good;
    let mut heard = false;
    for n in 0..200 {
        if n % 20 == 0 {
            inst.note_on(36 + n / 20, 1.0);
        }
        inst.process_block(&mut block[..if n % 3 == 0 { 50 } else { BLOCK_SIZE }]);
        heard |= block.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "dropping a voice and playing on allocated {} times", n);
    assert!(silent, "the NaN voices were not dropped");
    assert!(heard && block.iter().all(|v| v.is_finite()), "nothing played after");
}

/// The live swap is the other path that runs on the audio thread: the split
/// block, the handover (`start_from_bar`, inheritance by `mem::swap`, the
/// coasting old engine under its fade) and the retirement of the old engine.
/// Every engine is built outside the count, as the control thread does.
#[test]
fn live_swap_never_allocates() {
    use tatum_core::live::{Applied, LivePlanner, LivePlayer};

    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(SONG, player.generation()).expect("compiles");
    assert_eq!(player.apply(plan), Applied::Loaded);
    player.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        player.process(&mut l, &mut r);
    }
    // Two edits: one that keeps every track (an unused pattern) and one that
    // changes the pad into another kind of module, so both the inherited and
    // the released paths run. Both are planned, and their engines built,
    // outside the count.
    let edit_a = format!("{}\npattern unused {{ 1.1 - - - }}\n", SONG);
    let edit_b = edit_a.replace("module keys pad { cutoff 0.5 }", "module bass pad { cutoff 0.5 }");
    assert_ne!(edit_a, edit_b);
    let plan_a = planner.plan(&edit_a, player.generation()).expect("compiles");

    reset();
    counting(true);
    assert_eq!(player.apply(plan_a), Applied::Queued);
    let mut swaps = 0;
    let mut blocks = 0;
    while swaps < 1 && blocks < 4000 {
        if player.process(&mut l, &mut r).is_some() {
            swaps += 1;
        }
        blocks += 1;
    }
    counting(false);
    let plan_b = planner.plan(&edit_b, player.generation()).expect("compiles");
    counting(true);
    assert_eq!(player.apply(plan_b), Applied::Queued);
    while swaps < 2 && blocks < 8000 {
        if player.process(&mut l, &mut r).is_some() {
            swaps += 1;
        }
        blocks += 1;
    }
    // Past the fade-out, so the coasting engine retires inside the count.
    for _ in 0..8 {
        player.process(&mut l, &mut r);
    }
    counting(false);

    assert_eq!(swaps, 2, "both swaps must land");
    let n = allocs();
    assert_eq!(n, 0, "the live swap path allocated {} times", n);
    let mut retired = 0;
    while player.take_retired().is_some() {
        retired += 1;
    }
    assert_eq!(retired, 2, "both old engines must come back for dropping");
}

/// A value edit arrives as a list of ops the planner allocated. Applying it
/// on the audio thread must not free the list there: it comes back through
/// `take_retired` like an engine, to be dropped off-thread.
#[test]
fn a_fast_edit_frees_nothing_on_the_audio_thread() {
    use tatum_core::live::{Applied, LivePlanner, LivePlayer};

    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    assert_eq!(player.apply(planner.plan(SONG, player.generation()).expect("compiles")), Applied::Loaded);
    player.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..16 {
        player.process(&mut l, &mut r);
    }
    let edit = SONG.replace("module bass low { cutoff 0.4 }", "module bass low { cutoff 0.6 }");
    let plan = planner.plan(&edit, player.generation()).expect("compiles");

    reset();
    counting(true);
    let applied = player.apply(plan);
    for _ in 0..16 {
        player.process(&mut l, &mut r);
    }
    counting(false);

    assert_eq!(applied, Applied::Fast);
    let (a, f) = (allocs(), frees());
    assert_eq!((a, f), (0, 0), "a fast edit allocated {} and freed {} times on the audio thread", a, f);
    let mut retired = 0;
    while player.take_retired().is_some() {
        retired += 1;
    }
    assert_eq!(retired, 1, "the op list must come back for dropping");
}

/// A DJ-style blend runs two engines at once for bars: that path has to be
/// as free of the allocator as a plain swap.
#[test]
fn a_blend_never_allocates() {
    use tatum_core::live::{LivePlanner, LivePlayer, Plan};

    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(SONG, player.generation()).expect("compiles"));
    player.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..16 {
        player.process(&mut l, &mut r);
    }
    let edit = SONG.replace("module keys pad { cutoff 0.5 }", "module bass pad { cutoff 0.5 }");
    let mut plan = planner.plan(&edit, player.generation()).expect("compiles");
    if let Plan::Swap { blend_bars, .. } = &mut plan {
        *blend_bars = 2.0;
    }
    reset();
    counting(true);
    player.apply(plan);
    // Through the swap and the whole two-bar blend.
    for _ in 0..3000 {
        player.process(&mut l, &mut r);
    }
    counting(false);
    assert_eq!(player.swaps(), 1);
    let n = allocs();
    assert_eq!(n, 0, "the blend path allocated {} times", n);
}

/// More notes than voices: every note of the run steals one, which fades out
/// in a spare voice while the note starts in another, all of them allocated
/// with the instrument.
#[test]
fn stealing_a_voice_never_allocates() {
    let src = r#"
tempo 140
instrument pad {
  osc saw as a
  osc square(pitch=7) as b
  a > mix
  b > mix
  mix > ladder(900, 0.3) as f
  f > phaser(0.5, bars=2) as ph
  ph > adsr(0.005, 0.1, 0.8, 4.0) as amp
  amp > out
}
pattern run { C3 E3 G3 B3  [D3 F3 A3] C4 E4 G4  B2 D4 F4 [A2 C3 E3 G3 B3]  C5 E5 G5 B5 }
track t { play run using pad out > master }
"#;
    let mut engine = SongEngine::from_source(src).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..4000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "stealing voices allocated {} times over 4000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// Stereo voices: `spread` on a graph and on the modules that take it, a
/// `pan` node moved by a `rand`, `pan=` on a source, and a stereo effect
/// inside a stereo instrument. The right channel of every node is made with
/// the instrument, not with the first note.
const STEREO: &str = r#"
tempo 132
module keys pad { spread 60%  attack 20ms  release 300ms }
module fm bell { spread 60% }
instrument wide {
  spread 60%
  osc saw(110) as a
  osc saw(110, pitch=0.09, pan=0.6) as b
  osc saw(110, pitch=-0.09, pan=-0.6) as c
  rand(0.5) as where
  a > mix
  b > mix
  c > mix
  mix > svf(2400hz, 0.3) as filt
  filt > adsr(0.01, 0.2, 0.7, 0.3) as amp
  amp > pan(0.1) as place
  where > place.pan
  place > chorus(0.3) as ch
  ch > out
}
instrument plain {
  spread 100%
  osc saw(110) as a
  a > lowpass(1800hz, 0.2) as f
  f > adsr(0.01, 0.2, 0.7, 0.3) as amp
  amp > out
}
pattern chords { [A3 C4 E4] ...  [F3 A3 C4] ...  [A3 C4 E4 G4] ...  [G3 B3 D4] ... }
pattern tune { E5 G5 A5 C6  B5 G5 E5 D5  [E5 A5] G5 A5 C6  B5 G5 E5 D5 }
track k { play chords using pad level 0.5 }
track f { play tune using bell level 0.4 }
track w { play chords using wide level 0.3 }
track p { play tune using plain level 0.3 }
"#;

#[test]
fn stereo_voices_never_allocate() {
    let mut engine = SongEngine::from_source(STEREO).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut wide = false;
    for _ in 0..4000 {
        engine.process_block_stereo(&mut l, &mut r);
        wide |= l.iter().zip(r.iter()).any(|(a, b)| (a - b).abs() > 1e-4);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "stereo voices allocated {} times over 4000 blocks", n);
    assert!(wide, "left and right were the same, so the test proved nothing");
}

const HALL: &str = r#"
tempo 140
reverb type=hall size=0.7 damp=0.4 low=20% mod=50% predelay=12 attack=150 air=60% grain=70%
bus room
room { in > hall(0.5, damp=30%, mod=80%, attack=80ms, air=40%, grain=100%) > out }
instrument stab {
  osc saw(110) > adsr(0.005, 0.1, 0.3, 0.1) > hall(0.2, attack=40ms, grain=30%) > out
}
instrument tick { noise > adsr(0.001, 0.03, 0, 0.01) > out }
pattern p { C3 - E3 - G3 - C4 - C3 E3 G3 - - - - - }
pattern q { C3 - - - C3 - - - C3 - - - C3 - C3 - }
track a { play p using stab level 0.4 reverb_send 0.6 out > master }
track b { play q using tick level 0.4 out > room }
scene one { track a { play p using stab } track b { play q using tick } }
scene two { reverb_freeze = 1 track b { play q using tick } }
arrange { one x2 two x1 one x1 }
"#;

/// The hall as the send's reverb, as a node on a bus and as a node inside a
/// voice (made new on every note, in the memory it already has): nothing is
/// allocated while it plays, freezes and thaws.
#[test]
fn the_hall_never_allocates() {
    let mut engine = SongEngine::from_source(HALL).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..6000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "the hall allocated {} times over 6000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

const MASTER_BUS: &str = r#"
tempo 140
bus drums
drums { in > glue(60%, hp=0) > out }
instrument stab {
  osc saw(110) > adsr(0.005, 0.1, 0.3, 0.1) > glue(80%, attack=1ms) > out
}
instrument tick { noise > adsr(0.001, 0.03, 0, 0.01) > out }
pattern p { C3 - E3 - G3 - C4 - C3 E3 G3 - - - - - }
pattern q { C3 - - - C3 - - - C3 - - - C3 - C3 - }
track a { play p using stab level 0.4 pan -0.6 out > master }
track b { play q using tick level 0.4 out > drums }
master { in > highpass(25hz, 0.011) > mono(120hz) > glue(50%) > out }
"#;

const CHORUS: &str = r#"
tempo 130
bus pads
pads { in > chorus(0.5, rate=0.5hz, depth=1.85ms, delay=3.5ms, bbd=50%) > out }
instrument pad {
  osc saw(110) as a
  a > lowpass(3000hz, 0.1) as f
  f > adsr(0.01, 0.2, 0.7, 0.2) as amp
  amp > chorus(0.4, rate=3hz, depth=1ms, bbd=100%) as ch
  ch > out
}
instrument wide {
  osc saw(220, pan=0.5) as a
  a > adsr(0.01, 0.2, 0.7, 0.2) as amp
  amp > chorus(0.4, rate=0.8hz, depth=8ms, bbd=30%) as ch
  ch > out
}
pattern p { [A2 C3 E3] ... [F2 A2 C3] ... }
pattern q { E4 G4 A4 C5 }
track a { play p using pad level 0.4 out > pads }
track b { play q using wide level 0.3 out > chorus(0.3, bbd=80%) > master }
"#;

/// The chorus with its arguments and its bucket-brigade character: on a bus,
/// on a track's chain and inside a voice (made new on every note), one
/// channel and two. Nothing is allocated while they play.
#[test]
fn the_chorus_never_allocates() {
    let mut engine = SongEngine::from_source(CHORUS).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..6000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "the chorus allocated {} times over 6000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

const TAPE: &str = r#"
tempo 130
bus pads
pads { in > tape(60%) > out }
instrument pad {
  osc saw(110) as a
  a > lowpass(3000hz, 0.1) as f
  f > adsr(0.01, 0.2, 0.7, 0.2) as amp
  amp > tape(100%, hiss=-30db) as deck
  deck > out
}
instrument wide {
  osc saw(220, pan=0.5) as a
  a > adsr(0.01, 0.2, 0.7, 0.2) as amp
  amp > tape(40%, wow=1, flutter=1) as deck
  deck > out
}
pattern p { [A2 C3 E3] ... [F2 A2 C3] ... }
pattern q { E4 G4 A4 C5 }
track a { play p using pad level 0.4 out > pads }
track b { play q using wide level 0.3 out > tape(80%, wet=0.5) > master }
master { in > tape(30%, hiss=-40db) > out }
"#;

/// The tape on the master, on a bus, on a track's chain with a dry/wet
/// blend, and inside a voice (made new, and struck, on every note), one
/// channel and two. Nothing is allocated while they play.
#[test]
fn the_tape_never_allocates() {
    let mut engine = SongEngine::from_source(TAPE).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..6000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "the tape allocated {} times over 6000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// `glue` on the master, on a bus and inside a voice (made new on every
/// note), and `mono` on the master: nothing is allocated while they play.
#[test]
fn the_master_bus_never_allocates() {
    let mut engine = SongEngine::from_source(MASTER_BUS).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..6000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "the master bus allocated {} times over 6000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// A live edit of the master chain and of a bus's chain, with a `glue` in
/// each: the new chains are built outside the count, and the handover, where
/// each glue takes over from the old one (and, on the master, finds the
/// scale of the sound behind the filter turned and the `gain` written in
/// front of it by listening for a second), allocates nothing.
#[test]
fn a_live_edit_of_a_chain_with_glue_never_allocates() {
    use tatum_core::live::{Applied, LivePlanner, LivePlayer};

    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    assert_eq!(player.apply(planner.plan(MASTER_BUS, player.generation()).expect("compiles")), Applied::Loaded);
    player.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        player.process(&mut l, &mut r);
    }
    let edit = MASTER_BUS
        .replace(
            "highpass(25hz, 0.011) > mono(120hz) > glue(50%)",
            "highpass(30hz, 0.011) > mono(120hz) > gain(0.5) > glue(50%)",
        )
        .replace("glue(60%, hp=0)", "glue(70%, hp=0)");
    assert_ne!(edit, MASTER_BUS);
    let plan = planner.plan(&edit, player.generation()).expect("compiles");

    reset();
    counting(true);
    assert_eq!(player.apply(plan), Applied::Queued);
    let mut swaps = 0;
    let mut blocks = 0;
    while swaps < 1 && blocks < 4000 {
        if player.process(&mut l, &mut r).is_some() {
            swaps += 1;
        }
        blocks += 1;
    }
    // The glue behind the edit finds its scale over the next second of
    // sound: that, and the old engine's retirement, inside the count.
    let mut heard = false;
    for _ in 0..600 {
        player.process(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    assert_eq!(swaps, 1, "the swap must land");
    let n = allocs();
    assert_eq!(n, 0, "a live edit of the chains with glue allocated {} times", n);
    assert!(heard, "rendered silence, so the test proved nothing");
    while player.take_retired().is_some() {}
}

const DUB_DELAY: &str = r#"
tempo 126
scale A minor
instrument stab {
  osc saw(110) as a
  a > lowpass(1.2khz, 0.2) as f
  f > adsr(0.002, 0.12, 0, 0.1) as amp
  amp > delay(1/16, 0.4, damp=40%, drive=1) as slap
  amp > out
  slap > out
}
module beats kit { hihat_level 0.8 }
pattern s { C3 - - - - - E3 - - - - - G3 - - - }
pattern h { hat: - - X - - - X - - - X - - - X - }
bus echo
echo { in > delay(3/16, 0.7, damp=50%, low=30%, drive=3, wow=30%, flutter=10%) > master }
track stab { play s using stab level 0.5 out > echo }
track hats { play h using kit level 0.4 out > delay(1/8, 0.5, damp=20%, wet=0.4) > master }
scene fast { tempo 126 track stab { play s using stab } track hats { play h using kit } }
scene slow { tempo 98 track stab { play s using stab } track hats { play h using kit } }
arrange { fast x2 slow x2 fast x2 }
"#;

/// The delay with its division, its `damp`, `low` and `drive`: on a bus, on
/// a track's chain and inside a voice (made again on every note), through
/// two changes of tempo, each of which sets every line's time again.
#[test]
fn the_dub_delay_never_allocates() {
    let mut engine = SongEngine::from_source(DUB_DELAY).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..8000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    engine.set_tempo(110.0);
    for _ in 0..500 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "the delay allocated {} times over 8500 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

const MOVEMENT: &str = r#"
tempo 108
instrument pulse {
  osc saw as a
  lfo(1, 1, bars=2, phase=25%) as turn
  vel(1.5) as hard
  svf(500hz, 0.3) as filt
  dust(8hz, level=30db) as d
  svf(1034hz, 0, bandpass, ring=145ms) as ping
  a > filt
  turn > filt.cutoff
  hard > filt.cutoff
  turn > ping.cutoff
  d > ping
  filt > mix
  ping > mix
  mix > adsr(0.005, 0.1, 0.6, 0.2) as amp
  amp > delay(1/16, 0.4, offset=-2%) as slap
  amp > out
  slap > out
}
pattern s { C3:1.0 - E3:0.4 - - G3:0.7 - - C4:0.2 - - E3 - G3:0.9 - - }
bus echo
echo { in > delay(3/16, 0.65, offset=1.1%) > svf(2khz, 0.2, ring=20ms) > master }
track pulse { play s using pulse level 0.5 out > echo }
scene fast { tempo 126 track pulse { play s using pulse } }
scene slow { tempo 98 track pulse { play s using pulse } }
arrange { fast x2 slow x2 fast x2 }
"#;

/// An `lfo` on the song's bars and a `vel()`, each made again and told
/// where the song is on every note, an `svf` with a `ring=` whose cutoff
/// moves (its damping is worked out again with each cutoff), and delays
/// with an `offset=` in a voice and on a bus, through two changes of tempo
/// and one by hand: each moves the bar count and every line's time.
#[test]
fn bar_lfo_vel_ring_and_delay_offset_never_allocate() {
    let mut engine = SongEngine::from_source(MOVEMENT).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for _ in 0..8000 {
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    engine.set_tempo(110.0);
    for _ in 0..500 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "allocated {} times over 8500 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// Lanes and a knob on arguments of named nodes, in every place they reach:
/// a track's chain, a bus's, the master's and an instrument's graph, across
/// scene changes, where the lanes start and the arguments head home.
#[test]
fn moving_a_nodes_arguments_never_allocates() {
    use tatum_core::live::FastOp;
    use tatum_core::song_engine::Place;
    let src = r#"
tempo 132
instrument lead {
  osc saw(110) as saw
  svf(900hz, 0.2) as filt
  lfo(3, 0.2) as wob
  adsr(0.005, 0.2, 0.7, 0.3) as amp
  wob > filt.cutoff
  saw > filt > amp > out
}
pattern line { A2 - C3 -  A2 - E3 -  A2 - C3 -  G2 - E3 - }
bus room
room { in > hall(0.6, damp=0.5) as tank > chorus(0.3) as wide > master }
track lead { play line using lead out > delay(3/16, 0.3, damp=0.2) as echo > phaser(0.4) as swirl > room }
master { in > bell(300hz, 0db, 1.4) as box > compressor(-12, ratio=2) as comp > out }
scene a {
  auto lead echo feedback 20% > 92%
  auto lead echo damp 0.6 > 0.1
  auto lead swirl feedback 0.1 > 0.8
  auto room tank size 0.3 > 0.9
  auto room wide wet 0 > 1
  auto master box gain 0db > -9db
  auto master comp ratio 2 > 8
  auto lead filt resonance 10% > 85%
  auto lead filt cutoff 300hz > 4khz
  auto lead wob rate 1 > 9
  auto lead amp release 80ms > 1.5s
  track lead { play line using lead }
}
scene b { track lead { play line using lead } }
arrange { a x1 b x1 a x1 b x1 a x1 b x1 }
"#;
    let mut engine = SongEngine::from_source(src).expect("compiles");
    engine.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        engine.process_block_stereo(&mut l, &mut r);
    }
    reset();
    counting(true);
    let mut heard = false;
    for i in 0..4000 {
        // A knob on the same and on other arguments, every few blocks.
        if i % 3 == 0 {
            let x = (i % 127) as f32 / 127.0;
            engine.hold(FastOp::NodeArg { place: Place::Track(0), node: 1, arg: "depth", value: x });
            engine.hold(FastOp::NodeArg { place: Place::Instrument(0), node: 1, arg: "morph", value: x });
            engine.hold(FastOp::NodeArg { place: Place::Bus(0), node: 0, arg: "air", value: x });
            engine.hold(FastOp::NodeArg { place: Place::Master, node: 1, arg: "threshold", value: -30.0 * x });
        }
        engine.process_block_stereo(&mut l, &mut r);
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "moving arguments allocated {} times over 4000 blocks", n);
    assert!(heard, "rendered silence, so the test proved nothing");
}

/// A pad that changes what a track plays, and one that latches a track in:
/// the planner makes the plans on its own thread, and the player applies
/// them, waits for their lines and plays the other pattern without touching
/// the allocator. Scene lines and a loop of bars put the variant back.
#[test]
fn switching_what_a_track_plays_never_allocates() {
    use tatum_core::live::{FastOp, LivePlanner, LivePlayer, Plan};
    let src = r#"
tempo 140
module bass voice { cutoff 0.8 sustain 0.8 }
module beats kit { kick_level 1.0 }
pattern low   { C2 - C2 - C2 - C2 .. C2 - C2 - C2 - C2 - }
pattern five  { E2 - E2 - - E2 .. E2 - - E2 - E2 - - E2 - E2 - - }
pattern beat  { kick: X - - - X - - - X - - - X - - - }
track fig   { play low every 2 rev using voice level 0.6 out > delay(3/16, 0.4) as echo > master }
track floor { play beat using kit level 0.8 out > master }
scene a { track fig { play low using voice } track floor { play beat using kit } }
scene b { track fig { play five using voice } track floor { play beat using kit } }
arrange { a x1 b x1 a x1 b x1 a x1 b x1 a x1 b x1 }
midi {
    pad 36 > hold fig play five q=1/16
    pad 37 > latch fig play five, low sometimes 50% rev q=beat
    pad 38 > latch fig slow 2
    pad 39 > hold fig octave 1 q=bar
    pad 40 > latch floor q=bar
}
"#;
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(src, player.generation()).expect("compiles"));
    player.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    for _ in 0..64 {
        player.process(&mut l, &mut r);
    }
    // Every press and release there is, planned ahead and kept until the
    // count is over: a plan owns nothing, but the list of them does.
    let mut plans: Vec<Vec<Plan>> = Vec::new();
    for round in 0..6 {
        for pad in [36u8, 37, 38, 39, 40] {
            if round % 2 == 0 || pad != 38 {
                plans.push(planner.pad(pad, 100, player.generation()).expect("mapped"));
                plans.push(planner.pad(pad, 0, player.generation()).expect("mapped"));
            }
        }
    }
    plans.reverse();
    let mut spent: Vec<Vec<Plan>> = Vec::with_capacity(plans.len());
    let mut varied = 0;
    let mut heard = false;
    reset();
    counting(true);
    for i in 0..3000 {
        if i % 37 == 0 {
            if let Some(mut next) = plans.pop() {
                for p in next.drain(..) {
                    player.apply(p);
                }
                spent.push(next);
            }
        }
        if i == 900 {
            player.apply(Plan::Control { base: player.generation(), op: FastOp::LoopIn });
        }
        if i == 1100 {
            player.apply(Plan::Control { base: player.generation(), op: FastOp::LoopOut { bars: 1 } });
        }
        player.process(&mut l, &mut r);
        varied += player.engine().is_some_and(|e| e.track_variant(0).is_some()) as usize;
        heard |= l.iter().any(|v| *v != 0.0);
    }
    counting(false);
    let n = allocs();
    assert_eq!(n, 0, "switching what a track plays allocated {} times over 3000 blocks", n);
    assert!(heard && varied > 300, "no variant was on for long ({varied} blocks), so the test proved nothing");
    assert!(plans.is_empty(), "not every pad was played");
}
