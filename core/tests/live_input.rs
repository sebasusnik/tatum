//! `module input`: a live signal plays in a track like any instrument, on
//! its own sample, through every edit made while it sounds.

use tatum_core::dsl;
use tatum_core::live::{Applied, LivePlanner, LivePlayer, CROSSFADE_SAMPLES};
use tatum_core::song_engine::SongEngine;
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

/// What the output stage holds back for its limiter.
const DELAY: usize = tatum_core::output::OUTPUT_DELAY;

fn tone(hz: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE).sin()).collect()
}

fn engine(src: &str) -> SongEngine {
    let mut e = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    e.start();
    e
}

/// Play `l`/`r` through the engine in blocks of `block`.
fn through(e: &mut SongEngine, l: &[f32], r: &[f32], block: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut ol, mut or) = (vec![0.0; l.len()], vec![0.0; l.len()]);
    for at in (0..l.len()).step_by(block) {
        let end = (at + block).min(l.len());
        e.set_input(&l[at..end], &r[at..end]);
        e.process_block_stereo(&mut ol[at..end], &mut or[at..end]);
    }
    (ol, or)
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

fn song(params: &str) -> String {
    format!("tempo 120\nmodule input gtr {{ {params} }}\ntrack gtr {{ using gtr level 1.0 out > master }}\n")
}

/// Where the output, moved back by `DELAY`, is not `k` times the input.
fn worst_miss(input: &[f32], out: &[f32], k: f32) -> f32 {
    input.iter().zip(&out[DELAY..]).fold(0.0, |m, (i, o)| m.max((i * k - o).abs()))
}

#[test]
fn what_comes_in_goes_out_untouched_but_for_the_level() {
    let (l, r) = (tone(220.0, 0.2, 8192), tone(330.0, 0.1, 8192));
    let k = peak(&through(&mut engine(&song("")), &l, &r, BLOCK_SIZE).0) / peak(&l);
    assert!(k > 0.5 && k <= 1.01, "a track at level 1 is at {k} of its input");
    // left, right and both, each on the channels it says.
    for (source, want_l, want_r) in [("left", &l, &l), ("right", &r, &r), ("both", &l, &r)] {
        let (ol, or) = through(&mut engine(&song(&format!("source {source}"))), &l, &r, BLOCK_SIZE);
        assert!(worst_miss(want_l, &ol, k) < 1e-3, "{source}: left is off by {}", worst_miss(want_l, &ol, k));
        assert!(worst_miss(want_r, &or, k) < 1e-3, "{source}: right is off by {}", worst_miss(want_r, &or, k));
    }
    let (ol, _) = through(&mut engine(&song("gain 6db")), &l, &r, BLOCK_SIZE);
    assert!(worst_miss(&l, &ol, k * 1.9953) < 2e-3);
}

#[test]
fn nothing_handed_over_is_silence_and_a_block_is_never_played_twice() {
    let mut e = engine(&song(""));
    let l = tone(220.0, 0.2, BLOCK_SIZE);
    through(&mut e, &l, &l, BLOCK_SIZE);
    let (mut ol, mut or) = ([0.0; BLOCK_SIZE], [0.0; BLOCK_SIZE]);
    e.process_block_stereo(&mut ol, &mut or); // what the limiter held back
    for _ in 0..64 {
        e.process_block_stereo(&mut ol, &mut or);
        assert_eq!(peak(&ol).max(peak(&or)), 0.0);
    }
}

/// A block is cut where a scene changes and wherever a step fires; the
/// signal has to go on through the cut, whatever the block's length.
#[test]
fn the_signal_stays_on_its_sample_through_steps_and_scene_changes() {
    let src = "tempo 137\nmodule input gtr { }\nmodule beats kit { }\npattern k { kick: X - X - }\npattern hush { kick: - - - - }\n\
track gtr { using gtr level 1.0 out > master }\ntrack drums { play hush using kit out > master }\n\
scene a { track gtr { using gtr level 1.0 } track drums { play hush using kit } }\n\
scene b { track gtr { using gtr level 1.0 } track drums { play hush using kit } }\narrange { a x1 b x1 }\n";
    let l = tone(220.0, 0.2, (SAMPLE_RATE * 60.0 / 137.0 * 8.0) as usize - 200);
    let k = peak(&through(&mut engine(&song("")), &l, &l, BLOCK_SIZE).0) / peak(&l);
    for block in [128, 101, 64, 37] {
        let (ol, _) = through(&mut engine(src), &l, &l, block);
        assert!(worst_miss(&l, &ol, k) < 1e-3, "blocks of {block}: off by {}", worst_miss(&l, &ol, k));
    }
}

