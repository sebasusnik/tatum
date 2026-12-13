use super::inside::Fig;
use super::report::Summary;
use super::*;
use std::f32::consts::TAU;

/// The same noise every run, -1..1.
pub(super) struct Noise(pub u32);

impl Noise {
    pub(super) fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / 8_388_608.0 - 1.0
    }
}

pub(super) fn at(s: f32) -> usize {
    (s * SR) as usize
}

/// A sine struck at `when`: it rises in a straight line over `attack_ms`,
/// falls with time constant `tau_ms`, and bends `st_per_s` semitones a second.
pub(super) fn ping(out: &mut [f32], when: f32, hz: f32, tau_ms: f32, amp: f32, attack_ms: f32, st_per_s: f32) {
    let start = at(when);
    let mut phase = 0.0f32;
    for i in 0..at(tau_ms * 0.012).min(out.len() - start) {
        let t = i as f32 / SR;
        let rise = if attack_ms > 0.0 { (t * 1000.0 / attack_ms).min(1.0) } else { 1.0 };
        out[start + i] += amp * rise * (-t * 1000.0 / tau_ms).exp() * (TAU * phase).sin();
        phase = (phase + hz * 2f32.powf(st_per_s * t / 12.0) / SR).fract();
    }
}

/// A pitch that falls from `f0` towards `f1` with time constant `tau_f_ms`,
/// struck at full level and falling with `tau_a_ms`: a kick's body, a zap.
pub(super) fn sweep(out: &mut [f32], when: f32, f0: f32, f1: f32, tau_f_ms: f32, tau_a_ms: f32, amp: f32) {
    let start = at(when);
    let mut phase = 0.0f64;
    for i in 0..at(tau_a_ms * 0.008).min(out.len() - start) {
        let t = i as f32 * 1000.0 / SR;
        out[start + i] += amp * (-t / tau_a_ms).exp() * (std::f64::consts::TAU * phase).sin() as f32;
        phase += ((f1 + (f0 - f1) * (-t / tau_f_ms).exp()) / SR) as f64;
    }
}

fn bed(seconds: f32, noise: f32, pad: f32) -> Vec<f32> {
    let mut n = Noise(7);
    (0..at(seconds))
        .map(|i| {
            let t = i as f32 / SR;
            noise * n.next() + pad * ((TAU * 220.0 * t).sin() + (TAU * 331.0 * t).sin() + (TAU * 443.0 * t).sin())
        })
        .collect()
}

pub(super) fn hiss(x: &mut [f32], amp: f32, seed: u32) {
    let mut n = Noise(seed);
    for v in x.iter_mut() {
        *v += amp * n.next();
    }
}

pub(super) fn run(x: Vec<f32>) -> Report {
    measure(x.clone(), x, &Options::default(), true)
}

pub(super) fn val(f: Fig, what: &str) -> f32 {
    match f {
        Fig::Value(v) => v,
        other => panic!("{what}: {other:?}"),
    }
}

/// Why each event's figures are not numbers, for a failing test to print.
#[allow(dead_code)]
pub(super) fn whys(r: &Report) -> String {
    r.events
        .iter()
        .map(|e| {
            let x = &e.inside;
            format!(
                "at {:.3} s: over bed {:.0}, wide {:.0}, scatter {:.0} c, rises {:?}, overlap {:?}\n{}",
                e.start_s,
                x.alone.over_before_db,
                x.alone.over_wide_db,
                x.alone.scatter_cents,
                x.alone.rises,
                x.overlap,
                x.refused.iter().map(|(k, w)| format!("    {k}: {w}\n")).collect::<String>()
            )
        })
        .collect()
}

pub(super) fn median_of(r: &Report, key: &str) -> Summary {
    let me = report::MEASURES.iter().find(|m| m.key == key).unwrap();
    report::population(r, me)
}

pub(super) fn advice_of(a: &Report, b: &Report) -> Vec<String> {
    let rows = report::rows(a, b);
    report::advice(a, b, &rows, "b.wav")
}

const TIMES: [f32; 12] = [0.31, 0.52, 0.61, 0.93, 1.28, 1.37, 1.74, 2.02, 2.33, 2.41, 2.86, 3.19];

fn pings(tau_ms: f32, noise: f32, pad: f32) -> Vec<f32> {
    let mut x = bed(3.8, noise, pad);
    for (k, t) in TIMES.iter().enumerate() {
        ping(&mut x, *t, 800.0 + 90.0 * ((k * 5) % 12) as f32, tau_ms, 0.25, 0.0, 0.0);
    }
    x
}

#[test]
fn events_at_irregular_times_over_a_bed_are_found_to_two_milliseconds() {
    let r = run(pings(18.0, 0.01, 0.03));
    assert_eq!(r.events.len(), TIMES.len(), "{:?}", r.events.iter().map(|e| e.start_s).collect::<Vec<_>>());
    for (e, t) in r.events.iter().zip(TIMES) {
        assert!((e.start_s - t).abs() < 0.002, "found at {} for {t}", e.start_s);
    }
    // The band is where the pings are, not where the pad is.
    assert!(r.band.0 > 450.0 && r.band.0 < 800.0 && r.band.1 > 1790.0, "{:?}", r.band);
    // With nothing but the bed, nothing is found.
    assert!(run(bed(3.8, 0.01, 0.03)).events.is_empty());
    // Nor in half a minute of hiss alone, whose every bin flutters.
    let hiss = run(bed(30.0, 0.05, 0.0));
    assert!(
        hiss.events.is_empty(),
        "{:?}",
        hiss.events.iter().map(|e| (e.start_s, e.over_floor_db)).collect::<Vec<_>>()
    );
}

#[test]
fn a_damped_sine_gives_back_its_attack_decay_and_width() {
    // 1 kHz, a 5 ms straight rise (4 ms from 10% to 90%), tau 25 ms:
    // 8.686 / 25 = 0.347 dB/ms, a -3 dB width of 1 / (pi tau) = 12.7 Hz, Q 78.5.
    let mut x = vec![0.0f32; at(2.0)];
    for t in [0.2, 0.6, 1.0, 1.4] {
        ping(&mut x, t, 1000.0, 25.0, 0.5, 5.0, 0.0);
    }
    let r = run(x);
    assert_eq!(r.events.len(), 4);
    for e in &r.events {
        let i = &e.inside;
        assert!((val(i.attack_ms, "attack") - 4.0).abs() < 0.5, "attack {:?}", i.attack_ms);
        let rate = val(i.decay_db_ms, "decay");
        assert!((rate / 0.347 - 1.0).abs() < 0.03, "decay {rate} dB/ms");
        assert!(val(i.decay_r2, "r2") > 0.99, "an exponential is straight in dB: {:?}", i.decay_r2);
        assert!((val(i.t20_ms, "t20") - 57.6).abs() < 4.0, "-20 dB at {:?}", i.t20_ms);
        assert!((i.start_hz - 1000.0).abs() < 2.0 && i.bend_st.abs() < 0.05, "{} Hz, bend {}", i.start_hz, i.bend_st);
        assert_eq!(i.shape, inside::Shape::Flat);
        assert!((val(i.bandwidth_hz, "width") / 12.73 - 1.0).abs() < 0.1, "width {:?}", i.bandwidth_hz);
        assert!((val(i.q, "q") / 78.5 - 1.0).abs() < 0.1, "Q {:?}", i.q);
        assert!((val(i.ring_q, "ring q") / 78.5 - 1.0).abs() < 0.03, "Q from the decay {:?}", i.ring_q);
    }
    // Struck with no rise at all, it reads under a millisecond, as a bound:
    // eight tenths of a period is as fast as the band rises.
    let mut x = vec![0.0f32; at(1.0)];
    ping(&mut x, 0.3, 1000.0, 25.0, 0.5, 0.0, 0.0);
    let r = run(x);
    assert!(matches!(r.events[0].inside.attack_ms, Fig::AtMost(v) if v < 1.0), "{:?}", r.events[0].inside.attack_ms);
    // And a quarter of the time constant is four times the decay rate.
    let mut x = vec![0.0f32; at(1.0)];
    ping(&mut x, 0.3, 1000.0, 6.25, 0.5, 0.0, 0.0);
    let rate = val(run(x).events[0].inside.decay_db_ms, "decay");
    assert!((rate / 1.39 - 1.0).abs() < 0.05, "decay {rate} dB/ms");
}

#[test]
fn on_damped_sines_every_value_is_near_the_truth_and_every_bound_holds_it() {
    // Pitches 50 Hz to 12 kHz, time constants 2 to 150 ms: inside a measure's
    // domain the value (`must`), outside it a bound on the right side or
    // nothing. A measure that refused everywhere would fail here.
    let holds = |f: Fig, truth: f32, tol: f32, must: bool, what: &str| match f {
        Fig::Value(v) => assert!((v / truth - 1.0).abs() < tol, "{what}: {v} for {truth}"),
        _ if must => panic!("{what}: {f:?} where a value is due, for {truth}"),
        Fig::AtMost(v) => assert!(truth <= v * 1.01, "{what}: at most {v} for {truth}"),
        Fig::AtLeast(v) => assert!(truth >= v * 0.99, "{what}: at least {v} for {truth}"),
        Fig::No(_) => {}
    };
    let mut values = 0;
    for hz in [50.0f32, 110.0, 400.0, 1000.0, 5000.0, 12000.0] {
        for tau in [2.0f32, 6.0, 25.0, 150.0] {
            let gap = (tau * 0.014).max(0.5);
            let mut x = vec![0.0f32; at(0.3 + 4.0 * gap + 0.9)];
            for k in 0..4 {
                ping(&mut x, 0.3 + gap * k as f32, hz, tau, 0.4, 0.0, 0.0);
            }
            let r = run(x);
            assert_eq!(r.events.len(), 4, "{hz} Hz, tau {tau}");
            let what = |m: &str| format!("{hz} Hz, tau {tau}: {m}");
            // The domains the docs state: a decay slower than 0.7 of the
            // fastest the band follows; a pitch (and so a Q) with six
            // cycles above -20 dB; the whole sound's decay with a time
            // constant of 15 cycles and 15 ms.
            let slow = 8.686 / tau < 0.7 * inside::fastest_decay(hz);
            let pitched = slow && 2.3 * tau * hz / 1000.0 >= 6.0;
            let whole = tau >= 15.0 * (1000.0 / hz).max(1.0);
            values += [slow, pitched, whole].iter().filter(|v| **v).count();
            for e in &r.events {
                let i = &e.inside;
                holds(i.decay_db_ms, 8.686 / tau, 0.03, slow, &what("decay"));
                holds(i.t20_ms, tau * 10f32.ln(), 0.05, slow, &what("fall to -20"));
                holds(i.whole_decay_db_ms, 8.686 / tau, 0.03, whole, &what("whole decay"));
                holds(i.bandwidth_hz, 1000.0 / (std::f32::consts::PI * tau), 0.05, pitched, &what("width"));
                holds(i.q, std::f32::consts::PI * hz * tau / 1000.0, 0.05, pitched, &what("Q"));
                holds(i.ring_q, std::f32::consts::PI * hz * tau / 1000.0, 0.03, pitched, &what("ring Q"));
                holds(i.start, hz, 0.015, pitched, &what("start pitch"));
                // Struck with no rise: 0 ms is under every attack bound,
                // and a bound is what there is.
                assert!(
                    matches!(i.attack_ms, Fig::AtMost(v) if v < 1.25 * inside::attack_floor_ms(hz)),
                    "{}: {:?}",
                    what("attack"),
                    i.attack_ms
                );
                assert!(!matches!(i.tail_db, Fig::Value(_)), "{}: {:?}", what("tail"), i.tail_db);
                // No second stage: a bound under -40 dB wherever the decay is read.
                if slow {
                    assert!(
                        matches!(i.stage2_db, Fig::AtMost(v) if v < -40.0),
                        "{}: {:?}",
                        what("second stage"),
                        i.stage2_db
                    );
                }
                // The spectrum rows of a pure sine, on every one of the
                // four events: purity a bound well up, no harmonic over
                // -40 dB where harmonics are resolved, the centroid on it.
                if pitched {
                    assert!(matches!(i.tonal_db, Fig::AtLeast(v) if v > 9.0), "{}: {:?}", what("purity"), i.tonal_db);
                    // A damped sine that starts at a zero crossing has more
                    // under its pitch than over it, the more the lower its Q.
                    let q = std::f32::consts::PI * hz * tau / 1000.0;
                    holds(i.centroid_hz, hz, if q >= 30.0 { 0.02 } else { 0.06 }, true, &what("centroid"));
                    // No harmonic: a bound wherever harmonics are resolved,
                    // under -30 dB where its own skirt at 2 f is (Q of 30 up).
                    if (110.0..11_000.0).contains(&hz) {
                        let under = if q >= 30.0 { -30.0 } else { -12.0 };
                        assert!(
                            matches!(i.h2_db, Fig::AtMost(v) if v < under),
                            "{}: {:?}",
                            what("2nd harmonic"),
                            i.h2_db
                        );
                    }
                }
            }
        }
    }
    // Of the 24 cells, 17 are in the decay's domain, 16 in the pitch's, 8
    // in the whole decay's.
    assert_eq!(values, 41);
}

