//! The bubbles of `sounds/liquid/bubbles.synth`, measured: how many pings a
//! second, how uneven the gaps between them, how long each rings and where
//! it is pitched. These are the numbers the sound was made to, read off a
//! record with a script and then off our render with the same script; this
//! is that script, so the numbers stay true of the sound as the engine and
//! the patch change. At the end, the bell of `sounds/liquid/glass.synth`:
//! the level and the decay of each of its partials.
//!
//! The measure: a short-time spectrum of the band the pings are in, each
//! bin against its own median over the whole render, so what stands still
//! is the floor. A frame is active when its loudest bin stands 12 dB over
//! that floor; a run of active frames whose peak does not jump four
//! semitones is one ping, if it lasts 40 ms. It merges pings that fall
//! under 40 ms apart, so it counts fewer than the dust fires and reads
//! their gaps as more even than they are (the dust's own gaps have a
//! spread equal to their mean, which `random_sources` measures).

use tatum_core::song_engine::SongEngine;
use tatum_core::SAMPLE_RATE;

/// A ping the measure found: when it starts and how long it lasts, in
/// seconds, the pitch it starts and ends on in Hz, and its level in dB.
struct Ping {
    at: f32,
    length: f32,
    from: f32,
    to: f32,
    level: f32,
}

/// The pings in `buf` between `fmin` and `fmax` Hz.
fn pings(buf: &[f32], fmin: f32, fmax: f32) -> Vec<Ping> {
    // A window of 1024 samples at 44.1 kHz, read every eighth of it, on a
    // grid four times as fine as the window alone gives.
    let seg = (1024.0 * SAMPLE_RATE / 44100.0).round() as usize;
    let (hop, fine) = (seg / 8, seg * 4);
    let window: Vec<f32> =
        (0..seg).map(|n| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * n as f32 / seg as f32).cos()).collect();
    let scale = 1.0 / window.iter().sum::<f32>();
    let bins: Vec<usize> =
        (0..fine / 2).filter(|&k| (fmin..=fmax).contains(&(k as f32 * SAMPLE_RATE / fine as f32))).collect();
    let tables: Vec<(Vec<f32>, Vec<f32>)> = bins
        .iter()
        .map(|&k| {
            let w = 2.0 * std::f64::consts::PI * k as f64 / fine as f64;
            (0..seg)
                .map(|n| (((w * n as f64).cos()) as f32 * window[n], ((w * n as f64).sin()) as f32 * window[n]))
                .unzip()
        })
        .collect();
    // Eight sums side by side, so the compiler can do them at once.
    let dot = |a: &[f32], b: &[f32]| {
        let mut acc = [0.0f32; 8];
        for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
            for i in 0..8 {
                acc[i] += x[i] * y[i];
            }
        }
        let tail = a.len() - a.len() % 8;
        acc.iter().sum::<f32>() + a[tail..].iter().zip(&b[tail..]).map(|(x, y)| x * y).sum::<f32>()
    };
    let frames = (buf.len() - seg) / hop + 1;
    // dB of every bin in every frame.
    let mut db = vec![vec![0.0f32; frames]; bins.len()];
    for f in 0..frames {
        let x = &buf[f * hop..f * hop + seg];
        for (b, (cos, sin)) in tables.iter().enumerate() {
            let (re, im) = (dot(x, cos), dot(x, sin));
            db[b][f] = 20.0 * ((re * re + im * im).sqrt() * scale + 1e-9).log10();
        }
    }
    let floor: Vec<f32> = db
        .iter()
        .map(|row| {
            let mut sorted = row.clone();
            sorted.sort_by(|a, b| a.total_cmp(b));
            let mid = sorted.len() / 2;
            if sorted.len() % 2 == 1 {
                sorted[mid]
            } else {
                0.5 * (sorted[mid - 1] + sorted[mid])
            }
        })
        .collect();
    // The bin that stands highest over its floor, frame by frame.
    let peak: Vec<(usize, f32)> = (0..frames)
        .map(|f| {
            (0..bins.len()).map(|b| (b, db[b][f] - floor[b])).fold((0, f32::MIN), |m, v| if v.1 > m.1 { v } else { m })
        })
        .collect();
    let hz = |f: usize| bins[peak[f].0] as f32 * SAMPLE_RATE / fine as f32;
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for f in (0..frames).filter(|&f| peak[f].1 > 12.0) {
        match runs.last_mut() {
            Some(run)
                if f - run[run.len() - 1] <= 2 && (12.0 * (hz(f) / hz(run[run.len() - 1])).log2()).abs() < 4.0 =>
            {
                run.push(f)
            }
            _ => runs.push(vec![f]),
        }
    }
    let dt = hop as f32 / SAMPLE_RATE;
    runs.iter()
        .map(|run| (run, (run[run.len() - 1] - run[0] + 1) as f32 * dt))
        .filter(|(_, length)| *length >= 0.04)
        .map(|(run, length)| Ping {
            at: (run[0] * hop + seg / 2) as f32 / SAMPLE_RATE,
            length,
            from: hz(run[0]),
            to: hz(run[run.len() - 1]),
            level: run.iter().map(|&f| db[peak[f].0][f]).fold(f32::MIN, f32::max),
        })
        .collect()
}

