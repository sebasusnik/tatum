//! The hall's three opt-in shapes: `attack` (the tail builds up), `air` (the
//! highs outlast the middle) and `grain` (an early digital box). Each is
//! measured against the hall without it, at whatever rate this build runs
//! at (CI builds at 22050 and 32000 Hz run this too), and with none of them
//! written the hall is the hall it was.

use tatum_core::dsl;
use tatum_core::effects::hall::Hall;
use tatum_core::song_engine::SongEngine;
use tatum_core::SAMPLE_RATE;

fn secs(s: f32) -> usize {
    (s * SAMPLE_RATE) as usize
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(ratio: f32) -> f32 {
    20.0 * ratio.max(1e-30).log10()
}

/// White noise, the same every run.
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / 8_388_608.0 - 1.0
    }
}

/// A hall of `size` and `damp` with the three shapes as given.
fn hall(size: f32, damp: f32, attack: f32, air: f32, grain: f32) -> Hall {
    let mut h = Hall::new();
    h.set_room_size(size);
    h.set_damping(damp);
    h.set_attack(attack);
    h.set_air(air);
    h.set_grain(grain);
    h
}

/// The left channel's answer to a hit: 5 ms of noise, then silence.
fn hit(h: &mut Hall, n: usize) -> Vec<f32> {
    let mut noise = Noise(5);
    (0..n)
        .map(|i| {
            let x = if i < secs(0.005) { noise.next() } else { 0.0 };
            h.process(x, x).0
        })
        .collect()
}

/// `x` through a band from `lo` to `hi` Hz, 24 dB an octave each side.
fn band(x: &[f32], lo: f32, hi: f32) -> Vec<f32> {
    let pass = |x: &[f32], hz: f32, high: bool| -> Vec<f32> {
        let w = std::f64::consts::TAU * (hz as f64).min(0.49 * SAMPLE_RATE as f64) / SAMPLE_RATE as f64;
        let (alpha, cos) = (w.sin() / 2f64.sqrt(), w.cos());
        let (b1, a0) = (if high { -(1.0 + cos) } else { 1.0 - cos }, 1.0 + alpha);
        let (b0, a1, a2) = (b1.abs() / 2.0 / a0, -2.0 * cos / a0, (1.0 - alpha) / a0);
        let (mut z1, mut z2) = (0.0f64, 0.0f64);
        x.iter()
            .map(|&v| {
                let v = v as f64;
                let y = b0 * v + z1;
                z1 = b1 / a0 * v - a1 * y + z2;
                z2 = b0 * v - a2 * y;
                y as f32
            })
            .collect()
    };
    let x = pass(&pass(x, lo, true), lo, true);
    pass(&pass(&x, hi, false), hi, false)
}

/// Seconds to fall 60 dB, read between -5 and -25 dB of Schroeder's integral.
fn decay_time(x: &[f32]) -> f32 {
    let mut left = vec![0.0f64; x.len()];
    let mut sum = 0.0;
    for i in (0..x.len()).rev() {
        sum += (x[i] as f64).powi(2);
        left[i] = sum;
    }
    let at = |db: f64| left.iter().position(|&e| e <= sum * 10f64.powf(db / 10.0)).expect("it decays") as f32;
    (at(-25.0) - at(-5.0)) / SAMPLE_RATE * 3.0
}

/// Level of every 20 ms of `x` from its start, in dB.
fn steps_of_20_ms(x: &[f32], count: usize) -> Vec<f32> {
    (0..count).map(|k| db(rms(&x[secs(0.02 * k as f32)..secs(0.02 * (k + 1) as f32)]))).collect()
}