#[test]
fn low_notes_refuse_what_their_band_cannot_resolve() {
    // At 110 Hz the attack band rises no faster than 7 ms: an instant onset
    // and a 4 ms one both read as "at most", and nothing is advised.
    let make = |attack: f32| {
        let mut x = vec![0.0f32; at(4.0)];
        for k in 0..4 {
            ping(&mut x, 0.3 + 0.9 * k as f32, 110.0, 80.0, 0.4, attack, 0.0);
        }
        run(x)
    };
    let (instant, five) = (make(0.0), make(5.0));
    for r in [&instant, &five] {
        assert!(
            r.events.iter().all(|e| matches!(e.inside.attack_ms, Fig::AtMost(_))),
            "{:?}",
            r.events[0].inside.attack_ms
        );
    }
    assert!(advice_of(&instant, &five).iter().all(|l| !l.starts_with("attack")), "{:?}", advice_of(&instant, &five));
    // A slow one is read: 15 ms of rise is 12 ms from 10 to 90%.
    let slow = make(15.0);
    let a = val(slow.events[0].inside.attack_ms, "attack");
    assert!((a / 12.0 - 1.0).abs() < 0.15, "attack {a}");
    // A 2 ms decay at 110 Hz is faster than its band: a bound, and no
    // skirt-dependent figure.
    let mut x = vec![0.0f32; at(3.0)];
    for k in 0..4 {
        ping(&mut x, 0.3 + 0.6 * k as f32, 110.0, 2.0, 0.4, 0.0, 0.0);
    }
    let r = run(x);
    for e in &r.events {
        assert!(matches!(e.inside.decay_db_ms, Fig::AtLeast(_) | Fig::No(_)), "{:?}", e.inside.decay_db_ms);
        assert!(e.inside.tonal_db.value().is_none() && e.inside.h2_db.value().is_none(), "{:?}", e.inside.h2_db);
    }
    // At 50 Hz a ping of 25 ms has under four cycles above -20 dB: no pitch.
    let mut x = vec![0.0f32; at(3.0)];
    for k in 0..4 {
        ping(&mut x, 0.3 + 0.6 * k as f32, 50.0, 25.0, 0.4, 0.0, 0.0);
    }
    let r = run(x);
    for e in &r.events {
        match e.inside.start {
            Fig::Value(hz) => assert!((hz / 50.0 - 1.0).abs() < 0.01, "{hz}"),
            Fig::No(_) => {}
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_bend_is_followed_to_a_few_cents() {
    // Falling 30 semitones a second: three semitones over the 100 ms it sounds.
    let mut x = vec![0.0f32; at(1.5)];
    ping(&mut x, 0.4, 1400.0, 40.0, 0.5, 0.0, -30.0);
    let r = run(x);
    let e = &r.events[0];
    let truth = |ms: f32| 1400.0 * 2f32.powf(-30.0 * ms * 0.001 / 12.0);
    assert!(e.inside.pitch.len() > 30, "{} readings", e.inside.pitch.len());
    for &(ms, hz) in &e.inside.pitch {
        let cents = 1200.0 * (hz / truth(ms)).log2();
        assert!(cents.abs() < 6.0, "{cents} cents off at {ms} ms");
    }
    let (first, last) = (e.inside.pitch[0].0, e.inside.pitch[e.inside.pitch.len() - 1].0);
    let expect = -0.030 * (last - first);
    assert!(expect < -2.0, "the readings span {first}..{last} ms");
    assert!((e.inside.bend_st - expect).abs() < 0.2, "bend {} for {expect}", e.inside.bend_st);
    assert_eq!(e.inside.shape, inside::Shape::Straight);
    // A width with the glide taken out is as wide as the tracker's own miss:
    // on a note that bends there is none, and no Q from one.
    for f in [e.inside.bandwidth_hz, e.inside.q] {
        assert!(matches!(f, Fig::No(why) if why.starts_with("its pitch bends")), "{f:?}");
    }
    // The decay's Q is at the pitch it ends on.
    let ring = val(e.inside.ring_q, "ring Q");
    assert!((ring / (std::f32::consts::PI * e.inside.end_hz * 0.040) - 1.0).abs() < 0.03, "{ring}");
}

/// A start pitch is the truth within 8%, or a bound the truth is inside --
/// one that says at least 60% of it for a sweep the tool reads (under a
/// tenth of its frequency a cycle); a bend likewise within 1.5 st or a bound.
fn start_holds(f: Fig, truth: f32, handled: bool, what: &str) {
    let least = if handled { 0.6 } else { 0.0 };
    match f {
        Fig::Value(v) => assert!((v / truth - 1.0).abs() < 0.08, "{what}: start {v} for {truth}"),
        Fig::AtLeast(v) => assert!(v <= truth * 1.01 && v >= least * truth, "{what}: start at least {v} for {truth}"),
        other => panic!("{what}: start {other:?} for {truth}"),
    }
}

fn bend_holds(f: Fig, truth: f32, handled: bool, what: &str) {
    match f {
        Fig::Value(v) => assert!((v - truth).abs() < 1.5, "{what}: bend {v} for {truth}"),
        Fig::AtMost(v) => {
            assert!(truth <= v + 0.3 && (!handled || v < 0.5 * truth), "{what}: bend at most {v} for {truth}")
        }
        other => panic!("{what}: bend {other:?} for {truth}"),
    }
}

#[test]
fn a_kick_sweep_and_a_zap_are_followed_from_their_start() {
    // (from, to, pitch time constant, level time constant, what it falls to
    // -40 dB in): kicks whose spectrogram frames are longer than the sweep,
    // a zap, and a kick faster than the fastest sweep read.
    for (f0, f1, tau_f, tau_a, what) in [
        (200.0f32, 50.0f32, 20.0f32, 150.0f32, "kick 200-50"),
        (150.0, 45.0, 40.0, 200.0, "kick 150-45"),
        (400.0, 50.0, 10.0, 150.0, "kick 400-50"),
        (2000.0, 500.0, 20.0, 80.0, "zap 2000-500"),
        (400.0, 40.0, 3.0, 150.0, "kick 400-40 in 3 ms"),
    ] {
        let mut x = vec![0.0f32; at(4.0)];
        for k in 0..4 {
            sweep(&mut x, 0.3 + 0.9 * k as f32, f0, f1, tau_f, tau_a, 0.5);
        }
        let r = run(x);
        assert_eq!(r.events.len(), 4, "{what}");
        // The pitch over the stretch above -20 dB: from f0 to where the sweep
        // is when the level is 20 dB down.
        let t20 = tau_a * 10f32.ln();
        let at20 = f1 + (f0 - f1) * (-t20 / tau_f).exp();
        let bend = 12.0 * (at20 / f0).log2();
        for e in &r.events {
            let i = &e.inside;
            // The share of its frequency the sweep moves in its first cycle.
            let share = (f0 - f1) / tau_f * (1000.0 / f0) / f0;
            let handled = share <= inside::FASTEST_SWEEP;
            // A sweep over before one cycle of where it lands is no glide to
            // read: it is the landing note, and what came before is the burst.
            let landed = tau_f * 3.0 < 1000.0 / f1;
            if landed && i.start.value().is_some_and(|v| (v / f1 - 1.0).abs() < 0.08) {
                continue;
            }
            start_holds(i.start, f0, handled, what);
            bend_holds(i.bend, bend, handled, what);
            let decay = val(i.decay_db_ms, what);
            assert!((decay / (8.686 / tau_a) - 1.0).abs() < 0.05, "{what}: decay {decay}");
            let len = (e.end_s - e.start_s) * 1000.0;
            let to40 = tau_a * 100f32.ln();
            assert!((len / to40 - 1.0).abs() < 0.1, "{what}: length {len} for {to40}");
            assert!(!matches!(i.tail_db, Fig::Value(_)), "{what}: a dry sweep has no tail: {:?}", i.tail_db);
            assert!(!i.lost, "{what}");
        }
    }
}

#[test]
fn noise_struck_with_the_event_lowers_its_tonal_reading_by_what_was_added() {
    let make = |noise: f32| {
        let mut x = vec![0.0f32; at(2.0)];
        let mut n = Noise(3);
        for t in [0.3, 0.8, 1.3] {
            ping(&mut x, t, 1000.0, 25.0, 0.4, 2.0, 0.0);
            // Noise with the ping's own envelope: its power against the
            // sine's is noise^2 / 3 over 1 / 2.
            for i in 0..at(0.3) {
                let s = i as f32 / SR;
                x[at(t) + i] += 0.4 * noise * (s * 500.0).min(1.0) * (-s * 40.0).exp() * n.next();
            }
        }
        let r = run(x);
        assert_eq!(r.events.len(), 3);
        median_of(&r, "tonal_db")
    };
    // A damped sine alone is as pure as can be told: a bound, well up.
    let clean = make(0.0);
    assert!(matches!(clean, Summary::AtLeast(v, _) if v > 12.0), "a damped sine alone: {clean:?}");
    // Noise 3 dB under the sine: (0.867^2 / 3) / 0.5 = 0.5.
    let noisy = make(0.867).median().expect("a value");
    assert!((noisy - 3.0).abs() < 1.5, "{noisy} dB with noise 3 dB under");
    // And 10 dB under.
    let less = make(0.387).median().expect("a value");
    assert!((less - 10.0).abs() < 2.0, "{less} dB with noise 10 dB under");
}

#[test]
fn harmonics_are_read_against_the_fundamental() {
    let mut x = vec![0.0f32; at(1.5)];
    for t in [0.2, 0.6, 1.0] {
        ping(&mut x, t, 900.0, 30.0, 0.4, 1.0, 0.0);
        ping(&mut x, t, 1800.0, 30.0, 0.04, 1.0, 0.0);
        ping(&mut x, t, 2700.0, 30.0, 0.0126, 1.0, 0.0);
    }
    let r = run(x);
    let e = &r.events[0];
    assert!((e.inside.start_hz - 900.0).abs() < 3.0, "{}", e.inside.start_hz);
    assert!((val(e.inside.h2_db, "h2") + 20.0).abs() < 1.5, "2nd {:?}", e.inside.h2_db);
    assert!((val(e.inside.h3_db, "h3") + 30.0).abs() < 2.0, "3rd {:?}", e.inside.h3_db);
}

/// Six pings at 1 kHz with a planted 2nd harmonic 20 dB down and noise
/// struck with them `noise` of their level (0.25: 14 dB down), over a
/// white bed `bed_db` under the ping.
fn coloured(bed_db: f32, seed: u32) -> Report {
    coloured_with(0.25, bed_db, seed)
}

fn coloured_with(noise: f32, bed_db: f32, seed: u32) -> Report {
    let mut x = vec![0.0f32; at(6.0)];
    let mut n = Noise(99);
    for k in 0..6 {
        let t = 0.4 + 0.83 * k as f32;
        ping(&mut x, t, 1000.0, 40.0, 0.3, 2.0, 0.0);
        ping(&mut x, t, 2000.0, 40.0, 0.03, 2.0, 0.0);
        for i in 0..at(0.4) {
            let s = i as f32 / SR;
            x[at(t) + i] += 0.3 * noise * (s * 500.0).min(1.0) * (-s * 25.0).exp() * n.next();
        }
    }
    // The ping's peak is 0.212 rms; the bed's rms is amp / sqrt 3.
    let amp = 0.212 * 10f32.powf(bed_db / 20.0) * 3f32.sqrt();
    hiss(&mut x, amp, seed);
    run(x)
}

#[test]
fn purity_and_harmonics_hold_as_the_bed_rises_until_they_are_withheld() {
    // Each event's noise is its own, so each is held against its own reading
    // with no bed; the same six events come back as the bed rises 76 dB.
    let quiet = coloured(-70.0, 1);
    assert_eq!(quiet.events.len(), 6);
    let h2_0: Vec<f32> = quiet.events.iter().map(|e| val(e.inside.h2_db, "h2")).collect();
    let ton_0: Vec<f32> = quiet.events.iter().map(|e| val(e.inside.tonal_db, "tonal")).collect();
    let cen_0: Vec<f32> = quiet.events.iter().map(|e| val(e.inside.centroid_hz, "centroid")).collect();
    let mv_0: Vec<f32> = quiet.events.iter().map(|e| val(e.inside.centroid_move_st, "move")).collect();
    for v in &h2_0 {
        assert!((v + 20.0).abs() < 1.0, "h2 {v} for a planted -20");
    }
    let mut last_values = usize::MAX;
    for bed_db in [-60.0, -50.0, -40.0, -30.0, -20.0, -10.0, 0.0, 6.0] {
        let r = coloured(bed_db, 2);
        if bed_db <= -20.0 {
            assert_eq!(r.events.len(), 6, "bed {bed_db}");
        }
        let mut values = 0;
        for e in &r.events {
            let Some(k) = quiet.events.iter().position(|q| (q.start_s - e.start_s).abs() < 0.03) else { continue };
            let x = &e.inside;
            match x.h2_db {
                Fig::Value(v) => {
                    assert!((v - h2_0[k]).abs() < 1.0, "bed {bed_db}: h2 {v} for {}", h2_0[k]);
                    values += 1;
                }
                Fig::AtMost(v) => assert!(v >= h2_0[k] - 1.0, "bed {bed_db}: a bound under the truth {v}"),
                Fig::AtLeast(v) => panic!("bed {bed_db}: h2 at least {v}"),
                Fig::No(_) => {}
            }
            match x.tonal_db {
                Fig::Value(v) => assert!((v - ton_0[k]).abs() < 1.0, "bed {bed_db}: tonal {v} for {}", ton_0[k]),
                Fig::AtLeast(v) => assert!(v <= ton_0[k] + 1.0, "bed {bed_db}: a bound over the truth {v}"),
                Fig::AtMost(v) => panic!("bed {bed_db}: tonal at most {v}"),
                Fig::No(_) => {}
            }
            if let Fig::Value(c) = x.centroid_hz {
                assert!((12.0 * (c / cen_0[k]).log2()).abs() < 0.5, "bed {bed_db}: centroid {c} for {}", cen_0[k]);
            }
            if let Fig::Value(m) = x.centroid_move_st {
                assert!((m - mv_0[k]).abs() < 1.0, "bed {bed_db}: the centroid moves {m} st for {}", mv_0[k]);
            }
        }
        // Read wherever the event stands 30 dB over the whole bed (the gate's
        // need for what is read from the whole spectrum); with the bed 20 dB
        // under it and louder, never a number.
        if bed_db <= -40.0 {
            assert_eq!(values, 6, "bed {bed_db}: the 2nd harmonic stands clear of the bed and is not read");
        }
        if bed_db >= -20.0 {
            assert_eq!(values, 0, "bed {bed_db}: {}", whys(&r));
            for e in &r.events {
                for f in [e.inside.h2_db, e.inside.tonal_db, e.inside.centroid_hz, e.inside.burst_db] {
                    assert!(matches!(f, Fig::No(why) if gate::is_gate_reason(why)), "bed {bed_db}: {f:?}");
                }
            }
        }
        last_values = values;
    }
    assert_eq!(last_values, 0, "a bed louder than the ping, and the 2nd harmonic is still read as a number");
    // A pure ping has no harmonic to read: never a number for one, at any bed.
    for bed_db in [-90.0, -50.0, -30.0] {
        let mut x = vec![0.0f32; at(6.0)];
        for k in 0..6 {
            ping(&mut x, 0.4 + 0.83 * k as f32, 1000.0, 25.0, 0.3, 2.0, 0.0);
        }
        hiss(&mut x, 0.212 * 10f32.powf(bed_db / 20.0) * 3f32.sqrt(), 5);
        let r = run(x);
        for e in &r.events {
            assert!(
                e.inside.h2_db.value().is_none() && e.inside.h3_db.value().is_none(),
                "bed {bed_db}: {:?}",
                e.inside.h2_db
            );
            assert!(e.inside.burst_db.value().is_none(), "bed {bed_db}: burst {:?}", e.inside.burst_db);
        }
    }
    // Only the bed differs: nothing to advise.
    let (a, b) = (coloured(-60.0, 3), coloured(-30.0, 4));
    assert!(advice_of(&a, &b).is_empty(), "{:?}", advice_of(&a, &b));
}

#[test]
fn the_level_over_the_bed_and_in_the_mix() {
    // A steady tone at 1050 Hz, 0.02, in the ping's own band: a ping of 0.2 is 20 dB over it.
    let mut x: Vec<f32> = (0..at(2.0)).map(|i| 0.02 * (TAU * 1050.0 * i as f32 / SR).sin()).collect();
    for t in [0.5, 1.0, 1.5] {
        ping(&mut x, t, 1000.0, 30.0, 0.2, 1.0, 0.0);
    }
    let r = run(x);
    assert_eq!(r.events.len(), 3);
    for e in &r.events {
        assert!((e.inside.over_bed_db - 20.0).abs() < 1.5, "over the bed {}", e.inside.over_bed_db);
    }
    // In noise of 0.2 rms the same ping (0.141 rms at its peak) is 3 dB under
    // the mix; read in a band a few semitones wide, which a ping that is
    // already falling never quite fills, it comes out within 2 dB of that.
    let mut n = Noise(11);
    let mut x: Vec<f32> = (0..at(3.0)).map(|_| 0.2 * 1.732 * n.next()).collect();
    for t in [0.7, 1.5, 2.3] {
        ping(&mut x, t, 1000.0, 30.0, 0.2, 1.0, 0.0);
    }
    let r = run(x);
    assert_eq!(r.events.len(), 3, "{:?}", r.events.iter().map(|e| e.start_s).collect::<Vec<_>>());
    for e in &r.events {
        let v = val(e.inside.in_mix_db, "in the mix");
        assert!(v < -2.0 && v > -5.0, "in the mix {v}");
    }
}

#[test]
fn alone_the_mix_is_not_read_and_a_decay_change_is_advised_as_a_decay() {
    // The same ping, same level, alone: ringing 25 against 100 ms.
    let make = |tau: f32| {
        let mut x = vec![0.0f32; at(6.5)];
        for k in 0..6 {
            ping(&mut x, 0.4 + 0.83 * k as f32, 1000.0, tau, 0.3, 2.0, 0.0);
        }
        run(x)
    };
    let (a, b) = (make(25.0), make(100.0));
    for e in a.events.iter().chain(&b.events) {
        assert!(matches!(e.inside.in_mix_db, Fig::No(_)), "{:?}", e.inside.in_mix_db);
    }
    let lines = advice_of(&a, &b);
    assert!(lines.iter().any(|l| l.starts_with("decay")), "{lines:?}");
    for l in &lines {
        assert!(
            l.starts_with("decay") || l.starts_with("Q ") || l.starts_with("length"),
            "only the decay changed: {l}"
        );
    }
}

#[test]
fn where_an_event_sits_between_the_speakers() {
    let mut l = vec![0.0f32; at(1.5)];
    for t in [0.2, 0.6, 1.0] {
        ping(&mut l, t, 1200.0, 25.0, 0.4, 1.0, 0.0);
    }
    // Half as loud on the right: 6 dB to the left, and the same wave.
    let r: Vec<f32> = l.iter().map(|v| 0.5 * v).collect();
    let rep = measure(l.clone(), r, &Options::default(), true);
    for e in &rep.events {
        assert!((e.inside.pan_db - 6.02).abs() < 0.2, "pan {}", e.inside.pan_db);
        assert!(val(e.inside.corr, "corr") > 0.99, "correlation {:?}", e.inside.corr);
        // Side (0.25) over mid (0.75): -9.5 dB.
        assert!((val(e.inside.side_mid_db, "side") + 9.54).abs() < 0.3, "{:?}", e.inside.side_mid_db);
    }
    // Panned 3 dB left against centred: the side it has is the pan's, and
    // the advice says pan, not stereo spread.
    let centre = measure(l.clone(), l.clone(), &Options::default(), true);
    let right: Vec<f32> = l.iter().map(|v| v * 10f32.powf(-3.0 / 20.0)).collect();
    let panned = measure(l.clone(), right, &Options::default(), true);
    let lines = advice_of(&centre, &panned);
    assert!(lines.iter().any(|l| l.contains("off centre")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("stereo spread")), "{lines:?}");
    // The right a different ping at the same time: nothing shared.
    let mut other = vec![0.0f32; at(1.5)];
    for t in [0.2, 0.6, 1.0] {
        ping(&mut other, t, 1236.0, 25.0, 0.4, 1.0, 0.0);
    }
    let rep = measure(l.clone(), other, &Options::default(), true);
    assert!(val(rep.events[0].inside.corr, "corr").abs() < 0.5, "correlation {:?}", rep.events[0].inside.corr);
    // Hard left: no correlation to read, and side is as loud as mid.
    let rep = measure(l.clone(), vec![0.0; l.len()], &Options::default(), true);
    for e in &rep.events {
        assert!(matches!(e.inside.corr, Fig::No(_)), "{:?}", e.inside.corr);
        assert!(val(e.inside.side_mid_db, "side").abs() < 0.3, "{:?}", e.inside.side_mid_db);
    }
    // Left and right in antiphase: the sum is silence, the file is not.
    let neg: Vec<f32> = l.iter().map(|v| -v).collect();
    let rep = measure(l, neg, &Options::default(), true);
    assert_eq!(rep.events.len(), 3, "antiphase");
    assert!(rep.note.is_some_and(|n| n.contains("antiphase")));
    // All side and no mid: the width is past what a ratio can say.
    assert!(
        matches!(rep.events[0].inside.side_mid_db, Fig::AtLeast(v) if v >= 60.0),
        "{:?}",
        rep.events[0].inside.side_mid_db
    );
    // And the correlation of the two channels is -1, not "nothing to read".
    assert!(val(rep.events[0].inside.corr, "corr") < -0.99, "{:?}", rep.events[0].inside.corr);
}

fn echoed(interval: f32, gain: f32) -> Vec<f32> {
    let mut x = bed(6.0, 0.002, 0.0);
    for (k, t) in [0.3f32, 1.31, 2.07, 3.2, 4.15].iter().enumerate() {
        let mut amp = 0.4;
        for n in 0..5 {
            ping(&mut x, t + n as f32 * interval, 900.0 + 130.0 * k as f32, 12.0, amp, 0.5, 0.0);
            amp *= gain;
        }
    }
    x
}

#[test]
fn a_delay_gives_back_its_time_and_its_loss() {
    // Every 170 ms, half as loud each time: 6 dB a repeat.
    let r = run(echoed(0.170, 0.5));
    let d = r.delay.as_ref().expect("a delay");
    assert!((d.interval_ms - 170.0).abs() < 1.5, "interval {}", d.interval_ms);
    assert!((d.first_db + 6.02).abs() < 1.0, "first {}", d.first_db);
    assert!((d.per_repeat_db.unwrap() + 6.02).abs() < 1.0, "per repeat {:?}", d.per_repeat_db);
    assert!(d.ambiguous.is_none());
    // Another time and another loss read as themselves.
    let r = run(echoed(0.233, 0.708));
    let d = r.delay.as_ref().expect("a delay");
    assert!((d.interval_ms - 233.0).abs() < 1.5, "interval {}", d.interval_ms);
    assert!((d.first_db + 3.0).abs() < 1.0, "first {}", d.first_db);
    // And pings with no echo have none, however long they ring: a decay is
    // shaped like itself later on, and is no repeat.
    assert!(run(pings(18.0, 0.002, 0.0)).delay.is_none());
    for tau in [40.0, 120.0] {
        let r = run(pings(tau, 0.002, 0.0));
        assert!(r.delay.is_none(), "tau {tau}: {:?}", r.delay.as_ref().map(|d| (d.interval_ms, d.first_db)));
    }
    // What tells a repeat from the event's own decay: a dip before it. A
    // ping 50 ms on is 17 dB down and shaped like itself, and no repeat; the
    // same ping with an echo at 170 ms dips before the echo.
    for (echo, expect) in [(false, false), (true, true)] {
        let mut x = vec![0.0f32; at(2.0)];
        ping(&mut x, 0.5, 1000.0, 25.0, 0.4, 0.5, 0.0);
        if echo {
            ping(&mut x, 0.67, 1000.0, 25.0, 0.2, 0.5, 0.0);
        }
        let r = run(x.clone());
        let e = &r.events[0];
        let found = inside::Ctx {
            left: &x,
            right: &x,
            sign: 1.0,
            mono: &x,
            stft: &Stft::new(&x, 2048, 256),
            floor: &Floor::new(&Stft::new(&x, 2048, 256)),
        };
        let lag = if echo { 0.17 } else { 0.05 } * SR;
        let (a, b) = (at(0.5), at(0.5) + lag as usize);
        let level = |t: f32| 0.4 * (-t / 0.025).exp();
        let one = if echo { 0.2 } else { level(0.05) };
        let dips = inside::dips_before(&found, e, lag as f64, a, b, one, inside::cutoff_for(1000.0));
        assert_eq!(dips, expect, "echo {echo}");
    }
    // A dry snare: a 200 Hz body and a burst of wires, every 0.968 s.
    let mut x = vec![0.0f32; at(8.0)];
    let mut n = Noise(13);
    for k in 0..8 {
        let t0 = 0.48 + 0.968 * k as f32;
        ping(&mut x, t0, 200.0, 25.0, 0.4, 0.0, 0.0);
        for i in 0..at(0.3) {
            x[at(t0) + i] += 0.5 * (-(i as f32) / SR / 0.02).exp() * n.next();
        }
    }
    let r = run(x);
    assert!(r.delay.is_none(), "a dry snare: {:?}", r.delay.as_ref().map(|d| (d.interval_ms, d.first_db)));
}

#[test]
fn a_delay_on_one_pitch_on_a_grid_is_not_read_as_the_note_spacing() {
    // 127.2 BPM eighths of one note, a 353.7 ms delay (three sixteenths),
    // 6 dB a repeat: the notes and the repeats interleave.
    let s = 60.0 / 127.2 / 4.0;
    let mut x = bed(14.0, 0.002, 0.0);
    for i in (0..48).step_by(2) {
        let mut amp = 0.3;
        for n in 0..5 {
            ping(&mut x, 0.3 + i as f32 * s + n as f32 * 0.3537, 1000.0, 15.0, amp, 0.5, 0.0);
            amp *= 0.5;
        }
    }
    let r = run(x);
    if let Some(d) = &r.delay {
        assert!(d.ambiguous.is_some() || (d.interval_ms - 353.7).abs() < 2.0, "a wrong time given as a delay: {d:?}");
    }
    // On a grid of several pitches the delay is read as itself, or said to
    // be ambiguous; never its second repeat, nor the notes' own spacing.
    let phrase = |bpm: f32, steps: &[usize], pitches: &[f32]| {
        let s = 60.0 / bpm / 4.0;
        let last = 0.3 + *steps.last().unwrap() as f32 * s;
        let mut x = bed(last + 2.5, 0.002, 0.0);
        for (k, i) in steps.iter().enumerate() {
            let mut amp = 0.3;
            for n in 0..5 {
                ping(&mut x, 0.3 + *i as f32 * s + n as f32 * 0.3537, pitches[k % pitches.len()], 15.0, amp, 0.5, 0.0);
                amp *= 0.5;
            }
        }
        run(x)
    };
    let five = [900.0, 1030.0, 1160.0, 1290.0, 1420.0];
    let syncopated: Vec<usize> = (0..48).filter(|i| [0, 3, 6, 8, 11, 14].contains(&(i % 16))).collect();
    let eighths: Vec<usize> = (0..48).step_by(2).collect();
    for (bpm, steps, pitches, what) in [
        (140.0, &eighths, &five[..], "140 BPM eighths, five pitches"),
        (127.2, &syncopated, &five[..], "127.2 BPM syncopated, five pitches"),
        (127.2, &syncopated, &[1000.0][..], "127.2 BPM syncopated, one pitch"),
    ] {
        let r = phrase(bpm, steps, pitches);
        if let Some(d) = &r.delay {
            assert!(d.ambiguous.is_some() || (d.interval_ms - 353.7).abs() < 2.0, "{what}: {d:?}");
        }
    }
    // Two equal pings are not a note and its echo.
    let mut x = bed(3.0, 0.03, 0.0);
    for t in [0.4, 1.23] {
        ping(&mut x, t, 1000.0, 25.0, 0.3, 2.0, 0.0);
    }
    assert!(run(x).delay.is_none());
}

#[test]
fn a_tail_is_what_is_left_beyond_the_decay_and_a_dry_event_has_none() {
    // Dry: whatever the decay, no tail.
    for tau in [10.0, 25.0, 100.0, 400.0] {
        let gap = (tau * 0.014f32).max(0.5);
        let mut x = vec![0.0f32; at(0.3 + 4.0 * gap + 1.0)];
        for k in 0..4 {
            ping(&mut x, 0.3 + gap * k as f32, 1000.0, tau, 0.4, 0.5, 0.0);
        }
        for e in &run(x).events {
            assert!(!matches!(e.inside.tail_db, Fig::Value(_)), "tau {tau}: {:?}", e.inside.tail_db);
        }
    }
    // Dry pings four semitones apart, 600 ms apart: the next one's onset is
    // in each one's tail window, and no tail is read.
    let mut x = vec![0.0f32; at(7.5)];
    for k in 0..11 {
        ping(&mut x, 0.4 + 0.6 * k as f32, [800.0, 1000.0, 1260.0, 1587.0][k % 4], 100.0, 0.2, 2.0, 0.0);
    }
    for e in &run(x).events {
        assert!(!matches!(e.inside.tail_db, Fig::Value(_)), "at {}: {:?}", e.start_s, e.inside.tail_db);
    }
    // Wet: a tail at the ping's pitch, 20 and 30 dB down, falling over 300 ms.
    let tau = 15.0f32;
    for wet_gain in [0.1f32, 0.0316] {
        let mut x = vec![0.0f32; at(4.0)];
        let mut n = Noise(5);
        for t in [0.3f32, 1.5, 2.7] {
            ping(&mut x, t, 1000.0, tau, 0.4, 0.5, 0.0);
            let mut phase = 0.0f32;
            for i in 0..at(0.9) {
                let s = i as f32 / SR;
                phase = (phase + (1000.0 + 15.0 * n.next()) / SR).fract();
                // A reverb builds up: no step where it starts.
                let swell = (s * 100.0).min(1.0);
                x[at(t + 0.03) + i] += 0.4 * wet_gain * swell * (-s / 0.3).exp() * (TAU * phase).sin();
            }
        }
        let r = run(x);
        assert_eq!(
            r.events.len(),
            3,
            "{:?}",
            r.events.iter().map(|e| (e.start_s, e.end_s, e.inside.overlap)).collect::<Vec<_>>()
        );
        // The truth: the tail's energy from 50 to 400 ms after the ping's own
        // decay is 20 dB down, against the ping's energy up to there. Energy
        // of a e^(-t / tau): a^2 tau / 2 over all of it.
        let t20 = tau * 10f32.ln() * 0.001;
        let own = 0.16 * 0.5 * tau * 0.001 * (1.0 - 0.01);
        let w2 = 0.16 * wet_gain * wet_gain;
        let wet = |a: f32, b: f32| w2 * 0.15 * ((-(a - 0.03) / 0.15).exp() - (-(b - 0.03) / 0.15).exp());
        let truth = 10.0 * (wet(t20 + 0.05, t20 + 0.4) / own).log10();
        for e in &r.events {
            let v = val(e.inside.tail_db, "wet tail");
            assert!((v - truth).abs() < 1.5, "wet {wet_gain}: tail {v} dB for {truth}");
            // The ping's own decay is read under the tail, not the tail's.
            let rate = val(e.inside.decay_db_ms, "decay");
            assert!((rate / (8.686 / tau) - 1.0).abs() < 0.03, "wet {wet_gain}: decay {rate}");
        }
    }
}

#[test]
fn struck_again_before_it_dies_the_event_says_so() {
    // The same dry ping (Q 314) every 150 ms: its width is the window's,
    // its Q from the decay still holds.
    let mut x = vec![0.0f32; at(7.0)];
    for k in 0..40 {
        ping(&mut x, 0.4 + 0.15 * k as f32, 1000.0, 100.0, 0.2, 2.0, 0.0);
    }
    let r = run(x);
    assert!(!r.events.is_empty());
    for e in &r.events {
        assert!(e.inside.overlap.is_some(), "at {}", e.start_s);
        assert!(e.inside.q.value().is_none() && e.inside.tonal_db.value().is_none(), "{:?}", e.inside.q);
        if let Fig::Value(q) = e.inside.ring_q {
            assert!((q / 314.0 - 1.0).abs() < 0.1, "Q from the decay {q}");
        }
    }
    // A roll faster than the re-strike rule: what is found is not passed
    // off as one clean event.
    let mut x = vec![0.0f32; at(5.0)];
    for k in 0..40 {
        ping(&mut x, 0.4 + 0.08 * k as f32, 1000.0, 100.0, 0.2, 2.0, 0.0);
    }
    let r = run(x);
    for e in &r.events {
        assert!(e.inside.overlap.is_some(), "a roll read as one clean event at {}", e.start_s);
        assert!(e.inside.q.value().is_none() && e.inside.tail_db.value().is_none(), "{:?}", e.inside.q);
    }
}

#[test]
fn events_in_the_first_milliseconds_are_read_without_falling_over() {
    // In a debug build the echo search once subtracted past zero here.
    for (t0, hz) in [(0.0f32, 1000.0f32), (0.005, 1000.0), (0.010, 1000.0), (0.015, 1000.0), (0.03, 80.0)] {
        let mut x = vec![0.0f32; at(3.0)];
        for t in [t0, 1.0, 2.0] {
            ping(&mut x, t, hz, 40.0, 0.3, 0.0, 0.0);
        }
        let r = run(x);
        assert!(
            r.events.first().is_some_and(|e| e.start_s < t0 + 0.02),
            "{t0} s at {hz} Hz: {:?}",
            r.events.iter().map(|e| e.start_s).collect::<Vec<_>>()
        );
    }
}

#[test]
fn one_or_two_events_are_held_against_the_estimators_error_not_a_spread() {
    let one = |seed: u32, n: usize| {
        let mut x = vec![0.0f32; at(3.0)];
        for k in 0..n {
            ping(&mut x, 0.4 + 0.83 * k as f32, 1000.0, 25.0, 0.3, 2.0, 0.0);
        }
        hiss(&mut x, 0.03, seed);
        run(x)
    };
    let (a, b) = (one(1, 1), one(2, 1));
    assert!(advice_of(&a, &b).is_empty(), "{:?}", advice_of(&a, &b));
    let (a, b) = (one(3, 2), one(4, 2));
    assert!(advice_of(&a, &b).is_empty(), "{:?}", advice_of(&a, &b));
}

/// A held sawtooth with 50 ms fades: naive (it folds) or summed from its
/// harmonics up to 20 kHz (it does not).
pub(super) fn saw(f0: f32, seconds: f32, naive: bool) -> Vec<f32> {
    let top = (20_000.0f32.min(0.45 * SR) / f0) as usize;
    (0..at(seconds))
        .map(|i| {
            let t = i as f32 / SR;
            let fade = (t * 20.0).min(1.0) * ((seconds - t) * 20.0).min(1.0);
            let v = if naive {
                2.0 * (f0 as f64 * i as f64 / SR as f64).fract() as f32 - 1.0
            } else {
                let ph = (f0 as f64 * i as f64 / SR as f64).fract() as f32;
                (1..=top).map(|k| (TAU * (ph * k as f32).fract()).sin() / k as f32).sum::<f32>() * -2.0
                    / std::f32::consts::PI
            };
            0.2 * fade * v
        })
        .collect()
}

#[test]
fn a_naive_saw_folds_and_a_band_limited_one_does_not() {
    for f0 in [55.0, 110.0, 220.0, 440.0, 1000.0, 1760.0, 3520.0] {
        let naive = run(saw(f0, 2.0, true));
        let c = &naive.clean;
        assert!(c.alias.is_some() || c.alias_unread.is_some(), "{f0} Hz naive: {:?}", c.lines());
        assert!(!c.lines().iter().any(|l| l.contains("nothing folded")), "{f0} Hz naive: {:?}", c.lines());
        assert!(c.alias.is_some(), "{f0} Hz naive: {:?}", c.lines());
        let clean = run(saw(f0, 2.0, false));
        assert!(clean.clean.alias.is_none(), "{f0} Hz band-limited: {:?}", clean.clean.alias);
    }
    // A naive square folds too; plucked naive saws, struck four times, as well.
    let square: Vec<f32> = saw(440.0, 2.0, true).iter().map(|v| if *v >= 0.0 { 0.2 } else { -0.2 }).collect();
    assert!(run(square).clean.alias.is_some(), "naive square");
    let mut plucks = vec![0.0f32; at(5.5)];
    for k in 0..4 {
        let s0 = at(0.3 + 1.25 * k as f32);
        for i in 0..at(0.8) {
            let t = i as f32 / SR;
            plucks[s0 + i] += 0.3 * (-t / 0.25).exp() * (2.0 * (440.0 * t).fract() - 1.0);
        }
    }
    let r = run(plucks);
    assert!(r.clean.alias.is_some(), "plucked naive saw: {:?}", r.clean.lines());
    // A file at another rate has been resampled on the way in: not looked at, and said.
    let x = saw(440.0, 2.0, true);
    let audio = crate::wav::Audio { rate: 48_000, left: x.clone(), right: x };
    let r = analyze(&audio, None, None, &Options::default()).unwrap();
    assert!(
        r.clean.alias.is_none() && r.clean.alias_unread.is_some_and(|w| w.contains("converted")),
        "{:?}",
        r.clean.lines()
    );
    // Five lines planted where folds land: too few to call aliasing, and
    // not "nothing folded back" either.
    let (sr, f0) = (SR as f64, SR as f64 / 42.3);
    let x: Vec<f32> = (0..at(3.0))
        .map(|i| {
            let t = i as f64 / sr;
            let fade = (t * 20.0).min(1.0) * ((3.0 - t) * 20.0).min(1.0);
            let tone = |hz: f64| (std::f64::consts::TAU * (hz * t).fract()).sin();
            let notes: f64 = (1..13).map(|k| tone(k as f64 * f0) / k as f64).sum();
            let folds: f64 = (24..29).map(|k| 0.0045 * tone(sr - k as f64 * f0)).sum();
            (0.15 * fade * (notes + folds)) as f32
        })
        .collect();
    let r = run(x);
    assert!(r.clean.alias.is_none(), "{:?}", r.clean.alias);
    assert!(
        r.clean.lines().iter().any(|l| l.contains("5 lines stand where folds would land")),
        "{:?}",
        r.clean.lines()
    );
    // Where a fold lands on the note's own harmonics nothing can be seen, and it is said.
    let r = run(saw(SR / 400.0, 2.0, true));
    assert!(
        r.clean.alias.is_some() || r.clean.alias_unread.is_some_and(|w| w.starts_with("not examined")),
        "{:?}",
        r.clean.lines()
    );
    // A pure sine has nothing to fold, even with lines planted where folds would land.
    let f0 = 1000.0f32;
    let x: Vec<f32> = (0..at(2.0))
        .map(|i| {
            let t = i as f32 / SR;
            let fade = (t * 20.0).min(1.0) * ((2.0 - t) * 20.0).min(1.0);
            let folds: f32 = (23..27).map(|k| 0.003 * (TAU * ((SR - k as f32 * f0) * t).fract()).sin()).sum();
            0.2 * fade * ((TAU * (f0 * t).fract()).sin() + folds)
        })
        .collect();
    assert!(run(x).clean.alias.is_none());
}

#[test]
fn a_steep_band_limited_edge_is_not_a_step_and_a_real_one_is() {
    for f0 in [55.0, 110.0, 220.0] {
        let r = run(saw(f0, 2.0, false));
        assert!(r.clean.steps.is_empty(), "{f0} Hz band-limited saw: {:?}", r.clean.steps);
    }
    // A naive saw's edges come round every period: they are not steps.
    assert!(run(saw(110.0, 2.0, true)).clean.steps.is_empty());
    // A jump in the middle of a band-limited saw is.
    let mut x = saw(110.0, 2.0, false);
    for v in x[at(1.3)..].iter_mut() {
        *v += 0.03;
    }
    let r = run(x);
    assert!(r.clean.steps.iter().any(|s| (s.at_s - 1.3).abs() < 0.001), "{:?}", r.clean.steps);
}

#[test]
fn a_step_dc_and_a_stepped_modulation_are_flagged_and_a_clean_signal_is_not() {
    let tone = |t: f32| 0.3 * (t * 4.0).min(1.0) * (TAU * 440.0 * t).sin();
    let clean: Vec<f32> = (0..at(3.0)).map(|i| tone(i as f32 / SR)).collect();
    let r = run(clean.clone());
    assert!(r.clean.findings().is_empty(), "{:?}", r.clean.findings());

    // The wave jumps by 0.03 at 1.7 s and stays there.
    let mut stepped = clean.clone();
    for v in stepped[at(1.7)..].iter_mut() {
        *v += 0.03;
    }
    let r = run(stepped);
    assert_eq!(r.clean.steps.len(), 1, "{:?}", r.clean.steps);
    assert!((r.clean.steps[0].at_s - 1.7).abs() < 0.001, "{:?}", r.clean.steps);
    // 0.03 against a tone of 0.3 (0.212 rms), and the interpolation misses
    // half the jump: -23 dB.
    assert!((r.clean.steps[0].db + 23.0).abs() < 3.0, "{:?}", r.clean.steps);
    // An offset that comes with the step for under half the file is the
    // step, not an offset of the render.
    assert!(!r.clean.findings().iter().any(|f| f.starts_with("DC")), "{:?}", r.clean.findings());

    // A tremolo worked out every 64 samples and held, against the same one smooth.
    let swell = |n: usize| 0.6 + 0.4 * (TAU * 3.0 * n as f32 / SR).sin();
    let smooth: Vec<f32> = clean.iter().enumerate().map(|(n, v)| v * swell(n)).collect();
    let held: Vec<f32> = clean.iter().enumerate().map(|(n, v)| v * swell(n / 64 * 64)).collect();
    assert!(run(smooth).clean.zipper.is_none());
    let z = run(held).clean.zipper.expect("a zipper");
    assert_eq!(z.period, 64);
    // The gain moves up to 0.4 * 2 pi * 3 * 64 / rate (0.011) a step, on a
    // tone of 0.3: about -40 dB under the signal's level.
    assert!(z.db < -34.0 && z.db > -48.0, "{} dB", z.db);
    // A wave whose period is exactly 64 or 128 samples is not a zipper at
    // that period, nor at half or a quarter of it.
    for period in [64.0, 128.0] {
        let z = run(saw(SR / period, 2.0, true)).clean.zipper;
        assert!(z.is_none(), "a period of {period} samples: {z:?}");
    }
}

#[test]
fn a_short_low_note_is_not_dc_and_a_real_offset_is() {
    // A 50 Hz thump in a second of file: the mean of its first half cycle is
    // not an offset in the render.
    let mut x = vec![0.0f32; at(1.0)];
    ping(&mut x, 0.1, 50.0, 60.0, 0.6, 0.0, 0.0);
    assert!(run(x).clean.dc_db < clean::DC_DB);
    let x: Vec<f32> = (0..at(2.0)).map(|i| 0.3 * (TAU * 220.0 * i as f32 / SR).sin() + 0.01).collect();
    let dc = run(x).clean.dc_db;
    assert!((dc + 26.5).abs() < 1.0, "{dc}");
    // Kicks with quiet between them on an offset of 0.003: found, at its level.
    let mut x = vec![0.003f32; at(3.0)];
    for t in [0.2, 1.2, 2.2] {
        ping(&mut x, t, 50.0, 60.0, 0.6, 0.0, 0.0);
    }
    let level = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let dc = run(x).clean.dc_db;
    assert!((dc - 20.0 * (0.003 / level).log10()).abs() < 1.0, "{dc}");
}

#[test]
fn a_tone_left_in_the_quiet_is_found() {
    let mut x = vec![0.0f32; at(3.0)];
    ping(&mut x, 0.2, 800.0, 30.0, 0.5, 1.0, 0.0);
    assert!(run(x.clone()).clean.buzz.is_none());
    for (i, v) in x.iter_mut().enumerate() {
        *v += 2e-5 * (TAU * 120.0 * i as f32 / SR).sin();
    }
    let b = run(x).clean.buzz.expect("a buzz");
    assert!((b.hz - 120.0).abs() < 12.0, "{} Hz", b.hz);
}

#[test]
fn sustained_material_gives_back_its_partials_and_how_they_move() {
    // 200 Hz with a 5 Hz vibrato of 30 cents peak to peak, 500 Hz whose
    // level swings 6 dB at 3 Hz, and a pair 2 Hz apart at 900 Hz.
    let mut phase = 0.0f32;
    let x: Vec<f32> = (0..at(8.0))
        .map(|i| {
            let t = i as f32 / SR;
            phase = (phase + 200.0 * 2f32.powf(15.0 / 1200.0 * (TAU * 5.0 * t).sin()) / SR).fract();
            let swing = 10f32.powf(3.0 / 20.0 * (TAU * 3.0 * t).sin());
            0.2 * (TAU * phase).sin()
                + 0.1 * swing * (TAU * 500.0 * t).sin()
                + 0.05 * ((TAU * 900.0 * t).sin() + (TAU * 902.0 * t).sin())
        })
        .collect();
    let r = run(x);
    let s = r.sustained.as_ref().expect("sustained");
    let near = |hz: f32| {
        s.partials.iter().find(|p| (p.hz - hz).abs() < 3.0).unwrap_or_else(|| panic!("no {hz}: {:?}", s.partials))
    };
    let low = near(200.0);
    assert!((low.fm_hz.expect("a vibrato") - 5.0).abs() < 0.3, "{:?}", low);
    assert!((low.fm_cents - 30.0).abs() < 6.0 && low.am_db < 1.0, "{:?}", low);
    let mid = near(500.0);
    assert!((mid.am_hz.expect("a tremolo") - 3.0).abs() < 0.2, "{:?}", mid);
    assert!((mid.am_db - 6.0).abs() < 1.0 && mid.fm_cents < 5.0, "{:?}", mid);
    assert!((mid.db - low.db + 6.0).abs() < 2.5, "{:?} {:?}", low, mid);
    assert!(s.beats.iter().any(|b| (b - 2.0).abs() < 0.3), "{:?}", s.beats);
    assert!(s.beats.iter().any(|b| (b - 3.0).abs() < 0.3), "{:?}", s.beats);
    // The third octave around 200 Hz holds most of it.
    let top = s.thirds.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    assert!((top.0 / 200.0).log2().abs() < 0.17, "{:?}", top);
    // Partials that move spread past the few bins counted as theirs.
    assert!(s.hnr_db.is_some_and(|h| h > 10.0), "{:?}", s.hnr_db);
    // The same in both channels: no side at all.
    assert!(s.width.iter().all(|w| w.1 < -60.0 || w.2 > 0.99), "{:?}", s.width);

    // Noise has no partials standing over it, and a held harmonic note names its note.
    let mut n = Noise(9);
    let hiss: Vec<f32> = (0..at(3.0)).map(|_| 0.1 * n.next()).collect();
    let r = run(hiss);
    let s = r.sustained.as_ref().expect("sustained");
    assert!(s.hnr_db.is_none_or(|h| h < -5.0) && s.flux > 0.2, "{:?} {}", s.hnr_db, s.flux);
    let held: Vec<f32> = (0..at(4.0))
        .map(|i| {
            let t = i as f32 / SR;
            0.2 * (t * 2.0).min(1.0)
                * (1..=8).map(|k| (TAU * (110.0 * k as f32 * t).fract()).sin() / k as f32).sum::<f32>()
        })
        .collect();
    let r = run(held);
    let s = r.sustained.as_ref().expect("sustained");
    assert!((s.f0.expect("a note") - 110.0).abs() < 0.5, "{:?}", s.f0);
    assert!(s.flux < 0.02 && s.hnr_db.is_some_and(|h| h > 30.0), "{} {:?}", s.flux, s.hnr_db);
}

#[test]
fn against_flags_what_was_changed_and_nothing_in_a_file_against_itself() {
    let a = run(pings(18.0, 0.002, 0.01));
    let same = run(pings(18.0, 0.002, 0.01));
    let rows = report::rows(&a, &same);
    assert!(
        rows.iter().all(|r| !r.flagged),
        "{:?}",
        rows.iter().filter(|r| r.flagged).map(|r| &r.key).collect::<Vec<_>>()
    );
    let text = report::against(&a, &same, "a.wav", "a.wav");
    assert!(text.contains("nothing differs by enough to matter"), "{text}");

    // The same pings ringing a third as long.
    let b = run(pings(6.0, 0.002, 0.01));
    let rows = report::rows(&a, &b);
    let decay = rows.iter().find(|r| r.key == "decay_db_ms").unwrap();
    assert!(decay.flagged && (decay.difference.unwrap() - 3.0).abs() < 0.3, "{:?}", decay.difference);
    assert!(rows.iter().find(|r| r.key == "ring_q").unwrap().flagged);
    // What was not changed is not flagged, and no line says it was.
    for key in [
        "start_hz",
        "pan_db",
        "per_second",
        "attack_ms",
        "tonal_db",
        "h2_db",
        "h3_db",
        "tail_db",
        "in_mix_db",
        "burst_db",
    ] {
        assert!(!rows.iter().find(|r| r.key == key).unwrap().flagged, "{key}");
    }
    let lines = report::advice(&a, &b, &rows, "b.wav");
    for l in &lines {
        assert!(
            ["decay", "Q ", "length", "fall to", "the centroid moves"].iter().any(|p| l.starts_with(p)),
            "a decay change: {l}"
        );
    }
    let text = report::against(&a, &b, "a.wav", "b.wav");
    assert!(text.contains("B dies away faster") && !text.contains("`resonance`"), "{text}");

    // And 9 dB quieter over the same bed.
    let quiet: Vec<f32> = {
        let (loud, bed) = (pings(18.0, 0.0, 0.0), bed(3.8, 0.02, 0.0));
        loud.iter().zip(&bed).map(|(p, b)| 0.355 * p + b).collect()
    };
    let loud: Vec<f32> = {
        let (loud, bed) = (pings(18.0, 0.0, 0.0), bed(3.8, 0.02, 0.0));
        loud.iter().zip(&bed).map(|(p, b)| p + b).collect()
    };
    let (a, b) = (run(loud), run(quiet));
    let rows = report::rows(&a, &b);
    let level = rows.iter().find(|r| r.key == "over_bed_db").unwrap();
    assert!(level.flagged && (level.difference.unwrap() + 9.0).abs() < 1.5, "{:?}", level.difference);
}

#[test]
fn the_centroid_line_says_what_each_file_does_and_no_cause() {
    let empty = run(vec![0.0; at(1.0)]);
    let spread = |v: f32| Summary::Spread(Spread { median: v, low: v, high: v, n: 6 });
    let line = |x: f32, y: f32| {
        let rows = vec![report::Row {
            key: "centroid_move_st".into(),
            label: "centroid by -12 dB".into(),
            unit: "st",
            a: spread(x),
            b: spread(y),
            difference: Some(y - x),
            at_least: None,
            ratio: false,
            flagged: true,
            unconfirmed: None,
            weight: 1.0,
            way: if y > x { 1 } else { -1 },
        }];
        report::advice(&empty, &empty, &rows, "b.wav").remove(0)
    };
    // What each file's events do as they fall, by what each one does and
    // not by which is lower; and never why: a centroid that falls with the
    // level is a filter envelope, or a low partial that outlasts the rest,
    // or a reverb darker than the event, and the tool cannot tell which.
    let l = line(0.25, 13.2);
    assert!(l.contains("B's events brighten as they fall, A's keep their brightness"), "{l}");
    let l = line(6.0, 3.0);
    assert!(l.contains("B's events brighten as they fall, A's brighten"), "{l}");
    let l = line(-3.5, 4.5);
    assert!(l.contains("B's events brighten as they fall, A's darken"), "{l}");
    let l = line(-2.0, -8.0);
    assert!(l.contains("-8.00 st over an event's fall against -2.00 st") && l.contains("B's events darken"), "{l}");
    for (x, y) in [(0.25, 13.2), (6.0, 3.0), (-3.5, 4.5), (-2.0, -8.0), (0.0, -6.0)] {
        let l = line(x, y);
        for cause in ["filter", "envelope", "reverb", "cutoff", "low end"] {
            assert!(!l.contains(cause), "{l}");
        }
    }
}

#[test]
fn the_text_the_json_and_the_sheet_come_out_whole() {
    let a = run(pings(18.0, 0.002, 0.01));
    let b = run(pings(6.0, 0.002, 0.01));
    let text = report::describe(&a, "a.wav", 5);
    assert!(text.contains("12 events") && text.contains("first 5 events") && text.contains("clean"), "{text}");
    for json in [report::json(&a, "a \"quoted\".wav"), report::json_against(&a, &b, "a.wav", "b.wav")] {
        let mut depth = 0i32;
        let mut in_string = false;
        let mut escaped = false;
        for c in json.chars() {
            match c {
                _ if escaped => escaped = false,
                '\\' if in_string => escaped = true,
                '"' => in_string = !in_string,
                '{' | '[' if !in_string => depth += 1,
                '}' | ']' if !in_string => depth -= 1,
                _ => {}
            }
            assert!(depth >= 0);
        }
        assert!(depth == 0 && !in_string, "{json}");
        assert!(json.contains("\"decay_db_ms\":{\"unit\":\"dB/ms\",\"median\":"), "{json}");
        // Every measure is there, with a number or the reason it has none.
        for me in report::MEASURES {
            assert!(json.contains(&format!("\"{}\":{{\"unit\"", me.key)), "{} missing", me.key);
        }
        assert!(!json.contains("NaN") && !json.contains("inf"), "{json}");
    }
    // With no events every measure still says why.
    let none = report::json(&run(vec![0.0; at(1.0)]), "s.wav");
    assert!(none.contains("\"tail_db\":{\"unit\":\"dB\",\"median\":null,\"why\":"), "{none}");
    // The same input gives the same report, to the byte.
    assert_eq!(report::json(&a, "a.wav"), report::json(&run(pings(18.0, 0.002, 0.01)), "a.wav"));
    let one = draw::sheet(&a, "a.wav", None, 6);
    let two = draw::sheet(&a, "a.wav", Some((&b, "b.wav")), 6);
    assert!(two.height > one.height && one.width == two.width && one.width > 6 * 220);
}

#[test]
fn a_dense_mix_is_read_without_falling_over() {
    // Pings, glides, hiss and a pad on top of each other, at every threshold:
    // whatever is found, every number is a number.
    let mut x = bed(12.0, 0.03, 0.08);
    let mut n = Noise(21);
    let mut t = 0.1f32;
    while t < 11.0 {
        let hz = 300.0 + 1500.0 * (0.5 + 0.5 * n.next());
        ping(
            &mut x,
            t,
            hz,
            4.0 + 60.0 * (0.5 + 0.5 * n.next()),
            0.05 + 0.2 * (0.5 + 0.5 * n.next()),
            8.0 * n.next().abs(),
            80.0 * n.next(),
        );
        t += 0.02 + 0.15 * n.next().abs();
    }
    for threshold_db in [6.0, 12.0, 24.0] {
        let right: Vec<f32> = x.iter().rev().copied().collect();
        let opts = Options { threshold_db, sustained: true, ..Options::default() };
        let r = measure(x.clone(), right, &opts, true);
        assert!(r.events.len() > 10, "{} events at {threshold_db}", r.events.len());
        for e in &r.events {
            assert!(e.end_s > e.start_s && e.inside.direct_end_s >= e.start_s - 0.05, "{} {}", e.start_s, e.end_s);
            for me in report::MEASURES {
                assert!((me.get)(e).any().is_none_or(f32::is_finite), "{} at {}", me.key, e.start_s);
            }
            // A centroid is somewhere in the spectrum; a decay is a line.
            assert!(e.inside.centroid_hz.any().is_none_or(|c| c > 0.0 && c < SR / 2.0), "{:?}", e.inside.centroid_hz);
            if e.inside.decay_db_ms.value().is_some() {
                assert!(e.inside.decay_r2.value().is_some_and(|r| r >= 0.5), "{:?}", e.inside.decay_r2);
            }
        }
        // In a mix this dense, events overlap: what needs one alone is not read.
        assert!(r.events.iter().any(|e| e.inside.overlap.is_some()));
        let text = report::against(&r, &r, "a", "a");
        assert!(text.contains("nothing differs"), "{text}");
        let _ = draw::sheet(&r, "a", Some((&r, "a")), 4);
    }
}

#[test]
fn a_long_glide_with_a_vibrato_is_one_event_with_its_vibrato() {
    // Two and a half seconds falling an octave a second, with 20 Hz of
    // vibrato 80 cents wide: it arrives in new bins all the time, and
    // nothing starts but once.
    let mut x = vec![0.0f32; at(4.0)];
    let mut phase = 0.0f32;
    for i in 0..at(2.5) {
        let t = i as f32 / SR;
        let cents = -1200.0 * t + 40.0 * (TAU * 20.0 * t).sin();
        phase = (phase + 3000.0 * 2f32.powf(cents / 1200.0) / SR).fract();
        x[at(0.5) + i] = 0.3 * (t * 100.0).min(1.0) * ((2.5 - t) * 4.0).min(1.0) * (TAU * phase).sin();
    }
    let r = run(x);
    assert_eq!(r.events.len(), 1, "{:?}", r.events.iter().map(|e| (e.start_s, e.end_s)).collect::<Vec<_>>());
    let e = &r.events[0];
    assert!((e.start_s - 0.5).abs() < 0.01 && e.end_s - e.start_s > 2.2, "{}..{}", e.start_s, e.end_s);
    let (rate, depth) = e.inside.wobble.expect("a vibrato");
    assert!((rate - 20.0).abs() < 0.5 && (depth - 80.0).abs() < 15.0, "{rate} Hz, {depth} cents");
    assert!((e.inside.bend_st + 28.0).abs() < 3.0, "bend {}", e.inside.bend_st);
    assert_eq!(e.inside.shape, inside::Shape::Straight);
}

#[test]
fn a_band_under_15_hz_is_refused() {
    let audio = crate::wav::Audio { rate: SR as u32, left: vec![0.0; at(1.0)], right: vec![0.0; at(1.0)] };
    let opts = Options { band: Some((10.0, 11.0)), ..Options::default() };
    assert!(analyze(&audio, None, None, &opts).is_err());
}

/// A held sawtooth summed from its harmonics up to `top` Hz, with 50 ms
/// fades and a vibrato of `vib` (Hz, cents peak to peak).
pub(super) fn held_saw(f0: f32, seconds: f32, top: f32, amp: f32, vib: Option<(f32, f32)>) -> Vec<f32> {
    let count = (top / f0) as usize;
    let mut phase = 0.0f64;
    (0..at(seconds))
        .map(|i| {
            let t = i as f32 / SR;
            let fade = (t * 20.0).min(1.0) * ((seconds - t) * 20.0).min(1.0);
            let v: f32 =
                (1..=count).map(|k| (std::f64::consts::TAU * (phase * k as f64).fract()).sin() as f32 / k as f32).sum();
            let f = f0 * vib.map_or(1.0, |(r, c)| 2f32.powf(c * 0.5 / 1200.0 * (TAU * r * t).sin()));
            phase = (phase + f as f64 / SR as f64).fract();
            amp * 0.6 * fade * v
        })
        .collect()
}

pub(super) fn held(x: Vec<f32>) -> Report {
    measure(x.clone(), x, &Options { sustained: true, ..Options::default() }, true)
}

pub(super) fn sines(freqs: &[f32], seconds: f32, amp: f32) -> Vec<f32> {
    (0..at(seconds))
        .map(|i| {
            let t = i as f32 / SR;
            let fade = (t * 20.0).min(1.0) * ((seconds - t) * 20.0).min(1.0);
            fade * freqs.iter().enumerate().map(|(k, f)| amp * (TAU * (f * t).fract() + k as f32).sin()).sum::<f32>()
        })
        .collect()
}

#[test]
fn held_sounds_are_compared_only_as_what_they_are() {
    let a = held(held_saw(110.0, 4.0, 15_000.0, 0.3, None));
    // The same saw a whole tone up: the note differs, not an EQ.
    let up = held(held_saw(123.47, 4.0, 15_000.0, 0.3, None));
    let lines = advice_of(&a, &up);
    assert!(!lines.iter().any(|l| l.contains("third octave") || l.contains("lift") || l.contains("cut")), "{lines:?}");
    let text = report::against(&a, &up, "a.wav", "b.wav");
    assert!(text.contains("held: their spectra are not compared band by band"), "{text}");
    // The same patch 12 dB quieter: nothing.
    let quiet = held(held_saw(110.0, 4.0, 15_000.0, 0.075, None));
    assert!(advice_of(&a, &quiet).is_empty(), "{:?}", advice_of(&a, &quiet));
    // Dark against bright on the same note: the top is missing in B, and
    // where B has nothing the difference is a bound, not "lift it 98 dB".
    let dark = held(held_saw(110.0, 4.0, 2_000.0, 0.3, None));
    let lines = advice_of(&a, &dark);
    let spectrum: Vec<&String> = lines.iter().filter(|l| l.starts_with("held spectrum")).collect();
    assert_eq!(spectrum.len(), 1, "{lines:?}");
    assert!(spectrum[0].contains("B is under A's") && spectrum[0].contains("at least"), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("B is over A's")), "{lines:?}");
    // A vibrato on B: more pitch swing, and B is not called noisier.
    let vib = held(held_saw(110.0, 4.0, 15_000.0, 0.3, Some((5.5, 50.0))));
    let lines = advice_of(&a, &vib);
    assert!(lines.iter().any(|l| l.contains("pitch swings") && l.contains("B's move more")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("between its partials") || l.contains("nois")), "{lines:?}");
    // A chord against one of its notes: not the same sound, not compared as one.
    let chord: Vec<f32> = {
        let (x, y, z) = (
            held_saw(110.0, 4.0, 15_000.0, 0.3, None),
            held_saw(138.59, 4.0, 15_000.0, 0.3, None),
            held_saw(164.81, 4.0, 15_000.0, 0.3, None),
        );
        x.iter().zip(&y).zip(&z).map(|((a, b), c)| a + b + c).collect()
    };
    let chord = held(chord);
    let lines = advice_of(&a, &chord);
    assert!(!lines.iter().any(|l| l.starts_with("held spectrum") || l.contains("pitch swings")), "{lines:?}");
}

#[test]
fn struck_events_are_never_compared_as_held_sounds() {
    // Two dry pings against two a minor third up: under three events the
    // held read is made, and it says the pings do not hold.
    let two = |hz: f32| {
        let mut x = vec![0.0f32; at(2.0)];
        for t in [0.4, 1.2] {
            ping(&mut x, t, hz, 25.0, 0.3, 2.0, 0.0);
        }
        run(x)
    };
    let (a, b) = (two(1000.0), two(1200.0));
    let s = a.sustained.as_ref().expect("read under three events");
    assert!(s.not_held.is_some(), "{:?}", s.not_held);
    let rows = report::rows(&a, &b);
    assert!(!rows.iter().any(|r| r.key.starts_with("sus_")), "{:?}", rows.iter().map(|r| &r.key).collect::<Vec<_>>());
    let lines = advice_of(&a, &b);
    assert!(!lines.iter().any(|l| l.contains("vibrato") || l.contains("held")), "{lines:?}");
    // Asked for on struck pings, dry against wet: no held rows either.
    let pings_with = |wet: f32| {
        let mut x = vec![0.0f32; at(5.0)];
        let mut n = Noise(4);
        for k in 0..6 {
            let t = 0.4 + 0.7 * k as f32;
            ping(&mut x, t, 1000.0, 25.0, 0.3, 2.0, 0.0);
            for i in 0..at(0.6) {
                let s = i as f32 / SR;
                x[at(t) + i] += wet * 0.3 * (s * 100.0).min(1.0) * (-s / 0.25).exp() * n.next();
            }
        }
        held(x)
    };
    let (dry, wet) = (pings_with(0.0), pings_with(0.1));
    let rows = report::rows(&dry, &wet);
    assert!(!rows.iter().any(|r| r.key.starts_with("sus_")), "{:?}", rows.iter().map(|r| &r.key).collect::<Vec<_>>());
    assert!(!report::against(&dry, &wet, "a", "b").contains("-200"));
}

#[test]
fn every_row_has_its_own_key_and_held_rows_their_own_words() {
    // Events and a held read in the same file: no key twice.
    let mut x = held_saw(220.0, 4.0, 8_000.0, 0.1, None);
    for t in [0.6, 1.4, 2.2, 3.0] {
        ping(&mut x, t, 3000.0, 25.0, 0.4, 1.0, 0.0);
    }
    let r = held(x);
    assert!(r.events.len() >= 3 && r.sustained.is_some());
    let rows = report::rows(&r, &r);
    let mut keys: Vec<&String> = rows.iter().map(|r| &r.key).collect();
    keys.sort();
    let all = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), all, "a key twice");
    // A held sound whose centroid wanders more is not said to have events
    // that brighten as they fall.
    let still = held(held_saw(110.0, 4.0, 15_000.0, 0.3, None));
    let swept: Vec<f32> = {
        let a = held_saw(110.0, 4.0, 15_000.0, 0.3, None);
        let b = held_saw(110.0, 4.0, 1_500.0, 0.3, None);
        (0..a.len())
            .map(|i| {
                let u = 0.5 + 0.5 * (TAU * 0.5 * i as f32 / SR).sin();
                u * a[i] + (1.0 - u) * b[i]
            })
            .collect()
    };
    let swept = held(swept);
    let lines = advice_of(&still, &swept);
    assert!(lines.iter().any(|l| l.starts_with("held: the centroid wanders")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("event")), "{lines:?}");
}

