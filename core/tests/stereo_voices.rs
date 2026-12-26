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
    // Uncorrelated notes of about one level in their places: the side is
    // the root mean square of where they sit. Two notes are the pair a
    // triad has around its middle note, so each count is wider than the one
    // two under it, and an even one wider than the odd one after it.
    let mut last = [-200.0f32; 2];
    for (n, about) in [(2usize, -8.0f32), (3, -9.7), (4, -4.9), (5, -5.9)] {
        let (w, corr, worst) = width(100, &CHORD[..n]);
        eprintln!(
            "{n} notes at 100%: side {w:.1} dB under mid, correlation {corr:.3}, worst tenth of a second {worst:.3}"
        );
        assert!((w - about).abs() < 2.5, "{n} notes: side {w:.1} dB under the mid, about {about} expected");
        assert!(w > last[n % 2], "{n} notes are no wider than {}", n - 2);
        assert!(worst > 0.0, "{n} notes: the channels pull apart ({worst:.3})");
        last[n % 2] = w;
    }
    // Half the spread, half the side.
    let (half, _, worst) = width(50, &CHORD);
    let (full, _, _) = width(100, &CHORD);
    assert!((full - half - 6.02).abs() < 0.3, "50% is {:.2} dB under 100%", full - half);
    assert!(worst > 0.0);
}

/// Where the sine of `note` sits in `l` and `r`, -1 left to 1 right.
fn where_is(l: &[f32], r: &[f32], note: u8) -> f32 {
    let (a, b) = (tone(l, hz(note)), tone(r, hz(note)));
    (b - a) / (b + a)
}

