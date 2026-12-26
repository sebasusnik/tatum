//! Voices, the way to the master, the output stage, and the modules.

use crate::dsp::{self, db, partials, FS, NYQ};
use crate::{play, run, secs, song, Report};
use tatum_core::graph::voice::Instrument;
use tatum_core::output::{OutputStage, OUTPUT_DELAY};
use tatum_core::MAX_VOICES;

const N: usize = 1 << 16;

pub fn voices(r: &mut Report) {
    // ── Stealing ──
    // Eight low sines held, and a ninth struck: the voice it takes is cut
    // where it stands. The jump that leaves, against one voice's peak, at
    // sixteen different moments of the stolen voice's cycle.
    let body = "  osc sine(110) as src\n  src > adsr(0.001, 0.1, 1.0, 2.0) as amp\n  amp > out";
    let one = dsp::peak(&play(body, &[33], secs(0.5))[secs(0.2)..]);
    let mut worst = 0.0f64;
    for k in 0..16 {
        let mut inst = Instrument::new(crate::graph(body).unwrap());
        for n in 0..MAX_VOICES as u8 {
            inst.note_on(33 + n, 1.0);
        }
        let before = run(&mut inst, secs(0.3) + k * 131);
        inst.note_on(60, 1.0);
        let after = run(&mut inst, 256);
        let calm = dsp::max_step(&before[before.len() - 2048..]);
        // The largest step from the sample before the ninth note to 6 ms
        // after it: the stolen voice going, however it goes.
        // (less the ninth note itself, which a fresh instrument plays alike)
        let ninth = play(body, &[60], 256);
        let mut joined = vec![*before.last().unwrap()];
        joined.extend(after.iter().zip(&ninth).map(|(a, n)| a - n));
        let step = dsp::max_step(&joined);
        worst = worst.max(step - calm);
    }
    r.under(
        "voices",
        "a ninth note steals a held voice: the jump, against one voice's peak",
        db(worst / one),
        "dB",
        -40.0,
        -20.0,
    );

    // Long releases under a run of sixteenths at 120: each note needs its
    // voice for two seconds and gets one. The sharpest bend in the sum,
    // against one voice's peak, and the same run with a release short enough
    // that nothing is stolen.
    let run_of = |release: f64| {
        let body = format!("  osc sine(110) as src\n  src > adsr(0.005, 0.1, 0.8, {release}) as amp\n  amp > out");
        let mut inst = Instrument::new(crate::graph(&body).unwrap());
        let mut out = Vec::new();
        let step = secs(0.125) / 128 * 128;
        for i in 0..48u8 {
            let note = 45 + (i * 5) % 12;
            inst.note_on(note, 1.0);
            out.extend(run(&mut inst, step - 256));
            inst.note_off(note);
            out.extend(run(&mut inst, 256));
        }
        dsp::max_bend(&out[secs(1.0)..])
    };
    let (long, short) = (run_of(2.0), run_of(0.2));
    r.info(
        "voices",
        "sixteenths with a 0.2 s release: sharpest bend, against one voice",
        db(short / one),
        "dB",
        "nothing stolen",
    );
    r.under(
        "voices",
        "the same with a 2 s release: how much sharper (stolen tails)",
        db(long / short),
        "dB",
        3.0,
        10.0,
    );
    r.info("voices", "voices an instrument has", MAX_VOICES as f64, "", "fixed");

    // ── One voice against another ──
    let saw = "  osc saw(110) as src\n  src > ladder(1200, 0.2) as filt\n  filt > adsr(0.005, 0.1, 1.0, 0.3) as amp\n  amp > out";
    let (a, b) = (play(saw, &[57], secs(2.0)), play(saw, &[57, 57], secs(2.0)));
    let diff: Vec<f32> = a.iter().zip(&b).map(|(x, y)| y - 2.0 * x).collect();
    r.over(
        "voices",
        "two voices on one note: how far apart they are",
        db(dsp::rms(&diff) / dsp::rms(&a)),
        "dB",
        -40.0,
        -80.0,
    );

    // ── Mono or stereo ──
    let src = |chain: &str| {
        format!(
            "tempo 120\ninstrument i {{\n  osc saw(110) as a\n  osc saw(110, pitch=0.12) as b\n  a > mix\n  b > mix\n  mix > adsr(0.01, 0.2, 0.8, 0.3) as amp\n  amp > out\n}}\npattern p {{ [C3 E3 G3 B3] ..*14 }}\ntrack t {{ play p using i level 0.2 {chain} }}\n"
        )
    };
    let (l, rr) = song(&src("out > master"), 2);
    let side: Vec<f32> = l.iter().zip(&rr).map(|(a, b)| a - b).collect();
    r.over(
        "voices",
        "a chord on an instrument graph, no effects: side against mid",
        db(dsp::rms(&side) / dsp::rms(&l).max(1e-12)),
        "dB",
        -20.0,
        -40.0,
    );
    r.info("voices", "channels a voice of an instrument graph has", 1.0, "", "mono; `keys` pans in unison only");

    // ── Levels on the way out ──
    let (l, _) = song(&src("out > master").replace("level 0.2", "level 1.0").replace("[C3 E3 G3 B3]", "C3"), 2);
    r.info("levels", "one saw voice at level 1, nothing else: peak", db(dsp::peak(&l)), "dBFS", "");
    let (l, _) = song(&src("out > master").replace("level 0.2", "level 1.0"), 2);
    r.info(
        "levels",
        "a four-note chord of two saws at level 1: peak after the output stage",
        db(dsp::peak(&l)),
        "dBFS",
        "the ceiling is -1.2",
    );

    // ── The output stage ──
    let through = |x: &[f32]| -> Vec<f32> {
        let mut o = OutputStage::new();
        x.iter().map(|&v| o.process(v, v).0).collect()
    };
    for hz in [50.0, 1000.0] {
        let y = through(&dsp::sine(hz, 1.74, secs(0.5) + N));
        r.under(
            "output stage",
            &format!("{hz:.0} Hz sine 6 dB over the ceiling: harmonics"),
            partials(&y, hz, 0.0).thd_db,
            "dBc",
            -40.0,
            -26.0,
        );
    }
    // A wave whose samples sit 3 dB under its true peak: a quarter of the
    // rate, sampled either side of each crest.
    let x: Vec<f32> = (0..8192)
        .map(|i| (1.2 * (std::f64::consts::FRAC_PI_2 * i as f64 + std::f64::consts::FRAC_PI_4).sin()) as f32)
        .collect();
    let y = through(&x);
    r.info(
        "output stage",
        "a wave whose samples hide 3 dB: sample peak going in",
        db(dsp::peak(&x)),
        "dBFS",
        "under the ceiling",
    );
    r.under("output stage", "the same: true peak coming out", db(dsp::true_peak(&y[1024..7000])), "dBTP", -1.0, -0.5);
    // One hit 6 dB over, in a steady level: when the gain starts down, how
    // far, and how long until it is back.
    let mut x = vec![0.3f32; secs(0.6)];
    let at = secs(0.2);
    for v in x[at..at + secs(0.002)].iter_mut() {
        *v = 1.74;
    }
    let y = through(&x);
    let gain: Vec<f64> = (0..x.len() - OUTPUT_DELAY).map(|i| y[i + OUTPUT_DELAY] as f64 / x[i] as f64).collect();
    let first = gain.iter().position(|&g| g < 0.999).unwrap_or(at);
    let low = gain.iter().cloned().fold(1.0, f64::min);
    let back = gain[at + secs(0.002)..].iter().position(|&g| g > 0.989).unwrap_or(0);
    r.info(
        "output stage",
        "a 2 ms hit 6 dB over: the gain starts down this long before it",
        (at as f64 - first as f64) / FS * 1000.0,
        "ms",
        "its look-ahead",
    );
    r.info("output stage", "the same: deepest gain", db(low), "dB", "-6 holds the ceiling");
    r.between(
        "output stage",
        "the same: until the gain is back within 0.1 dB",
        back as f64 / FS * 1000.0,
        "ms",
        (50.0, 300.0),
        (20.0, 600.0),
    );
    r.info("output stage", "what else it does", 0.0, "", "gain to -18 LUFS, then this limiter; no glue");
}

