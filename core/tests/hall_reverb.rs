//! The hall, the send's reverb (the top-level `reverb` line) and the `hall()`
//! node: that it cannot grow, falls silent, decays in the time `size` says at
//! whatever rate the engine is built for, does not click when a setting
//! moves, and that it is what a song's `reverb_send` feeds whatever the song
//! writes or does not write.

use tatum_core::dsl;
use tatum_core::effects::hall::{decay_seconds, Hall};
use tatum_core::song_engine::SongEngine;
use tatum_core::SAMPLE_RATE;

fn secs(s: f32) -> usize {
    (s * SAMPLE_RATE) as usize
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// White noise, the same every run.
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / 8_388_608.0 - 1.0
    }
}

fn hall(size: f32, damp: f32, low: f32, depth: f32) -> Hall {
    let mut h = Hall::new();
    h.set_room_size(size);
    h.set_damping(damp);
    h.set_low(low);
    h.set_mod(depth);
    h
}

/// The left channel's answer to one click.
fn impulse(h: &mut Hall, n: usize) -> (Vec<f32>, Vec<f32>) {
    (0..n).map(|i| h.process(if i == 0 { 1.0 } else { 0.0 }, if i == 0 { 1.0 } else { 0.0 })).unzip()
}

/// Seconds to fall 60 dB, read between -5 and -25 dB of Schroeder's
/// integral, of what the answer holds between about 300 Hz and 1.5 kHz.
fn decay_time(ir: &[f32]) -> f32 {
    let (hp, lp) =
        (1.0 - (-6.2832 * 300.0 / SAMPLE_RATE as f64).exp(), 1.0 - (-6.2832 * 1500.0 / SAMPLE_RATE as f64).exp());
    let (mut a, mut b) = (0.0f64, 0.0f64);
    let band: Vec<f64> = ir
        .iter()
        .map(|&x| {
            a += hp * (x as f64 - a);
            b += lp * ((x as f64 - a) - b);
            b * b
        })
        .collect();
    let mut left = vec![0.0f64; band.len()];
    let mut sum = 0.0;
    for i in (0..band.len()).rev() {
        sum += band[i];
        left[i] = sum;
    }
    let at = |db: f64| left.iter().position(|&e| e <= sum * 10f64.powf(db / 10.0)).expect("it decays") as f32;
    (at(-25.0) - at(-5.0)) / SAMPLE_RATE * 3.0
}

/// The decay time is the one `size` promises, at the rate this build runs
/// at: the CI builds at 22050 and 32000 Hz run this too, and the promise is
/// the same number of seconds there. Within 12%: the reading itself (a
/// straight line through an integral of a noisy tail) is good to about 5%.
#[test]
fn the_tail_lasts_what_size_says_at_any_rate() {
    for size in [0.0, 0.3, 0.65, 0.88] {
        let want = decay_seconds(size);
        let (ir, _) = impulse(&mut hall(size, 0.0, 0.0, 0.3), secs(want * 1.6 + 1.0));
        let got = decay_time(&ir);
        assert!(
            (got / want - 1.0).abs() < 0.12,
            "size {size} at {SAMPLE_RATE} Hz: {got:.2} s, and {want:.2} s was promised"
        );
    }
    // And `size` means what it meant to the songs written for the comb
    // reverb the send had before: these were its decay times.
    for (size, classic) in [(0.3, 0.9), (0.65, 1.75), (0.88, 4.3)] {
        assert!((decay_seconds(size) / classic - 1.0f32).abs() < 0.06, "size {size}: {}", decay_seconds(size));
    }
}

