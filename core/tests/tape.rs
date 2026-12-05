//! The `tape` node, part by part: each test holds one of the things it does
//! and fails with that part taken out. Nothing here is tuned to 44.1 kHz:
//! the same numbers hold at every rate the engine is built for.

use tatum_core::effects::tape::{Settings, Tape};
use tatum_core::graph::node::NodeSpec;
use tatum_core::song_engine::SongEngine;
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

/// Every part out: no ceiling, the top open, the low cut at 5 Hz, a still
/// transport, no hiss.
const OFF: [Option<f32>; 6] = [Some(0.0), Some(20_000.0), Some(5.0), Some(0.0), Some(0.0), Some(-100.0)];
const DRIVE: usize = 0;
const TOP: usize = 1;
const LOW: usize = 2;
const WOW: usize = 3;
const FLUTTER: usize = 4;
const HISS: usize = 5;

/// A tape with every part out but the ones given.
fn only(amount: f32, parts: &[(usize, f32)]) -> Tape {
    let mut written = OFF;
    for (i, v) in parts {
        written[*i] = Some(*v);
    }
    Tape::new(Settings::new(amount, written), 7)
}

fn seconds(s: f32) -> usize {
    (SAMPLE_RATE * s) as usize
}

fn sine(hz: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (std::f64::consts::TAU * hz as f64 * i as f64 / SAMPLE_RATE as f64).sin() as f32).collect()
}

/// White noise, the same every run.
fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            (s >> 8) as f32 / 8388608.0 - 1.0
        })
        .collect()
}

/// The amplitude of the sine at `hz` in `x` (a Hann window over all of it).
fn amp_at(x: &[f32], hz: f32) -> f64 {
    let (mut s, mut c) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
        let p = std::f64::consts::TAU * hz as f64 * i as f64 / SAMPLE_RATE as f64;
        s += *v as f64 * w * p.sin();
        c += *v as f64 * w * p.cos();
    }
    4.0 * (s * s + c * c).sqrt() / x.len() as f64
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-30).log10()
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

/// What a tape does to the level of a steady sine, in dB, and the settled
/// second half of what came out.
fn through(t: &mut Tape, hz: f32, amp: f32) -> (f64, Vec<f32>) {
    let n = seconds(1.0);
    let y: Vec<f32> = sine(hz, amp, n).iter().map(|v| t.process(*v)).collect();
    let y = y[n / 2..].to_vec();
    (db(amp_at(&y, hz) / amp as f64), y)
}

/// Quiet sound passes at its level (a `saturate` lifts it); loud sound is
/// rounded, and lopsidedly: an even harmonic beside the odd ones.
#[test]
fn the_ceiling_rounds_loud_sound_and_leaves_quiet_sound_alone() {
    let (quiet, _) = through(&mut only(0.0, &[(DRIVE, 2.0)]), 220.0, 0.01);
    assert!(quiet.abs() < 0.05, "a sine at -40 dB comes out {quiet:+.3} dB from where it went in");
    let (loud, y) = through(&mut only(0.0, &[(DRIVE, 2.0)]), 220.0, 0.9);
    assert!((-6.0..-3.0).contains(&loud), "a sine at 0.9 through drive 2 loses {loud:.2} dB");
    let f = amp_at(&y, 220.0);
    let (h2, h3) = (db(amp_at(&y, 440.0) / f), db(amp_at(&y, 660.0) / f));
    assert!((-22.0..-12.0).contains(&h3), "third harmonic {h3:.1} dBc");
    assert!((-45.0..-25.0).contains(&h2), "second harmonic {h2:.1} dBc: the ceiling is not lopsided");
    // Without the ceiling the same sine is the same sine.
    let (clean, y) = through(&mut only(0.0, &[]), 220.0, 0.9);
    assert!(clean.abs() < 0.01 && db(amp_at(&y, 660.0) / 0.9) < -100.0, "with drive 0 it is not a wire: {clean}");
    // Whatever goes in, what comes out is held: the ceiling is one.
    for drive in [0.05, 1.0, 10.0] {
        let mut t = Tape::new(Settings::new(1.0, [Some(drive), None, None, None, None, None]), 7);
        let wild = noise(seconds(0.5), 3);
        let top = wild.iter().fold(0.0f32, |m, v| m.max(t.process(*v * 1.0e6).abs()));
        assert!(top.is_finite() && top < 60.0, "drive {drive}: an input of a million comes out at {top}");
    }
}

/// The highs reach the ceiling first: at a level where 200 Hz loses under
/// 2 dB, 8 kHz loses 3 dB more. Quiet, both pass.
#[test]
fn the_highs_are_rounded_before_the_lows() {
    let high = (8000.0f32).min(0.3 * SAMPLE_RATE);
    let (low_loud, _) = through(&mut only(0.0, &[(DRIVE, 2.0)]), 200.0, 0.5);
    let (high_loud, _) = through(&mut only(0.0, &[(DRIVE, 2.0)]), high, 0.5);
    assert!(
        low_loud > -2.2 && high_loud < low_loud - 3.0,
        "at 0.5: 200 Hz {low_loud:.2} dB, {high} Hz {high_loud:.2} dB"
    );
    let (high_quiet, _) = through(&mut only(0.0, &[(DRIVE, 2.0)]), high, 0.005);
    assert!(high_quiet.abs() < 0.1, "a quiet {high} Hz sine is moved by {high_quiet:.3} dB");
}

