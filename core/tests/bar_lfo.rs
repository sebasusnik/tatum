//! `lfo(..., bars=)` inside an instrument: a cycle so many bars of the song
//! long, read off where the song is and not counted from the note, so the
//! timbre comes round every `bars` bars whatever notes play. And `vel()`:
//! the note's velocity as a control signal.
//!
//! The lfo is put on the pitch of a sine, which can be read off the zero
//! crossings to a thousandth whatever the level, the fades and the limiter
//! do. Times are in seconds and bars, so this holds at every rate the
//! engine is built for.

use tatum_core::song_engine::SongEngine;
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

/// Eighth notes of a sine at the note's pitch, moved by `control` (wired
/// to the oscillator's `pitch` port, in octaves).
fn song(control: &str, rest: &str) -> String {
    format!(
        "tempo 120\n\
         instrument i {{\n  osc sine as src\n  {control} as l\n  l > src.pitch\n  \
         src > adsr(0.002, 0.05, 1, 0.01) as amp\n  amp > out\n}}\n\
         pattern p {{ C5 - C5 - C5 - C5 - C5 - C5 - C5 - C5 - }}\n{rest}"
    )
}

const TRACK: &str = "track t { play p using i level 0.3 velocity 1 out > master }\n";

/// A song in blocks of `chunk` samples; `before` is called with the engine
/// and the samples played so far ahead of every block.
fn play(src: &str, seconds: f32, chunk: usize, mut before: impl FnMut(&mut SongEngine, usize)) -> Vec<f32> {
    let mut e = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}"));
    let total = (seconds * SAMPLE_RATE) as usize;
    e.start();
    let mut out = Vec::with_capacity(total);
    while out.len() < total {
        before(&mut e, out.len());
        let c = chunk.min(total - out.len());
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        e.process_block_stereo(&mut l[..c], &mut r[..c]);
        out.extend_from_slice(&l[..c]);
    }
    out
}

fn straight(src: &str, seconds: f32) -> Vec<f32> {
    play(src, seconds, BLOCK_SIZE, |_, _| {})
}

/// Octaves over C5 that the 30 ms round `seconds` play at, from the upward
/// zero crossings, each placed between its two samples.
fn octaves_at(buf: &[f32], seconds: f32) -> f32 {
    let at = (seconds * SAMPLE_RATE) as usize;
    let half = (0.015 * SAMPLE_RATE) as usize;
    let w = &buf[at - half..at + half];
    let ups: Vec<f32> = (1..w.len())
        .filter(|&i| w[i - 1] < 0.0 && w[i] >= 0.0)
        .map(|i| (i - 1) as f32 + w[i - 1] / (w[i - 1] - w[i]))
        .collect();
    assert!(ups.len() >= 2, "no full cycle round {seconds} s");
    let hz = (ups.len() - 1) as f32 * SAMPLE_RATE / (ups[ups.len() - 1] - ups[0]);
    (hz / 523.251).log2()
}

/// Where a sine of `depth` whose cycle is `len` bars is, `bars` into the
/// song, with `phase` of a cycle gone by on the first bar line.
fn cycle(depth: f32, bars: f64, len: f64, phase: f64) -> f32 {
    depth * (std::f64::consts::TAU * (bars / len + phase)).sin() as f32
}

/// Every eighth note of `seconds` of a render, 60 ms in (the middle of its
/// sustain): the moment in seconds, and the octaves it plays at.
fn notes(buf: &[f32], from: f32, eighth: f32, count: usize) -> Vec<(f32, f32)> {
    (0..count).map(|n| from + n as f32 * eighth + 0.06).map(|t| (t, octaves_at(buf, t))).collect()
}