/// `damp` and `low` shorten the ends of the spectrum far more than the
/// middle. A tenth of a second of a sine in; what is left of it between 0.6
/// and 1 s against what there was between 0.15 and 0.35.
#[test]
fn damp_and_low_shorten_the_highs_and_the_lows() {
    let left_of = |h: &mut Hall, hz: f32| {
        let out: Vec<f32> = (0..secs(1.0))
            .map(|i| {
                let x = if i < secs(0.1) { (6.2832 * hz * i as f32 / SAMPLE_RATE).sin() } else { 0.0 };
                h.process(x, x).0
            })
            .collect();
        rms(&out[secs(0.6)..]) / rms(&out[secs(0.15)..secs(0.35)])
    };
    // Size 0.7 is 2.1 s: over that half second the middle falls about 16 dB.
    let bright = left_of(&mut hall(0.7, 0.0, 0.0, 0.3), 6000.0);
    let dark = left_of(&mut hall(0.7, 1.0, 0.0, 0.3), 6000.0);
    let full = left_of(&mut hall(0.7, 0.5, 0.0, 0.3), 60.0);
    let lean = left_of(&mut hall(0.7, 0.5, 1.0, 0.3), 60.0);
    let mid_a = left_of(&mut hall(0.7, 0.0, 0.0, 0.3), 800.0);
    let mid_b = left_of(&mut hall(0.7, 1.0, 1.0, 0.3), 800.0);
    let what = format!("6 kHz {bright} to {dark}, 60 Hz {full} to {lean}, 800 Hz {mid_a} to {mid_b}");
    assert!(bright > 0.05 && mid_a > 0.05 && full > 0.05, "the open hall lost them: {what}");
    assert!(dark < bright * 0.15, "damp 1 against damp 0 at 6 kHz: {what}");
    assert!(lean < full * 0.1, "low 1 against low 0 at 60 Hz: {what}");
    // The shelves are gentle (6 dB an octave), so with both all the way the
    // middle gives too, but by far less.
    assert!(mid_b > mid_a * 0.45 && mid_b < mid_a * 1.1, "the middle: {what}");
}

/// Nothing grows, at any corner of the settings: loud noise in for two
/// seconds, and from then on every half second is quieter than the one
/// before it (the first may hold what the pre-delay and diffuser still
/// give), and the last is at least 10 dB under the first: the slowest
/// setting, size 1, falls 60 dB in 14.5 s, which is 14.5 dB over the 3.5 s
/// between them. A loop gaining a fraction of a decibel a second fails.
#[test]
fn no_setting_makes_it_grow() {
    for size in [0.0, 0.5, 1.0] {
        for damp in [0.0, 1.0] {
            for low in [0.0, 1.0] {
                for depth in [0.0, 1.0] {
                    let mut h = hall(size, damp, low, depth);
                    let mut noise = Noise(7);
                    let mut top = 0.0f32;
                    for _ in 0..secs(2.0) {
                        let (l, r) = h.process(noise.next(), noise.next());
                        top = top.max(l.abs()).max(r.abs());
                    }
                    let what = format!("size {size} damp {damp} low {low} mod {depth}");
                    assert!(top.is_finite() && top < 40.0, "{what}: peak {top} for noise of 1");
                    let mut before = f32::MAX;
                    let mut first = 0.0f32;
                    for k in 0..8 {
                        let chunk: Vec<f32> = (0..secs(0.5)).map(|_| h.process(0.0, 0.0).0).collect();
                        let now = rms(&chunk);
                        assert!(
                            now.is_finite() && (now < before || now == 0.0),
                            "{what}: half second {k} did not fall, {before} to {now}"
                        );
                        if k == 0 {
                            first = now;
                        }
                        before = now;
                    }
                    assert!(first > 0.0, "{what}: no tail to judge");
                    assert!(
                        before <= first * 0.316,
                        "{what}: {:.1} dB of fall in 3.5 s, the law says 14.5 at the least",
                        20.0 * (first / before.max(1e-30)).log10()
                    );
                }
            }
        }
    }
}

