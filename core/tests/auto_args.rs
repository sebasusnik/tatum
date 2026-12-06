//! `auto` and knobs on an argument of a named node: `<owner> <node>
//! <argument>`, where the owner is a track, a bus, `master` or an
//! instrument. Before this a lane reached a chain node's `wet` and ten named
//! parameters on a track or the master, and nothing inside an instrument.
//!
//! Each test moves an argument whose effect on the sound is known and
//! measures it; none of them compares against stored audio.

use tatum_core::dsl;
use tatum_core::live::{FastOp, LivePlanner, LivePlayer, Plan};
use tatum_core::song_engine::{Place, SongEngine};
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

/// One short click of a hat at the top of every second bar, into an echo
/// that is all wet: what is heard after the click is the repeats alone.
const ECHO: &str = r#"
tempo 120
humanize 0
sidechain 0
instrument tick {
  osc sine(880) as src
  perc(0.001, 0.03) as env
  src > env > out
}
pattern hit { C5 - - -  - - - -  - - - -  - - - - }
bus room
room { in > delay(1/8, 0.3) as tail > master }
track click { play hit using tick level 0.8 out > delay(1/8, 0.3) as echo > master }
master { in > gain(1.0) as trim > out }
"#;

fn engine(src: &str) -> SongEngine {
    let mut e = SongEngine::from_source(src).unwrap_or_else(|err| panic!("{err}"));
    e.start();
    e
}

fn render(src: &str, bars: u32) -> Vec<f32> {
    engine(src).render(bars).0
}

/// The errors of a song that does not compile, each with its line.
fn error(src: &str) -> String {
    let ast = dsl::parse(src).unwrap_or_else(|e| panic!("{e:?}"));
    match dsl::compiler::compile(&ast) {
        Ok(_) => panic!("compiled:\n{src}"),
        Err(errs) => errs.iter().map(|e| format!("{e}")).collect::<Vec<_>>().join("\n"),
    }
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| (s * s) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1.0e-9).log10()
}

/// Samples in a bar of 4/4 at `bpm`.
fn bar(bpm: f32) -> usize {
    (SAMPLE_RATE * 240.0 / bpm) as usize
}

/// The largest jump between two samples next to each other.
fn largest_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// Level of the second half of each bar: the repeats, long after the click.
fn tails(x: &[f32], bars: usize) -> Vec<f32> {
    let b = bar(120.0);
    (0..bars).map(|i| db(rms(&x[i * b + b / 2..(i + 1) * b]))).collect()
}

/// A lane on a delay's feedback: with the feedback high the repeats last
/// into the second half of the bar, with it low they are gone by then. A
/// rising lane ends louder there than a falling one, and each differs from
/// the song with no lane, which sits between them.
#[test]
fn a_lane_moves_a_delays_feedback_and_either_way() {
    let plain = tails(&render(ECHO, 4), 4);
    let rising = tails(&render(&format!("{ECHO}auto click echo feedback 0 > 0.9 over 4\n"), 4), 4);
    let falling = tails(&render(&format!("{ECHO}auto click echo feedback 90% > 0% over 4\n"), 4), 4);
    // The click is on bar 1 and bar 3 (every bar here): compare first and last.
    assert!(rising[3] > rising[0] + 20.0, "rising: {rising:?}");
    assert!(falling[0] > falling[3] + 20.0, "falling: {falling:?}");
    assert!(rising[3] > plain[3] + 10.0, "rising {rising:?} against none {plain:?}");
    assert!(falling[3] < plain[3] - 3.0, "falling {falling:?} against none {plain:?}");
    // A percentage is the same number.
    let unit = render(&format!("{ECHO}auto click echo feedback 0% > 90% over 4\n"), 4);
    assert_eq!(unit, render(&format!("{ECHO}auto click echo feedback 0 > 0.9 over 4\n"), 4));
}

/// The same on a bus's chain and on the master's, which no lane reached:
/// the bus's delay, and the master's gain by its table name.
#[test]
fn a_lane_reaches_a_bus_and_the_master() {
    let on_bus = ECHO.replace("out > delay(1/8, 0.3) as echo > master", "out > room");
    let plain = tails(&render(&on_bus, 4), 4);
    let rising = tails(&render(&format!("{on_bus}auto room tail feedback 0 > 0.9 over 4\n"), 4), 4);
    assert!(rising[3] > plain[3] + 10.0, "bus: {rising:?} against {plain:?}");

    let loud = render(ECHO, 2);
    let quiet = render(&format!("{ECHO}auto master trim amount 0.25 > 0.25 over 2\n"), 2);
    // The output stage levels the whole song, so compare before it: the
    // master's own meter is not public, the ratio of the two renders is.
    assert_ne!(loud, quiet, "the master's gain did not move");

    // A bus node's wet, which had no target either: at nothing the bus's
    // delay is bypassed and the click passes dry.
    let dry = tails(&render(&format!("{on_bus}auto room tail wet 0 > 0 over 4\n"), 4), 4);
    assert!(dry[1] < plain[1] - 20.0, "bus wet: {dry:?} against {plain:?}");
}