#[test]
fn a_bound_against_a_value_is_a_difference_when_the_bound_decides_it() {
    // Dry pings against the same with a slower stage 26 dB under: the dry
    // tail is a bound, the wet one a value well over it.
    let make = |second: f32, exciter: f32| {
        let mut x = vec![0.0f32; at(6.5)];
        let mut n = Noise(31);
        for k in 0..6 {
            let t = 0.7 + 0.95 * k as f32;
            let s0 = at(t);
            for i in 0..at(0.9) {
                let s = i as f32 / SR;
                let env =
                    0.3 * (s / 0.002).min(1.0) * ((1.0 - second) * (-s / 0.025).exp() + second * (-s / 0.3).exp());
                x[s0 + i] += env * (TAU * 1000.0 * s).sin();
            }
            for i in 0..at(0.01) {
                x[s0 + i] += exciter * 0.3 * (-(i as f32) / SR / 0.002).exp() * n.next();
            }
        }
        run(x)
    };
    let dry = make(0.0, 0.0);
    let wet = make(0.05, 0.0);
    let lines = advice_of(&dry, &wet);
    assert!(lines.iter().any(|l| l.starts_with("tail beyond its decay") && l.contains("at least")), "{lines:?}");
    // And the mirror: B dry against A wet.
    let lines = advice_of(&wet, &dry);
    assert!(lines.iter().any(|l| l.starts_with("tail beyond its decay") && l.contains("less")), "{lines:?}");
    // A noise exciter on B: a burst A's bound decides.
    let clicky = make(0.0, 1.0);
    let lines = advice_of(&dry, &clicky);
    assert!(lines.iter().any(|l| l.starts_with("burst over the resonance") && l.contains("at least")), "{lines:?}");
    // Two bounds on the same side decide nothing: a file against itself.
    assert!(advice_of(&dry, &make(0.0, 0.0)).is_empty(), "{:?}", advice_of(&dry, &make(0.0, 0.0)));
}