/// Frozen it neither grows nor fades: twenty seconds on, the tail is within
/// a decibel of where it was frozen.
#[test]
fn frozen_it_holds_and_does_not_grow() {
    let mut h = hall(0.5, 0.6, 0.3, 1.0);
    let mut noise = Noise(3);
    for _ in 0..secs(1.0) {
        h.process(noise.next(), noise.next());
    }
    h.set_freeze(true);
    assert!(h.is_frozen());
    // The lines take a moment to stop breathing.
    for _ in 0..secs(1.0) {
        h.process(noise.next(), noise.next());
    }
    let level = |h: &mut Hall| rms(&(0..secs(1.0)).map(|_| h.process(1.0, -1.0).0).collect::<Vec<_>>());
    let at_first = level(&mut h);
    for _ in 0..secs(20.0) {
        h.process(0.0, 0.0);
    }
    let later = level(&mut h);
    let db = 20.0 * (later / at_first).log10();
    assert!(db.abs() < 1.0, "frozen for twenty seconds the tail moved {db:.2} dB");
    // Thawed, it decays again.
    h.set_freeze(false);
    for _ in 0..secs(3.0) {
        h.process(0.0, 0.0);
    }
    assert!(level_of_silence(&mut h) < at_first * 0.05);
}

fn level_of_silence(h: &mut Hall) -> f32 {
    rms(&(0..secs(0.5)).map(|_| h.process(0.0, 0.0).0).collect::<Vec<_>>())
}

/// Silence in, silence out: nothing before a sound, and after one the tail
/// ends in zeros, not in numbers too small to hear that cost a processor
/// dearly.
#[test]
fn silence_in_is_silence_out() {
    let mut h = hall(0.3, 0.6, 0.0, 0.3);
    for _ in 0..secs(0.5) {
        assert_eq!(h.process(0.0, 0.0), (0.0, 0.0));
    }
    let mut noise = Noise(11);
    for _ in 0..secs(0.5) {
        h.process(noise.next(), noise.next());
    }
    // 0.9 s for 60 dB; -400 dB, where the lines are emptied, is 6 s away.
    for _ in 0..secs(9.0) {
        h.process(0.0, 0.0);
    }
    for i in 0..secs(1.0) {
        let (l, r) = h.process(0.0, 0.0);
        assert!(l == 0.0 && r == 0.0, "sample {i} of the tenth second of silence: {l:e} {r:e}");
    }
}

/// The reverb begins on the sound, not after it.
#[test]
fn it_starts_within_two_milliseconds() {
    let (l, r) = impulse(&mut hall(0.5, 0.6, 0.0, 0.3), secs(0.5));
    for ir in [&l, &r] {
        let top = ir.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let first = ir.iter().position(|v| v.abs() > 1e-3 * top).unwrap();
        assert!(first <= secs(0.002), "first sound after {first} samples");
        // And it is not a slap: the first 10 ms hold no more than the next 50.
        assert!(rms(&ir[..secs(0.010)]) < 2.0 * rms(&ir[secs(0.010)..secs(0.060)]));
    }
    // `predelay` moves all of it.
    let mut h = hall(0.5, 0.6, 0.0, 0.3);
    h.set_pre_delay(30.0);
    let (l, _) = impulse(&mut h, secs(0.2));
    assert!(l[..secs(0.030)].iter().all(|&v| v == 0.0), "sound inside the pre-delay");
    assert!(l[secs(0.030)..secs(0.034)].iter().any(|&v| v != 0.0), "nothing right after the pre-delay");
}

/// Left and right of the tail have nothing in common, and their sum does
/// not cancel.
#[test]
fn the_two_sides_are_unrelated() {
    let (l, r) = impulse(&mut hall(0.65, 0.5, 0.0, 0.3), secs(2.0));
    let (a, b) = (secs(0.05), secs(1.5));
    let dot: f64 = l[a..b].iter().zip(&r[a..b]).map(|(x, y)| *x as f64 * *y as f64).sum();
    let (el, er) = (rms(&l[a..b]) as f64, rms(&r[a..b]) as f64);
    let corr = dot / ((b - a) as f64 * el * er);
    assert!(corr.abs() < 0.1, "left against right: {corr}");
    assert!((el / er).ln().abs() < 0.12, "one side louder: {el} {er}");
    let mono: Vec<f32> = l[a..b].iter().zip(&r[a..b]).map(|(x, y)| (x + y) * 0.5).collect();
    let fold = 20.0 * (rms(&mono) as f64 / el).log10();
    assert!((-4.5..-1.5).contains(&fold), "the mono sum is {fold:.1} dB against one side (-3 for unrelated)");
}