/// `attack`: without it the tail stands at its level 40 ms after the hit and
/// only falls from there; with `attack` 200 ms it starts far under that
/// level, climbs for 200 ms, and from there on is the tail it would have
/// been, 200 ms later.
#[test]
fn attack_builds_the_tail_up() {
    let n = secs(1.2);
    let plain = hit(&mut hall(0.88, 0.05, 0.0, 0.0, 0.0), n);
    let built = hit(&mut hall(0.88, 0.05, 200.0, 0.0, 0.0), n);
    let (p, b) = (steps_of_20_ms(&plain, 30), steps_of_20_ms(&built, 30));
    let mean = |x: &[f32]| x.iter().sum::<f32>() / x.len() as f32;
    println!("plain {p:.1?}\nbuilt {b:.1?}");

    // Flat from 40 ms: the fifth of a second after it holds no more than
    // 1.5 dB above or 4 below the 40 ms before 80.
    let rise = mean(&p[10..13]) - mean(&p[2..4]);
    assert!((-4.0..1.5).contains(&rise), "without attack the tail moves {rise:.1} dB from 40-80 to 200-260 ms");
    // Built: at least 6 dB of climb between the same two places, each
    // 60 ms no lower than the one before, and the top is at the attack's
    // end, not before it.
    let rise = mean(&b[10..13]) - mean(&b[2..4]);
    assert!(rise > 6.0, "attack=200ms raised the tail {rise:.1} dB from 40-80 to 200-260 ms");
    let thirds: Vec<f32> = (0..4).map(|k| mean(&b[3 * k..3 * k + 3])).collect();
    assert!(thirds.windows(2).all(|w| w[1] > w[0]), "the climb is not a climb: {thirds:.1?} dB every 60 ms");
    let top = (0..30).max_by(|&i, &j| b[i].total_cmp(&b[j])).unwrap();
    assert!((8..=14).contains(&top), "the tail is loudest {} ms after the hit", top * 20);
    // The start is well under the plain hall's: the hit stands clear.
    assert!(
        mean(&b[0..5]) < mean(&p[0..5]) - 6.0,
        "the first 100 ms: {:.1} against {:.1} dB",
        mean(&b[0..5]),
        mean(&p[0..5])
    );
    // And the tail is the same tail, later: 200 ms after the attack's end it
    // is within 1.5 dB of where the plain one is 200 ms after its start.
    let late = db(rms(&built[secs(0.4)..secs(0.9)])) - db(rms(&plain[secs(0.2)..secs(0.7)]));
    assert!(late.abs() < 1.5, "the built tail is {late:.1} dB off the plain one's level");
}

/// `air`: with `damp` alone the highs never outlast the middle; with `air`
/// they do: round 6 kHz, 1.5 times the middle's time at 1, at any rate and
/// whatever `damp` says, and about halfway there at 50%. The lines are held
/// still here (`mod` 0): their movement costs the highs a little on every
/// pass, more at a low rate, with or without `air`.
#[test]
fn air_lets_the_highs_outlast_the_middle() {
    let times = |air: f32, damp: f32| {
        let mut h = hall(0.6, damp, 0.0, air, 0.0);
        h.set_mod(0.0);
        let ir = hit(&mut h, secs(5.0));
        (decay_time(&band(&ir, 300.0, 1500.0)), decay_time(&band(&ir, 5000.0, 7000.0)))
    };
    let (middle, plain) = times(0.0, 0.0);
    let ratio = |air: f32, damp: f32| {
        let (mid, high) = times(air, damp);
        println!(
            "air {air} damp {damp}: middle {mid:.2} s, 5-7 kHz {high:.2} s, {:.2} of the plain middle",
            high / middle
        );
        // The middle itself is the middle still: the shelf is far above it.
        assert!((mid / middle - 1.0).abs() < 0.08, "air {air}: the middle went from {middle:.2} to {mid:.2} s");
        high / middle
    };
    assert!(plain / middle < 1.0, "damp=0 alone: the highs last {:.2} of the middle's time", plain / middle);
    let all = ratio(1.0, 0.0);
    assert!((1.35..1.6).contains(&all), "air=1: the highs last {all:.2} of the middle's time, 1.5 was asked");
    let damped = ratio(1.0, 0.8);
    assert!((1.35..1.6).contains(&damped), "air=1 damp=0.8: {damped:.2}");
    let half = ratio(0.5, 0.0);
    assert!(
        half > plain / middle + 0.1 && half < all - 0.1,
        "air=0.5: {half:.2}, between {:.2} and {all:.2}",
        plain / middle
    );
}