/// `count` strikes of `hz` whose envelope is `env(t)`, `gap` s apart, in silence.
fn struck(hz: f32, count: usize, gap: f32, env: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut x = vec![0.0f32; at(0.7 + count as f32 * gap + 0.6)];
    for k in 0..count {
        let s0 = at(0.7 + gap * k as f32);
        for i in 0..at((gap * 0.97).min(1.2)) {
            let t = i as f32 / SR;
            x[s0 + i] += env(t) * (TAU * (hz * t).fract()).sin();
        }
    }
    x
}

#[test]
fn a_fall_in_two_stages_gives_both_stages_and_the_first_within_three_percent() {
    // A first stage tau1 and a slower one (300 ms) 20, 30 or 40 dB under
    // it, as a reverb or a second envelope stage puts there; and none.
    for (hz, tau1) in [(400.0f32, 20.0f32), (1000.0, 20.0), (1000.0, 10.0), (3000.0, 10.0)] {
        for level in [-20.0f32, -30.0, -40.0, -200.0] {
            let a2 = 10f32.powf(level / 20.0);
            let env = |t: f32| 0.3 * ((1.0 - a2) * (-t * 1000.0 / tau1).exp() + a2 * (-t / 0.3).exp());
            let first = |t: f32| 0.3 * (1.0 - a2) * (-t * 1000.0 / tau1).exp();
            let fall =
                |to: f32| (0..at(1.2)).find(|&i| env(i as f32 / SR) <= to * env(0.0)).unwrap() as f32 * 1000.0 / SR;
            let r = run(struck(hz, 4, 1.3, env));
            assert_eq!(r.events.len(), 4, "{hz} Hz, tau {tau1}, second {level}");
            let what = |m: &str| format!("{hz} Hz, tau {tau1}, second stage {level} dB: {m}");
            // The tail's truth: what the second stage leaves from 50 to
            // 400 ms after the first is 20 dB down, against the event to there.
            let d = tau1 * 10f32.ln() * 0.001;
            let energy = |a: f32, b: f32, f: &dyn Fn(f32) -> f32| {
                (at(a)..at(b)).map(|i| f(i as f32 / SR).powi(2)).sum::<f32>() / SR
            };
            let tail_truth = 10.0
                * ((energy(d + 0.05, d + 0.4, &env) - energy(d + 0.05, d + 0.4, &first)) / energy(0.0, d, &env))
                    .log10();
            for e in &r.events {
                let i = &e.inside;
                let rate = val(i.decay_db_ms, &what("decay"));
                assert!((rate / (8.686 / tau1) - 1.0).abs() < 0.03, "{}: {rate}", what("decay"));
                let ring = val(i.ring_q, &what("ring Q"));
                assert!(
                    (ring / (std::f32::consts::PI * hz * tau1 / 1000.0) - 1.0).abs() < 0.03,
                    "{}: {ring}",
                    what("ring Q")
                );
                if level > -100.0 {
                    let s2 = val(i.stage2_db, &what("second stage"));
                    assert!((s2 - level).abs() < 1.5, "{}: {s2}", what("second stage"));
                    let r2 = val(i.stage2_decay_db_ms, &what("second stage's decay"));
                    assert!((r2 / (8.686 / 300.0) - 1.0).abs() < 0.05, "{}: {r2}", what("second stage's decay"));
                    // The width of two stages is neither's: no Q from it.
                    assert!(matches!(i.q, Fig::No(_)), "{}: {:?}", what("Q"), i.q);
                    let tail = val(i.tail_db, &what("tail"));
                    assert!((tail - tail_truth).abs() < 1.5, "{}: {tail} for {tail_truth}", what("tail"));
                } else {
                    assert!(matches!(i.stage2_db, Fig::AtMost(v) if v < -40.0), "{}: {:?}", what("none"), i.stage2_db);
                    assert!(i.q.value().is_some(), "{}: {:?}", what("Q"), i.q);
                }
                // The falls are the curve's, from its own peak, or not given:
                // within 5% on one stage, 8% with a second under it.
                let tol = if level > -100.0 { 0.08 } else { 0.05 };
                for (fig, to, m) in [(i.t20_ms, 0.1f32, "t20"), (i.t40_ms, 0.01, "t40")] {
                    match fig {
                        Fig::Value(v) => {
                            assert!((v / fall(to) - 1.0).abs() < tol, "{}: {v} for {}", what(m), fall(to))
                        }
                        Fig::No(why) => assert!(level > -100.0 && why.starts_with("two stages"), "{}: {why}", what(m)),
                        other => panic!("{}: {other:?}", what(m)),
                    }
                }
            }
            // Where the crossing is on the first stage, the fall is a value.
            if level <= -30.0 {
                assert!(r.events.iter().all(|e| e.inside.t20_ms.value().is_some()), "{}", what("t20 is a value"));
            }
        }
    }
    // Faster than the band follows at 1 kHz: no figure, whatever is under it.
    let a2 = 0.1;
    let r = run(struck(1000.0, 4, 1.3, |t| 0.3 * ((1.0 - a2) * (-t / 0.005).exp() + a2 * (-t / 0.15).exp())));
    for e in &r.events {
        assert!(e.inside.decay_db_ms.value().is_none() && e.inside.t20_ms.value().is_none(), "{:?}", e.inside.t20_ms);
    }
}