/// Moving `size` (or anything else) while sound runs through bends nothing:
/// the settings glide. A steady low sine in; the sharpest corner of what
/// comes out is no sharper when the settings jump end to end four times a
/// second than when they stand still.
#[test]
fn moving_the_settings_does_not_click() {
    let run = |moving: bool| {
        let mut h = hall(0.5, 0.5, 0.5, 0.3);
        let mut out = Vec::new();
        for i in 0..secs(4.0) {
            if moving && i % secs(0.25) == 0 {
                let hi = (i / secs(0.25)) % 2 == 0;
                h.set_room_size(if hi { 0.98 } else { 0.02 });
                h.set_damping(if hi { 0.0 } else { 1.0 });
                h.set_low(if hi { 1.0 } else { 0.0 });
                h.set_mod(if hi { 1.0 } else { 0.0 });
            }
            let x = 0.5 * (6.2832 * 110.0 * i as f32 / SAMPLE_RATE).sin();
            out.push(h.process(x, x).0);
        }
        out[secs(0.5)..].windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0.0f32, f32::max)
            / rms(&out[secs(0.5)..])
    };
    let (still, moved) = (run(false), run(true));
    assert!(moved < still * 1.5, "sharpest corner against the level: {still} standing still, {moved} moving");
}

/// The pre-delay too: moved under a sound it crosses from one place to the
/// other, and a hall that takes another's settings (`adopt`, what a live
/// edit of the `reverb` line does) keeps its tail and bends no more.
#[test]
fn moving_the_predelay_does_not_click() {
    let run = |moving: u8| {
        let mut h = hall(0.5, 0.5, 0.0, 0.3);
        let mut out = Vec::new();
        for i in 0..secs(4.0) {
            if moving > 0 && i % secs(0.5) == 0 && i > 0 {
                let far = (i / secs(0.5)) % 2 == 1;
                if moving == 1 {
                    h.set_pre_delay(if far { 43.7 } else { 0.0 });
                } else {
                    let mut other = hall(if far { 0.9 } else { 0.2 }, 0.2, 0.6, 0.0);
                    other.set_pre_delay(if far { 80.0 } else { 3.0 });
                    h.adopt(&mut other);
                }
            }
            let x = 0.5 * (6.2832 * 110.0 * i as f32 / SAMPLE_RATE).sin();
            out.push(h.process(x, x).0);
        }
        (
            out[secs(0.4)..].windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0.0f32, f32::max)
                / rms(&out[secs(0.4)..]),
            rms(&out[secs(3.6)..]),
        )
    };
    let (still, moved, adopted) = (run(0), run(1), run(2));
    assert!(
        moved.0 < still.0 * 1.5,
        "sharpest corner against the level: {} standing still, {} moving",
        still.0,
        moved.0
    );
    assert!(adopted.0 < still.0 * 1.5, "sharpest corner: {} standing still, {} adopting", still.0, adopted.0);
    assert!(adopted.1 > still.1 * 0.2, "adopting settings emptied the hall: {} against {}", adopted.1, still.1);
}

/// A pre-delay moved under a sound gives every sample that went in once:
/// raised, the sound the old place had already given is not given again by
/// the new one (it was, and a burst 1 ms before a move from 0 to 90 ms came
/// out with twice its energy); lowered, what the new place is already past
/// still comes from the old one (dropped, half of this test's energy would
/// be gone). Two noise bursts in, the pre-delay moved 1 ms after the first.
/// The energy that comes out is never more than that of not moving it, and
/// not much less: the sound the 30 ms fade falls on is shared between the
/// two places, weights adding to one, and two halves a moment apart carry
/// less than the whole (down to 0.75 of it here).
#[test]
fn a_moved_predelay_gives_every_sample_once() {
    let run = |from: f32, to: f32, moved: bool| {
        let mut h = hall(0.3, 0.5, 0.0, 0.0);
        h.set_pre_delay(from);
        let mut noise = Noise(5);
        let mut energy = 0.0f64;
        for i in 0..secs(4.0) {
            if moved && i == secs(0.110) {
                h.set_pre_delay(to);
            }
            // A burst that ends 1 ms before the move, and one after it.
            let on = (secs(0.104)..secs(0.109)).contains(&i) || (secs(1.0)..secs(1.005)).contains(&i);
            let x = if on { noise.next() } else { 0.0 };
            let (l, r) = h.process(x, x);
            energy += (l * l + r * r) as f64;
        }
        energy
    };
    for (from, to) in [(0.0, 20.0), (0.0, 90.0), (10.0, 60.0), (90.0, 0.0), (60.0, 10.0), (20.0, 0.0)] {
        let ratio = run(from, to, true) / run(from, to, false);
        assert!((0.72..1.05).contains(&ratio), "predelay {from} to {to} ms: {ratio} of the energy of not moving");
    }
}

