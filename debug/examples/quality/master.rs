//! The master: what `glue` and `mono` do, the recipes written from nodes
//! that were there already, and four of the examples before and after.

use crate::dsp::{self, db, partials, FS};
use crate::{secs, Report};
use tatum_core::dsl;
use tatum_core::effects::compressor::Compressor;
use tatum_core::graph::node::NodeKind;
use tatum_core::output::{gain_for, Loudness, OutputStage, OUTPUT_DELAY};
use tatum_core::song_engine::SongEngine;

/// The nodes of `master { in > <text> > out }`, as the engine builds them.
fn chain(text: &str) -> Vec<NodeKind> {
    let src = format!(
        "tempo 120\ninstrument i {{ osc sine(110) > out }}\npattern p {{ C3 }}\ntrack t {{ play p using i out > master }}\nmaster {{ in > {text} > out }}\n"
    );
    let ast = dsl::parse(&src).unwrap_or_else(|e| panic!("{text}: {e:?}"));
    let song = dsl::compiler::compile(&ast).unwrap_or_else(|e| panic!("{text}: {e:?}"));
    song.master.fx_chain.iter().map(|s| s.spec.instantiate_in_chain(120.0)).collect()
}

fn through(nodes: &mut [NodeKind], l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let (mut ol, mut or) = (Vec::with_capacity(l.len()), Vec::with_capacity(l.len()));
    for i in 0..l.len() {
        let (mut a, mut b) = (l[i], r[i]);
        for n in nodes.iter_mut() {
            (a, b) = n.process_stereo(a, b);
        }
        ol.push(a);
        or.push(b);
    }
    (ol, or)
}

/// The gain a node that only turns the level put on each sample, in dB:
/// read where the input is far enough from zero, held in between.
fn gain_db(x: &[f32], y: &[f32]) -> Vec<f64> {
    let top = dsp::peak(x);
    let mut last = 0.0;
    x.iter()
        .zip(y)
        .map(|(&a, &b)| {
            if (a as f64).abs() > 0.05 * top {
                last = db(b as f64 / a as f64);
            }
            last
        })
        .collect()
}

fn mean(x: &[f64]) -> f64 {
    x.iter().sum::<f64>() / x.len().max(1) as f64
}

/// A kick: 50 Hz, falling from 150 over 30 ms, gone in a third of a second.
fn kick(n: usize, amp: f64) -> Vec<f32> {
    let mut phase = 0.0f64;
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            phase += std::f64::consts::TAU * (50.0 + 100.0 * (-t / 0.03).exp()) / FS;
            (amp * phase.sin() * (-t / 0.09).exp() * (1.0 - (-t / 0.0005).exp())) as f32
        })
        .collect()
}

/// A bed: six tones from 220 Hz to 2.5 kHz that are no harmonics of one
/// another, steady, at `rms`.
fn bed(n: usize, rms: f64) -> Vec<f32> {
    let tones = [220.0, 311.3, 466.9, 739.1, 1244.7, 2489.3];
    let amp = rms * (2.0 / tones.len() as f64).sqrt();
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            tones.iter().enumerate().map(|(k, f)| amp * (std::f64::consts::TAU * f * t + k as f64).sin()).sum::<f64>()
                as f32
        })
        .collect()
}

/// Four on the floor at 120 over the bed: the kick's peak 12 dB over the
/// bed's level. Returns the mix, the bed alone, and where the kicks start.
fn groove(seconds: f64, kick_from: f64, scale: f64) -> (Vec<f32>, Vec<f32>, Vec<usize>) {
    let n = secs(seconds);
    let pad = bed(n, 0.1 * scale);
    let one = kick(secs(0.45), 0.4 * scale);
    let mut mix = pad.clone();
    let mut starts = Vec::new();
    let mut at = secs(kick_from);
    while at + one.len() < n {
        for (i, v) in one.iter().enumerate() {
            mix[at + i] += v;
        }
        starts.push(at);
        at += secs(0.5);
    }
    (mix, pad, starts)
}

