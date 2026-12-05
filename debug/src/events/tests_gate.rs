//! The isolation gate and the rules a line of `--against` has to pass,
//! on the third review's cases: mixtures the estimators are not robust
//! on, where the tool now says less; and clean, isolated events, where it
//! has to go on saying everything.

use super::inside::Fig;
use super::tests::{advice_of, at, held, held_saw, ping, pink, run, saw, val, whys, Noise};
use super::*;
use std::f32::consts::{PI, TAU};

/// The figures the gate holds, of one event.
fn gated(e: &Event) -> Vec<(&'static str, Fig)> {
    let mut e = e.clone();
    gate::NEEDS.iter().map(|n| (n.key, *e.inside.fig_mut(n.key).unwrap())).collect()
}

fn why(e: &Event, key: &str) -> String {
    e.inside.detail(key).unwrap_or_default().to_string()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// `x` brought to `db` against a ping of amplitude 0.3 (0.212 rms).
fn at_level(mut x: Vec<f32>, db: f32) -> Vec<f32> {
    let k = 0.212 * 10f32.powf(db / 20.0) / rms(&x).max(1e-12);
    for v in x.iter_mut() {
        *v *= k;
    }
    x
}

fn add(a: &mut [f32], b: &[f32]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x += y;
    }
}

/// The review's one-property files: seven events at uneven times.
const GAPS: [f32; 7] = [0.0, 0.83, 2.0, 2.94, 4.25, 4.96, 6.02];

/// Seven events of `env(t) * osc(t)`, 0.65 s each, with `extra` at each.
fn seven(env: impl Fn(f32) -> f32, osc: impl Fn(f32) -> f32, extra: impl Fn(&mut [f32], usize, usize)) -> Vec<f32> {
    let mut x = vec![0.0f32; at(0.6 + GAPS[6] + 0.65 + 0.9)];
    for (k, gap) in GAPS.iter().enumerate() {
        let s = at(0.6 + gap);
        for i in 0..at(0.65) {
            let t = i as f32 / SR;
            x[s + i] += env(t) * osc(t);
        }
        extra(&mut x, s, k);
    }
    x
}

fn no_extra(_: &mut [f32], _: usize, _: usize) {}

/// A straight rise over `attack` s, then exp(-t / tau), at `amp`.
fn env(tau: f32, attack: f32, amp: f32) -> impl Fn(f32) -> f32 {
    move |t| amp * (t / attack).min(1.0) * (-t / tau).exp()
}

fn sine(hz: f32, h2: f32, h3: f32) -> impl Fn(f32) -> f32 {
    move |t| (TAU * hz * t).sin() + h2 * (TAU * 2.0 * hz * t).sin() + h3 * (TAU * 3.0 * hz * t).sin()
}

/// Six events a second apart, each a little off the grid (the review's
/// `evfile`): 0.60, 1.674, 2.748, 3.637, 4.711, 5.60 s.
fn six(wave: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut x = vec![0.0f32; at(7.4)];
    for k in 0..6 {
        let s = at(0.6 + k as f32 + 0.037 * ((k * 7) % 5) as f32);
        for i in 0..at(0.9) {
            x[s + i] += wave(i as f32 / SR);
        }
    }
    x
}

/// A plucked string (Karplus-Strong): a delay line of `n` samples, each
/// round trip averaged with its neighbour and scaled by `rho`.
fn pluck(count: usize, gap: f32, n: usize, rho: f32) -> Vec<f32> {
    let mut x = vec![0.0f32; at(0.5 + count as f32 * gap)];
    for k in 0..count {
        let mut y: Vec<f32> = (0..n)
            .map(|i| {
                let u = i as f32 / n as f32;
                0.5 * (if u < 0.3 { u / 0.3 } else { (1.0 - u) / 0.7 }) * 2.0 - 0.5
            })
            .collect();
        let mean = y.iter().sum::<f32>() / n as f32;
        y.iter_mut().for_each(|v| *v -= mean);
        let len = at(gap * 0.97);
        y.resize(len, 0.0);
        for i in n + 1..len {
            y[i] = rho * 0.5 * (y[i - n] + y[i - n - 1]);
        }
        let s = at(0.5 + k as f32 * gap);
        add(&mut x[s..], &y);
    }
    x
}

/// The pluck's pitch and its first partial's decay, dB/ms.
fn pluck_truth(n: usize, rho: f32) -> (f32, f32) {
    let f0 = SR / (n as f32 + 0.5);
    (f0, -20.0 * (rho * (PI * f0 / SR).cos()).log10() * f0 / 1000.0)
}

/// A tom: a sine that falls from `end + drop` to `end` Hz with a time
/// constant of 30 ms, its level with one of 120 ms. Six, 0.9 s apart.
fn toms(end: f32, drop: f32, bed: Option<&[f32]>) -> Vec<f32> {
    let len = at(0.6 + 6.0 * 0.9 + 0.3);
    let mut x = bed.map_or(vec![0.0f32; len], |b| b[..len].to_vec());
    for k in 0..6 {
        let s = at(0.6 + k as f32 * 0.9 + 0.013 * k as f32);
        let mut phase = 0.0f64;
        for i in 0..at(0.81) {
            let t = i as f32 / SR;
            phase += ((end + drop * (-t / 0.03).exp()) / SR) as f64;
            x[s + i] += 0.5 * (t / 0.001).min(1.0) * (-t / 0.12).exp() * (std::f64::consts::TAU * phase).sin() as f32;
        }
    }
    x
}

/// A pad of three saws (110, 138.59, 164.81 Hz, harmonics to 4 kHz).
fn pad(seconds: f32) -> Vec<f32> {
    let mut x = vec![0.0f32; at(seconds)];
    for (j, f) in [110.0f32, 138.59, 164.81].iter().enumerate() {
        let y = held_saw(*f, seconds, 4000.0, 0.3, None);
        // Each a little later, so their phases are not one.
        add(&mut x[j * 37..], &y);
    }
    x
}

/// Hats: noise falling with `tau` s through a two-pole resonator at 8 kHz,
/// Q 3; 16 of them 250 ms apart, over a held 55 Hz saw.
fn hats(tau: f32, seed: u32) -> Vec<f32> {
    let len = at(0.5 + 16.0 * 0.25 + 0.5);
    let mut n = Noise(seed);
    let mut src = vec![0.0f32; len];
    for k in 0..16 {
        let s = at(0.5 + k as f32 * 0.25);
        for i in 0..at(0.225) {
            src[s + i] += (-(i as f32 / SR) / tau).exp() * n.next();
        }
    }
    let r = (-PI * 8000.0 / 3.0 / SR).exp();
    let c = 2.0 * r * (TAU * 8000.0 / SR).cos();
    let (mut y1, mut y2) = (0.0f32, 0.0f32);
    let mut out: Vec<f32> = src
        .iter()
        .map(|v| {
            let y = v * (1.0 - r) + c * y1 - r * r * y2;
            (y2, y1) = (y1, y);
            y
        })
        .collect();
    let top = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    out.iter_mut().for_each(|v| *v *= 0.4 / top);
    for (i, v) in out.iter_mut().enumerate() {
        let t = i as f32 / SR;
        *v += (1..=36).map(|k| 0.25 / k as f32 * (TAU * (55.0 * k as f32 * t).fract()).sin()).sum::<f32>();
    }
    out
}

fn no_line(lines: &[String], words: &[&str]) {
    for l in lines {
        for w in words {
            assert!(!l.contains(w), "a line with `{w}`: {lines:#?}");
        }
    }
}

/// The words of causes the tool cannot tell apart: no line may guess one.
const CAUSES: [&str; 12] = [
    "filter",
    "envelope",
    "reverb",
    "delay send",
    "`resonance`",
    "exciter",
    "bring the part",
    "take the part",
    "a delay at that time",
    "cutoff",
    "drive",
    "nois",
];

