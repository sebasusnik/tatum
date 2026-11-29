//! The reverbs, from their impulse responses: the send (`reverb size=`,
//! eight combs and four allpasses a side), the hall the send can be instead
//! (`reverb type=hall`: a diffuser into a feedback delay network) and the
//! `reverb()` node (a plate after Dattorro).

use crate::dsp::{self, db, FS, NYQ};
use crate::{secs, Report};
use tatum_core::effects::hall::Hall;
use tatum_core::effects::reverb::{DattorroReverb, Reverb};
use tatum_core::SAMPLE_RATE;

/// The wet signal for an impulse struck after `wait` samples of silence.
fn send(size: f32, damp: f32, wait: usize, n: usize) -> (Vec<f32>, Vec<f32>) {
    let mut rv = Reverb::new(SAMPLE_RATE);
    rv.set_room_size(size);
    rv.set_damping(damp);
    for _ in 0..wait {
        rv.process_stereo_in_wet(0.0, 0.0);
    }
    (0..n).map(|i| rv.process_stereo_in_wet(if i == 0 { 1.0 } else { 0.0 }, if i == 0 { 1.0 } else { 0.0 })).unzip()
}

fn hall(size: f32, damp: f32, wait: usize, n: usize) -> (Vec<f32>, Vec<f32>) {
    hall_with(size, damp, tatum_core::effects::hall::DEFAULT_MOD, wait, n)
}

fn hall_with(size: f32, damp: f32, depth: f32, wait: usize, n: usize) -> (Vec<f32>, Vec<f32>) {
    let mut rv = Hall::new();
    rv.set_mod(depth);
    rv.set_room_size(size);
    rv.set_damping(damp);
    for _ in 0..wait {
        rv.process(0.0, 0.0);
    }
    (0..n).map(|i| rv.process(if i == 0 { 1.0 } else { 0.0 }, if i == 0 { 1.0 } else { 0.0 })).unzip()
}

fn plate(size: f32, wait: usize, n: usize) -> (Vec<f32>, Vec<f32>) {
    let mut rv = DattorroReverb::new(SAMPLE_RATE);
    rv.set_room_size(size);
    rv.set_mix(1.0);
    for _ in 0..wait {
        rv.process_stereo_in(0.0, 0.0);
    }
    (0..n).map(|i| rv.process_stereo_in(if i == 0 { 1.0 } else { 0.0 }, if i == 0 { 1.0 } else { 0.0 })).unzip()
}

/// How far the strongest line of the late tail stands over the lines around
/// it (the median a sixth of an octave either side), and where. Noise
/// decaying evenly shows about 10 dB; a tail that rings on a few notes
/// shows them here.
fn ringing(tail: &[f32]) -> (f64, f64) {
    let s = dsp::Spectrum::of(tail);
    let (a, b) = (s.bin(150.0), s.bin(6000f64.min(0.6 * NYQ)));
    let mut best = (0.0f64, 0.0f64);
    let mut around = Vec::new();
    for k in a..=b {
        let (lo, hi) = ((k as f64 / 1.122) as usize, ((k as f64 * 1.122) as usize).min(s.mag.len() - 1));
        around.clear();
        around.extend_from_slice(&s.mag[lo..=hi]);
        around.sort_by(|x, y| x.partial_cmp(y).unwrap());
        let median = around[around.len() / 2].max(1e-30);
        let over = db(s.mag[k] / median);
        if over > best.0 {
            best = (over, s.hz(k));
        }
    }
    best
}