/// How far the gain falls in the 200 ms after each kick from where it was in
/// the 20 ms before it, averaged over the kicks after `from`.
fn duck(gain: &[f64], starts: &[usize], from: usize) -> f64 {
    let dips: Vec<f64> = starts
        .iter()
        .filter(|&&s| s >= from && s + secs(0.2) < gain.len())
        .map(|&s| {
            let before = mean(&gain[s - secs(0.02)..s]);
            before - gain[s..s + secs(0.2)].iter().cloned().fold(f64::MAX, f64::min)
        })
        .collect();
    mean(&dips)
}

pub fn run(r: &mut Report) {
    glue(r);
    mono(r);
    recipes(r);
}

fn glue(r: &mut Report) {
    let from = secs(4.0);
    let (mix, _, starts) = groove(8.0, 0.0, 1.0);
    let take = |text: &str, x: &[f32]| {
        let (y, _) = through(&mut chain(text), x, x);
        gain_db(x, &y)
    };

    // How much each amount takes off a kick and a bed.
    for amount in [25, 50, 100] {
        let g = take(&format!("glue({amount}%)"), &mix);
        r.info("glue", &format!("glue({amount}%) on a kick over a bed: reduction, mean"), -mean(&g[from..]), "dB", "");
        r.info(
            "glue",
            &format!("glue({amount}%): reduction, most"),
            -g[from..].iter().cloned().fold(f64::MAX, f64::min),
            "dB",
            &format!("never over {}", 8 * amount / 100),
        );
    }

    // The same mix 12 dB down and 12 dB up: the gain it puts on each sample
    // against the one at the level written.
    let g = take("glue(50%)", &mix);
    let mut worst = 0.0f64;
    for scale in [0.25, 4.0] {
        let (m, _, _) = groove(8.0, 0.0, scale);
        let h = take("glue(50%)", &m);
        worst = g.iter().zip(&h).fold(worst, |w, (a, b)| w.max((a - b).abs()));
    }
    r.under("glue", "the same mix 12 dB quieter or louder: its gain differs by at most", worst, "dB", 0.05, 0.5);

    // The kick over the bed: how far the bed dips under each one.
    r.under("glue", "glue(50%): the bed dips under each kick by", duck(&g, &starts, from), "dB", 1.0, 2.0);
    // What the detector's highpass is for. A 50 Hz note, 12 dB over the bed,
    // comes in for half a second: how much more is taken while it sounds.
    // And the `compressor`, its threshold at the bed's own level.
    let n = secs(8.0);
    let pad = bed(n, 0.1);
    let (a, b) = (secs(5.0), secs(5.5));
    let mut sub = pad.clone();
    for (i, v) in sub[a..b].iter_mut().enumerate() {
        *v += (0.4 * 2.0f64.sqrt() * (std::f64::consts::TAU * 50.0 * i as f64 / FS).sin()) as f32;
    }
    let more = |g: &[f64]| mean(&g[a - secs(0.5)..a]) - mean(&g[a + secs(0.1)..b]);
    r.under(
        "glue",
        "glue(50%): a 50 Hz note 12 dB over the bed takes this much more off it",
        more(&take("glue(50%)", &sub)),
        "dB",
        0.5,
        1.5,
    );
    r.info("glue", "the same with hp=0", more(&take("glue(50%, hp=0)", &sub)), "dB", "the note in the detector");
    let mut c = Compressor::new(FS as f32);
    c.set_threshold(db(0.1) as f32);
    c.set_ratio(2.0);
    c.set_attack(30.0);
    c.set_release(120.0);
    let y: Vec<f32> = sub.iter().map(|&v| c.process_stereo(v, v).0).collect();
    r.info(
        "glue",
        "the same through `compressor(-20, ratio=2, attack=30, release=120)`",
        more(&gain_db(&sub, &y)),
        "dB",
        "peak detector, no highpass",
    );

    // A bass note while it works: at 100% a steady tone sits 6 dB over the
    // threshold and loses 3 dB. What the detector's ripple adds to it.
    for (text, name) in [("glue(100%, hp=0)", "hp=0"), ("glue(100%)", "hp=120")] {
        let x = dsp::sine(60.0, 0.5, secs(3.0) + (1 << 16));
        let (y, _) = through(&mut chain(text), &x, &x);
        r.under(
            "glue",
            &format!("glue(100%, {name}) on a 60 Hz tone: harmonics"),
            partials(&y, 60.0, 0.0).thd_db,
            "dBc",
            -60.0,
            -40.0,
        );
    }

    // A hit that stands 10 dB over the bed for 300 ms: how much is taken
    // 5, 30 and 100 ms in. The attack is what lets its front through.
    let n = secs(8.0);
    let mut x = bed(n, 0.1);
    let at = secs(5.0);
    for v in x[at..at + secs(0.3)].iter_mut() {
        *v *= 3.16;
    }
    let g = take("glue(50%)", &x);
    for ms in [5.0, 30.0, 100.0] {
        r.info(
            "glue",
            &format!("glue(50%), a passage 10 dB over the bed: reduction {ms:.0} ms in"),
            mean(&g[at - secs(0.01)..at]) - g[at + secs(ms / 1000.0)],
            "dB",
            "attack 30 ms",
        );
    }
    // The release. Bursts of noise 12 dB over the bed, 40 ms each, for six
    // seconds, then the bed alone: from the end of the last burst, how long
    // until half of what was being taken is given back. One burst every two
    // seconds, and eight a second.
    let back = |every: f64| {
        let n = secs(10.0);
        let mut x = bed(n, 0.1);
        let hit = dsp::noise(secs(0.04), 9);
        let mut at = secs(0.5);
        let mut end = 0;
        while at < secs(6.5) {
            for (i, v) in hit.iter().enumerate() {
                x[at + i] += 0.4 * 3.0f32.sqrt() * v;
            }
            end = at + hit.len();
            at += secs(every);
        }
        let g = take("glue(50%)", &x);
        let rest = mean(&g[n - secs(0.2)..]);
        let half = 0.5 * (rest + g[end]);
        g[end..].iter().position(|&v| v > half).unwrap_or(n) as f64 / FS * 1000.0
    };
    r.info("glue", "release: half given back after the last of a hit every two seconds", back(2.0), "ms", "quick");
    r.info(
        "glue",
        "release: the same after eight hits a second",
        back(0.125),
        "ms",
        "slower: it follows the programme",
    );

    // The first hit of a song is its own reference: nothing is taken.
    let (m, _, s) = groove(8.0, 1.0, 1.0);
    let quiet: Vec<f32> = m.iter().enumerate().map(|(i, &v)| if i < s[0] { 0.0 } else { v }).collect();
    let g = take("glue(50%)", &quiet);
    r.under(
        "glue",
        "the first kick after a second of silence: reduction, most",
        -g[s[0]..s[0] + secs(0.3)].iter().cloned().fold(f64::MAX, f64::min),
        "dB",
        0.5,
        1.5,
    );

    // A break 12 dB under the drop, 4 s into it: left alone.
    let (drop, _, _) = groove(16.0, 0.0, 1.0);
    let mut song: Vec<f32> = drop.clone();
    let (a, b) = (secs(6.0), secs(12.0));
    let pad = bed(song.len(), 0.025);
    song[a..b].copy_from_slice(&pad[a..b]);
    let g = take("glue(50%)", &song);
    r.under("glue", "a break 12 dB under the drop: reduction in it, mean", -mean(&g[a + secs(1.0)..b]), "dB", 0.2, 0.5);
    // ... and the drop coming back after it, and a drop after a quiet
    // opening the reference has never seen louder than.
    let most = |g: &[f64], from: usize| -g[from..from + secs(0.4)].iter().cloned().fold(f64::MAX, f64::min);
    let steady = most(&g, secs(4.0));
    r.info("glue", "the drop's kicks: reduction, most", steady, "dB", "");
    r.within("glue", "the first kick back after the break: against the others", most(&g, b) - steady, "dB", 1.0, 2.0);
    let mut opening = drop.clone();
    opening[..a].copy_from_slice(&pad[..a]);
    let g = take("glue(50%)", &opening);
    r.info(
        "glue",
        "the first kick of a drop after a quiet opening: against the others",
        most(&g, a) - most(&g, secs(10.0)),
        "dB",
        "the reference catching up; never over the range",
    );
}