// ── clean, isolated events keep their values ──

#[test]
fn isolated_events_keep_every_figure_as_a_value() {
    // A 1 kHz partial that rises in 5 ms and falls with tau 40 ms, a 2nd
    // harmonic 20 dB down and a 3rd 30 dB down with it; then the same with
    // a slower stage 26 dB under the first (tau 300 ms); then with 6 ms of
    // noise at its start. Between them they have everything a gated figure
    // can be a value of, and each figure has to be one where it is there.
    let make = |second: f32, burst: f32| {
        let mut x = vec![0.0f32; at(0.7 + 4.0 * 3.0)];
        for j in 0..4 {
            let s = at(0.7 + 3.0 * j as f32);
            let mut n = Noise(500 + j as u32);
            for i in 0..at(2.6) {
                let t = i as f32 / SR;
                let e = 0.3 * (t / 0.005).min(1.0) * ((1.0 - second) * (-t / 0.04).exp() + second * (-t / 0.3).exp());
                x[s + i] += e * sine(1000.0, 0.1, 0.0316)(t);
                if t < 0.006 {
                    x[s + i] += 0.3 * burst * n.next();
                }
            }
        }
        run(x)
    };
    let mut seen: Vec<&str> = Vec::new();
    let one_stage: &[&str] = &[
        "t20_ms",
        "t40_ms",
        "length_ms",
        "decay_db_ms",
        "decay_r2",
        "ring_q",
        "whole_decay_db_ms",
        "start_hz",
        "end_hz",
        "bend_st",
        "bandwidth_hz",
        "q",
        "tonal_db",
        "h2_db",
        "h3_db",
        "centroid_hz",
        "centroid_move_st",
    ];
    let two_stage: &[&str] =
        &["stage2_db", "stage2_decay_db_ms", "tail_db", "decay_db_ms", "t20_ms", "start_hz", "h2_db"];
    let with_burst: &[&str] = &["burst_db", "decay_db_ms", "t20_ms", "start_hz", "q"];
    for (name, r, values) in [
        ("one stage", make(0.0, 0.0), one_stage),
        ("two stages", make(0.05, 0.0), two_stage),
        ("burst", make(0.0, 0.5), with_burst),
    ] {
        assert_eq!(r.events.len(), 4, "{name}: {}", whys(&r));
        for e in &r.events {
            for (key, f) in gated(e) {
                // The gate refuses nothing on an event that is alone.
                assert!(
                    !matches!(f, Fig::No(w) if gate::is_gate_reason(w)),
                    "{name}: {key} at {:.2} s: {f:?} {}",
                    e.start_s,
                    why(e, key)
                );
                if values.contains(&key) {
                    assert!(matches!(f, Fig::Value(_)), "{name}: {key} at {:.2} s: {f:?}\n{}", e.start_s, whys(&r));
                }
            }
            assert!(e.inside.refused.is_empty(), "{name}: {}", whys(&r));
            // And they are the truth.
            let x = &e.inside;
            assert!((val(x.decay_db_ms, "decay") / (8.686 / 40.0) - 1.0).abs() < 0.03, "{name}: {:?}", x.decay_db_ms);
            assert!((val(x.start, "start") / 1000.0 - 1.0).abs() < 0.015, "{name}: {:?}", x.start);
            assert!((val(x.h2_db, "h2") + 20.0).abs() < 1.5, "{name}: {:?}", x.h2_db);
            if name == "one stage" {
                assert!((val(x.whole_decay_db_ms, "whole") / (8.686 / 40.0) - 1.0).abs() < 0.03);
                assert!((val(x.h3_db, "h3") + 30.0).abs() < 2.0, "{:?}", x.h3_db);
                assert!((val(x.q, "Q") / (PI * 1000.0 * 0.04) - 1.0).abs() < 0.1, "{:?}", x.q);
                assert!((val(x.ring_q, "ring Q") / (PI * 1000.0 * 0.04) - 1.0).abs() < 0.03, "{:?}", x.ring_q);
                assert!((val(x.t20_ms, "t20") / (40.0 * 10f32.ln()) - 1.0).abs() < 0.05, "{:?}", x.t20_ms);
            }
            if name == "two stages" {
                assert!((val(x.stage2_db, "stage 2") + 25.6).abs() < 2.0, "{:?}", x.stage2_db);
                assert!((val(x.stage2_decay_db_ms, "stage 2 rate") / (8.686 / 300.0) - 1.0).abs() < 0.05);
            }
            if name == "burst" {
                assert!(val(x.burst_db, "burst") > -20.0, "{:?}", x.burst_db);
            }
        }
        seen.extend(values);
    }
    for need in gate::NEEDS {
        assert!(seen.contains(&need.key), "{} is a value on no isolated event", need.key);
    }

    // The review's clean cases, each with every gated figure as a value or
    // as the bound that is the truth of it (a dry event has no tail, a
    // sine no harmonic, an event with nothing above it no burst): never
    // "not measurable".
    let (f0, decay) = pluck_truth(200, 0.985);
    let bell = |t: f32| {
        0.25 * [(500.0f32, 0.4f32, 1.0f32), (1210.0, 0.15, 0.7), (1730.0, 0.08, 0.5), (2500.0, 0.04, 0.4)]
            .iter()
            .map(|(f, tau, a)| a * (-t / tau).exp() * (TAU * f * t).sin())
            .sum::<f32>()
    };
    let bells = {
        let mut x = vec![0.0f32; at(0.6 + 4.0 * 5.0)];
        for k in 0..4 {
            let s = at(0.6 + 5.0 * k as f32);
            for i in 0..at(4.9) {
                x[s + i] += bell(i as f32 / SR);
            }
        }
        x
    };
    // Which figures an FM-less, harmonic-less, tail-less event has none of.
    type Case = (&'static str, Vec<f32>, f32, f32, &'static [&'static str]);
    let cases: Vec<Case> = vec![
        // A pluck every 3 s: 220 Hz, 0.029 dB/ms. Its harmonics fall at
        // their own rates, so the sound as a whole has no one decay; it is
        // struck with no rise.
        (
            "pluck",
            pluck(4, 3.0, 200, 0.985),
            f0,
            decay,
            &["whole_decay_db_ms", "t40_ms", "length_ms", "stage2_decay_db_ms"],
        ),
        // An additive bell every 5 s: 500 Hz, 0.0217 dB/ms; its partials
        // are no harmonics and each has its own decay.
        ("bell", bells, 500.0, 8.686 / 400.0, &["whole_decay_db_ms", "stage2_decay_db_ms"]),
        (
            "1500 Hz with harmonics",
            six(|t| env(0.04, 0.005, 0.3)(t) * sine(1500.0, 0.1, 0.0316)(t)),
            1500.0,
            8.686 / 40.0,
            &["stage2_decay_db_ms"],
        ),
        (
            "600 Hz with a 2nd harmonic",
            six(|t| env(0.05, 0.003, 0.3)(t) * sine(600.0, 0.178, 0.0)(t)),
            600.0,
            8.686 / 50.0,
            &["stage2_decay_db_ms"],
        ),
    ];
    for (name, x, hz, rate, none) in cases {
        let r = run(x);
        assert!(r.events.len() >= 4, "{name}: {} events", r.events.len());
        for e in &r.events {
            for (key, f) in gated(e) {
                if none.contains(&key) {
                    continue;
                }
                assert!(
                    !matches!(f, Fig::No(_)),
                    "{name}: {key} at {:.2} s: {f:?} {}\n{}",
                    e.start_s,
                    why(e, key),
                    whys(&r)
                );
            }
            let x = &e.inside;
            for key in ["decay_db_ms", "t20_ms", "start_hz", "end_hz", "ring_q", "bandwidth_hz", "q", "centroid_hz"] {
                let f = gated(e).iter().find(|g| g.0 == key).unwrap().1;
                assert!(matches!(f, Fig::Value(_)), "{name}: {key} at {:.2} s: {f:?}", e.start_s);
            }
            assert!(
                (val(x.decay_db_ms, name) / rate - 1.0).abs() < 0.03,
                "{name}: decay {:?} for {rate}",
                x.decay_db_ms
            );
            assert!((val(x.start, name) / hz - 1.0).abs() < 0.015, "{name}: {:?} for {hz}", x.start);
            assert!(
                (val(x.ring_q, name) / (PI * hz * 8.686 / rate / 1000.0) - 1.0).abs() < 0.04,
                "{name}: {:?}",
                x.ring_q
            );
            assert!(!matches!(x.tail_db, Fig::Value(_)), "{name}: a dry event with a tail {:?}", x.tail_db);
        }
    }
}

// ── the third review's false-advice cases ──

fn text(a: &Report, b: &Report) -> String {
    report::against(a, b, "a.wav", "b.wav")
}

#[test]
fn identical_pings_over_pink_noise_differ_in_nothing() {
    // Six 1 kHz pings (2 ms rise, tau 25 ms) over pink noise 20 dB under
    // them, two draws of the noise: nothing differs, and each ping stands
    // about 30 dB over the noise in its own band, where nothing read along
    // it down to -20 dB holds.
    let make = |db: f32, seed: u32| {
        let mut x = at_level(pink(at(7.2), seed), db);
        for k in 0..6 {
            let s = at(0.7 + k as f32);
            for i in 0..at(0.95) {
                let t = i as f32 / SR;
                x[s + i] += env(0.025, 0.002, 0.3)(t) * (TAU * 1000.0 * t).sin();
            }
        }
        run(x)
    };
    for (db, s1, s2) in [(-20.0f32, 5u32, 8u32), (-25.0, 5, 6), (-15.0, 5, 6)] {
        let (a, b) = (make(db, s1), make(db, s2));
        let lines = advice_of(&a, &b);
        assert!(lines.is_empty(), "pink {db} dB: {lines:#?}\n{}", text(&a, &b));
        for r in [&a, &b] {
            assert_eq!(r.events.len(), 6, "pink {db}");
            for e in &r.events {
                // A dry ping has no tail; its pitch is 1000 Hz or is not said.
                assert!(!matches!(e.inside.tail_db, Fig::Value(_)), "pink {db}: tail {:?}", e.inside.tail_db);
                for f in [e.inside.start, e.inside.end] {
                    match f {
                        Fig::Value(v) => assert!((v / 1000.0 - 1.0).abs() < 0.015, "pink {db}: pitch {v}"),
                        Fig::AtLeast(v) => assert!(v <= 1000.0 * 1.015, "pink {db}: pitch > {v}"),
                        Fig::AtMost(v) => assert!(v >= 1000.0 / 1.015, "pink {db}: pitch < {v}"),
                        Fig::No(_) => {}
                    }
                }
                if let Fig::Value(v) = e.inside.length {
                    assert!(v < 250.0, "pink {db}: length {v} ms for 115");
                }
                if let Fig::AtLeast(v) = e.inside.length {
                    assert!(v < 250.0, "pink {db}: length > {v} ms for 115");
                }
            }
        }
        // At 20 dB the reason is what it stands over, with the numbers;
        // never "under four cycles" (there are 57) nor "closer than the
        // spectrum resolves" (at 1 kHz).
        if db >= -20.0 {
            for e in &a.events {
                assert_eq!(e.inside.end, Fig::No(gate::UNDER), "{}", whys(&a));
                assert!(why(e, "end_hz").contains("this figure needs 40"), "{}", why(e, "end_hz"));
                assert_eq!(e.inside.h2_db, Fig::No(gate::UNDER), "{}", whys(&a));
            }
        }
    }
}

#[test]
fn a_slow_dry_pluck_has_no_tail_and_its_missed_strikes_are_not_a_tempo() {
    // A plucked string every 1.5 s. With a loss of 0.993 a period each
    // pluck tops the ring before it by 20 dB, under the event threshold:
    // one of five is an event, and the next pluck is in its tail's window.
    let (slow, fast) = (run(pluck(5, 1.5, 200, 0.993)), run(pluck(5, 1.5, 200, 0.985)));
    for (name, r) in [("0.993", &slow), ("0.985", &fast)] {
        for e in &r.events {
            assert!(!matches!(e.inside.tail_db, Fig::Value(_)), "{name}: a dry pluck's tail {:?}", e.inside.tail_db);
            if let Fig::Value(v) = e.inside.decay_db_ms {
                let truth = pluck_truth(200, if name == "0.993" { 0.993 } else { 0.985 }).1;
                assert!((v / truth - 1.0).abs() < 0.03, "{name}: decay {v} for {truth}");
            }
        }
    }
    // The plucks that are no events are counted as that, and said.
    assert!(slow.events.len() < 5 && slow.events.len() + slow.missed >= 5, "{} and {}", slow.events.len(), slow.missed);
    assert!(report::describe(&slow, "p.wav", 12).contains("stand under the event threshold"));
    for (a, b) in [(&fast, &slow), (&slow, &fast)] {
        let lines = advice_of(a, b);
        no_line(&lines, &["tail", "events a second", "keeps more"]);
        no_line(&lines, &CAUSES);
    }
}

#[test]
fn dry_pings_at_uneven_times_have_no_repeats() {
    // Six dry pings at 0.60, 1.674, 2.748, 3.637, 4.711 and 5.60 s: the
    // spacing is not an echo, and 20 ms before the next ping is not one.
    let clip = |v: f32, c: f32| v.clamp(-c, c);
    let files: Vec<(&str, Vec<f32>)> = vec![
        ("1500 Hz", six(|t| env(0.04, 0.005, 0.3)(t) * sine(1500.0, 0.1, 0.0316)(t))),
        ("600 Hz", six(|t| env(0.05, 0.003, 0.3)(t) * sine(600.0, 0.178, 0.0)(t))),
        ("1 kHz", six(|t| 0.9 * (-t / 0.06).exp() * (TAU * 1000.0 * t).sin())),
        ("1 kHz clipped", six(move |t| clip(0.9 * (-t / 0.06).exp() * (TAU * 1000.0 * t).sin(), 0.3))),
    ];
    let reports: Vec<(&str, Report)> = files.into_iter().map(|(n, x)| (n, run(x))).collect();
    for (name, r) in &reports {
        assert_eq!(r.events.len(), 6, "{name}");
        assert!(r.delay.is_none(), "{name}: {:?}", r.delay);
        assert!(r.events.iter().all(|e| e.repeat_of.is_none()), "{name}");
    }
    // Unclipped against clipped: no delay, no zipper, no tail.
    let (plain, clipped) = (&reports[2].1, &reports[3].1);
    let out = text(plain, clipped);
    let lines = advice_of(plain, clipped);
    no_line(&lines, &["repeat", "tail", "keeps more"]);
    no_line(&lines, &CAUSES);
    assert!(clipped.clean.zipper.is_none(), "{:?}", clipped.clean.zipper);
    assert!(!out.contains("zipper") && !out.contains("repeats its events"), "{out}");
    for e in &clipped.events {
        assert!(!matches!(e.inside.tail_db, Fig::Value(_)), "a clipped dry ping's tail {:?}", e.inside.tail_db);
    }
}

#[test]
fn a_real_delay_is_found_and_its_repeats_are_not_events() {
    // Seven 1500 Hz pings at uneven times, dry, and the same with a delay
    // of 250 ms that loses 8 dB a repeat, three repeats.
    let ping = || env(0.05, 0.002, 0.3);
    let echo = |x: &mut [f32], s: usize, _: usize| {
        for r in 1..=3 {
            for i in 0..at(0.3) {
                let (t, q) = (i as f32 / SR, s + at(0.25 * r as f32) + i);
                if q < x.len() {
                    x[q] += 0.4f32.powi(r) * ping()(t) * (TAU * 1500.0 * t).sin();
                }
            }
        }
    };
    let dry = run(seven(ping(), sine(1500.0, 0.0, 0.0), no_extra));
    let wet = run(seven(ping(), sine(1500.0, 0.0, 0.0), echo));
    assert!(dry.delay.is_none(), "{:?}", dry.delay);
    let d = wet.delay.as_ref().unwrap_or_else(|| panic!("no delay found\n{}", report::describe(&wet, "w", 30)));
    assert!((d.interval_ms - 250.0).abs() < 5.0 && d.ambiguous.is_none(), "{d:?}");
    assert!((d.first_db + 7.96).abs() < 1.5, "{d:?}");
    assert!(d.per_repeat_db.is_some_and(|p| (p + 7.96).abs() < 1.5), "{d:?}");
    assert!(d.confirmed >= 7, "{d:?}");
    // The repeats are the delay's: seven events are counted and measured.
    assert_eq!(report::heard(&wet).len(), 7, "{}", report::describe(&wet, "w", 30));
    assert!(
        wet.events.len() > 7 && wet.events.iter().filter(|e| e.repeat_of.is_some()).count() == wet.events.len() - 7
    );
    let lines = advice_of(&dry, &wet);
    assert!(
        lines.iter().any(|l| l.starts_with("B's events repeat every 25") && l.contains("no repeats are found in A")),
        "{lines:#?}"
    );
    // Not as a part that is 41 dB too quiet, nor as more notes a second.
    no_line(&lines, &["level:", "events a second", "bring the part"]);
    no_line(&lines, &CAUSES);
    // The same delay at another time, send and feedback: those are the
    // delay's own figures, and are named.
    let other = |x: &mut [f32], s: usize, _: usize| {
        for r in 1..=3 {
            for i in 0..at(0.3) {
                let (t, q) = (i as f32 / SR, s + at(0.18 * r as f32) + i);
                if q < x.len() {
                    x[q] += 0.5 * 0.7f32.powi(r - 1) * ping()(t) * (TAU * 1500.0 * t).sin();
                }
            }
        }
    };
    let lines = advice_of(&wet, &run(seven(ping(), sine(1500.0, 0.0, 0.0), other)));
    assert!(lines.iter().any(|l| l.starts_with("repeats every 18") && l.ends_with("the delay's time")), "{lines:#?}");
}

#[test]
fn hats_over_a_bass_get_no_pitch_no_level_and_no_decay_they_do_not_have() {
    // Noise through a resonator at 8 kHz (Q 3), falling with tau 30 ms,
    // over a held 55 Hz saw; the same with tau 60 ms; the same with another
    // draw of the noise. A band of noise is no partial: nothing read along
    // one holds on it, and nothing is said from it.
    let (a, longer, other) = (run(hats(0.03, 7)), run(hats(0.06, 7)), run(hats(0.03, 8)));
    for (name, r) in [("tau 30", &a), ("tau 60", &longer), ("another seed", &other)] {
        assert!(r.events.len() >= 12, "{name}: {} events", r.events.len());
        for e in &r.events {
            for (key, f) in gated(e) {
                if ["t20_ms", "length_ms", "start_hz", "end_hz", "bend_st", "decay_db_ms", "q", "ring_q", "tail_db"]
                    .contains(&key)
                {
                    assert!(matches!(f, Fig::No(_)), "{name}: {key} at {:.2} s: {f:?}\n{}", e.start_s, whys(r));
                }
            }
        }
        // The reason is the true one: noise, or what it stands over.
        let noise = r.events.iter().filter(|e| e.inside.decay_db_ms == Fig::No(gate::NOISE)).count();
        assert!(noise * 2 >= r.events.len(), "{name}: {noise} of {} said to be noise\n{}", r.events.len(), whys(r));
    }
    for (name, b) in [("tau 60", &longer), ("another seed", &other)] {
        let lines = advice_of(&a, b);
        no_line(&lines, &["pitch", "level:", "rings", "dies away", "bend", "Q "]);
        no_line(&lines, &CAUSES);
        // Ringing twice as long, each hat starts on more of the one before:
        // that much is measured, and is all that is said. With another
        // draw of the noise, nothing.
        let said: Vec<&String> = lines.iter().filter(|l| !l.starts_with("B's events start")).collect();
        assert!(said.is_empty() && (name == "tau 60" || lines.is_empty()), "{name}: {lines:#?}\n{}", text(&a, b));
    }
}

#[test]
fn a_toms_glide_is_not_a_resonance_and_its_q_is_at_the_pitch_it_lands_on() {
    // 180 -> 90 Hz and 120 -> 90 Hz with one envelope (level tau 120 ms:
    // Q 33.9 at 90 Hz, a -3 dB width of 2.65 Hz).
    let (wide, narrow) = (run(toms(90.0, 90.0, None)), run(toms(90.0, 30.0, None)));
    for (name, r) in [("180 -> 90", &wide), ("120 -> 90", &narrow)] {
        assert_eq!(r.events.len(), 6, "{name}");
        for e in &r.events {
            let x = &e.inside;
            // No width from a glide, as a value or as a bound.
            assert!(
                matches!(x.bandwidth_hz, Fig::No(_)) && matches!(x.q, Fig::No(_)),
                "{name}: {:?} {:?}",
                x.bandwidth_hz,
                x.q
            );
            if let Fig::Value(q) = x.ring_q {
                assert!((q / 33.93 - 1.0).abs() < 0.03, "{name}: Q from the decay {q} for 33.9\n{}", whys(r));
            }
            if let Fig::Value(v) = x.end {
                assert!((v / 90.0 - 1.0).abs() < 0.015, "{name}: end {v}");
            }
        }
        assert!(r.events.iter().filter(|e| e.inside.ring_q.value().is_some()).count() >= 3, "{name}: {}", whys(r));
    }
    let lines = advice_of(&wide, &narrow);
    no_line(&lines, &["Q ", "resonance", "partial is the"]);
    no_line(&lines, &CAUSES);
    // What differs is the glide, and that is said, from a bound that
    // decides it: A's start is at least where it was first read, B's is read.
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("start pitch: B 12") && l.contains("against A >") && l.ends_with("B is lower")),
        "{lines:#?}\n{}",
        text(&wide, &narrow)
    );
    assert!(lines.iter().any(|l| l.starts_with("bend")), "{lines:#?}");
}

