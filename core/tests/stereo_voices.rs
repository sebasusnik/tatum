//! Width born in the voice.
//!
//! An instrument graph was mono: a chord had no side signal at all, and
//! every bit of width a part had was added after it. `spread` puts the notes
//! held together across the field, a `pan` node or `pan=` on a source puts
//! one sound somewhere, and a control source into a `pan` node moves it.
//! These tests hold what `core/src/stereo.rs` promises: without any of them
//! an instrument is the mono one it was; with them its mono sum is still
//! that instrument, nothing low leaves the middle, and the two channels
//! never pull against each other.

use tatum_core::dsl;
use tatum_core::graph::voice::Instrument;
use tatum_core::graph::GraphTemplate;
use tatum_core::modules::fm::{FmModule, FmParam};
use tatum_core::modules::keys::{KeysModule, KeysParam};
use tatum_core::song_engine::SongEngine;
use tatum_core::stereo::{PLACES, SIDE_FLOOR_HZ};
use tatum_core::{Module, BLOCK_SIZE, SAMPLE_RATE};

fn graph(body: &str) -> GraphTemplate {
    let src = format!(
        "tempo 120\ninstrument i {{\n{body}\n}}\npattern p {{ C3 }}\ntrack t {{ play p using i out > master }}\n"
    );
    let ast = dsl::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let song = dsl::compiler::compile(&ast).unwrap_or_else(|e| panic!("{e:?}"));
    song.instruments[0].as_graph().expect("a graph").clone()
}

fn secs(s: f32) -> usize {
    (s * SAMPLE_RATE) as usize
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn mono(inst: &mut Instrument, samples: usize, block_len: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(samples);
    let mut block = [0.0f32; BLOCK_SIZE];
    while out.len() < samples {
        let n = (samples - out.len()).min(block_len);
        inst.process_block(&mut block[..n]);
        out.extend_from_slice(&block[..n]);
    }
    out
}

fn stereo(inst: &mut Instrument, samples: usize, block_len: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (Vec::with_capacity(samples), Vec::with_capacity(samples));
    let (mut bl, mut br) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    while l.len() < samples {
        let n = (samples - l.len()).min(block_len);
        inst.process_block_stereo(&mut bl[..n], &mut br[..n]);
        l.extend_from_slice(&bl[..n]);
        r.extend_from_slice(&br[..n]);
    }
    (l, r)
}

fn mid(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect()
}

fn side(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (b - a)).collect()
}

fn correlation(l: &[f32], r: &[f32]) -> f32 {
    let (mut lr, mut ll, mut rr) = (0.0f64, 0.0f64, 0.0f64);
    for (a, b) in l.iter().zip(r) {
        lr += *a as f64 * *b as f64;
        ll += *a as f64 * *a as f64;
        rr += *b as f64 * *b as f64;
    }
    (lr / (ll * rr).sqrt().max(1e-30)) as f32
}

/// How much of `x` is a sine at `hz`.
fn tone(x: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let w = std::f64::consts::TAU * hz as f64 * i as f64 / SAMPLE_RATE as f64;
        let h = 1.0 - (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
        re += v as f64 * h * w.cos();
        im += v as f64 * h * w.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / x.len() as f64) as f32
}

fn hz(note: u8) -> f32 {
    440.0 * 2f32.powf((note as f32 - 69.0) / 12.0)
}

const SAW: &str = "osc saw(110) as a\na > lowpass(2500hz, 0.2) as f\nf > adsr(0.01, 0.2, 0.9, 0.3) as amp\namp > out";
/// A minor ninth from A3: nothing under 220 Hz, so all of it is over the floor.
const CHORD: [u8; 5] = [57, 60, 64, 67, 71];

fn struck(template: &GraphTemplate, notes: &[u8]) -> Instrument {
    let mut inst = Instrument::new(template.clone());
    for &n in notes {
        inst.note_on(n, 0.9);
    }
    inst
}

