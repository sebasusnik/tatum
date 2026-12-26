//! The building blocks held to what a professional instrument does, at
//! whatever rate the engine is built for. The numbers are the ones the
//! harness in `examples/quality` reports; here they are limits.
//!
//! Frequencies are written as they are at 44.1 kHz and scale with the rate
//! where the block's behaviour does ("under 10 kHz" is under 0.227 of the
//! rate), so the same test means the same thing at 22050 and 32000 Hz.

use tatum_core::primitives::oscillator::{Oscillator, Waveform};
use tatum_core::SAMPLE_RATE;

const N: usize = 1 << 16;
const FS: f64 = SAMPLE_RATE as f64;

/// A frequency written for 44.1 kHz, at the engine's rate.
fn scaled(hz: f64) -> f64 {
    hz * FS / 44100.0
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-17 * sum {
        term *= (x / (2.0 * k)) * (x / (2.0 * k));
        sum += term;
        k += 1.0;
    }
    sum
}

/// Magnitudes of the first `N` samples of `x` under a Kaiser window (beta
/// 20: side lobes under -150 dB), a sine of amplitude 1 reading 1.
fn spectrum(x: &[f32]) -> Vec<f64> {
    assert!(x.len() >= N);
    let beta = 20.0;
    let w: Vec<f64> = (0..N)
        .map(|i| {
            let r = 2.0 * i as f64 / (N - 1) as f64 - 1.0;
            bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / bessel_i0(beta)
        })
        .collect();
    let gain: f64 = w.iter().sum::<f64>() / 2.0;
    let mut re: Vec<f64> = x[..N].iter().zip(&w).map(|(v, w)| *v as f64 * w).collect();
    let mut im = vec![0.0; N];
    tatum_debug::fft::fft(&mut re, &mut im);
    (0..N / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt() / gain).collect()
}

fn bin(hz: f64) -> usize {
    (hz * N as f64 / FS).round() as usize
}

/// The window's main lobe either side of a line, in bins.
const LOBE: usize = 12;

/// The strongest line under `top` Hz that is not a multiple of `f0` (nor
/// DC), against the line at `f0`, in dB.
fn stray(mag: &[f64], f0: f64, top: f64) -> f64 {
    let fund = mag[bin(f0) - 2..bin(f0) + 3].iter().fold(0.0f64, |m, v| m.max(*v));
    let mut worst = 0.0f64;
    for (k, &v) in mag.iter().enumerate().take(bin(top)).skip(LOBE) {
        let h = (k as f64 * FS / N as f64 / f0).round();
        if (k as f64 - h * f0 * N as f64 / FS).abs() > LOBE as f64 {
            worst = worst.max(v);
        }
    }
    db(worst / fund)
}

fn osc(wave: Waveform, hz: f64) -> Vec<f32> {
    let mut o = Oscillator::new(wave, SAMPLE_RATE);
    o.set_drift_enabled(false);
    o.set_frequency(hz as f32);
    (0..N + 4096).map(|_| o.next_sample()).skip(4096).collect()
}

/// An oscillator's harmonics past half the sample rate come back down as
/// tones that belong to no note. With a two-point polyBLEP at the sample
/// rate a saw at 880 Hz had them at -55 dBc under 10 kHz, a saw at 7 kHz at
/// -38 dBc, and a triangle, which had no band-limiting at all, at -28 dBc.
#[test]
fn what_folds_under_an_oscillator_is_80_db_down() {
    let top = scaled(10_000.0);
    for (name, wave, limit) in [
        ("saw", Waveform::Saw, -80.0),
        ("square", Waveform::Square, -80.0),
        ("pulse 25%", Waveform::Pulse(0.25), -80.0),
        ("triangle", Waveform::Triangle, -100.0),
    ] {
        for note in [220.5, 880.3, 1760.7, 3520.9, 7040.3] {
            let hz = scaled(note);
            let found = stray(&spectrum(&osc(wave, hz)), hz, top);
            assert!(found < limit, "{name} at {hz:.0} Hz: {found:.1} dBc folds under {top:.0} Hz (limit {limit})");
        }
    }
}

/// The price of a polyBLEP at the sample rate was the top of the band: a
/// saw's harmonics came out 1.9 dB low at 11 kHz and 6.5 dB low at 20 kHz.
#[test]
fn a_saw_keeps_its_top() {
    let hz = scaled(220.5);
    let mag = spectrum(&osc(Waveform::Saw, hz));
    let at = |h: f64| mag[bin(h * hz) - 2..bin(h * hz) + 3].iter().fold(0.0f64, |m, v| m.max(*v));
    for (target, within) in [(5_500.0, 0.3), (11_000.0, 0.5), (20_000.0, 1.0)] {
        let h = (scaled(target) / hz).round();
        // An ideal saw's harmonic h is 1/h of its first.
        let off = db(at(h) * h / at(1.0));
        assert!(off.abs() < within, "the harmonic at {:.0} Hz is {off:+.2} dB against the ideal saw", h * hz);
    }
}