#[test]
fn over_a_bed_twenty_to_thirty_db_down_a_pitch_is_right_or_withheld() {
    // The tom over a pad of three saws 20 dB under it: its end pitch is
    // 90 Hz within the tolerance stated, or it is not said.
    let bed = at_level(pad(7.0), 20.0 * (0.5f32 * 0.707 * 0.1 / 0.212).log10());
    // Both files have six toms. Where fewer are found as events, the rest
    // are onsets under the threshold, and no tempo is compared.
    let (a, b) = (run(toms(90.0, 90.0, Some(&bed))), run(toms(90.0, 30.0, Some(&bed))));
    for r in [&a, &b] {
        assert!(r.events.len() + r.missed >= 6, "{} events and {} more onsets", r.events.len(), r.missed);
    }
    let lines = advice_of(&a, &b);
    assert!(a.events.len() == b.events.len() || !lines.iter().any(|l| l.contains("events a second")), "{lines:#?}");
    no_line(&lines, &CAUSES);
    for drop in [90.0f32, 30.0] {
        let r = run(toms(90.0, drop, Some(&bed)));
        assert!(r.events.len() >= 4, "{} events", r.events.len());
        for e in &r.events {
            let x = &e.inside;
            if let Fig::Value(v) = x.end {
                assert!((v / 90.0 - 1.0).abs() < 0.015, "drop {drop}: end pitch {v} for 90\n{}", whys(&r));
            }
            match x.start {
                Fig::Value(v) => assert!((v / (90.0 + drop) - 1.0).abs() < 0.08, "drop {drop}: start {v}"),
                Fig::AtLeast(v) => assert!(v <= (90.0 + drop) * 1.01, "drop {drop}: start > {v}"),
                Fig::AtMost(v) => panic!("drop {drop}: start < {v}"),
                Fig::No(_) => {}
            }
            if let Fig::Value(v) = x.decay_db_ms {
                assert!((v / (8.686 / 120.0) - 1.0).abs() < 0.03, "drop {drop}: decay {v}\n{}", whys(&r));
            }
        }
    }
    // A 1 kHz ping (tau 25 ms) over a chord of saws 10 dB under it: its
    // decay is 0.347 dB/ms within 3%, or it is not said.
    let mut chord = vec![0.0f32; at(7.5)];
    for f in [130.81f32, 164.81, 196.0, 261.63] {
        add(&mut chord, &held_saw(f, 7.5, 8.0 * f + 1.0, 0.3, None));
    }
    let mut x = at_level(chord, -10.0);
    for k in 0..6 {
        let s = at(0.7 + k as f32);
        for i in 0..at(0.4) {
            let t = i as f32 / SR;
            x[s + i] += env(0.025, 0.002, 0.3)(t) * (TAU * 1000.0 * t).sin();
        }
    }
    let r = run(x);
    for e in &r.events {
        if let Fig::Value(v) = e.inside.decay_db_ms {
            assert!((v / 0.3474 - 1.0).abs() < 0.03, "over a chord: decay {v}\n{}", whys(&r));
        }
        if let Fig::Value(q) = e.inside.ring_q {
            assert!((q / 78.5 - 1.0).abs() < 0.03, "over a chord: Q {q}");
        }
    }
}