/// Made at four times the rate: what the ceiling makes past the top of the
/// band is not folded back. A sine at 0.113 of the rate (5 kHz at 44.1)
/// driven hard: what is left with the sine and its harmonics under half the
/// rate taken away is 71 dB under what comes out. Made at the rate itself
/// it is 17.
#[test]
fn what_the_ceiling_makes_does_not_fold_back() {
    let n = 1 << 14;
    let cycles = (0.1134 * n as f64).round();
    let w = std::f64::consts::TAU * cycles / n as f64;
    let mut t = only(0.0, &[(DRIVE, 3.0)]);
    let mut y: Vec<f64> = (0..3 * n).map(|i| t.process(0.9 * (w * i as f64).sin() as f32) as f64).collect();
    let mut y = y.split_off(2 * n);
    let total: f64 = y.iter().map(|v| v * v).sum();
    // Take away DC, the sine and each harmonic that fits under half the rate.
    let mut k = 0.0;
    while k * cycles < n as f64 / 2.0 {
        let (mut s, mut c) = (0.0, 0.0);
        for (i, v) in y.iter().enumerate() {
            s += v * (k * w * i as f64).sin();
            c += v * (k * w * i as f64).cos();
        }
        let scale = if k == 0.0 { 1.0 } else { 2.0 } / n as f64;
        for (i, v) in y.iter_mut().enumerate() {
            *v -= scale * (s * (k * w * i as f64).sin() + c * (k * w * i as f64).cos());
        }
        k += 1.0;
    }
    let left = 10.0 * (y.iter().map(|v| v * v).sum::<f64>() / total).log10();
    assert!(left < -60.0, "{left:.1} dB of what comes out is no harmonic of the sine");
}

/// `top` is 3 dB down where it is written and falls at 12 dB an octave;
/// `low` the same at the bottom, with the head bump over it growing with
/// `amount` (3 dB at 1). The corners are warped, so this holds at any rate.
#[test]
fn the_top_and_the_low_cut_are_where_they_are_written() {
    let at = |parts: &[(usize, f32)], amount: f32, hz: f32| through(&mut only(amount, parts), hz, 0.1).0;
    let top = [(TOP, 4000.0)];
    assert!((at(&top, 0.0, 4000.0) + 3.01).abs() < 0.1, "top=4khz at 4 kHz: {:.2} dB", at(&top, 0.0, 4000.0));
    assert!(at(&top, 0.0, 1000.0).abs() < 0.05, "top=4khz at 1 kHz: {:.2} dB", at(&top, 0.0, 1000.0));
    assert!((at(&top, 0.0, 2000.0) + 0.26).abs() < 0.1, "top=4khz at 2 kHz: {:.2} dB", at(&top, 0.0, 2000.0));
    let low = [(LOW, 100.0)];
    assert!((at(&low, 0.0, 100.0) + 3.01).abs() < 0.1, "low=100hz at 100 Hz: {:.2} dB", at(&low, 0.0, 100.0));
    assert!((at(&low, 0.0, 50.0) + 12.3).abs() < 0.3, "low=100hz at 50 Hz: {:.2} dB", at(&low, 0.0, 50.0));
    assert!(at(&low, 0.0, 1000.0).abs() < 0.05, "low=100hz at 1 kHz: {:.2} dB", at(&low, 0.0, 1000.0));
    // The bump: nothing at amount 0, 3 dB a little over the corner at 1.
    let bump = (100..200).step_by(5).map(|hz| at(&low, 1.0, hz as f32)).fold(f64::MIN, f64::max);
    let flat = (100..200).step_by(5).map(|hz| at(&low, 0.0, hz as f32)).fold(f64::MIN, f64::max);
    assert!((bump - 3.0).abs() < 0.2 && flat < 0.01, "the head bump is {bump:.2} dB at 1 and {flat:.2} dB at 0");
    // Everything out, it is flat.
    for hz in [30.0, 100.0, 1000.0, 5000.0] {
        assert!(at(&[], 0.0, hz).abs() < 0.2, "with every part out, {hz} Hz moves {:.2} dB", at(&[], 0.0, hz));
    }
}

/// How far a 1 kHz sine is bent, each way at the most, in cents: its
/// frequency read from its upward zero crossings over 20 ms at a time.
fn bend_cents(y: &[f32]) -> f64 {
    let mut crossings = Vec::new();
    for i in 1..y.len() {
        if y[i - 1] < 0.0 && y[i] >= 0.0 {
            crossings.push(i as f64 - y[i] as f64 / (y[i] - y[i - 1]) as f64);
        }
    }
    let span = 20;
    crossings
        .windows(span + 1)
        .map(|w| 1200.0 * (span as f64 * SAMPLE_RATE as f64 / (w[span] - w[0]) / 1000.0).log2().abs())
        .fold(0.0, f64::max)
}

/// Wow and flutter bend the whole signal, by what the `delay` node's bend
/// its repeats: about 25 cents at `wow=1`, a quarter of that at 25%, and a
/// faster, smaller tremble from the flutter. Still, nothing is bent.
#[test]
fn wow_and_flutter_bend_the_pitch_of_the_whole_signal() {
    let bend = |parts: &[(usize, f32)]| {
        let mut t = only(0.0, parts);
        let y: Vec<f32> = sine(1000.0, 0.5, seconds(12.0)).iter().map(|v| t.process(*v)).collect();
        bend_cents(&y[seconds(0.2)..])
    };
    let still = bend(&[]);
    assert!(still < 0.05, "with no wow the sine is bent {still:.3} cents");
    let (full, quarter) = (bend(&[(WOW, 1.0)]), bend(&[(WOW, 0.25)]));
    assert!((17.0..30.0).contains(&full), "wow=1 bends {full:.1} cents");
    assert!((full / quarter - 4.0).abs() < 0.4, "wow=25% bends {quarter:.1} cents, wow=1 {full:.1}");
    let flutter = bend(&[(FLUTTER, 1.0)]);
    assert!((4.0..20.0).contains(&flutter), "flutter=1 bends {flutter:.1} cents");
}