/// The 10th, 50th and 90th of a hundred, between neighbours in a straight line.
fn spread(values: &[f32]) -> [f32; 3] {
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    [0.1f32, 0.5, 0.9].map(|q| {
        let at = q * (v.len() - 1) as f32;
        let (i, part) = (at as usize, at.fract());
        v[i] + (v[(i + 1).min(v.len() - 1)] - v[i]) * part
    })
}

fn deviation(v: &[f32]) -> f32 {
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    (v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / v.len() as f32).sqrt()
}

fn within(what: &str, got: f32, want: f32, by: f32) {
    assert!((got - want).abs() <= by, "{what}: {got}, and the sound was made to {want} (give or take {by})");
}

/// 24 bars of one held D#3 at 108 BPM, as the kit plays it: 51 seconds of
/// it from the first. Beside each number, what the same measure reads on
/// the record the sound was made after (Spacetime Continuum, Sea Biscuit).
#[test]
fn the_bubbles_are_as_many_as_uneven_as_long_and_as_wide_as_measured() {
    let src = format!(
        "tempo 108\n{}\npattern stream {{ D#3 ..*15 }}\ntrack t {{ play stream using bubbles out > master }}\n",
        include_str!("../../sounds/liquid/bubbles.synth")
    );
    // As the file `tatum render` writes, which is what the script read:
    // brought to the level every song is, and in 16 bits. The last bit is
    // the floor the quiet bins of the spectrum sit on.
    let mut engine = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
    engine.set_output_gain(tatum_core::dsl::isolate::output_gain(&src).expect("the level of the song"));
    let out: Vec<f32> = engine.render(24).0.iter().map(|s| tatum_core::wav::sample_16(*s) as f32 / 32768.0).collect();
    let (from, to) = (SAMPLE_RATE as usize, (52.0 * SAMPLE_RATE) as usize);
    let found = pings(&out[from..to], 350.0, 1600.0);
    let rate = found.len() as f32 / 51.0;
    let gaps: Vec<f32> = found.windows(2).map(|w| w[1].at - w[0].at).collect();
    let cv = deviation(&gaps) / (gaps.iter().sum::<f32>() / gaps.len() as f32);
    let gap = spread(&gaps);
    let length = spread(&found.iter().map(|p| p.length * 1000.0).collect::<Vec<_>>());
    let start = spread(&found.iter().map(|p| p.from).collect::<Vec<_>>());
    let width = deviation(&found.iter().map(|p| 12.0 * p.from.log2()).collect::<Vec<_>>());
    let bends: Vec<f32> = found.iter().map(|p| 12.0 * (p.to / p.from).log2()).collect();
    let bend = spread(&bends);
    let falling = bends.iter().filter(|b| **b < -1.0).count() as f32 / bends.len() as f32;
    let rising = bends.iter().filter(|b| **b > 1.0).count() as f32 / bends.len() as f32;
    let levels = deviation(&found.iter().map(|p| p.level).collect::<Vec<_>>());
    // How far the onsets keep to the sixteenths of 108 BPM: 1 on the grid,
    // 0 anywhere at all.
    let sixteenth = 60.0 / 108.0 / 4.0;
    let (re, im) = found.iter().fold((0.0f32, 0.0f32), |(re, im), p| {
        let phase = 2.0 * std::f32::consts::PI * (p.at + 1.0) / sixteenth;
        (re + phase.cos(), im + phase.sin())
    });
    let lock = (re * re + im * im).sqrt() / found.len() as f32;
    println!(
        "{rate:.2}/s; gaps {:.3}/{:.3}/{:.3} s, CV {cv:.2}; lock {lock:.2}; length {:.0}/{:.0}/{:.0} ms; \
         start {:.0}/{:.0}/{:.0} Hz, {width:.1} st; bend {:.1}/{:.1}/{:.1} st, {:.0}% falling, {:.0}% rising; levels {levels:.1} dB",
        gap[0], gap[1], gap[2], length[0], length[1], length[2], start[0], start[1], start[2], bend[0], bend[1], bend[2],
        100.0 * falling, 100.0 * rising
    );
    // Off 44.1 kHz the dust draws its gaps in other samples and the stream
    // is another one from the same law, so the numbers are held less tightly.
    let loose = if SAMPLE_RATE == 44100.0 { 1.0 } else { 2.5 };
    // The record: 5.4 pings a second.
    within("pings a second", rate, RATE, 0.25 * loose);
    // The record: gaps of 0.06 / 0.13 / 0.36 s, their spread 0.8 to 1.0 of their mean.
    within("the shortest gaps, s", gap[0], GAP[0], 0.01 * loose);
    within("the middle gap, s", gap[1], GAP[1], 0.015 * loose);
    within("the longest gaps, s", gap[2], GAP[2], 0.04 * loose);
    within("the spread of the gaps over their mean", cv, CV, 0.05 * loose);
    // The record: 0.08 to 0.18 on the grid, where its hats are at 0.86.
    assert!(lock < 0.2, "the pings keep to the sixteenths: {lock}");
    // The record: 41 / 67 / 145 ms.
    within("the shortest pings, ms", length[0], LENGTH[0], 5.0 * loose);
    within("the middle ping, ms", length[1], LENGTH[1], 6.0 * loose);
    within("the longest pings, ms", length[2], LENGTH[2], 15.0 * loose);
    // The record: 463 / 1034 / 1507 Hz, 8.4 semitones of deviation.
    within("the lowest starts, Hz", start[0], START[0], 45.0 * loose);
    within("the middle start, Hz", start[1], START[1], 60.0 * loose);
    within("the highest starts, Hz", start[2], START[2], 60.0 * loose);
    within("the width of the starts, semitones", width, WIDTH, 0.5 * loose);
    // The record: -3.1 / 0 / +2.9 st from start to end; 20 to 35% fall and
    // 18 to 20% rise by over a semitone. (The measure reads a bend into the
    // edge of an impulse too: this is what it reads, not proof of the bend.)
    within("the deepest falls, st", bend[0], BEND[0], 0.6 * loose);
    within("the middle bend, st", bend[1], BEND[1], 0.3 * loose);
    within("the highest rises, st", bend[2], BEND[2], 0.6 * loose);
    within("the share that falls", falling, FALLING, 0.06 * loose);
    within("the share that rises", rising, RISING, 0.06 * loose);
    // The record: 4.3 to 4.6 dB.
    within("the deviation of the levels, dB", levels, LEVELS, 0.5 * loose);
    // Nothing sounds between the pings but their tails: half of all 10 ms
    // stretches are 70 dB or more under the loudest (the 99th of a hundred).
    // A layer held under them (the second version's saw read 19 dB under)
    // fails here.
    let n = (0.01 * SAMPLE_RATE) as usize;
    let frames: Vec<f32> = out[from..to]
        .chunks_exact(n)
        .map(|c| 10.0 * (c.iter().map(|v| v * v).sum::<f32>() / n as f32 + 1e-14).log10())
        .collect();
    let [_, middle, _] = spread(&frames);
    let mut sorted = frames.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let loud = sorted[(0.99 * (sorted.len() - 1) as f32) as usize];
    assert!(middle < loud - 60.0, "between the pings: the middle 10 ms is {:.1} dB under the loudest", loud - middle);
}