/// A sustained saw through a resonant filter inside an instrument.
const LEAD: &str = r#"
tempo 120
humanize 0
sidechain 0
instrument lead {
  osc saw(110) as src
  svf(880hz, 0.05) as filt
  adsr(0.005, 0.1, 1.0, 0.05) as amp
  src > filt > amp > out
}
pattern hold { A2 .. .. ..  .. .. .. ..  .. .. .. ..  .. .. .. .. }
track lead { play hold using lead level 0.6 out > master }
"#;

/// Energy of `x` at `hz`, by a single-bin Fourier sum, against its whole.
fn share_at(x: &[f32], hz: f32) -> f32 {
    let w = core::f32::consts::TAU * hz / SAMPLE_RATE;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, s) in x.iter().enumerate() {
        re += (*s as f64) * ((w * i as f32).cos() as f64);
        im += (*s as f64) * ((w * i as f32).sin() as f64);
    }
    let bin = (re * re + im * im).sqrt() * 2.0 / x.len() as f64;
    db(bin as f32) - db(rms(x))
}

/// A lane on the resonance of a filter inside an instrument: the harmonic
/// that sits on the cutoff (the 8th of A2, 880 Hz) stands out more as the
/// resonance rises, while the note is held, and less as it falls.
#[test]
fn a_lane_moves_the_resonance_of_an_instruments_filter() {
    let b = bar(120.0);
    let at = |x: &[f32], bar_no: usize| share_at(&x[bar_no * b + b / 4..bar_no * b + b / 2], 880.0);
    let plain = render(LEAD, 4);
    let rising = render(&format!("{LEAD}auto lead filt resonance 5% > 90% over 4\n"), 4);
    let falling = render(&format!("{LEAD}auto lead filt resonance 90% > 5% over 4\n"), 4);
    assert!(at(&rising, 3) > at(&rising, 0) + 6.0, "rising: {} then {}", at(&rising, 0), at(&rising, 3));
    assert!(at(&falling, 0) > at(&falling, 3) + 6.0, "falling: {} then {}", at(&falling, 0), at(&falling, 3));
    assert!(at(&rising, 3) > at(&plain, 3) + 6.0, "rising {} against none {}", at(&rising, 3), at(&plain, 3));
}

/// An envelope's time inside an instrument: a longer release is heard on
/// the next note's end, and the lane takes values in seconds or ms.
#[test]
fn a_lane_moves_an_envelopes_release() {
    let short = LEAD.replace(
        "pattern hold { A2 .. .. ..  .. .. .. ..  .. .. .. ..  .. .. .. .. }",
        "pattern hold { A2 - - -  - - - -  A2 - - -  - - - - }",
    );
    let b = bar(120.0);
    // The second note of bar 2 ends a sixteenth after the half bar; listen
    // a quarter of a bar on from there.
    let after = |x: &[f32]| db(rms(&x[b + b / 2 + b / 4..b + b / 2 + b / 4 + b / 16]));
    let plain = render(&short, 2);
    let long = render(&format!("{short}auto lead amp release 2s > 2s over 2\n"), 2);
    let ms = render(&format!("{short}auto lead amp release 2000ms > 2000ms over 2\n"), 2);
    assert!(after(&long) > after(&plain) + 30.0, "{} against {}", after(&long), after(&plain));
    assert_eq!(long, ms);
}

/// A song of the targets that were there before plays what `main` played
/// before any of this: a node's `wet` on a track, a master node by its old
/// names, a module's parameter and a level, all by lanes in a scene. The
/// numbers are of `origin/main` at 61c5adf, measured there with this same
/// code: the level of each half bar and of its sample-to-sample difference,
/// in dB. (Every tracked song was also rendered by both and hashed; this is
/// the part of that a test can hold.)
#[test]
fn a_song_of_the_old_targets_plays_what_main_played() {
    const OLD: &str = r#"
tempo 120
humanize 0
sidechain 0
module bass low { cutoff 0.75 sustain 0.9 }
pattern line { C2:0.9 - - -  C2:0.9 - - -  C2:0.9 - - -  C2:0.9 - - - }
track bass { play line using low level 0.5 out > lowpass(300, 0.1) as lp > delay(1/8, 0.4) as echo > master }
master { in > lowpass(8000, 0.05) as dj > gain(1.0) as trim > out }
scene a {
  auto bass.lp wet 0 > 1
  auto bass.echo wet 1 > 0
  auto master trim gain 0.3 > 1
  auto master dj cutoff 400 > 8000
  auto low cutoff 0.3 > 0.8
  auto bass level 0.2 > 0.6
  track bass { play line using low }
}
arrange { a x4 }
"#;
    const MAIN: [(f32, f32); 8] = [
        (-41.3791, -70.8904),
        (-37.7737, -66.9703),
        (-35.5183, -65.5168),
        (-33.5176, -64.5789),
        (-31.5773, -63.5647),
        (-29.5768, -62.1934),
        (-27.4634, -60.1985),
        (-25.2743, -57.7468),
    ];
    let song = dsl::compiler::compile(&dsl::parse(OLD).unwrap()).unwrap();
    assert!(song.scenes[0].automations.iter().all(|a| a.reach.is_none()), "an old target took the new path");
    let x = render(OLD, 4);
    assert_eq!(x.len(), 352800 * (SAMPLE_RATE as usize) / 44100);
    if SAMPLE_RATE != 44100.0 {
        return;
    }
    let b = bar(120.0);
    for (i, (level, top)) in MAIN.iter().enumerate() {
        let seg = &x[i * b / 2..(i + 1) * b / 2];
        let diff: Vec<f32> = seg.windows(2).map(|w| w[1] - w[0]).collect();
        let (l, t) = (db(rms(seg)), db(rms(&diff)));
        assert!(
            (l - level).abs() < 0.02 && (t - top).abs() < 0.02,
            "half bar {i}: {l:.4}, {t:.4}; main {level}, {top}"
        );
    }
}

