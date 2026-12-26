//! `delay(..., offset=)`: the chain delay off the grid by a share of its
//! division, the way an echo set by ear on a hardware unit sits a little
//! long. Measured: where the repeats of one impulse land, at every rate the
//! engine is built for (the times are in seconds, not samples).

use tatum_core::dsl::{self, compiler, lint};
use tatum_core::graph::node::{NodeKind, NodeSpec};
use tatum_core::SAMPLE_RATE;

fn song(args: &str, tempo: f32) -> String {
    format!(
        "tempo {tempo}\nmodule beats kit {{ hihat_level 1.0 }}\npattern b {{ hat: X - - - - - - - }}\n\
         track d {{ play b using kit out > delay({args}) > master }}\n"
    )
}

fn spec_of(args: &str) -> Result<NodeSpec, String> {
    let ast = dsl::parse(&song(args, 120.0)).map_err(|e| format!("{e:?}"))?;
    let compiled = compiler::compile(&ast).map_err(|e| format!("{e:?}"))?;
    Ok(compiled.tracks[0].insert_fx[0].spec)
}

fn in_chain(args: &str, bpm: f32) -> NodeKind {
    let mut node = spec_of(args).expect("compiles").instantiate_in_chain(bpm);
    node.set_bpm(bpm);
    node
}

/// The samples the first `count` repeats of one impulse land on.
fn repeats(node: &mut NodeKind, count: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0;
    while out.len() < count && i < (SAMPLE_RATE * 20.0) as usize {
        let x = if i == 0 { 1.0 } else { 0.0 };
        let (l, r) = node.process_stereo(x, x);
        if l.abs() > 1e-4 || r.abs() > 1e-4 {
            out.push(i);
        }
        i += 1;
    }
    out
}

/// Seconds between repeats, measured over nine of them.
fn repeat_seconds(args: &str, bpm: f32) -> f32 {
    let found = repeats(&mut in_chain(args, bpm), 9);
    assert_eq!(found.len(), 9, "delay({args}): nine repeats");
    // Every one the same distance from the last, to the sample.
    for pair in found.windows(2) {
        assert_eq!(pair[1] - pair[0], found[0], "delay({args}): uneven repeats {found:?}");
    }
    found[8] as f32 / 9.0 / SAMPLE_RATE
}

#[test]
fn an_offset_plays_the_division_that_share_long_or_short() {
    // The record's echo: a dotted eighth at 108 BPM is 416.7 ms, and it ran 1.1% long.
    let grid = 240.0 / 108.0 * 3.0 / 16.0;
    let one_sample = 1.0 / SAMPLE_RATE;
    for (args, share) in [
        ("3/16, 0.65", 0.0),
        ("3/16, 0.65, offset=1.1%", 0.011),
        ("3/16, 0.65, offset=0.011", 0.011),
        ("3/16, 0.65, offset=-1.1%", -0.011),
        ("3/16, 0.65, offset=10%", 0.1),
        ("3/16, 0.65, offset=-10%", -0.1),
    ] {
        let got = repeat_seconds(args, 108.0);
        let want = grid * (1.0 + share);
        assert!((got - want).abs() <= one_sample, "delay({args}): {got} s a repeat, not {want}");
    }
    // 4.6 ms late each time round: far more than a sample at any rate.
    let late = repeat_seconds("3/16, 0.65, offset=1.1%", 108.0) - repeat_seconds("3/16, 0.65", 108.0);
    assert!((late - 0.004583).abs() < 2.0 * one_sample, "{late}");
}

#[test]
fn the_offset_is_a_share_of_the_division_at_every_tempo() {
    let mut node = in_chain("1/8, 0.5, offset=2%", 120.0);
    for bpm in [120.0, 90.0, 150.0, 60.0] {
        node.reset();
        node.set_bpm(bpm);
        let want = (SAMPLE_RATE * (240.0 / bpm / 8.0 * 1.02)) as usize;
        let at = repeats(&mut node, 1)[0];
        assert!(at.abs_diff(want) <= 1, "{bpm} BPM: first repeat at {at}, not {want}");
    }
}

#[test]
fn the_same_inside_an_instrument() {
    let src = "tempo 120\ninstrument blip {\n  osc sine as tone\n  tone > adsr(0.001, 0.02, 0, 0.01) as amp\n  \
               amp > delay(1/8, 0.5, offset=4%) as echo\n  amp > out\n  echo > out\n}\n\
               pattern p { C4 . . . . . . . . . . . . . . . }\ntrack t { play p using blip }\n";
    let compiled = compiler::compile(&dsl::parse(src).expect("parse")).expect("compile");
    let offset = compiled.instruments.iter().find_map(|i| match i {
        compiler::CompiledInstrumentKind::Graph(t) => {
            t.specs.iter().find_map(|s| if let NodeSpec::Delay { offset, .. } = s { Some(*offset) } else { None })
        }
        _ => None,
    });
    assert_eq!(offset, Some(0.04));
}

#[test]
fn an_offset_out_of_range_is_refused() {
    for args in ["1/8, 0.4, offset=11%", "1/8, 0.4, offset=-0.2", "1/8, 0.4, offset=5ms"] {
        let e = spec_of(args).expect_err(args);
        assert!(e.contains("offset"), "delay({args}): {e}");
    }
}

#[test]
fn what_does_not_fit_is_the_division_with_its_offset() {
    // A whole note at 60 BPM is the four seconds a chain delay holds: it
    // fits on the grid, and 1% long it does not, so it plays halved, still
    // 1% long, and `tatum check` says so.
    let first = |args: &str| repeats(&mut in_chain(args, 60.0), 1)[0] as f32 / SAMPLE_RATE;
    let grid = first("1/1, 0.5");
    assert!((grid - 4.0).abs() < 1e-3, "{grid}");
    let long = first("1/1, 0.5, offset=1%");
    assert!((long - 2.02).abs() < 1e-3, "{long}");
    let warned = |args: &str| {
        lint::lint_song(&dsl::parse(&song(args, 60.0)).expect("parse"))
            .into_iter()
            .find(|l| l.code == "delay_too_long")
            .map(|l| l.message)
    };
    assert_eq!(warned("1/1, 0.5"), None);
    let message = warned("1/1, 0.5, offset=1%").expect("a warning");
    assert!(message.contains("offset=1%") && message.contains("4.04 s") && message.contains("2.02 s"), "{message}");
    let message = warned("1/1, 0.5, offset=1.1%").expect("a warning");
    assert!(message.contains("delay(1/1, offset=1.1%)"), "{message}");
}