/// `count` strikes of a sine at `hz` with envelope `env`, `gap` s apart.
fn strikes(hz: f32, count: usize, gap: f32, env: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut x = vec![0.0f32; at(0.7 + count as f32 * gap + 0.6)];
    for k in 0..count {
        let s = at(0.7 + gap * k as f32);
        for i in 0..at((gap * 0.97).min(1.2)) {
            let t = i as f32 / SR;
            x[s + i] += env(t) * (TAU * hz * t).sin();
        }
    }
    x
}

#[test]
fn the_whole_sounds_decay_under_a_second_stage_is_its_first_stage_or_is_not_said() {
    // A first stage of 20 ms (0.434 dB/ms) with a 300 ms stage 20, 30 or
    // 40 dB under it: the whole sound's decay is the first stage's within
    // 5% (what two stages fitted to its power are good for), or it is not
    // a number; never something between the two (it read 0.23).
    // (The review's own fixture: struck with no rise.)
    let one = run(strikes(1000.0, 6, 1.3, |t| 0.3 * (-t / 0.02).exp()));
    for (hz, level) in [(1000.0f32, -20.0f32), (1000.0, -30.0), (1000.0, -40.0), (400.0, -20.0), (400.0, -30.0)] {
        let a2 = 10f32.powf(level / 20.0);
        let two = run(strikes(hz, 6, 1.3, move |t| 0.3 * ((1.0 - a2) * (-t / 0.02).exp() + a2 * (-t / 0.3).exp())));
        assert_eq!(two.events.len(), 6);
        for e in &two.events {
            if let Fig::Value(v) = e.inside.whole_decay_db_ms {
                assert!(
                    (v / 0.4343 - 1.0).abs() < 0.05,
                    "{hz} Hz, second stage {level} dB: whole decay {v}\n{}",
                    whys(&two)
                );
            }
            if let Fig::Value(v) = e.inside.decay_db_ms {
                assert!((v / 0.4343 - 1.0).abs() < 0.03, "{hz} Hz, second stage {level} dB: decay {v}");
            }
        }
        if hz == 1000.0 {
            // Against the one-stage sound: the second stage is what differs
            // (and with it how long the event lasts); nothing says its
            // decay, or the decay of the sound as a whole, is slower.
            let lines = advice_of(&one, &two);
            no_line(&lines, &["the whole sound falls", "dies away", "decay 0"]);
            no_line(&lines, &CAUSES);
            if level >= -30.0 {
                assert!(lines.iter().any(|l| l.contains("slower stage under")), "second stage {level}: {lines:#?}");
            }
        }
    }
}

