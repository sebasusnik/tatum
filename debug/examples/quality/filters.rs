//! Filters against the analog circuits they stand for.

use crate::dsp::{self, cents, crossing, db, log_grid, partials, response, top, FS, NYQ};
use crate::{play, secs, Report};
use tatum_core::effects::eq::{Band, ParamEq};
use tatum_core::primitives::filter::{BiquadFilter, FilterType, LadderFilter, SvfFilter};
use tatum_core::SAMPLE_RATE;

const IR: usize = 1 << 15;

/// The impulse response of a block, for an impulse of height `amp`, scaled
/// back to a unit impulse.
fn impulse(mut f: impl FnMut(f32) -> f32, amp: f32) -> Vec<f32> {
    (0..IR).map(|i| f(if i == 0 { amp } else { 0.0 }) / amp).collect()
}

/// The two-pole prototypes, at `x` = frequency over cutoff.
fn analog(kind: FilterType, x: f64, q: f64) -> f64 {
    let den = ((1.0 - x * x).powi(2) + (x / q).powi(2)).sqrt();
    match kind {
        FilterType::LowPass => 1.0 / den,
        FilterType::HighPass => x * x / den,
        FilterType::BandPass => (x / q) / den,
    }
}

fn q_of(resonance: f64) -> f64 {
    0.5 + resonance * 19.5
}

/// The furthest the block's response is from the prototype's, in dB, up to
/// 16 kHz (or 80% of Nyquist) and wherever the prototype is above -12 dB:
/// the passband and the corner, not how deep the stopband goes.
fn deviation(ir: &[f32], proto: &dyn Fn(f64) -> f64) -> f64 {
    let mut worst = 0.0f64;
    for hz in log_grid(20.0, 16000f64.min(0.8 * NYQ), 240) {
        let want = proto(hz);
        if db(want) > -12.0 {
            let d = db(response(ir, hz)) - db(want);
            if d.abs() > worst.abs() {
                worst = d;
            }
        }
    }
    worst
}

/// Width of a peak `down` dB under its top, in octaves.
fn width(f: &dyn Fn(f64) -> f64, centre: f64, down: f64) -> f64 {
    let (hz, peak) = top(f, centre / 2.0, (centre * 2.0).min(0.98 * NYQ));
    let target = peak - down;
    let lo = crossing(f, hz / 8.0, hz, target);
    let hi = crossing(f, hz, 0.999 * NYQ, target);
    match (lo, hi) {
        (Some(a), Some(b)) => (b / a).log2(),
        _ => f64::NAN,
    }
}

/// Share of the last second of a four-second silence after an impulse that
/// is denormal numbers: what a decaying state turns into unless it is
/// flushed. They cost many times a normal sample on x86 and in wasm.
fn denormals(mut f: impl FnMut(f32) -> f32) -> f64 {
    f(1.0);
    let n = secs(4.0);
    let mut count = 0usize;
    for i in 0..n {
        let y = f(0.0);
        if i >= n - secs(1.0) && y != 0.0 && y.abs() < f32::MIN_POSITIVE {
            count += 1;
        }
    }
    100.0 * count as f64 / secs(1.0) as f64
}