#[test]
fn every_note_reads_the_cycle_off_where_the_song_is() {
    // Two bars a cycle at 120 BPM: four seconds, sixteen eighth notes.
    let buf = straight(&song("lfo(1, 0.5, bars=2)", TRACK), 8.0);
    let mut span = (0.0f32, 0.0f32);
    for (t, got) in notes(&buf, 0.0, 0.25, 31) {
        let want = cycle(0.5, t as f64 / 2.0, 2.0, 0.0);
        assert!((got - want).abs() < 0.006, "{t} s: {got} octaves, the cycle is at {want}");
        span = (span.0.min(got), span.1.max(got));
    }
    assert!(span.0 < -0.45 && span.1 > 0.45, "the sweep goes {span:?}");
    // The second cycle is the first again: the timbre repeats every two bars.
    for (t, got) in notes(&buf, 0.0, 0.25, 15) {
        assert!((got - octaves_at(&buf, t + 4.0)).abs() < 0.004, "{t} s and two bars on differ");
    }
}

#[test]
fn a_free_lfo_starts_again_with_each_note() {
    // What there was: the same rate (a cycle in four seconds), and every
    // short note plays the same first 60 ms of it.
    let buf = straight(&song("lfo(0.25, 0.5)", TRACK), 4.0);
    let heard = notes(&buf, 0.0, 0.25, 15);
    for (t, got) in &heard {
        assert!((got - heard[0].1).abs() < 0.002, "{t} s: {got} against {}", heard[0].1);
    }
}

#[test]
fn phase_is_where_a_bar_line_falls_in_the_cycle() {
    for (phase, written) in [(0.25, "25%"), (0.5, "0.5"), (0.75, "75%")] {
        let buf = straight(&song(&format!("lfo(1, 0.5, bars=1, phase={written})"), TRACK), 4.0);
        for (t, got) in notes(&buf, 0.0, 0.25, 15) {
            let want = cycle(0.5, t as f64 / 2.0, 1.0, phase);
            assert!((got - want).abs() < 0.012, "phase={written}, {t} s: {got} octaves, not {want}");
        }
    }
}

/// A song in `beats`/4 at 120 BPM, a bar of `beats / 2` seconds, with the
/// bar lfo `len` bars to the cycle, over `bars` bars: every eighth note's
/// pitch against where the cycle is on the song's own bar lines.
fn cycle_in_meter(beats: usize, len: u32, bars: usize) {
    let src = format!("meter {beats}/4\n{}", song(&format!("lfo(1, 0.5, bars={len})"), TRACK));
    let bar = beats as f64 / 2.0;
    let buf = straight(&src, (bars as f64 * bar) as f32);
    let mut span = (0.0f32, 0.0f32);
    for (t, got) in notes(&buf, 0.0, 0.25, bars * beats * 2 - 2) {
        let want = cycle(0.5, t as f64 / bar, len as f64, 0.0);
        assert!((got - want).abs() < 0.008, "{beats}/4, bars={len}, {t} s: {got} octaves, the cycle is at {want}");
        span = (span.0.min(got), span.1.max(got));
    }
    assert!(span.0 < -0.45 && span.1 > 0.45, "the sweep goes {span:?}");
}

#[test]
fn a_bar_is_the_songs_bar_in_three_four() {
    cycle_in_meter(3, 1, 16);
    cycle_in_meter(3, 2, 16);
}

#[test]
fn a_bar_is_the_songs_bar_in_five_four() {
    cycle_in_meter(5, 1, 16);
    cycle_in_meter(5, 2, 16);
}

#[test]
fn a_bar_lfo_in_three_four_is_on_the_bar_line_from_a_later_bar_and_after_a_tempo_change() {
    let src = format!("meter 3/4\n{}", song("lfo(1, 0.5, bars=1)", TRACK));
    let mut e = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
    e.start_from_bar(5);
    let mut buf = Vec::new();
    while buf.len() < (3.0 * SAMPLE_RATE) as usize {
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        e.process_block_stereo(&mut l, &mut r);
        buf.extend_from_slice(&l);
    }
    for (t, got) in notes(&buf, 0.0, 0.25, 10) {
        let want = cycle(0.5, 5.0 + t as f64 / 1.5, 1.0, 0.0);
        assert!((got - want).abs() < 0.008, "{t} s after bar 5: {got} octaves, the cycle is at {want}");
    }
}