/// One tape carries both sides: they are bent together, and apart only by
/// a little, so the stereo moves and the mono sum keeps its level. A mono
/// sound with the wow and flutter where `tape(100%)` puts them: the sum of
/// the sides is within 0.1 dB of a side (0.5 dB with both at their most),
/// and there is something that is only on a side.
#[test]
fn the_sides_breathe_and_the_mono_sum_keeps_its_level() {
    for (wow, flutter, most) in [(0.25, 0.2, -0.1), (1.0, 1.0, -0.5)] {
        let mut t = only(0.0, &[(WOW, wow), (FLUTTER, flutter)]);
        let x = noise(seconds(8.0), 11);
        let (mut mid, mut side, mut sides) = (Vec::new(), Vec::new(), Vec::new());
        // Noise falling at 6 dB an octave from 2 kHz, as music does.
        let (mut held, a) = (0.0, 1.0 - (-std::f32::consts::TAU * 2000.0 / SAMPLE_RATE).exp());
        for v in &x {
            held += a * (*v - held);
            let (l, r) = t.process_stereo(held * 0.3, held * 0.3);
            mid.push(0.5 * (l + r));
            side.push(0.5 * (l - r));
            sides.push(l);
        }
        let from = seconds(0.5);
        let loss = db(rms(&mid[from..]) / rms(&sides[from..]));
        let apart = db(rms(&side[from..]) / rms(&sides[from..]));
        assert!(loss > most, "wow {wow}: the mono sum is {loss:.2} dB under a side");
        assert!((-60.0..-10.0).contains(&apart), "wow {wow}: what the sides do not share is {apart:.1} dB under them");
    }
}

/// The hiss alone: a tape with it less the same tape without it.
fn hiss_of(mut with: Tape, x: &[(f32, f32)]) -> (Vec<f32>, Vec<f32>) {
    let mut without = only(0.0, &[]);
    x.iter()
        .map(|&(l, r)| {
            let (a, b) = (with.process_stereo(l, r), without.process_stereo(l, r));
            (a.0 - b.0, a.1 - b.1)
        })
        .unzip()
}

/// The hiss stands where it is written under the signal's peaks, whatever
/// the signal's level; it is the same every run, different on each side and
/// for each seed; and it has the same level a hertz at every rate.
#[test]
fn the_hiss_stands_under_the_signal_at_its_level() {
    let n = seconds(3.0);
    for amp in [0.5f32, 0.02] {
        let x: Vec<(f32, f32)> = sine(220.0, amp, n).iter().map(|v| (*v, *v)).collect();
        let (l, r) = hiss_of(only(0.0, &[(HISS, -40.0)]), &x);
        let (l, r) = (&l[n / 2..], &r[n / 2..]);
        // Up to 10 kHz, which every rate has: the level a hertz is the same.
        let band = |h: &[f32]| {
            let mut p = 0.0;
            for k in 1..100 {
                p += amp_at(&h[..seconds(0.2)], k as f32 * 100.0).powi(2);
            }
            10.0 * (p / 99.0).log10() - db(amp as f64)
        };
        let level = db(rms(l) / amp as f64);
        if SAMPLE_RATE == 44100.0 {
            assert!((level + 40.0).abs() < 0.5, "hiss=-40db under a sine of {amp} is at {level:.2} dB");
        }
        assert!((band(l) + 71.7).abs() < 1.5, "a bin of the hiss up to 10 kHz is {:.1} dB under the sine", band(l));
        let same: f64 =
            l.iter().zip(r).map(|(a, b)| (*a as f64) * (*b as f64)).sum::<f64>() / (rms(l) * rms(r) * l.len() as f64);
        assert!(same.abs() < 0.05, "left and right hiss as one: correlation {same:.3}");
        let (again, _) = hiss_of(only(0.0, &[(HISS, -40.0)]), &x);
        assert!(again[n / 2..] == *l, "the hiss is not the same on a second run");
        let mut other = OFF;
        other[HISS] = Some(-40.0);
        let (seeded, _) = hiss_of(Tape::new(Settings::new(0.0, other), 8), &x);
        assert!(seeded[n / 2..] != *l, "another seed gives the same hiss");
    }
    // None at -100.
    let x: Vec<(f32, f32)> = sine(220.0, 0.5, n).iter().map(|v| (*v, *v)).collect();
    let (none, _) = hiss_of(only(0.0, &[]), &x);
    assert!(none.iter().all(|v| *v == 0.0));
}

/// Silence in is silence out: nothing before the first sound, the hiss
/// still there 0.2 s after the sound ends and everything under -120 dB at
/// 0.7 s, and the whole node at exact zero within 1.5 s, at the hiss's
/// loudest and with every part in.
#[test]
fn the_hiss_ends_with_the_signal_and_silence_stays_silent() {
    let mut t = Tape::new(Settings::new(1.0, [None, None, None, None, None, Some(-20.0)]), 7);
    for _ in 0..seconds(1.0) {
        assert_eq!(t.process_stereo(0.0, 0.0), (0.0, 0.0), "it hisses with nothing going in");
    }
    let x = sine(220.0, 0.5, seconds(2.0));
    let mut loud = Vec::new();
    for v in &x {
        loud.push(t.process_stereo(*v, *v).0);
    }
    // While it plays the hiss is there: 20 dB under a peak of 0.5 over 5 kHz.
    let over = amp_at(&loud[seconds(1.0)..], 7000.0f32.min(0.4 * SAMPLE_RATE));
    assert!(over > 1.0e-5, "no hiss under the sound: {over}");
    let mut after = Vec::new();
    for _ in 0..seconds(2.0) {
        let (l, r) = t.process_stereo(0.0, 0.0);
        after.push(l.abs().max(r.abs()));
    }
    let top = |a: f32, b: f32| after[seconds(a)..seconds(b)].iter().fold(0.0f32, |m, v| m.max(*v));
    assert!(top(0.02, 0.2) > 1.0e-3, "the hiss is cut with the note instead of staying: {}", top(0.02, 0.2));
    assert!(top(0.7, 1.0) < 1.0e-6, "0.7 s after the sound, {} is still coming out", top(0.7, 1.0));
    assert_eq!(top(1.5, 2.0), 0.0, "1.5 s after the sound it is not at exact zero");
}

