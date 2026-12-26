//! The nonlinear blocks, and those that read a moving delay.

use crate::dsp::{self, db, partials, response, FS, NYQ};
use crate::{secs, Report};
use tatum_core::effects::chorus::{self, Chorus};
use tatum_core::effects::clipper::Clipper;
use tatum_core::effects::compressor::Compressor;
use tatum_core::effects::delay::Delay;
use tatum_core::effects::formant::Formant;
use tatum_core::effects::limiter::Limiter;
use tatum_core::effects::phaser::Phaser;
use tatum_core::effects::saturator::Saturator;
use tatum_core::math;
use tatum_core::primitives::lfo::Lfo;
use tatum_core::SAMPLE_RATE;

const N: usize = 1 << 16;

/// The two sines a shaper is tried with, those the rate leaves room for.
fn probes() -> Vec<f64> {
    [5003.0, 10007.0].into_iter().filter(|&hz| hz < 0.6 * NYQ).collect()
}

/// A wave that is not symmetric about zero, with no DC of its own: a sine
/// and its second harmonic. A symmetric shaper turns it into one with DC.
fn lopsided(n: usize) -> Vec<f32> {
    let w = std::f64::consts::TAU * 220.0 / FS;
    (0..n).map(|i| (0.6 * (w * i as f64).sin() + 0.3 * (2.0 * w * i as f64).cos()) as f32).collect()
}

