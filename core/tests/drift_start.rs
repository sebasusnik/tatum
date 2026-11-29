//! Where an oscillator's drift is when a note starts.
//!
//! The drift is a slow walk of the pitch, a few cents wide, 0.4 to 0.9 s a
//! stretch. A voice makes its oscillators anew with each note, and the walk
//! started again from the note itself: 50 ms into a note the pitch had moved
//! 0.015 cents (the drift this walk replaced was 0.7 cents off by then), so a
//! short note had no drift at all, and every long note bent along the very
//! same curve. A note now finds each oscillator somewhere along its walk, a
//! different place for each note.

use tatum_core::dsl;
use tatum_core::graph::voice::Instrument;
use tatum_core::graph::GraphTemplate;
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

fn graph(body: &str) -> GraphTemplate {
    let src = format!(
        "tempo 120\ninstrument i {{\n{body}\n}}\npattern p {{ C3 }}\ntrack t {{ play p using i out > master }}\n"
    );
    let ast = dsl::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let song = dsl::compiler::compile(&ast).unwrap_or_else(|e| panic!("{e:?}"));
    song.instruments[0].as_graph().expect("a graph").clone()
}

fn run(inst: &mut Instrument, samples: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(samples);
    let mut block = [0.0f32; BLOCK_SIZE];
    while out.len() < samples {
        let n = (samples - out.len()).min(BLOCK_SIZE);
        inst.process_block(&mut block[..n]);
        out.extend_from_slice(&block[..n]);
    }
    out
}

fn secs(s: f64) -> usize {
    (s * SAMPLE_RATE as f64) as usize
}

/// How far the pitch of `x` is from `hz`, in cents, between `from` and
/// `from + 2 len`: by how much its phase against a sine at `hz` turns from
/// the first half of that stretch to the second.
fn cents_off(x: &[f32], hz: f64, from: usize, len: usize) -> f64 {
    let w = std::f64::consts::TAU * hz / SAMPLE_RATE as f64;
    let part = |a: usize| {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for i in 0..len {
            let h = 1.0 - (std::f64::consts::TAU * i as f64 / len as f64).cos();
            let n = (a + i) as f64;
            re += x[a + i] as f64 * h * (w * n).cos();
            im -= x[a + i] as f64 * h * (w * n).sin();
        }
        im.atan2(re)
    };
    let mut turn = part(from + len) - part(from);
    while turn > std::f64::consts::PI {
        turn -= std::f64::consts::TAU;
    }
    while turn < -std::f64::consts::PI {
        turn += std::f64::consts::TAU;
    }
    let off_hz = turn / (std::f64::consts::TAU * len as f64 / SAMPLE_RATE as f64);
    1200.0 * (1.0 + off_hz / hz).log2()
}

const SINE: &str = "  osc sine as src\n  src > adsr(0.001, 0.1, 1.0, 0.01) as amp\n  amp > out";

/// The pitch of each of `count` short notes on A4, 20 to 80 ms into the note.
fn short_notes(count: usize) -> Vec<f64> {
    let mut inst = Instrument::new(graph(SINE));
    (0..count)
        .map(|_| {
            inst.note_on(69, 1.0);
            let x = run(&mut inst, secs(0.1));
            inst.note_off(69);
            run(&mut inst, secs(0.05));
            cents_off(&x, 440.0, secs(0.02), secs(0.03))
        })
        .collect()
}

#[test]
fn a_short_note_has_its_drift_and_no_two_notes_the_same() {
    let cents = short_notes(48);
    let rms = (cents.iter().map(|c| c * c).sum::<f64>() / cents.len() as f64).sqrt();
    let far = cents.iter().fold(0.0f64, |m, c| m.max(c.abs()));
    println!("48 notes, 20 to 80 ms in: {rms:.2} cents rms, {far:.2} at the furthest");
    // The walk sits 0.73 cents rms from the note and reaches 2.07.
    assert!(rms > 0.4 && rms < 1.1, "short notes are {rms:.3} cents rms from the note");
    assert!(far < 2.3, "a short note is {far:.2} cents from the note");
    // Not one curve played again and again: the notes are apart from each other.
    let mean = cents.iter().sum::<f64>() / cents.len() as f64;
    let spread = (cents.iter().map(|c| (c - mean) * (c - mean)).sum::<f64>() / cents.len() as f64).sqrt();
    assert!(spread > 0.4, "the notes are all {mean:.2} cents off, within {spread:.3}");
    assert!(mean.abs() < 0.4, "the notes lean {mean:+.2} cents");
}

#[test]
fn the_notes_are_the_same_every_time_the_song_is_played() {
    assert_eq!(short_notes(8), short_notes(8));
}