fn mono(r: &mut Report) {
    // A tone on the left only: half of it is side. What is left of the side.
    for hz in [30.0, 60.0, 120.0, 240.0, 1000.0] {
        let n = secs(1.0) + (1 << 15);
        let l = dsp::sine(hz, 0.5, n);
        let z = vec![0.0f32; n];
        let (ol, or) = through(&mut chain("mono(120hz)"), &l, &z);
        let side: Vec<f32> = ol.iter().zip(&or).map(|(a, b)| a - b).collect();
        let v = db(dsp::rms(&side[secs(0.5)..]) / dsp::rms(&l[secs(0.5)..]));
        match hz as u32 {
            30 => r.under("mono", "mono(120hz): the side at 30 Hz", v, "dB", -20.0, -12.0),
            60 => r.under("mono", "mono(120hz): the side at 60 Hz", v, "dB", -10.0, -6.0),
            120 => {
                r.within("mono", "mono(120hz): the side at 120 Hz, less the 3 dB of a corner", v + 3.0, "dB", 0.3, 1.0)
            }
            240 => r.over("mono", "mono(120hz): the side at 240 Hz", v, "dB", -0.5, -1.5),
            _ => r.over("mono", "mono(120hz): the side at 1 kHz", v, "dB", -0.05, -0.5),
        }
    }
    // Noise with nothing in common between the sides: the mono sum going in
    // against the one coming out.
    let n = secs(2.0);
    let (l, rr) = (dsp::noise(n, 5), dsp::noise(n, 6));
    let (ol, or) = through(&mut chain("mono(120hz)"), &l, &rr);
    let diff: Vec<f32> = (0..n).map(|i| (ol[i] + or[i]) - (l[i] + rr[i])).collect();
    let sum: Vec<f32> = (0..n).map(|i| l[i] + rr[i]).collect();
    r.under("mono", "what it changes in the mono sum", db(dsp::rms(&diff) / dsp::rms(&sum)), "dB", -100.0, -60.0);
    // A sub all the way left: left against right, before and after.
    let l = dsp::sine(45.0, 0.5, n);
    let z = vec![0.0f32; n];
    let (ol, or) = through(&mut chain("mono(120hz)"), &l, &z);
    r.within(
        "mono",
        "a 45 Hz tone on the left only: left over right after it",
        db(dsp::rms(&ol[secs(1.0)..]) / dsp::rms(&or[secs(1.0)..])),
        "dB",
        3.0,
        6.0,
    );
}