/// Nothing the three can be set to makes the hall grow: noise in for two
/// seconds, then every half second is quieter than the one before, and the
/// last is at least 6.5 dB under the first, and 4 dB at the top alone (the
/// slowest there is, size 1 with `air` 1, is 60 dB in 14.5 s for the middle
/// and in about 24 s at the very top: 14.5 and 8.6 dB over 3.5 s).
#[test]
fn no_shape_makes_it_grow() {
    for size in [0.0, 1.0] {
        for (damp, low, depth) in [(0.0, 0.0, 0.0), (0.0, 1.0, 1.0), (1.0, 0.0, 1.0)] {
            for (attack, air, grain) in [(0.0, 1.0, 0.0), (300.0, 1.0, 1.0), (300.0, 0.0, 1.0), (0.0, 0.5, 0.01)] {
                let mut h = hall(size, damp, attack, air, grain);
                h.set_low(low);
                h.set_mod(depth);
                let what =
                    format!("size {size} damp {damp} low {low} mod {depth} attack {attack} air {air} grain {grain}");
                let mut noise = Noise(7);
                let mut top = 0.0f32;
                for _ in 0..secs(2.0) {
                    let (l, r) = h.process(noise.next(), noise.next());
                    top = top.max(l.abs()).max(r.abs());
                }
                assert!(top.is_finite() && top < 40.0, "{what}: peak {top} for noise of 1");
                // The attack's last copies are still arriving for 0.3 s.
                for _ in 0..secs(0.5) {
                    h.process(0.0, 0.0);
                }
                // All of it, and the top alone (over a fifth of the rate),
                // where `air` holds the sound longest. Not with `grain`:
                // what is up there then is its grit, made anew from the
                // rest of the tail, and it comes and goes as the lines move.
                let bands = if grain > 0.0 { 1 } else { 2 };
                let (mut before, mut first) = ([f32::MAX; 2], [0.0f32; 2]);
                for k in 0..8 {
                    let chunk: Vec<f32> = (0..secs(0.5)).map(|_| h.process(0.0, 0.0).0).collect();
                    let now = [rms(&chunk), rms(&band(&chunk, 0.2 * SAMPLE_RATE, SAMPLE_RATE))];
                    for (b, which) in ["all of it", "the top"].into_iter().enumerate().take(bands) {
                        assert!(
                            now[b].is_finite() && (now[b] < before[b] || now[b] == 0.0),
                            "{what}: {which}, half second {k} did not fall, {} to {}",
                            before[b],
                            now[b]
                        );
                    }
                    if k == 0 {
                        first = now;
                    }
                    before = now;
                }
                assert!(first[0] > 0.0, "{what}: no tail to judge");
                for (b, (which, least)) in [("all of it", 0.47), ("the top", 0.63)].into_iter().enumerate().take(bands)
                {
                    let fell = db(first[b] / before[b].max(1e-30));
                    assert!(before[b] <= first[b] * least, "{what}: {which} fell {fell:.1} dB in 3.5 s");
                }
            }
        }
    }
}

/// `grain`'s top: what is left above 13 kHz (or the top twentieth of a lower
/// rate's band) falls with the amount.
#[test]
fn grain_stops_the_top() {
    let edge = (13_000.0f32).min(0.47 * SAMPLE_RATE);
    let top = |grain: f32| {
        let mut h = hall(0.5, 0.0, 0.0, 0.0, grain);
        let mut noise = Noise(9);
        let out: Vec<f32> = (0..secs(1.0)).map(|_| h.process(noise.next(), noise.next()).0).collect();
        db(rms(&band(&out, edge, SAMPLE_RATE)) / rms(&band(&out, 500.0, 2000.0)))
    };
    let (none, some, all) = (top(0.0), top(0.4), top(1.0));
    println!("above {edge} Hz against 0.5-2 kHz: {none:.1} dB, grain 0.4 {some:.1}, grain 1 {all:.1}");
    let least = if SAMPLE_RATE >= 40_000.0 { 12.0 } else { 3.0 };
    assert!(all < none - least, "grain=1 took {:.1} dB off the top", none - all);
    assert!(some < none - least / 4.0 && some > all, "grain=0.4 took {:.1} dB off the top", none - some);
}