pub fn modules(r: &mut Report) {
    // Each module on a high note with its filter open, alone: what it puts
    // out that is no harmonic of the note. The fundamental is found, not
    // assumed, since a module may transpose, and 1.5% is left around each
    // harmonic for what the drift spreads there.
    let stray = |src: &str| {
        let (l, _) = song(src, 4);
        let s = dsp::Spectrum::of(&l);
        let (top, mut f0) = s.max_in(200.0, 0.2 * NYQ);
        // The strongest line may be an oscillator an octave up, or the
        // second harmonic where two oscillators meet in step: the note is
        // then the line an octave under it, if there is one.
        let (under, at) = s.max_in(0.485 * f0, 0.515 * f0);
        if under > 0.1 * top {
            f0 = at;
        }
        (partials(&l, f0, 0.015), f0)
    };
    let note = if NYQ > 16000.0 { "A5" } else { "A4" };
    let bass = format!(
        "tempo 120\nmodule bass b {{\n  cutoff 20khz\n  cutoff_env 20hz\n  resonance 0%\n  sustain 100%\n}}\npattern p {{ {note} ..*15 }}\ntrack t {{ play p using b level 0.1 out > master }}\n"
    );
    let (p, f0) = stray(&bass);
    r.under(
        "module bass",
        &format!("three saws at {f0:.0} Hz, filter open: aliasing under 10 kHz"),
        p.stray_heard_dbc,
        "dBc",
        -80.0,
        -60.0,
    );

    let keys = format!(
        "tempo 120\nmodule keys k {{\n  voice_mode poly\n  cutoff 20khz\n  resonance 0%\n  chorus_mix 0%\n  detune 0%\n  attack 5ms\n  sustain 100%\n}}\npattern p {{ {note} ..*15 }}\ntrack t {{ play p using k level 0.1 out > master }}\n"
    );
    let (p, f0) = stray(&keys);
    r.under(
        "module keys",
        &format!("two saws at {f0:.0} Hz, filter open: aliasing under 10 kHz"),
        p.stray_heard_dbc,
        "dBc",
        -80.0,
        -60.0,
    );
    let chord = keys.replace(&format!("{note} ..*15"), "[C3 E3 G3] ..*15");
    let (l, rr) = song(&chord, 2);
    let side: Vec<f32> = l.iter().zip(&rr).map(|(a, b)| a - b).collect();
    r.over(
        "module keys",
        "a poly chord, no chorus: side against mid",
        db(dsp::rms(&side) / dsp::rms(&l).max(1e-12)),
        "dB",
        -20.0,
        -40.0,
    );
    let (l, rr) = song(&chord.replace("chorus_mix 0%", "chorus_mix 30%"), 2);
    let side: Vec<f32> = l.iter().zip(&rr).map(|(a, b)| a - b).collect();
    r.info(
        "module keys",
        "the same with its chorus at the default 30%: side against mid",
        db(dsp::rms(&side) / dsp::rms(&l).max(1e-12)),
        "dB",
        "",
    );

    let fm = format!(
        "tempo 120\nmodule fm f {{\n  algorithm two_op\n  mod_index 75%\n  sustain 100%\n}}\npattern p {{ {note} ..*15 }}\ntrack t {{ play p using f level 0.1 out > master }}\n"
    );
    let (p, f0) = stray(&fm);
    r.under(
        "module fm",
        &format!("two operators at {f0:.0} Hz, index 75%: aliasing under 10 kHz"),
        p.stray_heard_dbc,
        "dBc",
        -80.0,
        -60.0,
    );
}