#[test]
fn a_second_stage_is_advised_as_a_second_stage_not_as_resonance() {
    // One stage against the same with a slower one 20 dB under it: the
    // first stages are the same, and no line says resonance or decay.
    let one = run(struck(1000.0, 6, 1.3, |t| 0.3 * (-t / 0.02).exp()));
    let two = run(struck(1000.0, 6, 1.3, |t| 0.3 * (0.9 * (-t / 0.02).exp() + 0.1 * (-t / 0.3).exp())));
    let lines = advice_of(&one, &two);
    assert!(lines.iter().any(|l| l.starts_with("second stage, at the peak")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("resonance") || l.starts_with("decay")), "{lines:?}");
}

#[test]
fn a_chord_is_several_notes_and_never_aliasing() {
    let notes = |x: Vec<f32>| held(x).sustained.expect("held").notes;
    // A triad of sines is three notes, not a note two octaves under its root.
    for triad in [[261.63f32, 329.63, 392.0], [261.63, 311.13, 392.0]] {
        let r = held(sines(&triad, 4.0, 0.2));
        let s = r.sustained.as_ref().unwrap();
        assert_eq!(s.f0, None, "{triad:?}: {:?}", s.notes);
        assert_eq!(s.notes.len(), 3, "{triad:?}: {:?}", s.notes);
        for (f, t) in s.notes.iter().zip(triad) {
            assert!((f / t - 1.0).abs() < 0.002, "{f} for {t}");
        }
        assert!(report::notes_words(s).starts_with("no one note"), "{}", report::notes_words(s));
    }
    assert_eq!(notes(sines(&[220.0, 329.63], 4.0, 0.2)).len(), 2);
    // A chord of band-limited saws: three series, and no aliasing.
    let chord: Vec<f32> = {
        let (x, y, z) = (
            held_saw(110.0, 4.0, 15_000.0, 0.2, None),
            held_saw(138.59, 4.0, 15_000.0, 0.2, None),
            held_saw(164.81, 4.0, 15_000.0, 0.2, None),
        );
        x.iter().zip(&y).zip(&z).map(|((a, b), c)| a + b + c).collect()
    };
    let r = held(chord);
    let s = r.sustained.as_ref().unwrap();
    assert_eq!(s.f0, None, "{:?}", s.notes);
    assert_eq!(s.notes.len(), 3, "{:?}", s.notes);
    assert!(r.clean.alias.is_none(), "{:?}", r.clean.alias);
    // A note 10 dB under the others is one of the chord's notes; a naive
    // saw with a quiet note 20 dB under it still folds at its own level.
    let quiet_third: Vec<f32> = {
        let (a, b) = (held_saw(110.0, 4.0, 15_000.0, 0.3, None), held_saw(164.81, 4.0, 15_000.0, 0.095, None));
        a.iter().zip(&b).map(|(x, y)| x + y).collect()
    };
    let r = held(quiet_third);
    assert_eq!(r.sustained.as_ref().unwrap().notes.len(), 2, "{:?}", r.sustained.as_ref().unwrap().notes);
    assert!(r.clean.alias.is_none());
    let naive_with: Vec<f32> = {
        let (a, b) = (saw(110.0, 4.0, true), held_saw(164.81, 4.0, 15_000.0, 0.03, None));
        a.iter().zip(&b).map(|(x, y)| x + y).collect()
    };
    let a = held(naive_with).clean.alias.expect("folds");
    let truth = 10.0 * (201..501).map(|k| 1.0 / (k as f32).powi(2)).sum::<f32>().log10();
    assert!((a.db - truth).abs() < 3.0, "{} for {truth}", a.db);
    // A vibrato is one note.
    let vib = held(held_saw(220.0, 4.0, 15_000.0, 0.3, Some((6.0, 80.0))));
    let f0 = vib.sustained.as_ref().unwrap().f0.expect("one note");
    assert!((f0 / 220.0 - 1.0).abs() < 0.015, "{f0}");
    // One saw is one note; two detuned are one note in two voices, between them.
    let one = notes(held_saw(110.0, 4.0, 15_000.0, 0.3, None));
    assert!(one.len() == 1 && (one[0] - 110.0).abs() < 0.1, "{one:?}");
    let pair: Vec<f32> = {
        let (x, y) = (held_saw(110.0, 4.0, 15_000.0, 0.2, None), held_saw(110.8, 4.0, 15_000.0, 0.2, None));
        x.iter().zip(&y).map(|(a, b)| a + b).collect()
    };
    let r = held(pair);
    let s = r.sustained.as_ref().unwrap();
    let words = report::notes_words(s);
    assert!(
        s.f0.is_some_and(|f| f > 109.9 && f < 110.9)
            && s.notes.iter().all(|f| *f > 109.9 && *f < 110.9)
            && (s.notes.len() == 1 || words.starts_with("one note, its partials in series a few cents apart")),
        "{words}"
    );
    // Two voices 12 cents apart are one note with two series, and the one
    // case where a held sound has a note and is still not examined for
    // folds: the harmonics of each voice stand off the multiples of the
    // note between them, where that note's folds would be looked for.
    // (A chord has no one note at all, and is not examined for that.)
    let wide: Vec<f32> = {
        let (x, y) = (held_saw(110.0, 4.0, 15_000.0, 0.2, None), held_saw(111.5, 4.0, 15_000.0, 0.2, None));
        x.iter().zip(&y).map(|(a, b)| a + b).collect()
    };
    let r = held(wide);
    let s = r.sustained.as_ref().unwrap();
    assert!(s.f0.is_some() && s.notes.len() > 1, "{:?} {:?}", s.f0, s.notes);
    assert!(r.clean.alias.is_none(), "{:?}", r.clean.findings());
    assert!(r.clean.alias_unread.is_some_and(|w| w.contains("not one note")), "{:?}", r.clean.lines());
}