const SPARSE: &str = r#"
tempo 120
instrument pad {
  osc saw(110) as a
  a > lowpass(1200hz, 0.1) as f
  f > adsr(0.01, 0.1, 0.8, 0.05) as amp
  amp > out
}
pattern rests { . . . . }
pattern line { C3 . . . }
"#;
const KEYS: &str = "track keys { play rests using pad level 0.5 out > CHAIN > master }\n";
const LINE: &str = "track b { play line using pad level 0.5 out > CHAIN > master }\n";

fn render(src: &str, blocks: usize) -> (Vec<f32>, Vec<f32>, SongEngine) {
    let mut e = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}"));
    e.start();
    let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    let (mut ol, mut or) = (Vec::new(), Vec::new());
    for _ in 0..blocks {
        e.process_block_stereo(&mut l, &mut r);
        ol.extend_from_slice(&l);
        or.extend_from_slice(&r);
    }
    (ol, or, e)
}

/// In a song: a track that only the keys play, with a tape at its loudest
/// hiss on its chain, goes to sleep after its note like any other (the
/// engine skips a track whose chain puts out nothing), and the song with it
/// ends at exact zero.
#[test]
fn a_track_with_a_tape_goes_quiet_and_is_skipped() {
    let src = format!("{SPARSE}{KEYS}").replace("CHAIN", "tape(100%, hiss=-20db)");
    let mut e = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
    e.start();
    let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    let blocks = |s: f32| (s * SAMPLE_RATE / BLOCK_SIZE as f32) as usize;
    e.live_note_on(0, 60, 0.9);
    let mut heard = 0.0f32;
    for _ in 0..blocks(0.5) {
        e.process_block_stereo(&mut l, &mut r);
        heard = l.iter().fold(heard, |m, v| m.max(v.abs()));
    }
    assert!(heard > 0.01, "the note did not sound: {heard}");
    assert_eq!(e.silent_track_count(), 0);
    e.live_note_off(0, 60);
    for _ in 0..blocks(2.5) {
        e.process_block_stereo(&mut l, &mut r);
    }
    assert_eq!(e.silent_track_count(), 1, "the track's tape keeps it awake");
    assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0), "the song does not end at zero");
}

/// The hiss is drawn from the name of what the node stands in, not from its
/// place: a node written in front of it leaves the render what it was, to
/// the bit, and two tracks' tapes do not hiss as one. Every render is the
/// same render.
#[test]
fn the_hiss_keeps_to_its_track_whatever_stands_in_front() {
    let song = |chain: &str| render(&format!("{SPARSE}{LINE}").replace("CHAIN", chain), 400);
    let (plain, _, _) = song("tape(60%, hiss=-30db)");
    let (again, _, _) = song("tape(60%, hiss=-30db)");
    assert!(plain.iter().any(|v| *v != 0.0) && plain == again, "two renders differ");
    let (moved, _, _) = song("gain(1.0) > tape(60%, hiss=-30db)");
    assert!(plain == moved, "a node in front of the tape changed its hiss");
    let (renamed, _, _) =
        render(&format!("{SPARSE}{LINE}").replace("CHAIN", "tape(60%, hiss=-30db)").replace("track b", "track c"), 400);
    assert!(plain != renamed, "two tracks' tapes hiss as one");
    let (labelled, _, _) = song("tape(60%, hiss=-30db) as deck");
    assert!(plain != labelled, "a tape's name is not what its hiss is drawn from");
}

/// `amount` is one knob for the whole: it gives every argument that is not
/// written its value, and leaves the written ones.
#[test]
fn amount_moves_what_is_not_written() {
    let x = noise(seconds(0.5), 5);
    let run = |t: &mut Tape| x.iter().map(|v| t.process(*v * 0.3)).collect::<Vec<f32>>();
    let (low, high) = (Settings::new(0.2, [None; 6]), Settings::new(0.9, [None; 6]));
    for i in 0..6 {
        assert_eq!(high.values[i], Settings::follow(0.9, i));
        assert!(high.values[i] != low.values[i], "argument {i} does not follow the knob");
    }
    let held = Settings::new(0.9, [Some(0.0), None, None, Some(0.0), Some(0.0), None]);
    assert_eq!((held.values[0], held.values[3], held.values[1]), (0.0, 0.0, high.values[1]));
    let (a, b) = (run(&mut Tape::new(held, 7)), run(&mut Tape::new(high, 7)));
    assert!(a != b && a == run(&mut Tape::new(held, 7)), "a written drive followed the knob");
}

/// The worst 50 ms of a quiet sine through a tape blended half and half,
/// against the sine, in dB, over 6 s: with the node's own dry side, or with
/// the sound as it went in.
fn worst_half_wet(amount: f32, parts: &[(usize, f32)], hz: f32, own: bool) -> f64 {
    let mut written = [None, None, None, None, None, Some(-100.0)];
    for (i, v) in parts {
        written[*i] = Some(*v);
    }
    let mut node = NodeSpec::Tape { set: Settings::new(amount, written), seed: 7 }.instantiate();
    assert!(node.is_late());
    let mut blend = Vec::new();
    for v in sine(hz, 0.01, seconds(6.0)) {
        let (wet, _) = node.process_stereo(v, v);
        let (dry, _) = node.late_dry().expect("a tape has a dry side of its own");
        blend.push(0.5 * (wet + if own { dry } else { v }));
    }
    // By its level, not by what is left at `hz`: the wow moves the sine off it.
    blend[seconds(0.5)..]
        .chunks_exact(seconds(0.05))
        .map(|c| db(rms(c) * std::f64::consts::SQRT_2 / 0.01))
        .fold(f64::MAX, f64::min)
}

