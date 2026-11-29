//! `analog`: two voices of one instrument are two voices.
//!
//! Without it two voices struck together on one note are the same samples,
//! a note is what the moment it is struck at makes it whichever voice plays
//! it, and nothing but the oscillators' pitch moves over time. With it each voice card has its
//! own tuning, cutoff, envelope times and level, each note its own start, and
//! cutoff, pulse width and level wander. These tests measure the sizes the
//! docs state (`core/src/analog.rs`), that they scale with the setting, that
//! 0 is the instrument as it was, and that a song is the same song every time
//! and whatever the block length.

use tatum_core::analog;
use tatum_core::dsl;
use tatum_core::graph::voice::Instrument;
use tatum_core::graph::GraphTemplate;
use tatum_core::modules::bass::{BassModule, BassParam};
use tatum_core::modules::fm::{FmModule, FmParam};
use tatum_core::modules::keys::{KeysModule, KeysParam};
use tatum_core::song_engine::SongEngine;
use tatum_core::{Module, BLOCK_SIZE, MAX_VOICES, SAMPLE_RATE};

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

fn secs(s: f32) -> usize {
    (s * SAMPLE_RATE) as usize
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len() as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn cents(f: f32, of: f32) -> f32 {
    1200.0 * (f / of).log2()
}

/// The frequency of the line of `x` nearest `near`, no further from it than
/// `reach` Hz: how fast its phase turns against a sine at `near`, between
/// windows half a window apart.
fn freq_near(x: &[f32], near: f32, reach: f32) -> f32 {
    let hop = ((0.4 / reach) * SAMPLE_RATE) as usize;
    let win = 2 * hop;
    let mut turns = 0.0f64;
    let mut hops = 0usize;
    let mut last: Option<f64> = None;
    let mut at = 0;
    while at + win <= x.len() {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x[at..at + win].iter().enumerate() {
            let w = std::f64::consts::TAU * near as f64 * (at + i) as f64 / SAMPLE_RATE as f64;
            let h = 1.0 - (std::f64::consts::TAU * i as f64 / win as f64).cos();
            re += v as f64 * h * w.cos();
            im -= v as f64 * h * w.sin();
        }
        let phase = im.atan2(re);
        if let Some(p) = last {
            let mut d = phase - p;
            while d > std::f64::consts::PI {
                d -= std::f64::consts::TAU;
            }
            while d < -std::f64::consts::PI {
                d += std::f64::consts::TAU;
            }
            turns += d;
            hops += 1;
        }
        last = Some(phase);
        at += hop;
    }
    assert!(hops > 0, "too short to measure");
    near + (turns / hops as f64 / std::f64::consts::TAU * SAMPLE_RATE as f64 / hop as f64) as f32
}

const A4: f32 = 440.0;

/// One held A4 from each of the instrument's eight cards, a card a note.
fn eight_notes(template: &GraphTemplate, held: f32) -> Vec<Vec<f32>> {
    let mut inst = Instrument::new(template.clone());
    (0..MAX_VOICES)
        .map(|_| {
            inst.note_on(69, 1.0);
            let x = run_by(&mut inst, secs(held), BLOCK_SIZE);
            inst.note_off(69);
            // Long enough for the release to end and the voice to be free.
            run_by(&mut inst, secs(0.3), BLOCK_SIZE);
            x
        })
        .collect()
}

fn sine(analog: &str) -> GraphTemplate {
    graph(&format!("{analog}\nosc sine(110) as a\na > adsr(0.005, 0.05, 1.0, 0.02) as amp\namp > out"))
}

fn tunings(analog: &str) -> Vec<f32> {
    eight_notes(&sine(analog), 2.0).iter().map(|x| cents(freq_near(&x[secs(0.1)..], A4, 12.0), A4)).collect()
}

fn span(v: &[f32]) -> f32 {
    v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min)
}