#[test]
fn held_naive_notes_fold_at_their_own_level_high_and_low() {
    // What folds from a naive saw is its harmonics past half the rate, 1/k
    // each against the note: the sum over the fold positions examined.
    for f0 in [1000.0f32, 1760.0, 2500.0, 3520.0, 5000.0] {
        let r = run(saw(f0, 2.0, true));
        let a = r.clean.alias.as_ref().unwrap_or_else(|| panic!("{f0} Hz: {:?}", r.clean.lines()));
        let first = (SR / 2.0 / f0).floor() as usize + 1;
        let truth = 10.0 * (first..first + 300).map(|k| 1.0 / (k as f32).powi(2)).sum::<f32>().log10();
        assert!((a.db - truth).abs() < 3.0, "{f0} Hz: {} dB for {truth}", a.db);
        assert!((a.f0 / f0 - 1.0).abs() < 0.01, "{f0} Hz: read on {}", a.f0);
    }
}

pub(super) fn pink(n: usize, seed: u32) -> Vec<f32> {
    let mut r = Noise(seed);
    let mut b = [0.0f32; 7];
    (0..n)
        .map(|_| {
            let w = r.next();
            b[0] = 0.99886 * b[0] + w * 0.0555179;
            b[1] = 0.99332 * b[1] + w * 0.0750759;
            b[2] = 0.96900 * b[2] + w * 0.1538520;
            b[3] = 0.86650 * b[3] + w * 0.3104856;
            b[4] = 0.55000 * b[4] + w * 0.5329522;
            b[5] = -0.7616 * b[5] - w * 0.0168980;
            let v = 0.11 * (b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362);
            b[6] = w * 0.115926;
            v
        })
        .collect()
}