#[test]
fn without_spread_or_pan_an_instrument_is_mono_and_what_it_was() {
    let plain = graph(SAW);
    assert!(!plain.stereo && plain.stereo_mask == 0);
    let was = mono(&mut struck(&plain, &CHORD), secs(1.0), BLOCK_SIZE);
    for zero in ["spread 0", "spread 0%"] {
        let t = graph(&format!("{zero}\n{SAW}"));
        assert!(!t.stereo, "`{zero}` made the instrument stereo");
        assert_eq!(mono(&mut struck(&t, &CHORD), secs(1.0), BLOCK_SIZE), was);
    }
    // An effect that is stereo by nature does not make it stereo by itself:
    // inside a mono instrument it is the mono node it always was.
    let chorus = graph(&SAW.replace("amp > out", "amp > chorus(0.5) as c\nc > out"));
    assert!(!chorus.stereo && chorus.stereo_mask == 0);
}

#[test]
fn the_mono_sum_of_any_spread_is_the_instrument_without_it() {
    let was = mono(&mut struck(&graph(SAW), &CHORD), secs(2.0), BLOCK_SIZE);
    for spread in [5, 30, 60, 100] {
        let t = graph(&format!("spread {spread}%\n{SAW}"));
        assert!(t.stereo);
        let (l, r) = stereo(&mut struck(&t, &CHORD), secs(2.0), BLOCK_SIZE);
        let sum = mid(&l, &r);
        // Within 0.5 dB is the least of it: it is the same signal.
        assert!((db(rms(&sum)) - db(rms(&was))).abs() < 0.01, "spread {spread}%: the mono sum's level moved");
        let off: Vec<f32> = sum.iter().zip(&was).map(|(a, b)| a - b).collect();
        assert!(
            db(rms(&off)) - db(rms(&was)) < -120.0,
            "spread {spread}%: the mono sum is {:.1} dB from the instrument without it",
            db(rms(&off)) - db(rms(&was))
        );
        // And so no partial of the chord is notched: each is where it was.
        for &n in &CHORD {
            for k in [1.0, 2.0, 3.0] {
                let (a, b) = (tone(&sum[secs(0.5)..], k * hz(n)), tone(&was[secs(0.5)..], k * hz(n)));
                assert!((db(a) - db(b)).abs() < 0.01, "spread {spread}%: {} Hz moved in the mono sum", k * hz(n));
            }
        }
    }
}

#[test]
fn a_chord_is_as_wide_as_it_has_notes_and_never_out_of_phase() {
    let width = |spread: u32, notes: &[u8]| {
        let t = graph(&format!("spread {spread}%\n{SAW}"));
        let (l, r) = stereo(&mut struck(&t, notes), secs(2.0), BLOCK_SIZE);
        let (l, r) = (&l[secs(0.5)..], &r[secs(0.5)..]);
        // In every tenth of a second, not only over the whole.
        let worst = l.chunks(secs(0.1)).zip(r.chunks(secs(0.1))).map(|(a, b)| correlation(a, b)).fold(1.0, f32::min);
        (db(rms(&side(l, r))) - db(rms(&mid(l, r))), correlation(l, r), worst)
    };
    // One note sits in the middle: no side at all.
    let (one, corr, _) = width(100, &[57]);
    assert!(one < -100.0 && corr > 0.9999, "a single note has a side: {one:.1} dB");
    let mut last = -200.0;
    for (n, about) in [(2usize, -11.0f32), (3, -9.7), (5, -5.9)] {
        let (w, corr, worst) = width(100, &CHORD[..n]);
        eprintln!(
            "{n} notes at 100%: side {w:.1} dB under mid, correlation {corr:.3}, worst tenth of a second {worst:.3}"
        );
        // Uncorrelated notes of about one level at PLACES: the side is the
        // root mean square of where they sit.
        assert!((w - about).abs() < 2.5, "{n} notes: side {w:.1} dB under the mid, about {about} expected");
        assert!(w > last, "{n} notes are no wider than {}", n - 1);
        assert!(worst > 0.0, "{n} notes: the channels pull apart ({worst:.3})");
        last = w;
    }
    // Half the spread, half the side.
    let (half, _, worst) = width(50, &CHORD);
    let (full, _, _) = width(100, &CHORD);
    assert!((full - half - 6.02).abs() < 0.3, "50% is {:.2} dB under 100%", full - half);
    assert!(worst > 0.0);
}