pub fn run(r: &mut Report) {
    let cutoffs: Vec<f64> =
        [100.0, 1000.0, 4000.0, 8000.0, 12000.0, 16000.0].into_iter().filter(|&c| c < 0.4 * FS).collect();

    // ── The biquads ──
    for (name, kind) in [("lowpass", FilterType::LowPass), ("highpass", FilterType::HighPass)] {
        for &fc in &cutoffs {
            let mut f = BiquadFilter::new(SAMPLE_RATE);
            f.set_params(kind, fc as f32, 0.01);
            let ir = impulse(|x| f.process(x), 1.0);
            let q = q_of(0.01);
            r.within(
                name,
                &format!("{fc:.0} Hz, flat: furthest from the analog curve"),
                deviation(&ir, &|hz| analog(kind, hz / fc, q)),
                "dB",
                1.0,
                3.0,
            );
        }
    }
    {
        let mut f = BiquadFilter::new(SAMPLE_RATE);
        f.set_params(FilterType::LowPass, 1000.0, 1.0);
        let ir = impulse(|x| f.process(x), 1.0);
        let (hz, peak) = top(&|hz| db(response(&ir, hz)), 500.0, 2000.0);
        r.info("lowpass", "resonance 1: height of the peak", peak, "dB", "Q 20 = 26; no self-oscillation");
        r.within("lowpass", "resonance 1: where the peak is, against 1 kHz", cents(hz / 1000.0), "cents", 5.0, 20.0);
        r.info(
            "lowpass",
            "resonance 1 at 1 kHz: ring after an impulse, to -60 dB",
            dsp::t60(&ir.iter().map(|&v| v as f64).collect::<Vec<_>>()).unwrap_or(f64::NAN) * 1000.0,
            "ms",
            "a ping; self-osc is endless",
        );
    }
    // The bandpass: its width at each cutoff against its width at 100 Hz,
    // where the digital filter and the analog one are the same.
    let bp_width = |fc: f64| {
        let mut f = BiquadFilter::new(SAMPLE_RATE);
        f.set_params(FilterType::BandPass, fc as f32, 0.3);
        // As a `bandpass(...)` written in a song is made.
        f.match_analog_band();
        let ir = impulse(|x| f.process(x), 1.0);
        let curve = |hz: f64| db(response(&ir, hz));
        (width(&curve, fc, 3.0), top(&curve, fc / 2.0, (fc * 2.0).min(0.98 * NYQ)).0)
    };
    let (w0, _) = bp_width(100.0);
    for &fc in cutoffs.iter().filter(|&&c| c >= 4000.0) {
        let (w, hz) = bp_width(fc);
        r.within(
            "bandpass",
            &format!("{fc:.0} Hz, Q 6: width against the analog band"),
            (w / w0 - 1.0) * 100.0,
            "%",
            5.0,
            15.0,
        );
        r.within("bandpass", &format!("{fc:.0} Hz, Q 6: where the peak is"), cents(hz / fc), "cents", 5.0, 20.0);
    }

    // ── The parametric bell: the same question ──
    let bell_width = |fc: f64| {
        let mut f = ParamEq::new(Band::Bell, fc as f32, 6.0, 1.5, SAMPLE_RATE);
        let ir = impulse(|x| f.process(x), 1.0);
        let curve = |hz: f64| db(response(&ir, hz));
        width(&curve, fc, 3.0)
    };
    let w0 = bell_width(200.0);
    for &fc in cutoffs.iter().filter(|&&c| c >= 4000.0) {
        r.within(
            "bell",
            &format!("{fc:.0} Hz, +6 dB, q 1.5: width against the analog bell"),
            (bell_width(fc) / w0 - 1.0) * 100.0,
            "%",
            5.0,
            15.0,
        );
    }
    {
        let fc = 10000f64.min(0.3 * FS);
        let mut f = ParamEq::new(Band::HighShelf, fc as f32, 6.0, 0.707, SAMPLE_RATE);
        let ir = impulse(|x| f.process(x), 1.0);
        r.within(
            "highshelf",
            &format!("{fc:.0} Hz, +6 dB: gain at the corner, against half the lift"),
            db(response(&ir, fc)) - 3.0,
            "dB",
            0.3,
            1.0,
        );
    }

    // ── The state-variable filter ──
    for &fc in &cutoffs {
        let mut f = SvfFilter::new(SAMPLE_RATE);
        f.set_params(fc as f32, 0.01);
        let ir = impulse(|x| f.process(x).low, 1.0);
        let q = q_of(0.01);
        r.within(
            "svf",
            &format!("{fc:.0} Hz, flat lowpass: furthest from the analog curve"),
            deviation(&ir, &|hz| analog(FilterType::LowPass, hz / fc, q)),
            "dB",
            1.0,
            3.0,
        );
    }
    {
        let mut f = SvfFilter::new(SAMPLE_RATE);
        f.set_params(1000.0, 1.0);
        let ir = impulse(|x| f.process(x).low, 1.0);
        let (hz, peak) = top(&|hz| db(response(&ir, hz)), 500.0, 2000.0);
        // The Q the peak shows: its height is the Q, as a ratio.
        r.over("svf", "highest Q it reaches (resonance 1)", 10f64.powf(peak / 20.0), "Q", 200.0, 50.0);
        r.within("svf", "resonance 1: where the peak is, against 1 kHz", cents(hz / 1000.0), "cents", 5.0, 20.0);
        let ring = dsp::t60(&ir.iter().map(|&v| v as f64).collect::<Vec<_>>()).unwrap_or(f64::NAN);
        r.over("svf", "resonance 1 at 1 kHz: ring after an impulse, to -60 dB", ring * 1000.0, "ms", 1000.0, 300.0);
    }
    // Past resonance 1, where only the svf goes: how high the peak, how long
    // the ring, and at the top the note it holds by itself.
    for res in [1.05f32, 1.1] {
        let mut f = SvfFilter::new(SAMPLE_RATE);
        f.set_params(1000.0, res);
        // A small impulse: over 1 the damping grows with the level.
        let ir: Vec<f32> = impulse(|x| f.process(x).low, 1e-4);
        let (_, peak) = top(&|hz| db(response(&ir, hz)), 500.0, 2000.0);
        let flat = db(response(&ir, 50.0));
        r.info(
            "svf",
            &format!("resonance {res}: the Q its peak shows"),
            10f64.powf((peak - flat) / 20.0),
            "Q",
            "20 at 1",
        );
    }
    for fc in [100.0f64, 1000.0, 4000.0] {
        let mut f = SvfFilter::new(SAMPLE_RATE);
        f.set_params(fc as f32, tatum_core::primitives::filter::SVF_RESONANCE_TOP);
        f.process(0.01);
        let x: Vec<f32> = (0..secs(4.0)).map(|_| f.process(0.0).low).collect();
        let tail = &x[x.len() - (1 << 15)..];
        let level = dsp::peak(tail);
        if level > 1e-3 {
            let p = partials(tail, fc, 0.3);
            r.within(
                "svf",
                &format!("{fc:.0} Hz, resonance 1.2: pitch it sings at"),
                cents(p.f0 / fc),
                "cents",
                10.0,
                50.0,
            );
            if fc == 1000.0 {
                r.info("svf", "1000 Hz, resonance 1.2: level it sings at", db(level), "dBFS", "");
                r.info("svf", "1000 Hz, resonance 1.2: its harmonics", p.thd_db, "dBc", "a sine: under -30");
            }
        } else {
            r.yes("svf", &format!("{fc:.0} Hz, resonance 1.2: self-oscillates"), false, "it sings");
        }
    }

    // ── The ladder ──
    // Small signal first: an impulse a thousandth of full scale stays on the
    // straight part of every tanh.
    let ladder_cuts: Vec<f64> = [100.0, 440.0, 1000.0, 4000.0, 8000.0].into_iter().filter(|&c| c < 0.3 * FS).collect();
    for &fc in &ladder_cuts {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(fc as f32, 0.0);
        let ir = impulse(|x| f.process(x), 1e-3);
        let curve = |hz: f64| db(response(&ir, hz));
        // Four poles at the cutoff are 12 dB down there.
        // The passband, read low in it: a twentieth of the cutoff, or 40 Hz
        // where that is under the DC blocker, with what four poles at the
        // cutoff have already taken there added back.
        let low = (fc / 20.0).max(40.0);
        let flat = curve(low) + 40.0 * (1.0 + (low / fc) * (low / fc)).log10();
        if let Some(hz) = crossing(&curve, fc / 8.0, (fc * 6.0).min(0.99 * NYQ), flat - 3.01) {
            r.info("ladder", &format!("{fc:.0} Hz, no resonance: where it is 3 dB down"), hz, "Hz", "");
        }
        match crossing(&curve, fc / 8.0, (fc * 6.0).min(0.99 * NYQ), flat - 12.04) {
            Some(hz) => r.within(
                "ladder",
                &format!("{fc:.0} Hz, no resonance: where it is 12 dB down (4 poles)"),
                cents(hz / fc),
                "cents",
                30.0,
                100.0,
            ),
            None => r.within(
                "ladder",
                &format!("{fc:.0} Hz, no resonance: where it is 12 dB down (4 poles)"),
                f64::NAN,
                "cents",
                30.0,
                100.0,
            ),
        }
    }
    // The resonance: where its peak is against the cutoff written, how high.
    for &fc in &ladder_cuts {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(fc as f32, 0.9);
        let ir = impulse(|x| f.process(x), 1e-3);
        let curve = |hz: f64| db(response(&ir, hz));
        let (hz, peak) = top(&curve, fc / 4.0, (fc * 4.0).min(0.98 * NYQ));
        r.within(
            "ladder",
            &format!("{fc:.0} Hz, resonance 0.9: where the peak is"),
            cents(hz / fc),
            "cents",
            30.0,
            100.0,
        );
        if fc == 1000.0 {
            r.info(
                "ladder",
                "1000 Hz, resonance 0.9: height of the peak over the passband",
                peak - curve(50.0),
                "dB",
                "",
            );
        }
    }
    {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(1000.0, 1.0);
        let ir = impulse(|x| f.process(x), 1e-3);
        let ring = dsp::t60(&ir.iter().map(|&v| v as f64).collect::<Vec<_>>());
        r.over(
            "ladder",
            "1000 Hz, resonance 1: ring after a small impulse, to -60 dB",
            ring.map_or(f64::INFINITY, |t| t * 1000.0),
            "ms",
            1000.0,
            300.0,
        );
    }
    // Self-oscillation: where it sings against the cutoff written, how loud,
    // how pure. Kicked with an impulse, then left alone.
    for &fc in &ladder_cuts {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(fc as f32, 1.0);
        f.process(0.5);
        let x: Vec<f32> = (0..secs(3.0)).map(|_| f.process(0.0)).collect();
        let tail = &x[x.len() - (1 << 15)..];
        let level = dsp::peak(tail);
        if level > 1e-3 {
            let p = partials(tail, fc, 0.3);
            r.within(
                "ladder",
                &format!("{fc:.0} Hz, resonance 1: pitch it sings at"),
                cents(p.f0 / fc),
                "cents",
                10.0,
                50.0,
            );
            if fc == 1000.0 {
                r.info("ladder", "1000 Hz, resonance 1: level it sings at", db(level), "dBFS", "");
                r.info("ladder", "1000 Hz, resonance 1: its harmonics", p.thd_db, "dBc", "a sine: under -30");
            }
        } else {
            r.yes("ladder", &format!("{fc:.0} Hz, resonance 1: self-oscillates"), false, "it sings");
        }
    }
    // Level against resonance, on a 100 Hz sine well under the cutoff.
    let pass = |res: f32| {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(2000.0, res);
        let x: Vec<f32> = dsp::sine(100.0, 0.1, secs(0.5)).into_iter().map(|v| f.process(v)).collect();
        db(dsp::rms(&x[secs(0.25)..]) / (0.1 / std::f64::consts::SQRT_2))
    };
    r.info("ladder", "passband gain at resonance 0", pass(0.0), "dB", "0");
    r.within("ladder", "passband at resonance 0.9 against resonance 0", pass(0.9) - pass(0.0), "dB", 3.0, 9.0);
    // Saturation: harmonics of a 110 Hz sine at four input levels, wide open.
    let open = (0.36 * FS).min(16000.0) as f32;
    for amp in [0.1, 0.5, 1.0, 2.0] {
        let mut f = LadderFilter::new(SAMPLE_RATE);
        f.set_params(open, 0.0);
        let x: Vec<f32> = dsp::sine(110.0, amp, secs(0.3) + (1 << 15)).into_iter().map(|v| f.process(v)).collect();
        let p = partials(&x, 110.0, 0.0);
        r.info("ladder", &format!("110 Hz sine at {amp}: harmonics"), p.thd_db, "dBc", "its drive");
        if amp == 0.1 {
            r.info(
                "ladder",
                "110 Hz sine at 0.1: second harmonic (asymmetry)",
                db(p.spectrum.at(220.0) / p.fund),
                "dBc",
                "odd only: none",
            );
        }
    }
    // Its aliasing: a high sine in, everything that is no harmonic of it out.
    for hz in [5003.0, 10007.0] {
        if hz > 0.5 * NYQ {
            continue;
        }
        for amp in [0.5, 2.0] {
            let mut f = LadderFilter::new(SAMPLE_RATE);
            f.set_params(open, 0.0);
            let x: Vec<f32> = dsp::sine(hz, amp, secs(0.2) + (1 << 16)).into_iter().map(|v| f.process(v)).collect();
            r.under(
                "ladder",
                &format!("{hz:.0} Hz sine at {amp}: aliasing"),
                partials(&x, hz, 0.0).stray_dbc,
                "dBc",
                -80.0,
                -60.0,
            );
        }
    }

    // ── A cutoff that moves: the steps it moves in ──
    // An 880 Hz sine on the slope of a filter swept by its own LFO. A filter
    // that glides adds nothing far from the sine; one retuned in steps adds
    // lines around the step rate. The strongest line above 3 kHz, against
    // the sine.
    const TONE: u8 = 81;
    let tone = crate::sources::note_hz(TONE);
    let swept = |filter: &str| {
        let body = format!(
            "  osc sine(110) as src\n  src > gain(0.1) > {filter} as filt\n  filt > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out"
        );
        let x = play(&body, &[TONE], secs(0.5) + (1 << 16));
        let s = dsp::Spectrum::of(&x);
        let fund = s.at(tone);
        let (m, hz) = s.max_in(3000.0f64.min(0.25 * NYQ), 0.98 * NYQ);
        (db(m / fund), hz)
    };
    for (name, filter) in [
        ("lowpass", "lowpass(900, 0.3, lfo_hz=6, lfo_depth=600)"),
        ("svf", "svf(900, 0.3, lfo_hz=6, lfo_depth=600)"),
        ("ladder", "ladder(900, 0.3, lfo_hz=6, lfo_depth=600)"),
    ] {
        let (level, hz) = swept(filter);
        r.under(name, "swept by its LFO: strongest line above 3 kHz (zipper)", level, "dBc", -90.0, -70.0);
        if name == "lowpass" {
            r.info(name, "swept by its LFO: where that line is", hz, "Hz", "the rate over 8, by the note");
        }
    }
    // The same sweep through the port, which retunes every sample: what the
    // LFO would sound like without the steps.
    let body = "  osc sine(110) as src\n  lfo(6, 0.75) as wob\n  src > gain(0.1) > svf(900, 0.3) as filt\n  wob > filt.cutoff\n  filt > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out";
    let x = play(body, &[TONE], secs(0.5) + (1 << 16));
    let s = dsp::Spectrum::of(&x);
    r.under(
        "svf",
        "swept through its cutoff port: strongest line above 3 kHz",
        db(s.max_in(3000.0f64.min(0.25 * NYQ), 0.98 * NYQ).0 / s.at(tone)),
        "dBc",
        -90.0,
        -70.0,
    );

    // ── Denormals ──
    let mut f = BiquadFilter::new(SAMPLE_RATE);
    f.set_params(FilterType::LowPass, 200.0, 0.5);
    r.under("lowpass", "denormal numbers in the silence after a sound", denormals(|x| f.process(x)), "%", 0.0, 1.0);
    let mut f = SvfFilter::new(SAMPLE_RATE);
    f.set_params(200.0, 0.5);
    r.under("svf", "denormal numbers in the silence after a sound", denormals(|x| f.process(x).low), "%", 0.0, 1.0);
    let mut f = LadderFilter::new(SAMPLE_RATE);
    f.set_params(200.0, 0.5);
    r.under("ladder", "denormal numbers in the silence after a sound", denormals(|x| f.process(x)), "%", 0.0, 1.0);
}