/// Scene `a` at 120 BPM for two bars (four seconds), `b` at 90 (a bar is
/// 2.667 s) for three, `a` again; the track sits `b` out when `away`.
fn scenes(away: bool) -> String {
    let b = if away { "" } else { "track t { play p using i level 0.3 velocity 1 }" };
    song(
        "lfo(1, 0.5, bars=2)",
        &format!(
            "pattern q {{ C2 - - - }}\ninstrument j {{\n  osc sine as s\n  s > adsr(0.01, 0.1, 0, 0.1) as amp\n  amp > out\n}}\n\
             track t {{ play p using i level 0.3 velocity 1 }}\ntrack u {{ play q using j level 0.0 }}\n\
             scene a {{ tempo 120 track t {{ play p using i level 0.3 velocity 1 }} track u {{ play q using j }} }}\n\
             scene b {{ tempo 90 {b} track u {{ play q using j }} }}\n\
             arrange {{ a x2 b x3 a x2 }}\n"
        ),
    )
}

/// Bars gone by at `seconds` of `scenes`.
fn bars_of_scenes(seconds: f64) -> f64 {
    match seconds {
        s if s < 4.0 => s / 2.0,
        s if s < 12.0 => 2.0 + (s - 4.0) * 90.0 / 240.0,
        s => 5.0 + (s - 12.0) / 2.0,
    }
}

#[test]
fn the_cycle_turns_with_a_scenes_tempo_and_stays_on_the_bars() {
    let buf = straight(&scenes(false), 16.0);
    // Eighth notes at 120 BPM are 0.25 s apart, at 90 BPM a third of a second.
    let heard = [notes(&buf, 0.0, 0.25, 16), notes(&buf, 4.0, 1.0 / 3.0, 24), notes(&buf, 12.0, 0.25, 15)].concat();
    for (t, got) in heard {
        let want = cycle(0.5, bars_of_scenes(t as f64), 2.0, 0.0);
        assert!((got - want).abs() < 0.008, "{t} s: {got} octaves, the cycle is at {want}");
    }
}

#[test]
fn a_track_that_sat_out_a_scene_comes_back_in_step() {
    let (always, away) = (straight(&scenes(false), 16.0), straight(&scenes(true), 16.0));
    assert!(away[(4.5 * SAMPLE_RATE) as usize..(11.9 * SAMPLE_RATE) as usize].iter().all(|v| *v == 0.0));
    for (t, got) in notes(&away, 12.0, 0.25, 15) {
        let want = cycle(0.5, bars_of_scenes(t as f64), 2.0, 0.0);
        assert!((got - want).abs() < 0.008, "{t} s: {got} octaves, the cycle is at {want}");
        assert!((got - octaves_at(&always, t)).abs() < 0.002, "{t} s: not where the track that stayed is");
    }
}

#[test]
fn the_same_samples_at_any_block_size_through_a_change_of_tempo() {
    let whole = straight(&scenes(false), 14.0);
    for chunk in [100, 64, 37] {
        let cut = play(&scenes(false), 14.0, chunk, |_, _| {});
        if let Some(i) = whole.iter().zip(&cut).position(|(a, b)| a.to_bits() != b.to_bits()) {
            panic!(
                "blocks of {chunk} differ from blocks of {BLOCK_SIZE} at sample {i}: {} against {}",
                cut[i], whole[i]
            );
        }
    }
    // And the same on every render.
    assert!(whole == straight(&scenes(false), 14.0));
}