#[test]
fn notes_take_the_places_in_order_and_keep_them() {
    let t = graph(&format!("spread 100%\n{SAW}"));
    let mut inst = Instrument::new(t);
    // The second note held goes left, the third right.
    // High enough that the floor under the side no longer turns its phase.
    for n in [81u8, 88, 95] {
        inst.note_on(n, 0.9);
    }
    let (l, r) = stereo(&mut inst, secs(1.0), BLOCK_SIZE);
    let lean = |l: &[f32], r: &[f32], n: u8| {
        let (a, b) = (tone(&l[secs(0.4)..], hz(n)), tone(&r[secs(0.4)..], hz(n)));
        (b - a) / (b + a)
    };
    for (i, n) in [81u8, 88, 95].into_iter().enumerate() {
        let at = lean(&l, &r, n);
        assert!((at - PLACES[i]).abs() < 0.03, "note {i} sits at {at:.2}, not {}", PLACES[i]);
    }
    // The first is let go and another struck: it takes the place left free,
    // and the two still held stay where they are.
    inst.note_off(81);
    stereo(&mut inst, secs(0.6), BLOCK_SIZE);
    inst.note_on(84, 0.9);
    let (l, r) = stereo(&mut inst, secs(1.0), BLOCK_SIZE);
    assert!(lean(&l, &r, 84).abs() < 0.03, "the new note is at {:.2}", lean(&l, &r, 84));
    assert!((lean(&l, &r, 88) - PLACES[1]).abs() < 0.03 && (lean(&l, &r, 95) - PLACES[2]).abs() < 0.03);
}

#[test]
fn nothing_low_leaves_the_middle() {
    // A sine put all the way right, at three pitches.
    let panned = "osc sine(110) as a\na > adsr(0.01, 0.2, 1.0, 0.3) as amp\namp > pan(1) as p\np > out";
    let t = graph(panned);
    assert!(t.stereo);
    let lean = |note: u8| {
        let (l, r) = stereo(&mut struck(&t, &[note]), secs(2.0), BLOCK_SIZE);
        let (l, r) = (&l[secs(1.0)..], &r[secs(1.0)..]);
        (db(rms(&side(l, r))) - db(rms(&mid(l, r))), db(rms(r)) - db(rms(l)), correlation(l, r))
    };
    // A1, 55 Hz: an octave and more under the floor.
    let (low, tilt, corr) = lean(33);
    eprintln!(
        "55 Hz all the way right: side {low:.1} dB under mid, right {tilt:.1} dB over left, correlation {corr:.3}"
    );
    assert!(low < -12.0, "a 55 Hz note panned hard keeps {low:.1} dB of side");
    assert!(tilt.abs() < 3.5, "a 55 Hz note panned hard is {tilt:.1} dB louder on one side");
    assert!(corr > 0.9);
    // Higher up it is where it was put. The floor turns the side's phase
    // against the middle near itself, so the other speaker is not silent:
    // 14 dB down at A4, 26 at A6.
    let (high, tilt, corr) = lean(69);
    eprintln!("440 Hz all the way right: side {high:.2} dB under mid, right {tilt:.1} dB over left");
    assert!(high > -0.1 && tilt > 12.0, "a 440 Hz note panned hard: side {high:.2} dB, tilt {tilt:.1} dB");
    assert!(corr >= -1e-3, "its channels pull apart: {corr}");
    let (_, tilt, corr) = lean(93);
    eprintln!("1760 Hz all the way right: right {tilt:.1} dB over left");
    assert!(tilt > 24.0 && corr >= -1e-3, "a 1760 Hz note panned hard: tilt {tilt:.1} dB");
    // And the floor is where the docs say.
    let at = (SIDE_FLOOR_HZ * 2.0, SIDE_FLOOR_HZ / 2.0);
    assert!(at.0 < hz(69) && at.1 > hz(33));
}