/// A setting given before any sound lands at once; the same hall made twice
/// plays the same samples, and `reset` makes it new.
#[test]
fn it_is_the_same_every_time() {
    let mut a = hall(0.8, 0.2, 0.4, 0.7);
    let mut b = hall(0.8, 0.2, 0.4, 0.7);
    let mut noise = Noise(5);
    let dry: Vec<f32> = (0..secs(1.0)).map(|_| noise.next()).collect();
    let first: Vec<(f32, f32)> = dry.iter().map(|&x| a.process(x, -x)).collect();
    assert!(dry.iter().zip(&first).all(|(&x, &y)| b.process(x, -x) == y));
    a.reset();
    assert!(dry.iter().zip(&first).all(|(&x, &y)| a.process(x, -x) == y), "after reset it is not as new");
}

// ── In a song ──

const SONG: &str = r#"
tempo 120
scale F minor
REVERB
module keys pad { attack 0.01 release 0.2 }
pattern chord { Fm9:0.7 ..*3 -*12 }
track pad { play chord using pad level 0.5 reverb_send 0.8 out > master }
"#;

fn render(reverb: &str, steps: usize) -> Vec<f32> {
    let mut e = SongEngine::from_source(&SONG.replace("REVERB", reverb)).expect("load");
    e.start();
    let (l, r) = e.render_steps(steps);
    l.into_iter().chain(r).collect()
}

/// What the send adds to a song: the song with its `reverb_send` open less
/// the same song with it shut.
fn wet_of(reverb: &str, steps: usize) -> Vec<f32> {
    let song = TICK.replace("REVERB", reverb);
    let (open, shut) = (play(&song, steps), play(&song.replace("reverb_send 0.8", "reverb_send 0"), steps));
    open.iter().zip(&shut).map(|(a, b)| a - b).collect()
}

const TICK: &str = r#"
tempo 120
REVERB
instrument tick { noise > adsr(0.001, 0.03, 0, 0.01) > out }
pattern p { C3 -*15 }
track t { play p using tick level 0.5 reverb_send 0.8 out > master }
"#;

fn play(song: &str, steps: usize) -> Vec<f32> {
    let mut e = SongEngine::from_source(song).expect("load");
    e.start();
    e.render_steps(steps).0
}