#[test]
fn a_tremolo_is_a_level_swing_and_not_noise() {
    // A held saw against the same with a 4 Hz tremolo (5.4 dB peak to
    // peak): the swing is said; nothing is said of what lies between the
    // partials, where a tremolo puts its side lines.
    let plain = held_saw(110.0, 4.0, 15_000.0, 0.3, None);
    let swung: Vec<f32> =
        plain.iter().enumerate().map(|(i, v)| v * (1.0 + 0.3 * (TAU * 4.0 * i as f32 / SR).sin())).collect();
    let (a, b) = (held(plain), held(swung));
    let lines = advice_of(&a, &b);
    assert!(lines.iter().any(|l| l.contains("level swings") && l.contains("B's move more")), "{lines:#?}");
    no_line(
        &lines,
        &["between its partials", "between the partials", "over what is between", "partials over the rest"],
    );
    no_line(&lines, &CAUSES);
    // A held sound with nothing between its partials reads as a bound.
    let out = report::describe(&a, "saw.wav", 12);
    assert!(!out.contains("partials over the rest     90.0 dB"), "{out}");
}

#[test]
fn a_reverb_and_a_burst_are_not_a_filter_envelope() {
    // An additive bell, dry and with white noise 25 dB under it dying away
    // over 600 ms: what is said is what was measured, with no cause.
    let bell = |t: f32| {
        0.25 * [(500.0f32, 0.4f32, 1.0f32), (1210.0, 0.15, 0.7), (1730.0, 0.08, 0.5), (2500.0, 0.04, 0.4)]
            .iter()
            .map(|(f, tau, a)| a * (-t / tau).exp() * (TAU * f * t).sin())
            .sum::<f32>()
    };
    let bells = |wet: bool| {
        let mut x = vec![0.0f32; at(0.6 + 4.0 * 2.0 + 0.8)];
        for k in 0..4 {
            let s = at(0.6 + 2.0 * k as f32 + 0.037 * ((k * 7) % 5) as f32);
            let mut n = Noise(70 + k as u32);
            for i in 0..at(1.9).min(x.len() - s) {
                let t = i as f32 / SR;
                x[s + i] += bell(t);
                if wet && t < 1.8 {
                    x[s + i] +=
                        0.25 * 10f32.powf(-25.0 / 20.0) * (-t / 0.6).exp() * n.next() * (t / 0.02).min(1.0) * 1.7;
                }
            }
        }
        run(x)
    };
    let (dry, wet) = (bells(false), bells(true));
    let lines = advice_of(&dry, &wet);
    no_line(&lines, &CAUSES);
    no_line(&lines, &["more filter", "falling faster"]);
    // A 1500 Hz ping against the same with 5 ms of white noise at its
    // start, 12 dB under it: the burst is found, and nothing else is said.
    let burst = |x: &mut [f32], s: usize, k: usize| {
        let mut n = Noise(40 + k as u32);
        for v in x[s..s + at(0.005)].iter_mut() {
            *v += 0.3 * 0.25 * 1.7 * n.next();
        }
    };
    let plain = run(seven(env(0.05, 0.002, 0.3), sine(1500.0, 0.0, 0.0), no_extra));
    let clicky = run(seven(env(0.05, 0.002, 0.3), sine(1500.0, 0.0, 0.0), burst));
    let lines = advice_of(&plain, &clicky);
    no_line(&lines, &CAUSES);
    // (That B is brighter at its peak and darkens as it falls is measured
    // too, and true of noise that is over in 5 ms; why it darkens is not said.)
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("burst over the resonance") && l.contains("B starts with more above its partial")),
        "{lines:#?}\n{}",
        text(&plain, &clicky)
    );
    for e in &clicky.events {
        if let Fig::Value(v) = e.inside.burst_db {
            assert!((v + 8.5).abs() < 2.0, "burst {v} for -8.5");
        }
    }
}

