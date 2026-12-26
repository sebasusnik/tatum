//! `svf(..., ring=)`: the ring asked for directly, in milliseconds to fall
//! 60 dB, in place of the resonance. Measured off the filter struck by one
//! sample, at every rate the engine is built for: the cutoffs are in Hz and
//! the times in seconds, and nothing here counts samples.

use tatum_core::dsl::{self, compiler};
use tatum_core::graph::node::{NodeKind, NodeSpec};
use tatum_core::primitives::filter::SvfFilter;
use tatum_core::SAMPLE_RATE;

fn spec_of(args: &str) -> Result<NodeSpec, String> {
    let src = format!(
        "tempo 120\nmodule beats kit {{ hihat_level 1.0 }}\npattern b {{ hat: X - - - - - - - }}\n\
         track d {{ play b using kit out > svf({args}) > master }}\n"
    );
    let ast = dsl::parse(&src).map_err(|e| format!("{e:?}"))?;
    let compiled = compiler::compile(&ast).map_err(|e| format!("{e:?}"))?;
    Ok(compiled.tracks[0].insert_fx[0].spec)
}

fn node(args: &str) -> NodeKind {
    spec_of(args).unwrap_or_else(|e| panic!("svf({args}): {e}")).instantiate()
}

/// What `svf(args)` plays for `seconds` after one sample at full scale.
fn struck(args: &str, seconds: f32) -> Vec<f32> {
    let mut n = node(args);
    (0..(SAMPLE_RATE * seconds) as usize).map(|i| n.process_stereo(if i == 0 { 1.0 } else { 0.0 }, 0.0).0).collect()
}

/// Seconds the ringing in `y` takes to fall 60 dB: the slope between the
/// energy of two windows, a tenth and six tenths of the way into `about`.
fn ring_seconds(y: &[f32], about: f32) -> f32 {
    let window = (SAMPLE_RATE * about * 0.1) as usize;
    let energy = |from: f32| {
        let a = (SAMPLE_RATE * about * from) as usize;
        y[a..a + window].iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>()
    };
    let db = 10.0 * (energy(0.1) / energy(0.6)).log10();
    (60.0 / (db / (about as f64 * 0.5))) as f32
}

#[test]
fn the_ring_is_the_one_asked_for_wherever_the_cutoff_is() {
    // The record's bubbles ring 41, 67 and 145 ms round 460 to 1500 Hz.
    for cutoff in [463.0, 1034.0, 1507.0, 5000.0] {
        for ms in [41.0, 67.0, 145.0, 500.0] {
            for mode in ["bandpass, ", "", "morph=1, "] {
                let args = format!("{cutoff}, 0.3, {mode}ring={ms}ms");
                let got = ring_seconds(&struck(&args, ms * 0.001), ms * 0.001) * 1000.0;
                assert!((got / ms - 1.0).abs() < 0.03, "svf({args}): rings {got:.1} ms");
            }
        }
    }
}

#[test]
fn resonance_one_rings_far_shorter_and_shorter_the_higher_it_is_tuned() {
    // What `ring=` is for: the top of the resonance is Q 20, 44 ms at 1 kHz
    // and twice that an octave down.
    for (cutoff, ms) in [(1000.0, 44.0), (500.0, 88.0)] {
        let got = ring_seconds(&struck(&format!("{cutoff}, 1, bandpass"), ms * 0.001), ms * 0.001) * 1000.0;
        assert!((got / ms - 1.0).abs() < 0.05, "{cutoff} Hz: {got:.1} ms");
    }
}

#[test]
fn with_a_ring_the_resonance_is_not_read() {
    let a = struck("900, 0, bandpass, ring=80ms", 0.1);
    let b = struck("900, 1, bandpass, ring=80ms", 0.1);
    assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
    // And with none written the filter is the one its resonance says.
    let plain = struck("900, 1, bandpass", 0.1);
    let zero = struck("900, 1, bandpass, ring=0", 0.1);
    assert!(plain.iter().zip(&zero).all(|(x, y)| x.to_bits() == y.to_bits()));
    assert!(plain.iter().zip(&a).any(|(x, y)| x != y));
}