/// `grain`'s steps: the tail ends, all of it, in exact zeros, seconds before
/// the hall without it does, and there is nothing before the sound. Its
/// noise rides the tail: it is never louder than the tail is.
#[test]
fn grain_ends_in_zeros_with_the_tail() {
    let silent_from = |grain: f32| {
        let mut h = hall(0.5, 0.3, 0.0, 0.0, grain);
        for _ in 0..secs(0.2) {
            assert_eq!(h.process(0.0, 0.0), (0.0, 0.0), "grain {grain}: sound before any sound");
        }
        let mut noise = Noise(11);
        for _ in 0..secs(0.3) {
            h.process(0.25 * noise.next(), 0.25 * noise.next());
        }
        let out: Vec<(f32, f32)> = (0..secs(8.0)).map(|_| h.process(0.0, 0.0)).collect();
        let last = out.iter().rposition(|&(l, r)| l != 0.0 || r != 0.0).map_or(0, |i| i + 1);
        // On the way there it only falls: no half second louder than the one before.
        let levels: Vec<f32> = out.chunks(secs(0.5)).map(|c| rms(&c.iter().map(|s| s.0).collect::<Vec<_>>())).collect();
        assert!(levels.windows(2).all(|w| w[1] < w[0] || w[1] == 0.0), "grain {grain}: {levels:?}");
        last as f32 / SAMPLE_RATE
    };
    let (plain, coarse, fine) = (silent_from(0.0), silent_from(1.0), silent_from(0.3));
    grit_rides_the_sound();
    println!("silent {plain:.2} s after the sound; grain 0.3 {fine:.2} s; grain 1 {coarse:.2} s");
    assert!(plain > 6.0, "the plain hall is in zeros {plain:.2} s after the sound");
    assert!(coarse < 4.0 && fine < 4.0, "grain: still sounding {fine:.2} and {coarse:.2} s after the sound");
    assert!(coarse > 1.3, "grain=1 cut the tail {coarse:.2} s after the sound, before it had fallen 60 dB");
}

/// The grit: a low steady tone comes back with a noise far above it in
/// pitch that the plain hall does not make, well under the tone, and in
/// proportion to it: under the same tone 36 dB quieter it is as far under.
fn grit_rides_the_sound() {
    let tone = |grain: f32, level: f32| {
        let mut h = hall(0.3, 0.6, 0.0, 0.0, grain);
        (0..secs(3.0))
            .map(|i| {
                // Brought in over 0.4 s: a tone that starts at once is a click too.
                let risen = (i as f32 / secs(0.4) as f32).min(1.0);
                let x = (std::f32::consts::TAU * 0.004 * i as f32).sin() * level * risen * risen;
                h.process(x, x).0
            })
            .collect::<Vec<f32>>()
    };
    let above =
        |x: &[f32]| db(rms(&band(x, 0.05 * SAMPLE_RATE, 0.15 * SAMPLE_RATE)[secs(2.0)..]) / rms(&x[secs(2.0)..]));
    let (plain, some, all) = (above(&tone(0.0, 0.25)), above(&tone(0.4, 0.25)), above(&tone(1.0, 0.25)));
    println!("noise over an octave, far above a steady tone, against the tone: plain {plain:.1} dB, grain 0.4 {some:.1}, grain 1 {all:.1}");
    assert!(all > plain + 10.0 && all < -30.0, "grain=1: {all:.1} dB against {plain:.1}");
    assert!(some > plain + 2.0 && some < all - 3.0, "grain=0.4: {some:.1} dB");
    let quiet = above(&tone(1.0, 0.25 / 64.0));
    assert!((quiet - all).abs() < 1.0, "under a tone 36 dB quieter the grit is {quiet:.1} dB under it, not {all:.1}");
}

/// How far the level of 2 ms pieces of `x` is from even: the fourth moment
/// of the samples over the square of the second (3 for noise, more when the
/// sound comes in separate echoes).
fn kurtosis(x: &[f32]) -> f32 {
    let m2 = x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64;
    let m4 = x.iter().map(|v| (*v as f64).powi(4)).sum::<f64>() / x.len() as f64;
    (m4 / (m2 * m2)) as f32
}

