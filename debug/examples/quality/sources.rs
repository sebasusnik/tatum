//! Oscillators, envelopes and the modulation sources.

use crate::dsp::{self, cents, db, partials, FS, NYQ};
use crate::{play, run, secs, Report};
use tatum_core::graph::node::{NodeSpec, RandState, MAX_NODE_INPUTS};
use tatum_core::graph::voice::Instrument;
use tatum_core::primitives::envelope::Envelope;
use tatum_core::primitives::oscillator::{Oscillator, Waveform};
use tatum_core::SAMPLE_RATE;

const N: usize = 1 << 16;

pub fn note_hz(midi: u8) -> f64 {
    440.0 * 2f64.powf((midi as f64 - 69.0) / 12.0)
}

/// The primitive alone, drift off: what the waveform itself is.
fn raw(wave: Waveform, hz: f64, n: usize) -> Vec<f32> {
    let mut o = Oscillator::new(wave, SAMPLE_RATE);
    o.set_drift_enabled(false);
    o.set_frequency(hz as f32);
    (0..n).map(|_| o.next_sample()).collect()
}

const AMP: &str = "  src > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out";

pub fn oscillators(r: &mut Report) {
    // The notes an oscillator is asked for, A1 to A8, those the rate leaves
    // room for: the top one's second harmonic has to fit.
    let notes: Vec<u8> = [33u8, 45, 57, 69, 81, 93, 105, 117].into_iter().filter(|&m| note_hz(m) < 0.4 * NYQ).collect();

    // Sine: the table it is read from.
    let p = partials(&raw(Waveform::Sine, 1000.0, N), 1000.0, 0.0);
    r.under("osc sine", "harmonics of a 1 kHz sine, summed", p.thd_db, "dBc", -100.0, -80.0);
    r.under("osc sine", "strongest line that is not a harmonic", p.stray_dbc, "dBc", -100.0, -80.0);

    // Aliasing: the strongest line that is no harmonic of the note. A naive
    // waveform shows -20 to -30 dB, a polyBLEP -60 to -80 over most of the
    // keyboard, a minBLEP or an oversampled oscillator under -90.
    let waves: [(&str, Waveform, f64); 4] = [
        ("osc saw", Waveform::Saw, 2.0 / std::f64::consts::PI),
        ("osc square", Waveform::Square, 4.0 / std::f64::consts::PI),
        ("osc pulse 25%", Waveform::Pulse(0.25), 0.0),
        ("osc triangle", Waveform::Triangle, 8.0 / (std::f64::consts::PI * std::f64::consts::PI)),
    ];
    for (name, wave, _) in waves {
        let (mut worst, mut worst_hz, mut worst_below) = (-300.0f64, 0.0, -300.0f64);
        for &m in &notes {
            let hz = note_hz(m);
            let p = partials(&raw(wave, hz, N), hz, 0.0);
            if p.stray_dbc > worst {
                (worst, worst_hz) = (p.stray_dbc, p.stray_hz);
            }
            worst_below = worst_below.max(p.stray_below_dbc);
            if matches!(m, 57 | 81 | 93 | 105 | 117) {
                r.under(
                    name,
                    &format!("note at {:.0} Hz: aliasing under 10 kHz", hz),
                    p.stray_heard_dbc,
                    "dBc",
                    -80.0,
                    -60.0,
                );
            }
        }
        r.under(name, "aliasing under the note itself, worst of A1..A8", worst_below, "dBc", -90.0, -70.0);
        r.info(name, "aliasing anywhere, worst of A1..A8", worst, "dBc", "mostly near Nyquist");
        r.info(name, "where that line is", worst_hz, "Hz", "");
    }

    // Harmonic levels against the ideal series: what the band-limiting costs
    // near the top. A low saw has a harmonic near any frequency asked for.
    let hz = note_hz(45);
    let saw = partials(&raw(Waveform::Saw, hz, N), hz, 0.0);
    for share in [0.25, 0.5, 0.9] {
        let n = (share * NYQ / saw.f0).round();
        let ideal = 2.0 / (std::f64::consts::PI * n);
        let found = saw.spectrum.at(n * saw.f0);
        r.within(
            "osc saw",
            &format!("harmonic at {:.0}% of Nyquist against the ideal saw", share * 100.0),
            db(found / ideal),
            "dB",
            if share > 0.6 { 3.0 } else { 0.5 },
            if share > 0.6 { 6.0 } else { 1.5 },
        );
    }
    let tri = partials(&raw(Waveform::Triangle, hz, N), hz, 0.0);
    let n = 2.0 * (0.25 * NYQ / tri.f0 / 2.0).round() + 1.0;
    let ideal = 8.0 / (std::f64::consts::PI * std::f64::consts::PI * n * n);
    r.within(
        "osc triangle",
        "harmonic at 50% of Nyquist against the ideal",
        db(tri.spectrum.at(n * tri.f0) / ideal),
        "dB",
        0.5,
        1.5,
    );

    // DC: the mean over the render against the peak.
    for (name, wave) in [("osc saw", Waveform::Saw), ("osc pulse 25%", Waveform::Pulse(0.25))] {
        // Bin 0 of the windowed spectrum, which reads a sine at twice its DC.
        let x = raw(wave, 220.5, N);
        r.under(
            name,
            "DC offset against the peak",
            db(0.5 * dsp::Spectrum::of(&x).mag[0] / dsp::peak(&x)),
            "dB",
            -80.0,
            -60.0,
        );
    }

    // Drift: read off the phase increment, twenty seconds of it.
    let mut o = Oscillator::new(Waveform::Saw, SAMPLE_RATE);
    o.set_frequency(440.0);
    let base = 440.0 / FS;
    let mut series = Vec::new();
    let (mut last, mut held, mut hold_max, mut step_max) = (0.0f64, 0usize, 0usize, 0.0f64);
    for i in 0..secs(24.0) {
        o.next_sample();
        let c = cents(o.phase_inc() as f64 / base);
        if i > 0 && c != last {
            series.push(c);
            step_max = step_max.max((c - last).abs());
            hold_max = hold_max.max(held);
            held = 0;
        }
        held += 1;
        last = c;
    }
    let peak = series.iter().fold(0.0f64, |m, c| m.max(c.abs()));
    let rms = (series.iter().map(|c| c * c).sum::<f64>() / series.len().max(1) as f64).sqrt();
    r.info("osc drift", "furthest from the note", peak, "cents", "analog: 2-10");
    r.info("osc drift", "typical distance (rms)", rms, "cents", "analog: 1-5");
    r.info("osc drift", "pitch held between two moves", hold_max as f64 / FS * 1000.0, "ms", "a step, not a glide");
    r.under("osc drift", "largest single move", step_max, "cents", 0.1, 0.5);
    // How much of the movement is faster than 2 Hz: drift is slow, what is
    // fast is jitter. The series has one value per move.
    let per_s = series.len() as f64 / 24.0;
    let m = 1usize << (usize::BITS - 1 - series.len().leading_zeros());
    if m >= 64 {
        let mut re: Vec<f64> = series[..m].to_vec();
        let mean = re.iter().sum::<f64>() / m as f64;
        re.iter_mut().for_each(|v| *v -= mean);
        let mut im = vec![0.0; m];
        tatum_debug::fft::fft(&mut re, &mut im);
        let (mut slow, mut fast) = (0.0, 0.0);
        for k in 1..m / 2 {
            let p = re[k] * re[k] + im[k] * im[k];
            if (k as f64) * per_s / (m as f64) < 2.0 {
                slow += p;
            } else {
                fast += p;
            }
        }
        r.under("osc drift", "share of the movement faster than 2 Hz", 100.0 * fast / (slow + fast), "%", 10.0, 40.0);
    }

    // What that movement does to the note: a pitch that jumps every few ms
    // spreads each partial into a skirt of noise. The strongest line 5 to
    // 60 Hz from an 880 Hz sine, with the drift and without.
    let skirt = |drift: bool| {
        let mut o = Oscillator::new(Waveform::Sine, SAMPLE_RATE);
        o.set_drift_enabled(drift);
        o.set_frequency(880.0);
        let x: Vec<f32> = (0..N).map(|_| o.next_sample()).collect();
        let s = dsp::Spectrum::of(&x);
        let (fund, f0) = s.max_in(870.0, 890.0);
        db(s.max_in(f0 + 8.0, f0 + 60.0).0.max(s.max_in(f0 - 60.0, f0 - 8.0).0) / fund)
    };
    r.under("osc drift", "noise 8-60 Hz either side of an 880 Hz sine", skirt(true), "dBc", -80.0, -60.0);
    r.info("osc drift", "the same with the drift off", skirt(false), "dBc", "");

    // Through the ports of a graph oscillator. The note drifts there, so the
    // room around each harmonic is widened by a share of its frequency.
    let top = *notes.iter().rfind(|&&m| note_hz(m) < 0.2 * NYQ).unwrap_or(&81);
    let hz = note_hz(top);
    let still = play(&format!("  osc pulse(110, width=0.5) as src\n{AMP}"), &[top], N + secs(0.3));
    let pwm = play(
        &format!("  osc pulse(110, width=0.5) as src\n  lfo(5, 0.3) as wob\n  wob > src.width\n{AMP}"),
        &[top],
        N + secs(0.3),
    );
    let (a, b) = (partials(&still, hz, 0.015), partials(&pwm, hz, 0.015));
    r.under(
        "osc ports",
        &format!("pulse at {hz:.0} Hz, no modulation: aliasing under 10 kHz"),
        a.stray_heard_dbc,
        "dBc",
        -80.0,
        -60.0,
    );
    r.under(
        "osc ports",
        "the same with PWM (5 Hz, +-0.3): aliasing under 10 kHz",
        b.stray_heard_dbc,
        "dBc",
        -80.0,
        -60.0,
    );
    let mid = 81u8.min(top);
    let hz = note_hz(mid);
    let fm = play(
        &format!("  osc sine(110) as m\n  osc saw(110) as src\n  m > gain(1.0) > src.fm\n{AMP}"),
        &[mid],
        N + secs(0.3),
    );
    r.under(
        "osc ports",
        &format!("saw at {hz:.0} Hz, FM by a sine at the note, depth 1: aliasing under 10 kHz"),
        partials(&fm, hz, 0.015).stray_heard_dbc,
        "dBc",
        -80.0,
        -60.0,
    );
    let sync = play(
        &format!("  osc saw(110) as m\n  osc saw(110, pitch=17) as src\n  m > src.sync\n{AMP}"),
        &[mid],
        N + secs(0.3),
    );
    r.under(
        "osc ports",
        &format!("saw synced to a master at {hz:.0} Hz, 17 st up: aliasing under 10 kHz"),
        partials(&sync, hz, 0.015).stray_heard_dbc,
        "dBc",
        -80.0,
        -60.0,
    );

    // Phase at note-on: every oscillator starts its cycle with the note.
    let body = "  osc saw(110) as a\n  osc saw(110, pitch=0.09) as b\n  osc saw(110, pitch=-0.09) as c\n  a > mix\n  b > mix\n  c > mix\n  mix > adsr(0.001, 0.1, 1.0, 0.1) as amp\n  amp > out";
    let mut inst = Instrument::new(crate::graph(body).unwrap());
    inst.note_on(45, 1.0);
    let first = run(&mut inst, secs(0.5));
    inst.note_off(45);
    run(&mut inst, secs(2.0));
    inst.note_on(45, 1.0);
    let second = run(&mut inst, secs(0.5));
    let same = first.iter().zip(&second).all(|(a, b)| a == b);
    r.info("osc phase", "a note struck twice plays the same samples", same as u8 as f64, "", "1 = no variation");
}