pub fn nonlinear(r: &mut Report) {
    // The tanh every shaper is built on.
    let mut worst = 0.0f64;
    for i in -6000..=6000 {
        let x = i as f64 / 1000.0;
        worst = worst.max((math::tanh(x as f32) as f64 - x.tanh()).abs());
    }
    r.under("tanh", "furthest from the true tanh", db(worst), "dBFS", -80.0, -60.0);
    r.under(
        "tanh",
        "jump where it is cut off at 5",
        db((1.0 - math::tanh(4.999_99) as f64).abs()),
        "dBFS",
        -90.0,
        -70.0,
    );

    // saturate: aliasing of a high sine, its level, and DC.
    for drive in [1.0f32, 3.0, 10.0] {
        let mut s = Saturator::new(drive);
        for hz in probes() {
            let x: Vec<f32> = dsp::sine(hz, 0.9, N).into_iter().map(|v| s.process(v)).collect();
            r.under(
                "saturate",
                &format!("drive {drive}, {hz:.0} Hz sine at 0.9: aliasing"),
                partials(&x, hz, 0.0).stray_dbc,
                "dBc",
                -80.0,
                -60.0,
            );
        }
    }
    for drive in [1.0f32, 3.0] {
        let mut s = Saturator::new(drive);
        let quiet: Vec<f32> = dsp::sine(1000.0, 0.01, 8192).into_iter().map(|v| s.process(v)).collect();
        let loud: Vec<f32> = dsp::sine(1000.0, 0.9, 8192).into_iter().map(|v| s.process(v)).collect();
        r.info(
            "saturate",
            &format!("drive {drive}: gain on a quiet sound (-40 dBFS)"),
            db(dsp::rms(&quiet) / (0.01 / std::f64::consts::SQRT_2)),
            "dB",
            "0 = level kept",
        );
        r.info(
            "saturate",
            &format!("drive {drive}: gain on a loud one (-1 dBFS)"),
            db(dsp::rms(&loud) / (0.9 / std::f64::consts::SQRT_2)),
            "dB",
            "0 = level kept",
        );
    }
    let mut s = Saturator::new(3.0);
    let x: Vec<f32> = lopsided(N).into_iter().map(|v| s.process(v)).collect();
    r.under("saturate", "drive 3: DC left by a lopsided wave", db(dsp::mean(&x)), "dBFS", -60.0, -40.0);

    // clip: the same, and what it does to a wave that never reaches it.
    for drive in [2.0f32, 4.0, 10.0] {
        for hz in probes() {
            let mut c = Clipper::new(drive, 1.0);
            let x: Vec<f32> = dsp::sine(hz, 0.9, N).into_iter().map(|v| c.process(v)).collect();
            r.under(
                "clip",
                &format!("drive {drive}, {hz:.0} Hz sine at 0.9: aliasing"),
                partials(&x, hz, 0.0).stray_dbc,
                "dBc",
                -80.0,
                -60.0,
            );
        }
    }
    for hz in [5000.0, 10000.0, 15000.0] {
        if hz > 0.9 * NYQ {
            continue;
        }
        let mut c = Clipper::new(1.0, 1.0);
        let x: Vec<f32> = dsp::sine(hz, 0.5, 8192).into_iter().map(|v| c.process(v)).collect();
        r.within(
            "clip",
            &format!("under the ceiling: loss at {hz:.0} Hz"),
            db(dsp::rms(&x[64..]) / (0.5 / std::f64::consts::SQRT_2)),
            "dB",
            0.5,
            1.5,
        );
    }
    let mut c = Clipper::new(4.0, 1.0);
    let x: Vec<f32> = lopsided(N).into_iter().map(|v| c.process(v)).collect();
    r.under("clip", "drive 4: DC left by a lopsided wave", db(dsp::mean(&x)), "dBFS", -60.0, -40.0);

    // compressor: a bass note held 12 dB over the threshold. A detector that
    // follows the wave itself turns the gain within each cycle, which is
    // distortion; one that follows its level does not.
    let mut c = Compressor::new(SAMPLE_RATE);
    c.set_threshold(-20.0);
    c.set_ratio(4.0);
    let x: Vec<f32> = dsp::sine(60.0, 0.4, secs(1.0) + N).into_iter().map(|v| c.process_stereo(v, v).0).collect();
    r.under(
        "compressor",
        "60 Hz sine 12 dB over, default times: harmonics",
        partials(&x, 60.0, 0.0).thd_db,
        "dBc",
        -40.0,
        -26.0,
    );
    let want = 0.1 * (0.4f64 / 0.1).powf(1.0 / 4.0);
    r.within(
        "compressor",
        "the same: level against the ratio written",
        db(dsp::peak(&x[secs(1.0)..]) / want),
        "dB",
        1.0,
        3.0,
    );
    // Times: how long the gain takes to cover 63% of its way.
    let time = |attack: bool, ms: f32| {
        let mut c = Compressor::new(SAMPLE_RATE);
        c.set_threshold(-20.0);
        c.set_ratio(20.0);
        c.set_attack(if attack { ms } else { 1.0 });
        c.set_release(if attack { 100.0 } else { ms });
        // DC, so the detector sees a steady level.
        let (first, then) = if attack { (0.05f32, 0.8f32) } else { (0.8, 0.05) };
        let mut g0 = 1.0;
        for _ in 0..secs(3.0) {
            g0 = c.process_stereo(first, first).0 / first;
        }
        let trace: Vec<f32> = (0..secs(6.0)).map(|_| c.process_stereo(then, then).0 / then).collect();
        let g1 = *trace.last().unwrap();
        let at = g0 + (g1 - g0) * 0.632;
        trace.iter().position(|&g| if attack { g <= at } else { g >= at }).unwrap_or(0) as f64 / FS * 1000.0
    };
    r.within("compressor", "attack written 20 ms: plays", (time(true, 20.0) / 20.0 - 1.0) * 100.0, "%", 15.0, 40.0);
    r.within("compressor", "attack written 300 ms: plays", (time(true, 300.0) / 300.0 - 1.0) * 100.0, "%", 15.0, 40.0);
    r.within(
        "compressor",
        "release written 100 ms: plays",
        (time(false, 100.0) / 100.0 - 1.0) * 100.0,
        "%",
        15.0,
        40.0,
    );
    r.within(
        "compressor",
        "release written 1500 ms: plays",
        (time(false, 1500.0) / 1500.0 - 1.0) * 100.0,
        "%",
        15.0,
        40.0,
    );

    // limiter (the node): a bass note and a mid one, 6 dB over its ceiling.
    for hz in [60.0, 1000.0] {
        let mut l = Limiter::new(SAMPLE_RATE);
        l.set_threshold(0.5);
        let x: Vec<f32> = dsp::sine(hz, 1.0, secs(0.5) + N).into_iter().map(|v| l.process_stereo(v, v).0).collect();
        r.under(
            "limiter",
            &format!("{hz:.0} Hz sine 6 dB over: harmonics"),
            partials(&x, hz, 0.0).thd_db,
            "dBc",
            -40.0,
            -26.0,
        );
        if hz == 1000.0 {
            r.under(
                "limiter",
                "the same: how far over its ceiling it lets through",
                db(dsp::peak(&x[secs(0.1)..]) / 0.5),
                "dB",
                0.1,
                0.5,
            );
        }
    }
    // Its attack is instant: the gain drops in one sample when a peak enters
    // the look-ahead. The jump that makes in a quiet tone under a loud hit.
    let mut l = Limiter::new(SAMPLE_RATE);
    l.set_threshold(0.5);
    let mut x = dsp::sine(110.0, 0.4, secs(0.2));
    let hit = secs(0.1) + 3;
    x[hit] += 1.2;
    let y: Vec<f32> = x.iter().map(|&v| l.process_stereo(v, v).0).collect();
    let calm = dsp::max_step(&y[secs(0.02)..secs(0.08)]);
    r.under(
        "limiter",
        "a hit over a quiet tone: step in the tone as the gain drops",
        db(dsp::max_step(&y[hit - secs(0.002)..hit]) / calm),
        "dB",
        3.0,
        12.0,
    );
}