/// What a voice costs: eight voices of each graph held for ten seconds, the
/// best of five runs, as nanoseconds a voice a sample and as the share of
/// one core the eight take in real time. A ruler for before and after on one
/// machine, not a figure of the engine.
pub fn cpu(r: &mut Report) {
    let env = "adsr(0.005, 0.1, 1.0, 0.3) as amp\n  amp > out";
    let graphs = [
        ("sine", format!("  osc sine as src\n  src > {env}")),
        ("saw", format!("  osc saw as src\n  src > {env}")),
        ("square", format!("  osc square as src\n  src > {env}")),
        ("pulse 25%", format!("  osc pulse(width=0.25) as src\n  src > {env}")),
        ("triangle", format!("  osc triangle as src\n  src > {env}")),
        ("saw > lowpass", format!("  osc saw as src\n  src > lowpass(1200, 0.3) as f\n  f > {env}")),
        ("saw > bandpass", format!("  osc saw as src\n  src > bandpass(1200, 0.3) as f\n  f > {env}")),
        ("saw > svf", format!("  osc saw as src\n  src > svf(1200, 0.3) as f\n  f > {env}")),
        ("saw > ladder", format!("  osc saw as src\n  src > ladder(1200, 0.3) as f\n  f > {env}")),
        ("saw > saturate", format!("  osc saw as src\n  src > saturate(3.0) as f\n  f > {env}")),
        ("saw > clip", format!("  osc saw as src\n  src > clip(4.0) as f\n  f > {env}")),
    ];
    for (name, body) in graphs {
        let template = match crate::graph(&body) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("cpu: {name}: {e}");
                continue;
            }
        };
        let n = secs(10.0);
        let mut best = f64::MAX;
        for _ in 0..5 {
            let mut inst = Instrument::new(template.clone());
            for v in 0..MAX_VOICES as u8 {
                inst.note_on(45 + v * 5, 1.0);
            }
            let started = std::time::Instant::now();
            let x = run(&mut inst, n);
            std::hint::black_box(&x);
            best = best.min(started.elapsed().as_secs_f64());
        }
        let per = best * 1e9 / (n as f64 * MAX_VOICES as f64);
        r.info("cpu", &format!("{name}: a voice, a sample"), per, "ns", "this machine");
        r.info("cpu", &format!("{name}: eight voices against real time"), 100.0 * best / 10.0, "%", "of one core");
    }
    crate::analog::cpu(r);
    crate::stereo::cpu(r);
    crate::reverb::cpu(r);
}