#[test]
fn a_ring_shorter_than_the_flattest_filter_plays_as_resonance_zero() {
    let short = struck("100, 0.5, ring=1ms", 0.1);
    let flat = struck("100, 0", 0.1);
    for (i, (x, y)) in short.iter().zip(&flat).enumerate() {
        assert!((x - y).abs() < 1e-6, "sample {i}: {x} against {y}");
    }
}

#[test]
fn how_loud_a_ping_is_goes_by_the_ring_alone() {
    // The bandpass is at unity on its peak, so one sample rings it at
    // `2 ln(1000) / (ring in samples)` whatever the cutoff: what the docs
    // say of the level (a longer ring is a quieter ping).
    for cutoff in [463.0, 1034.0, 1507.0] {
        for ms in [67.0, 145.0] {
            let y = struck(&format!("{cutoff}, 0, bandpass, ring={ms}ms"), 0.02);
            let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let said = 2.0 * 6.907_755 / (ms * 0.001 * SAMPLE_RATE);
            assert!((peak / said - 1.0).abs() < 0.08, "{cutoff} Hz, {ms} ms: peak {peak}, said {said}");
        }
    }
}

#[test]
fn out_of_range_is_refused() {
    for args in ["900, 0.5, ring=501ms", "900, 0.5, ring=-1ms", "900, 0.5, ring=2hz", "900, 0.5, ring=0.6s"] {
        let e = spec_of(args).expect_err(args);
        assert!(e.contains("ring"), "svf({args}): {e}");
    }
    let NodeSpec::Svf { ring, .. } = spec_of("900, 0.5, ring=0.25s").expect("seconds") else { panic!() };
    assert_eq!(ring, 250.0);
}

/// White noise, the same every time.
fn noise(n: usize) -> impl Iterator<Item = f32> {
    let mut s = 0x1234_5678u32;
    (0..n).map(move |_| {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as f32 / u32::MAX as f32 * 2.0 - 1.0
    })
}

#[test]
fn the_longest_ring_stays_finite_and_dies_under_audio_rate_cutoff_modulation() {
    // The cutoff thrown two octaves either way by a square at rates round
    // the filter's own (twice the cutoff is where a resonator is pumped),
    // noise going in for a second, then nothing for three: it never runs
    // away, and once the sound stops it falls.
    let second = SAMPLE_RATE as usize;
    for cutoff in [200.0f32, 1034.0, 4000.0] {
        for ratio in [0.5f32, 1.0, 2.0, 2.03, 3.7] {
            for octaves in [0.5f32, 2.0] {
                let mut f = SvfFilter::new(SAMPLE_RATE);
                f.set_params(cutoff, 0.0);
                f.set_ring(0.5);
                let period = SAMPLE_RATE / (cutoff * ratio);
                let mut peak_in = 0.0f32;
                let mut tail = [0.0f64; 3];
                let input = noise(second).chain(core::iter::repeat_n(0.0, 3 * second));
                for (i, x) in input.enumerate() {
                    let up = (i as f32 / period).fract() < 0.5;
                    f.set_cutoff(cutoff * if up { octaves.exp2() } else { (-octaves).exp2() });
                    let out = f.process(x);
                    let y = f.band(out);
                    assert!(y.is_finite() && out.low.is_finite(), "{cutoff} Hz x{ratio} ±{octaves}: not finite at {i}");
                    if i < second {
                        peak_in = peak_in.max(y.abs()).max(out.low.abs());
                    } else {
                        tail[(i - second) / second] += (out.low as f64).powi(2);
                    }
                }
                let what = format!("{cutoff} Hz x{ratio} ±{octaves} oct");
                assert!(peak_in < 200.0, "{what}: peak {peak_in} while fed");
                assert!(tail[1] < tail[0] * 0.01 && tail[2] <= tail[1], "{what}: tail {tail:?}");
            }
        }
    }
}