/// A scene that brings the guitar in under a note already sounding fades it
/// in; it does not start in the middle of a wave.
#[test]
fn a_scene_brings_it_in_without_a_step() {
    let src = "tempo 120\nmodule input gtr { }\nmodule beats kit { }\npattern hush { kick: - - - - }\n\
track gtr { using gtr level 1.0 out > master }\ntrack drums { play hush using kit out > master }\n\
scene a { track drums { play hush using kit } }\nscene b { track gtr { using gtr level 1.0 } }\narrange { a x1 b x1 }\n";
    let bar = (SAMPLE_RATE * 2.0) as usize;
    // The loudest the signal can be the whole time: any start is a jump.
    let l = vec![0.3; bar * 2 - 200];
    let (ol, _) = through(&mut engine(src), &l, &l, BLOCK_SIZE);
    assert_eq!(peak(&ol[..bar]), 0.0, "the first scene has no guitar");
    assert!(ol[bar + 4000] > 0.1, "the second one has");
    let jump = ol.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    assert!(jump < 0.01, "a step of {jump}");
}

#[test]
fn the_gate_lets_a_note_through_and_holds_hum_back() {
    let hum = tone(50.0, 0.002, 44100);
    let note = tone(220.0, 0.2, 44100);
    let (h, _) = through(&mut engine(&song("gate -46db")), &hum, &hum, BLOCK_SIZE);
    assert!(peak(&h) < 1e-5, "hum comes through at {}", peak(&h));
    let (n, _) = through(&mut engine(&song("gate -46db")), &note, &note, BLOCK_SIZE);
    let (open, _) = through(&mut engine(&song("")), &note, &note, BLOCK_SIZE);
    let late = n[4410..].iter().zip(&open[4410..]).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(late < 1e-3, "an open gate changes the note by {late}");
}

#[test]
fn a_driver_that_hands_over_garbage_does_not_poison_the_song() {
    let src = "tempo 120\nmodule input gtr { }\ntrack gtr { using gtr reverb_send 0.5 delay_send 0.5 out > lowpass(2000) > master }\n";
    let mut e = engine(src);
    let bad = [f32::NAN, f32::INFINITY, -f32::INFINITY, 1e30].repeat(BLOCK_SIZE);
    through(&mut e, &bad, &bad, BLOCK_SIZE);
    let l = tone(220.0, 0.2, 44100);
    let (ol, or) = through(&mut e, &l, &l, BLOCK_SIZE);
    assert!(ol.iter().chain(&or).all(|v| v.is_finite()));
    assert!(peak(&ol) > 0.05);
}

/// The registry default of every parameter is where a fresh module already
/// is: the check `registry.rs` makes on the modules that play notes.
#[test]
fn every_registry_default_is_a_no_op_on_a_fresh_input() {
    use tatum_core::params::{specs, ModuleKind};
    let (l, r) = (tone(220.0, 0.2, 8192), tone(330.0, 0.1, 8192));
    let plain = through(&mut engine(&song("")), &l, &r, BLOCK_SIZE);
    for s in specs(ModuleKind::Input) {
        let with = through(&mut engine(&song(&format!("{} {}", s.name, s.default))), &l, &r, BLOCK_SIZE);
        assert_eq!(plain, with, "{}", s.name);
    }
}

#[test]
fn only_a_live_input_goes_without_a_pattern() {
    let compile = |src: &str| SongEngine::from_source(src).map(|_| ()).map_err(|e| format!("{e}"));
    assert!(compile(&song("")).is_ok());
    let err = compile("module bass b { }\ntrack b { using b }\n").unwrap_err();
    assert!(err.contains("track 'b'"), "{err}");
    let err = compile("module bass b { }\nmodule input g { }\ntrack g { using g }\ntrack b { using b }\n").unwrap_err();
    assert!(err.contains("track 'b': no `play <pattern>`"), "{err}");
    let err = compile("module input gtr { }\ntrack gtr { using gtr }\nmidi {\n    keys > gtr\n}\n").unwrap_err();
    assert!(err.contains("live input"), "{err}");
}