/// `count` pings at `hz` every `gap` s with a 2 ms rise and `tau_ms`, a 2nd
/// harmonic `h2` of the fundamental, and `extra(x, start sample, k)` added.
fn plucks(hz: f32, tau_ms: f32, h2: f32, count: usize, gap: f32, extra: impl Fn(&mut [f32], usize, usize)) -> Vec<f32> {
    let mut x = vec![0.0f32; at(0.7 + count as f32 * gap + 0.9)];
    for k in 0..count {
        let t = 0.7 + gap * k as f32;
        ping(&mut x, t, hz, tau_ms, 0.3, 2.0, 0.0);
        if h2 > 0.0 {
            ping(&mut x, t, 2.0 * hz, tau_ms, 0.3 * h2, 2.0, 0.0);
        }
        extra(&mut x, at(t), k);
    }
    x
}

/// A 10 ms burst of noise, `level` against the ping's peak (as an rms),
/// falling with a 2 ms time constant.
fn exciter(level: f32) -> impl Fn(&mut [f32], usize, usize) {
    move |x, s, k| {
        let mut n = Noise(300 + k as u32);
        for i in 0..at(0.01) {
            x[s + i] += 0.3 * level * 1.7 * (-(i as f32) / SR / 0.002).exp() * n.next();
        }
    }
}

/// Noise that starts with the event and dies away over `tau` s, `level`
/// against the ping (rms against rms).
fn reverb(level: f32, tau: f32, seconds: f32) -> impl Fn(&mut [f32], usize, usize) {
    move |x, s, k| {
        let mut n = Noise(100 + k as u32);
        for i in 0..at(seconds).min(x.len() - s) {
            let t = i as f32 / SR;
            x[s + i] += 0.212 * level * 1.7 * (-t / tau).exp() * n.next() * (t / 0.01).min(1.0);
        }
    }
}

fn nothing(_: &mut [f32], _: usize, _: usize) {}

#[test]
fn a_note_struck_again_while_the_one_before_is_in_the_bed_window_keeps_its_spectrum_rows() {
    // 1 kHz with a 2nd harmonic 20 dB down, every 0.3 or 0.5 s: the 0.6 s
    // the bed is read from holds the note before. Every event still gives
    // its harmonics, purity and centroid.
    let centroid = (1000.0 + 0.01 * 2000.0) / 1.01;
    for (gap, tau) in [(0.3f32, 25.0f32), (0.5, 25.0), (0.5, 50.0)] {
        let r = run(plucks(1000.0, tau, 0.1, 6, gap, nothing));
        assert_eq!(r.events.len(), 6, "every {gap} s, tau {tau}");
        for e in &r.events {
            let what = |m: &str| format!("every {gap} s, tau {tau}, at {:.2} s: {m}", e.start_s);
            let h2 = val(e.inside.h2_db, &what("2nd harmonic"));
            assert!((h2 + 20.0).abs() < 0.5, "{}: {h2}", what("2nd harmonic"));
            assert!(matches!(e.inside.h3_db, Fig::AtMost(v) if v < -40.0), "{}: {:?}", what("3rd"), e.inside.h3_db);
            assert!(e.inside.tonal_db.any().is_some_and(|v| v > 15.0), "{}: {:?}", what("purity"), e.inside.tonal_db);
            let c = val(e.inside.centroid_hz, &what("centroid"));
            assert!((c / centroid - 1.0).abs() < 0.01, "{}: {c}", what("centroid"));
        }
    }
    // Struck while the one before is still within 40 dB at its pitch: not
    // read, and the reason is what it stands over, with the numbers.
    let r = run(plucks(1000.0, 50.0, 0.1, 6, 0.3, nothing));
    assert_eq!(r.events.len(), 6);
    assert!(r.events[0].inside.h2_db.value().is_some());
    for e in &r.events[1..] {
        assert_eq!(e.inside.h2_db, Fig::No(gate::UNDER), "{}", whys(&r));
        let why = &e.inside.refused.iter().find(|w| w.0 == "h2_db").unwrap().1;
        assert!(why.contains("dB over what was sounding in its band") && why.contains("needs 40"), "{why}");
    }
}