/// A sine has nothing to fold and is made as it always was: the FM
/// operators, the kick and every sub are the samples they were.
/// A saw or a square with a top to its band is as loud as the one it
/// replaces and peaks higher: the way down from four times the rate rings
/// past each edge, as any steep lowpass does, and this one's phase is not
/// linear, which puts the ringing all on one side. About 3 dB over the old
/// peak on a saw or a square (not the 1.5 dB first written down), 4.4 dB on a
/// square at 7 kHz. It is headroom, not loudness: whatever comes after a raw
/// oscillator (a `clip`, a `saturate`, a compressor) is driven that much harder
/// by the edges.
#[test]
fn a_saw_is_as_loud_as_it_was_and_peaks_three_db_higher() {
    for (wave, rms_ideal) in [(Waveform::Saw, (1.0f64 / 3.0).sqrt()), (Waveform::Square, 1.0)] {
        for at in [110.0, 440.0, 1760.0] {
            let x = osc(wave, scaled(at));
            let rms = (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
            let peak = x.iter().fold(0.0f64, |m, v| m.max(v.abs() as f64));
            let (level, over) = (db(rms / rms_ideal), db(peak));
            assert!(level.abs() < 0.3, "{wave:?} at {at} Hz: {level:+.2} dB against the ideal wave");
            assert!(over > 2.0 && over < 3.6, "{wave:?} at {at} Hz peaks at {over:+.2} dB");
        }
    }
    let x = osc(Waveform::Square, scaled(7040.0));
    let over = db(x.iter().fold(0.0f64, |m, v| m.max(v.abs() as f64)));
    assert!(over < 4.8, "a square at 7 kHz peaks at {over:+.2} dB");
}

#[test]
fn a_sine_is_made_at_the_sample_rate_itself() {
    let mut o = Oscillator::new(Waveform::Sine, SAMPLE_RATE);
    o.set_drift_enabled(false);
    o.set_frequency(441.0);
    for i in 0..1000 {
        let want = tatum_core::math::sin(o.phase() * tatum_core::math::TWO_PI);
        assert_eq!(o.next_sample(), want, "sample {i}");
    }
}

/// The drift is a slow walk, not a jitter: the pitch used to be drawn again
/// every 11.6 ms and held, a move of up to 1.4 cents at once, which on a
/// sine stood as noise 38 dB under the note from 8 to 60 Hz either side.
#[test]
fn the_drift_walks_slowly_and_as_far_as_it_did() {
    let mut o = Oscillator::new(Waveform::Sine, SAMPLE_RATE);
    o.set_frequency(scaled(880.0) as f32);
    let x: Vec<f32> = (0..N).map(|_| o.next_sample()).collect();
    let mag = spectrum(&x);
    let k0 = bin(scaled(880.0));
    let fund = mag[k0 - 8..k0 + 9].iter().fold(0.0f64, |m, v| m.max(*v));
    let near = |lo: f64, hi: f64| mag[bin(lo)..bin(hi)].iter().fold(0.0f64, |m, v| m.max(*v));
    let f0 = scaled(880.0);
    let skirt = db(near(f0 + 8.0, f0 + 60.0).max(near(f0 - 60.0, f0 - 8.0)) / fund);
    assert!(skirt < -80.0, "the drift leaves {skirt:.1} dBc 8 to 60 Hz from the note");

    // A minute of it, read off the phase increment in cents from the note.
    let mut o = Oscillator::new(Waveform::Sine, SAMPLE_RATE);
    o.set_frequency(440.0);
    let base = 440.0 / FS;
    let (mut last, mut step, mut far, mut sum) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let n = (FS * 60.0) as usize;
    for _ in 0..n {
        o.next_sample();
        let cents = 1200.0 * (o.phase_inc() as f64 / base).log2();
        step = step.max((cents - last).abs());
        far = far.max(cents.abs());
        sum += cents * cents;
        last = cents;
    }
    let rms = (sum / n as f64).sqrt();
    assert!(step < 0.02, "the pitch moves {step:.3} cents at once");
    // What the old drift measured: 2.1 cents at its furthest, 0.7 rms.
    assert!(far > 1.0 && far < 2.2, "the drift reaches {far:.2} cents");
    assert!(rms > 0.5 && rms < 1.0, "the drift is {rms:.2} cents rms");
}

// ── The ladder ──

use tatum_core::primitives::filter::LadderFilter;

/// What comes out of `f` for an impulse of `height`, `n` samples of it.
fn impulse(mut f: impl FnMut(f32) -> f32, height: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| f(if i == 0 { height } else { 0.0 })).collect()
}

/// The response at `hz` of the filter whose impulse response is `ir`, in dB.
fn response(ir: &[f32], hz: f64) -> f64 {
    let w = std::f64::consts::TAU * hz / FS;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in ir.iter().enumerate() {
        re += v as f64 * (w * i as f64).cos();
        im -= v as f64 * (w * i as f64).sin();
    }
    db((re * re + im * im).sqrt())
}

/// The frequency of the strongest line of `x`, in Hz, between `lo` and `hi`:
/// the top of a parabola through the three bins round it.
fn pitch(x: &[f32], lo: f64, hi: f64) -> (f64, f64) {
    let mag = spectrum(x);
    let k = (bin(lo)..bin(hi)).max_by(|a, b| mag[*a].total_cmp(&mag[*b])).unwrap();
    let (a, b, c) = (mag[k - 1].ln(), mag[k].ln(), mag[k + 1].ln());
    let shift = 0.5 * (a - c) / (a - 2.0 * b + c);
    ((k as f64 + shift) * FS / N as f64, mag[k])
}

