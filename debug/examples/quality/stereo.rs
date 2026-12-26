//! Width born in the voice: how wide `spread` and `pan` make an instrument,
//! what they do to its mono sum, and what they cost.

use crate::dsp::{self, db};
use crate::{secs, Report};
use tatum_core::graph::voice::Instrument;
use tatum_core::{BLOCK_SIZE, MAX_VOICES};

/// A minor ninth from A3: every note over the floor the side leaves through.
const CHORD: [u8; 5] = [57, 60, 64, 67, 71];

fn render(body: &str, notes: &[u8], samples: usize) -> (Vec<f32>, Vec<f32>) {
    let template = crate::graph(body).unwrap_or_else(|e| panic!("{body}\n{e}"));
    let stereo = template.stereo;
    let mut inst = Instrument::new(template);
    for &n in notes {
        inst.note_on(n, 0.9);
    }
    let (mut l, mut r) = (Vec::with_capacity(samples), Vec::with_capacity(samples));
    let (mut bl, mut br) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    while l.len() < samples {
        let n = (samples - l.len()).min(BLOCK_SIZE);
        if stereo {
            inst.process_block_stereo(&mut bl[..n], &mut br[..n]);
        } else {
            inst.process_block(&mut bl[..n]);
            br[..n].copy_from_slice(&bl[..n]);
        }
        l.extend_from_slice(&bl[..n]);
        r.extend_from_slice(&br[..n]);
    }
    (l, r)
}

fn mid(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect()
}

fn side(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (b - a)).collect()
}

/// Side against mid, the correlation over the whole and in its worst tenth
/// of a second, and the mono sum against `was`: its level, and how far it is
/// from being the same samples.
fn rows(r: &mut Report, block: &str, what: &str, (l, rr): &(Vec<f32>, Vec<f32>), was: &[f32]) {
    let from = secs(0.5);
    let (l, rr) = (&l[from..], &rr[from..]);
    let (m, s) = (mid(l, rr), side(l, rr));
    r.info(block, &format!("{what}: side against mid"), db(dsp::rms(&s) / dsp::rms(&m)), "dB", "-240 is mono");
    r.info(block, &format!("{what}: correlation"), dsp::correlation(l, rr), "", "1 is mono");
    let n = secs(0.1);
    let worst = l.chunks(n).zip(rr.chunks(n)).map(|(a, b)| dsp::correlation(a, b)).fold(1.0, f64::min);
    r.over(block, &format!("{what}: correlation, worst tenth of a second"), worst, "", 0.0, -0.2);
    let was = &was[from..];
    r.within(
        block,
        &format!("{what}: mono sum against the mono instrument"),
        db(dsp::rms(&m) / dsp::rms(was)),
        "dB",
        0.5,
        1.5,
    );
    let off: Vec<f32> = m.iter().zip(was).map(|(a, b)| a - b).collect();
    r.info(
        block,
        &format!("{what}: what the mono sum is not the mono instrument by"),
        db(dsp::rms(&off) / dsp::rms(was)),
        "dB",
        "under -100: the same samples",
    );
}