#[test]
fn a_band_limited_saw_with_noise_under_it_does_not_alias() {
    // Harmonics to 15 kHz, white noise 30, 40 and 50 dB under it: a pad
    // with a noise oscillator. Nothing folds.
    for f0 in [110.0f32, 220.0] {
        for (db, seed) in [(-30.0f32, 3u32), (-30.0, 4), (-40.0, 3), (-50.0, 3)] {
            let mut x = held_saw(f0, 4.0, 15_000.0, 0.3, None);
            let level = rms(&x);
            let mut n = Noise(seed);
            for v in x.iter_mut() {
                *v += level * 10f32.powf(db / 20.0) * 3f32.sqrt() * n.next();
            }
            let r = held(x);
            assert!(r.clean.alias.is_none(), "{f0} Hz, noise {db} dB: {:?}", r.clean.findings());
            // And not for want of looking: at 220 Hz (at 110 Hz the folds
            // of a note that is really 110 Hz land too near its harmonics
            // to be told from them in four seconds), with the noise 40 dB
            // down, the note is read closely enough to place its folds,
            // and they are examined and found empty.
            if db <= -40.0 && f0 == 220.0 {
                assert!(
                    r.clean.alias_unread.is_none() && r.clean.alias_floor.is_some(),
                    "{f0} Hz, {db} dB: {:?}",
                    r.clean.lines()
                );
            }
            let s = r.sustained.as_ref().unwrap();
            assert!(s.f0.is_some_and(|f| (f / f0 - 1.0).abs() < 0.002), "{f0}: {:?}", s.f0);
            assert!(!report::against(&r, &r, "a", "b").contains("not clean: aliasing"));
        }
    }
    // A naive saw under the same noise still folds, at its own level: what
    // folds from it is its harmonics past half the rate, 1/k each.
    for f0 in [1000.0f32, 2500.0] {
        let mut x = saw(f0, 4.0, true);
        let level = rms(&x);
        let mut n = Noise(3);
        for v in x.iter_mut() {
            *v += level * 10f32.powf(-40.0 / 20.0) * 3f32.sqrt() * n.next();
        }
        let a = held(x).clean.alias.unwrap_or_else(|| panic!("{f0} Hz: a naive saw under noise is not seen to fold"));
        let first = (SR / 2.0 / f0) as usize + 1;
        let truth = 10.0 * (first..first + 300).map(|k| 1.0 / (k as f32).powi(2)).sum::<f32>().log10();
        assert!((a.db - truth).abs() < 3.0, "{f0} Hz: {} for {truth}", a.db);
    }
}

#[test]
fn two_streams_at_two_pitches_keep_what_is_read_along_each_partial() {
    // 800 Hz pings (tau 30 ms) and 2500 Hz pings (tau 60 ms) in turn, a
    // quarter of a second apart: each is alone in its own band, and what is
    // read along its partial is its own.
    let mut x = vec![0.0f32; at(5.5)];
    for k in 0..8 {
        ping(&mut x, 0.5 + 0.5 * k as f32 + 0.011 * ((k * 3) % 4) as f32, 800.0, 30.0, 0.3, 0.0, 0.0);
        ping(&mut x, 0.76 + 0.5 * k as f32 + 0.013 * ((k * 5) % 3) as f32, 2500.0, 60.0, 0.3, 0.0, 0.0);
    }
    let r = run(x);
    assert_eq!(r.events.len(), 16);
    for e in &r.events {
        let x = &e.inside;
        let (hz, tau) = if x.start_hz < 1500.0 { (800.0f32, 30.0f32) } else { (2500.0, 60.0) };
        assert!((val(x.start, "pitch") / hz - 1.0).abs() < 0.015, "{:?}", x.start);
        assert!(
            (val(x.decay_db_ms, "decay") / (8.686 / tau) - 1.0).abs() < 0.03,
            "{hz}: {:?}\n{}",
            x.decay_db_ms,
            whys(&r)
        );
        assert!((val(x.t20_ms, "t20") / (tau * 10f32.ln()) - 1.0).abs() < 0.05, "{hz}: {:?}", x.t20_ms);
        assert!((val(x.ring_q, "ring Q") / (PI * hz * tau / 1000.0) - 1.0).abs() < 0.03, "{hz}: {:?}", x.ring_q);
        // The 800 Hz pings are over before the next 2500 Hz one starts;
        // the 2500 Hz ones ring into the next 800 Hz ping's click.
        match x.q {
            Fig::Value(q) => assert!((q / (PI * hz * tau / 1000.0) - 1.0).abs() < 0.1, "{hz}: Q {q}"),
            Fig::No(w) => assert!(hz > 1000.0 && gate::is_gate_reason(w), "{hz}: {w}\n{}", whys(&r)),
            other => panic!("{hz}: Q {other:?}"),
        }
        // What is read from the whole spectrum has the other stream in it,
        // and the reason given is that, with what and when.
        for (key, f) in gated(e) {
            if let Fig::No(w) = f {
                if gate::is_gate_reason(w) {
                    let said = why(e, key);
                    assert!(!said.is_empty() && !said.contains("within an octave"), "{key}: {w} / {said}");
                }
            }
        }
    }
    // A fast first stage over a long ring: the ring has a pitch.
    let two = run(strikes(1000.0, 5, 1.3, |t| 0.3 * (0.7 * (-t / 0.005).exp() + 0.3 * (-t / 0.15).exp())));
    assert_eq!(two.events.len(), 5);
    for e in &two.events {
        assert!(
            (val(e.inside.end, "the ring's pitch") / 1000.0 - 1.0).abs() < 0.015,
            "{:?}\n{}",
            e.inside.end,
            whys(&two)
        );
    }
}

/// A voice-like sound: a 110 Hz pulse train (equal harmonics to 5 kHz)
/// through a resonator of Q 8 that moves from 500 to 1500 Hz over each
/// half-second note, or stays at 800 Hz. Five notes.
fn vocal(sweep: bool) -> Vec<f32> {
    let harmonics = (5000.0 / 110.0) as usize;
    let table: Vec<f32> = (0..4096)
        .map(|j| (1..=harmonics).map(|k| (TAU * (k * j % 4096) as f32 / 4096.0).cos()).sum::<f32>() / harmonics as f32)
        .collect();
    let mut x = vec![0.0f32; at(0.6 + 5.0 * 0.9 + 0.5)];
    for q in 0..5 {
        let s = at(0.6 + 0.9 * q as f32);
        let (mut phase, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32);
        for i in 0..at(0.5) {
            let t = i as f32 / SR;
            let v = table[(phase * 4096.0) as usize % 4096] * (t / 0.01).min((0.5 - t) / 0.01).min(1.0);
            phase = (phase + 110.0 / SR).fract();
            let fc = if sweep { 500.0 + 1000.0 * t / 0.5 } else { 800.0 };
            let r = (-PI * fc / 8.0 / SR).exp();
            let c = 2.0 * r * (TAU * fc / SR).cos();
            let y = v * (1.0 - r) * 6.0 + c * y1 - r * r * y2;
            (y2, y1) = (y1, y);
            x[s + i] += y;
        }
    }
    x
}

