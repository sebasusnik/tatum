//! Does a song come out the same whatever block size the engine is asked
//! for? A ruler: it renders each song once per size and says how far each
//! render is from the first one.
//!
//! ```text
//! cargo run --profile ci -p tatum-core --example blocksize -- examples/*.synth [--bars 16] [--sizes 128,64,1,irr]
//! ```
//!
//! The first size is the reference (128 is what `tatum render` and the live
//! engine use). `irr` is a fixed irregular sequence of sizes from 1 to 128,
//! the way a set cuts blocks at its steps and a sound card at its own buffer;
//! `big` the same up to 1000.
//! `--solo a,b` and `--mute c` take tracks out, to find which one differs.
//!
//! One line per song and size, tab separated: the peak of the difference in
//! dB re full scale (`same` when every sample has the same bits), its RMS,
//! the first sample that differs and the render's own peak. Exits 1 when
//! anything differs. The line of the first size carries a hash of its
//! samples instead: two builds of the engine that print the same hash
//! render the song the same. `--raw file` also writes that render there, as
//! 32-bit floats, left then right, to lay beside another build's. `--gain g`
//! puts the output stage at that gain instead of measuring the whole song
//! for it as `tatum render` does, which is most of the time this takes.

use tatum_core::dsl::isolate::{self, Isolation};
use tatum_core::song_engine::SongEngine;

/// The text of a song with its `use "file"` lines replaced by the files.
fn expand(path: &std::path::Path, out: &mut String, depth: usize) {
    assert!(depth < 16, "{}: `use` nested too deep", path.display());
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let dir = path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    for line in text.lines() {
        let t = line.trim();
        match t.strip_prefix("use").filter(|r| r.starts_with(char::is_whitespace)) {
            Some(rest) => {
                let rest = rest.split("//").next().unwrap_or("").trim().trim_matches('"');
                expand(&dir.join(rest), out, depth + 1);
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
}

/// The sizes of the blocks asked for, one after another.
#[derive(Clone, Copy, PartialEq)]
enum Sizes {
    Fixed(usize),
    /// A different size every block, up to this one.
    Irregular(usize),
}

impl Sizes {
    fn name(self) -> String {
        match self {
            Sizes::Fixed(n) => n.to_string(),
            Sizes::Irregular(128) => "irr".into(),
            Sizes::Irregular(_) => "big".into(),
        }
    }
}

fn render(song: &tatum_core::dsl::compiler::CompiledSong, gain: f32, bars: u32, sizes: Sizes) -> (Vec<f32>, Vec<f32>) {
    let mut e = SongEngine::from_compiled(song.clone());
    e.set_output_gain(gain);
    let bars = match e.arrangement_bars() {
        0 => bars,
        n => n.min(bars),
    };
    let total = (bars as f64 * e.steps_per_bar() as f64 * 60.0 / e.tempo() as f64 / 4.0
        * tatum_core::SAMPLE_RATE as f64) as usize;
    let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
    e.start();
    let mut seed = 12345u32;
    let mut pos = 0;
    while pos < total {
        let want = match sizes {
            Sizes::Fixed(n) => n,
            Sizes::Irregular(most) => {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                1 + (seed >> 16) as usize % most
            }
        };
        let n = want.min(total - pos);
        e.process_block_stereo(&mut l[pos..pos + n], &mut r[pos..pos + n]);
        pos += n;
    }
    (l, r)
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

fn main() {
    let mut files = Vec::new();
    let mut bars = 16u32;
    let mut sizes = vec![Sizes::Fixed(128), Sizes::Fixed(64), Sizes::Irregular(128)];
    let mut iso = Isolation::default();
    let mut raw: Option<String> = None;
    let mut fixed_gain: Option<f32> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |what: &str| args.next().unwrap_or_else(|| panic!("{what} needs a value"));
        match a.as_str() {
            "--bars" => bars = value("--bars").parse().expect("--bars N"),
            "--sizes" => {
                sizes = value("--sizes")
                    .split(',')
                    .map(|s| match s {
                        "irr" => Sizes::Irregular(128),
                        "big" => Sizes::Irregular(1000),
                        n => Sizes::Fixed(n.parse().expect("a size")),
                    })
                    .collect()
            }
            "--raw" => raw = Some(value("--raw")),
            "--gain" => fixed_gain = Some(value("--gain").parse().expect("--gain g")),
            "--solo" => iso.solo.extend(value("--solo").split(',').map(String::from)),
            "--mute" => iso.mute.extend(value("--mute").split(',').map(String::from)),
            _ => files.push(a),
        }
    }
    let mut differ = 0;
    println!("song\tsize\tpeak diff dB\trms diff dB\tfirst\tpeak dB");
    for f in &files {
        let mut text = String::new();
        expand(std::path::Path::new(f), &mut text, 0);
        let song = match isolate::compile(&text, &iso) {
            Ok(s) => s,
            Err(_) => {
                println!("{f}\t-\tdoes not compile");
                continue;
            }
        };
        let gain = fixed_gain.unwrap_or_else(|| isolate::output_gain(&text).unwrap_or(1.0));
        let (rl, rr) = render(&song, gain, bars, sizes[0]);
        let peak = rl.iter().chain(&rr).fold(0.0f64, |m, v| m.max(v.abs() as f64));
        if let Some(path) = &raw {
            let bytes: Vec<u8> = rl.iter().chain(&rr).flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(path, bytes).unwrap_or_else(|e| panic!("{path}: {e}"));
        }
        let hash = rl
            .iter()
            .chain(&rr)
            .fold(0xcbf29ce484222325u64, |h, v| (h ^ v.to_bits() as u64).wrapping_mul(0x100000001b3));
        println!("{f}\t{}\thash {hash:016x}\t\t{}\t{:.1}", sizes[0].name(), rl.len(), db(peak));
        for &s in &sizes[1..] {
            let (l, r) = render(&song, gain, bars, s);
            let pairs = || rl.iter().zip(&l).chain(rr.iter().zip(&r));
            let first = rl
                .iter()
                .zip(&l)
                .zip(rr.iter().zip(&r))
                .position(|((a, b), (c, d))| a.to_bits() != b.to_bits() || c.to_bits() != d.to_bits());
            let Some(first) = first else {
                println!("{f}\t{}\tsame\t\t\t{:.1}", s.name(), db(peak));
                continue;
            };
            differ += 1;
            let worst = pairs().fold(0.0f64, |m, (a, b)| m.max((a - b).abs() as f64));
            let sum: f64 = pairs().map(|(a, b)| ((a - b) as f64).powi(2)).sum();
            let rms = (sum / (2 * rl.len()).max(1) as f64).sqrt();
            println!("{f}\t{}\t{:.1}\t{:.1}\t{first}\t{:.1}", s.name(), db(worst), db(rms), db(peak));
        }
    }
    if differ > 0 {
        std::process::exit(1);
    }
}