fn measure(r: &mut Report, name: &str, l: &[f32], rr: &[f32], again: &[f32]) {
    let top = dsp::peak(l);
    let onset = l.iter().position(|&v| (v as f64).abs() > 1e-3 * top).unwrap_or(0);
    r.under(name, "silence before the first sound", onset as f64 / FS * 1000.0, "ms", 15.0, 40.0);
    // Where the reverb is loudest (5 ms windows): a tail that begins on the
    // sound, or a slap after it.
    let w = secs(0.005);
    let loudest = (0..secs(0.4) / w)
        .map(|k| (k, l[k * w..(k + 1) * w].iter().map(|&v| v as f64 * v as f64).sum::<f64>()))
        .fold((0, 0.0), |best, x| if x.1 > best.1 { x } else { best });
    r.under(name, "when it is loudest, after the sound", (loudest.0 as f64 + 0.5) * 5.0, "ms", 40.0, 70.0);

    // Decay per octave band.
    let band = |hz: f64| dsp::t60(&dsp::octave_band(l, hz)).unwrap_or(f64::NAN);
    let mid = band(1000.0);
    for hz in [125.0, 500.0, 2000.0, 8000.0] {
        if hz < 0.7 * NYQ {
            r.info(name, &format!("decay time in the {hz:.0} Hz octave"), band(hz), "s", "");
        }
    }
    r.between(name, "decay at 125 Hz over decay at 1 kHz", band(125.0) / mid, "x", (0.9, 1.4), (0.7, 1.8));
    if 4000.0 < 0.7 * NYQ {
        r.info(name, "decay at 4 kHz over decay at 1 kHz", band(4000.0) / mid, "x", "0.4-0.8: air absorbs");
    }

    // Echo density.
    r.over(name, "echo density 30 ms in (1 = noise)", dsp::echo_density(l, onset + secs(0.03)), "", 0.7, 0.4);
    r.over(name, "echo density 100 ms in", dsp::echo_density(l, onset + secs(0.1)), "", 0.9, 0.7);
    let mixed = (0..400).map(|i| onset + secs(0.01) + i * secs(0.005)).find(|&at| dsp::echo_density(l, at) >= 0.9);
    r.under(
        name,
        "time until the echoes are as dense as noise",
        mixed.map_or(f64::NAN, |at| (at - onset) as f64 / FS * 1000.0),
        "ms",
        80.0,
        200.0,
    );

    // The late tail: its spectrum, and left against right.
    let from = onset + secs(0.3);
    let tail_l = &l[from..from + (1 << 15)];
    let (over, hz) = ringing(tail_l);
    r.under(name, "late tail: strongest line over those around it", over, "dB", 13.0, 17.0);
    r.info(name, "late tail: where that line is", hz, "Hz", "");
    let (a, b) = (onset + secs(0.05), onset + secs(1.5));
    r.within(name, "tail: left against right (correlation)", dsp::correlation(&l[a..b], &rr[a..b]), "", 0.2, 0.5);
    let (ll, lr): (Vec<f32>, Vec<f32>) = (
        dsp::octave_band(&l[a..b], 125.0).iter().map(|&v| v as f32).collect(),
        dsp::octave_band(&rr[a..b], 125.0).iter().map(|&v| v as f32).collect(),
    );
    r.within(name, "tail around 125 Hz: left against right", dsp::correlation(&ll, &lr), "", 0.3, 0.6);

    // Is the tank moving? The same impulse struck 1.37 s later, against this
    // one: a tank that stands still answers the same both times.
    let n = secs(1.0).min(again.len() - a);
    r.under(
        name,
        "the same hit 1.4 s later: how alike the two tails are",
        dsp::correlation(&l[a..a + n], &again[a..a + n]),
        "",
        0.9,
        0.99,
    );

    // The same, of the tail alone: the first reflections of a room do not
    // move, its tail does.
    let late = onset + secs(0.3);
    let n = secs(1.0).min(again.len() - late);
    r.under(
        name,
        "the same hit 1.4 s later: how alike from 0.3 s on",
        dsp::correlation(&l[late..late + n], &again[late..late + n]),
        "",
        0.9,
        0.99,
    );

    // Level and balance.
    let e = |hz: f64| (dsp::octave_band(l, hz).iter().map(|v| v * v).sum::<f64>()).sqrt();
    r.info(
        name,
        "energy in the 63 Hz octave against the 1 kHz one",
        db(e(63.0) / e(1000.0)),
        "dB",
        "-3 flat; no low cut inside",
    );
    r.info(name, "wet level for noise in", db((l.iter().map(|&v| v as f64 * v as f64).sum::<f64>()).sqrt()), "dB", "");
}