#[test]
fn a_formant_that_moves_over_steady_partials_is_not_a_bend() {
    // Every partial is a multiple of 110 Hz and holds still; the strongest
    // one changes as the formant passes. No partial bends 16 semitones.
    let (moving, fixed) = (run(vocal(true)), run(vocal(false)));
    for e in &moving.events {
        let x = &e.inside;
        for f in [x.bend, report::MEASURES.iter().find(|m| m.key == "abs_bend_st").map(|m| (m.get)(e)).unwrap()] {
            match f {
                Fig::Value(v) => assert!(v.abs() < 1.0, "a bend of {v} st\n{}", whys(&moving)),
                Fig::AtLeast(v) => assert!(v < 1.0, "a bend of at least {v} st\n{}", whys(&moving)),
                Fig::AtMost(v) => assert!(v > -1.0, "a bend of at most {v} st\n{}", whys(&moving)),
                Fig::No(_) => {}
            }
        }
        for f in [x.start, x.end] {
            if let Some(v) = f.any() {
                let k = (v / 110.0).round();
                assert!(
                    (v / (k * 110.0) - 1.0).abs() < 0.015,
                    "a pitch of {v} Hz is no partial of it\n{}",
                    whys(&moving)
                );
            }
        }
    }
    let lines = advice_of(&moving, &fixed);
    no_line(&lines, &["bend", "pitch"]);
    no_line(&lines, &CAUSES);
}

#[test]
fn an_attack_with_a_harmonic_in_its_band_is_read_alone_or_is_a_bound() {
    // 600 Hz rising in 3 ms (2.4 ms from 10% to 90%) with a 2nd harmonic
    // 15 dB down: 1.4 periods, too few for a band of the partial alone, and
    // a bound that holds. 1500 Hz rising in 5 ms with one 20 dB down: read,
    // within 3%. A pluck struck with no rise at all: a bound, not 4.97 ms.
    let low = run(six(|t| env(0.05, 0.003, 0.3)(t) * sine(600.0, 0.178, 0.0)(t)));
    for e in &low.events {
        match e.inside.attack_ms {
            Fig::AtMost(v) => assert!((2.4..5.0).contains(&v), "600 Hz: < {v} ms for 2.4"),
            Fig::Value(v) => assert!((v / 2.4 - 1.0).abs() < 0.03, "600 Hz: {v} ms for 2.4"),
            other => panic!("600 Hz: {other:?}"),
        }
    }
    let high = run(six(|t| env(0.04, 0.005, 0.3)(t) * sine(1500.0, 0.1, 0.0316)(t)));
    // (The peak of a 5 ms rise into a 40 ms fall is 0.9 of the way up at 4.5 ms.)
    let truth = {
        let e = env(0.04, 0.005, 1.0);
        let v: Vec<f32> = (0..at(0.02)).map(|i| e(i as f32 / SR)).collect();
        let top = v.iter().fold(0.0f32, |m, x| m.max(*x));
        let (a, b) = (v.iter().position(|x| *x >= 0.1 * top).unwrap(), v.iter().position(|x| *x >= 0.9 * top).unwrap());
        (b - a) as f32 * 1000.0 / SR
    };
    for e in &high.events {
        let v = val(e.inside.attack_ms, "1500 Hz attack");
        assert!((v / truth - 1.0).abs() < 0.03, "1500 Hz: {v} ms for {truth}");
    }
    for e in &run(pluck(4, 3.0, 200, 0.985)).events {
        assert!(matches!(e.inside.attack_ms, Fig::AtMost(v) if v < 8.0), "a pluck: {:?}", e.inside.attack_ms);
    }
}

// ── each rule on its own: the tests that fail without it ──

#[test]
fn something_quieter_starting_at_another_pitch_refuses_what_is_read_from_the_whole_spectrum() {
    // A 1 kHz ping (tau 100 ms) with a 3 kHz ping 25 dB under it starting
    // 60 ms later, read in a band the second is not in: the second is no
    // event, the level in the first one's band never rises, and only the
    // onset function run under the threshold over every bin knows of it.
    let make = |second: f32| {
        let mut x = vec![0.0f32; at(6.0)];
        for k in 0..4 {
            let t = 0.6 + 1.3 * k as f32;
            ping(&mut x, t, 1000.0, 100.0, 0.3, 3.0, 0.0);
            if second > 0.0 {
                ping(&mut x, t + 0.06, 3000.0, 60.0, 0.3 * second, 1.0, 0.0);
            }
        }
        measure(x.clone(), x, &Options { band: Some((600.0, 1600.0)), ..Options::default() }, true)
    };
    let (alone, with) = (make(0.0), make(0.056));
    assert_eq!((alone.events.len(), with.events.len()), (4, 4));
    for e in &alone.events {
        assert!(e.inside.centroid_hz.value().is_some() && e.inside.tonal_db.any().is_some(), "{}", whys(&alone));
    }
    for e in &with.events {
        for f in [e.inside.tonal_db, e.inside.h3_db, e.inside.centroid_hz, e.inside.centroid_move_st] {
            assert_eq!(f, Fig::No(gate::STARTS), "{}", whys(&with));
        }
        let said = why(e, "centroid_hz");
        assert!(
            said.contains("something else starts") && said.contains("3000 Hz") && said.contains("dB under its peak"),
            "{said}"
        );
        // What is read along its own partial an octave and a half away
        // keeps its values.
        assert!((val(e.inside.decay_db_ms, "decay") / 0.08686 - 1.0).abs() < 0.03, "{}", whys(&with));
        assert!((val(e.inside.start, "pitch") / 1000.0 - 1.0).abs() < 0.015);
    }
    // And nothing is said from it: the 3rd harmonic's place is where the
    // other ping is.
    no_line(&advice_of(&alone, &with), &["harmonic", "brightness", "centroid", "beside"]);
}

#[test]
fn a_neighbour_in_the_wider_band_makes_a_reading_unstable_and_both_readings_are_said() {
    // A 1 kHz ping with a second partial 17% above it, 12 dB down: in the
    // band the level is read in it is half out; in one half as wide again
    // it is in, and beats. The two readings part, and neither is the answer.
    let mut x = vec![0.0f32; at(6.0)];
    for k in 0..4 {
        let t = 0.6 + 1.3 * k as f32;
        ping(&mut x, t, 1000.0, 60.0, 0.3, 3.0, 0.0);
        ping(&mut x, t, 1170.0, 60.0, 0.075, 3.0, 0.0);
    }
    let r = run(x);
    assert_eq!(r.events.len(), 4);
    let mut unstable = 0;
    for e in &r.events {
        for (key, f) in gated(e) {
            if f == Fig::No(gate::UNSTABLE) {
                unstable += 1;
                let said = why(e, key);
                assert!(
                    said.starts_with("unstable: ") && said.contains(" vs ") && said.contains("agree within"),
                    "{key}: {said}"
                );
            }
        }
        // What is still a number is right.
        if let Fig::Value(v) = e.inside.t20_ms {
            assert!((v / (60.0 * 10f32.ln()) - 1.0).abs() < 0.05, "fall to -20 dB {v}\n{}", whys(&r));
        }
        if let Fig::Value(v) = e.inside.end {
            assert!((v / 1000.0 - 1.0).abs() < 0.015, "end pitch {v}\n{}", whys(&r));
        }
        if let Fig::Value(v) = e.inside.decay_db_ms {
            assert!((v / (8.686 / 60.0) - 1.0).abs() < 0.03, "decay {v}\n{}", whys(&r));
        }
    }
    assert!(unstable >= 4, "{unstable} figures said to be unstable\n{}", whys(&r));
}

