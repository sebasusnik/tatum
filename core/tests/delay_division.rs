//! The chain `delay(...)`: its time is its note division at the song's
//! tempo, and its feedback is the one written.
//!
//! Two things were wrong. Every chain delay played 300 ms whatever its
//! division and whatever the tempo, because nothing ever set its time. And
//! `delay(1/8, 0.4)` played with a feedback of 0.3, because the division was
//! counted as the first positional argument and the feedback read from a
//! place the 0.4 was not in. Both at every rate the engine is built for.

use tatum_core::dsl::{self, compiler, lint};
use tatum_core::effects::delay::{division_seconds, fitted_seconds, CHAIN_MAX_SECONDS, VOICE_MAX_SECONDS};
use tatum_core::graph::node::{NodeKind, NodeSpec};
use tatum_core::song_engine::SongEngine;
use tatum_core::SAMPLE_RATE;

fn spec_of(args: &str) -> NodeSpec {
    let src = format!(
        "tempo 120\nmodule beats kit {{ hihat_level 1.0 }}\npattern b {{ hat: X - - - - - - - }}\n\
         track d {{ play b using kit out > delay({args}) > master }}\n"
    );
    let compiled = compiler::compile(&dsl::parse(&src).unwrap_or_else(|e| panic!("{e:?}"))).expect("compile");
    compiled.tracks[0].insert_fx[0].spec
}

fn written(args: &str) -> (f32, f32) {
    let NodeSpec::Delay { sync_div, feedback, .. } = spec_of(args) else { panic!("not a delay") };
    (sync_div, feedback)
}

#[test]
fn a_division_written_first_keeps_the_feedback() {
    assert_eq!(written("1/8, 0.4"), (0.125, 0.4));
    assert_eq!(written("3/16, 0.6"), (0.1875, 0.6));
    // Without a division it is a quarter note; without a feedback, 0.3.
    assert_eq!(written("0.4"), (0.25, 0.4));
    assert_eq!(written("1/8"), (0.125, 0.3));
    assert_eq!(written(""), (0.25, 0.3));
    // The division is not a positional argument: after the feedback too.
    assert_eq!(written("0.4, 1/8"), (0.125, 0.4));
    assert_eq!(written("1/8, 0.4, wow=20%"), (0.125, 0.4));
}

/// A chain delay as the engine makes it for a song whose slowest tempo is
/// `slowest`, playing at `bpm`.
fn in_chain(spec: NodeSpec, slowest: f32, bpm: f32) -> NodeKind {
    let mut node = spec.instantiate_in_chain(slowest);
    node.set_bpm(bpm);
    node
}

/// Where the repeats of one impulse land, in samples, and how loud: every
/// sample over a thousandth, for `seconds`.
fn repeats(node: &mut NodeKind, seconds: f32) -> Vec<(usize, f32)> {
    let mut out = Vec::new();
    for i in 0..(SAMPLE_RATE * seconds) as usize {
        let x = if i == 0 { 1.0 } else { 0.0 };
        let (l, r) = node.process_stereo(x, x);
        if l.abs() > 1e-3 || r.abs() > 1e-3 {
            out.push((i, l.abs().max(r.abs())));
        }
    }
    out
}

fn samples(seconds: f32) -> usize {
    (SAMPLE_RATE * seconds) as usize
}

#[test]
fn the_division_and_the_tempo_set_the_time_and_the_feedback_the_level() {
    // (tempo, as written, seconds between repeats, level of each against the last)
    let cases = [
        (120.0, "1/8, 0.4", 0.25, 0.4),
        (120.0, "1/8, 0.8", 0.25, 0.8),
        (90.0, "1/8, 0.4", 1.0 / 3.0, 0.4),
        (120.0, "1/16, 0.5", 0.125, 0.5),
        (120.0, "3/16, 0.6", 0.375, 0.6),
        (174.0, "1/4, 0.48", 60.0 / 174.0, 0.48),
        (140.0, "1/12, 0.5", 240.0 / 140.0 / 12.0, 0.5),
        (120.0, "0.7", 0.5, 0.7),
    ];
    for (bpm, args, seconds, feedback) in cases {
        let mut node = in_chain(spec_of(args), bpm, bpm);
        let found = repeats(&mut node, seconds * 4.5);
        assert!(found.len() >= 4, "delay({args}) at {bpm}: {} repeats", found.len());
        let step = samples(seconds) as i64;
        for (n, &(at, level)) in found.iter().take(4).enumerate() {
            let want = step * (n as i64 + 1);
            assert!((at as i64 - want).abs() <= 1, "delay({args}) at {bpm}: repeat {n} at sample {at}, not {want}");
            let should = f32::powi(feedback, n as i32);
            assert!((level - should).abs() < 1e-4, "delay({args}) at {bpm}: repeat {n} at {level}, not {should}");
        }
    }
}

