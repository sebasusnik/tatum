//! The delay's loop as a tape or dub echo wears a sound down: `damp=` a
//! lowpass and `low=` a highpass on what is fed back, so each repeat is
//! darker and thinner than the one before, and `drive=` a soft saturation
//! there that rounds the loud repeats and lifts nothing.
//!
//! All three are off at 0, and then the delay plays what it did without
//! them, sample for sample. Their corners are in Hz, so they sit in the same
//! place at every rate the engine is built for.

use tatum_core::dsl::{self, compiler};
use tatum_core::effects::delay::Delay;
use tatum_core::graph::node::NodeSpec;
use tatum_core::SAMPLE_RATE;

/// The loop with nothing in it, written out: the reference a delay with
/// `damp`, `low` and `drive` at 0 must match sample for sample.
struct Plain {
    l: Vec<f32>,
    r: Vec<f32>,
    at: usize,
    feedback: f32,
}

impl Plain {
    fn new(samples: usize, feedback: f32) -> Self {
        Self { l: vec![0.0; samples], r: vec![0.0; samples], at: 0, feedback }
    }
    fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (dl, dr) = (self.l[self.at], self.r[self.at]);
        self.l[self.at] = l + dr * self.feedback;
        self.r[self.at] = r + dl * self.feedback;
        self.at = (self.at + 1) % self.l.len();
        (dl, dr)
    }
}

fn seconds(s: f32) -> usize {
    (SAMPLE_RATE * s) as usize
}

/// Decaying bursts of a few partials, different left and right.
fn plucks(i: usize) -> (f32, f32) {
    let period = seconds(0.37);
    let (k, n) = (i % period, (i / period) as f32);
    let t = k as f32 / SAMPLE_RATE;
    let env = (-t * 18.0).exp();
    let f = 220.0 * (1.0 + (n % 5.0) * 0.25);
    let tone = (t * f * core::f32::consts::TAU).sin() + 0.4 * (t * f * 3.01 * core::f32::consts::TAU).sin();
    (0.4 * env * tone, 0.3 * env * (t * f * 1.5 * core::f32::consts::TAU).sin())
}

fn chain_delay(args: &str) -> Result<NodeSpec, String> {
    let src = format!(
        "tempo 120\nmodule beats kit {{ hihat_level 1.0 }}\npattern b {{ hat: X - - - - - - - }}\n\
         track d {{ play b using kit out > delay({args}) > master }}\n"
    );
    let ast = dsl::parse(&src).map_err(|e| format!("{e:?}"))?;
    let compiled = compiler::compile(&ast).map_err(|e| format!("{e:?}"))?;
    Ok(compiled.tracks[0].insert_fx[0].spec)
}

#[test]
fn with_nothing_asked_the_loop_is_the_plain_one_sample_for_sample() {
    // As a song makes it: `delay(1/8, 0.6)`, and the same with every new
    // argument written at 0.
    for args in ["1/8, 0.6", "1/8, 0.6, damp=0, low=0, drive=0", "1/8, 0.6, damp=0%, low=0%"] {
        let spec = chain_delay(args).unwrap();
        let mut node = spec.instantiate_in_chain(120.0);
        node.set_bpm(120.0);
        let mut plain = Plain::new(seconds(0.25), 0.6);
        for i in 0..seconds(4.0) {
            let (l, r) = plucks(i);
            let (a, b) = (node.process_stereo(l, r), plain.process(l, r));
            assert_eq!((a.0.to_bits(), a.1.to_bits()), (b.0.to_bits(), b.1.to_bits()), "delay({args}): sample {i}");
        }
    }
    // And asked for, it is not.
    for args in ["1/8, 0.6, damp=0.3", "1/8, 0.6, low=0.3", "1/8, 0.6, drive=1"] {
        let mut node = chain_delay(args).unwrap().instantiate_in_chain(120.0);
        node.set_bpm(120.0);
        let mut plain = Plain::new(seconds(0.25), 0.6);
        let differs = (0..seconds(2.0)).any(|i| {
            let (l, r) = plucks(i);
            node.process_stereo(l, r) != plain.process(l, r)
        });
        assert!(differs, "delay({args}) plays as the plain one");
    }
}