pub fn run(r: &mut Report) {
    let n = secs(10.0);
    for (name, size, damp) in [
        ("send reverb, size 0.3 damp 0.6 (default)", 0.3, 0.6),
        ("send reverb, size 0.65 damp 0.55 (liquid kit)", 0.65, 0.55),
        ("send reverb, size 0.88 damp 0.5 (dub techno)", 0.88, 0.5),
    ] {
        let (l, rr) = send(size, damp, 0, n);
        let (again, _) = send(size, damp, secs(1.37), secs(3.0));
        measure(r, name, &l, &rr, &again);
    }
    for (name, size, damp) in [
        ("hall, size 0.3 damp 0.6 (default)", 0.3, 0.6),
        ("hall, size 0.65 damp 0.55 (liquid kit)", 0.65, 0.55),
        ("hall, size 0.88 damp 0.5 (dub techno)", 0.88, 0.5),
    ] {
        let (l, rr) = hall(size, damp, 0, n);
        let (again, _) = hall(size, damp, secs(1.37), secs(3.0));
        measure(r, name, &l, &rr, &again);
    }
    // What `mod` does to the hall's tail.
    for depth in [0.0, 0.3, 0.6, 1.0] {
        let name = "hall, size 0.65 damp 0.55";
        let (l, _) = hall_with(0.65, 0.55, depth, 0, n);
        let (again, _) = hall_with(0.65, 0.55, depth, secs(1.37), secs(3.0));
        let from = secs(0.3);
        let (over, _) = ringing(&l[from..from + (1 << 15)]);
        r.info(
            name,
            &format!("mod {depth}: late tail, strongest line over those around it"),
            over,
            "dB",
            "noise shows 10",
        );
        let m = secs(1.0);
        r.info(
            name,
            &format!("mod {depth}: the same hit 1.4 s later, how alike from 0.3 s on"),
            dsp::correlation(&l[from..from + m], &again[from..from + m]),
            "",
            "1 = it stands still",
        );
        r.info(
            name,
            &format!("mod {depth}: decay time in the 2000 Hz octave"),
            dsp::t60(&dsp::octave_band(&l, 2000.0)).unwrap_or(f64::NAN),
            "s",
            "",
        );
    }
    // Decay against `size`, the classic send and the hall side by side: the
    // hall follows the classic reverb's law, so a song keeps its length.
    for size in [0.1f32, 0.3, 0.5, 0.7, 0.9] {
        let band = |x: &[f32], hz: f64| dsp::t60(&dsp::octave_band(x, hz)).unwrap_or(f64::NAN);
        let (classic, _) = send(size, 0.6, 0, secs(12.0));
        let (new, _) = hall(size, 0.6, 0, secs(12.0));
        let promised = tatum_core::effects::hall::decay_seconds(size) as f64;
        r.info(
            "decay against size (damp 0.6)",
            &format!("size {size}: classic, 500 Hz octave"),
            band(&classic, 500.0),
            "s",
            "",
        );
        r.between(
            "decay against size (damp 0.6)",
            &format!("size {size}: hall, 500 Hz octave, against the {promised:.2} s promised"),
            band(&new, 500.0) / promised,
            "x",
            (0.9, 1.1),
            (0.8, 1.25),
        );
        r.info(
            "decay against size (damp 0.6)",
            &format!("size {size}: hall, 500 Hz octave"),
            band(&new, 500.0),
            "s",
            "",
        );
        if 4000.0 < 0.7 * NYQ {
            r.info(
                "decay against size (damp 0.6)",
                &format!("size {size}: classic, 4 kHz octave"),
                band(&classic, 4000.0),
                "s",
                "",
            );
            r.info(
                "decay against size (damp 0.6)",
                &format!("size {size}: hall, 4 kHz octave"),
                band(&new, 4000.0),
                "s",
                "",
            );
        }
    }
    for (name, size) in [("reverb() node, size 0.5 (default)", 0.5), ("reverb() node, size 0.9", 0.9)] {
        let (l, rr) = plate(size, 0, n);
        let (again, _) = plate(size, secs(1.37), secs(3.0));
        measure(r, name, &l, &rr, &again);
    }
    r.info("reverb() node", "arguments it takes", 1.0, "", "size only: no damp, no predelay");
}

/// What a sample of each reverb costs: noise through it, the best of five.
pub fn cpu(r: &mut Report) {
    let x = dsp::noise(secs(5.0), 21);
    let mut time = |name: &str, f: &mut dyn FnMut(f32) -> (f32, f32)| {
        let mut best = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let mut sum = 0.0f32;
            for &v in &x {
                let (l, rr) = f(v);
                sum += l + rr;
            }
            std::hint::black_box(sum);
            best = best.min(t.elapsed().as_secs_f64());
        }
        r.info("cpu", &format!("{name}: a sample"), best * 1e9 / x.len() as f64, "ns", "this machine");
    };
    let mut classic = Reverb::new(SAMPLE_RATE);
    classic.set_room_size(0.65);
    time("send reverb, classic", &mut |v| classic.process_stereo_in_wet(v, v));
    let mut new = Hall::new();
    new.set_room_size(0.65);
    time("send reverb, hall", &mut |v| new.process(v, v));
    let mut plate = DattorroReverb::new(SAMPLE_RATE);
    plate.set_mix(1.0);
    time("reverb() node", &mut |v| plate.process_stereo_in(v, v));
    // The tail in silence: where numbers too small to matter would cost.
    let mut quiet = Hall::new();
    quiet.process(1.0, 1.0);
    time("send reverb, hall, after its tail has ended", &mut |_| quiet.process(0.0, 0.0));
}