/// The send's reverb is the hall with nothing written: a song without a
/// `reverb` line, one with a line and no `type`, and one that says
/// `type=hall` all play it. It is told from the comb reverb the send had
/// before by where it starts: on the sound, not 75 ms after it.
#[test]
fn the_send_is_the_hall_with_nothing_written() {
    let plain = render("reverb size=0.7 damp=0.4 predelay=20", 32);
    let said = render("reverb size=0.7 damp=0.4 predelay=20 type=hall", 32);
    assert!(plain == said, "`type=hall` is not what a song without `type` plays");
    assert!(render("", 32) == render("reverb size=0.3 damp=0.6", 32), "no `reverb` line is not size 0.3 damp 0.6");

    // The tick sounds from the first sample; the send answers within a few
    // milliseconds of it (the comb reverb's first sound came 75 ms after),
    // and `predelay` is all the silence there is.
    let first = |x: &[f32]| x.iter().position(|v| v.abs() > 1e-5).expect("the send is silent") as f32 / SAMPLE_RATE;
    for line in ["", "reverb size=0.5", "reverb size=0.5 type=hall"] {
        let at = first(&wet_of(line, 8));
        assert!(at < 0.008, "`{line}`: the send starts {:.1} ms after the sound", at * 1000.0);
    }
    let waited = first(&wet_of("reverb size=0.5 predelay=40", 8)) - first(&wet_of("reverb size=0.5", 8));
    assert!((waited - 0.040).abs() < 0.001, "predelay=40 moved the send's start by {:.1} ms", waited * 1000.0);

    // And it is this file's `Hall`, sample for sample: the same song with
    // the hall as a node on a bus that everything the send got goes to.
    let bus = TICK
        .replace("REVERB", "bus room\nroom { in > hall(0.5, damp=60%) > out }")
        .replace("reverb_send 0.8 out > master", "out > room");
    let node = play(&bus, 8);
    let send = wet_of("reverb size=0.5 damp=0.6", 8);
    let (peak_n, peak_s) = (peak(&node), peak(&send));
    let off = node.iter().zip(&send).map(|(n, s)| (n / peak_n - s / peak_s).abs()).fold(0.0f32, f32::max);
    assert!(off < 0.02, "the send is not the hall node's reverb: shapes {off} apart");
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// The hall as the send: its tail outlasts the note and a scene can freeze
/// it.
#[test]
fn the_hall_as_the_send() {
    let hall = render("reverb size=0.65 damp=0.5", 64);
    let half = hall.len() / 2;
    // The last quarter of the left channel: the note is long gone.
    let tail = rms(&hall[half * 3 / 4..half]);
    assert!(tail > 1e-5, "no tail: {tail}");

    let frozen = r#"
tempo 120
scale F minor
reverb size=0.5 damp=0.2 mod=60%
module keys pad { attack 0.2 release 0.3 }
pattern chord { Fm9:0.7 ..*3 -*12 }
pattern silence { -*16 }
track pad { play chord using pad level 0.5 reverb_send 0.8 out > master }
scene bloom { track pad { play chord using pad } }
scene tail { FREEZE track pad { play silence using pad } }
arrange { bloom x1 tail x2 }
"#;
    let ratio = |freeze: &str| {
        let mut e = SongEngine::from_source(&frozen.replace("FREEZE", freeze)).expect("load");
        e.start();
        let _ = e.render_steps(16);
        let (early, _) = e.render_steps(4);
        let _ = e.render_steps(20);
        let (late, _) = e.render_steps(4);
        rms(&late) / rms(&early).max(1e-9)
    };
    assert!(ratio("") < 0.5, "an unfrozen tail decays: {}", ratio(""));
    assert!(ratio("reverb_freeze = 1") > 0.7, "a frozen tail holds: {}", ratio("reverb_freeze = 1"));
}

/// The words of the `reverb` line. `low` and `mod` need no `type`;
/// `type=hall` is read and is nothing; `type=classic` names a reverb that is
/// gone and says what to do; `size` and `damp` outside 0..1 are refused.
#[test]
fn the_reverb_line_reads_its_words() {
    let ast = dsl::parse("tempo 120\nreverb size=0.6 damp=0.4 low=25% mod=0.5 predelay=15\n").expect("parses");
    let r = &ast.globals.send_reverb;
    assert_eq!((r.size, r.low, r.modulation, r.predelay), (Some(0.6), Some(0.25), Some(0.5), Some(15.0)));
    // A file that wrote `type=hall` is the same song as one that did not,
    // wherever on the line it stands.
    for said in [
        "reverb type=hall size=0.6 damp=0.4 low=25% mod=0.5 predelay=15",
        "reverb size=0.6 damp=0.4 low=25% mod=0.5 predelay=15 type=hall",
    ] {
        let with = dsl::parse(&format!("tempo 120\n{said}\n")).expect(said);
        assert_eq!(with.globals.send_reverb, ast.globals.send_reverb, "{said}");
    }
    for (line, says) in [
        ("reverb type=classic", "the classic reverb is gone"),
        ("reverb type=classic", "add 75 to `predelay` to keep that gap (it stops at 100)"),
        ("reverb size=0.5 type=classic damp=0.4", "delete `type=classic`"),
        ("reverb type=plate", "the send has one reverb"),
        ("reverb type=0.5", "the send has one reverb"),
        ("reverb mod=130%", "outside 0..1"),
        ("reverb low=2", "outside 0..1"),
        ("reverb damp=40", "damp 40 is outside 0..1"),
        ("reverb type=hall damp=40", "damp 40 is outside 0..1"),
        ("reverb size=1.5", "size 1.5 is outside 0..1"),
    ] {
        let errs = dsl::parse(&format!("tempo 120\n{line}\n")).expect_err(line);
        assert!(errs.iter().any(|e| e.message.contains(says) && e.line == 2), "{line}: {:?}", errs);
    }
    // `size` and `damp` are shares like `low` and `mod`, and take a
    // percentage as they do; out of range it is one error, about the range.
    let pct = dsl::parse("tempo 120\nreverb size=80% damp=35%\n").expect("percentages").globals.send_reverb;
    assert_eq!((pct.size, pct.damp), (Some(0.8), Some(0.35)));
    let errs = dsl::parse("tempo 120\nreverb size=180%\n").expect_err("180%");
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].message.contains("size 1.8 is outside 0..1"), "{errs:?}");
    // The ends of the span are inside it.
    dsl::parse("tempo 120\nreverb size=0 damp=1\nreverb size=1 damp=0\n").expect("0 and 1");
}