/// Samples until the envelope first reaches `level` going up, from gate-on.
fn rise(env: &mut Envelope, level: f32, limit: usize) -> f64 {
    for i in 0..limit {
        if env.next_sample() >= level {
            return (i + 1) as f64 / FS;
        }
    }
    f64::NAN
}

pub fn envelopes(r: &mut Report) {
    let env = |a: f32, d: f32, s: f32, rel: f32| {
        let mut e = Envelope::new(SAMPLE_RATE);
        e.set_adsr(a, d, s, rel);
        e
    };

    // Shape: an exponential reaches 90% in 3.32 times what it takes to reach
    // half; a straight line in 1.8.
    let mut e = env(0.5, 0.1, 1.0, 0.1);
    e.gate_on();
    let curve: Vec<f32> = (0..secs(1.0)).map(|_| e.next_sample()).collect();
    let at = |lvl: f32| curve.iter().position(|&v| v >= lvl).unwrap_or(0) as f64;
    r.info("adsr", "attack: time to 90% over time to 50%", at(0.9) / at(0.5), "x", "3.3 exponential, 1.8 linear");

    // Stated against played. From 100 ms up a stage is 60 dB at its time;
    // under 10 ms the time is the time constant.
    for (stated, name) in
        [(0.0f32, "0"), (0.001, "1 ms"), (0.005, "5 ms"), (0.02, "20 ms"), (0.1, "100 ms"), (1.0, "1 s")]
    {
        let mut e = env(stated, 0.1, 1.0, 0.1);
        e.gate_on();
        let t90 = rise(&mut e, 0.9, secs(12.0));
        let mut e = env(stated, 0.1, 1.0, 0.1);
        e.gate_on();
        let full = rise(&mut e, 1.0, secs(12.0));
        r.info("adsr", &format!("attack written {name}: reaches 90%"), t90 * 1000.0, "ms", "");
        r.info("adsr", &format!("attack written {name}: reaches the top"), full * 1000.0, "ms", "the time written");
    }
    for (stated, name) in [(0.005f32, "5 ms"), (0.05, "50 ms"), (0.3, "300 ms"), (2.0, "2 s")] {
        let mut e = env(0.001, 0.001, 1.0, stated);
        e.gate_on();
        for _ in 0..secs(0.1) {
            e.next_sample();
        }
        e.gate_off();
        let n = (0..secs(30.0)).position(|_| e.next_sample() < 0.001).unwrap_or(0) as f64 / FS;
        let ratio = n / stated as f64;
        if stated >= 0.1 {
            r.within(
                "adsr",
                &format!("release written {name}: 60 dB down, against the time"),
                (ratio - 1.0) * 100.0,
                "%",
                2.0,
                10.0,
            );
        } else {
            r.info("adsr", &format!("release written {name}: 60 dB down"), n * 1000.0, "ms", "the time written");
        }
    }

    // The steps an envelope makes where a stage hands over: at the top of the
    // attack, at the end of the release, at a release from mid-attack and at
    // a strike during a release. Against a full-scale envelope.
    let mut e = env(0.01, 0.2, 0.5, 0.2);
    e.gate_on();
    let mut all: Vec<f32> = (0..secs(0.02)).map(|_| e.next_sample()).collect();
    let mid = all.len();
    e.gate_off(); // released mid-attack
    all.extend((0..secs(0.05)).map(|_| e.next_sample()));
    let re = all.len();
    e.gate_on(); // struck again mid-release
    all.extend((0..secs(0.5)).map(|_| e.next_sample()));
    e.gate_off();
    all.extend((0..secs(1.0)).map(|_| e.next_sample()));
    r.under(
        "adsr",
        "step at a release from mid-attack",
        db(dsp::max_step(&all[mid - 2..mid + 2])),
        "dBFS",
        -50.0,
        -40.0,
    );
    r.under("adsr", "step at a strike during a release", db(dsp::max_step(&all[re - 2..re + 2])), "dBFS", -50.0, -40.0);
    // The largest jump anywhere that the slope around it does not explain.
    let mut jump = 0.0f64;
    for w in all.windows(4) {
        let around = ((w[1] - w[0]).abs().max((w[3] - w[2]).abs())) as f64;
        jump = jump.max((w[2] - w[1]).abs() as f64 - around);
    }
    r.under("adsr", "largest jump where one stage hands to the next", db(jump), "dBFS", -70.0, -54.0);

    // A slow curve: ten seconds of decay, and how long it sits on one value.
    let mut e = env(0.001, 10.0, 0.5, 0.1);
    e.gate_on();
    let slow: Vec<f32> = (0..secs(2.0)).map(|_| e.next_sample()).collect();
    let (mut run_len, mut longest) = (0usize, 0usize);
    for w in slow[secs(0.1)..].windows(2) {
        if w[0] == w[1] {
            run_len += 1;
            longest = longest.max(run_len);
        } else {
            run_len = 0;
        }
    }
    r.under(
        "adsr",
        "10 s decay, its first 2 s: longest it sits on one value",
        longest as f64 / FS * 1000.0,
        "ms",
        1.0,
        5.0,
    );

    // In a voice: the click of the fastest attack on a low sine, and of the
    // fastest release. A sine at 110 Hz bends by (2 pi f / fs)^2 of its peak a
    // sample; a click is whatever bends it more.
    let x = play("  osc sine(110) as src\n  src > adsr(0, 0.1, 1.0, 0) as amp\n  amp > out", &[45], secs(0.2));
    let smooth = dsp::max_bend(&x[secs(0.1)..]);
    r.info(
        "adsr",
        "attack 0 on a 110 Hz sine: sharpest bend against the steady wave",
        db(dsp::max_bend(&x[..secs(0.02)]) / smooth),
        "dB",
        "0 = no click; a 1 ms fade is ~20",
    );
    let mut inst = Instrument::new(
        crate::graph("  osc sine(110) as src\n  src > adsr(0, 0.1, 1.0, 0) as amp\n  amp > out").unwrap(),
    );
    inst.note_on(45, 1.0);
    run(&mut inst, secs(0.1) + 37);
    inst.note_off(45);
    let tail = run(&mut inst, secs(0.05));
    r.info(
        "adsr",
        "release 0 on a 110 Hz sine: sharpest bend against the steady wave",
        db(dsp::max_bend(&tail) / smooth),
        "dB",
        "0 = no click",
    );
    r.info(
        "adsr",
        "release 0: sound left after 5 ms",
        db(dsp::peak(&tail[secs(0.005)..])),
        "dBFS",
        "a 1 ms time constant: -43",
    );
}