#[test]
fn the_time_follows_a_change_of_tempo() {
    let mut node = in_chain(spec_of("1/8, 0.5"), 90.0, 120.0);
    assert_eq!(repeats(&mut node, 0.3)[0].0, samples(0.25));
    node.reset();
    node.set_bpm(90.0);
    assert_eq!(repeats(&mut node, 0.4)[0].0, samples(1.0 / 3.0));
    node.reset();
    node.set_bpm(150.0);
    assert_eq!(repeats(&mut node, 0.3)[0].0, samples(0.2));
}

/// One hat a bar through `delay(...)` at half wet, no feedback: each bar has
/// the hat and one echo of it. Where each burst starts, in samples.
fn bursts(engine: &mut SongEngine, bars: u32) -> Vec<usize> {
    let (l, _) = engine.render(bars);
    let peak = l.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak > 0.0, "rendered silence");
    let quiet = samples(0.03);
    let mut starts = Vec::new();
    let mut last_loud: Option<usize> = None;
    for (i, s) in l.iter().enumerate() {
        if s.abs() > peak * 0.1 {
            if last_loud.is_none_or(|p| i - p > quiet) {
                starts.push(i);
            }
            last_loud = Some(i);
        }
    }
    starts
}

const HAT: &str = "module beats kit { hihat_level 1.0 hihat_decay 0.02 }\n\
                   pattern b { hat: X - - - - - - - - - - - - - - - }\n";

#[test]
fn a_song_hears_its_division_at_its_tempo() {
    for (bpm, div, seconds) in
        [(120.0, "1/8", 0.25), (90.0, "1/8", 1.0 / 3.0), (120.0, "3/16", 0.375), (100.0, "1/4", 0.6)]
    {
        let src = format!("tempo {bpm}\n{HAT}track d {{ play b using kit out > delay({div}, 0, wet=0.5) > master }}\n");
        let mut engine = SongEngine::from_source(&src).expect("compiles");
        let starts = bursts(&mut engine, 2);
        assert!(starts.len() >= 2, "delay({div}) at {bpm}: {starts:?}");
        let gap = (starts[1] - starts[0]) as f32 / SAMPLE_RATE;
        assert!(
            (gap - seconds).abs() < 0.002,
            "delay({div}) at {bpm} BPM: the echo is {gap} s after the hat, not {seconds}"
        );
    }
}

#[test]
fn a_scene_that_changes_the_tempo_moves_the_echo() {
    let src = format!(
        "tempo 120\n{HAT}track d {{ play b using kit out > delay(1/8, 0, wet=0.5) > master }}\n\
         scene fast {{ tempo 120 track d {{ play b using kit }} }}\n\
         scene slow {{ tempo 80 track d {{ play b using kit }} }}\n\
         arrange {{ fast x1 slow x1 }}\n"
    );
    let mut engine = SongEngine::from_source(&src).expect("compiles");
    let starts = bursts(&mut engine, 2);
    assert_eq!(starts.len(), 4, "{starts:?}");
    let gaps = [(starts[1] - starts[0]) as f32 / SAMPLE_RATE, (starts[3] - starts[2]) as f32 / SAMPLE_RATE];
    assert!((gaps[0] - 0.25).abs() < 0.002, "at 120 BPM the echo is {} s late", gaps[0]);
    assert!((gaps[1] - 0.375).abs() < 0.002, "at 80 BPM the echo is {} s late", gaps[1]);

    // And a tempo set by hand, as a knob or the keyboard sets it.
    let src = format!("tempo 120\n{HAT}track d {{ play b using kit out > delay(1/8, 0, wet=0.5) > master }}\n");
    let mut engine = SongEngine::from_source(&src).expect("compiles");
    engine.set_tempo(105.0);
    let starts = bursts(&mut engine, 1);
    let gap = (starts[1] - starts[0]) as f32 / SAMPLE_RATE;
    let want = 240.0 / 105.0 / 8.0;
    assert!((gap - want).abs() < 0.002, "at 105 BPM the echo is {gap} s late, not {want}");
}