#[test]
fn a_rand_into_a_pan_puts_each_note_somewhere_of_its_own() {
    let body = "osc sine(110) as a\na > adsr(0.005, 0.1, 1.0, 0.05) as amp\namp > pan() as place\nrand(0.9) > place.pan\nplace > out";
    let t = graph(body);
    assert!(t.stereo && t.runs_stereo());
    let play = |block: usize| {
        let mut inst = Instrument::new(t.clone());
        let mut places = Vec::new();
        let (mut all_l, mut all_r) = (Vec::new(), Vec::new());
        for _ in 0..8 {
            inst.note_on(69, 0.9);
            let (l, r) = stereo(&mut inst, secs(0.3), block);
            inst.note_off(69);
            let (tl, tr) = stereo(&mut inst, secs(0.2), block);
            let (a, b) = (rms(&l[secs(0.1)..]), rms(&r[secs(0.1)..]));
            places.push((b - a) / (b + a));
            all_l.extend(l);
            all_l.extend(tl);
            all_r.extend(r);
            all_r.extend(tr);
        }
        (places, all_l, all_r)
    };
    let (places, l, r) = play(BLOCK_SIZE);
    eprintln!("eight notes through a rand into a pan: {places:.4?}");
    assert!(places.iter().all(|p| p.abs() <= 0.91), "{places:.2?}");
    let (lo, hi) = (places.iter().cloned().fold(1.0, f32::min), places.iter().cloned().fold(-1.0, f32::max));
    assert!(lo < -0.2 && hi > 0.2, "the notes are all on one side: {places:.2?}");
    for (i, a) in places.iter().enumerate() {
        for b in &places[..i] {
            assert!((a - b).abs() > 1e-5, "two notes share a place: {places:.5?}");
        }
    }
    // The same places every time, and whatever the block length.
    assert!(play(BLOCK_SIZE).1 == l);
    for block in [1, 7, 50] {
        let (_, l2, r2) = play(block);
        assert!(l2 == l && r2 == r, "blocks of {block} play other samples");
    }
}

/// The pad's case: detuned saws, the partners left and right of the one in tune.
const CLUSTER: &str = "osc saw(110) as a\nosc saw(110, pitch=0.09, pan=-0.7) as b\nosc saw(110, pitch=-0.09, pan=0.7) as c\na > mix\nb > mix\nc > mix\nmix > gain(0.3) as trim\ntrim > svf(900hz, 0.3) as filt\nfilt > adsr(0.05, 0.3, 0.9, 0.5) as amp\namp > out";

#[test]
fn detuned_partners_sit_left_and_right_and_the_middle_is_the_mono_sound() {
    let t = graph(CLUSTER);
    assert!(t.stereo && t.runs_stereo());
    // The oscillators run once each; the mix, the gain, the filter, the
    // envelope's VCA and the output run both channels.
    assert_eq!(t.stereo_mask.count_ones(), 5, "{:b}", t.stereo_mask);
    let (l, r) = stereo(&mut struck(&t, &[57, 64]), secs(3.0), BLOCK_SIZE);
    let (l, r) = (&l[secs(0.5)..], &r[secs(0.5)..]);
    let w = db(rms(&side(l, r))) - db(rms(&mid(l, r)));
    eprintln!("three saws, the detuned pair at 70%: side {w:.1} dB under mid, correlation {:.3}", correlation(l, r));
    assert!(w > -9.0 && w < -3.0, "side {w:.1} dB under the mid");
    assert!(correlation(l, r) > 0.0);
    // Its middle is what the same graph plays with every saw in the middle:
    // the filter is linear, so the sum of the two channels through it is the
    // sum through it.
    let centred = graph(&CLUSTER.replace(", pan=-0.7", "").replace(", pan=0.7", ""));
    assert!(!centred.stereo);
    let was = mono(&mut struck(&centred, &[57, 64]), secs(3.0), BLOCK_SIZE);
    let sum = mid(l, r);
    let off: Vec<f32> = sum.iter().zip(&was[secs(0.5)..]).map(|(a, b)| a - b).collect();
    assert!(
        db(rms(&off)) - db(rms(&sum)) < -80.0,
        "the middle is {:.1} dB from the mono sound",
        db(rms(&off)) - db(rms(&sum))
    );
}

