//! A note struck when every voice is busy.
//!
//! The ninth note used to take the oldest voice and start in it at once: a
//! voice still sounding was cut where it stood, a step as tall as the voice,
//! heard as a tick in any pad or arp with a long release. Now the voice that
//! gives way is the quietest one already releasing (else the oldest), and it
//! fades out over 4 ms in its own slot while the note starts in a spare one.

use tatum_core::dsl;
use tatum_core::graph::voice::Instrument;
use tatum_core::graph::GraphTemplate;
use tatum_core::song_engine::SongEngine;
use tatum_core::{BLOCK_SIZE, MAX_VOICES, SAMPLE_RATE};

fn graph(body: &str) -> GraphTemplate {
    let src = format!(
        "tempo 120\ninstrument i {{\n{body}\n}}\npattern p {{ C3 }}\ntrack t {{ play p using i out > master }}\n"
    );
    let ast = dsl::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let song = dsl::compiler::compile(&ast).unwrap_or_else(|e| panic!("{e:?}"));
    song.instruments[0].as_graph().expect("a graph").clone()
}

fn run_by(inst: &mut Instrument, samples: usize, block_len: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(samples);
    let mut block = [0.0f32; BLOCK_SIZE];
    while out.len() < samples {
        let n = (samples - out.len()).min(block_len);
        inst.process_block(&mut block[..n]);
        out.extend_from_slice(&block[..n]);
    }
    out
}

fn run(inst: &mut Instrument, samples: usize) -> Vec<f32> {
    run_by(inst, samples, BLOCK_SIZE)
}