pub fn modulation(r: &mut Report) {
    // lfo: the oscillator's sine, stepped every sample; nothing of its own to measure.
    r.info("lfo", "waveforms a graph `lfo` offers", 1.0, "", "sine only; modules have 5");

    // wander: a smooth curve. Its range, its mean, and how fast it moves
    // against what its rate says.
    let spec = NodeSpec::Wander { rate: 2.0, depth: 1.0, jitter: 0.5, seed: 7 };
    let mut node = spec.instantiate();
    let none = [0.0f32; MAX_NODE_INPUTS];
    let w: Vec<f32> = (0..secs(60.0)).map(|_| node.process(&none, 0)).collect();
    r.between("wander", "furthest it goes, of its depth", dsp::peak(&w), "x", (0.8, 1.0), (0.5, 1.05));
    r.within("wander", "mean over a minute, of its depth", dsp::mean(&w), "x", 0.1, 0.25);
    // A sine of this rate and depth moves 2 pi f / fs a sample at most.
    let sine_step = std::f64::consts::TAU * 2.0 / FS;
    r.under(
        "wander",
        "fastest move, against a sine of its rate and depth",
        dsp::max_step(&w) / sine_step,
        "x",
        3.0,
        8.0,
    );
    // Corners: the bend against a sine's.
    let sine_bend = sine_step * sine_step;
    r.under(
        "wander",
        "sharpest corner, against a sine of its rate and depth",
        dsp::max_bend(&w) / sine_bend,
        "x",
        30.0,
        300.0,
    );

    // dust: impulses a second, and how the gaps spread (1 is a Geiger counter).
    let spec = NodeSpec::Dust { density: 20.0, jitter: 1.0, spread_db: 0.0, level_db: 0.0, seed: 3 };
    let mut node = spec.instantiate();
    let d: Vec<f32> = (0..secs(60.0)).map(|_| node.process(&none, 0)).collect();
    let hits: Vec<usize> = d.iter().enumerate().filter(|(_, &v)| v != 0.0).map(|(i, _)| i).collect();
    r.within(
        "dust",
        "impulses a second against the density written",
        (hits.len() as f64 / 60.0 / 20.0 - 1.0) * 100.0,
        "%",
        5.0,
        15.0,
    );
    let gaps: Vec<f64> = hits.windows(2).map(|w| (w[1] - w[0]) as f64).collect();
    let gm = gaps.iter().sum::<f64>() / gaps.len().max(1) as f64;
    let gv = gaps.iter().map(|g| (g - gm) * (g - gm)).sum::<f64>() / gaps.len().max(1) as f64;
    r.between("dust", "spread of the gaps over their mean at jitter 1", gv.sqrt() / gm, "x", (0.85, 1.15), (0.6, 1.4));

    // rand: 4000 notes, and how evenly they land in -1..1.
    let spec = NodeSpec::Rand { spread: 1.0, bias: 0.0, glide_ms: 0.0, seed: 11 };
    let mut v: Vec<f64> = (0..4000).map(|hit| RandState::new(&spec, hit).next_sample() as f64).collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let ks = v.iter().enumerate().fold(0.0f64, |m, (i, &x)| m.max(((i as f64 + 0.5) / 4000.0 - (x + 1.0) / 2.0).abs()));
    r.under("rand", "furthest its values stray from evenly spread (KS)", ks, "", 0.03, 0.06);
    let lag: f64 = {
        let seq: Vec<f32> = (0..4000).map(|hit| RandState::new(&spec, hit).next_sample()).collect();
        dsp::correlation(&seq[..3999], &seq[1..])
    };
    r.within("rand", "one note's value against the next (correlation)", lag, "", 0.05, 0.15);
}