// What the measure reads on the bubbles, and the "now" column of the table
// in the pull request that brought them. The first bubbles were a filter
// struck by impulses and read 5.55 a second, gaps of 0.06 / 0.13 / 0.35 s
// spread 0.81, 46 / 73 / 130 ms, 560 / 1023 / 1561 Hz over 7.3 st, bends of
// -3.5 / 0 / +3.0 st with 31% falling and 30% rising, levels 5.1 dB apart.
// The second were swells of a resonance over a held saw (5.37 a second,
// CV 0.92, 46 / 67 / 118 ms, 538 / 1012 / 1475 Hz over 6.6 st, levels
// 5.7 dB), with the saw sounding between them. The third were struck
// again, by an impulse rounded into a few milliseconds of tone and rung
// through two narrow resonances in a row (5.55 a second, gaps of 0.058 /
// 0.138 / 0.357 s, 55 / 84 / 164 ms, 441 / 947 / 1572 Hz over 8.3 st,
// bends up to +5.0 st, levels 4.4 dB apart), and were heard as squashed
// and dull. These ring one resonance, a little wider, struck through a
// lowpass at 1100 Hz instead of 400: each ring is shorter again (52 / 75 /
// 128 ms), and the measure reads their starts in a narrower spread (506 /
// 937 / 1464 Hz over 7.4 st), smaller rises (+2.8 st) and levels closer
// together (3.0 dB) than the two resonances gave.
const RATE: f32 = 5.63;
const GAP: [f32; 3] = [0.055, 0.138, 0.338];
const CV: f32 = 0.79;
const LENGTH: [f32; 3] = [52.0, 75.0, 128.0];
const START: [f32; 3] = [506.0, 937.0, 1464.0];
const WIDTH: f32 = 7.4;
const BEND: [f32; 3] = [-2.6, 0.0, 2.8];
const FALLING: f32 = 0.25;
const RISING: f32 = 0.30;
const LEVELS: f32 = 3.0;