fn cents(ratio: f64) -> f64 {
    1200.0 * ratio.log2()
}

/// The ladder resonated at about 1.87 times the cutoff written (1045 cents
/// sharp at 100 Hz, 1450 at 8 kHz) and never sang, though the reference said
/// it does near resonance 1. At the top of its resonance it now holds a note
/// by itself, at the cutoff, as a clean sine.
#[test]
fn the_ladder_sings_at_its_cutoff() {
    for cutoff in [55.0, 110.0, 440.0, 1000.0, 4000.0, 8000.0] {
        if cutoff > 0.4 * FS {
            continue;
        }
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(cutoff as f32, 1.0);
        // Struck once, then left alone for three seconds.
        let x = impulse(|v| f.process(v), 0.01, (FS * 3.0) as usize + N);
        let tail = &x[x.len() - N..];
        let (hz, level) = pitch(tail, cutoff * 0.5, (cutoff * 2.0).min(0.49 * FS));
        assert!(level > 0.03, "cutoff {cutoff}: three seconds on it has died away to {:.1} dBFS", db(level));
        assert!(level < 1.0, "cutoff {cutoff}: it sings at {:.1} dBFS", db(level));
        let off = cents(hz / cutoff);
        assert!(off.abs() < 3.0, "cutoff {cutoff}: it sings {off:+.1} cents from it, at {hz:.1} Hz");
        // A sine: whatever else is in it is 40 dB under the note.
        let mag = spectrum(tail);
        let other = (2..)
            .map(|h| h as f64 * hz)
            .take_while(|h| *h < 0.45 * FS)
            .map(|h| mag[bin(h) - 2..bin(h) + 3].iter().fold(0.0f64, |m, v| m.max(*v)))
            .fold(0.0f64, f64::max);
        assert!(db(other / level) < -40.0, "cutoff {cutoff}: its harmonics are {:.1} dBc", db(other / level));
    }
}

/// With no resonance its four poles are at the cutoff: 12 dB down there.
/// And with resonance under the top it rings where an analog ladder does, a
/// little under the cutoff ((k/4)^(1/4) of it: 21 cents at 0.9).
#[test]
fn the_ladder_is_where_its_cutoff_says() {
    // Up to a twentieth of the sample rate. Higher, the stages being stepped
    // and not solved shows with no resonance: the 12 dB point falls under
    // the cutoff (115 cents at 4 kHz, 216 at 8 kHz, at 44.1 kHz), while the
    // resonance stays on it.
    for cutoff in [110.0f64, 440.0, 1000.0, 2000.0].map(scaled) {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(cutoff as f32, 0.0);
        let ir = impulse(|v| f.process(v), 1e-3, N);
        // Against the passband, read low in it (over the 5 Hz DC blocker),
        // with what four poles at the cutoff have already taken there.
        let low = (cutoff / 20.0).max(scaled(40.0));
        let passband = response(&ir, low) + 40.0 * (1.0 + (low / cutoff) * (low / cutoff)).log10();
        let down = response(&ir, cutoff) - passband;
        assert!((down + 12.04).abs() < 1.0, "cutoff {cutoff}: {down:.2} dB at the cutoff, not -12");

        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(cutoff as f32, 0.9);
        let ir = impulse(|v| f.process(v), 1e-3, N);
        // The top of the response, to a cent.
        let (mut best, mut at) = (f64::MIN, 0.0);
        let mut c = -200.0;
        while c <= 200.0 {
            let hz = cutoff * 2f64.powf(c / 1200.0);
            let v = response(&ir, hz);
            if v > best {
                (best, at) = (v, c);
            }
            c += 1.0;
        }
        assert!((-30.0..=0.0).contains(&at), "cutoff {cutoff}: at resonance 0.9 the peak is {at:+.0} cents from it");
    }
}

/// At the top of its range the ladder is open. Its cutoff is where its four
/// poles are, 12 dB down, and stopped at 0.49 of the sample rate that left
/// the filter 3 dB down at 6.6 kHz and 12 dB down at 15 kHz with the knob at
/// its end. From 10 kHz up the poles now go further than written, to past
/// the sample rate at 20 kHz (the ladder runs at four times it): 1 dB down
/// at 6.6 kHz and 4.7 dB at 15 kHz. Not flat: the stages are stepped, and
/// lose a little of the top wherever the poles are.
#[test]
fn the_ladder_opens_at_the_top_of_its_range() {
    let mut f = LadderFilter::new(SAMPLE_RATE);
    f.set_params(20000.0, 0.0);
    let ir = impulse(|v| f.process(v), 1e-3, N);
    let low = response(&ir, scaled(200.0));
    for (hz, most) in [(3000.0, 0.4), (6600.0, 1.3), (10000.0, 2.8), (15000.0, 5.5), (20000.0, 8.5)] {
        let down = low - response(&ir, scaled(hz));
        assert!(down < most, "wide open, {:.0} Hz is {down:.2} dB down", scaled(hz));
    }
    // Under 10 kHz nothing moved: at 8 kHz it is the filter it was, 12 dB
    // down a little under the cutoff as before (216 cents at 44.1 kHz).
    if FS >= 44100.0 {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(8000.0, 0.0);
        let ir = impulse(|v| f.process(v), 1e-3, N);
        let down = response(&ir, 400.0) - response(&ir, 8000.0);
        assert!((12.0..20.0).contains(&down), "cutoff 8 kHz: {down:.2} dB down at 8 kHz");
    }
    // And it gets there without a jump: each third of an octave of the knob
    // from 5 kHz up lets more through at 0.3 of the rate, and never a step
    // of more than 5 dB.
    let at = 0.3 * FS;
    let mut last: Option<f64> = None;
    let mut cutoff = 5000.0f64;
    while cutoff <= 20000.0 {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(cutoff as f32, 0.0);
        let ir = impulse(|v| f.process(v), 1e-3, N);
        let here = response(&ir, at) - response(&ir, scaled(200.0));
        if let Some(l) = last {
            assert!(here >= l - 0.01 && here - l < 5.0, "cutoff {cutoff:.0}: {here:.2} dB at {at:.0} Hz after {l:.2}");
        }
        last = Some(here);
        cutoff *= 1.1;
    }
}