#[test]
fn two_events_a_side_get_a_table_and_no_lines_and_three_get_lines() {
    let make = |count: usize, tau: f32| {
        let mut x = vec![0.0f32; at(0.6 + count as f32 + 0.6)];
        for k in 0..count {
            ping(&mut x, 0.6 + k as f32, 1000.0, tau, 0.3, 3.0, 0.0);
        }
        run(x)
    };
    // Ringing twice as long, twice: a reading, not a population.
    let (a, b) = (make(2, 40.0), make(2, 80.0));
    let rows = report::rows(&a, &b);
    let decay = rows.iter().find(|r| r.key == "decay_db_ms").unwrap();
    assert!(decay.difference.is_some_and(|d| (d - 0.5).abs() < 0.03) && !decay.flagged, "{:?}", decay.difference);
    assert!(rows.iter().all(|r| !r.flagged || r.key.starts_with("sus_")), "{}", text(&a, &b));
    assert!(advice_of(&a, &b).iter().all(|l| l.starts_with("held")), "{:#?}", advice_of(&a, &b));
    // Three times: said, by its rate and by its fall time.
    let (a, b) = (make(3, 40.0), make(3, 80.0));
    let lines = advice_of(&a, &b);
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("decay 0.11 dB/ms against 0.22 (the fall to -20 dB: 18")
                && l.ends_with("B rings longer")),
        "{lines:#?}"
    );
    // Three against two: still nothing.
    assert!(advice_of(&a, &make(2, 80.0)).iter().all(|l| l.starts_with("held")));
}

#[test]
fn a_first_stage_twice_as_fast_that_is_no_shorter_to_minus_twenty_is_not_said_to_die_away_faster() {
    // A: one stage, tau 40 ms. B: a first stage of 20 ms carrying three
    // quarters of it over a second of 80 ms: its first stage falls twice
    // as fast, and it is 20 dB down at 83 ms against 92, on its second
    // stage, where a fall time is not read. The decay's second estimator
    // does not show a faster sound, and none is claimed.
    let a = run(strikes(1000.0, 5, 1.2, |t| 0.3 * (t / 0.003).min(1.0) * (-t / 0.04).exp()));
    let b = run(strikes(1000.0, 5, 1.2, |t| {
        0.3 * (t / 0.003).min(1.0) * (0.75 * (-t / 0.02).exp() + 0.25 * (-t / 0.08).exp())
    }));
    let rows = report::rows(&a, &b);
    let decay = rows.iter().find(|r| r.key == "decay_db_ms").unwrap();
    let fall = rows.iter().find(|r| r.key == "t20_ms").unwrap();
    assert!(
        decay.difference.is_some_and(|d| d > 1.6),
        "the first stage is read: {:?}\n{}\n{}",
        decay.difference,
        whys(&b),
        text(&a, &b)
    );
    match fall.difference {
        Some(d) => assert!(d > 0.8 && d < 1.1, "fall to -20 dB x{d}"),
        None => assert!(fall.b.spread().is_none(), "{}", text(&a, &b)),
    }
    assert!(!decay.flagged && decay.unconfirmed == Some("fall to -20 dB"), "{:?}", decay.unconfirmed);
    let out = text(&a, &b);
    assert!(out.contains("? decay (its first stage): not shown by fall to -20 dB"), "{out}");
    no_line(&advice_of(&a, &b), &["dies away faster", "decay 0."]);
}

#[test]
fn files_whose_own_events_vary_as_much_as_the_files_differ_do_not_differ() {
    // Four pings ringing 20, 40, 80 and 160 ms against four ringing 30,
    // 60, 120 and 240: the medians are a third apart, and each lies inside
    // the middle half of the other file's own events.
    let make = |taus: [f32; 4]| {
        let mut x = vec![0.0f32; at(8.5)];
        for (k, tau) in taus.iter().enumerate() {
            ping(&mut x, 0.6 + 2.0 * k as f32, 1000.0, *tau, 0.3, 3.0, 0.0);
        }
        run(x)
    };
    let (a, b) = (make([20.0, 40.0, 80.0, 160.0]), make([30.0, 60.0, 120.0, 240.0]));
    let rows = report::rows(&a, &b);
    let decay = rows.iter().find(|r| r.key == "decay_db_ms").unwrap();
    assert!(decay.difference.is_some_and(|d| d < 0.75) && !decay.flagged, "{:?}\n{}", decay.difference, text(&a, &b));
    no_line(&advice_of(&a, &b), &["decay", "rings longer", "fall to", "Q "]);
}

/// Six pairs of bursts of noise through a resonator at 2 kHz (Q 20), the
/// second of each pair 200 ms after the first and 6 dB under it: the same
/// noise again (`copy`), or another draw of it. Only the first `pairs`
/// have a second at all.
fn burst_pairs(copy: bool, pairs: usize) -> Vec<f32> {
    let mut x = vec![0.0f32; at(7.6)];
    let burst = |seed: u32| -> Vec<f32> {
        let mut n = Noise(seed);
        let r = (-PI * 2000.0 / 20.0 / SR).exp();
        let c = 2.0 * r * (TAU * 2000.0 / SR).cos();
        let (mut y1, mut y2) = (0.0f32, 0.0f32);
        (0..at(0.18))
            .map(|i| {
                let v = (-(i as f32 / SR) / 0.02).exp() * n.next();
                let y = v * (1.0 - r) + c * y1 - r * r * y2;
                (y2, y1) = (y1, y);
                8.0 * y
            })
            .collect()
    };
    for k in 0..6 {
        let s = at(0.6 + k as f32 + 0.037 * ((k * 7) % 5) as f32);
        let first = burst(900 + k as u32);
        let second = if copy { first.clone() } else { burst(950 + k as u32) };
        add(&mut x[s..], &first);
        if k < pairs {
            for (i, v) in second.iter().enumerate() {
                x[s + at(0.2) + i] += 0.5 * v;
            }
        }
    }
    x
}

#[test]
fn a_quieter_sound_one_interval_on_is_a_repeat_only_when_it_is_a_copy() {
    // The same burst again, 6 dB down, 200 ms on: a delay.
    let copies = run(burst_pairs(true, 6));
    let d = copies.delay.as_ref().unwrap_or_else(|| panic!("no delay\n{}", report::describe(&copies, "c", 20)));
    assert!((d.interval_ms - 200.0).abs() < 5.0 && (d.first_db + 6.0).abs() < 1.5, "{d:?}");
    assert_eq!(report::heard(&copies).len(), 6, "{}", report::describe(&copies, "c", 20));
    // Another burst of the same kind at the same place, as much quieter:
    // two notes. Its level curve is shaped like the first one's and it is
    // quieter by one step every time; its wave is not the first one's.
    let others = run(burst_pairs(false, 6));
    assert!(others.delay.is_none(), "{:?}", others.delay);
    assert_eq!(report::heard(&others).len(), others.events.len());
    assert!(others.events.len() >= 10, "{} events", others.events.len());
    // A copy after two notes of six is two notes with a ghost, not the
    // file's delay: three events and half the notes are needed.
    let two = run(burst_pairs(true, 2));
    assert!(two.delay.is_none(), "{:?}", two.delay);
    // A 2 kHz ping and, 200 ms on, one 5% higher and 6 dB quieter, six
    // times: in the band the first is followed in, the second has its
    // shape, comes out of a dip and is quieter by one step every time. It
    // is another note: its wave turns against the first one's 100 times a
    // second.
    let mut x = vec![0.0f32; at(7.6)];
    for k in 0..6 {
        let t = 0.6 + k as f32 + 0.037 * ((k * 7) % 5) as f32;
        ping(&mut x, t, 2000.0, 30.0, 0.3, 2.0, 0.0);
        ping(&mut x, t + 0.2, 2100.0, 30.0, 0.15, 2.0, 0.0);
    }
    let r = run(x);
    assert_eq!(r.events.len(), 12);
    assert!(r.delay.is_none(), "{:?}", r.delay);
    assert!(r.events.iter().all(|e| e.repeat_of.is_none()));
}