/// `grain` feeds the tank the sound itself and hears it through few places:
/// the first 150 ms of a click are
/// separate echoes, where the plain hall's are as even as noise.
#[test]
fn grain_starts_in_separate_echoes() {
    let start = |grain: f32| {
        let mut h = hall(0.6, 0.2, 0.0, 0.0, grain);
        let ir: Vec<f32> = (0..secs(0.5)).map(|i| h.process(if i == 0 { 1.0 } else { 0.0 }, 0.0).0).collect();
        (kurtosis(&ir[secs(0.04)..secs(0.15)]), kurtosis(&ir[secs(0.3)..secs(0.5)]))
    };
    let (plain, grainy) = (start(0.0), start(1.0));
    println!("kurtosis 40-150 ms / 300-500 ms: plain {plain:.2?}, grain 1 {grainy:.2?}");
    assert!(plain.0 < 4.5, "the plain hall's start: {}", plain.0);
    assert!(grainy.0 > 1.5 * plain.0, "grain=1: the start is as even as without ({} against {})", grainy.0, plain.0);
}

/// `grain` moves the lines further and faster and reads them coarsely: a
/// steady high tone comes back wavering more than from the plain hall.
#[test]
fn grain_wavers() {
    let waver = |grain: f32| {
        let mut h = hall(0.6, 0.0, 0.0, 0.0, grain);
        let hz = 4000.0;
        let out: Vec<f32> = (0..secs(6.0))
            .map(|i| {
                let x = (std::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE).sin() * 0.3;
                h.process(x, x).0
            })
            .collect();
        // The level of every 10 ms once it has settled, and how far it swings.
        let levels: Vec<f32> = out[secs(2.0)..].chunks(secs(0.01)).map(|c| db(rms(c))).collect();
        let mean = levels.iter().sum::<f32>() / levels.len() as f32;
        // How fast it moves: mean step between neighbours.
        let step = levels.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / levels.len() as f32;
        let spread = (levels.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / levels.len() as f32).sqrt();
        (spread, step)
    };
    let (plain, grainy) = (waver(0.0), waver(1.0));
    println!("a steady tone's level, spread and step per 10 ms: plain {plain:.3?} dB, grain 1 {grainy:.3?} dB");
    assert!(grainy.1 > 1.5 * plain.1, "grain=1 moves the tone's level {} dB per 10 ms, plain {}", grainy.1, plain.1);
}

/// Everything on, twice: the same samples.
#[test]
fn the_shapes_are_the_same_every_time() {
    let run = || {
        let mut h = hall(0.7, 0.2, 150.0, 0.6, 0.8);
        let mut noise = Noise(3);
        (0..secs(1.5)).map(|i| h.process(if i < secs(0.5) { noise.next() } else { 0.0 }, 0.0)).collect::<Vec<_>>()
    };
    assert!(run() == run());
}

/// A hall that takes an attack from another (the send's reverb when its line
/// is edited while it plays) keeps its tail and builds up from then on.
#[test]
fn an_adopted_attack_keeps_the_tail() {
    let mut old = hall(0.7, 0.3, 0.0, 0.0, 0.0);
    let mut noise = Noise(4);
    for _ in 0..secs(0.5) {
        old.process(noise.next(), noise.next());
    }
    let before = rms(&(0..secs(0.1)).map(|_| old.process(0.0, 0.0).0).collect::<Vec<_>>());
    let mut wanted = hall(0.7, 0.3, 200.0, 0.5, 0.5);
    old.adopt(&mut wanted);
    let after = rms(&(0..secs(0.1)).map(|_| old.process(0.0, 0.0).0).collect::<Vec<_>>());
    assert!(after > 0.5 * before && after < before, "the tail across the edit: {before} to {after}");
    for _ in 0..secs(6.0) {
        old.process(0.0, 0.0);
    }
    let b = steps_of_20_ms(&hit(&mut old, secs(0.4)), 14);
    assert!(b[11] > b[2] + 6.0, "no build-up after the edit: {b:.1?}");
}