/// What a quiet sine at `hz` comes out of the ladder at, in dB, once settled.
fn ladder_passes(cutoff: f64, resonance: f32, hz: f64) -> f64 {
    let mut f = LadderFilter::new(SAMPLE_RATE);
    f.set_params(cutoff as f32, resonance);
    let n = FS as usize;
    let w = std::f64::consts::TAU * hz / FS;
    let (mut re, mut im, mut all) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..n {
        let y = f.process((0.01 * (w * i as f64).sin()) as f32) as f64;
        if i >= n / 2 {
            let h = 1.0 - (std::f64::consts::TAU * (i - n / 2) as f64 / (n / 2) as f64).cos();
            re += y * h * (w * i as f64).cos();
            im += y * h * (w * i as f64).sin();
            all += h;
        }
    }
    db(2.0 * (re * re + im * im).sqrt() / all / 0.01)
}

/// The same for the ladder with its four poles on `cutoff` and the feedback
/// that belongs there, worked out from its loop: four stages
/// `g / (1 - (1 - g) z^-1)` at four times the rate, fed back one step late.
/// It is the filter the ladder was at every cutoff before its top was
/// opened, and is at every cutoff up to 10 kHz.
fn poles_on_the_cutoff_pass(cutoff: f64, resonance: f64, hz: f64) -> f64 {
    let cutoff = cutoff.min(0.49 * FS);
    let w = std::f64::consts::TAU * cutoff / (4.0 * FS);
    let t = (std::f64::consts::PI - w) / 4.0;
    let half = (w / 2.0).sin();
    let g = 2.0 * (t + w / 2.0).cos() * half / (w + t).sin();
    let lost = 1.0 + 4.0 * (1.0 - g) * half * half / (g * g);
    let feedback = resonance * 1.06 * lost * lost;
    // One stage at `hz`: g / (1 - r (cos a - i sin a)).
    let a = std::f64::consts::TAU * hz / (4.0 * FS);
    let (dr, di) = (1.0 - (1.0 - g) * a.cos(), (1.0 - g) * a.sin());
    let (sr, si) = (g * dr / (dr * dr + di * di), -g * di / (dr * dr + di * di));
    let (s2r, s2i) = (sr * sr - si * si, 2.0 * sr * si);
    let (s4r, s4i) = (s2r * s2r - s2i * s2i, 2.0 * s2r * s2i);
    // 1 + feedback z^-1 G^4
    let (lr, li) = (1.0 + feedback * (s4r * a.cos() + s4i * a.sin()), feedback * (s4i * a.cos() - s4r * a.sin()));
    db((1.0 + resonance * 1.06) * ((s4r * s4r + s4i * s4i) / (lr * lr + li * li)).sqrt())
}

/// With resonance the top of the range is what it was with the poles on the
/// cutoff, and never less. Opening it by moving the poles out at every
/// resonance took the passband down with them: at resonance 0.5 and the
/// cutoff at 20 kHz, 200 Hz came out at -13.8 dB where it had been -10.0,
/// and 15 kHz at -12.5 where it had been -0.5, so the last octave of the
/// knob was a fader. Now the poles move out only under resonance 0.25, less
/// the more there is, with the feedback of the cutoff as written.
#[test]
fn the_ladders_top_is_no_less_open_with_resonance() {
    let heard = [200.0, 3000.0, 6600.0, 10000.0, 15000.0].map(scaled);
    for cutoff in [14000.0, 20000.0] {
        for resonance in [0.0f32, 0.05, 0.1, 0.15, 0.2, 0.25, 0.5, 0.75, 0.95] {
            for hz in heard {
                let (now, on_it) =
                    (ladder_passes(cutoff, resonance, hz), poles_on_the_cutoff_pass(cutoff, resonance as f64, hz));
                // Past 0.94 it sings by itself and the `tanh`s take a little
                // off everything else.
                let slack = if resonance > 0.9 { 0.5 } else { 0.25 };
                assert!(
                    now > on_it - slack,
                    "cutoff {cutoff}, resonance {resonance}: {hz:.0} Hz passes at {now:.2} dB, {on_it:.2} with the poles on the cutoff"
                );
                if resonance >= 0.25 {
                    assert!(
                        now < on_it + slack,
                        "cutoff {cutoff}, resonance {resonance}: {hz:.0} Hz passes at {now:.2} dB, not the {on_it:.2} of poles on the cutoff"
                    );
                }
            }
        }
    }
    // With none it is more open than that at the end of the knob, by decibels.
    for (hz, by) in [(heard[2], 1.0), (heard[3], 2.0), (heard[4], 3.0)] {
        let (now, on_it) = (ladder_passes(20000.0, 0.0, hz), poles_on_the_cutoff_pass(20000.0, 0.0, hz));
        assert!(now > on_it + by, "cutoff 20 kHz, no resonance: {hz:.0} Hz passes at {now:.2} dB against {on_it:.2}");
    }
    // The last octave of the knob is not a fader: at any resonance what it
    // takes off the bottom of the band from 10 kHz to 20 kHz is the 2 dB the
    // growing feedback always took, and each step of the way is small.
    for resonance in [0.0f32, 0.1, 0.25, 0.5, 0.75, 0.95] {
        let at_knee = ladder_passes(10000.0, resonance, heard[0]);
        let mut last = at_knee;
        let mut cutoff = 10000.0f64;
        while cutoff < 20000.0 {
            cutoff = (cutoff * 1.1).min(20000.0);
            let here = ladder_passes(cutoff, resonance, heard[0]);
            assert!(
                (here - last).abs() < 0.6,
                "resonance {resonance}: 200 Hz goes {last:.2} to {here:.2} dB at cutoff {cutoff:.0}"
            );
            last = here;
        }
        assert!(
            last > at_knee - 2.6,
            "resonance {resonance}: 200 Hz is {at_knee:.2} dB at 10 kHz and {last:.2} at 20 kHz"
        );
    }
}