#[test]
fn a_stereo_effect_inside_a_stereo_instrument_keeps_both_channels() {
    // One note, in the middle: all the width there is comes from the chorus.
    let body = "spread 1%\nosc saw(110) as a\na > adsr(0.01, 0.2, 0.9, 0.3) as amp\namp > chorus(0.5) as c\nc > out";
    let t = graph(body);
    assert!(t.runs_stereo() && t.stereo_mask.count_ones() == 2, "the chorus and the output: {:b}", t.stereo_mask);
    let (l, r) = stereo(&mut struck(&t, &[57]), secs(2.0), BLOCK_SIZE);
    let w = db(rms(&side(&l, &r))) - db(rms(&mid(&l, &r)));
    assert!(w > -30.0, "a chorus in a stereo instrument is {w:.1} dB of side: mono");
    // An autopan moves it, where in a mono instrument it passes the sound.
    let body =
        "spread 1%\nosc sine(110) as a\na > adsr(0.01, 0.2, 1.0, 0.3) as amp\namp > autopan(1, hz=2) as ap\nap > out";
    let (l, r) = stereo(&mut struck(&graph(body), &[69]), secs(1.0), BLOCK_SIZE);
    let n = secs(0.125);
    let lean: Vec<f32> = l.chunks(n).zip(r.chunks(n)).map(|(a, b)| db(rms(b)) - db(rms(a))).collect();
    let (lo, hi) = (lean.iter().cloned().fold(100.0, f32::min), lean.iter().cloned().fold(-100.0, f32::max));
    assert!(hi > 6.0 && lo < -6.0, "the autopan does not move it: {lean:.1?}");
}

#[test]
fn the_same_every_time_and_whatever_the_block_length() {
    let t = graph(&format!("spread 70%\nanalog 30%\n{CLUSTER}"));
    let play = |block: usize| {
        let mut inst = struck(&t, &CHORD[..3]);
        let (mut l, mut r) = stereo(&mut inst, secs(0.8), block);
        inst.note_off(CHORD[1]);
        inst.note_on(72, 0.8);
        let (l2, r2) = stereo(&mut inst, secs(0.8), block);
        l.extend(l2);
        r.extend(r2);
        (l, r)
    };
    let (l, r) = play(BLOCK_SIZE);
    assert!(rms(&l) > 0.01 && l != r);
    assert!(play(BLOCK_SIZE) == (l.clone(), r.clone()), "two runs differ");
    for block in [1, 7, 64, 100] {
        assert!(play(block) == (l.clone(), r.clone()), "blocks of {block} play other samples");
    }
}

#[test]
fn a_stolen_voice_fades_on_both_sides() {
    let t = graph(&format!("spread 100%\n{}", SAW.replace("0.3) as amp", "2.0) as amp")));
    let mut inst = Instrument::new(t);
    for n in 0..8u8 {
        inst.note_on(45 + 3 * n, 0.9);
    }
    stereo(&mut inst, secs(0.5), BLOCK_SIZE);
    inst.note_on(80, 0.9);
    let (l, r) = stereo(&mut inst, secs(0.05), BLOCK_SIZE);
    let step = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    // A saw's own edge is the largest step there is; a voice cut dead on one
    // side would be a step of its whole level on top.
    let (mut calm_l, mut calm_r) = stereo(&mut inst, secs(0.2), BLOCK_SIZE);
    calm_l.drain(..secs(0.1));
    calm_r.drain(..secs(0.1));
    assert!(step(&l) < 2.0 * step(&calm_l) && step(&r) < 2.0 * step(&calm_r), "the steal steps a channel");
}