/// What a master asks for that the nodes already there can do.
fn recipes(r: &mut Report) {
    let level = |text: &str, hz: f64| {
        let n = secs(2.0);
        let x = dsp::sine(hz, 0.5, n);
        let (y, _) = through(&mut chain(text), &x, &x);
        db(dsp::rms(&y[n / 2..]) / dsp::rms(&x[n / 2..]))
    };
    let cut = "highpass(25hz)";
    r.under("master recipes", &format!("subsonic cut `{cut}`: 10 Hz"), level(cut, 10.0), "dB", -12.0, -6.0);
    r.within("master recipes", "the same: 25 Hz, less the 3 dB of a corner", level(cut, 25.0) + 3.0, "dB", 0.5, 1.5);
    r.within("master recipes", "the same: 40 Hz", level(cut, 40.0), "dB", 1.0, 2.0);
    r.within("master recipes", "the same: 50 Hz", level(cut, 50.0), "dB", 0.5, 1.0);
    let air = "highshelf(10khz, 1.5db)";
    for hz in [1000.0, 5000.0, 10000.0] {
        if hz < 0.45 * FS {
            r.info("master recipes", &format!("air `{air}`: {hz:.0} Hz"), level(air, hz), "dB", "");
        }
    }
    for hz in [100.0, 1000.0, 10000.0] {
        if hz < 0.45 * FS {
            r.info("master recipes", &format!("`tilt(0.2)`: {hz:.0} Hz"), level("tilt(0.2)", hz), "dB", "");
        }
    }
}