/// With its cutoff thrown anywhere in its range on every sample, the top
/// included, at full resonance and with noise at full scale coming in, the
/// ladder stays where the `tanh`s hold it.
#[test]
fn the_ladder_holds_with_its_cutoff_thrown_about() {
    let mut rng = 7u32;
    let mut draw = || {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (rng >> 8) as f32 / (1 << 24) as f32
    };
    // At every resonance: under 0.25 the poles are placed by the resonance
    // as well as the cutoff. `None` throws the resonance about too.
    for resonance in [Some(0.0f32), Some(0.1), Some(0.24), Some(0.25), Some(0.5), Some(0.95), Some(1.0), None] {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(1000.0, resonance.unwrap_or(1.0));
        let mut top = 0.0f32;
        for i in 0..(FS as usize * 2) {
            // Half the time over the whole range, half in its top octave.
            let cutoff = if i % 2 == 0 { 20.0 * 1000f32.powf(draw()) } else { 10000.0 + 10000.0 * draw() };
            match resonance {
                Some(_) => f.set_cutoff(cutoff),
                None => f.set_params(cutoff, draw()),
            }
            let y = f.process(2.0 * draw() - 1.0);
            assert!(y.is_finite(), "resonance {resonance:?}, sample {i}: {y}");
            top = top.max(y.abs());
        }
        assert!(top < 3.0, "resonance {resonance:?}: it reaches {top}");
    }
}

/// Its four times the rate is real: what a loud sine makes in it past half
/// the sample rate does not come back down. It used to (-42 dBc from a sine
/// at 5 kHz and half scale, -20 dBc at twice full scale).
#[test]
fn the_ladder_does_not_fold_what_it_distorts() {
    let hz = scaled(5003.0);
    for (level, limit) in [(0.5, -90.0), (2.0, -80.0)] {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params((0.4 * FS) as f32, 0.0);
        let w = std::f64::consts::TAU * hz / FS;
        let x: Vec<f32> = (0..N + 8192).map(|i| f.process((level * (w * i as f64).sin()) as f32)).skip(8192).collect();
        let found = stray(&spectrum(&x), hz, 0.45 * FS);
        assert!(found < limit, "a {hz:.0} Hz sine at {level}: {found:.1} dBc that is no harmonic of it");
    }
}

// ── The shapers ──

use tatum_core::effects::clipper::Clipper;
use tatum_core::effects::saturator::Saturator;

fn sine(hz: f64, amp: f64, n: usize) -> Vec<f32> {
    let w = std::f64::consts::TAU * hz / FS;
    (0..n).map(|i| (amp * (w * i as f64).sin()) as f32).collect()
}

/// What a `tanh` or a clip makes past half the sample rate used to fold
/// back: from a 5 kHz sine at 0.9, -23 dBc through `saturate(3)` and
/// -23 dBc through `clip(4)`. Both run at four times the rate now.
#[test]
fn the_shapers_do_not_fold_what_they_make() {
    let hz = scaled(5003.0);
    let x = sine(hz, 0.9, N + 8192);
    for (drive, limit) in [(1.0, -90.0), (3.0, -70.0), (10.0, -50.0)] {
        let mut s = Saturator::new(drive);
        let y: Vec<f32> = x.iter().map(|v| s.process(*v)).skip(8192).collect();
        let found = stray(&spectrum(&y), hz, 0.45 * FS);
        assert!(found < limit, "saturate({drive}): {found:.1} dBc that is no harmonic of the sine");
    }
    for (drive, limit) in [(2.0, -70.0), (4.0, -62.0), (10.0, -58.0)] {
        let mut c = Clipper::new(drive, 1.0);
        let y: Vec<f32> = x.iter().map(|v| c.process(*v)).skip(8192).collect();
        let found = stray(&spectrum(&y), hz, 0.45 * FS);
        assert!(found < limit, "clip({drive}): {found:.1} dBc that is no harmonic of the sine");
    }
}