/// Out of range, a wrong unit, an argument the node has not got, a node
/// that is not there: each an error on the lane's line that says what the
/// node does take.
#[test]
fn what_cannot_be_is_an_error_on_its_line() {
    let lane_line = ECHO.lines().count() + 1;
    let e = error(&format!("{ECHO}auto click echo feedback 0.2 > 1.5 over 4\n"));
    assert!(e.contains(&format!("line {lane_line}")), "{e}");
    assert!(e.contains("feedback = 1.5 is out of range (0..0.95)"), "{e}");

    let e = error(&format!("{ECHO}auto click echo feedback 20hz > 0.5 over 4\n"));
    assert!(e.contains(&format!("line {lane_line}")) && e.contains("'feedback' takes"), "{e}");

    let e = error(&format!("{ECHO}auto click echo feedbak 0.2 > 0.5 over 4\n"));
    assert!(e.contains("has no 'feedbak'") && e.contains("Did you mean 'feedback'?"), "{e}");
    assert!(e.contains("wet, feedback, wow, flutter, damp, low, drive"), "{e}");

    // The division and the offset are not numbers that can move.
    let e = error(&format!("{ECHO}auto click echo offset 0 > 0.05 over 4\n"));
    assert!(e.contains("has no 'offset' that can be moved"), "{e}");

    let e = error(&format!("{ECHO}auto click ecko feedback 0 > 0.5 over 4\n"));
    assert!(e.contains("'click' has no node named 'ecko'"), "{e}");

    let e = error(&format!("{LEAD}auto lead filt resonance 0.2 > 300% over 4\n"));
    assert!(e.contains("resonance = 300% is out of range"), "{e}");
    let e = error(&format!("{LEAD}auto lead filt cutoff 5hz > 2khz over 4\n"));
    assert!(e.contains("cutoff = 5hz is out of range (20..20000 Hz)"), "{e}");
}

/// A unit on a module's parameter, which a lane refused: `200hz` is the
/// value its line in the module would give it.
#[test]
fn a_lane_on_a_module_parameter_takes_its_unit() {
    let song = |lane: &str| {
        format!(
            "tempo 120\nmodule bass acid {{ cutoff 800hz }}\npattern p {{ C2 - - - }}\ntrack b {{ play p using acid }}\n{lane}\n"
        )
    };
    let compiled = |lane: &str| {
        let s = dsl::compiler::compile(&dsl::parse(&song(lane)).unwrap()).unwrap_or_else(|e| panic!("{e:?}"));
        s.automations[0].keyframes.clone()
    };
    let hz = compiled("auto acid cutoff 200hz > 4khz over 4");
    assert!(hz[0] > 0.0 && hz[0] < hz[1] && hz[1] < 1.0, "{hz:?}");
    let e = error(&song("auto acid cutoff 200ms > 4khz over 4"));
    assert!(e.contains("line 5") && e.contains("'cutoff' has no unit 'ms'"), "{e}");
    let e = error(&song("auto b level 200hz > 1 over 4"));
    assert!(e.contains("has a unit, and this takes plain numbers"), "{e}");
}