fn secs(s: f32) -> usize {
    (s * SAMPLE_RATE) as usize
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// How much of `x` is a sine at `hz`: its amplitude.
fn tone(x: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let w = std::f64::consts::TAU * hz as f64 * i as f64 / SAMPLE_RATE as f64;
        // A Hann window, so a neighbouring note does not leak into this one.
        let h = 1.0 - (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
        re += v as f64 * h * w.cos();
        im += v as f64 * h * w.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / x.len() as f64) as f32
}

fn hz(note: u8) -> f32 {
    440.0 * 2f32.powf((note as f32 - 69.0) / 12.0)
}

/// Low sines with nothing that moves by itself: a step in the sum is a voice cut.
const SINES: &str = "  osc sine(110) as src\n  src > adsr(0.005, 0.1, 1.0, 2.0) as amp\n  amp > out";

#[test]
fn a_stolen_voice_fades_instead_of_stopping() {
    let one = peak(&run(&mut held(&[33]), secs(0.5))[secs(0.2)..]);
    // At sixteen places in the stolen voice's cycle.
    for k in 0..16 {
        let mut inst = held(&(33..33 + MAX_VOICES as u8).collect::<Vec<_>>());
        let before = run(&mut inst, secs(0.3) + k * 131);
        inst.note_on(60, 1.0);
        let after = run(&mut inst, secs(0.02));
        let calm = max_step(&before[before.len() - 2048..]);
        let mut joined = vec![*before.last().unwrap()];
        joined.extend_from_slice(&after);
        let step = max_step(&joined);
        // Cut dead, the step was the stolen voice's whole value: up to
        // `one`. Faded over 4 ms, a 55 Hz sine moves no faster than before.
        assert!(
            step < calm + 0.04 * one,
            "place {k}: a step of {step} when the ninth note came (the sum moved by at most {calm} before; one voice peaks at {one})"
        );
    }
}

#[test]
fn a_whole_chord_on_a_full_instrument_steals_without_a_step() {
    // Every note of a chord struck on one sample steals a voice. With four
    // spare voices the fifth steal found none free and started in a voice
    // that had not begun to fade: a step of that voice's whole value.
    let one = peak(&run(&mut held(&[33]), secs(0.5))[secs(0.2)..]);
    for chord in [5usize, 6, MAX_VOICES] {
        for k in 0..8 {
            let mut inst = held(&(33..33 + MAX_VOICES as u8).collect::<Vec<_>>());
            let before = run(&mut inst, secs(0.3) + k * 131);
            // The new notes are low sines too, so that all of them together
            // move less in a sample than one voice cut dead would.
            let notes: Vec<u8> = (0..chord as u8).map(|n| 36 + n * 2).collect();
            for &n in &notes {
                inst.note_on(n, 1.0);
            }
            let after = run(&mut inst, secs(0.02));
            let calm = max_step(&before[before.len() - 2048..]);
            let mut joined = vec![*before.last().unwrap()];
            joined.extend_from_slice(&after);
            let step = max_step(&joined);
            // A sine at full level moves by its angle a sample at most.
            let own: f32 = notes.iter().map(|&n| std::f32::consts::TAU * hz(n) / SAMPLE_RATE).sum();
            assert!(
                step < calm + 1.05 * own + 0.01 * one,
                "{chord} notes, place {k}: a step of {step} (the sum moved by at most {calm} before, the new notes move by {own}; one voice peaks at {one})"
            );
            // And the first sample after the chord is where the sound was.
            let first = (joined[1] - joined[0]).abs();
            assert!(first < calm + 0.01 * one, "{chord} notes, place {k}: the first sample jumps by {first}");
        }
    }
}

fn held(notes: &[u8]) -> Instrument {
    let mut inst = Instrument::new(graph(SINES));
    for &n in notes {
        inst.note_on(n, 1.0);
    }
    inst
}

#[test]
fn the_new_note_is_not_late_and_the_stolen_one_is_gone_in_five_ms() {
    // The sum is its voices added up, and every voice is the same in any
    // instrument: so with the ninth note the instrument must play what it
    // played without it, less the stolen voice (the oldest: note 33), plus
    // the ninth alone from the sample it was struck on.
    let notes: Vec<u8> = (33..33 + MAX_VOICES as u8).collect();
    let at = secs(0.3);
    let len = secs(0.1);
    let mut with = held(&notes);
    run(&mut with, at);
    with.note_on(60, 1.0);
    let with = run(&mut with, len);

    let mut without = held(&notes);
    let without = run(&mut without, at + len);
    let mut stolen = held(&[33]);
    let stolen = run(&mut stolen, at + len);
    // Alone, and struck at the same moment: where an oscillator is on its
    // drift goes by when the note comes.
    let mut ninth = held(&[]);
    run(&mut ninth, at);
    ninth.note_on(60, 1.0);
    let ninth = run(&mut ninth, len);

    let fade = secs(0.005);
    for i in 0..len {
        let want_gone = without[at + i] - stolen[at + i] + ninth[i];
        let err = (with[i] - want_gone).abs();
        // While it fades the stolen voice is still there, never louder than it was.
        let room = if i < fade { stolen[at + i].abs() + 1e-4 } else { 1e-4 };
        assert!(err <= room, "sample {i} after the ninth note: off by {err} (room {room})");
    }
    // And it does fade: the first sample still carries the stolen voice whole.
    let first = (with[0] - (without[at] + ninth[0])).abs();
    assert!(first < 0.02 * peak(&stolen), "the stolen voice was cut on the first sample: {first}");
}

#[test]
fn the_quietest_releasing_voice_gives_way_before_any_held_one() {
    let notes: Vec<u8> = (0..MAX_VOICES as u8).map(|n| 60 + n * 3).collect();
    let mut inst = held(&notes);
    run(&mut inst, secs(0.2));
    // Two are let go, the second of the pool first, so it is the quieter;
    // the oldest voice (the first) stays held.
    inst.note_off(notes[1]);
    run(&mut inst, secs(0.4));
    inst.note_off(notes[5]);
    run(&mut inst, secs(0.05));
    inst.note_on(100, 1.0);
    run(&mut inst, secs(0.01));
    let after = run(&mut inst, secs(0.2));
    assert!(tone(&after, hz(notes[1])) < 0.002, "the quietest releasing voice is still there");
    assert!(tone(&after, hz(notes[5])) > 0.02, "the louder releasing voice was taken");
    assert!(tone(&after, hz(notes[0])) > 0.05, "the oldest held voice was taken although two were releasing");

    // With none releasing, the oldest goes, as it always did.
    let mut inst = Instrument::new(graph(SINES));
    for &n in &notes {
        inst.note_on(n, 1.0);
        run(&mut inst, secs(0.01));
    }
    run(&mut inst, secs(0.2));
    inst.note_on(100, 1.0);
    run(&mut inst, secs(0.01));
    let after = run(&mut inst, secs(0.2));
    assert!(tone(&after, hz(notes[0])) < 0.002, "the oldest voice is still there");
    for &n in &notes[1..] {
        assert!(tone(&after, hz(n)) > 0.05, "note {n} was taken instead of the oldest");
    }
}

#[test]
fn more_notes_at_once_than_spare_voices_still_play_and_end() {
    // Sixteen notes struck on one sample over a full instrument: more steals
    // than there are spare voices to fade in. Every new note sounds, nothing
    // is left held, and nothing blows up.
    let mut inst = held(&(30..30 + MAX_VOICES as u8).collect::<Vec<_>>());
    run(&mut inst, secs(0.1));
    for n in 0..16u8 {
        inst.note_on(70 + n, 1.0);
    }
    let x = run(&mut inst, secs(0.3));
    assert!(x.iter().all(|v| v.is_finite()));
    // The eight that gave way faded; the ninth to sixteenth took the place of
    // notes struck on this very sample, which had not sounded yet.
    // So nothing moves faster while they change places than the eight new
    // notes do by themselves once they are up.
    let (step, later) = (max_step(&x[..secs(0.02)]), max_step(&x[secs(0.1)..]));
    assert!(step < later + 0.02, "a step of {step} under sixteen notes at once (the notes alone move by {later})");
    for n in 8..16u8 {
        assert!(tone(&x[secs(0.05)..], hz(70 + n)) > 0.05, "note {} is not sounding", 70 + n);
    }
    for n in 0..16u8 {
        inst.note_off(70 + n);
    }
    run(&mut inst, secs(2.5));
    assert!(inst.is_idle());
}

#[test]
fn a_steal_plays_the_same_whatever_the_block_length() {
    let play = |block_len: usize| {
        let mut inst =
            Instrument::new(graph("  osc saw as src\n  src > adsr(0.005, 0.1, 0.8, 2.0) as amp\n  amp > out"));
        let mut out = Vec::new();
        for i in 0..40u8 {
            let note = 45 + (i * 5) % 12;
            inst.note_on(note, 1.0);
            out.extend(run_by(&mut inst, 4000, block_len));
            inst.note_off(note);
            out.extend(run_by(&mut inst, 1513, block_len));
        }
        out
    };
    let a = play(BLOCK_SIZE);
    for len in [1, 37, 64, 100] {
        assert!(a == play(len), "blocks of {len} samples play something else");
    }
}

/// A pad of long releases under a run of notes, on a module: the largest
/// step between two samples, against the same run with a release too short
/// for any voice to be stolen.
fn module_run(kind: &str, release: &str) -> f32 {
    let src = format!(
        "tempo 120\nmodule {kind} v {{\n  attack 5ms\n  sustain 100%\n  release {release}\n{}}}\n\
         pattern p {{ C2 D2 E2 F2 G2 A2 B2 C3 D3 E3 F3 G3 A3 B3 C4 D4 }}\n\
         track t {{ play p using v out > master }}\n",
        if kind == "keys" { "  voice_mode poly\n  cutoff 400hz\n  chorus_mix 0%\n" } else { "  mod_index 0%\n" }
    );
    let mut engine = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    engine.set_output_gain(1.0);
    let x = engine.render(4).0;
    max_step(&x[x.len() / 2..]) / peak(&x)
}

#[test]
fn module_voice_pools_do_not_click_when_they_steal() {
    for kind in ["keys", "fm"] {
        let (long, short) = (module_run(kind, "2s"), module_run(kind, "100ms"));
        println!("{kind}: step {long} with stolen voices, {short} without");
        assert!(long < short * 2.0, "{kind}: stolen voices step {long}, a run with none stolen {short}");
    }
}