/// How many samples apart the repeats of the tests below are: a line of
/// 2048 samples at 44.1 kHz, the same length of time at any rate.
fn line() -> usize {
    seconds(2048.0 / 44100.0)
}

/// One impulse into the left of a delay of `line()` samples: the first
/// `passes` repeats, each as the stretch of samples it arrives in (it
/// crosses from side to side each pass, so both are summed).
fn passes(set: impl Fn(&mut Delay), amplitude: f32, passes: usize) -> Vec<Vec<f32>> {
    let n = line();
    let mut d = Delay::new(SAMPLE_RATE, 1.0);
    d.set_time(n as f32 / SAMPLE_RATE + 0.5 / SAMPLE_RATE, SAMPLE_RATE);
    set(&mut d);
    let mut out = vec![Vec::with_capacity(n); passes];
    for i in 0..n * (passes + 1) {
        let x = if i == 0 { amplitude } else { 0.0 };
        let (l, r) = d.process_stereo_wet(x, 0.0);
        if i >= n {
            out[i / n - 1].push(l + r);
        }
    }
    out
}

/// The magnitude of `x`'s spectrum at each of `bins` frequencies evenly
/// spread from 0 to half the sample rate (the first is 0 Hz).
fn spectrum(x: &[f32], bins: usize) -> Vec<f64> {
    (0..bins)
        .map(|k| {
            let w = core::f64::consts::PI * k as f64 / bins as f64;
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, s) in x.iter().enumerate() {
                re += *s as f64 * (w * i as f64).cos();
                im -= *s as f64 * (w * i as f64).sin();
            }
            (re * re + im * im).sqrt()
        })
        .collect()
}

/// Where the middle of a sound's spectrum is, in Hz, weighted by energy.
fn centroid(x: &[f32]) -> f64 {
    let bins = 256;
    let mag = spectrum(x, bins);
    let hz = |k: usize| k as f64 / bins as f64 * SAMPLE_RATE as f64 / 2.0;
    let total: f64 = mag.iter().map(|m| m * m).sum();
    mag.iter().enumerate().map(|(k, m)| hz(k) * m * m).sum::<f64>() / total
}

/// The level of `x` at `hz`, in dB against an impulse of 1.
fn level_at(x: &[f32], hz: f64) -> f64 {
    let w = core::f64::consts::TAU * hz / SAMPLE_RATE as f64;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, s) in x.iter().enumerate() {
        re += *s as f64 * (w * i as f64).cos();
        im -= *s as f64 * (w * i as f64).sin();
    }
    20.0 * (re * re + im * im).sqrt().log10()
}

#[test]
fn each_repeat_is_darker_than_the_last_with_damp() {
    for damp in [0.25, 0.5, 0.8, 1.0] {
        let found = passes(
            |d| {
                d.set_feedback(0.9);
                d.set_damp(damp);
            },
            1.0,
            6,
        );
        let c: Vec<f64> = found.iter().map(|p| centroid(p)).collect();
        for w in c.windows(2) {
            assert!(w[1] < w[0] * 0.97, "damp {damp}: the centroids of the repeats do not fall: {c:?}");
        }
        // The first repeat is the sound as it went in: the whole band.
        let flat = SAMPLE_RATE as f64 / 4.0;
        assert!((c[0] - flat).abs() < flat * 0.02, "damp {damp}: the first repeat is at {} Hz", c[0]);
    }
    // More damp, darker: the third repeat at each setting.
    let third = |damp: f32| {
        centroid(
            &passes(
                |d| {
                    d.set_feedback(0.9);
                    d.set_damp(damp);
                },
                1.0,
                3,
            )[2],
        )
    };
    let c: Vec<f64> = [0.0, 0.25, 0.5, 0.75, 1.0].iter().map(|d| third(*d)).collect();
    assert!(c.windows(2).all(|w| w[1] < w[0]), "more damp is not darker: {c:?}");
    // Without it they hold where they are.
    let flat = SAMPLE_RATE as f64 / 4.0;
    assert!((c[0] - flat).abs() < flat * 0.01, "with no damp the third repeat is at {} Hz", c[0]);
}