#[test]
fn noise_that_comes_with_the_event_is_not_its_harmonics() {
    let harmonics =
        |r: &Report| -> Vec<Fig> { r.events.iter().flat_map(|e| [e.inside.h2_db, e.inside.h3_db]).collect() };
    // A pure sine struck with a burst of noise 10 or 20 dB under it: there
    // is no line at 2 f or 3 f, and what is there is a bound on one.
    for level in [0.316f32, 0.1] {
        let r = run(plucks(1000.0, 25.0, 0.0, 4, 1.0, exciter(level)));
        assert_eq!(r.events.len(), 4);
        for f in harmonics(&r) {
            assert!(matches!(f, Fig::AtMost(v) if v < -25.0), "exciter {level}: {f:?}");
        }
    }
    // A harmonic that is there is still read under the noise.
    let r = run(plucks(1000.0, 25.0, 0.1, 4, 1.0, exciter(0.1)));
    for e in &r.events {
        let h2 = val(e.inside.h2_db, "2nd under an exciter");
        assert!((h2 + 20.0).abs() < 0.5, "{h2}");
        assert!(!matches!(e.inside.h3_db, Fig::Value(_)), "{:?}", e.inside.h3_db);
    }
    // The event's own reverb, starting with it 20 dB under it.
    let wet = run(plucks(1000.0, 25.0, 0.0, 4, 1.2, reverb(0.1, 0.25, 0.9)));
    assert_eq!(wet.events.len(), 4, "{:?}", wet.events.iter().map(|e| e.start_s).collect::<Vec<_>>());
    for f in harmonics(&wet) {
        assert!(!matches!(f, Fig::Value(_)), "reverb: {f:?}");
    }
    // Against the same dry: nothing about harmonics.
    let dry = run(plucks(1000.0, 25.0, 0.0, 4, 1.2, nothing));
    let lines = advice_of(&dry, &wet);
    assert!(!lines.iter().any(|l| l.contains("harmonic")), "{lines:?}");
    // What is said is what was measured: more beside the partial. Not why.
    assert!(
        lines.iter().any(|l| l.starts_with("partial over the rest") && l.contains("B's events carry more beside")),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|l| l.contains("reverb") || l.contains("exciter")), "{lines:?}");
    // Noise with the event's own envelope 7 dB under it puts as much at
    // 2 f as a harmonic 26 dB down: one 20 dB down stands 6 dB over that,
    // hardly enough to tell a line from a draw of the noise. A bound just
    // over the truth, or a number within 2 dB (its stated error is 6).
    for e in &coloured_with(0.55, -70.0, 1).events {
        match e.inside.h2_db {
            Fig::AtMost(v) => assert!((-20.0..-17.5).contains(&v), "at most {v}"),
            Fig::Value(v) => assert!((v + 20.0).abs() < 2.0, "{v}"),
            other => panic!("{other:?}"),
        }
    }
    // A bell whose partials are no harmonics (500, 1210, 1730, 2500 Hz):
    // the skirt of the one at 1210 Hz is not a 2nd harmonic of 500.
    let mut x = vec![0.0f32; at(9.0)];
    for k in 0..4 {
        for (f, tau, a) in
            [(500.0f32, 400.0f32, 1.0f32), (1210.0, 150.0, 0.7), (1730.0, 80.0, 0.5), (2500.0, 40.0, 0.4)]
        {
            ping(&mut x, 0.5 + 2.0 * k as f32, f, tau, 0.25 * a, 0.0, 0.0);
        }
    }
    let r = run(x);
    assert_eq!(r.events.len(), 4);
    for f in harmonics(&r) {
        assert!(!matches!(f, Fig::Value(_)), "bell: {f:?}");
    }
}

#[test]
fn harmonics_that_last_are_not_a_burst_and_a_burst_over_them_is() {
    let bursts = |r: &Report| -> Vec<Fig> { r.events.iter().map(|e| e.inside.burst_db).collect() };
    // The same ping with a 2nd harmonic 20 or 30 dB down: it is there all
    // along, and nothing starts above the resonance.
    let (h20, h30) =
        (run(plucks(1000.0, 25.0, 0.1, 6, 1.0, nothing)), run(plucks(1000.0, 25.0, 0.0316, 6, 1.0, nothing)));
    for f in bursts(&h20).into_iter().chain(bursts(&h30)) {
        assert!(matches!(f, Fig::AtMost(_)), "{f:?}");
    }
    let lines = advice_of(&h20, &h30);
    assert!(lines.iter().any(|l| l.starts_with("2nd harmonic")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("first 5 ms") || l.contains("burst")), "{lines:?}");
    // A burst of noise is read the same with the harmonic under it as without.
    let middle = |r: &Report| median_of(r, "burst_db").median().expect("a burst");
    let alone = middle(&run(plucks(1000.0, 25.0, 0.0, 6, 1.0, exciter(0.1))));
    let over = middle(&run(plucks(1000.0, 25.0, 0.1, 6, 1.0, exciter(0.1))));
    assert!((alone - over).abs() < 1.5, "{alone} alone, {over} over a harmonic");
    // Its energy above 1.5 kHz (0.87 of white noise's) over its 1 ms of
    // fall, against the sine's first 5 ms: 2 ms of rise and 3 of a 25 ms
    // fall, 2.9 ms at full level.
    let truth = 10.0 * ((0.01f32 * 2.89 / 3.0 * 0.87 * 0.001) / (0.5 * 0.0029)).log10();
    assert!((alone - truth).abs() < 1.5, "{alone} for {truth}");
}

#[test]
fn a_reverb_dying_away_under_the_events_adds_no_events() {
    // Eight pings 0.6 s apart, each with noise that dies away over 400 ms,
    // 30, 20 and 10 dB under them: eight events, all at 1 kHz.
    for level in [0.0316f32, 0.1, 0.316] {
        let r = run(plucks(1000.0, 25.0, 0.0, 8, 0.6, reverb(level, 0.4, 1.5)));
        let found: Vec<(f32, f32)> = r.events.iter().map(|e| (e.start_s, e.inside.start_hz)).collect();
        assert_eq!(found.len(), 8, "reverb {level}: {found:?}");
        for (k, (t, hz)) in found.iter().enumerate() {
            assert!((t - (0.7 + 0.6 * k as f32)).abs() < 0.003 && (hz / 1000.0 - 1.0).abs() < 0.005, "{found:?}");
        }
    }
    // A real event on the tail of another, 15 dB over the whole of the
    // tail at that moment, is still found.
    let mut x = plucks(1000.0, 25.0, 0.0, 4, 1.2, reverb(0.1, 0.4, 1.1));
    for k in 0..4 {
        ping(&mut x, 0.9 + 1.2 * k as f32, 3000.0, 25.0, 0.1, 1.0, 0.0);
    }
    assert_eq!(run(x).events.len(), 8);
}

#[test]
fn a_held_low_note_and_noise_have_no_dc_and_an_offset_under_noise_is_found() {
    // Whole cycles of 41 to 82 Hz do not fill a tenth of a second.
    for hz in [41.2f32, 45.0, 50.0, 55.0, 61.7, 65.0, 75.0, 82.4] {
        let r = run(sines(&[hz], 3.0, 0.5));
        assert!(r.clean.dc_db < clean::DC_DB, "{hz} Hz: {}", r.clean.dc_db);
    }
    assert!(run(held_saw(55.0, 3.0, 15_000.0, 0.3, None)).clean.dc_db < clean::DC_DB);
    // Pink noise has a low end, not an offset; what it could hide is said.
    for seed in [1u32, 2, 3, 5, 8] {
        let p: Vec<f32> = pink(at(4.0), seed).iter().map(|v| 0.3 * v).collect();
        let level = (p.iter().map(|v| v * v).sum::<f32>() / p.len() as f32).sqrt();
        let c = run(p.clone()).clean;
        assert!(c.dc_db < clean::DC_DB, "pink {seed}: {}", c.dc_db);
        assert!(!c.findings().iter().any(|l| l.starts_with("DC")), "{:?}", c.findings());
        if c.dc_floor_db > clean::DC_DB {
            assert!(c.lines().iter().any(|l| l.starts_with("DC: none over")), "{:?}", c.lines());
            assert!(!c.lines().iter().any(|l| l.contains("nothing found: DC")), "{:?}", c.lines());
        }
        // An offset four times what the noise could hide is found, at its level.
        let add = 4.0 * 10f32.powf(c.dc_floor_db / 20.0) * level;
        let off: Vec<f32> = p.iter().map(|v| v + add).collect();
        let total = (level * level + add * add).sqrt();
        let dc = run(off).clean.dc_db;
        assert!((dc - 20.0 * (add / total).log10()).abs() < 1.5, "pink {seed} with an offset: {dc}");
    }
}

#[test]
fn an_fm_bell_gives_its_whole_decay_and_no_attack_from_its_sidebands() {
    // Carrier 440 Hz, modulator 616 Hz, index 5 falling over 100 ms, level
    // falling over 500 ms: the strongest partial changes as it rings, no
    // partial moves, and the sound as a whole falls 8.686 / 500 dB/ms.
    // Every 3 s: each starts with the one before 52 dB down.
    let bells = |every: f32, tau: f32| {
        let mut x = vec![0.0f32; at(1.0 + 4.0 * every)];
        for k in 0..4 {
            let s = at(0.5 + every * k as f32);
            for i in 0..at(every - 0.04) {
                let t = i as f32 / SR;
                x[s + i] +=
                    0.3 * (-t / tau).exp() * (TAU * 440.0 * t + 5.0 * (-t / 0.1).exp() * (TAU * 616.0 * t).sin()).sin();
            }
        }
        x
    };
    let r = run(bells(3.0, 0.5));
    assert_eq!(r.events.len(), 4);
    // Every 2 s the one before is 35 dB down across the spectrum when the
    // next starts: the whole sound's decay is the first one's only.
    let close = run(bells(2.0, 0.5));
    for e in &close.events[1..] {
        assert_eq!(e.inside.whole_decay_db_ms, Fig::No(gate::UNDER_WIDE), "{}", whys(&close));
    }
    for e in &r.events {
        let whole = val(e.inside.whole_decay_db_ms, "whole decay");
        assert!((whole / (8.686 / 500.0) - 1.0).abs() < 0.03, "{whole}");
        // It starts at once: its sidebands, 264 Hz apart, rise to a crest
        // in 1.5 ms in the attack's band, and that is not an attack.
        assert!(!matches!(e.inside.attack_ms, Fig::Value(_)), "{:?}", e.inside.attack_ms);
        assert!(matches!(e.inside.attack_ms, Fig::AtMost(v) if v < 3.0), "{:?}", e.inside.attack_ms);
    }
    // Against the same bell ringing half as long: said as the whole sound's decay.
    let lines = advice_of(&r, &run(bells(3.0, 0.25)));
    assert!(
        lines.iter().any(|l| l.starts_with("the whole sound falls") && l.contains("B dies away faster")),
        "{lines:?}"
    );
    // An additive bell whose partials fall at their own rates has no one decay.
    let mut x = vec![0.0f32; at(5.0)];
    for k in 0..2 {
        for (f, tau, a) in
            [(500.0f32, 400.0f32, 1.0f32), (1210.0, 150.0, 0.7), (1730.0, 80.0, 0.5), (2500.0, 40.0, 0.4)]
        {
            ping(&mut x, 0.5 + 2.0 * k as f32, f, tau, 0.25 * a, 0.0, 0.0);
        }
    }
    for e in &run(x).events {
        if let Fig::Value(v) = e.inside.whole_decay_db_ms {
            // Between its slowest partial's rate and its fastest's.
            assert!(v > 0.9 * 8.686 / 400.0 && v < 8.686 / 40.0, "{v}");
        }
    }
}

#[test]
fn a_difference_under_one_events_error_is_not_starred_with_any_number_of_events() {
    // Six events a side whose 2nd harmonics are 5.5 dB apart: more than the
    // least worth a line (5), less than one reading can be off by (6).
    let (a, b) = (run(plucks(1000.0, 25.0, 0.1, 6, 1.0, nothing)), run(plucks(1000.0, 25.0, 0.0531, 6, 1.0, nothing)));
    let row = |a: &Report, b: &Report| report::rows(a, b).into_iter().find(|r| r.key == "h2_db").unwrap();
    let r = row(&a, &b);
    assert!(r.difference.is_some_and(|d| (d + 5.5).abs() < 0.3), "{:?}", r.difference);
    assert!(!r.flagged);
    // 8 dB apart is.
    assert!(row(&a, &run(plucks(1000.0, 25.0, 0.0398, 6, 1.0, nothing))).flagged);
}

#[test]
fn a_held_saws_partials_are_at_their_levels_and_a_vibratos_side_lines_are_not_partials() {
    // Harmonic k of a saw is 20 log k under the first, wherever it falls
    // between two bins.
    for f0 in [110.0f32, 113.7, 220.0] {
        let r = held(held_saw(f0, 4.0, 15_000.0, 0.3, None));
        let s = r.sustained.as_ref().unwrap();
        for k in 2..=8 {
            let p = s.partials.iter().find(|p| (p.hz / (k as f32 * f0) - 1.0).abs() < 0.01);
            let p = p.unwrap_or_else(|| panic!("{f0} Hz: no harmonic {k}: {:?}", s.partials));
            assert!((p.db + 20.0 * (k as f32).log10()).abs() < 0.5, "{f0} Hz, harmonic {k}: {} dB", p.db);
        }
    }
    // With a 5.5 Hz vibrato every partial listed is a harmonic, and the
    // vibrato is not a beat.
    let r = held(held_saw(220.0, 4.0, 15_000.0, 0.3, Some((5.5, 25.0))));
    let s = r.sustained.as_ref().unwrap();
    for p in &s.partials {
        let k = (p.hz / 220.0).round();
        assert!((p.hz / (k * 220.0) - 1.0).abs() < 0.01, "{} Hz is no harmonic: {:?}", p.hz, s.partials);
    }
    assert!(s.beats.is_empty(), "{:?}", s.beats);
}