/// A `wet=` under 1 blends the tape's colour with the clean sound, and the
/// transport carries both: with the wow and flutter where the knob puts
/// them, and at their most, a sine half wet never falls into a notch. (With
/// the dry side standing still while the wet swings it was a flanger: 30 dB
/// notches from 440 Hz up at `tape(100%, wet=0.5)`.) The frequencies are the
/// ones those notches were deepest at.
#[test]
fn a_dry_wet_blend_does_not_comb_with_the_wow_on() {
    let top = 0.4 * SAMPLE_RATE;
    for (amount, parts, hz) in [
        (0.3, &[][..], 2100.0f32),
        (0.6, &[][..], 1070.0),
        (0.6, &[][..], 4000.0),
        (1.0, &[][..], 550.0),
        (1.0, &[][..], 2000.0),
        (0.3, &[(WOW, 1.0)][..], 143.0),
        (0.6, &[(WOW, 1.0), (FLUTTER, 1.0)][..], 437.0),
        (0.6, &[(WOW, 1.0), (FLUTTER, 1.0)][..], 3000.0),
    ] {
        let hz = hz.min(top);
        let worst = worst_half_wet(amount, parts, hz, true);
        let raw = worst_half_wet(amount, parts, hz, false);
        println!(
            "tape({amount}, {parts:?}, wet=0.5) at {hz} Hz: worst 50 ms {worst:+.2} dB (dry standing still: {raw:+.1})"
        );
        assert!(worst > -3.0, "tape({amount}, {parts:?}, wet=0.5): {hz} Hz falls to {worst:+.1} dB");
        assert!(raw < -6.0, "tape({amount}, {parts:?}): the test would not see a comb at {hz} Hz: {raw:+.1} dB");
    }
    // The transport still, the two are in step as well: a sine keeps its level.
    let spec = NodeSpec::Tape { set: Settings::new(0.0, OFF), seed: 7 };
    let from = seconds(0.25);
    let mut worst = 0.0f64;
    for step in 3..9 {
        let hz = step as f32 * 0.025 * SAMPLE_RATE;
        let mut node = spec.instantiate();
        let mut blend = Vec::new();
        for v in sine(hz, 0.3, seconds(0.5)) {
            let (wet, _) = node.process_stereo(v, v);
            blend.push(0.5 * (wet + node.late_dry().unwrap().0));
        }
        worst = worst.max(db(amp_at(&blend[from..], hz) / 0.3).abs());
    }
    assert!(worst < 0.1, "half wet with the transport still, a sine is up to {worst:.2} dB from its level");
}

const HELD: &str = r#"
tempo 120
instrument tone {
  osc sine(110) as a
  a > adsr(0.01, 0.1, 1.0, 0.05) as amp
  amp > out
}
pattern rests { . . . . }
track keys { play rests using tone level 0.5 out > CHAIN > master }
"#;