#[test]
fn the_settings_say_what_they_take() {
    let bad = |line: &str, node: &str| {
        let src = format!("tempo 120\ninstrument i {{\n{line}\nosc sine(110{node}) as a\na > out\n}}\npattern p {{ C3 }}\ntrack t {{ play p using i pan 0.3 out > master }}\n");
        match dsl::parse(&src) {
            Err(e) => format!("{e:?}"),
            Ok(ast) => dsl::compiler::compile(&ast).err().map(|e| format!("{e:?}")).unwrap_or_default(),
        }
    };
    assert_eq!(bad("spread 40%", ""), "", "a track's own `pan` still reads");
    assert!(bad("spread 140%", "").contains("outside 0%..100%"), "{}", bad("spread 140%", ""));
    assert!(bad("", ", pan=1.5").contains("out of range"), "{}", bad("", ", pan=1.5"));
    assert_eq!(graph("spread 40%\nosc sine(110) as a\na > out").spread, 0.4);
    // A node may still be called `spread`.
    let t = graph("osc sine(110) as a\na > gain(1) as spread\nspread > out");
    assert!(!t.stereo);
    // The port is the `pan` node's alone.
    let src = "tempo 120\ninstrument i {\nosc sine(110) as a\nlfo(1, 0.5) > a.pan\na > out\n}\npattern p { C3 }\ntrack t { play p using i }\n";
    let err = format!("{:?}", dsl::compiler::compile(&dsl::parse(src).unwrap()).err());
    assert!(err.contains("no `pan` port"), "{err}");
}

// ── The modules ──

fn play_module<M: Module>(
    m: &mut M,
    notes: &[u8],
    render: impl Fn(&mut M, &mut [f32], &mut [f32]),
) -> (Vec<f32>, Vec<f32>) {
    for &n in notes {
        m.note_on(n, 0.8);
    }
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let (mut bl, mut br) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    for _ in 0..secs(2.0) / BLOCK_SIZE {
        render(m, &mut bl, &mut br);
        l.extend_from_slice(&bl);
        r.extend_from_slice(&br);
    }
    (l, r)
}

#[test]
fn keys_spread_a_chord_and_its_mono_sum_is_the_chord() {
    let keys = |spread: Option<f32>, chorus: f32| {
        let mut m = KeysModule::new();
        m.set_param(KeysParam::ChorusMix, chorus);
        m.set_param(KeysParam::Attack, 0.2);
        if let Some(s) = spread {
            m.set_param(KeysParam::Spread, s);
        }
        play_module(&mut m, &CHORD, |m, l, r| m.process_block_stereo(l, r))
    };
    let (pl, pr) = keys(None, 0.0);
    assert!(keys(Some(0.0), 0.0) == (pl.clone(), pr.clone()), "spread 0 is not the module as it was");
    assert!(pl == pr, "keys with no chorus is not mono to begin with");
    for spread in [0.3, 1.0] {
        let (l, r) = keys(Some(spread), 0.0);
        let sum = mid(&l, &r);
        let off: Vec<f32> = sum.iter().zip(&pl).map(|(a, b)| a - b).collect();
        assert!(db(rms(&off)) - db(rms(&pl)) < -120.0, "spread {spread}: the mono sum moved");
        let w = db(rms(&side(&l, &r))) - db(rms(&sum));
        eprintln!(
            "keys, five notes, spread {spread}: side {w:.1} dB under mid, correlation {:.3}",
            correlation(&l, &r)
        );
        assert!(w > -20.0 + 20.0 * spread.log10() && correlation(&l, &r) > 0.0);
    }
    // Through its chorus, which moves the two channels against each other,
    // the mono sum is no longer the same samples: it stays within 0.5 dB.
    let (cl, cr) = keys(None, 0.5);
    let (l, r) = keys(Some(1.0), 0.5);
    let moved = db(rms(&mid(&l, &r))) - db(rms(&mid(&cl, &cr)));
    eprintln!("keys, five notes, spread 100% through chorus 50%: the mono sum moved {moved:+.3} dB");
    assert!(moved.abs() < 0.5, "with the chorus the mono sum moved {moved:.2} dB");
    assert!(correlation(&l, &r) > 0.0);
}