#[test]
fn each_repeat_is_thinner_than_the_last_with_low() {
    for low in [0.25, 0.5, 1.0] {
        let found = passes(
            |d| {
                d.set_feedback(0.9);
                d.set_low(low);
            },
            1.0,
            6,
        );
        // What is under 100 Hz against what is at 5 kHz, repeat by repeat.
        let lows: Vec<f64> = found.iter().map(|p| level_at(p, 60.0) - level_at(p, 5000.0)).collect();
        for w in lows.windows(2).skip(1) {
            assert!(w[1] < w[0] - 0.2, "low {low}: the lows of the repeats do not fall: {lows:?}");
        }
        let c: Vec<f64> = found.iter().map(|p| centroid(p)).collect();
        assert!(c.windows(2).all(|w| w[1] >= w[0]), "low {low}: the repeats do not thin out: {c:?}");
    }
}

#[test]
fn the_corners_are_where_the_table_says_at_any_rate() {
    // One pass round the loop, against the same pass with nothing in it:
    // 3 dB down at the corner, 6 dB an octave past it.
    let once = |set: &dyn Fn(&mut Delay), hz: f64| {
        let shaped = passes(
            |d| {
                d.set_feedback(0.9);
                set(d);
            },
            1.0,
            2,
        );
        let plain = passes(|d| d.set_feedback(0.9), 1.0, 2);
        level_at(&shaped[1], hz) - level_at(&plain[1], hz)
    };
    // (damp, its corner in Hz)
    for (damp, corner) in [(0.5f32, 2828.0), (0.75, 1064.0), (1.0, 400.0)] {
        let at = once(&|d| d.set_damp(damp), corner);
        assert!((-3.9..=-2.5).contains(&at), "damp {damp}: {at:.2} dB at {corner} Hz");
        let under = once(&|d| d.set_damp(damp), corner / 8.0);
        assert!(under > -0.2, "damp {damp}: {under:.2} dB three octaves under its corner");
        let over = once(&|d| d.set_damp(damp), corner * 2.0);
        assert!((-8.6..=-6.0).contains(&over), "damp {damp}: {over:.2} dB an octave over its corner");
    }
    // (low, its corner in Hz)
    for (low, corner) in [(0.5f32, 141.4), (0.75, 376.0), (1.0, 1000.0)] {
        let at = once(&|d| d.set_low(low), corner);
        assert!((-3.9..=-2.3).contains(&at), "low {low}: {at:.2} dB at {corner} Hz");
        let over = once(&|d| d.set_low(low), corner * 8.0);
        assert!(over > -0.1, "low {low}: {over:.2} dB three octaves over its corner");
        // The top of the band passes whole, pass after pass.
        let top = once(&|d| d.set_low(low), SAMPLE_RATE as f64 * 0.45);
        assert!(top > -0.02, "low {low}: {top:.3} dB near the top of the band");
        let under = once(&|d| d.set_low(low), corner / 2.0);
        assert!((-8.2..=-5.8).contains(&under), "low {low}: {under:.2} dB an octave under its corner");
    }
}

#[test]
fn drive_rounds_the_loud_repeats_leaves_the_quiet_ones_and_lifts_nothing() {
    let second = |drive: f32, amplitude: f32| {
        let p = passes(
            |d| {
                d.set_feedback(0.5);
                d.set_drive(drive);
            },
            amplitude,
            2,
        );
        p[1].iter().fold(0.0f32, |m, s| m.max(s.abs()))
    };
    // A quiet repeat comes back at the feedback's level, as with no drive.
    for drive in [0.5, 1.0, 4.0, 10.0] {
        let quiet = second(drive, 0.002);
        assert!((quiet / 0.001 - 1.0).abs() < 0.001, "drive {drive}: a quiet repeat comes back at {quiet}");
    }
    // A loud one is rounded: tanh(4 * 0.5) / 4 for an impulse of 1.
    let loud = second(4.0, 1.0);
    assert!((loud - 2.0f32.tanh() / 4.0).abs() < 2e-3, "drive 4: a full-scale repeat comes back at {loud}");
    // And never louder than with no drive, at any level and any drive.
    for drive in [0.1, 0.5, 1.0, 2.0, 4.0, 7.0, 10.0] {
        for k in 0..60 {
            let amplitude = 0.001 * 1.26f32.powi(k);
            let (with, without) = (second(drive, amplitude), second(0.0, amplitude));
            assert!(with <= without * 1.000_001, "drive {drive} lifted a repeat of {amplitude}: {with} over {without}");
            assert!(with <= 1.0 / drive + 1e-6, "drive {drive}: a repeat of {with}");
        }
    }
}