#[test]
fn a_delay_inside_an_instrument_follows_the_tempo_too() {
    for (bpm, seconds) in [(120.0, 0.25), (80.0, 0.375)] {
        let src = format!(
            "tempo {bpm}\ninstrument tick {{\n  noise() as n\n  n > adsr(0.001, 0.01, 0, 0.01) as click\n  \
             osc sine(30) as hold\n  hold > adsr(0.001, 0.9, 0, 0.1) as open\n  open > gain(0.0001) as quiet\n  \
             click > delay(1/8, 0) as echo\n  click > out\n  echo > out\n  quiet > out\n}}\n\
             pattern p {{ C4 .. .. .. .. .. .. .. - - - - - - - - }}\ntrack t {{ play p using tick }}\n"
        );
        let mut engine = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
        let starts = bursts(&mut engine, 1);
        assert!(starts.len() >= 2, "at {bpm}: {starts:?}");
        let gap = (starts[1] - starts[0]) as f32 / SAMPLE_RATE;
        assert!((gap - seconds).abs() < 0.002, "in an instrument at {bpm} BPM the echo is {gap} s late, not {seconds}");
    }
}

#[test]
fn a_division_too_long_for_its_line_plays_halved_and_never_off_the_grid() {
    // A whole note at 60 BPM is four seconds: the longest a chain holds.
    assert_eq!(division_seconds(1.0, 60.0), 4.0);
    assert_eq!(fitted_seconds(1.0, 60.0, CHAIN_MAX_SECONDS), 4.0);
    let mut node = in_chain(spec_of("1/1, 0.5"), 60.0, 60.0);
    assert_eq!(repeats(&mut node, 4.1)[0].0, samples(4.0));

    // At 40 BPM it would be six: it plays three, a half note.
    assert_eq!(fitted_seconds(1.0, 40.0, CHAIN_MAX_SECONDS), 3.0);
    let mut node = in_chain(spec_of("1/1, 0.5"), 40.0, 40.0);
    assert_eq!(repeats(&mut node, 3.1)[0].0, samples(3.0));

    // Inside an instrument a line holds two seconds.
    let mut node = spec_of("1/1, 0.5").instantiate();
    node.set_bpm(60.0);
    assert_eq!(repeats(&mut node, 2.1)[0].0, samples(VOICE_MAX_SECONDS));

    // A tempo under the slowest the song declared (an edit of the tempo
    // line, a set's ramp, a tempo set by hand): the line is the same four
    // seconds whatever the song was built at, so the division plays whole
    // wherever a song written at that tempo would play it whole.
    let mut node = in_chain(spec_of("1/4, 0.5"), 120.0, 120.0);
    for bpm in [110.0, 90.0, 60.0, 20.0] {
        node.reset();
        node.set_bpm(bpm);
        let quarter = 240.0 / bpm / 4.0;
        assert_eq!(repeats(&mut node, quarter + 0.1)[0].0, samples(quarter), "a quarter at {bpm} BPM");
    }
    // And is halved only over the four seconds: a whole note at 59 BPM.
    let mut node = in_chain(spec_of("1/1, 0.5"), 120.0, 59.0);
    assert_eq!(repeats(&mut node, 2.1)[0].0, samples(240.0 / 59.0 / 2.0));
}

/// The tempo a chain delay is made at does not size its line: built for a
/// fast song or a slow one, it plays the same at the tempo it is then told.
#[test]
fn a_chain_delay_plays_the_same_whatever_tempo_it_was_built_at() {
    for div in ["1/8", "1/4", "3/16", "1/1"] {
        let NodeSpec::Delay { sync_div, .. } = spec_of(div) else { panic!("not a delay") };
        for bpm in [20.0, 59.0, 90.0, 120.0, 174.0] {
            let want = fitted_seconds(sync_div, bpm, CHAIN_MAX_SECONDS);
            for built_at in [20.0, 100.0, 150.0, 999.0] {
                let mut node = in_chain(spec_of(div), built_at, bpm);
                let got = repeats(&mut node, want + 0.05);
                assert_eq!(got[0].0, samples(want), "delay({div}) built at {built_at}, played at {bpm} BPM");
            }
        }
    }
}