#[test]
fn a_song_with_a_live_input_is_not_warned_about_it() {
    let ast = dsl::parse(&song("gain 6db")).unwrap();
    let lints = tatum_core::dsl::lint::lint_song(&ast);
    let about: Vec<_> = lints.iter().map(|l| l.message.clone()).filter(|m| m.contains("gtr")).collect();
    assert!(about.is_empty(), "{about:?}");
}

// ── Live edits ──

struct Session {
    planner: LivePlanner,
    player: LivePlayer,
}

impl Session {
    fn new(src: &str) -> Self {
        let mut s = Session { planner: LivePlanner::new(), player: LivePlayer::new() };
        s.save(src);
        s.player.start();
        s
    }
    fn save(&mut self, src: &str) -> Applied {
        let plan =
            self.planner.plan(src, self.player.generation()).unwrap_or_else(|_| panic!("does not compile\n{src}"));
        self.player.apply(plan)
    }
    fn play(&mut self, input: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; input.len()];
        let mut r = [0.0; BLOCK_SIZE];
        for (i, o) in input.chunks(BLOCK_SIZE).zip(out.chunks_mut(BLOCK_SIZE)) {
            self.player.process_with_input(i, i, o, &mut r[..i.len()]);
        }
        out
    }
}

const LIVE: &str = "tempo 120\nmodule input gtr { }\nmodule beats kit { }\npattern hush { kick: - - - - }\n\
track gtr { using gtr level 1.0 out > gain(0.9) as g > master }\ntrack drums { play hush using kit out > master }\n";

#[test]
fn an_edit_elsewhere_does_not_touch_the_guitar() {
    let l = tone(220.0, 0.2, 3 * 88200);
    let whole = Session::new(LIVE).play(&l);
    let mut s = Session::new(LIVE);
    let mut out = s.play(&l[..40_000]);
    let edit = LIVE.replace(
        "module beats kit { }",
        "module beats kit { }\nmodule keys pad { }\ntrack pad { play low using pad }\npattern low { - - - - }",
    );
    assert_eq!(s.save(&edit), Applied::Queued);
    out.extend(s.play(&l[40_000..]));
    assert_eq!(s.player.swaps(), 1);
    let off = whole.iter().zip(&out).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(off < 1e-4, "the swap moves the guitar by {off}");
}

/// An edited chain is a new chain: the old one fades out as the new one
/// fades in, and the two add up to one guitar, not to two nor to none.
#[test]
fn an_edit_to_its_own_chain_crossfades() {
    let l = vec![0.2; 3 * 88200];
    let mut s = Session::new(LIVE);
    s.play(&l[..40_000]);
    let edit = LIVE.replace("gain(0.9) as g", "gain(0.9) as g > gain(1.0)");
    assert_eq!(s.save(&edit), Applied::Queued);
    let out = s.play(&l[40_000..]);
    assert_eq!(s.player.swaps(), 1);
    let steady = out[0];
    let (lo, hi) = out.iter().fold((f32::MAX, 0.0f32), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    assert!(lo > steady * 0.98 && hi < steady * 1.02, "{steady} goes from {lo} to {hi} in {CROSSFADE_SAMPLES} samples");
}

#[test]
fn a_knob_reaches_its_gain_without_a_new_engine() {
    let mut s = Session::new(LIVE);
    let l = vec![0.1; 44100];
    let before = *s.play(&l).last().unwrap();
    assert_eq!(s.save(&LIVE.replace("input gtr { }", "input gtr { gain 6db }")), Applied::Fast);
    let after = s.play(&l);
    assert!((after[44099] / before - 1.9953).abs() < 0.02, "{before} to {}", after[44099]);
    let jump = after.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    assert!(jump < 0.002, "a step of {jump}");
}

/// Silence in is exactly what `process` always did.
#[test]
fn a_song_without_a_live_input_does_not_change() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/demo.synth")).unwrap();
    let (mut a, mut b) = (Session::new(&src), Session::new(&src));
    let noise = tone(777.0, 0.9, BLOCK_SIZE);
    let (mut al, mut ar) = ([0.0; BLOCK_SIZE], [0.0; BLOCK_SIZE]);
    let (mut bl, mut br) = ([0.0; BLOCK_SIZE], [0.0; BLOCK_SIZE]);
    for _ in 0..2000 {
        a.player.process(&mut al, &mut ar);
        b.player.process_with_input(&noise, &noise, &mut bl, &mut br);
        assert_eq!((al, ar), (bl, br));
    }
}