pub fn time_based(r: &mut Report) {
    // ── chorus ──
    // The wet copy against the same delay read exactly: what the
    // interpolation adds. The LFO is the engine's own, stepped alongside.
    for hz in [1000.0, 5000.0, 10000.0] {
        if hz > 0.8 * NYQ {
            continue;
        }
        let mut c = Chorus::new();
        c.mix = 1.0;
        let mut lfo = Lfo::new(SAMPLE_RATE);
        lfo.set_rate(chorus::LFO_HZ);
        lfo.set_depth(1.0);
        let base = 1100.0f32 * SAMPLE_RATE / 44100.0;
        let n = secs(2.0);
        let x = dsp::sine(hz, 0.5, n);
        let (mut err, mut sig) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let y = c.process(v) as f64;
            let d = (base + lfo.next_sample() * chorus::DEPTH_SAMPLES) as f64;
            if i > secs(0.2) {
                let ideal = 0.5 * (std::f64::consts::TAU * hz * (i as f64 - d) / FS).sin();
                err += (y - ideal) * (y - ideal);
                sig += ideal * ideal;
            }
        }
        r.over(
            "chorus",
            &format!("{hz:.0} Hz sine: the wet copy against an exact delay"),
            -db((err / sig).sqrt()),
            "dB",
            60.0,
            40.0,
        );
    }
    r.under(
        "chorus",
        "detune of the wet copy at the steepest of its sweep",
        dsp::cents(1.0 + chorus::max_detune_ratio() as f64),
        "cents",
        20.0,
        40.0,
    );
    r.info("chorus", "voices and LFOs in the wet signal", 1.0, "", "a Juno has 2 rates, an ensemble 3");
    let noise = dsp::noise(secs(4.0), 1);
    for mix in [0.3f32, 1.0] {
        let mut c = Chorus::new();
        c.mix = mix;
        let (l, rr): (Vec<f32>, Vec<f32>) = noise.iter().map(|&v| c.process_stereo(v, v)).unzip();
        r.info(
            "chorus",
            &format!("mix {mix}: left against right on a mono sound (correlation)"),
            dsp::correlation(&l[secs(0.5)..], &rr[secs(0.5)..]),
            "",
            "1 mono, 0 wide",
        );
    }

    // ── delay ──
    // The feedback path, from two repeats of an impulse: the second over
    // the first is one trip round.
    let mut d = Delay::new(SAMPLE_RATE, 2.0);
    d.set_time(0.1, SAMPLE_RATE);
    d.set_feedback(0.5);
    d.set_filter(0.6);
    d.set_mix(1.0);
    let (l, rr): (Vec<f32>, Vec<f32>) =
        (0..secs(0.35)).map(|i| d.process_stereo(if i == 0 { 1.0 } else { 0.0 }, 0.0)).unzip();
    let win = secs(0.05);
    let first = &l[secs(0.1) - 8..secs(0.1) - 8 + win];
    let second = &rr[secs(0.2) - 8..secs(0.2) - 8 + win];
    let trip = |hz: f64| db(response(second, hz) / response(first, hz).max(1e-12));
    r.within("delay", "feedback 0.5: one trip round at 100 Hz, against -6 dB", trip(100.0) + 6.02, "dB", 0.5, 1.5);
    r.info(
        "delay",
        "filter 0.6: where a trip round is 3 dB darker",
        dsp::crossing(&trip, 100.0, 0.95 * NYQ, trip(100.0) - 3.0).unwrap_or(f64::NAN),
        "Hz",
        "its tone",
    );
    r.info(
        "delay",
        "a trip round at 30 Hz against 1 kHz with the filter open",
        {
            let mut d = Delay::new(SAMPLE_RATE, 2.0);
            d.set_time(0.1, SAMPLE_RATE);
            d.set_feedback(0.5);
            d.set_filter(0.0);
            d.set_mix(1.0);
            let (l, rr): (Vec<f32>, Vec<f32>) =
                (0..secs(0.35)).map(|i| d.process_stereo(if i == 0 { 1.0 } else { 0.0 }, 0.0)).unzip();
            let (a, b) = (&l[secs(0.1) - 8..secs(0.1) - 8 + win], &rr[secs(0.2) - 8..secs(0.2) - 8 + win]);
            db(response(b, 30.0) / response(a, 30.0)) - db(response(b, 1000.0) / response(a, 1000.0))
        },
        "dB",
        "0 = lows repeat for ever; tape loses them",
    );
    // A read point that moves: a sine through the wow, and what lands away
    // from it. The wow itself only spreads the sine by a few Hz.
    for hz in probes() {
        let mut d = Delay::new(SAMPLE_RATE, 2.0);
        d.set_time(0.05, SAMPLE_RATE);
        d.set_feedback(0.0);
        d.set_wow(1.0);
        d.set_flutter(1.0);
        d.set_mix(1.0);
        let y: Vec<f32> = dsp::sine(hz, 0.5, secs(0.5) + N).into_iter().map(|v| d.process_stereo(v, v).0).collect();
        let s = dsp::Spectrum::of(&y);
        let fund = s.at(hz);
        let away = s.max_in(20.0, hz - 600.0).0.max(s.max_in(hz + 600.0, 0.98 * NYQ).0);
        r.under(
            "delay",
            &format!("wow and flutter on a {hz:.0} Hz sine: strongest line 600 Hz away"),
            db(away / fund),
            "dBc",
            -70.0,
            -50.0,
        );
    }
    // A time that changes while it plays.
    let mut d = Delay::new(SAMPLE_RATE, 2.0);
    d.set_time(0.1, SAMPLE_RATE);
    d.set_feedback(0.0);
    d.set_mix(1.0);
    let x = dsp::sine(220.0, 0.5, secs(1.0));
    let mut y = Vec::new();
    for (i, &v) in x.iter().enumerate() {
        if i == secs(0.5) {
            d.set_time(0.1317, SAMPLE_RATE);
        }
        y.push(d.process_stereo(v, v).0);
    }
    let calm = dsp::max_step(&y[secs(0.3)..secs(0.45)]);
    r.under(
        "delay",
        "its time changed while a 220 Hz sine plays: step against the wave's own",
        db(dsp::max_step(&y[secs(0.5) - 4..secs(0.5) + 4]) / calm),
        "dB",
        3.0,
        12.0,
    );

    // ── phaser ──
    for (what, ok) in [
        (
            "phaser",
            crate::graph(
                "  osc saw(110) as a\n  a > phaser(0.5) as fx\n  fx > adsr(0.01, 0.1, 0.8, 0.2) as amp\n  amp > out",
            )
            .is_ok(),
        ),
        (
            "vowel",
            crate::graph(
                "  osc saw(110) as a\n  a > vowel(a) as fx\n  fx > adsr(0.01, 0.1, 0.8, 0.2) as amp\n  amp > out",
            )
            .is_ok(),
        ),
        (
            "autopan",
            crate::graph(
                "  osc saw(110) as a\n  a > autopan(0.5) as fx\n  fx > adsr(0.01, 0.1, 0.8, 0.2) as amp\n  amp > out",
            )
            .is_ok(),
        ),
    ] {
        r.yes(what, "can be written inside an instrument graph", ok, "the table says it can");
    }
    let quiet = 3000f64.min(0.25 * NYQ);
    let mut p = Phaser::new(1.0, 1.0, 0.0, 6, 0.4, 1.0);
    let y: Vec<f32> = dsp::sine(880.0, 0.5, secs(0.5) + N).into_iter().map(|v| p.process_stereo(v, v).0).collect();
    let s = dsp::Spectrum::of(&y);
    r.under(
        "phaser",
        "1 Hz sweep on an 880 Hz sine: strongest line above 3 kHz (zipper)",
        db(s.max_in(quiet, 0.98 * NYQ).0 / s.at(880.0)),
        "dBc",
        -90.0,
        -70.0,
    );
    let mut p = Phaser::new(0.5, 0.3, 0.0, 6, 0.4, 1.0);
    let (l, rr): (Vec<f32>, Vec<f32>) = noise.iter().map(|&v| p.process_stereo(v, v)).unzip();
    r.info(
        "phaser",
        "mix 0.5: left against right on a mono sound (correlation)",
        dsp::correlation(&l[secs(0.5)..], &rr[secs(0.5)..]),
        "",
        "1 mono, 0 wide",
    );

    // ── vowel ──
    let mut f = Formant::new(0, 3, 2.0, 0.0, 1.0);
    let y: Vec<f32> = dsp::sine(880.0, 0.5, secs(0.5) + N).into_iter().map(|v| f.process(v)).collect();
    let s = dsp::Spectrum::of(&y);
    r.under(
        "vowel",
        "a to o at 2 Hz on an 880 Hz sine: strongest line above 5 kHz (zipper)",
        db(s.max_in(5000f64.min(0.4 * NYQ), 0.98 * NYQ).0 / s.at(880.0)),
        "dBc",
        -90.0,
        -70.0,
    );
}