/// A step in the control is not a step in the sound. The gain of a chain
/// node thrown from 1 to 0.1 under a steady low sine: with the value set at
/// once the output jumps by most of the sine's height in one sample; moved,
/// no two samples are further apart than the sine itself puts them.
#[test]
fn a_thrown_argument_does_not_click() {
    let src = r#"
tempo 120
humanize 0
sidechain 0
instrument tone {
  osc sine(55) as src
  adsr(0.01, 0.1, 1.0, 0.1) as env
  src > env > out
}
pattern hold { A1 .. .. ..  .. .. .. ..  .. .. .. ..  .. .. .. .. }
track t { play hold using tone level 0.8 out > gain(1.0) as g > master }
"#;
    let mut e = engine(src);
    let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    let mut out = Vec::new();
    for block in 0..200 {
        if block == 100 {
            assert!(e.set_node_arg(Place::Track(0), 0, "amount", 0.1));
        }
        e.process_block_stereo(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    let (loud, quiet) = (rms(&out[80 * BLOCK_SIZE..100 * BLOCK_SIZE]), rms(&out[180 * BLOCK_SIZE..]));
    assert!(db(loud) - db(quiet) > 15.0, "the gain did not move: {} to {} dB", db(loud), db(quiet));
    let peak = out[60 * BLOCK_SIZE..100 * BLOCK_SIZE].iter().fold(0.0f32, |m, s| m.max(s.abs()));
    // What the sine does by itself from one sample to the next, and what
    // the move adds to that: the gain goes down in stairs, the first and
    // tallest 1.8% of the way. Set at once it is a step of up to 90% of
    // the sine's height in one sample.
    let before = largest_step(&out[60 * BLOCK_SIZE..100 * BLOCK_SIZE]);
    let across = largest_step(&out[100 * BLOCK_SIZE - 1..120 * BLOCK_SIZE]);
    assert!(across - before <= 0.02 * peak, "a step of {across} (the sine alone steps {before}, its peak is {peak})");

    // The same throw through the path that sets a value at once, which is
    // what the test would not tell from a smoothed one if it measured nothing.
    let mut e = engine(src);
    let mut out = Vec::new();
    let mut worst = 0.0f32;
    for start in [0usize, 37, 71, 113, 151, 190] {
        e.set_node_param(Some(0), 0, "gain", 1.0);
        for block in 0..(100 + start % 7) {
            if block == 60 {
                out.clear();
            }
            e.process_block_stereo(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        e.set_node_param(Some(0), 0, "gain", 0.1);
        e.process_block_stereo(&mut l, &mut r);
        out.extend_from_slice(&l);
        worst = worst.max(largest_step(&out[out.len() - BLOCK_SIZE - 1..]));
    }
    assert!(worst > 0.2 * peak, "set at once it stepped only {worst} of a peak of {peak}");
}

/// No index that reaches the audio thread can take it down: a node, a
/// track, a bus or an instrument that is not there, an argument the node
/// has not got, and a value that is not a number are all refused.
#[test]
fn a_target_that_is_not_there_is_refused_not_a_panic() {
    let mut e = engine(ECHO);
    for place in [
        Place::Track(0),
        Place::Track(99),
        Place::Bus(0),
        Place::Bus(99),
        Place::Master,
        Place::Instrument(0),
        Place::Instrument(99),
    ] {
        for node in [0usize, 1, 31, 32, 1000, usize::MAX] {
            for arg in ["feedback", "wet", "resonance", "nothing", "amount", "attack"] {
                e.set_node_arg(place, node, arg, 0.5);
                e.set_node_arg(place, node, arg, f32::NAN);
                e.hold(FastOp::NodeArg { place, node, arg, value: f32::INFINITY });
            }
        }
    }
    // Far outside what the node takes, from a caller the compiler never saw.
    for value in [-1.0e9, 1.0e9, -1.0, 1000.0] {
        for (place, node, arg) in [
            (Place::Track(0), 0, "feedback"),
            (Place::Bus(0), 0, "damp"),
            (Place::Master, 0, "amount"),
            (Place::Instrument(0), 1, "decay"),
        ] {
            assert!(e.set_node_arg(place, node, arg, value), "{place:?} {node} {arg}");
        }
        let (out, _) = e.render(1);
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0), "{value}: not a sound");
    }
    assert!(!e.set_node_arg(Place::Track(0), 0, "resonance", 0.5), "a delay has no resonance");
    assert!(!e.set_node_arg(Place::Track(0), 7, "feedback", 0.5), "there is no eighth node");
    assert!(e.set_node_arg(Place::Track(0), 0, "feedback", 0.5));
    let (out, _) = e.render(2);
    assert!(out.iter().all(|s| s.is_finite()));
}

const KNOBS: &str = r#"
midi {
    cc 20 > click echo feedback
    cc 21 > click echo feedback 90%..10%
    cc 22 > room tail damp 0.2..0.8
    cc 23 > master trim amount -12db..0db
    cc 24 > tick env decay 20ms..400ms
    cc 25 > click echo wet 100%..0%
}
"#;

fn knob_ops(planner: &mut LivePlanner, player: &LivePlayer, cc: u8, value: u8) -> Vec<FastOp> {
    let turned = planner.knob(cc, value, player.generation());
    turned
        .plans
        .iter()
        .filter_map(|p| match p {
            Plan::Control { op, .. } => Some(*op),
            _ => None,
        })
        .collect()
}

/// A knob reaches what a lane reaches, in the same words, and a range
/// written high to low turns it backwards: on a node's argument, and on
/// the `wet` a knob already reached.
#[test]
fn a_knob_reaches_the_same_arguments_and_runs_either_way() {
    let src = format!("{ECHO}{KNOBS}");
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(&src, player.generation()).unwrap_or_else(|e| panic!("{e:?}")));
    let value = |op: &FastOp| match *op {
        FastOp::NodeArg { value, .. } => value,
        FastOp::NodeWet { wet, .. } => wet,
        other => panic!("{other:?}"),
    };
    let mut at = |cc: u8, v: u8| {
        let ops = knob_ops(&mut planner, &player, cc, v);
        assert_eq!(ops.len(), 1, "cc {cc}: {ops:?}");
        ops[0]
    };
    // No range: all the argument takes.
    assert!(
        matches!(at(20, 0), FastOp::NodeArg { place: Place::Track(0), node: 0, arg: "feedback", value } if value == 0.0)
    );
    assert!((value(&at(20, 127)) - 0.95).abs() < 1.0e-6);
    // High to low: the knob works backwards.
    assert!((value(&at(21, 0)) - 0.9).abs() < 1.0e-6 && (value(&at(21, 127)) - 0.1).abs() < 1.0e-6);
    assert!(value(&at(21, 40)) > value(&at(21, 80)));
    assert!(matches!(at(22, 127), FastOp::NodeArg { place: Place::Bus(0), arg: "damp", .. }));
    // dB on a linear gain.
    assert!(
        matches!(at(23, 0), FastOp::NodeArg { place: Place::Master, arg: "amount", value, .. } if (value - 0.2512).abs() < 1.0e-3)
    );
    // An envelope inside an instrument, in seconds from ms.
    assert!(
        matches!(at(24, 127), FastOp::NodeArg { place: Place::Instrument(_), arg: "decay", value, .. } if (value - 0.4).abs() < 1.0e-6)
    );
    // The falling range on what a knob reached before.
    assert!(value(&at(25, 0)) == 1.0 && value(&at(25, 127)) == 0.0);

    // And it is heard: the feedback knob at the top leaves repeats where
    // the bottom leaves none.
    let heard = |v: u8| {
        let mut planner = LivePlanner::new();
        let mut player = LivePlayer::new();
        player.apply(planner.plan(&src, player.generation()).unwrap());
        player.start();
        for plan in planner.knob(20, v, player.generation()).plans {
            player.apply(plan);
        }
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        let mut out = Vec::new();
        while out.len() < 2 * bar(120.0) {
            player.process(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        tails(&out, 2)[1]
    };
    assert!(heard(127) > heard(0) + 20.0, "{} against {}", heard(127), heard(0));

    let e = error(&format!("{ECHO}midi {{\n  cc 20 > click echo feedback 0..2\n}}\n"));
    assert!(e.contains("feedback = 2 is out of range (0..0.95)"), "{e}");
    let e = error(&format!("{ECHO}midi {{\n  cc 20 > click echo time\n}}\n"));
    assert!(e.contains("has no 'time' that can be moved"), "{e}");
}

/// A scene that does not write a lane finds the node as the text has it,
/// not where the scene before left it.
#[test]
fn the_next_scene_finds_the_node_as_written() {
    let src = format!(
        "{}\nscene up {{\n  auto click echo feedback 0.9 > 0.9\n  track click {{ play hit using tick }}\n}}\nscene rest {{\n  track click {{ play hit using tick }}\n}}\narrange {{ up x2 rest x4 }}\n",
        ECHO
    );
    let moved = tails(&render(&src, 6), 6);
    let plain = tails(&render(ECHO, 6), 6);
    assert!(moved[1] > plain[1] + 10.0, "the lane did nothing: {moved:?} against {plain:?}");
    // Three bars into the scene with no lane the long repeats have died
    // and the echo is the one written.
    assert!((moved[5] - plain[5]).abs() < 1.5, "{moved:?} against {plain:?}");
}

/// Every argument the compiler lets a lane name is one the node takes, and
/// no node has more of them than a chain reserves room for.
#[test]
fn no_node_has_more_arguments_than_are_reserved() {
    use tatum_core::graph::reach::MAX_NODE_ARGS;
    let mut most = 0;
    for def in tatum_core::nodes::NODES {
        let call = match def.name {
            "vowel" => String::from("vowel(a, o)"),
            name if def.waveform && def.category == tatum_core::nodes::Category::Source => format!("{name} sine(220)"),
            name => format!("{name}()"),
        };
        let inst = format!("tempo 120\ninstrument i {{\n  osc saw(110) as src\n  {call} as n\n  src > out\n}}\npattern p {{ C3 }}\ntrack t {{ play p using i }}\n");
        let Ok(ast) = dsl::parse(&inst) else { continue };
        let Ok(song) = dsl::compiler::compile(&ast) else { continue };
        let template = song.instruments[0].as_graph().expect("a graph");
        let spec = template.specs[1];
        let mut node = spec.instantiate();
        let mut count = 0;
        for arg in def.positional.iter().chain(def.named.iter()) {
            let Some(now) = spec.arg(arg.name) else { continue };
            count += 1;
            assert!(now >= arg.min && now <= arg.max, "{} {}: {now} is not in the table's range", def.name, arg.name);
            let mut moved = spec;
            *moved.arg_slot(arg.name).unwrap() = arg.min + (arg.max - arg.min) * 0.5;
            // A node that is made again on every note has only its spec.
            let renewed = matches!(spec, tatum_core::graph::node::NodeSpec::Lfo { bars, .. } if bars > 0.0);
            assert!(node.set_arg(&moved, arg.name) || renewed, "{} takes no {}", def.name, arg.name);
        }
        most = most.max(count);
    }
    assert!(most > 0 && most <= MAX_NODE_ARGS, "{most} arguments on one node, {MAX_NODE_ARGS} reserved");
}

/// A filter in a track's chain: a knob reached its cutoff, a lane did not.
/// Now a lane does, in Hz: held at 200 Hz the track is the track written
/// with the filter there, far darker than held at 8 kHz, and a lane from one
/// to the other starts dark and ends bright, or the other way round.
#[test]
fn a_lane_moves_a_track_filters_cutoff_in_hz() {
    let src = LEAD.replace("out > master", "out > lowpass(8khz, 0.05) as lp > master");
    let b = bar(120.0);
    let bright = |x: &[f32]| {
        let diff: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
        db(rms(&diff)) - db(rms(x))
    };
    let last = |x: &[f32]| bright(&x[3 * b + b / 2..4 * b - b / 8]);
    let low = last(&render(&format!("{src}auto lead lp cutoff 200hz > 200hz over 4\n"), 4));
    let high = last(&render(&format!("{src}auto lead lp cutoff 8khz > 8khz over 4\n"), 4));
    let written = last(&render(&src.replace("lowpass(8khz", "lowpass(200hz"), 4));
    assert!(high > low + 5.0, "{low} dB held at 200 Hz, {high} dB at 8 kHz");
    assert!((low - written).abs() < 0.5, "{low} dB held at 200 Hz, {written} dB written there");
    // A lane is a straight line in Hz, so it is out of the bottom octaves
    // within the first bar: listen to its first sixteenth.
    let first = |x: &[f32]| bright(&x[b / 64..b / 16]);
    let rising = render(&format!("{src}auto lead lp cutoff 200hz > 8khz over 4\n"), 4);
    let falling = render(&format!("{src}auto lead lp cutoff 8khz > 200hz over 4\n"), 4);
    assert!(last(&rising) > first(&rising) + 3.0, "rising: {} then {}", first(&rising), last(&rising));
    let end = |x: &[f32]| bright(&x[4 * b - b / 16..4 * b]);
    assert!(first(&falling) > end(&falling) + 3.0, "falling: {} then {}", first(&falling), end(&falling));
}

/// A held sine through a gain a lane holds at nothing, in two scenes in a
/// row: silence from the first sample, through both and across the line
/// between them. (The lane's value used to arrive some 70 ms into a scene,
/// and a scene start sent the gain towards what is written for a block: a
/// burst at the top and another on the line.) The same for a gain inside
/// the instrument, and for a lane outside any scene.
#[test]
fn a_lane_holds_from_the_first_sample_and_across_a_scene_line() {
    let song = |chain: &str, inside: &str, lanes: &str| {
        format!(
            "tempo 120\nhumanize 0\nsidechain 0\ninstrument tone {{\n  osc sine(220) as src\n  gain({inside}) as vol\n  adsr(0.001, 0.1, 1.0, 0.05) as amp\n  src > vol > amp > out\n}}\npattern hold {{ A3 .. .. ..  .. .. .. ..  .. .. .. ..  .. .. .. .. }}\ntrack d {{ play hold using tone level 0.8 out > gain({chain}) as fade > master }}\n{lanes}\n"
        )
    };
    let scenes = |lane: &str| {
        format!(
            "scene a {{\n  {lane}\n  track d {{ play hold using tone }}\n}}\nscene b {{\n  {lane}\n  track d {{ play hold using tone }}\n}}\narrange {{ a x2 b x2 }}"
        )
    };
    let loudest = |x: &[f32]| x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    // The song is heard at all without the lane.
    assert!(loudest(&render(&song("1.0", "1.0", &scenes("")), 4)) > 0.05);
    for (what, src) in [
        ("a track's gain, in scenes", song("1.0", "1.0", &scenes("auto d fade amount 0 > 0"))),
        ("an instrument's gain, in scenes", song("1.0", "1.0", &scenes("auto tone vol amount 0 > 0"))),
        ("a track's gain, outside any scene", song("1.0", "1.0", "auto d fade amount 0 > 0 over 2")),
        ("an instrument's gain, outside any scene", song("1.0", "1.0", "auto tone vol amount 0 > 0 over 2")),
    ] {
        let x = render(&src, 4);
        assert_eq!(loudest(&x), 0.0, "{what}: not silence");
    }
    // Held at a quarter in both scenes, it is the song written with the
    // gain at a quarter, to the sample: nothing of the 1 that is written
    // is heard at the top or on the line. (The gain went from 0.25 towards
    // 1 for a block at each.) The same inside the instrument.
    let written = render(&song("0.25", "1.0", &scenes("")), 4);
    let held = render(&song("1.0", "1.0", &scenes("auto d fade amount 0.25 > 0.25")), 4);
    assert!(held == written, "a track's gain held at 0.25 is not the gain written at 0.25");
    let written = render(&song("1.0", "0.25", &scenes("")), 4);
    let held = render(&song("1.0", "1.0", &scenes("auto tone vol amount 0.25 > 0.25")), 4);
    assert!(held == written, "an instrument's gain held at 0.25 is not the gain written at 0.25");
}

/// A session: a planner and a player on `src`, started.
fn session(src: &str) -> (LivePlanner, LivePlayer) {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(src, player.generation()).unwrap_or_else(|e| panic!("{e:?}")));
    player.start();
    (planner, player)
}

/// `bars` bars of a session at 120 BPM.
fn play(player: &mut LivePlayer, bars: usize) -> Vec<f32> {
    let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    let mut out = Vec::new();
    while out.len() < bars * bar(120.0) {
        player.process(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

/// A lane on a track's or a bus's node deleted from the text while it
/// plays: the argument goes back to what is written. (The chain was
/// carried over to the new engine with the lane's last value in it, and
/// with no scene to start nothing ever sent it home: the repeats stayed
/// 33 dB up for good.)
#[test]
fn a_lane_deleted_while_playing_gives_the_argument_back() {
    let on_bus = ECHO.replace("out > delay(1/8, 0.3) as echo > master", "out > room");
    for (what, base, lane) in [
        ("a track's node", String::from(ECHO), "auto click echo feedback 0.9 > 0.9 over 1\n"),
        ("a bus's node", on_bus.clone(), "auto room tail feedback 0.9 > 0.9 over 1\n"),
        ("a bus node's wet", on_bus.clone(), "auto room tail wet 0 > 0 over 1\n"),
    ] {
        // The repeats against the click they are of, bar by bar: an edit
        // does not measure the song's level again, so the level of a
        // session that was louder for a while stays a few dB down.
        let tails = |x: &[f32], bars: usize| -> Vec<f32> {
            let b = bar(120.0);
            (0..bars).map(|i| db(rms(&x[i * b + b / 2..(i + 1) * b])) - db(rms(&x[i * b..i * b + b / 16]))).collect()
        };
        let (_, mut plain) = session(&base);
        let plain = tails(&play(&mut plain, 8), 8);
        let (mut planner, mut player) = session(&format!("{base}{lane}"));
        let before = tails(&play(&mut player, 3), 3);
        assert!((before[2] - plain[2]).abs() > 10.0, "{what}: the lane did nothing: {before:?} against {plain:?}");
        let plan = planner.plan(&base, player.generation()).unwrap_or_else(|e| panic!("{e:?}"));
        player.apply(plan);
        let after = tails(&play(&mut player, 5), 5);
        // Two bars on, the long repeats are gone and it is the song as written.
        for b in 3..5 {
            assert!(
                (after[b] - plain[3 + b]).abs() < 1.5,
                "{what}: bar {b} after the edit {after:?}, as written {plain:?}"
            );
        }
    }
}

/// A knob on a track filter's cutoff by its old name, against a lane on
/// the same cutoff: the held knob wins, as it does everywhere else. (The
/// two took different paths and nothing paired them: the knob did nothing.)
#[test]
fn a_held_knob_wins_over_a_lane_on_the_same_track_argument() {
    let base = LEAD.replace("out > master", "out > lowpass(8khz, 0.05) as lp > master");
    let lane = "auto lead lp cutoff 200hz > 300hz over 2\n";
    let knob = "midi {\n  cc 20 > lead lp cutoff\n}\n";
    let b = bar(120.0);
    let bright = |x: &[f32]| {
        let seg = &x[b + b / 4..2 * b - b / 8];
        let diff: Vec<f32> = seg.windows(2).map(|w| w[1] - w[0]).collect();
        db(rms(&diff)) - db(rms(seg))
    };
    let run = |src: &str, turn: bool| {
        let (mut planner, mut player) = session(src);
        if turn {
            let turned = planner.knob(20, 127, player.generation());
            assert!(matches!(turned.plans[0], Plan::Control { op: FastOp::NodeParam { param: "cutoff", .. }, .. }));
            for plan in turned.plans {
                player.apply(plan);
            }
        }
        bright(&play(&mut player, 2))
    };
    let open = run(&format!("{base}{knob}"), true);
    let lane_alone = run(&format!("{base}{knob}{lane}"), false);
    let both = run(&format!("{base}{knob}{lane}"), true);
    assert!(open > lane_alone + 4.0, "the lane closes nothing: {lane_alone} against {open}");
    assert!(
        (both - open).abs() < 1.0,
        "knob held at the top with the lane: {both} dB; knob alone {open}, lane alone {lane_alone}"
    );

    // And held after the lane has moved it, across a scene line: the scene
    // start sends the lane's argument home (200 Hz as written), and the knob
    // holds it at 8 kHz all the same.
    let scenes = format!(
        "{}scene a {{\n  auto lead lp cutoff 300hz > 300hz\n  track lead {{ play hold using lead }}\n}}\nscene b {{\n  track lead {{ play hold using lead }}\n}}\narrange {{ a x1 b x3 }}\n",
        LEAD.replace("out > master", "out > lowpass(200hz, 0.05) as lp > master")
    );
    let mut e = engine(&scenes);
    let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    let mut out = Vec::new();
    let mut held = false;
    while out.len() < 3 * b {
        if !held && out.len() > b / 2 {
            e.hold(FastOp::NodeParam { track: Some(0), node: 0, param: "cutoff", value: 8000.0 });
            held = true;
        }
        e.process_block_stereo(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    let mut written = engine(&scenes.replace("auto lead lp cutoff 300hz > 300hz", ""));
    let as_written = bright(&written.render(3).0[b..]);
    let in_b = bright(&out[b..]);
    assert!(
        in_b > as_written + 3.0,
        "held at 8 kHz it is {in_b} dB in the next scene; at the 200 Hz written, {as_written}"
    );
}

/// `edepth` of a filter moves only where its envelope is struck: inside an
/// instrument, on a filter written with one. Anywhere else it compiled and
/// moved nothing; now it says so.
#[test]
fn edepth_moves_where_the_envelope_is_struck_or_is_an_error() {
    let with = LEAD.replace("svf(880hz, 0.05)", "svf(400hz, 0.3, ed=0.3, edepth=1)");
    let without = LEAD.replace("svf(880hz, 0.05)", "svf(400hz, 0.3, ed=0.3)");
    let lane = "auto lead filt edepth 3000 > 3000 over 4\n";
    assert_ne!(render(&with, 1), render(&format!("{with}{lane}"), 1), "the lane on a written edepth is not heard");
    let e = error(&format!("{without}{lane}"));
    assert!(
        e.contains("is written without `edepth=`") && e.contains(&format!("line {}", without.lines().count() + 1)),
        "{e}"
    );
    let chain = LEAD.replace("out > master", "out > lowpass(2khz, 0.1, edepth=500) as lp > master");
    let e = error(&format!("{chain}auto lead lp edepth 100 > 3000 over 4\n"));
    assert!(e.contains("no note strikes a filter's envelope"), "{e}");
    let e = error(&format!("{without}midi {{\n  cc 20 > lead filt edepth\n}}\n"));
    assert!(e.contains("is written without `edepth=`"), "{e}");
}

/// A track called as its instrument is, each with a node of the same name:
/// the lane reaches the track's, and `check` says which.
#[test]
fn a_name_that_is_two_nodes_is_warned_about() {
    let twice = LEAD.replace("out > master", "out > lowpass(2khz, 0.1) as filt > master");
    let codes = |src: &str| -> Vec<String> {
        let ast = dsl::parse(src).unwrap();
        dsl::lint::lint_song(&ast).iter().filter(|l| l.code == "node_name_twice").map(|l| l.message.clone()).collect()
    };
    let told = codes(&format!("{twice}auto lead filt cutoff 300hz > 2khz over 4\n"));
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("moves the one in the track's chain"), "{told:?}");
    assert_eq!(codes(&format!("{twice}midi {{\n  cc 20 > lead filt cutoff\n}}\n")).len(), 1);
    // It is the track's lowpass that moved: the lane's kind of node says so.
    let song =
        dsl::compiler::compile(&dsl::parse(&format!("{twice}auto lead filt cutoff 300hz > 2khz over 4\n")).unwrap());
    let reach = song.unwrap().automations[0].reach.clone().unwrap();
    assert_eq!(reach.place, dsl::compiler::ReachPlace::Track);
    // One name, one node: nothing to say.
    assert!(codes(&format!("{LEAD}auto lead filt cutoff 300hz > 2khz over 4\n")).is_empty());
    assert!(codes(&twice).is_empty(), "nothing names it");
}

/// A knob with no range on a `gain`'s amount stops at 1, the sound as it
/// is: the 10 it can be written to is twenty decibels over, by accident.
#[test]
fn a_knob_on_a_gain_stops_at_one_unless_given_a_range() {
    let top = |line: &str| {
        let (mut planner, player) = session(&format!("{ECHO}midi {{\n  {line}\n}}\n"));
        match knob_ops(&mut planner, &player, 20, 127)[0] {
            FastOp::NodeArg { arg: "amount", value, .. } => value,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(top("cc 20 > master trim amount"), 1.0);
    assert!((top("cc 20 > master trim amount 0db..6db") - 1.9953).abs() < 1.0e-3);
}

/// The text edited under a lane and a knob on a node: the node moved down
/// its chain, renamed, and taken out. A text that still names what is gone
/// does not compile and the song plays on; one that names it rightly takes
/// over, and the knob finds the node where it now stands.
#[test]
fn a_node_edited_under_a_lane_and_a_knob_plays_on() {
    let knob = "midi {\n  cc 20 > click echo feedback\n}\n";
    let lane = "auto click echo feedback 0.2 > 0.9 over 4\n";
    let src = format!("{ECHO}{lane}{knob}");
    let (mut planner, mut player) = session(&src);
    let turn = |planner: &mut LivePlanner, player: &mut LivePlayer| {
        let ops = knob_ops(planner, player, 20, 100);
        for plan in planner.knob(20, 100, player.generation()).plans {
            player.apply(plan);
        }
        ops
    };
    assert!(matches!(turn(&mut planner, &mut player)[0], FastOp::NodeArg { node: 0, arg: "feedback", .. }));
    let finite = |x: &[f32]| x.iter().all(|s| s.is_finite() && s.abs() <= 1.0);
    assert!(finite(&play(&mut player, 1)));

    // Another node written in front of it: the same name, one place down.
    let moved = src.replace("out > delay(1/8, 0.3) as echo", "out > gain(0.9) as pre > delay(1/8, 0.3) as echo");
    player.apply(planner.plan(&moved, player.generation()).unwrap_or_else(|e| panic!("{e:?}")));
    assert!(finite(&play(&mut player, 2)));
    assert!(matches!(turn(&mut planner, &mut player)[0], FastOp::NodeArg { node: 1, arg: "feedback", .. }));
    assert!(finite(&play(&mut player, 1)));

    // Renamed, with the lane and the knob still on the old name: refused,
    // and what was playing plays on, the knob still on its node.
    let renamed = moved.replace("as echo", "as eko");
    assert!(planner.plan(&renamed, player.generation()).is_err(), "a lane on a node that is gone compiled");
    assert!(finite(&play(&mut player, 1)));
    assert!(matches!(turn(&mut planner, &mut player)[0], FastOp::NodeArg { node: 1, .. }));

    // The node taken out, and the lane and the knob with it: the knob moves
    // nothing, an op made for the old engine does no harm, the song plays.
    let gone = ECHO.replace("out > delay(1/8, 0.3) as echo > master", "out > master");
    let stale = knob_ops(&mut planner, &player, 20, 127);
    player.apply(planner.plan(&gone, player.generation()).unwrap_or_else(|e| panic!("{e:?}")));
    let x = play(&mut player, 3);
    assert!(finite(&x));
    assert!(knob_ops(&mut planner, &player, 20, 64).is_empty(), "a knob on nothing sent something");
    // An op made for the engine that is gone, applied to the one that is
    // here: there is no such node, and it is refused.
    assert!(!stale.is_empty());
    let mut e = engine(&gone);
    for op in stale {
        e.hold(op);
    }
    assert!(finite(&e.render(1).0));
}