pub fn run_section(r: &mut Report) {
    let saw =
        "  osc saw(110) as a\n  a > lowpass(2500hz, 0.2) as f\n  f > adsr(0.01, 0.2, 0.9, 0.3) as amp\n  amp > out";
    let n = secs(2.5);
    let was = render(saw, &CHORD, n).0;
    for spread in [0, 30, 60, 100] {
        let body = if spread == 0 { saw.to_string() } else { format!("  spread {spread}%\n{saw}") };
        rows(r, "stereo", &format!("a five-note chord, spread {spread}%"), &render(&body, &CHORD, n), &was);
    }
    let three = render(&format!("  spread 100%\n{saw}"), &CHORD[..3], n);
    rows(r, "stereo", "a triad, spread 100%", &three, &render(saw, &CHORD[..3], n).0);
    let one = render(&format!("  spread 100%\n{saw}"), &CHORD[..1], n);
    rows(r, "stereo", "one note, spread 100%", &one, &render(saw, &CHORD[..1], n).0);

    // Detuned partners left and right of the saw in tune.
    let cluster = |pan: f64| {
        format!("  osc saw(110) as a\n  osc saw(110, pitch=0.09, pan={}) as b\n  osc saw(110, pitch=-0.09, pan={pan}) as c\n  a > mix\n  b > mix\n  c > mix\n  mix > gain(0.3) as trim\n  trim > svf(900hz, 0.3) as filt\n  filt > adsr(0.05, 0.3, 0.9, 0.5) as amp\n  amp > out", -pan)
    };
    let was = render(&cluster(0.0), &[57, 64], n).0;
    rows(
        r,
        "stereo",
        "three saws a voice, the detuned pair at 70% left and right",
        &render(&cluster(0.7), &[57, 64], n),
        &was,
    );

    // A chord of any count is as loud on the left as on the right. One sine
    // a note, far over the floor, none a harmonic of another.
    let sine = "  osc sine(110) as a\n  a > adsr(0.01, 0.2, 1.0, 0.3) as amp\n  amp > out";
    for count in 2..=8u8 {
        let notes: Vec<u8> = (0..count).map(|i| 84 + 2 * i + i / 2).collect();
        let (l, rr) = render(&format!("  spread 60%\n{sine}"), &notes, secs(1.5));
        let (l, rr) = (&l[secs(0.5)..], &rr[secs(0.5)..]);
        r.within(
            "stereo",
            &format!("{count} equal notes held, spread 60%: right over left"),
            db(dsp::rms(rr) / dsp::rms(l)),
            "dB",
            0.1,
            0.3,
        );
    }

    // Under the floor little is put aside, and none of it on the other side.
    let panned = "  osc sine(110) as a\n  a > adsr(0.01, 0.2, 1.0, 0.3) as amp\n  amp > pan(1) as p\n  p > out";
    for hz in [40.0f32, 55.0, 60.0, 73.0, 80.0, 110.0, 120.0, 220.0, 440.0, 1760.0] {
        let note = 69.0 + 12.0 * (hz / 440.0).log2();
        let body = panned.replace("sine(110)", &format!("sine(110, pitch={})", note - note.round()));
        let (l, rr) = render(&body, &[note.round() as u8], secs(2.0));
        let (l, rr) = (&l[secs(1.0)..], &rr[secs(1.0)..]);
        let (mid, side) = (mid(l, rr), side(l, rr));
        r.info(
            "stereo",
            &format!("a sine at {hz} Hz panned all the way right: its side against its middle"),
            db(dsp::rms(&side) / dsp::rms(&mid)),
            "dB",
            "-3 at the 120 Hz floor, -9.5 at 60 Hz, -13.6 at 40 Hz",
        );
        r.over(
            "stereo",
            &format!("a sine at {hz} Hz panned all the way right: right over left"),
            db(dsp::rms(rr) / dsp::rms(l)),
            "dB",
            0.0,
            -0.2,
        );
    }
}

/// What a stereo voice costs against the same voice in mono.
pub fn cpu(r: &mut Report) {
    let env = "adsr(0.005, 0.1, 1.0, 0.3) as amp\n  amp > out";
    let five = |pan: &str| {
        format!("  osc saw as a\n  osc saw(pitch=0.09{pan}) as b\n  osc saw(pitch=-0.09) as c\n  osc saw(pitch=0.2) as e\n  osc saw(pitch=-0.2) as f\n  a > mix\n  b > mix\n  c > mix\n  e > mix\n  f > mix\n  mix > svf(900, 0.3) as filt\n  filt > {env}")
    };
    let graphs = [
        ("saw > lowpass", format!("  osc saw as src\n  src > lowpass(1200, 0.3) as f\n  f > {env}")),
        ("saw > lowpass, spread 60%", format!("  spread 60%\n  osc saw as src\n  src > lowpass(1200, 0.3) as f\n  f > {env}")),
        ("saw > lowpass > pan", format!("  osc saw as src\n  src > lowpass(1200, 0.3) as f\n  f > adsr(0.005, 0.1, 1.0, 0.3) as amp\n  amp > pan(0.3) as p\n  p > out")),
        ("five saws > svf", five("")),
        ("five saws > svf, one of them panned", five(", pan=0.5")),
        ("saw > ladder, spread 60%", format!("  spread 60%\n  osc saw as src\n  src > ladder(1200, 0.3) as f\n  f > {env}")),
        ("saw > pan > ladder", format!("  osc saw as src\n  src > pan(0.3) as p\n  p > ladder(1200, 0.3) as f\n  f > {env}")),
    ];
    for (name, body) in graphs {
        let template = crate::graph(&body).unwrap_or_else(|e| panic!("{body}\n{e}"));
        let n = secs(10.0);
        let mut best = f64::MAX;
        for _ in 0..5 {
            let mut inst = Instrument::new(template.clone());
            for v in 0..MAX_VOICES as u8 {
                inst.note_on(45 + v * 5, 1.0);
            }
            let (mut l, mut rr) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
            let started = std::time::Instant::now();
            for _ in 0..n / BLOCK_SIZE {
                if template.stereo {
                    inst.process_block_stereo(&mut l, &mut rr);
                } else {
                    inst.process_block(&mut l);
                }
                std::hint::black_box(&l);
            }
            best = best.min(started.elapsed().as_secs_f64());
        }
        let per = best * 1e9 / (n as f64 * MAX_VOICES as f64);
        r.info("cpu", &format!("{name}: a voice, a sample"), per, "ns", "this machine");
    }
}
