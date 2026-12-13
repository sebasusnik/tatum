//! The whole tool over a few hundred small, odd files: whatever it reads,
//! it does not fall over, in a build that checks every index.

use super::*;
use crate::wav::Audio;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n.max(1)
    }

    /// -1..1.
    fn unit(&mut self) -> f32 {
        self.next() as f32 / 1_073_741_824.0 - 1.0
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u32) as usize]
    }
}

/// One file: what it holds and how long, from the case's own number.
fn file(rng: &mut Rng, case: u32, rate: u32) -> (Vec<f32>, Vec<f32>, &'static str) {
    let lengths = [1usize, 2, 3, 7, 64, 127, 1024, 4096, 8191, 8821, 9000, 12_345, 16_000, 22_050, 30_000, 40_000];
    // The first cases walk the lengths and kinds in order; the rest draw.
    // Kept under a second at the engine's rate: a build that checks every
    // index is slow.
    let len = if case < 160 { lengths[(case % 16) as usize] } else { 1 + rng.below(30_000) as usize };
    let len = (len as u64 * rate as u64 / SR as u64).max(1) as usize;
    let kind = if case < 160 { case / 16 } else { rng.below(10) };
    let amp = rng.pick(&[1.0f32, 0.9, 0.25, 1e-4]);
    let period = 2 + rng.below(900) as usize;
    let hz = 20.0 + rng.below(12_000) as f32;
    let mut noise = Rng(case as u64 * 7 + 1);
    let (name, left): (&'static str, Vec<f32>) = match kind {
        0 => ("silence", vec![0.0; len]),
        1 => ("dc", vec![amp; len]),
        2 => ("square", (0..len).map(|i| if (i / (period / 2).max(1)) % 2 == 0 { amp } else { -amp }).collect()),
        3 => ("noise", (0..len).map(|_| amp * noise.unit()).collect()),
        4 => (
            "sine to the last sample",
            (0..len).map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / SR).sin()).collect(),
        ),
        5 => ("impulses", (0..len).map(|i| if i % period == 0 { amp } else { 0.0 }).collect()),
        6 => {
            // Pings wherever they fall, the last one cut by the end.
            let mut x = vec![0.0f32; len];
            for _ in 0..1 + rng.below(6) {
                let (at, f, tau) =
                    (rng.below(len as u32) as usize, 40.0 + rng.below(9000) as f32, 1.0 + rng.below(200) as f32);
                for (i, v) in x[at..].iter_mut().enumerate() {
                    let t = i as f32 / SR;
                    *v += amp * (-t * 1000.0 / tau).exp() * (std::f32::consts::TAU * f * t).sin();
                }
            }
            ("pings", x)
        }
        7 => {
            // A swell that is loudest at the last sample.
            (
                "swell",
                (0..len)
                    .map(|i| amp * (i as f32 / len as f32).powi(3) * (std::f32::consts::TAU * hz * i as f32 / SR).sin())
                    .collect(),
            )
        }
        8 => {
            // Noise in bursts over a tone.
            (
                "bursts over a tone",
                (0..len)
                    .map(|i| {
                        let tone = 0.1 * amp * (std::f32::consts::TAU * hz * i as f32 / SR).sin();
                        tone + if (i / period.max(50)) % 4 == 0 { amp * noise.unit() } else { 0.0 }
                    })
                    .collect(),
            )
        }
        _ => {
            // A glide that leaves the file.
            let mut phase = 0.0f32;
            (
                "glide",
                (0..len)
                    .map(|i| {
                        phase = (phase + hz * (1.0 + 8.0 * i as f32 / len as f32) / SR).fract();
                        amp * (std::f32::consts::TAU * phase).sin()
                    })
                    .collect(),
            )
        }
    };
    let right = match rng.below(4) {
        0 => left.iter().map(|v| -v).collect(),
        1 => left.iter().map(|v| 0.3 * v + 0.1 * amp * noise.unit()).collect(),
        _ => left.clone(),
    };
    (left, right, name)
}