/// After one hall has taken another's settings both are whole halls and both
/// play on: with an attack on either, on both or on neither, and whichever
/// way the attack moves. (The one that gave its line away kept its attack
/// and read a line it no longer held: the engine a live edit retires plays
/// through that hall to the end of the crossfade.)
#[test]
fn both_halls_play_on_after_one_adopts_the_other() {
    for (had, wants) in [(0.0, 120.0), (120.0, 0.0), (120.0, 250.0), (0.0, 0.0), (300.0, 300.0)] {
        for played in [false, true] {
            let mut old = hall(0.7, 0.3, had, 0.0, 0.0);
            let mut wanted = hall(0.7, 0.3, wants, 0.5, 0.5);
            let mut noise = Noise(4);
            if played {
                for _ in 0..secs(0.5) {
                    old.process(noise.next(), noise.next());
                }
            }
            old.adopt(&mut wanted);
            // And again from a second new hall, as a second edit would.
            let mut again = hall(0.7, 0.3, had, 0.0, 0.0);
            let mut heard = [0.0f32; 3];
            for _ in 0..secs(0.5) {
                let x = (noise.next(), noise.next());
                for (k, h) in [&mut old, &mut wanted].into_iter().enumerate() {
                    let (l, r) = h.process(x.0, x.1);
                    assert!(l.is_finite() && r.is_finite(), "attack {had} to {wants}");
                    heard[k] = heard[k].max(l.abs());
                }
            }
            old.adopt(&mut again);
            for _ in 0..secs(0.5) {
                let x = (noise.next(), noise.next());
                for (k, h) in [&mut old, &mut wanted, &mut again].into_iter().enumerate() {
                    let (l, r) = h.process(x.0, x.1);
                    assert!(l.is_finite() && r.is_finite(), "attack {had} to {wants} and back");
                    heard[k] = heard[k].max(l.abs());
                }
            }
            assert!(heard.iter().all(|&top| top > 0.01 && top < 40.0), "attack {had} to {wants}: peaks {heard:?}");
        }
    }
}

/// `grain` taken to 0 and brought back, however long after, starts from
/// rest: its output lowpass stopped with the tail of that moment in it and
/// nothing emptied it, so the first samples of the next `grain` were that
/// old sound (0.28 into silence for noise of 1, half a minute later).
#[test]
fn grain_brought_back_starts_from_rest() {
    let mut h = hall(0.3, 0.6, 0.0, 0.0, 1.0);
    let mut noise = Noise(9);
    for _ in 0..secs(1.0) {
        h.process(noise.next(), noise.next());
    }
    h.set_grain(0.0);
    for _ in 0..secs(1.0) {
        h.process(noise.next(), noise.next());
    }
    let mut last = (1.0, 1.0);
    for _ in 0..secs(30.0) {
        last = h.process(0.0, 0.0);
    }
    assert_eq!(last, (0.0, 0.0), "the hall is not silent half a minute after the sound");
    h.set_grain(0.5);
    let mut top = 0.0f32;
    for _ in 0..secs(0.5) {
        let (l, r) = h.process(0.0, 0.0);
        top = top.max(l.abs()).max(r.abs());
    }
    assert_eq!(top, 0.0, "`grain` brought back into silence is heard");
}

/// `grain` brought in or taken out under a tail does not step: the output
/// crosses into its lowpass and out of it. Under a steady tone of 500 Hz
/// the sharpest corner of the whole glide is, beyond the tone's own, under
/// 5% of the tone's peak at every rate (0.3 to 3%: the tank's feed and
/// places move with `grain` a tick at a time, and its grit comes in). A
/// lowpass switched in from rest made one of 50 to 125% of it, the output
/// falling to a tenth of itself in one sample. (Dropped at once on the way
/// out it made one of 2%, which this measure does not tell from the rest.)
#[test]
fn grain_comes_and_goes_under_a_tail_without_a_step() {
    let sharpest = |x: &[f32]| x.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
    for (from, to) in [(0.0, 0.5), (0.0, 1.0), (0.5, 0.0), (1.0, 0.0)] {
        let mut h = hall(0.9, 1.0, 0.0, 0.0, from);
        h.set_mod(0.0);
        let tone = |h: &mut Hall, n: usize, t0: usize| -> Vec<f32> {
            (0..n)
                .map(|i| {
                    let x = 0.5 * (std::f32::consts::TAU * 500.0 * (t0 + i) as f32 / SAMPLE_RATE).sin();
                    h.process(x, x).0
                })
                .collect()
        };
        tone(&mut h, secs(1.0), 0);
        let held = tone(&mut h, secs(0.2), secs(1.0));
        let (peak, before) = (held.iter().fold(0.0f32, |m, v| m.max(v.abs())), sharpest(&held));
        h.set_grain(to);
        // The whole glide: half a second and more.
        let across = sharpest(&tone(&mut h, secs(1.0), secs(1.2)));
        assert!(
            peak > 0.1 && across - before < 0.05 * peak,
            "grain {from} to {to}: a corner of {across} in a tone of {peak} whose own is {before}"
        );
    }
}