// ── The examples ──

const SONGS: [(&str, &str); 4] = [
    ("dark_techno", include_str!("../../../examples/dark_techno.synth")),
    ("dub_techno", include_str!("../../../examples/dub_techno.synth")),
    ("warp_drive", include_str!("../../../examples/warp_drive.synth")),
    ("deephouse", include_str!("../../../examples/deephouse.synth")),
];

/// Bars rendered, and how many of the last ones are measured.
const BARS: u32 = 64;
const HEARD: u32 = 32;

/// `more` written at the end of the song's master chain.
fn with_master(src: &str, more: &str) -> String {
    let at = src.find("\nmaster {").expect("a master block");
    let out = at + src[at..].find("> out").expect("the master's `> out`");
    format!("{}> {more} {}", &src[..out], &src[out..])
}

/// The last `HEARD` bars as they leave the master chain, before the output
/// stage: rendered at a gain that keeps the limiter out, and scaled back.
fn bounce(src: &str) -> (Vec<f32>, Vec<f32>) {
    const DOWN: f32 = 1.0e-3;
    let mut engine = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}"));
    engine.set_output_gain(DOWN);
    let (l, r) = engine.render(BARS);
    let from = l.len() - (l.len() as u64 * HEARD as u64 / BARS as u64) as usize;
    let up = |x: &[f32]| x[from..].iter().map(|v| v / DOWN).collect::<Vec<f32>>();
    (up(&l), up(&r))
}

struct Heard {
    /// Peak over loudness going into the output stage, dB.
    plr_in: f64,
    /// The most the limiter takes, dB, and the share of the time it takes
    /// more than half a dB.
    limiter_most: f64,
    limiter_busy: f64,
    /// 95th percentile of the 50 ms level over its median, dB.
    stands_out: f64,
    /// Side against mid under 120 Hz, dB.
    low_side: f64,
    /// Share of the energy under 25 Hz, dB.
    subsonic: f64,
}

fn band_power(x: &[f32], lo: f64, hi: f64) -> f64 {
    // Averaged over windows of 2^15 samples, half overlapping.
    let n = 1 << 15;
    let mut sum = 0.0;
    let mut at = 0;
    while at + n <= x.len() {
        let s = dsp::Spectrum::of(&x[at..at + n]);
        sum += (s.bin(lo)..=s.bin(hi)).map(|k| s.mag[k] * s.mag[k]).sum::<f64>();
        at += n / 2;
    }
    sum
}

fn hear(l: &[f32], r: &[f32]) -> Heard {
    let mut meter = Loudness::new();
    for i in 0..l.len() {
        meter.push(l[i], r[i]);
    }
    let lufs = meter.lufs().unwrap_or(-70.0);
    let gain = gain_for(Some(lufs));
    let peak = dsp::peak(l).max(dsp::peak(r));
    let mut stage = OutputStage::new();
    stage.gain = gain;
    let (mut most, mut busy) = (0.0f64, 0usize);
    let mut out = Vec::with_capacity(l.len());
    for i in 0..l.len() {
        out.push(stage.process(l[i], r[i]));
        if i >= OUTPUT_DELAY {
            let (a, b) = (l[i - OUTPUT_DELAY] * gain, out[i].0);
            if a.abs() > 0.05 {
                let took = -db(b as f64 / a as f64);
                most = most.max(took);
                busy += (took > 0.5) as usize;
            }
        }
    }
    let w = secs(0.05);
    let mut levels: Vec<f64> = (0..l.len() / w)
        .map(|k| {
            let (a, b) = (dsp::rms(&l[k * w..(k + 1) * w]), dsp::rms(&r[k * w..(k + 1) * w]));
            ((a * a + b * b) / 2.0).sqrt()
        })
        .collect();
    levels.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |p: f64| levels[((levels.len() - 1) as f64 * p) as usize].max(1e-9);
    let mid: Vec<f32> = l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect();
    let side: Vec<f32> = l.iter().zip(r).map(|(a, b)| 0.5 * (a - b)).collect();
    Heard {
        plr_in: db(peak) - lufs as f64,
        limiter_most: most,
        limiter_busy: 100.0 * busy as f64 / l.len() as f64,
        stands_out: db(at(0.95) / at(0.5)),
        low_side: 10.0 * (band_power(&side, 20.0, 120.0) / band_power(&mid, 20.0, 120.0).max(1e-30)).max(1e-12).log10(),
        subsonic: 10.0
            * ((band_power(&mid, 1.0, 25.0) + band_power(&side, 1.0, 25.0))
                / (band_power(&mid, 1.0, FS / 2.0 - 1.0) + band_power(&side, 1.0, FS / 2.0 - 1.0)).max(1e-30))
            .max(1e-12)
            .log10(),
    }
}

