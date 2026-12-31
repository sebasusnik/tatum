//! Filters left alone in silence.
//!
//! A filter's state decays towards zero and, with nothing to stop it, into
//! denormal numbers, where it stays for good: 98 to 100% of the samples of
//! the last of four silent seconds after one impulse, in the biquad, the svf
//! and the ladder. It is not a sound. It is a cost, many times a normal
//! sample on x86 and in wasm, paid on every bus and return that keeps
//! running when the song goes quiet. The states are taken to zero under 1e-20.

use tatum_core::effects::eq::{Band, ParamEq};
use tatum_core::primitives::filter::{BiquadFilter, FilterType, LadderFilter, SvfFilter};
use tatum_core::song_engine::SongEngine;
use tatum_core::SAMPLE_RATE;

/// How many of the samples of the last of four silent seconds after an
/// impulse are denormal, and whether the filter said anything at all.
fn denormals(mut f: impl FnMut(f32) -> f32) -> (usize, bool) {
    let mut rang = f(1.0) != 0.0;
    let n = (SAMPLE_RATE * 4.0) as usize;
    let mut count = 0;
    for i in 0..n {
        let y = f(0.0);
        rang |= i < 64 && y.abs() > 1e-6;
        if i >= n - SAMPLE_RATE as usize && y != 0.0 && y.abs() < f32::MIN_POSITIVE {
            count += 1;
        }
    }
    (count, rang)
}

#[test]
fn no_filter_is_left_on_denormals_after_a_sound() {
    let mut found: Vec<(String, usize, bool)> = Vec::new();
    for (name, kind) in
        [("lowpass", FilterType::LowPass), ("highpass", FilterType::HighPass), ("bandpass", FilterType::BandPass)]
    {
        for res in [0.01, 0.5, 1.0] {
            let mut f = BiquadFilter::new(SAMPLE_RATE);
            f.set_params(kind, 1000.0, res);
            let (n, rang) = denormals(|x| f.process(x));
            found.push((format!("{name} at resonance {res}"), n, rang));
        }
    }
    for res in [0.0, 0.5, 1.0] {
        let mut f = SvfFilter::new(SAMPLE_RATE);
        f.set_params(1000.0, res);
        let (n, rang) = denormals(|x| {
            let o = f.process(x);
            // Any of its three outputs.
            if o.low != 0.0 && o.low.abs() < f32::MIN_POSITIVE {
                o.low
            } else {
                o.band
            }
        });
        found.push((format!("svf at resonance {res}"), n, rang));
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(1000.0, res);
        let (n, rang) = denormals(|x| f.process(x));
        found.push((format!("ladder at resonance {res}"), n, rang));
    }
    for band in [Band::Bell, Band::LowShelf, Band::HighShelf] {
        let mut f = ParamEq::new(band, 1000.0, 6.0, 1.5, SAMPLE_RATE);
        let (n, rang) = denormals(|x| f.process(x));
        found.push((format!("eq band {}", found.len()), n, rang));
    }
    for (name, n, rang) in &found {
        assert!(rang, "{name}: nothing came out of it");
        assert_eq!(*n, 0, "{name}: {n} denormal samples in a second of silence");
    }
}

/// `saturate` and `clip` on a bus of drums cost twenty times more in the gaps
/// between two hits than in the hits, in wasm: the halfbands they run between
/// never let go of what they held, and every sample of the two seconds counted
/// here was denormal. One hit, and then the bus alone.
#[test]
fn a_bus_that_shapes_is_not_left_on_denormals_after_a_hit() {
    for fx in ["saturate(1.4)", "clip(1, ceiling=-3db)", "tape(0.3)"] {
        let src = format!(
            "tempo 120\n\
             instrument hats {{ hat(decay=42ms) as h\n h > out }}\n\
             bus kit\n\
             kit {{ in > {fx} > master }}\n\
             track hats {{ play {{ hat: X - - - -*28 }} out > kit }}\n"
        );
        let mut e = SongEngine::from_source(&src).unwrap_or_else(|err| panic!("{fx}: {err}"));
        let (left, right) = e.render(2);
        assert!(left[..left.len() / 8].iter().any(|v| v.abs() > 1e-3), "{fx}: nothing came out of it");
        for (side, x) in [("left", &left), ("right", &right)] {
            let n = x[x.len() / 2..].iter().filter(|v| **v != 0.0 && v.abs() < f32::MIN_POSITIVE).count();
            assert_eq!(n, 0, "{fx}, {side}: {n} denormal samples in two seconds of silence");
        }
    }
}