fn furthest(v: &[f32]) -> f32 {
    v.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

/// What the drift adds to a two-second mean of the pitch, at most: its
/// reach, 2.06 cents by itself and `1 + DRIFT_MORE * analog` times that.
fn drift_reach(a: f32) -> f32 {
    2.06 * (1.0 + analog::DRIFT_MORE * a)
}

#[test]
fn without_it_a_note_is_its_moments_whichever_voice_plays_it() {
    let t = sine("");
    assert_eq!(t.analog, 0.0);
    let notes = eight_notes(&t, 0.5);
    // Without it a note is what its moment makes it (where each oscillator
    // is on its drift goes by the clock and the note), and nothing of which
    // of the eight cards it falls on or how many notes came before: the same
    // note struck at that moment by an instrument that has played nothing
    // yet is the same samples.
    for k in [1usize, 5, 7] {
        let mut inst = Instrument::new(t.clone());
        run_by(&mut inst, k * (secs(0.5) + secs(0.3)), BLOCK_SIZE);
        inst.note_on(69, 1.0);
        let alone = run_by(&mut inst, secs(0.5), BLOCK_SIZE);
        assert!(alone == notes[k], "note {k} is not the note an instrument with no notes behind it plays then");
    }
    // Written as zero it is the same instrument, bit for bit.
    for zero in ["analog 0", "analog 0%"] {
        assert_eq!(eight_notes(&sine(zero), 0.5), notes, "`{zero}` is not the instrument without it");
    }
}

#[test]
fn the_voices_are_tuned_apart_by_what_the_docs_say() {
    let whole = analog::TUNE_VOICE_CENTS + analog::TUNE_OSC_CENTS;
    let full = tunings("analog 100%");
    eprintln!("cents off A4 at 100%: {full:.1?}");
    assert!(furthest(&full) <= whole + drift_reach(1.0), "a voice is further off than stated: {full:.1?}");
    // The eight cards are spread over the span, not bunched: the widest pair
    // is most of the 36 cents the two ends are apart.
    assert!(span(&full) >= 16.0, "eight voices within {:.1} cents of each other at 100%", span(&full));

    let kept = tunings("analog 25%");
    eprintln!("cents off A4 at 25%: {kept:.1?}");
    assert!(furthest(&kept) <= 0.25 * whole + drift_reach(0.25), "25% is further off than stated: {kept:.1?}");
    assert!(span(&kept) >= 3.0, "eight voices within {:.1} cents of each other at 25%", span(&kept));
    // In proportion: each card at 25% is a quarter of where it is at 100%,
    // give or take the drifts.
    for (k, f) in kept.iter().zip(&full) {
        assert!(
            (k - 0.25 * f).abs() <= drift_reach(0.25) + 0.25 * drift_reach(1.0),
            "{k:.2} cents at 25% against {f:.2} at 100%"
        );
    }
}

/// The same A4 struck once, and struck twice on the same sample: one voice,
/// and two voices that have the note, the moment and the velocity in common
/// and differ in nothing but which of the instrument's cards each is.
fn one_and_two_voices(template: &GraphTemplate) -> (Vec<f32>, Vec<f32>) {
    let play = |voices: usize| {
        let mut inst = Instrument::new(template.clone());
        for _ in 0..voices {
            inst.note_on(69, 1.0);
        }
        run_by(&mut inst, secs(0.5), BLOCK_SIZE)
    };
    (play(1), play(2))
}

#[test]
fn without_it_two_voices_struck_together_are_the_same_samples() {
    let (one, two) = one_and_two_voices(&sine(""));
    assert!(rms(&one) > 0.01, "the note is silent");
    // The second voice is the first again: together they are it twice over,
    // to the bit (a sum of two equal numbers is exact).
    let apart = one.iter().zip(&two).filter(|(a, b)| **b != 2.0 * **a).count();
    assert_eq!(apart, 0, "{apart} samples of two voices are not twice one voice's");
}

/// With it the second voice is another card: its own tuning, level and
/// start. What it adds to the first is no longer the first again. (Two notes
/// one after the other differ without `analog` as well, by where each finds
/// its drift, -2 dB apart: that was what this test compared, and it could
/// not fail.)
#[test]
fn with_it_two_voices_struck_together_are_two_voices() {
    let (one, two) = one_and_two_voices(&sine("analog 25%"));
    let second: Vec<f32> = two.iter().zip(&one).map(|(t, o)| t - o).collect();
    let diff: Vec<f32> = second.iter().zip(&one).map(|(s, o)| s - o).collect();
    let apart = db(rms(&diff)) - db(rms(&one));
    eprintln!("the second voice is {apart:.1} dB from the first at 25%");
    assert!(apart > -20.0, "the two voices are {apart:.1} dB apart");
    // And it is a voice as loud as the first, give or take the cards'
    // levels: not silence, and not something else.
    let level = db(rms(&second)) - db(rms(&one));
    assert!(level.abs() < 1.0, "the second voice is {level:+.1} dB against the first");
}

/// A filter rung by a click and left to ring: where it rings is its cutoff.
fn ring(analog: &str, kind: &str) -> GraphTemplate {
    graph(&format!("{analog}\nnoise as n\nn > adsr(0.001, 0.003, 0.0, 0.003) as click\nclick > {kind} as f\nf > out"))
}

fn cutoffs(analog: &str, kind: &str, at: f32) -> Vec<f32> {
    eight_notes(&ring(analog, kind), 0.25)
        .iter()
        .map(|x| {
            let tail = &x[secs(0.02)..secs(0.2)];
            assert!(rms(tail) > 1e-5, "{kind} does not ring: {}", rms(tail));
            100.0 * (freq_near(tail, at, 0.14 * at) / at - 1.0)
        })
        .collect()
}

#[test]
fn the_filters_open_at_different_places_by_what_the_docs_say() {
    let off = 100.0 * (2f32.powf(analog::CUTOFF_OCTAVES) - 1.0);
    let walk = 100.0 * (2f32.powf(analog::CUTOFF_WALK_OCTAVES) - 1.0);
    for (kind, at) in [("svf(1000hz, 1.12)", 1000.0)] {
        let none = cutoffs("", kind, at);
        assert!(furthest(&none) < 0.5, "{kind} does not ring at its cutoff: {none:.2?}");
        let full = cutoffs("analog 100%", kind, at);
        eprintln!("{kind}: % off its cutoff at 100%: {full:.1?}");
        assert!(furthest(&full) <= (off + walk) * 1.08, "a filter is further off than stated: {full:.1?}");
        assert!(span(&full) >= off, "eight filters within {:.1}% of each other at 100%", span(&full));
        let kept = cutoffs("analog 25%", kind, at);
        eprintln!("{kind}: % off its cutoff at 25%: {kept:.1?}");
        assert!(furthest(&kept) <= 0.25 * (off + walk) * 1.08, "25% is further off than stated: {kept:.1?}");
        assert!(span(&kept) >= 0.25 * off, "eight filters within {:.1}% of each other at 25%", span(&kept));
    }
}

#[test]
fn levels_and_envelope_times_differ_within_what_the_docs_say() {
    // Level: a held sine from each card.
    let notes = eight_notes(&sine("analog 100%"), 1.0);
    let plain = eight_notes(&sine(""), 1.0);
    let levels: Vec<f32> =
        notes.iter().map(|x| db(rms(&x[secs(0.2)..secs(0.9)])) - db(rms(&plain[0][secs(0.2)..secs(0.9)]))).collect();
    eprintln!("dB against the plain voice at 100%: {levels:.2?}");
    let most = analog::LEVEL_DB + analog::NOTE_DB + analog::LEVEL_WALK_DB;
    assert!(furthest(&levels) <= most + 0.05, "a voice is further off in level than stated: {levels:.2?}");
    assert!(span(&levels) >= 0.5, "eight voices within {:.2} dB of each other", span(&levels));

    // Times: how long a slow attack takes to reach half way.
    let slow = |analog: &str| {
        let t = graph(&format!("{analog}\nosc sine(110) as a\na > adsr(0.4, 0.05, 1.0, 0.02) as amp\namp > out"));
        eight_notes(&t, 1.5)
            .iter()
            .map(|x| {
                let top = x[secs(1.2)..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
                x.iter().position(|v| v.abs() >= 0.5 * top).unwrap() as f32 / SAMPLE_RATE
            })
            .collect::<Vec<f32>>()
    };
    let plain = slow("")[0];
    let times: Vec<f32> = slow("analog 100%").iter().map(|t| 100.0 * (t / plain - 1.0)).collect();
    eprintln!("% longer attack than the plain voice at 100%: {times:.1?}");
    let most = 100.0 * ((1.0 + analog::ENV_VOICE) * (1.0 + analog::ENV_NOTE) - 1.0);
    assert!(furthest(&times) <= most + 1.5, "an attack is further off than stated: {times:.1?}");
    assert!(span(&times) >= 100.0 * analog::ENV_VOICE, "eight attacks within {:.1}% of each other", span(&times));
}

#[test]
fn a_pulse_s_width_wanders_and_a_drum_is_left_alone() {
    // A pulse's second harmonic is sin(2 pi d): none at a width of exactly
    // one half, some as soon as it leaves it.
    let pulse = |analog: &str| {
        let t = graph(&format!(
            "{analog}\nosc pulse(110, width=0.5) as a\na > adsr(0.005, 0.05, 1.0, 0.02) as amp\namp > out"
        ));
        let mut inst = Instrument::new(t);
        inst.note_on(45, 1.0);
        run_by(&mut inst, secs(4.0), BLOCK_SIZE)
    };
    let second = |x: &[f32]| {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let w = std::f64::consts::TAU * 220.0 * i as f64 / SAMPLE_RATE as f64;
            re += v as f64 * w.cos();
            im += v as f64 * w.sin();
        }
        ((re * re + im * im).sqrt() / x.len() as f64) as f32
    };
    let still: f32 = pulse("").chunks(secs(0.5)).map(second).fold(0.0, f32::max);
    let moving: f32 = pulse("analog 100%").chunks(secs(0.5)).map(second).fold(0.0, f32::max);
    assert!(db(moving) - db(still) > 12.0, "the width does not move: {:.1} dB", db(moving) - db(still));

    // The drum nodes, a swept oscillator and a fixed one play the same hit
    // whatever `analog` says, but for the voice's level.
    for body in [
        "kick() as k\nk > out",
        "hat() as h\nh > out",
        "snare() as s\ns > out",
        "clap() as c\nc > out",
        "fixosc sine(55) as a\na > adsr(0.001, 0.2, 1.0, 0.05) as amp\namp > out",
    ] {
        let hit = |analog: &str| {
            let mut inst = Instrument::new(graph(&format!("{analog}\n{body}")));
            inst.note_on(36, 1.0);
            run_by(&mut inst, secs(1.0), BLOCK_SIZE)
        };
        let (plain, loose) = (hit(""), hit("analog 100%"));
        // The same wave at another level: one gain brings them together, but
        // for what the level wanders while the hit lasts.
        let gain = rms(&loose) / rms(&plain);
        let most = analog::LEVEL_DB + analog::NOTE_DB + analog::LEVEL_WALK_DB;
        assert!(db(gain).abs() <= most, "{body}: {:.2} dB", db(gain));
        if body.starts_with("fixosc") {
            // Its envelope is a few percent longer or shorter: the pitch is not.
            let f = |x: &[f32]| freq_near(&x[secs(0.05)..secs(0.95)], 55.0, 3.0);
            assert!(cents(f(&loose), f(&plain)).abs() < 0.5, "a fixed oscillator moved");
            continue;
        }
        let diff: Vec<f32> = plain.iter().zip(&loose).map(|(p, l)| l - p * gain).collect();
        assert!(db(rms(&diff)) - db(rms(&plain)) < -30.0, "{body} changed: {:.1} dB", db(rms(&diff)) - db(rms(&plain)));
    }
}

#[test]
fn an_fm_pair_keeps_its_ratio_and_its_phase() {
    // A modulator a few cents off its carrier, or starting anywhere in its
    // cycle, is another timbre: the two are tuned as one and start together.
    let t = graph(
        "analog 100%\nosc sine(110) as c\nosc sine(110, pitch=12) as m\nm > gain(0.4) > c.fm\nc > adsr(0.005, 0.05, 1.0, 0.02) as amp\namp > out",
    );
    assert_eq!(t.locked_mask.count_ones(), 3, "carrier, modulator and the gain between them");
    // Each of the eight notes is the plain note at the card's tuning: the
    // spectrum's shape is one and the same. Carrier against first sideband.
    let line = |x: &[f32], hz: f32| {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let w = std::f64::consts::TAU * hz as f64 * i as f64 / SAMPLE_RATE as f64;
            let h = 1.0 - (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
            re += v as f64 * h * w.cos();
            im += v as f64 * h * w.sin();
        }
        (re * re + im * im).sqrt() as f32
    };
    let shapes: Vec<f32> = eight_notes(&t, 0.6)
        .iter()
        .map(|x| {
            let x = &x[secs(0.1)..secs(0.5)];
            let f = freq_near(x, A4, 12.0);
            db(line(x, 3.0 * f)) - db(line(x, f))
        })
        .collect();
    assert!(span(&shapes) < 0.5, "the timbre differs from voice to voice: {shapes:.2?}");
}

fn chord(template: &GraphTemplate, block: usize) -> Vec<f32> {
    let mut inst = Instrument::new(template.clone());
    for n in [57, 60, 64] {
        inst.note_on(n, 0.9);
    }
    let mut x = run_by(&mut inst, secs(1.0), block);
    for n in [57, 60, 64] {
        inst.note_off(n);
    }
    inst.note_on(69, 0.7);
    x.extend(run_by(&mut inst, secs(0.7), block));
    x
}

const PAD: &str = "analog 60%\nosc saw(110) as a\nosc pulse(110, width=0.4, pitch=0.1) as b\na > mix\nb > mix\nmix > lowpass(1800hz, 0.3, edepth=1500, ea=0.01, ed=0.3) as lp\nlp > svf(4000hz, 0.2) as s\ns > adsr(0.02, 0.2, 0.8, 0.3) as amp\namp > out";

#[test]
fn the_same_every_time_and_whatever_the_block_length() {
    let t = graph(PAD);
    let whole = chord(&t, BLOCK_SIZE);
    assert!(rms(&whole) > 0.01);
    assert_eq!(chord(&t, BLOCK_SIZE), whole, "two runs differ");
    for block in [1, 7, 64, 100] {
        assert!(chord(&t, block) == whole, "blocks of {block} play other samples than blocks of {BLOCK_SIZE}");
    }
    // Another instrument, written alike, is not out of tune the same way.
    let other = {
        let src = format!(
            "tempo 120\ninstrument j {{\n{PAD}\n}}\npattern p {{ C3 }}\ntrack t {{ play p using j out > master }}\n"
        );
        let song = dsl::compiler::compile(&dsl::parse(&src).unwrap()).unwrap();
        song.instruments[0].as_graph().unwrap().clone()
    };
    assert!(chord(&other, BLOCK_SIZE) != whole, "two instruments share their cards");
}

#[test]
fn the_setting_is_a_share_and_says_so() {
    let bad = |line: &str| {
        let src = format!("tempo 120\ninstrument i {{\n{line}\nosc sine(110) as a\na > out\n}}\npattern p {{ C3 }}\ntrack t {{ play p using i out > master }}\n");
        dsl::parse(&src).err().map(|e| format!("{e:?}")).unwrap_or_default()
    };
    assert!(bad("analog 150%").contains("outside 0%..100%"), "{}", bad("analog 150%"));
    assert!(bad("analog 20hz").contains("is a share"), "{}", bad("analog 20hz"));
    assert_eq!(sine("analog 25%").analog, 0.25);
    assert_eq!(sine("analog 0.6").analog, 0.6);
    // A node may still be called `analog`.
    let t = graph("osc sine(110) as analog\nanalog > out");
    assert_eq!(t.analog, 0.0);
}

// ── The modules ──

fn keys(a: f32) -> KeysModule {
    let mut m = KeysModule::new();
    m.set_param(KeysParam::Detune, 0.0);
    m.set_param(KeysParam::ChorusMix, 0.0);
    m.set_param(KeysParam::Attack, 0.0);
    m.set_param(KeysParam::Sustain, 1.0);
    m.set_param(KeysParam::Release, 0.0);
    m.set_param(KeysParam::Cutoff, 0.35);
    m.set_param(KeysParam::Analog, a);
    m
}

fn render<M: Module>(m: &mut M, samples: usize, block: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(samples);
    let mut buf = [0.0f32; BLOCK_SIZE];
    while out.len() < samples {
        let n = (samples - out.len()).min(block);
        m.process_block(&mut buf[..n]);
        out.extend_from_slice(&buf[..n]);
    }
    out
}

/// A4 on voice `k` of a `keys`, alone: the voices before it are taken, and
/// silent.
fn keys_voice(a: f32, k: usize) -> Vec<f32> {
    let mut m = keys(a);
    for v in m.voices[..k].iter_mut() {
        v.active = true;
    }
    m.note_on(69, 1.0);
    render(&mut m, secs(2.0), BLOCK_SIZE)
}

#[test]
fn keys_voices_are_tuned_apart_and_zero_is_the_module_as_it_was() {
    let tuning = |a: f32| -> Vec<f32> {
        (0..MAX_VOICES).map(|k| cents(freq_near(&keys_voice(a, k)[secs(0.1)..], A4, 12.0), A4)).collect()
    };
    let whole = analog::TUNE_VOICE_CENTS + analog::TUNE_OSC_CENTS;
    let none = tuning(0.0);
    // Its own drift, 2 cents, is all that moves a voice without analog.
    assert!(furthest(&none) <= 2.1, "{none:.2?}");
    let full = tuning(1.0);
    eprintln!("keys, cents off A4 at 100%: {full:.1?}");
    assert!(furthest(&full) <= whole + drift_reach(1.0), "{full:.1?}");
    assert!(span(&full) >= 16.0, "eight voices within {:.1} cents", span(&full));
    let kept = tuning(0.25);
    eprintln!("keys, cents off A4 at 25%: {kept:.1?}");
    assert!(furthest(&kept) <= 0.25 * whole + drift_reach(0.25), "{kept:.1?}");
    assert!(span(&kept) >= 3.0, "eight voices within {:.1} cents", span(&kept));

    // Never set, set to 0, and set and taken away again: the same samples.
    let play = |m: &mut KeysModule| {
        for n in [57, 60, 64, 67] {
            m.note_on(n, 0.8);
        }
        let mut x = render(m, secs(0.5), BLOCK_SIZE);
        m.note_off(60);
        m.note_on(72, 0.8);
        x.extend(render(m, secs(0.5), BLOCK_SIZE));
        x
    };
    let plain = play(&mut KeysModule::new());
    let mut zero = KeysModule::new();
    zero.set_param(KeysParam::Analog, 0.0);
    assert!(play(&mut zero) == plain, "analog 0 is not the module as it was");
    let mut back = KeysModule::new();
    back.set_param(KeysParam::Analog, 0.7);
    back.set_param(KeysParam::Analog, 0.0);
    assert!(play(&mut back) == plain, "analog taken away again leaves something behind");
    let mut on = KeysModule::new();
    on.set_param(KeysParam::Analog, 0.25);
    let loose = play(&mut on);
    assert!(loose != plain);
    // And it is the same every time, whatever the block length.
    for block in [1, 50] {
        let mut m = KeysModule::new();
        m.set_param(KeysParam::Analog, 0.25);
        for n in [57, 60, 64, 67] {
            m.note_on(n, 0.8);
        }
        let mut x = render(&mut m, secs(0.5), block);
        m.note_off(60);
        m.note_on(72, 0.8);
        x.extend(render(&mut m, secs(0.5), block));
        assert!(x == loose, "keys in blocks of {block} plays other samples");
    }
}

#[test]
fn fm_voices_differ_by_little_and_zero_is_the_module_as_it_was() {
    // Sines, one a voice, a fourth apart: each read on its own in the chord.
    let notes: [u8; MAX_VOICES] = [48, 53, 58, 63, 68, 73, 78, 83];
    let fm = |a: Option<f32>| {
        let mut m = FmModule::new();
        m.set_param(FmParam::Algorithm, 3.0 / 7.0);
        m.set_ratios([1.0; 4]);
        for op in 0..4 {
            m.set_op_envelope(op, 0.005, 0.05, 1.0, 0.05);
        }
        if let Some(a) = a {
            m.set_param(FmParam::Analog, a);
        }
        m
    };
    let play = |m: &mut FmModule, block: usize| {
        for n in notes {
            m.note_on(n, 0.8);
        }
        render(m, secs(2.0), block)
    };
    let plain = play(&mut fm(None), BLOCK_SIZE);
    assert!(play(&mut fm(Some(0.0)), BLOCK_SIZE) == plain, "analog 0 is not the module as it was");
    let mut back = fm(Some(0.8));
    back.set_param(FmParam::Analog, 0.0);
    assert!(play(&mut back, BLOCK_SIZE) == plain, "analog taken away again leaves something behind");

    let loose = play(&mut fm(Some(1.0)), BLOCK_SIZE);
    assert!(play(&mut fm(Some(1.0)), 33) == loose, "fm in blocks of 33 plays other samples");
    let tuning = |x: &[f32]| -> Vec<f32> {
        notes
            .iter()
            .map(|&n| {
                let f = 440.0 * 2f32.powf((n as f32 - 69.0) / 12.0);
                cents(freq_near(&x[secs(0.1)..], f, 5.0), f)
            })
            .collect()
    };
    assert!(furthest(&tuning(&plain)) < 0.3, "{:.2?}", tuning(&plain));
    let off = tuning(&loose);
    eprintln!("fm, cents off the note at 100%: {off:.2?}");
    let most = analog::FM_TUNE_CENTS + analog::FM_OP_CENTS;
    assert!(furthest(&off) <= most + 0.3, "{off:.2?}");
    assert!(span(&off) >= analog::FM_TUNE_CENTS, "eight voices within {:.2} cents", span(&off));
}

#[test]
fn bass_moves_and_zero_is_the_module_as_it_was() {
    let play = |m: &mut BassModule, block: usize| {
        let mut x = Vec::new();
        for n in [33, 33, 45, 36] {
            m.note_on(n, 0.9);
            x.extend(render(m, secs(0.4), block));
            m.note_off(n);
            x.extend(render(m, secs(0.3), block));
        }
        x
    };
    let plain = play(&mut BassModule::new(), BLOCK_SIZE);
    let mut zero = BassModule::new();
    zero.set_param(BassParam::Analog, 0.0);
    assert!(play(&mut zero, BLOCK_SIZE) == plain, "analog 0 is not the module as it was");
    let mut back = BassModule::new();
    back.set_param(BassParam::Analog, 0.5);
    back.set_param(BassParam::Analog, 0.0);
    assert!(play(&mut back, BLOCK_SIZE) == plain, "analog taken away again leaves something behind");

    let on = |a: f32| {
        let mut m = BassModule::new();
        m.set_param(BassParam::Analog, a);
        m
    };
    let loose = play(&mut on(1.0), BLOCK_SIZE);
    assert!(loose != plain);
    // Still the same line at the same level: within what the level may move.
    let most = analog::NOTE_DB + analog::LEVEL_WALK_DB;
    assert!((db(rms(&loose)) - db(rms(&plain))).abs() <= most, "{:.2} dB", db(rms(&loose)) - db(rms(&plain)));
    // Whatever the block length. (The bass takes its resonance once a block,
    // which with nothing moving it is the same number every block.)
    assert!(play(&mut on(1.0), 31) == loose, "bass in blocks of 31 plays other samples");
}

/// A2 through `filter` after a saw, with a resonance lock (or none) staged
/// on the note: its level over 0.8 s.
fn locked(analog: &str, filter: &str, lock: Option<f32>) -> f32 {
    let t = graph(&format!(
        "{analog}\nosc saw(110) as a\na > {filter} as f\nf > adsr(0.001, 0.2, 1.0, 0.05) as amp\namp > out"
    ));
    let mut inst = Instrument::new(t);
    inst.stage_plock(None, None, lock);
    inst.note_on(45, 1.0);
    db(rms(&run_by(&mut inst, secs(0.8), BLOCK_SIZE)))
}

/// A step's `res=` lock is the same lock with `analog` as without: it
/// reaches the filters that have an envelope of their own and no other, and
/// it is the value written, not pulled down to 0.95.
#[test]
fn a_resonance_lock_is_the_same_lock_with_analog_as_without() {
    // What 1% of `analog` may do to a level by itself: 0.03 dB measured. (A lock of 1 pulled down to 0.95 is 0.10 to 0.19 dB.)
    const NEAR: f32 = 0.08;
    for kind in ["ladder", "svf", "lowpass"] {
        // No envelope on the filter: a lock does not reach it.
        let still = format!("{kind}(900hz, 0.3)");
        let plain = locked("", &still, None);
        assert_eq!(locked("", &still, Some(0.95)), plain, "{kind}: a lock reached a filter with no envelope");
        let loose = locked("analog 1%", &still, None);
        let loose_locked = locked("analog 1%", &still, Some(0.95));
        eprintln!("{kind}, no envelope: plain {plain:.2} dB, analog 1% {loose:.2}, analog 1% + lock {loose_locked:.2}");
        assert!((loose - plain).abs() < NEAR, "{kind}: analog 1% alone moves the level {:.2} dB", loose - plain);
        assert!(
            (loose_locked - loose).abs() < 0.01,
            "{kind}: with analog the lock reaches a filter with no envelope ({:.2} dB)",
            loose_locked - loose
        );

        // An envelope on it: the lock reaches it, at the value written.
        let swept = format!("{kind}(900hz, 0.3, edepth=1500, ed=0.3)");
        for lock in [0.6, 0.95, 1.0] {
            let (without, with) = (locked("", &swept, Some(lock)), locked("analog 1%", &swept, Some(lock)));
            eprintln!("{kind}, envelope, lock {lock}: without {without:.2} dB, analog 1% {with:.2}");
            assert!((with - without).abs() < NEAR, "{kind}, lock {lock}: {:.2} dB apart", with - without);
        }
    }
    // Two filters, one with an envelope: the lock lands on that one only.
    let two = "ladder(900hz, 0.3, edepth=1500, ed=0.3) as first\nfirst > svf(3000hz, 0.2)";
    let (without, with) = (locked("", two, Some(0.9)), locked("analog 1%", two, Some(0.9)));
    assert!((with - without).abs() < NEAR, "two filters: {:.2} dB apart", with - without);
}

/// `analog` sent again with the value it has (what an automation or a knob
/// does every block) is nothing: the walks carry on.
#[test]
fn sending_analog_again_changes_nothing() {
    let n = secs(2.0);
    let keys_run = |resend: bool| {
        let mut m = keys(0.6);
        for note in [57, 60, 64] {
            m.note_on(note, 0.8);
        }
        let mut out = Vec::new();
        let mut buf = [0.0f32; BLOCK_SIZE];
        while out.len() < n {
            if resend {
                m.set_param(KeysParam::Analog, 0.6);
            }
            m.process_block(&mut buf);
            out.extend_from_slice(&buf);
        }
        out
    };
    assert!(keys_run(true) == keys_run(false), "keys: analog re-sent every block is another sound");
    let bass_run = |resend: bool| {
        let mut m = BassModule::new();
        m.set_param(BassParam::Analog, 0.6);
        m.note_on(33, 0.9);
        let mut out = Vec::new();
        let mut buf = [0.0f32; BLOCK_SIZE];
        while out.len() < n {
            if resend {
                m.set_param(BassParam::Analog, 0.6);
            }
            m.process_block(&mut buf);
            out.extend_from_slice(&buf);
        }
        out
    };
    assert!(bass_run(true) == bass_run(false), "bass: analog re-sent every block is another sound");
}

/// A `bass` with `analog` replays the same samples after a reset: the cutoff
/// starts where its walk starts, not where the last run left it.
#[test]
fn a_bass_with_analog_replays_the_same_after_a_reset() {
    let mut m = BassModule::new();
    m.set_param(BassParam::Analog, 0.4);
    let mut play = |m: &mut BassModule| {
        m.note_on(33, 0.9);
        render(m, secs(0.5), BLOCK_SIZE)
    };
    let first = play(&mut m);
    Module::reset(&mut m);
    assert!(play(&mut m) == first, "the second run is not the first");
}

/// Every instrument and module of `source` with `analog 0` written into it.
fn with_analog_zero(source: &str) -> String {
    let mut out = String::new();
    for line in source.lines() {
        out.push_str(line);
        out.push('\n');
        let t = line.trim_start();
        let module = ["module keys ", "module bass ", "module fm "].iter().any(|m| t.starts_with(m));
        if (t.starts_with("instrument ") || module) && t.trim_end().ends_with('{') {
            out.push_str("  analog 0\n");
        }
    }
    out
}

#[test]
fn songs_with_analog_zero_written_everywhere_render_the_same_bytes() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../");
    let mut tried = 0;
    for song in [
        "examples/dub_techno.synth",
        "examples/dark_techno.synth",
        "examples/oberheim_dark.synth",
        "examples/liquid_dnb.synth",
        "examples/acid_arp.synth",
        "examples/fm_madness.synth",
        "examples/chillwave_dream.synth",
    ] {
        let Ok(text) = std::fs::read_to_string(format!("{root}{song}")) else { continue };
        let zero = with_analog_zero(&text);
        assert!(zero.matches("analog 0").count() > 0, "{song}: nothing to write analog into");
        let mut plain = SongEngine::from_source(&text).unwrap_or_else(|e| panic!("{song}: {e}"));
        let mut loose = SongEngine::from_source(&zero).unwrap_or_else(|e| panic!("{song} with analog 0: {e}"));
        let (pl, pr) = plain.render(8);
        let (ll, lr) = loose.render(8);
        assert!(pl == ll && pr == lr, "{song}: `analog 0` changes the render");
        assert!(rms(&pl) > 1e-4, "{song} rendered silence");
        tried += 1;
    }
    assert!(tried >= 5, "only {tried} of the songs were found");
}