/// A clip that cuts nothing changes nothing: it used to take 0.6 dB off
/// 5 kHz, 2.4 dB off 10 kHz and 6.4 dB off 15 kHz of whatever passed under
/// its ceiling.
#[test]
fn a_clip_that_cuts_nothing_keeps_the_top() {
    for at in [1000.0, 5000.0, 10000.0, 15000.0] {
        let hz = scaled(at);
        let mut c = Clipper::new(1.0, 1.0);
        let y: Vec<f32> = sine(hz, 0.5, N + 8192).iter().map(|v| c.process(*v)).skip(8192).collect();
        let power = y.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / y.len() as f64;
        let off = db((2.0 * power).sqrt() / 0.5);
        assert!(off.abs() < 0.03, "a {hz:.0} Hz sine under the ceiling comes out {off:+.3} dB");
    }
}

/// Blended half and half with the sound that went in, a shaper that is a
/// few samples late would comb: a notch at 6.5 kHz. The dry side of the
/// blend is made as late as the wet, at every frequency.
#[test]
fn a_shaper_blended_with_the_dry_sound_does_not_comb() {
    use tatum_core::song_engine::SongEngine;
    // Noise through `clip(1)` at a ceiling it never reaches, at wet 0.5,
    // against the same with the clip switched off: the same level in every
    // third of an octave up to 16 kHz.
    let song = |wet: &str| {
        format!(
            "tempo 120\ninstrument n {{\n  noise as src\n  src > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out\n}}\n\
             pattern p {{ C3 ..*15 }}\ntrack t {{ play p using n level 0.05 out > clip(1.0, wet={wet}) > saturate(0.1, wet={wet}) > master }}\n"
        )
    };
    let render = |wet: &str| {
        let mut e = SongEngine::from_source(&song(wet)).unwrap_or_else(|e| panic!("{e}"));
        e.set_output_gain(1.0);
        e.render(2).0
    };
    let off = render("0.0");
    let b = spectrum(&off[4096..]);
    // Every wet, the first step of a knob and what an `auto` passes on its
    // way up from nothing among them: under 2% the dry side used to be a
    // weighted mix of the sound and its late copy, 39 dB down at 6.4 kHz at
    // wet 0.01.
    for wet in ["0.004", "0.0079", "0.01", "0.015", "0.02", "0.1", "0.5", "0.9"] {
        let a = spectrum(&render(wet)[4096..]);
        let mut hz = scaled(200.0);
        while hz < scaled(16000.0) {
            let (lo, hi) = (bin(hz), bin(hz * 1.26));
            let power = |m: &[f64]| m[lo..hi].iter().map(|v| v * v).sum::<f64>();
            let diff = 10.0 * (power(&a) / power(&b)).log10();
            // `saturate(0.1)` is all but a wire; no share of it changes a level.
            assert!(diff.abs() < 0.5, "{hz:.0} Hz: {diff:+.2} dB at wet {wet} against the dry sound");
            hz *= 1.26;
        }
    }
}