#[test]
fn notes_take_the_places_in_order_and_keep_them() {
    let t = graph(&format!("spread 100%\n{SAW}"));
    let mut inst = Instrument::new(t);
    // Three notes: the first two left and right, the third in the middle.
    // High enough that the floor under the side leaves them where they are.
    for n in [81u8, 88, 95] {
        inst.note_on(n, 0.9);
    }
    let (l, r) = stereo(&mut inst, secs(1.0), BLOCK_SIZE);
    for (n, place) in [(81u8, 1), (88, 2), (95, 0)] {
        let at = where_is(&l[secs(0.4)..], &r[secs(0.4)..], n);
        assert!((at - PLACES[place]).abs() < 0.03, "note {n} sits at {at:.2}, not {}", PLACES[place]);
    }
    // The first is let go and another struck: it takes the place left free,
    // and the two still held stay where they are.
    inst.note_off(81);
    stereo(&mut inst, secs(0.6), BLOCK_SIZE);
    inst.note_on(84, 0.9);
    let (l, r) = stereo(&mut inst, secs(1.0), BLOCK_SIZE);
    let at = |n| where_is(&l[secs(0.4)..], &r[secs(0.4)..], n);
    assert!((at(84) - PLACES[1]).abs() < 0.03, "the new note is at {:.2}", at(84));
    assert!((at(88) - PLACES[2]).abs() < 0.03 && at(95).abs() < 0.03);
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
    // A1, 55 Hz: an octave and more under the floor. What is left of its
    // side is a quarter of a cycle beside it, in both speakers alike: the
    // right is hardly louder than the left, and never the left than the right.
    let (low, tilt, corr) = lean(33);
    eprintln!(
        "55 Hz all the way right: side {low:.1} dB under mid, right {tilt:.1} dB over left, correlation {corr:.3}"
    );
    assert!(low < -9.5, "a 55 Hz note panned hard keeps {low:.1} dB of side");
    assert!((0.0..1.0).contains(&tilt), "a 55 Hz note panned right is {tilt:.2} dB louder on the right");
    assert!(corr > 0.8);
    // Nowhere under the floor or about it does a note put right come out
    // louder on the left (it did, by up to 3.3 dB at D2, 73 Hz), and the
    // higher the note the further right it is.
    let mut last = 0.0;
    for note in [24u8, 28, 31, 35, 38, 40, 43, 45, 47, 50, 55] {
        let (_, tilt, _) = lean(note);
        eprintln!("{:.0} Hz all the way right: right {tilt:+.2} dB over left", hz(note));
        assert!(tilt > 0.0, "{:.0} Hz put right is {tilt:.2} dB louder on the LEFT", hz(note), tilt = -tilt);
        assert!(tilt > last, "{:.0} Hz is less to the right ({tilt:.2} dB) than the note under it", hz(note));
        last = tilt;
    }
    // Higher up it is where it was put. The floor turns the side's phase
    // near itself, so the other speaker is not silent: 17 dB down at A4,
    // 29 at A6.
    let (high, tilt, corr) = lean(69);
    eprintln!("440 Hz all the way right: side {high:.2} dB under mid, right {tilt:.1} dB over left");
    assert!(high > -0.1 && tilt > 15.0, "a 440 Hz note panned hard: side {high:.2} dB, tilt {tilt:.1} dB");
    assert!(corr >= -1e-3, "its channels pull apart: {corr}");
    let (_, tilt, corr) = lean(93);
    eprintln!("1760 Hz all the way right: right {tilt:.1} dB over left");
    assert!(tilt > 27.0 && corr >= -1e-3, "a 1760 Hz note panned hard: tilt {tilt:.1} dB");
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

/// What the effects that are stereo by nature are tried in: a held saw
/// through one of them.
const INSIDE: [&str; 7] =
    ["chorus(0.5)", "autopan(1, hz=2)", "panenv()", "panenv(1)", "phaser()", "delay(1/8, 0.4)", "reverb(0.5)"];

fn through(first: &str, effect: &str) -> GraphTemplate {
    graph(&format!("{first}\nosc saw(110) as a\na > adsr(0.01, 0.2, 0.9, 0.3) as amp\namp > {effect} as fx\nfx > out"))
}

/// `spread` places the voices and does nothing else: an effect inside the
/// instrument that would run both channels in a stereo one stays the mono
/// node it is, so the mono sum is the instrument without `spread` whatever
/// the instrument holds, at 1% as at 100%.
#[test]
fn spread_alone_leaves_every_node_as_it_was_and_the_mono_sum_with_it() {
    for effect in INSIDE {
        let was = mono(&mut struck(&through("", effect), &CHORD[..3]), secs(2.0), BLOCK_SIZE);
        for spread in [1, 30, 100] {
            let t = through(&format!("spread {spread}%"), effect);
            let (l, r) = stereo(&mut struck(&t, &CHORD[..3]), secs(2.0), BLOCK_SIZE);
            let sum = mid(&l, &r);
            let off: Vec<f32> = sum.iter().zip(&was).map(|(a, b)| a - b).collect();
            let far = db(rms(&off)) - db(rms(&was));
            assert!(
                far < -120.0,
                "{effect}, spread {spread}%: the mono sum is {far:.1} dB from the instrument without it"
            );
            // Worst 50 ms too: nothing dips for a moment either.
            for (a, b) in sum.chunks(secs(0.05)).zip(was.chunks(secs(0.05))) {
                assert!((db(rms(a)) - db(rms(b))).abs() < 0.001, "{effect}, spread {spread}%: a moment's level moved");
            }
            assert!(rms(&side(&l, &r)) > 0.0, "{effect}, spread {spread}%: three notes and no side");
            assert!(t.stereo && t.stereo_mask == 0 && !t.runs_stereo(), "{effect}: spread made a node stereo");
        }
    }
}

/// With a `pan` node (or a `pan=`) the instrument's effects run both
/// channels, and `spread` on top of that still only places the voices: the
/// mono sum with it is the mono sum without it.
#[test]
fn spread_on_an_instrument_a_pan_made_stereo_keeps_its_mono_sum() {
    for effect in INSIDE {
        let panned = |first: &str| {
            graph(&format!(
                "{first}\nosc saw(110) as a\na > adsr(0.01, 0.2, 0.9, 0.3) as amp\namp > pan(0.3) as p\np > {effect} as fx\nfx > out"
            ))
        };
        let (wl, wr) = stereo(&mut struck(&panned(""), &CHORD[..3]), secs(2.0), BLOCK_SIZE);
        let was = mid(&wl, &wr);
        let t = panned("spread 60%");
        assert!(t.runs_stereo());
        let (l, r) = stereo(&mut struck(&t, &CHORD[..3]), secs(2.0), BLOCK_SIZE);
        let off: Vec<f32> = mid(&l, &r).iter().zip(&was).map(|(a, b)| a - b).collect();
        let far = db(rms(&off)) - db(rms(&was));
        assert!(far < -120.0, "{effect} after a pan, spread 60%: the mono sum is {far:.1} dB from the one without it");
    }
}

#[test]
fn a_stereo_effect_inside_an_instrument_a_pan_made_stereo_keeps_both_channels() {
    // One note, put in the middle by a `pan`: all the width there is comes
    // from the chorus.
    let body =
        "osc saw(110) as a\na > adsr(0.01, 0.2, 0.9, 0.3) as amp\namp > pan(0) as p\np > chorus(0.5) as c\nc > out";
    let t = graph(body);
    assert!(
        t.runs_stereo() && t.stereo_mask.count_ones() == 3,
        "the pan, the chorus and the output: {:b}",
        t.stereo_mask
    );
    let (l, r) = stereo(&mut struck(&t, &[57]), secs(2.0), BLOCK_SIZE);
    let w = db(rms(&side(&l, &r))) - db(rms(&mid(&l, &r)));
    assert!(w > -30.0, "a chorus in a stereo instrument is {w:.1} dB of side: mono");
    // An autopan moves it, where in a mono instrument it passes the sound.
    let body =
        "osc sine(110) as a\na > adsr(0.01, 0.2, 1.0, 0.3) as amp\namp > pan(0) as p\np > autopan(1, hz=2) as ap\nap > out";
    let (l, r) = stereo(&mut struck(&graph(body), &[69]), secs(1.0), BLOCK_SIZE);
    let n = secs(0.125);
    let lean: Vec<f32> = l.chunks(n).zip(r.chunks(n)).map(|(a, b)| db(rms(b)) - db(rms(a))).collect();
    let (lo, hi) = (lean.iter().cloned().fold(100.0, f32::min), lean.iter().cloned().fold(-100.0, f32::max));
    assert!(hi > 6.0 && lo < -6.0, "the autopan does not move it: {lean:.1?}");
}

/// A step's `res=` lock is set on both channels' filters of a voice that
/// runs stereo: the same sound in both speakers stays the same sound.
#[test]
fn a_resonance_lock_reaches_both_channels_of_a_stereo_filter() {
    for kind in ["lowpass", "ladder", "svf"] {
        let t = graph(&format!(
            "osc saw(110) as a\na > pan(0) as p\np > {kind}(800hz, 0.1, edepth=2000, ed=0.3) as f\nf > adsr(0.01, 0.2, 0.9, 0.3) as amp\namp > out"
        ));
        assert!(t.runs_stereo());
        let play = |lock: Option<f32>| {
            let mut inst = Instrument::new(t.clone());
            inst.stage_plock(None, None, lock);
            inst.note_on(57, 0.9);
            stereo(&mut inst, secs(1.0), BLOCK_SIZE)
        };
        let (l, r) = play(None);
        assert!(l == r, "{kind}: the two channels differ with no lock at all");
        let (ll, lr) = play(Some(0.9));
        assert!(ll != l, "{kind}: the lock did nothing");
        let off: Vec<f32> = ll.iter().zip(&lr).map(|(a, b)| a - b).collect();
        assert!(ll == lr, "{kind}: left and right are {:.1} dB apart under a lock", db(rms(&off)) - db(rms(&ll)));
    }
}

/// A source with `pan=` wired into a port modulates as much wherever it
/// sits: a port reads the middle of what flows into it, not its left.
#[test]
fn a_panned_source_into_a_port_modulates_the_same_wherever_it_sits() {
    let body = |pan: &str| {
        format!("osc sine(220{pan}) as m\nosc sine(110) as c\nm > gain(0.5) as amount\namount > c.fm\nm > c.fm\nc > adsr(0.01, 0.2, 1.0, 0.3) as amp\namp > out")
    };
    let bright = |x: &[f32]| db(rms(&x.windows(2).map(|w| w[1] - w[0]).collect::<Vec<f32>>()));
    let was = mono(&mut struck(&graph(&body("")), &[57]), secs(1.0), BLOCK_SIZE);
    for pan in ["-1", "-0.5", "0.5", "1"] {
        let t = graph(&body(&format!(", pan={pan}")));
        assert!(t.stereo);
        let (l, r) = stereo(&mut struck(&t, &[57]), secs(1.0), BLOCK_SIZE);
        let sum = mid(&l, &r);
        let off: Vec<f32> = sum.iter().zip(&was).map(|(a, b)| a - b).collect();
        let far = db(rms(&off)) - db(rms(&was));
        eprintln!(
            "pan={pan}: brightness {:.1} dB against {:.1}, {far:.1} dB from the unpanned",
            bright(&sum),
            bright(&was)
        );
        assert!(far < -90.0, "pan={pan}: the carrier is {far:.1} dB from the one an unpanned modulator makes");
    }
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

// ── Balance: chords of any count, notes struck one after another ──

/// One sine a note, every note as loud as the others.
const SINE: &str = "osc sine(110) as a\na > adsr(0.01, 0.2, 1.0, 0.3) as amp\namp > out";

/// Notes far over the floor and none a harmonic of another: C6 and up, in
/// steps of three semitones and a bit.
fn apart(n: usize) -> Vec<u8> {
    (0..n as u8).map(|i| 84 + 2 * i + i / 2).collect()
}

#[test]
fn a_chord_of_any_count_is_as_loud_left_as_right() {
    for spread in [60, 100] {
        let t = graph(&format!("spread {spread}%\n{SINE}"));
        for n in 2..=8usize {
            let notes = apart(n);
            let (l, r) = stereo(&mut struck(&t, &notes), secs(1.0), BLOCK_SIZE);
            let (l, r) = (&l[secs(0.3)..], &r[secs(0.3)..]);
            let lean = db(rms(r)) - db(rms(l));
            let places: Vec<f32> = notes.iter().map(|&note| where_is(l, r, note) / (spread as f32 / 100.0)).collect();
            eprintln!("{n} notes at spread {spread}%: right over left {lean:+.3} dB, at {places:.2?}");
            assert!(lean.abs() < 0.1, "{n} notes at spread {spread}%: right over left {lean:+.2} dB");
            // Every note somewhere of its own, and all of them together nowhere.
            assert!(places.iter().sum::<f32>().abs() < 0.05, "{n} notes sit at {places:.2?}");
            for (i, a) in places.iter().enumerate() {
                assert!(places[..i].iter().all(|b| (a - b).abs() > 0.1), "{n} notes: two share a place, {places:.2?}");
            }
        }
    }
}

#[test]
fn the_places_do_not_depend_on_which_voices_are_free() {
    // A chord on a fresh instrument, and the same chord after others were
    // played and let go, their voices still ringing out in the pool.
    let t = graph(&format!("spread 100%\n{}", SINE.replace("0.3)", "1.5)")));
    let chord = apart(4);
    let fresh = {
        let (l, r) = stereo(&mut struck(&t, &chord), secs(1.0), BLOCK_SIZE);
        chord.iter().map(|&n| where_is(&l[secs(0.3)..], &r[secs(0.3)..], n)).collect::<Vec<_>>()
    };
    let mut inst = struck(&t, &[60, 63, 66]);
    stereo(&mut inst, secs(0.2), BLOCK_SIZE);
    for n in [60, 63, 66] {
        inst.note_off(n);
    }
    stereo(&mut inst, secs(0.1), BLOCK_SIZE);
    for &n in &chord {
        inst.note_on(n, 0.9);
    }
    let (l, r) = stereo(&mut inst, secs(1.0), BLOCK_SIZE);
    for (&n, was) in chord.iter().zip(&fresh) {
        let at = where_is(&l[secs(0.3)..], &r[secs(0.3)..], n);
        assert!((at - was).abs() < 0.02, "note {n} sits at {at:.2} over ringing voices and at {was:.2} alone");
    }
}

#[test]
fn a_chord_played_by_hand_ends_balanced_and_nothing_steps_on_the_way() {
    // Four notes 15 ms apart, as fingers strike them: the notes that have to
    // make room (the first when the second comes, the third when the fourth
    // does) move there while they sound.
    let t = graph(&format!("spread 100%\n{SINE}"));
    let notes = apart(4);
    let play = |block: usize| {
        let mut inst = Instrument::new(t.clone());
        let (mut l, mut r) = (Vec::new(), Vec::new());
        for &n in &notes {
            inst.note_on(n, 0.9);
            let (a, b) = stereo(&mut inst, secs(0.015), block);
            l.extend(a);
            r.extend(b);
        }
        let (a, b) = stereo(&mut inst, secs(1.0), block);
        l.extend(a);
        r.extend(b);
        (l, r)
    };
    let (l, r) = play(BLOCK_SIZE);
    let (sl, sr) = (&l[secs(0.4)..], &r[secs(0.4)..]);
    let lean = db(rms(sr)) - db(rms(sl));
    let places: Vec<f32> = notes.iter().map(|&n| where_is(sl, sr, n)).collect();
    eprintln!("four notes 15 ms apart: right over left {lean:+.3} dB, at {places:.2?}");
    assert!(lean.abs() < 0.1, "right over left {lean:+.2} dB");
    for (at, place) in places.iter().zip([1usize, 2, 3, 4]) {
        assert!((at - PLACES[place]).abs() < 0.03, "{places:.2?}");
    }
    // No step: while the notes move, neither side jumps more between two
    // samples than it does once they are all where they belong.
    let (still_l, still_r) = steps(sl, sr);
    let (move_l, move_r) = steps(&l[..secs(0.2)], &r[..secs(0.2)]);
    assert!(
        move_l < still_l * 1.05 && move_r < still_r * 1.05,
        "moving {move_l} / {move_r}, still {still_l} / {still_r}"
    );
    // And the same samples whatever the block length.
    for block in [1, 7, 100] {
        assert!(play(block) == (l.clone(), r.clone()), "blocks of {block} play other samples");
    }
}

/// [`where_is`] in each twentieth of a second, and the middle one of those:
/// the two oscillators of a `keys` voice beat, and a window that falls on
/// the quiet of a beat reads the place of very little.
fn where_mostly(l: &[f32], r: &[f32], note: u8) -> f32 {
    let mut at: Vec<f32> =
        l.chunks_exact(secs(0.05)).zip(r.chunks_exact(secs(0.05))).map(|(a, b)| where_is(a, b, note)).collect();
    at.sort_by(|a, b| a.total_cmp(b));
    at[at.len() / 2]
}

/// What a module plays for `hold` seconds of `notes` struck together, let
/// go after it; a quarter of a second of release is run and thrown away.
fn stab<M: Module>(
    m: &mut M,
    notes: &[u8],
    hold: f32,
    render: &impl Fn(&mut M, &mut [f32], &mut [f32]),
) -> (Vec<f32>, Vec<f32>) {
    for &n in notes {
        m.note_on(n, 0.8);
    }
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let (mut bl, mut br) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    for _ in 0..secs(hold) / BLOCK_SIZE {
        render(m, &mut bl, &mut br);
        l.extend_from_slice(&bl);
        r.extend_from_slice(&br);
    }
    for &n in notes {
        m.note_off(n);
    }
    for _ in 0..secs(0.25) / BLOCK_SIZE {
        render(m, &mut bl, &mut br);
    }
    (l, r)
}

fn short_keys(spread: f32) -> KeysModule {
    let mut keys = KeysModule::new();
    keys.set_param(KeysParam::ChorusMix, 0.0);
    keys.set_param(KeysParam::Attack, 0.02);
    keys.set_param(KeysParam::Release, 0.05);
    keys.set_param(KeysParam::Spread, spread);
    keys
}

#[test]
fn a_line_of_single_notes_stays_in_the_middle() {
    // Notes that do not overlap: every one of them is one note, and one note
    // is centred, in an instrument and in `keys` and `fm` alike, however
    // many came before it. Each is measured at its own pitch.
    let t = graph(&format!("spread 100%\n{SINE}"));
    let mut inst = Instrument::new(t);
    let mut keys = short_keys(1.0);
    let mut fm = FmModule::new();
    fm.set_param(FmParam::Spread, 1.0);
    for i in 0..9u8 {
        let note = 84 + i;
        inst.note_on(note, 0.9);
        let (l, r) = stereo(&mut inst, secs(0.25), BLOCK_SIZE);
        inst.note_off(note);
        stereo(&mut inst, secs(0.05), BLOCK_SIZE);
        let at = where_is(&l[secs(0.05)..], &r[secs(0.05)..], note);
        assert!(at.abs() < 0.005, "an instrument's note {i} of the line sits at {at:+.3}");
        let (l, r) = stab(&mut keys, &[note], 0.2, &|m, l, r| m.process_block_stereo(l, r));
        let at = where_is(&l, &r, note);
        assert!(at.abs() < 0.005, "keys: note {i} of the line sits at {at:+.3}");
        let (l, r) = stab(&mut fm, &[note], 0.2, &|m, l, r| m.process_block_stereo(l, r));
        let at = where_is(&l, &r, note);
        assert!(at.abs() < 0.005, "fm: note {i} of the line sits at {at:+.3}");
    }
}

#[test]
fn the_same_chord_struck_again_and_again_sits_the_same_way() {
    // On ONE instrument, the notes let go between: where a chord's notes go
    // is the order they are struck in and nothing else. Single notes are
    // played in between, as many as it takes to tell a count from none.
    let t = graph(&format!("spread 100%\n{SINE}"));
    for chord in [&[84u8, 87][..], &[84, 87, 91], &[84, 87, 91, 94], &[84, 87, 91, 94, 98]] {
        let want: Vec<f32> = match chord.len() {
            2 => vec![-0.4, 0.4],
            3 => vec![-0.4, 0.4, 0.0],
            4 => vec![-0.4, 0.4, 0.7, -0.7],
            _ => vec![-0.4, 0.4, 0.7, -0.7, 0.0],
        };
        let mut inst = Instrument::new(t.clone());
        let mut keys = short_keys(1.0);
        let mut fm = FmModule::new();
        fm.set_param(FmParam::Spread, 1.0);
        for hit in 0..9u8 {
            for &n in chord {
                inst.note_on(n, 0.9);
            }
            let (l, r) = stereo(&mut inst, secs(0.3), BLOCK_SIZE);
            for &n in chord {
                inst.note_off(n);
            }
            stereo(&mut inst, secs(0.4), BLOCK_SIZE);
            let graph_at: Vec<f32> = chord.iter().map(|&n| where_is(&l[secs(0.1)..], &r[secs(0.1)..], n)).collect();
            let (l, r) = stab(&mut keys, chord, 0.3, &|m, l, r| m.process_block_stereo(l, r));
            let keys_at: Vec<f32> = chord.iter().map(|&n| where_mostly(&l, &r, n)).collect();
            let (l, r) = stab(&mut fm, chord, 0.3, &|m, l, r| m.process_block_stereo(l, r));
            let fm_at: Vec<f32> = chord.iter().map(|&n| where_is(&l[secs(0.1)..], &r[secs(0.1)..], n)).collect();
            for (name, at) in [("an instrument", &graph_at), ("keys", &keys_at), ("fm", &fm_at)] {
                for (a, w) in at.iter().zip(&want) {
                    assert!((a - w).abs() < 0.04, "{name}, {chord:?}, hit {hit}: at {at:.2?}, not {want:.2?}");
                }
            }
            // A single note or two before the next: no chord minds them.
            for k in 0..=(hit % 3) {
                inst.note_on(70 + k, 0.9);
                stereo(&mut inst, secs(0.05), BLOCK_SIZE);
                inst.note_off(70 + k);
                stereo(&mut inst, secs(0.35), BLOCK_SIZE);
                stab(&mut keys, &[70 + k], 0.05, &|m, l, r| m.process_block_stereo(l, r));
                stab(&mut fm, &[70 + k], 0.05, &|m, l, r| m.process_block_stereo(l, r));
            }
        }
    }
}

#[test]
fn the_voices_of_one_keys_note_sit_the_same_way_every_note() {
    // `voice_mode fifth` and `octave` strike two and three voices for one
    // note: one sound, the same every time it is played, not notes taking
    // turns against each other.
    // (Of the octaves only the lowest is measured at its own pitch: the
    // others sit on its harmonics. The three are an octave under at 40%
    // left, the note at 40% right and an octave over in the middle, so
    // right and left are as loud as each other only if they stay there.)
    for (mode, voices, want) in [(0.8f32, vec![84u8, 91], vec![-0.4f32, 0.4]), (0.5, vec![72], vec![-0.4])] {
        let mut keys = short_keys(1.0);
        keys.set_param(KeysParam::VoiceMode, mode);
        let mut first = None;
        for hit in 0..9 {
            let (l, r) = stab(&mut keys, &[84], 0.2, &|m, l, r| m.process_block_stereo(l, r));
            let at: Vec<f32> = voices.iter().map(|&n| where_mostly(&l, &r, n)).collect();
            for (a, w) in at.iter().zip(&want) {
                assert!((a - w).abs() < 0.04, "voice mode {mode}, note {hit}: voices at {at:.2?}, not {want:.2?}");
            }
            let lean = db(rms(&r)) - db(rms(&l));
            let was = *first.get_or_insert(lean);
            assert!(
                (lean - was).abs() < 0.2,
                "voice mode {mode}, note {hit}: right over left {lean:+.2} dB, {was:+.2} the first time"
            );
        }
    }
    // Unison pans its eight voices itself: `spread` changes nothing in it.
    let unison = |spread: f32| {
        let mut keys = short_keys(spread);
        keys.set_param(KeysParam::VoiceMode, 0.25);
        let mut out = (Vec::new(), Vec::new());
        for _ in 0..4 {
            let (l, r) = stab(&mut keys, &[60], 0.2, &|m, l, r| m.process_block_stereo(l, r));
            out.0.extend(l);
            out.1.extend(r);
        }
        out
    };
    assert!(unison(1.0) == unison(0.0), "spread changes keys in unison");
}

/// A song of one instrument with `spread 100%`, a sine a note.
fn stabs_song(pattern: &str) -> String {
    format!(
        "tempo 120\ninstrument i {{\nspread 100%\n{SINE}\n}}\npattern p {{ {pattern} }}\ntrack t {{ play p using i out > master }}\n"
    )
}

#[test]
fn a_bar_of_stabs_sits_the_same_in_every_bar_and_from_any_bar() {
    // Four stabs of one chord a bar, then a bar with single notes between
    // them, through the song engine.
    let stab = "[C6 E6 G6 B6]:0.9";
    let src = stabs_song(&format!("{stab} - - - {stab} - - - {stab} - - - {stab} - - -"));
    let places = |l: &[f32], r: &[f32], hit: usize, beat: usize| -> Vec<f32> {
        let (a, b) = (&l[hit * beat..hit * beat + beat / 4], &r[hit * beat..hit * beat + beat / 4]);
        [84u8, 88, 91, 95].iter().map(|&n| where_is(a, b, n)).collect()
    };
    let mut top = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
    let (l, r) = top.render(6);
    let beat = l.len() / 24;
    let want = [-0.4f32, 0.4, 0.7, -0.7];
    for hit in 0..24 {
        let at = places(&l, &r, hit, beat);
        for (a, w) in at.iter().zip(&want) {
            assert!((a - w).abs() < 0.05, "bar {}, stab {}: at {at:.2?}, not {want:.2?}", hit / 4 + 1, hit % 4 + 1);
        }
    }
    // Started at its third bar, as a jump while playing starts it: the bar
    // is the bar it is when the song is played from the top.
    let mut jumped = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
    jumped.start_from_bar(2);
    let (jl, jr) = jumped.render_steps(16);
    for hit in 0..4 {
        let (at, from_top) = (places(&jl, &jr, hit, beat), places(&l, &r, 8 + hit, beat));
        for (a, b) in at.iter().zip(&from_top) {
            assert!((a - b).abs() < 0.02, "stab {}: at {at:.2?} from bar 3, at {from_top:.2?} from the top", hit + 1);
        }
    }
    // Single notes between the stabs change nothing about the stabs.
    let src = stabs_song(&format!("{stab} - D5:0.9 - {stab} F5:0.9 A5:0.9 - {stab} - - D5:0.9 {stab} - - -"));
    let (l, r) = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}")).render(3);
    for hit in 0..12 {
        let at = places(&l, &r, hit, beat);
        for (a, w) in at.iter().zip(&want) {
            assert!((a - w).abs() < 0.05, "with notes between, stab {hit}: at {at:.2?}, not {want:.2?}");
        }
    }
}

#[test]
fn a_note_another_joins_moves_over_a_twentieth_of_a_second() {
    // One note sounds in the middle; a second joins it and it has to go 40%
    // left. It gets there over 50 ms, evenly: a quarter, half and three
    // quarters of the way at a quarter, half and three quarters of the time,
    // in an instrument and in `keys` and `fm`. Moved in one sample, it would
    // be all the way at each of them.
    let (first, second) = (84u8, 95u8);
    let check = |name: &str, l: &[f32], r: &[f32]| {
        let win = secs(0.01);
        for (ms, want) in [(12.5f32, -0.1f32), (25.0, -0.2), (37.5, -0.3), (70.0, -0.4)] {
            let from = secs(ms / 1000.0) - win / 2;
            let at = where_is(&l[from..from + win], &r[from..from + win], first);
            eprintln!("{name}: {ms} ms after the second note the first is at {at:+.3}");
            assert!((at - want).abs() < 0.035, "{name}: {ms} ms after the second note the first is at {at:+.3}");
        }
    };
    let t = graph(&format!("spread 100%\n{SINE}"));
    let mut inst = Instrument::new(t);
    inst.note_on(first, 0.9);
    let (l, r) = stereo(&mut inst, secs(0.3), BLOCK_SIZE);
    assert!(where_is(&l[secs(0.1)..], &r[secs(0.1)..], first).abs() < 0.005);
    inst.note_on(second, 0.9);
    let (l, r) = stereo(&mut inst, secs(0.1), BLOCK_SIZE);
    check("an instrument", &l, &r);

    fn joined<M: Module>(m: &mut M, render: impl Fn(&mut M, &mut [f32], &mut [f32])) -> (Vec<f32>, Vec<f32>) {
        let (mut bl, mut br) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        m.note_on(84, 0.8);
        for _ in 0..secs(0.5) / BLOCK_SIZE {
            render(m, &mut bl, &mut br);
        }
        m.note_on(95, 0.8);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        for _ in 0..secs(0.1) / BLOCK_SIZE + 1 {
            render(m, &mut bl, &mut br);
            l.extend_from_slice(&bl);
            r.extend_from_slice(&br);
        }
        (l, r)
    }
    let (l, r) = joined(&mut short_keys(1.0), |m, l, r| m.process_block_stereo(l, r));
    check("keys", &l, &r);
    let mut fm = FmModule::new();
    fm.set_param(FmParam::Spread, 1.0);
    let (l, r) = joined(&mut fm, |m, l, r| m.process_block_stereo(l, r));
    check("fm", &l, &r);
}

#[test]
fn keys_and_fm_chords_of_any_count_are_as_loud_left_as_right() {
    fn lean<M: Module>(mut m: M, notes: &[u8], render: impl Fn(&mut M, &mut [f32], &mut [f32])) -> f32 {
        let (l, r) = play_module(&mut m, notes, render);
        db(rms(&r[secs(1.0)..])) - db(rms(&l[secs(1.0)..]))
    }
    for n in 2..=8usize {
        // Two pitches through a module's filter are not equally loud, so
        // each chord is played twice, the second time with every two notes
        // struck the other way round: each note then sits where its partner
        // sat. If the places are the same on both sides the second chord is
        // the first one mirrored, and what the unequal notes lean by in one
        // they lean back by in the other.
        let notes: Vec<u8> = (0..n as u8).map(|i| 84 + i).collect();
        let mut swapped = notes.clone();
        swapped.chunks_exact_mut(2).for_each(|pair| pair.swap(0, 1));
        let keys = |notes: &[u8]| {
            let mut m = KeysModule::new();
            m.set_param(KeysParam::ChorusMix, 0.0);
            m.set_param(KeysParam::Spread, 0.6);
            lean(m, notes, |m, l, r| m.process_block_stereo(l, r))
        };
        let fm = |notes: &[u8]| {
            let mut m = FmModule::new();
            m.set_param(FmParam::Spread, 0.6);
            lean(m, notes, |m, l, r| m.process_block_stereo(l, r))
        };
        let (k, f) = (0.5 * (keys(&notes) + keys(&swapped)), 0.5 * (fm(&notes) + fm(&swapped)));
        eprintln!("{n} notes at spread 60%: right over left, keys {k:+.3} dB, fm {f:+.3} dB");
        assert!(k.abs() < 0.1, "keys, {n} notes: right over left {k:+.2} dB");
        assert!(f.abs() < 0.1, "fm, {n} notes: right over left {f:+.2} dB");
    }
}

/// The largest step between two samples of each of a block's sides.
fn steps(l: &[f32], r: &[f32]) -> (f32, f32) {
    let step = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    (step(&mid(l, r)), step(&side(l, r)))
}

#[test]
fn a_stolen_voice_fades_on_both_sides() {
    // Sines, so that the largest step a voice makes by itself is small, and
    // a voice cut dead is a step many times that. Eight held and never
    // released: the next note steals the first struck. With a `pan` every
    // voice has a side of its own making, the stolen one too.
    let wide = "osc sine(110) as a\na > adsr(0.01, 0.2, 1.0, 2.0) as amp\namp > pan(1) as p\np > out";
    // And by `spread`, where the first struck is in the middle and has no
    // side at all: it is let go and ends, another note takes its place, and
    // the oldest is then the second, 40% to the left.
    let spread = "spread 100%\nosc sine(110) as a\na > adsr(0.01, 0.2, 1.0, 0.02) as amp\namp > out";
    for (name, body, early) in [("spread", spread, 1usize), ("pan", wide, 0)] {
        let play = |steal: bool| {
            let mut inst = Instrument::new(graph(body));
            for n in 0..8u8 {
                inst.note_on(52 + n, 0.9);
            }
            stereo(&mut inst, secs(0.3), BLOCK_SIZE);
            for n in 0..early as u8 {
                inst.note_off(52 + n);
            }
            stereo(&mut inst, secs(0.3), BLOCK_SIZE);
            for n in 0..early as u8 {
                inst.note_on(100 + n, 0.0);
            }
            if steal {
                inst.note_on(96, 0.0);
            }
            stereo(&mut inst, secs(0.05), BLOCK_SIZE)
        };
        let (calm_l, calm_r) = play(false);
        let (l, r) = play(true);
        assert!(l != calm_l, "{name}: nothing was stolen");
        let ((calm_mid, calm_side), (mid, side)) = (steps(&calm_l, &calm_r), steps(&l, &r));
        eprintln!("{name}: largest step, mid {calm_mid:.5} -> {mid:.5}, side {calm_side:.5} -> {side:.5}");
        assert!(calm_side > 0.0, "{name}: no side to judge");
        assert!(mid < 1.5 * calm_mid, "{name}: the steal steps the middle, {mid:.5} against {calm_mid:.5}");
        assert!(side < 1.5 * calm_side, "{name}: the steal steps the side, {side:.5} against {calm_side:.5}");
    }
}

/// `spread` moved under a held chord of a `keys` or an `fm`: the notes that
/// sound keep their places (a note keeps its place until it ends), so the
/// side does not step; the next notes take the new ones.
#[test]
fn spread_moved_under_a_held_chord_does_not_step_the_side() {
    fn run<M: Module>(m: &mut M, set: impl Fn(&mut M, f32), render: impl Fn(&mut M, &mut [f32], &mut [f32])) {
        let block = |m: &mut M, n: usize| {
            let (mut l, mut r) = (Vec::new(), Vec::new());
            let (mut bl, mut br) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
            for _ in 0..n {
                render(m, &mut bl, &mut br);
                l.extend_from_slice(&bl);
                r.extend_from_slice(&br);
            }
            (l, r)
        };
        set(m, 0.2);
        for &n in &CHORD {
            m.note_on(n, 0.8);
        }
        let (l, r) = block(m, 200);
        let before = side(&l, &r);
        set(m, 0.8);
        let (l2, r2) = block(m, 200);
        let after = side(&l2, &r2);
        let usual = before[before.len() / 2..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let jump = (after[0] - before[before.len() - 1]).abs();
        assert!(usual > 0.0);
        assert!(jump <= 1.5 * usual, "the side jumps {jump:.5} when spread moves, against {usual:.5} a sample");
        // The held chord is as wide as it was...
        let (w0, w1) = (db(rms(&before[before.len() / 2..])), db(rms(&after[after.len() / 2..])));
        // (2 dB: the sound itself falls a decibel in the time. The new
        // spread on the held notes would be 12 dB.)
        assert!((w1 - w0).abs() < 2.0, "the held chord's side moved {:.1} dB", w1 - w0);
        // Taken away altogether, the same: the chord keeps its side until it ends.
        set(m, 0.0);
        let (l4, r4) = block(m, 200);
        let off = side(&l4, &r4);
        let jump = (off[0] - after[after.len() - 1]).abs();
        assert!(jump <= 1.5 * usual, "the side jumps {jump:.5} when spread goes to 0, against {usual:.5} a sample");
        let w3 = db(rms(&off[off.len() / 2..]));
        assert!(
            (w3 - w0).abs() < 2.0,
            "the held chord's side moved {:.1} dB with spread 0 ({w0:.1}, {w1:.1}, {w3:.1})",
            w3 - w0
        );
        set(m, 0.8);
        // ...and a chord struck now is wider: 0.8 against 0.2 is 12 dB.
        for &n in &CHORD {
            m.note_off(n);
        }
        block(m, 1500);
        for &n in &CHORD {
            m.note_on(n, 0.8);
        }
        let (l3, r3) = block(m, 200);
        let new = side(&l3, &r3);
        let w2 = db(rms(&new[new.len() / 2..]));
        assert!(w2 - w0 > 9.0, "the next chord's side is {:.1} dB over the first's", w2 - w0);
    }
    let mut keys = KeysModule::new();
    keys.set_param(KeysParam::ChorusMix, 0.0);
    keys.set_param(KeysParam::Release, 0.0);
    run(&mut keys, |m, s| m.set_param(KeysParam::Spread, s), |m, l, r| m.process_block_stereo(l, r));
    let mut fm = FmModule::new();
    run(&mut fm, |m, s| m.set_param(FmParam::Spread, s), |m, l, r| m.process_block_stereo(l, r));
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