#[test]
fn fm_spread_a_chord_and_its_mono_sum_is_the_chord() {
    let fm = |spread: Option<f32>| {
        let mut m = FmModule::new();
        if let Some(s) = spread {
            m.set_param(FmParam::Spread, s);
        }
        play_module(&mut m, &CHORD, |m, l, r| m.process_block_stereo(l, r))
    };
    let (pl, pr) = fm(None);
    assert!(fm(Some(0.0)) == (pl.clone(), pr.clone()), "spread 0 is not the module as it was");
    assert!(pl == pr);
    let (l, r) = fm(Some(1.0));
    let sum = mid(&l, &r);
    let off: Vec<f32> = sum.iter().zip(&pl).map(|(a, b)| a - b).collect();
    assert!(db(rms(&off)) - db(rms(&pl)) < -120.0, "the mono sum moved");
    let w = db(rms(&side(&l, &r))) - db(rms(&sum));
    eprintln!("fm, five notes, spread 100%: side {w:.1} dB under mid, correlation {:.3}", correlation(&l, &r));
    assert!(w > -12.0 && correlation(&l, &r) > 0.0);
}

/// Every instrument and every `keys` and `fm` module of `source` with
/// `<setting>` written into it.
fn with_setting(source: &str, setting: &str) -> String {
    let mut out = String::new();
    for line in source.lines() {
        out.push_str(line);
        out.push('\n');
        let t = line.trim_start();
        let module = ["module keys ", "module fm "].iter().any(|m| t.starts_with(m));
        if (t.starts_with("instrument ") || module) && t.trim_end().ends_with('{') {
            out.push_str(&format!("  {setting}\n"));
        }
    }
    out
}

const SONGS: [&str; 7] = [
    "examples/dub_techno.synth",
    "examples/dark_techno.synth",
    "examples/oberheim_dark.synth",
    "examples/liquid_dnb.synth",
    "examples/acid_arp.synth",
    "examples/fm_madness.synth",
    "examples/chillwave_dream.synth",
];

#[test]
fn songs_with_spread_zero_written_everywhere_render_the_same_bytes() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../");
    let mut tried = 0;
    for song in SONGS {
        let Ok(text) = std::fs::read_to_string(format!("{root}{song}")) else { continue };
        let zero = with_setting(&text, "spread 0");
        assert!(zero.matches("spread 0").count() > 0, "{song}: nothing to write spread into");
        let mut plain = SongEngine::from_source(&text).unwrap_or_else(|e| panic!("{song}: {e}"));
        let mut wide = SongEngine::from_source(&zero).unwrap_or_else(|e| panic!("{song} with spread 0: {e}"));
        let (pl, pr) = plain.render(8);
        let (wl, wr) = wide.render(8);
        assert!(pl == wl && pr == wr, "{song}: `spread 0` changes the render");
        tried += 1;
    }
    assert!(tried >= 5, "only {tried} of the songs were found");
}

#[test]
fn a_whole_song_spread_keeps_its_mono_sum_and_never_goes_out_of_phase() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../");
    let mut tried = 0;
    for song in SONGS {
        let Ok(text) = std::fs::read_to_string(format!("{root}{song}")) else { continue };
        let wide = with_setting(&text, "spread 100%");
        let render = |src: &str| {
            let mut e = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{song}: {e}"));
            // The gain as written: the two are compared sample against sample.
            e.set_output_gain(1.0);
            e.render(8)
        };
        let (pl, pr) = render(&text);
        let (wl, wr) = render(&wide);
        let (was, now) = (mid(&pl, &pr), mid(&wl, &wr));
        let moved = db(rms(&now)) - db(rms(&was));
        let (before, after) = (correlation(&pl, &pr), correlation(&wl, &wr));
        eprintln!("{song}: mono sum {moved:+.2} dB with spread 100% on every instrument; correlation {before:.3} -> {after:.3}");
        assert!(moved.abs() < 0.5, "{song}: the mono sum moved {moved:.2} dB");
        assert!(after > 0.0, "{song}: correlation {after:.3}");
        tried += 1;
    }
    assert!(tried >= 1);
}