/// A shaper's wet coming up from nothing and going back to it: the sound
/// passes from the wire to the late copy and back without a skip, and once
/// the wet is back at nothing the node is the wire again, to the bit.
#[test]
fn a_shaper_leaves_and_enters_bypass_without_a_skip() {
    use tatum_core::song_engine::SongEngine;
    for node in ["saturate(0.1, wet=0.0)", "clip(1.0, wet=0.0)"] {
        // A sine at an eighth of the rate, where a skip of 3.4 samples is a
        // jump as tall as the sine itself.
        let hz = FS / 8.0;
        let src = format!(
            "tempo 120\ninstrument n {{\n  fixosc sine({hz}) as src\n  src > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out\n}}\n\
             pattern p {{ C3 ..*63 }}\ntrack t {{ play p using n level 0.05 out > {node} > master }}\n"
        );
        let play = |wets: &[f32]| {
            let mut e = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
            e.set_output_gain(1.0);
            e.start();
            let mut x = e.render_steps(2).0;
            for &w in wets {
                assert!(e.set_node_wet(0, 0, w));
                x.extend(e.render_steps(2).0);
            }
            x
        };
        let wire = play(&[0.0, 0.0, 0.0, 0.0]);
        let moved = play(&[0.01, 0.3, 0.0, 0.0]);
        assert_eq!(wire.len(), moved.len());
        let step = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        let peak = wire.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        // Nothing moves faster with the wet moving than the sine does alone.
        let (own, with) = (step(&wire[wire.len() / 5..]), step(&moved[moved.len() / 5..]));
        assert!(with < own * 1.02 + 1e-6, "{node}: a step of {with} with the wet moving, {own} without (peak {peak})");
        // The last two steps are back at wet 0: by the end, the wire again.
        let tail = wire.len() * 9 / 10;
        assert!(moved[tail..] == wire[tail..], "{node}: back at wet 0 it is not the sound that went in");
        // While the wet is up the sound is late, the same sine: the level holds.
        let mid = wire.len() * 2 / 5..wire.len() * 3 / 5;
        let rms = |x: &[f32]| (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
        let diff = db(rms(&moved[mid.clone()]) / rms(&wire[mid]));
        assert!(diff.abs() < 0.2, "{node}: {diff:+.2} dB with the wet up");
    }
}

/// A wet that only touches nothing, a knob jittering between its two lowest
/// values or an `auto` grazing zero, does not send the dry side across and
/// back each time. Every crossing blends the sound with its late copy for
/// 5 ms, a notch in the top while it lasts: with the wet turned on and off
/// every 5 ms a sine at 6.4 kHz was 3.1 dB down on average and dipped to
/// -12 dB. The dry side now starts back only after the wet has rested at
/// nothing for a quarter of a second.
#[test]
fn a_wet_jittering_at_nothing_does_not_notch_the_top() {
    use tatum_core::song_engine::SongEngine;
    for node in ["saturate(0.1, wet=0.0)", "clip(1.0, wet=0.0)"] {
        let hz = scaled(6400.0);
        let src = format!(
            "tempo 120\ninstrument n {{\n  fixosc sine({hz}) as src\n  src > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out\n}}\n\
             pattern p {{ C3 ..*63 }}\ntrack t {{ play p using n level 0.05 out > {node} > master }}\n"
        );
        let every = (0.005 * FS) as usize;
        let play = |jitter: bool| {
            let mut e = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
            e.set_output_gain(1.0);
            e.start();
            let (mut l, mut r) = (vec![0.0f32; every], vec![0.0f32; every]);
            let mut x = Vec::new();
            for turn in 0..300 {
                if jitter && turn >= 40 {
                    assert!(e.set_node_wet(0, 0, if turn % 2 == 0 { 0.01 } else { 0.0 }));
                }
                // The engine takes a block of 128 at most.
                for (l, r) in l.chunks_mut(100).zip(r.chunks_mut(100)) {
                    e.process_block_stereo(l, r);
                }
                x.extend_from_slice(&l);
            }
            x
        };
        let (wire, moved) = (play(false), play(true));
        let rms = |x: &[f32]| (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
        // From a tenth of a second after the jitter starts to the end.
        let from = 60 * every;
        let whole = db(rms(&moved[from..]) / rms(&wire[from..]));
        assert!(whole.abs() < 0.3, "{node}: {whole:+.2} dB with the wet jittering at nothing");
        let window = (FS / 700.0) as usize;
        let lowest = moved[from..]
            .chunks_exact(window)
            .zip(wire[from..].chunks_exact(window))
            .map(|(m, w)| db(rms(m) / rms(w)))
            .fold(f64::MAX, f64::min);
        assert!(lowest > -1.0, "{node}: it dips to {lowest:+.1} dB with the wet jittering at nothing");
    }
}

// ── The top of the svf's resonance ──

use tatum_core::primitives::filter::{SvfFilter, SVF_RESONANCE_TOP};

/// The svf is the filter it always was, to the bit: the same steps written
/// out here. Its range went up to 1.2 for a while and came back.
#[test]
fn the_svf_is_unchanged_up_to_resonance_one() {
    use tatum_core::math;
    for (cutoff, res) in [(200.0f32, 0.0f32), (900.0, 0.93), (1000.0, 0.3), (4000.0, 1.0), (12000.0, 0.5)] {
        let mut f = SvfFilter::new(SAMPLE_RATE);
        f.set_params(cutoff, res);
        let w = math::PI * cutoff.clamp(20.0, SAMPLE_RATE * 0.49) / SAMPLE_RATE;
        let half = math::sin(w * 0.5);
        let g = math::sin(w) / (1.0 - 2.0 * half * half);
        let k = 1.0 / (0.5 + res * 19.5);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let (a2, a3) = (g * a1, g * (g * a1));
        let (mut ic1, mut ic2) = (0.0f32, 0.0f32);
        let mut seed = 12345u32;
        for i in 0..20000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let x = (seed >> 8) as f32 / 8388608.0 - 1.0;
            let v3 = x - ic2;
            let v1 = a1 * ic1 + a2 * v3;
            let v2 = ic2 + a2 * ic1 + a3 * v3;
            ic1 = math::flush(2.0 * v1 - ic1);
            ic2 = math::flush(2.0 * v2 - ic2);
            let out = f.process(x);
            assert!(
                out.low == v2 && out.band == v1 && out.high == x - k * v1 - v2 && f.band(out) == v1 * k,
                "svf({cutoff}, {res}) differs at sample {i}"
            );
        }
    }
}

/// At the top of its resonance the svf rings and then is silent: with the
/// input gone nothing stands. Its top was 1.2 for a while, where it held a
/// note at the cutoff for as long as the voice lived, long after the sound
/// that started it; and a resonance over the top is held at the top.
#[test]
fn the_svf_dies_away_at_the_top_of_its_resonance() {
    let (ring, wait, window) = ((FS * 0.02) as usize, (FS * 2.0) as usize, (FS * 0.1) as usize);
    let top = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    // In Hz as written: how long a ring lasts goes by its pitch, at any rate.
    for hz in [110.0f64, 1000.0, 5000.0] {
        for res in [SVF_RESONANCE_TOP, 1.1, 1.2, 5.0] {
            let mut f = SvfFilter::new(SAMPLE_RATE);
            f.set_params(hz as f32, res);
            // A burst of noise, as loud as a voice gets, then nothing.
            let mut seed = 12345u32;
            let mut out = Vec::with_capacity(ring + wait + window);
            for i in 0..ring + wait + window {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let x = if i < ring { (seed >> 8) as f32 / 8388608.0 - 1.0 } else { 0.0 };
                let o = f.process(x);
                out.push(o.low.abs().max(o.high.abs()).max(f.band(o).abs()));
            }
            let (rang, left) = (top(&out[..2 * ring]), top(&out[ring + wait..]));
            assert!(rang > 0.1, "svf({hz:.0}, {res}) does not ring at all: {rang}");
            assert!(
                db((left / rang) as f64) < -120.0,
                "svf({hz:.0}, {res}): two seconds after its input stopped it is at {:.1} dB of its ring",
                db((left / rang) as f64)
            );
        }
    }
    // Over the top is the top, to the sample.
    let run = |res: f32| {
        let mut f = SvfFilter::new(SAMPLE_RATE);
        f.set_params(1000.0, res);
        impulse(|v| f.process(v).low, 1.0, N)
    };
    assert!(run(1.2) == run(SVF_RESONANCE_TOP), "a resonance over the top is not held at the top");
}

/// `svf(..., 1.1)` written in a song is out of range, as it is on the other
/// filters, and the top itself is taken.
#[test]
fn an_svf_resonance_over_one_is_out_of_range_in_a_song() {
    let song = |res: &str| {
        format!(
            "tempo 120\ninstrument v {{\n  osc saw as a\n  a > svf(900hz, {res}) as f\n  f > adsr(0.01, 0.1, 0.8, 0.1) as amp\n  amp > out\n}}\n\
             pattern p {{ C3 ..*15 }}\ntrack t {{ play p using v }}\n"
        )
    };
    assert!(tatum_core::song_engine::SongEngine::from_source(&song("1.0")).is_ok());
    for res in ["1.05", "1.2"] {
        let e = match tatum_core::song_engine::SongEngine::from_source(&song(res)) {
            Ok(_) => panic!("svf(900hz, {res}) compiled"),
            Err(e) => format!("{e}"),
        };
        assert!(e.contains("out of range (0..1)"), "svf(900hz, {res}): {e}");
    }
}

// ── The width of a band ──

use tatum_core::primitives::filter::{BiquadFilter, FilterType};

/// The width of a bandpass between its two points 3 dB under its peak, in
/// Hz, read off its impulse response.
fn band_width(f: &mut BiquadFilter, centre: f64) -> f64 {
    let ir = impulse(|v| f.process(v), 1.0, N);
    let peak = response(&ir, centre);
    let edge = |mut lo: f64, mut hi: f64| {
        // `lo` is on the peak's side of the edge.
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            if response(&ir, mid) > peak - 3.0103 {
                lo = mid
            } else {
                hi = mid
            }
        }
        lo
    };
    edge(centre, (centre * 4.0).min(0.4999 * FS)) - edge(centre, centre / 4.0)
}