/// Several `reverb` lines make one reverb: the 0..1 is checked on what the
/// song ends up with, and the error points at the number.
#[test]
fn the_range_holds_across_reverb_lines() {
    for (lines, says, at) in [
        ("reverb damp=40\nreverb size=0.5", "damp 40 is outside 0..1", 2),
        ("reverb size=1.5\nreverb type=hall", "size 1.5 is outside 0..1", 2),
        ("reverb predelay=10\nreverb damp=40", "damp 40 is outside 0..1", 3),
        ("reverb size=0.5\nreverb size=3 predelay=10", "size 3 is outside 0..1", 3),
    ] {
        let errs = dsl::parse(&format!("tempo 120\n{lines}\n")).expect_err(lines);
        assert!(errs.iter().any(|e| e.message.contains(says) && e.line == at), "{lines}: {:?}", errs);
    }
    // What a later line writes is what plays: a number put right leaves
    // nothing to refuse.
    let ast = dsl::parse("tempo 120\nreverb damp=40\nreverb damp=0.4\n").expect("put right");
    assert_eq!(ast.globals.send_reverb.damp, Some(0.4));
}

/// The node: `hall(...)` on a bus is this reverb, wet only, and wide.
#[test]
fn the_hall_node_on_a_bus() {
    let song = r#"
tempo 120
bus room
room { in > hall(0.6, damp=40%, low=20%, mod=50%, predelay=10ms) > out }
instrument tick { noise > adsr(0.001, 0.03, 0, 0.01) > out }
pattern p { C3 -*15 }
track t { play p using tick level 0.5 out > room }
"#;
    let mut e = SongEngine::from_source(song).expect("load");
    e.start();
    let (l, r) = e.render_steps(16);
    let late = l.len() / 2..l.len() * 3 / 4;
    assert!(rms(&l[late.clone()]) > 1e-5, "no tail from the node");
    let dot: f32 = l[late.clone()].iter().zip(&r[late.clone()]).map(|(a, b)| a * b).sum();
    let corr = dot / (late.len() as f32 * rms(&l[late.clone()]) * rms(&r[late]));
    assert!(corr.abs() < 0.3, "the node's two sides: {corr}");
    for (bad, says) in [("hall(1.5)", "size"), ("hall(0.5, damp=3)", "damp"), ("hall(0.5, predelay=500ms)", "predelay")]
    {
        let src = song.replace("hall(0.6, damp=40%, low=20%, mod=50%, predelay=10ms)", bad);
        let err = match SongEngine::from_source(&src) {
            Err(e) => format!("{e:?}"),
            Ok(_) => panic!("{bad} was accepted"),
        };
        assert!(err.contains(says), "{bad}: {err}");
    }
}