#[test]
fn a_tempo_set_live_turns_the_cycle_from_where_it_is() {
    // 120 BPM for 3 s (a bar and a half), then 150 by hand: the bars go on
    // from there at the new tempo, no jump back to where 150 BPM from the
    // top would be.
    let src = song("lfo(1, 0.5, bars=2)", TRACK);
    let at = (3.0 * SAMPLE_RATE) as usize / BLOCK_SIZE * BLOCK_SIZE;
    let buf = play(&src, 8.0, BLOCK_SIZE, |e, played| {
        if played == at {
            e.set_tempo(150.0);
        }
    });
    let turn = at as f64 / SAMPLE_RATE as f64;
    let bars = |s: f64| if s < turn { s / 2.0 } else { turn / 2.0 + (s - turn) * 150.0 / 240.0 };
    // Just before and just after the change the pitch is where it was.
    let around = (octaves_at(&buf, turn as f32 - 0.19), octaves_at(&buf, turn as f32 + 0.06));
    assert!((around.0 - around.1).abs() < 0.2, "the cycle jumped at the change: {around:?}");
    // Eighth notes at 150 BPM are 0.2 s apart, from the step the change fell in.
    for n in 0..20 {
        let t = turn as f32 + 0.3 + n as f32 * 0.2;
        let (got, want) = (octaves_at(&buf, t), cycle(0.5, bars(t as f64), 2.0, 0.0));
        assert!((got - want).abs() < 0.01, "{t} s: {got} octaves, the cycle is at {want}");
    }
}

#[test]
fn started_at_a_bar_the_cycle_is_where_the_song_is() {
    let src = song("lfo(1, 0.5, bars=4)", TRACK);
    let mut e = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
    e.start_from_bar(3);
    let mut buf = Vec::new();
    while buf.len() < (2.0 * SAMPLE_RATE) as usize {
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        e.process_block_stereo(&mut l, &mut r);
        buf.extend_from_slice(&l);
    }
    for (t, got) in notes(&buf, 0.0, 0.25, 7) {
        let want = cycle(0.5, 3.0 + t as f64 / 2.0, 4.0, 0.0);
        assert!((got - want).abs() < 0.006, "{t} s after bar 3: {got} octaves, the cycle is at {want}");
    }
}

#[test]
fn vel_is_the_notes_velocity() {
    let src = song("vel(1)", TRACK).replace(
        "C5 - C5 - C5 - C5 - C5 - C5 - C5 - C5 -",
        "C5:1.0 - C5:0.5 - C5:0.25 - C5:0.75 - C5:1.0 - C5:0.1 - C5:0.6 - C5:0.9 -",
    );
    let buf = straight(&src, 2.0);
    for (n, velocity) in [1.0, 0.5, 0.25, 0.75, 1.0, 0.1, 0.6, 0.9].into_iter().enumerate() {
        let got = octaves_at(&buf, n as f32 * 0.25 + 0.06);
        assert!((got - velocity).abs() < 0.004, "note {n} at velocity {velocity}: {got} octaves up");
    }
    // Its depth scales it: half an octave at full velocity.
    let half = straight(&src.replace("vel(1)", "vel(0.5)"), 0.5);
    assert!((octaves_at(&half, 0.06) - 0.5).abs() < 0.004);
}

fn error(control: &str, wire: &str) -> String {
    let src = song(control, TRACK).replace("l > src.pitch", wire);
    match SongEngine::from_source(&src) {
        Ok(_) => panic!("compiled: {control} / {wire}"),
        Err(e) => e,
    }
}

#[test]
fn what_cannot_be_is_an_error_that_says_so() {
    assert!(error("lfo(1, 0.5, phase=25%)", "l > src.pitch").contains("`phase=` is where a bar line falls"));
    assert!(error("lfo(1, 0.5, bars=65)", "l > src.pitch").contains("bars"));
    assert!(error("lfo(1, 0.5, bars=2, phase=1.5)", "l > src.pitch").contains("phase"));
    let e = error("lfo(1, 0.5, bars=2)", "l > src.pitch\n  lfo(0.1, 1) as m\n  m > l.rate");
    assert!(e.contains("keeps the song's time"), "{e}");
    assert!(error("vel(9)", "l > src.pitch").contains("depth"));
    // A node may still be named `vel`: only `vel()` is the node.
    let named = song("lfo(2, 0.1)", TRACK).replace(" as l\n", " as vel\n").replace("l > src.pitch", "vel > src.pitch");
    SongEngine::from_source(&named).unwrap_or_else(|e| panic!("{e}"));
}