/// A held note through `chain` with its first node's wet turned from
/// `from` to `to`: the largest step from one sample to the next in the 0.4 s
/// after the turn, and the largest bend (second difference), each against
/// the larger of what the note has standing at either end; and the lowest
/// the note's level falls through the turn (over a period of it at a time),
/// against the lower of its level at either end.
fn turn(chain: &str, from: f32, to: f32) -> (f64, f64, f64) {
    let mut e = SongEngine::from_source(&HELD.replace("CHAIN", chain)).unwrap_or_else(|e| panic!("{e}"));
    e.start();
    assert!(e.set_node_wet(0, 0, from));
    let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    let mut run = |e: &mut SongEngine, s: f32| {
        let mut out = Vec::new();
        for _ in 0..(s * SAMPLE_RATE / BLOCK_SIZE as f32) as usize {
            e.process_block_stereo(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        out
    };
    e.live_note_on(0, 45, 0.9);
    let before = run(&mut e, 1.0);
    assert!(e.set_node_wet(0, 0, to));
    let during = run(&mut e, 0.4);
    let after = run(&mut e, 0.3);
    let step = |y: &[f32]| y.windows(2).map(|w| (w[1] - w[0]).abs() as f64).fold(0.0, f64::max);
    let bend = |y: &[f32]| y.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs() as f64).fold(0.0, f64::max);
    let steady = &before[before.len() / 2..];
    assert!(steady.iter().fold(0.0f32, |m, v| m.max(v.abs())) > 0.05, "{chain}: the note does not sound");
    // The turn itself, with the samples on each side of it.
    let turned: Vec<f32> = before[before.len() - 2..].iter().chain(&during).copied().collect();
    let period = (SAMPLE_RATE / 110.0) as usize;
    let lowest = |y: &[f32]| y.windows(period).step_by(8).map(rms).fold(f64::MAX, f64::min);
    (
        step(&turned) / step(steady).max(step(&after)),
        bend(&turned) / bend(steady).max(bend(&after)),
        lowest(&turned) / lowest(steady).min(lowest(&after)),
    )
}

/// Turning a tape's `wet` while it plays does not step the sound: in and out
/// of bypass and down from fully wet, a held low note moves from one sample
/// to the next by no more than it does standing, as with a `saturate`. The
/// tape is late by its transport's swing (4 ms at `wow=1`): its lines are
/// filled before the crossing starts, the crossing takes as long as that
/// asks, and the dry side is on its line from the first sample. (It crossed
/// to an empty line: a step a third of the wave's height at `wow=1`.)
#[test]
fn turning_the_wet_of_a_tape_does_not_step() {
    for (from, to) in [(0.0, 1.0), (1.0, 0.0), (1.0, 0.5), (0.5, 0.0), (0.0, 0.3)] {
        // What a `saturate` shows on the same turn, to read beside it: up to
        // 1.14 times the note's own step at 44.1 kHz and 1.30 at 22050 Hz
        // leaving bypass, and a corner of its own. The tape stays under 1.09.
        let (most, corner, _) = turn("saturate(0.5)", from, to);
        println!("saturate(0.5) wet {from} -> {to}: step {most:.3} times the note's own, bend {corner:.2}");
        for chain in ["tape(30%)", "tape(60%)", "tape(100%, hiss=-100db)", "tape(30%, wow=1)"] {
            let (step, bend, level) = turn(chain, from, to);
            println!(
                "{chain} wet {from} -> {to}: step {step:.3} times the note's own, bend {bend:.2}, level {level:.3}"
            );
            assert!(step < 1.15, "{chain}, wet {from} to {to}: a step {step:.2} times the note's own");
            assert!(bend < 15.0, "{chain}, wet {from} to {to}: a corner {bend:.1} times the note's own");
            // A hole is no step: the note is there all the way through. (Not
            // asked of `wow=1`: 4 ms late, a 110 Hz note is on the other side
            // of its wave, and half way across the two nearly cancel.)
            assert!(
                level > 0.85 || chain.contains("wow=1"),
                "{chain}, wet {from} to {to}: the note falls to {level:.2}"
            );
        }
    }
}

/// Every setting of the knob comes to exact zero after the sound, not only
/// the ones whose top filter happens to round the last of it away: the way
/// down from four times the rate is taken to rest with the rest.
#[test]
fn every_amount_ends_at_exact_zero() {
    let x = noise(seconds(1.0), 9);
    let mut tapes: Vec<(String, Tape)> = (1..=10)
        .map(|a| (format!("tape({}%)", a * 10), Tape::new(Settings::new(a as f32 / 10.0, [None; 6]), 7)))
        .collect();
    for top in [6000.0, 20_000.0] {
        let set = Settings::new(0.3, [None, Some(top), None, None, None, None]);
        tapes.push((format!("tape(30%, top={top})"), Tape::new(set, 7)));
    }
    for (name, t) in tapes.iter_mut() {
        for v in &x {
            t.process_stereo(*v * 0.3, *v * -0.2);
        }
        let mut last = 0;
        for i in 0..seconds(2.0) {
            let (l, r) = t.process_stereo(0.0, 0.0);
            let (dl, dr) = t.dry_stereo();
            if l != 0.0 || r != 0.0 || dl != 0.0 || dr != 0.0 {
                last = i;
            }
        }
        assert!(last < seconds(1.5), "{name}: not at exact zero {:.2} s after the sound", last as f32 / SAMPLE_RATE);
    }
}

/// The hiss under a quiet note on a keys track against the note: what is
/// between the note's harmonics from 3 to 8 kHz, where only hiss is, over
/// the note's level. `slept`: after a loud note and 20 s in which the track
/// was asleep; or from a fresh engine.
fn hiss_under_a_quiet_note(slept: bool) -> f64 {
    let src = format!("{SPARSE}{KEYS}").replace("CHAIN", "tape(100%, hiss=-20db)");
    let mut e = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
    e.start();
    let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    let blocks = |s: f32| (s * SAMPLE_RATE / BLOCK_SIZE as f32) as usize;
    if slept {
        e.live_note_on(0, 60, 0.9);
        for _ in 0..blocks(0.5) {
            e.process_block_stereo(&mut l, &mut r);
        }
        e.live_note_off(0, 60);
        for _ in 0..blocks(20.0) {
            e.process_block_stereo(&mut l, &mut r);
        }
        assert_eq!(e.silent_track_count(), 1, "the track did not sleep");
    }
    e.live_note_on(0, 60, 0.05);
    let mut out = Vec::new();
    for _ in 0..blocks(0.6) {
        e.process_block_stereo(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    let out = &out[seconds(0.1)..];
    let note = 261.626f32;
    let between = (12..32).map(|k| amp_at(out, (k as f32 + 0.5) * note).powi(2)).sum::<f64>().sqrt();
    between / rms(out)
}

/// A track that slept wakes with the hiss of the note that woke it, not of
/// what it played before: the level the hiss stands under is let go once
/// the hiss has shut with nothing coming in. (It was held through the sleep,
/// where nothing runs to let it sink: 19 dB too much hiss, as loud as the
/// quiet note itself.)
#[test]
fn a_woken_track_hisses_at_the_level_of_what_wakes_it() {
    let (fresh, woken) = (hiss_under_a_quiet_note(false), hiss_under_a_quiet_note(true));
    assert!(fresh > 1.0e-3, "no hiss under the quiet note: {fresh}");
    let over = db(woken / fresh);
    assert!(over.abs() < 3.0, "after a sleep the hiss is {over:+.1} dB from a fresh machine's");
}

/// Inside an instrument the hiss goes down with the note: a voice ends with
/// its envelope, and the last of what it puts out is far under the note.
/// (With the hiss staying as on a chain it ran at full level through the
/// release and stopped on one sample, 19 dB under the note.)
#[test]
fn in_a_voice_the_hiss_fades_with_the_note() {
    let src = r#"
tempo 120
instrument deck {
  osc saw(110) as a
  a > adsr(0.01, 0.1, 0.8, 0.2) as amp
  amp > tape(100%, hiss=-20db) as t
  t > out
}
pattern rests { . . . . }
track keys { play rests using deck level 0.5 out > master }
"#;
    let mut e = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}"));
    e.start();
    let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    let blocks = |s: f32| (s * SAMPLE_RATE / BLOCK_SIZE as f32) as usize;
    let mut out = Vec::new();
    e.live_note_on(0, 57, 0.9);
    for i in 0..blocks(3.0) {
        if i == blocks(0.5) {
            e.live_note_off(0, 57);
        }
        e.process_block_stereo(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    let note = rms(&out[seconds(0.3)..seconds(0.5)]);
    let end = out.iter().rposition(|v| *v != 0.0).expect("the note sounds");
    assert!(end < seconds(2.5), "the voice does not end");
    let last = db(rms(&out[end - 200..end]) / note);
    // While it is held the hiss is there.
    let sounding = &out[seconds(0.3)..seconds(0.5)];
    let held = (12..22).map(|k| amp_at(sounding, (k as f32 + 0.5) * 220.0).powi(2)).sum::<f64>().sqrt() / note;
    println!("held {held:e}, last {last:.1} dB, ends at {:.3} s", end as f32 / SAMPLE_RATE);
    assert!(held > 1.0e-3, "no hiss under the held note: {held}");
    assert!(last < -45.0, "the voice's last 200 samples are {last:.1} dB under its note");
}

/// Inside an instrument each note finds the transport somewhere else in its
/// turn: two notes are not bent along one curve. (They were: every note
/// started 20 cents flat at `wow=1` and rose.) And the read point starts
/// there, not on its way: nothing is bent further than the wow goes, and
/// the first of the note is not played ten times too fast on the way.
#[test]
fn in_a_voice_each_note_has_its_own_wow() {
    let x = sine(1000.0, 0.5, seconds(0.3));
    let cents = |hit: u32| {
        let mut t = only(0.0, &[(WOW, 1.0)]);
        t.strike(hit);
        let y: Vec<f32> = x.iter().map(|v| t.process(*v)).collect();
        let y = &y[seconds(0.01)..];
        let up: Vec<usize> = (1..y.len()).filter(|&i| y[i - 1] < 0.0 && y[i] >= 0.0).collect();
        let at = |i: usize| i as f64 - y[i] as f64 / (y[i] - y[i - 1]) as f64;
        let turns = (up.len() - 1) as f64;
        let mean = 1200.0 * (turns * SAMPLE_RATE as f64 / (at(up[up.len() - 1]) - at(up[0])) / 1000.0).log2();
        (mean, bend_cents(y))
    };
    let notes: Vec<(f64, f64)> = (1..=6).map(cents).collect();
    let (low, high) = notes.iter().fold((f64::MAX, f64::MIN), |(a, b), n| (a.min(n.0), b.max(n.0)));
    assert!(high - low > 8.0, "six notes are bent alike: from {low:+.1} to {high:+.1} cents");
    for (i, (mean, most)) in notes.iter().enumerate() {
        assert!(mean.abs() < 30.0 && *most < 35.0, "note {i}: {mean:+.1} cents, at the most {most:.1}");
    }
    assert!(cents(3) == cents(3), "a note is not the same note twice");
    // The first of a note, for many notes: some find the read point far
    // from its rest, and none hears its first samples rushed on the way.
    let step = |y: &[f32]| y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    let starts = (1..=400).map(|hit| {
        let mut t = only(0.0, &[(WOW, 1.0)]);
        t.strike(hit);
        let y: Vec<f32> = x[..seconds(0.05)].iter().map(|v| t.process(*v)).collect();
        step(&y[..seconds(0.02)]) / step(&y[seconds(0.03)..])
    });
    let worst = starts.fold(0.0, f32::max);
    println!("worst start {worst:.3}");
    assert!(worst < 1.3, "a note starts with a step {worst:.2} times the sine's own");
}

/// Not a test: the node's numbers, printed. `cargo test --profile ci -p
/// tatum-core --test tape -- --ignored --nocapture`.
#[test]
#[ignore = "prints the node's measurements; asserts nothing"]
fn measure() {
    let knob = |amount: f32| Tape::new(Settings::new(amount, [None; 6]), 7);
    println!("what the knob gives each argument:");
    for a in [0.0f32, 0.3, 0.5, 0.6, 1.0] {
        let v = Settings::new(a, [None; 6]).values;
        println!(
            "  tape({a}): drive {:.2}  top {:.0} Hz  low {:.0} Hz  wow {:.3}  flutter {:.3}  hiss {:.0} dB",
            v[0], v[1], v[2], v[3], v[4], v[5]
        );
    }
    println!("harmonics of a 220 Hz sine (ceiling alone), dB under the sine: level -> gain, 2nd, 3rd, 5th");
    for a in [0.3f32, 0.6, 1.0] {
        for amp in [0.0625f32, 0.125, 0.25, 0.5, 1.0] {
            let (gain, y) = through(&mut only(0.0, &[(DRIVE, Settings::follow(a, 0))]), 220.0, amp);
            let f = amp_at(&y, 220.0);
            let h = |k: f32| db(amp_at(&y, 220.0 * k) / f);
            let thd = db((2..10).map(|k| amp_at(&y, 220.0 * k as f32).powi(2)).sum::<f64>().sqrt() / f);
            println!(
                "  tape({a}) at {:+.0} dBFS: gain {gain:+.2} dB, 2nd {:.1}, 3rd {:.1}, 5th {:.1}, THD {thd:.1} dB = {:.2}%",
                db(amp as f64),
                h(2.0),
                h(3.0),
                h(5.0),
                100.0 * 10f64.powf(thd / 20.0)
            );
        }
    }
    println!("level of a sine through the ceiling alone at tape(60%), dB: 200 Hz, 2 kHz, 8 kHz");
    for amp in [0.05f32, 0.25, 0.5, 1.0] {
        let g = |hz: f32| through(&mut only(0.0, &[(DRIVE, Settings::follow(0.6, 0))]), hz, amp).0;
        println!("  at {:+.0} dBFS: {:+.2}  {:+.2}  {:+.2}", db(amp as f64), g(200.0), g(2000.0), g(8000.0));
    }
    println!("frequency response at -30 dBFS (every part in, hiss out), dB:");
    let freqs = [20.0f32, 30.0, 40.0, 50.0, 60.0, 80.0, 100.0, 200.0, 1000.0, 4000.0, 6000.0, 8000.0, 10000.0, 14000.0];
    println!("  Hz       {}", freqs.iter().map(|f| format!("{f:>7.0}")).collect::<String>());
    for a in [0.0f32, 0.3, 0.6, 1.0] {
        let row: String = freqs
            .iter()
            .map(|&hz| {
                if hz > 0.45 * SAMPLE_RATE {
                    return format!("{:>7}", "-");
                }
                let mut t = Tape::new(Settings::new(a, [None, None, None, Some(0.0), Some(0.0), Some(-100.0)]), 7);
                format!("{:>+7.2}", through(&mut t, hz, 0.03).0)
            })
            .collect();
        println!("  tape({a:<3}){row}");
    }
    println!("wow and flutter, the most a 1 kHz sine is bent each way over 20 s (20 ms readings), cents:");
    for a in [0.3f32, 0.6, 1.0] {
        let bend = |wow: f32, flutter: f32| {
            let mut t = only(0.0, &[(WOW, wow), (FLUTTER, flutter)]);
            let y: Vec<f32> = sine(1000.0, 0.5, seconds(20.0)).iter().map(|v| t.process(*v)).collect();
            bend_cents(&y[seconds(0.2)..])
        };
        let (w, f) = (Settings::follow(a, 3), Settings::follow(a, 4));
        println!(
            "  tape({a}): wow alone {:.2}, flutter alone {:.2}, both {:.2}",
            bend(w, 0.0),
            bend(0.0, f),
            bend(w, f)
        );
    }
    println!(
        "  wow=1 alone {:.1}, flutter=1 alone {:.1}",
        {
            let mut t = only(0.0, &[(WOW, 1.0)]);
            let y: Vec<f32> = sine(1000.0, 0.5, seconds(20.0)).iter().map(|v| t.process(*v)).collect();
            bend_cents(&y[seconds(0.2)..])
        },
        {
            let mut t = only(0.0, &[(FLUTTER, 1.0)]);
            let y: Vec<f32> = sine(1000.0, 0.5, seconds(20.0)).iter().map(|v| t.process(*v)).collect();
            bend_cents(&y[seconds(0.2)..])
        }
    );
    println!(
        "mono sum against a side, a mono sound in (white noise, and noise falling 6 dB an octave from 2 kHz), dB:"
    );
    for (name, wow, flutter) in [
        ("tape(30%)", 0.075, 0.06),
        ("tape(60%)", 0.15, 0.12),
        ("tape(100%)", 0.25, 0.2),
        ("wow=1 flutter=1", 1.0, 1.0),
    ] {
        let mut line = format!("  {name}:");
        for corner in [0.0f32, 2000.0] {
            let mut t = only(0.0, &[(WOW, wow), (FLUTTER, flutter)]);
            let (mut mid, mut side, mut sides) = (Vec::new(), Vec::new(), Vec::new());
            let (mut held, a) =
                (0.0, if corner > 0.0 { 1.0 - (-std::f32::consts::TAU * corner / SAMPLE_RATE).exp() } else { 1.0 });
            for v in noise(seconds(20.0), 11) {
                held += a * (v - held);
                let (l, r) = t.process_stereo(held * 0.3, held * 0.3);
                mid.push(0.5 * (l + r));
                side.push(0.5 * (l - r));
                sides.push(l);
            }
            let from = seconds(0.5);
            line += &format!(
                "  {} sum {:+.3}, sides apart {:.1}",
                if corner > 0.0 { "falling:" } else { "white:" },
                db(rms(&mid[from..]) / rms(&sides[from..])),
                db(rms(&side[from..]) / rms(&sides[from..]))
            );
        }
        println!("{line}");
    }
    println!("cost, ns a stereo sample (a second of noise, best of 20):");
    let x = noise(seconds(1.0), 3);
    let time = |f: &mut dyn FnMut(f32) -> f32| {
        (0..20)
            .map(|_| {
                let t = std::time::Instant::now();
                let mut acc = 0.0f32;
                for v in &x {
                    acc += f(*v * 0.3);
                }
                std::hint::black_box(acc);
                t.elapsed().as_secs_f64() * 1e9 / x.len() as f64
            })
            .fold(f64::MAX, f64::min)
    };
    let mut sat = tatum_core::effects::saturator::Saturator::new(1.0);
    let base = time(&mut |v| sat.process_stereo(v, v).0);
    println!("  saturate(1): {base:.1}");
    for (name, mut t) in [
        ("tape(60%)", knob(0.6)),
        ("tape(60%, hiss=-100db)", Tape::new(Settings::new(0.6, [None, None, None, None, None, Some(-100.0)]), 7)),
        (
            "tape(60%, wow=0, flutter=0)",
            Tape::new(Settings::new(0.6, [None, None, None, Some(0.0), Some(0.0), None]), 7),
        ),
        (
            "tape(60%, wow=0, flutter=0, hiss=-100db)",
            Tape::new(Settings::new(0.6, [None, None, None, Some(0.0), Some(0.0), Some(-100.0)]), 7),
        ),
    ] {
        let ns = time(&mut |v| t.process_stereo(v, v).0);
        println!("  {name}: {ns:.1} ({:.2} times saturate)", ns / base);
    }
    let mut t = knob(0.6);
    let ns = time(&mut |v| {
        let w = t.process_stereo(v, v).0;
        w + t.dry_stereo().0
    });
    println!("  tape(60%, wet=0.5), with its dry side: {ns:.1} ({:.2} times saturate)", ns / base);
}