#[test]
fn every_division_at_every_tempo_stays_inside_its_line() {
    // The read never leaves the buffer, whatever is asked: slow and fast
    // tempos, long and short divisions, full wow and flutter on top.
    for (num, den) in [(1u8, 1u8), (3, 2), (255, 1), (1, 64), (1, 255), (3, 16)] {
        for slowest in [20.0, 60.0, 174.0, 999.0] {
            let spec = NodeSpec::Delay {
                sync_div: num as f32 / den as f32,
                feedback: 0.9,
                wow: 1.0,
                flutter: 1.0,
                damp: 0.0,
                low: 0.0,
                drive: 0.0,
                offset: if num == 3 { 0.1 } else { 0.0 },
            };
            let mut node = spec.instantiate_in_chain(slowest);
            for bpm in [20.0, 59.0, 120.0, 999.0] {
                node.set_bpm(bpm);
                for i in 0..2000 {
                    let x = if i % 97 == 0 { 0.5 } else { 0.0 };
                    let (l, r) = node.process_stereo(x, -x);
                    assert!(l.is_finite() && r.is_finite());
                }
            }
        }
    }
}

#[test]
fn a_division_of_nothing_is_refused() {
    for bad in ["0/8, 0.4", "1/0, 0.4"] {
        let src = format!("tempo 120\n{HAT}track d {{ play b using kit out > delay({bad}) > master }}\n");
        let err = match dsl::parse(&src) {
            Err(e) => format!("{e:?}"),
            Ok(ast) => compiler::compile(&ast).err().map(|e| format!("{e:?}")).unwrap_or_default(),
        };
        assert!(err.contains("not a note division"), "delay({bad}) was taken: {err}");
    }
}

fn warnings(src: &str) -> Vec<String> {
    let ast = dsl::parse(src).expect("parse");
    compiler::compile(&ast).expect("compile");
    lint::lint_song(&ast).into_iter().filter(|l| l.code == "delay_too_long").map(|l| l.message).collect()
}

#[test]
fn check_warns_of_a_delay_its_line_cannot_hold_at_the_slowest_tempo() {
    let song = |tempo: &str, extra: &str| {
        format!(
            "tempo {tempo}\n{HAT}bus echo\necho {{ in > delay(1/1, 0.4) > master }}\n\
             track d {{ play b using kit out > echo }}\n{extra}\n"
        )
    };
    assert!(warnings(&song("60", "")).is_empty(), "{:?}", warnings(&song("60", "")));
    assert!(warnings(&song("120", "")).is_empty());
    let w = warnings(&song("40", ""));
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("'echo'") && w[0].contains("6.00 s at 40 BPM") && w[0].contains("plays 3.00 s"), "{}", w[0]);
    // The bottom of a tempo knob counts, and so does a slow scene.
    let w = warnings(&song("120", "midi { cc 27 > tempo 50..130 }"));
    assert!(w.len() == 1 && w[0].contains("at 50 BPM"), "{w:?}");
    let w = warnings(&song("120", "scene s { tempo 45 track d { play b using kit } }\narrange { s x1 }"));
    assert!(w.len() == 1 && w[0].contains("at 45 BPM"), "{w:?}");

    // A track's own chain, said once however many scenes play it; and an
    // instrument, whose line is two seconds.
    let src = format!(
        "tempo 100\n{HAT}track d {{ play b using kit out > delay(1/1, 0.4, wet=0.3) > master }}\n\
         instrument v {{\n  osc saw(110) as a\n  a > adsr(0.01, 0.2, 0.8, 0.3) as amp\n  amp > delay(1/1, 0.4, wet=0.3) as e\n  e > out\n}}\n\
         pattern p {{ C3 - - - }}\ntrack m {{ play p using v }}\n"
    );
    let w = warnings(&src);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].contains("instrument 'v'") && w[0].contains("2.40 s at 100 BPM") && w[0].contains("plays 1.20 s"),
        "{}",
        w[0]
    );
}
