//! `analog`: how far apart it puts the voices of an instrument, what it
//! leaves around a held note, and what it costs.

use crate::dsp::{self, db, Spectrum, FS};
use crate::{run, secs, Report};
use tatum_core::graph::voice::Instrument;
use tatum_core::modules::keys::{KeysModule, KeysParam};
use tatum_core::{Module, BLOCK_SIZE, MAX_VOICES};

const A4: f64 = 440.0;

/// One held A4 from each of the instrument's eight cards, a card a note.
fn eight(body: &str, held: f64) -> Vec<Vec<f32>> {
    let mut inst = Instrument::new(crate::graph(body).unwrap_or_else(|e| panic!("{body}\n{e}")));
    (0..MAX_VOICES)
        .map(|_| {
            inst.note_on(69, 1.0);
            let x = run(&mut inst, secs(held));
            inst.note_off(69);
            run(&mut inst, secs(0.3));
            x
        })
        .collect()
}

fn span(v: &[f64]) -> f64 {
    v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min)
}

/// Beats a second in two voices on one note: how often their sum's level
/// dips under half of its top, over ten seconds.
fn beats(x: &[f32]) -> f64 {
    let frame = secs(0.005);
    let level: Vec<f64> = x.chunks(frame).map(dsp::rms).collect();
    let top = level.iter().cloned().fold(0.0, f64::max);
    let mut dips = 0;
    let mut under = false;
    for &l in &level {
        if !under && l < 0.5 * top {
            dips += 1;
            under = true;
        } else if under && l > 0.7 * top {
            under = false;
        }
    }
    dips as f64 / (x.len() as f64 / FS)
}

pub fn run_section(r: &mut Report) {
    for (name, line) in [("0", ""), ("25%", "  analog 25%\n"), ("60%", "  analog 60%\n"), ("100%", "  analog 100%\n")] {
        let block = format!("analog {name}");
        let sine = format!("{line}  osc sine(110) as a\n  a > adsr(0.005, 0.05, 1.0, 0.02) as amp\n  amp > out");

        // The eight cards on one note, each read off its spectrum's peak.
        let notes = eight(&sine, 2.0);
        let hz: Vec<f64> = notes.iter().map(|x| Spectrum::of(x).max_in(A4 - 30.0, A4 + 30.0).1).collect();
        let cents: Vec<f64> = hz.iter().map(|f| dsp::cents(f / A4)).collect();
        r.info(&block, "eight voices on A4: widest pair", span(&cents), "cents", "36 at 100%, less the drift");
        r.info(
            &block,
            "the same: furthest voice from the note",
            cents.iter().fold(0.0f64, |m, c| m.max(c.abs())),
            "cents",
            "18 at 100%, and the drift",
        );
        let levels: Vec<f64> = notes.iter().map(|x| db(dsp::rms(&x[secs(0.2)..]))).collect();
        r.info(&block, "the same: loudest against quietest voice", span(&levels), "dB", "");

        // A filter rung by a click: where each card's rings.
        let ring = format!(
            "{line}  noise as n\n  n > adsr(0.001, 0.003, 0.0, 0.003) as click\n  click > svf(1000hz, 1.12) as f\n  f > out"
        );
        let at: Vec<f64> = eight(&ring, 0.4)
            .iter()
            .map(|x| 100.0 * (Spectrum::of(&x[secs(0.02)..]).max_in(800.0, 1250.0).1 / 1000.0 - 1.0))
            .collect();
        r.info(&block, "eight filters at 1 kHz: widest pair", span(&at), "%", "16 at 100%, and the walk");

        // Around one held note: what stands 8 to 60 Hz either side of it.
        let mut inst = Instrument::new(crate::graph(&sine).unwrap());
        inst.note_on(69, 1.0);
        let x = run(&mut inst, secs(4.0));
        let s = Spectrum::of(&x);
        let fund = s.max_in(A4 - 30.0, A4 + 30.0);
        let skirt = s.max_in(fund.1 - 60.0, fund.1 - 8.0).0.max(s.max_in(fund.1 + 8.0, fund.1 + 60.0).0);
        r.info(&block, "a held A4: strongest line 8 to 60 Hz from it", db(skirt / fund.0), "dBc", "noise if over -40");

        // Two voices on one note.
        let mut inst = Instrument::new(crate::graph(&sine).unwrap());
        inst.note_on(69, 1.0);
        inst.note_on(69, 1.0);
        let x = run(&mut inst, secs(10.0));
        r.info(&block, "two voices on A4: beats", beats(&x[secs(0.1)..]), "Hz", "0 is one voice twice");
        let frame = secs(0.05);
        let level: Vec<f64> = x[secs(0.1)..].chunks(frame).map(dsp::rms).collect();
        let swing =
            db(level.iter().cloned().fold(0.0, f64::max) / level.iter().cloned().fold(f64::MAX, f64::min).max(1e-9));
        r.info(&block, "the same: how far their sum's level swings", swing, "dB", "");
    }
}

/// What `analog` costs: the same eight voices with it off and on.
pub fn cpu(r: &mut Report) {
    let env = "adsr(0.005, 0.1, 1.0, 0.3) as amp\n  amp > out";
    let graphs = [
        ("saw > lowpass", format!("  osc saw as src\n  src > lowpass(1200, 0.3) as f\n  f > {env}")),
        ("saw > ladder", format!("  osc saw as src\n  src > ladder(1200, 0.3) as f\n  f > {env}")),
        (
            "saw + pulse > svf",
            format!("  osc saw as a\n  osc pulse(width=0.4, pitch=0.1) as b\n  a > mix\n  b > mix\n  mix > svf(1200, 0.3) as f\n  f > {env}"),
        ),
    ];
    for (name, body) in graphs {
        for (setting, line) in [("0", "  analog 0\n"), ("50%", "  analog 50%\n")] {
            let template = crate::graph(&format!("{line}{body}")).unwrap();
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
            r.info("cpu", &format!("{name}, analog {setting}: a voice, a sample"), per, "ns", "this machine");
        }
    }
    for (setting, a) in [("0", 0.0f32), ("50%", 0.5)] {
        let n = secs(10.0);
        let mut best = f64::MAX;
        for _ in 0..5 {
            let mut m = KeysModule::new();
            m.set_param(KeysParam::Analog, a);
            for v in 0..MAX_VOICES as u8 {
                m.note_on(45 + v * 5, 1.0);
            }
            let (mut l, mut rr) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
            let started = std::time::Instant::now();
            for _ in 0..n / BLOCK_SIZE {
                m.process_block_stereo(&mut l, &mut rr);
                std::hint::black_box(&l);
            }
            best = best.min(started.elapsed().as_secs_f64());
        }
        let per = best * 1e9 / (n as f64 * MAX_VOICES as f64);
        r.info("cpu", &format!("keys, analog {setting}: a voice, a sample"), per, "ns", "this machine");
    }
}