/// Four examples: as written, and with `mono(120hz) > glue(50%)` at the end
/// of their master. The last 32 of 64 bars, each levelled as the engine
/// would level that passage. Takes minutes: it runs only when asked for by
/// name, `--only master`.
pub fn songs(r: &mut Report) {
    // `QUALITY_NO_SONGS=1 quality --only master` for the rows above alone.
    if std::env::var_os("QUALITY_NO_SONGS").is_some() {
        return;
    }
    let jobs: Vec<(usize, usize, String)> = SONGS
        .iter()
        .enumerate()
        .flat_map(|(i, (_, src))| {
            [
                (i, 0, src.to_string()),
                (i, 1, with_master(src, "mono(120hz)")),
                (i, 2, with_master(src, "mono(120hz) > glue(50%)")),
            ]
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| loop {
                let k = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some((i, v, src)) = jobs.get(k) else { break };
                let out = bounce(src);
                done.lock().unwrap().push((*i, *v, out));
            });
        }
    });
    let done = done.into_inner().unwrap();
    let of = |i: usize, v: usize| &done.iter().find(|(a, b, _)| *a == i && *b == v).unwrap().2;
    for (i, (name, _)) in SONGS.iter().enumerate() {
        let (plain, mono, glued) = (of(i, 0), of(i, 1), of(i, 2));
        let (a, b) = (hear(&plain.0, &plain.1), hear(&glued.0, &glued.1));
        let block = format!("song {name}");
        // What the glue takes: the glued bounce against the one with `mono`
        // alone, sample by sample (mid, where `mono` changes nothing).
        let mid = |x: &(Vec<f32>, Vec<f32>)| x.0.iter().zip(&x.1).map(|(a, b)| 0.5 * (a + b)).collect::<Vec<f32>>();
        let g = gain_db(&mid(mono), &mid(glued));
        r.info(&block, "glue(50%): reduction, mean", -mean(&g), "dB", "");
        r.info(&block, "glue(50%): reduction, most", -g.iter().cloned().fold(f64::MAX, f64::min), "dB", "never over 4");
        let mut pair = |what: &str, x: f64, y: f64, unit: &'static str, note: &str| {
            r.info(&block, &format!("{what}: as written"), x, unit, note);
            r.info(&block, &format!("{what}: with mono > glue"), y, unit, note);
        };
        pair("peak over loudness into the output stage", a.plr_in, b.plr_in, "dB", "17 fits under the ceiling");
        pair("the limiter's most", a.limiter_most, b.limiter_most, "dB", "");
        pair("time the limiter takes over 0.5 dB", a.limiter_busy, b.limiter_busy, "%", "");
        pair("the loud twentieth of the 50 ms levels over their median", a.stands_out, b.stands_out, "dB", "");
        pair("side against mid under 120 Hz", a.low_side, b.low_side, "dB", "");
        pair("share of the energy under 25 Hz", a.subsonic, b.subsonic, "dB", "");
    }
}