/// Loud plucks for five seconds into the most feedback, then the repeats
/// alone for twenty-five.
fn rung_out(set: impl Fn(&mut Delay)) -> (Vec<f32>, Vec<f32>) {
    let mut d = Delay::new(SAMPLE_RATE, 2.0);
    d.set_time(0.3, SAMPLE_RATE);
    d.set_feedback(0.95);
    d.set_mix(1.0);
    set(&mut d);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    for i in 0..seconds(30.0) {
        let (a, b) = if i < seconds(5.0) { plucks(i) } else { (0.0, 0.0) };
        let (x, y) = d.process_stereo(a * 2.5, b * 2.5);
        l.push(x);
        r.push(y);
    }
    (l, r)
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

#[test]
fn the_most_feedback_stays_bounded_with_any_drive() {
    let (plain_l, plain_r) = rung_out(|_| {});
    let plain = peak(&plain_l).max(peak(&plain_r));
    type Setting = (&'static str, fn(&mut Delay));
    let settings: [Setting; 6] = [
        ("drive 10", |d| d.set_drive(10.0)),
        ("drive 1", |d| d.set_drive(1.0)),
        ("drive 0.2", |d| d.set_drive(0.2)),
        ("drive 10, damp and low", |d| {
            d.set_drive(10.0);
            d.set_damp(0.5);
            d.set_low(0.5);
        }),
        ("drive 10, full wow and flutter", |d| {
            d.set_drive(10.0);
            d.set_wow(1.0);
            d.set_flutter(1.0);
        }),
        ("drive 3, damp, low, wow and flutter", |d| {
            d.set_drive(3.0);
            d.set_damp(0.3);
            d.set_low(1.0);
            d.set_wow(1.0);
            d.set_flutter(1.0);
        }),
    ];
    for (name, set) in settings {
        let (l, r) = rung_out(set);
        assert!(l.iter().chain(&r).all(|s| s.is_finite()), "{name}: a NaN or an infinity");
        let loudest = peak(&l).max(peak(&r));
        // The wow's cubic read can top the samples it reads between by a
        // little; the loop itself adds nothing.
        assert!(loudest <= plain * 1.05, "{name}: peak {loudest}, and {plain} with no drive");
        // The repeats die: the last second is far under the loudest.
        let tail = peak(&l[l.len() - seconds(1.0)..]).max(peak(&r[r.len() - seconds(1.0)..]));
        assert!(tail < loudest * 0.25, "{name}: the repeats do not die: {tail} in the last second, peak {loudest}");
    }
}

#[test]
fn wow_and_flutter_still_bend_the_repeats_with_the_loop_shaped() {
    // A steady 440 Hz sine through a quarter of a second with feedback: its
    // pitch read cycle by cycle from the zero crossings of what comes back.
    let swing = |wow: f32, flutter: f32| {
        let mut d = Delay::new(SAMPLE_RATE, 1.0);
        d.set_time(0.25, SAMPLE_RATE);
        d.set_feedback(0.5);
        d.set_damp(0.4);
        d.set_low(0.3);
        d.set_drive(2.0);
        d.set_wow(wow);
        d.set_flutter(flutter);
        let mut x = Vec::new();
        for i in 0..seconds(12.0) {
            let s = (i as f64 / SAMPLE_RATE as f64 * 440.0 * core::f64::consts::TAU).sin() as f32 * 0.5;
            x.push(d.process_stereo_wet(s, s).0);
        }
        let mut crossings = Vec::new();
        for i in seconds(1.0)..x.len() {
            if x[i - 1] < 0.0 && x[i] >= 0.0 {
                crossings.push((i - 1) as f32 + x[i - 1] / (x[i - 1] - x[i]));
            }
        }
        let hz: Vec<f32> = crossings.windows(2).map(|w| SAMPLE_RATE / (w[1] - w[0])).collect();
        let mean = hz.iter().sum::<f32>() / hz.len() as f32;
        hz.iter().map(|f| (1200.0 * (f / mean).log2()).abs()).fold(0.0f32, f32::max)
    };
    let still = swing(0.0, 0.0);
    // (Linear zero crossings of a driven sine: a cent or two at 22.05 kHz.)
    assert!(still < 3.0, "with no wow the pitch moves {still} cents");
    for (wow, flutter) in [(1.0, 0.0), (0.0, 1.0), (0.5, 0.5)] {
        let bent = swing(wow, flutter);
        assert!(bent > 8.0, "wow {wow}, flutter {flutter}: the pitch moves only {bent} cents with the loop shaped");
    }
}

#[test]
fn the_shaped_loop_is_the_same_every_time_and_after_a_reset() {
    let set = |d: &mut Delay| {
        d.set_drive(3.0);
        d.set_damp(0.6);
        d.set_low(0.4);
        d.set_wow(0.5);
    };
    let (a, b) = (rung_out(set), rung_out(set));
    assert!(a.0.iter().zip(&b.0).all(|(x, y)| x.to_bits() == y.to_bits()));
    assert!(a.1.iter().zip(&b.1).all(|(x, y)| x.to_bits() == y.to_bits()));

    let mut d = Delay::new(SAMPLE_RATE, 1.0);
    d.set_feedback(0.8);
    set(&mut d);
    let run =
        |d: &mut Delay| (0..seconds(2.0)).map(|i| d.process_stereo_wet(plucks(i).0, plucks(i).1)).collect::<Vec<_>>();
    let first = run(&mut d);
    d.reset();
    let again = run(&mut d);
    assert!(first.iter().zip(&again).all(|(x, y)| x.0.to_bits() == y.0.to_bits() && x.1.to_bits() == y.1.to_bits()));
}

#[test]
fn the_loop_is_not_left_on_denormals() {
    let mut d = Delay::new(SAMPLE_RATE, 0.1);
    d.set_time(0.01, SAMPLE_RATE);
    d.set_feedback(0.5);
    d.set_damp(1.0);
    d.set_low(0.2);
    d.set_drive(1.0);
    d.process_stereo_wet(1.0, 1.0);
    let n = seconds(20.0);
    let mut small = 0;
    for i in 0..n {
        let (l, r) = d.process_stereo_wet(0.0, 0.0);
        if i >= n - seconds(1.0) {
            small += [l, r].iter().filter(|s| **s != 0.0 && s.abs() < f32::MIN_POSITIVE).count();
        }
    }
    assert_eq!(small, 0, "{small} denormal samples in the last second of twenty of silence");
}

#[test]
fn the_three_are_written_as_shares_and_a_gain() {
    let Ok(NodeSpec::Delay { sync_div, feedback, damp, low, drive, wow, .. }) =
        chain_delay("3/16, 0.6, damp=50%, low=0.3, drive=2, wow=20%")
    else {
        panic!("did not compile to a delay")
    };
    assert_eq!((sync_div, feedback), (0.1875, 0.6));
    assert!((damp - 0.5).abs() < 1e-6 && (low - 0.3).abs() < 1e-6 && drive == 2.0 && (wow - 0.2).abs() < 1e-6);
    let Ok(NodeSpec::Delay { damp, low, drive, .. }) = chain_delay("1/8, 0.4") else { panic!() };
    assert_eq!((damp, low, drive), (0.0, 0.0, 0.0));

    for (bad, says) in [
        ("1/8, 0.4, damp=2", "damp = 2 is out of range (0..1)"),
        ("1/8, 0.4, low=-0.1", "out of range (0..1)"),
        ("1/8, 0.4, drive=11", "drive = 11 is out of range (0..10)"),
        ("1/8, 0.4, damp=2khz", "'damp' takes % or a plain 0..1"),
        ("1/8, 0.4, drive=3db", "'drive' takes no unit"),
    ] {
        let err = chain_delay(bad).err().unwrap_or_else(|| panic!("delay({bad}) was taken"));
        assert!(err.contains(says), "delay({bad}): {err}");
    }
}