/// A `bandpass(...)` written in a song is as wide as its Q says, wherever it
/// sits and whatever the rate. It came out 5% narrow at 4 kHz, 20% at 8 kHz
/// and 42% at 12 kHz at 44.1 kHz, and a band at 8.2 kHz 61% narrow at 22050.
#[test]
fn a_bandpass_written_in_a_song_is_as_wide_as_its_q() {
    let q = 0.5 + 0.3 * 19.5;
    for centre in [500.0, 2000.0, 4000.0, 8000.0, 12000.0] {
        if centre > 0.4 * FS {
            continue;
        }
        let mut f = BiquadFilter::new(SAMPLE_RATE);
        f.set_params(FilterType::BandPass, centre as f32, 0.3);
        f.match_analog_band();
        let off = 100.0 * (band_width(&mut f, centre) * q / centre - 1.0);
        assert!(off.abs() < 2.0, "a bandpass at {centre} Hz, Q {q}, is {off:+.1}% wide of it");
    }
}

/// A band inside one of the engine's own voices (a drum's, a formant's) was
/// tuned by ear as it sounds at 44.1 kHz, and is that wide at any rate: it
/// used to be narrower the slower the engine.
#[test]
fn a_band_of_a_built_in_voice_is_as_wide_as_at_44100() {
    for (centre, res) in [(2200.0, 0.35), (5500.0, 0.3), (8200.0, 0.45), (9000.0, 0.25)] {
        if centre > 0.4 * FS {
            continue;
        }
        let q: f64 = 0.5 + res * 19.5;
        // What the plain design makes of it at 44.1 kHz: its edges are where
        // the map `tan (pi f / fs)` puts those of the analog band.
        let (h, t) = (0.5 / q, (std::f64::consts::PI * centre / 44100.0).tan());
        let m = (1.0 + h * h).sqrt();
        let at_44k = 44100.0 / std::f64::consts::PI * ((t * (m + h)).atan() - (t * (m - h)).atan());
        let mut f = BiquadFilter::new(SAMPLE_RATE);
        f.set_params(FilterType::BandPass, centre as f32, res as f32);
        let off = 100.0 * (band_width(&mut f, centre) / at_44k - 1.0);
        assert!(off.abs() < 1.5, "a band at {centre} Hz is {off:+.1}% off its width at 44.1 kHz");
    }
}
