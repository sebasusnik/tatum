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