/// The level in dB of `f` Hz in `buf` over a Hann window of 4096 samples
/// (at 44.1 kHz) from `at` seconds.
fn level_at(buf: &[f32], f: f32, at: f32) -> f32 {
    let n = (4096.0 * SAMPLE_RATE / 44100.0) as usize;
    let start = (at * SAMPLE_RATE) as usize;
    let w = 2.0 * std::f64::consts::PI * f as f64 / SAMPLE_RATE as f64;
    let (mut re, mut im, mut sum) = (0.0f64, 0.0f64, 0.0f64);
    for (i, x) in buf[start..start + n].iter().enumerate() {
        let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
        re += *x as f64 * hann * (w * i as f64).cos();
        im += *x as f64 * hann * (w * i as f64).sin();
        sum += hann;
    }
    (20.0 * ((re * re + im * im).sqrt() / sum + 1e-12).log10()) as f32
}

/// `sounds/liquid/glass.synth` struck once on G#4: the partials of a church
/// bell on the note, each as loud against the nominal and as long as the
/// sound was made to, the top dying first. The level is read 50 ms after
/// the strike and again 1 s later (0.2 s for the two fast ones), and the
/// fall between the two given as the time to 60 dB down.
#[test]
fn the_bell_is_struck_on_its_partials_and_its_top_dies_first() {
    let src = format!(
        "tempo 108\n{}\npattern p {{ G#4 ..*15 -*48 }}\ntrack t {{ play p using glass out > master }}\n",
        include_str!("../../sounds/liquid/glass.synth")
    );
    let mut engine = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}"));
    let (out, _) = engine.render(4);
    let note = 415.305f32;
    // Ratio to the note, dB against the nominal read from 50 ms in (a window
    // 93 ms long, so the fast ones read under their peak), T60 in s.
    let partials = [
        ("hum", 0.5f32, -5.2f32, 9.0f32),
        ("note", 1.0, -4.0, 6.0),
        ("tierce, a minor third", 1.1892, -7.8, 4.5),
        ("nominal", 2.0, 0.0, 4.0),
        ("twelfth", 2.9966, -10.0, 1.6),
        ("a fourth two octaves up", 5.3394, -25.5, 0.4),
    ];
    let nominal = level_at(&out, 2.0 * note, 0.05);
    let mut last = f32::MAX;
    for (name, ratio, db, t60) in partials {
        let f = note * ratio;
        let first = level_at(&out, f, 0.05);
        let span = if t60 > 1.0 { 1.0 } else { 0.2 };
        let fall = first - level_at(&out, f, 0.05 + span);
        let measured = 60.0 * span / fall;
        println!("{name}: {f:.1} Hz, {:+.1} dB, T60 {measured:.2} s", first - nominal);
        within(&format!("{name}, dB against the nominal"), first - nominal, db, 1.0);
        within(&format!("{name}, seconds to 60 dB down"), measured, t60, 0.1 * t60);
        // From the hum up, each partial dies no slower than the one under it.
        assert!(measured <= last * 1.01, "{name} rings {measured} s, longer than the partial under it ({last} s)");
        last = measured;
    }
}