#[test]
fn a_song_with_analog_is_the_same_song_every_time() {
    let src = r#"
tempo 118
module keys pad { analog 40%  attack 80ms  release 600ms }
module bass sub { analog 40% }
module fm bell { analog 40%  algorithm additive }
instrument lead {
  analog 40%
  osc saw(110) as a
  osc pulse(110, width=0.35, pitch=-0.08) as b
  a > mix
  b > mix
  mix > lowpass(2400hz, 0.3, edepth=1500, ea=0.01, ed=0.25) as lp
  lp > adsr(0.01, 0.2, 0.7, 0.3) as amp
  amp > out
}
pattern chords { [A3 C4 E4] ...  ...  [F3 A3 C4] ...  ... }
pattern line { A1 . A1 A2  . A1 . C2  A1 . A1 A2  . G1 . E1 }
pattern tune { E5 . G5 . A5 . . C6  B5 . G5 . E5 . . . }
track k { play chords using pad level 0.5 }
track b { play line using sub level 0.6 }
track f { play tune using bell level 0.4 }
track l { play tune using lead level 0.3 }
"#;
    let mut a = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}"));
    let mut b = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}"));
    let (al, ar) = a.render(4);
    let (bl, br) = b.render(4);
    assert!(rms(&al) > 1e-3);
    assert!(al == bl && ar == br, "two renders of one song differ");
    // And it is not the song without it.
    let mut plain = SongEngine::from_source(&src.replace("analog 40%", "")).unwrap();
    assert!(plain.render(4).0 != al);
}