const SONG: &str = r#"
tempo 120
REVERB
bus room
room { in > NODE > out }
instrument tick { noise > adsr(0.001, 0.03, 0, 0.01) > out }
pattern p { C3 -*15 }
track t { play p using tick level 0.5 reverb_send SEND out > OUT }
"#;

fn play(reverb: &str, node: &str, through_send: bool) -> Vec<f32> {
    let src = SONG
        .replace("REVERB", reverb)
        .replace("NODE", node)
        .replace("SEND", if through_send { "0.8" } else { "0" })
        .replace("OUT", if through_send { "master" } else { "room" });
    let mut e = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{reverb} / {node}: {e:?}"));
    e.start();
    e.render_steps(16).0
}

/// The words, on the `reverb` line and on the node: read, ranged, and with
/// their zeros written the song is the song without them, sample for sample.
#[test]
fn the_words_on_the_line_and_on_the_node() {
    let r =
        dsl::parse("tempo 120\nreverb size=0.6 attack=120 air=50% grain=0.4\n").expect("parses").globals.send_reverb;
    assert_eq!((r.attack, r.air, r.grain), (Some(120.0), Some(0.5), Some(0.4)));
    for (line, says) in [
        ("reverb attack=500", "attack 500 is outside 0..300"),
        ("reverb air=150%", "outside 0..1"),
        ("reverb grain=2", "outside 0..1"),
    ] {
        let errs = dsl::parse(&format!("tempo 120\n{line}\n")).expect_err(line);
        assert!(errs.iter().any(|e| e.message.contains(says) && e.line == 2), "{line}: {errs:?}");
    }

    let plain = play("reverb size=0.6 damp=0.3", "hall(0.5)", true);
    assert!(plain == play("reverb size=0.6 damp=0.3 attack=0 air=0 grain=0%", "hall(0.5)", true));
    for word in ["attack=150", "air=80%", "grain=50%"] {
        let with = play(&format!("reverb size=0.6 damp=0.3 {word}"), "hall(0.5)", true);
        assert!(with != plain, "`{word}` on the reverb line changed nothing");
        assert!(with.iter().all(|v| v.is_finite()));
    }
    let plain = play("", "hall(0.6, damp=30%)", false);
    assert!(plain == play("", "hall(0.6, damp=30%, attack=0ms, air=0%, grain=0)", false));
    for word in ["attack=150ms", "air=80%", "grain=50%"] {
        let with = play("", &format!("hall(0.6, damp=30%, {word})"), false);
        assert!(with != plain, "`{word}` on the node changed nothing");
    }
    // The send's and the node's are one reverb: the same build-up from both.
    let climb = |x: &[f32]| {
        let s = steps_of_20_ms(x, 14);
        s[11] - s[3]
    };
    let (send, node) = (
        climb(&play("reverb size=0.8 damp=0.1 attack=200", "hall(0.5)", true))
            - climb(&play("reverb size=0.8 damp=0.1", "hall(0.5)", true)),
        climb(&play("", "hall(0.8, damp=10%, attack=200ms)", false)) - climb(&play("", "hall(0.8, damp=10%)", false)),
    );
    assert!(
        send > 6.0 && (send - node).abs() < 1.0,
        "attack=200: {send:.1} dB of climb on the send, {node:.1} on the node"
    );
    for (bad, says) in
        [("hall(0.5, attack=500ms)", "attack"), ("hall(0.5, air=3)", "air"), ("hall(0.5, grain=-1)", "grain")]
    {
        let src = SONG.replace("REVERB", "").replace("NODE", bad).replace("SEND", "0").replace("OUT", "room");
        let err = match SongEngine::from_source(&src) {
            Err(e) => format!("{e:?}"),
            Ok(_) => panic!("{bad} was accepted"),
        };
        assert!(err.contains(says), "{bad}: {err}");
    }
}