fn options(rng: &mut Rng, case: u32) -> Options {
    let top = SR / 2.0;
    let bands: [Option<(f32, f32)>; 9] = [
        None,
        Some((20.0, 30.0)),
        Some((15.0, 15.8)),
        Some((15.0, top)),
        Some((0.94 * top, top)),
        Some((1000.0, 1050.5)),
        Some((40.0, 43.0)),
        Some((top / 2.0, top / 2.0 * 1.051)),
        Some((30.0 + rng.below(8000) as f32, 9000.0 + rng.below(12_000) as f32)),
    ];
    Options {
        band: bands[(case % 9) as usize],
        min_gap_ms: rng.pick(&[30.0, 1.0, 0.0, 500.0]),
        threshold_db: rng.pick(&[24.0, 6.0, 0.0, 40.0]),
        sustained: case % 2 == 0,
        first: rng.pick(&[12, 0, 1]),
    }
}

/// Everything the command does with a file, and with two.
fn whole_tool(left: Vec<f32>, right: Vec<f32>, rate: u32, opts: &Options, other: Option<&Report>) -> Option<Report> {
    let audio = Audio { left: left.clone(), right: right.clone(), rate };
    let read = analyze(&audio, None, None, opts).ok();
    // What is too short for the command is still measured when handed over
    // at the engine's rate: nothing in there may index past its end.
    let r = match read {
        Some(r) => r,
        None if rate == SR as u32 => measure(left, right, opts, true),
        None => return None,
    };
    let text = report::describe(&r, "f.wav", opts.first);
    let json = report::json(&r, "f.wav");
    assert!(!text.contains("NaN") && !json.contains("NaN") && !json.contains("inf"), "{json}");
    let _ = draw::sheet(&r, "f.wav", None, 6);
    if let Some(o) = other {
        let _ = report::against(o, &r, "o.wav", "f.wav");
        let j = report::json_against(&r, o, "f.wav", "o.wav");
        assert!(!j.contains("NaN") && !j.contains("inf"), "{j}");
        let _ = draw::sheet(o, "o.wav", Some((&r, "f.wav")), 3);
    }
    Some(r)
}

/// Cases `from..to` of the 320; what fell over, and how many were read.
fn cases(from: u32, to: u32) {
    let mut rng = Rng(81 + from as u64);
    let mut fell: Vec<String> = Vec::new();
    let mut last: Option<Report> = None;
    let mut read = 0;
    for case in from..to {
        let rate = [44_100u32, 48_000, 22_050, 8_000][(case % 4) as usize];
        let rate = if case % 3 == 0 { SR as u32 } else { rate };
        let (left, right, name) = file(&mut rng, case, rate);
        let opts = options(&mut rng, case);
        let what = format!("case {case}: {name}, {} samples at {rate} Hz, {opts:?}", left.len());
        let before = last.take();
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            whole_tool(left, right, rate, &opts, before.as_ref())
        }));
        match got {
            Ok(Some(r)) => {
                read += 1;
                last = Some(r);
            }
            Ok(None) => last = before,
            Err(e) => {
                let why = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string()));
                fell.push(format!("{what}: {}", why.unwrap_or_default()));
            }
        }
    }
    assert!(fell.is_empty(), "{} of {} fell over:\n{}", fell.len(), to - from, fell.join("\n"));
    assert!(read * 2 > (to - from), "only {read} files were read at all");
}

// Four tests so they run side by side.
#[test]
fn the_whole_tool_runs_over_small_odd_files_without_falling_over_1() {
    cases(0, 80);
}

#[test]
fn the_whole_tool_runs_over_small_odd_files_without_falling_over_2() {
    cases(80, 160);
}

#[test]
fn the_whole_tool_runs_over_small_odd_files_without_falling_over_3() {
    cases(160, 240);
}

#[test]
fn the_whole_tool_runs_over_small_odd_files_without_falling_over_4() {
    cases(240, 320);
}

#[test]
fn a_square_held_to_the_last_sample_in_a_low_band_is_read() {
    // The peak of the level is the last reading there is: the deep fall
    // was looked for one past it (`--band 20 30`, the third review's B1).
    for (len, period) in [(132_300usize, 100usize), (132_300, 92)] {
        let x: Vec<f32> = (0..len).map(|i| if (i / (period / 2)) % 2 == 0 { 0.9 } else { -0.9 }).collect();
        let opts = Options { band: Some((20.0, 30.0)), ..Options::default() };
        let r = measure(x.clone(), x, &opts, true);
        let _ = report::describe(&r, "sq.wav", 12);
    }
}
