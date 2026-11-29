//! `quality`: every building block of the engine driven with a signal whose
//! right answer is known, and a table of how far each one is from it.
//!
//!     cargo run -p tatum-debug --profile ci --example quality
//!     cargo run -p tatum-debug --profile ci --example quality -- --json now.json
//!     cargo run -p tatum-debug --profile ci --example quality -- --before then.json
//!     cargo run -p tatum-debug --profile ci --example quality -- --only reverb
//!     cargo run -p tatum-debug --profile ci --example quality -- --only master   (with four examples: minutes)
//!
//! It changes nothing and asserts nothing: it is a ruler. Run it before a
//! change to a block and after, with `--json` then `--before`, and the table
//! shows what moved. It measures at whatever rate the engine is built for
//! (`TATUM_SAMPLE_RATE`), and takes a few seconds.
//!
//! Each row is one number, what a good one is, and a verdict against two
//! thresholds: `good`, `fair` (audible in the open, or to a trained ear) and
//! `poor` (a professional instrument does not do this). `info` rows carry a
//! number worth knowing with nothing to pass. The thresholds are the usual
//! ones of the trade and are written next to each measure.

mod analog;
mod dsp;
mod effects;
mod filters;
mod master;
mod mixing;
mod reverb;
mod sources;
mod stereo;

use std::fmt::Write as _;

#[derive(Clone, Copy, PartialEq)]
pub enum Verdict {
    Good,
    Fair,
    Poor,
    Info,
}

impl Verdict {
    fn word(self) -> &'static str {
        match self {
            Verdict::Good => "good",
            Verdict::Fair => "fair",
            Verdict::Poor => "POOR",
            Verdict::Info => "info",
        }
    }
}

pub struct Row {
    pub block: String,
    pub measure: String,
    pub value: f64,
    pub unit: &'static str,
    pub good: String,
    pub verdict: Verdict,
}

#[derive(Default)]
pub struct Report {
    pub rows: Vec<Row>,
}

impl Report {
    fn push(&mut self, block: &str, measure: &str, value: f64, unit: &'static str, good: String, verdict: Verdict) {
        self.rows.push(Row { block: block.into(), measure: measure.into(), value, unit, good, verdict });
    }

    /// Lower is better: good at or under `good`, fair up to `fair`.
    pub fn under(&mut self, block: &str, measure: &str, value: f64, unit: &'static str, good: f64, fair: f64) {
        let v = if value.is_nan() {
            Verdict::Poor
        } else if value <= good {
            Verdict::Good
        } else if value <= fair {
            Verdict::Fair
        } else {
            Verdict::Poor
        };
        self.push(block, measure, value, unit, format!("< {good}"), v);
    }

    /// Higher is better.
    pub fn over(&mut self, block: &str, measure: &str, value: f64, unit: &'static str, good: f64, fair: f64) {
        let v = if value.is_nan() {
            Verdict::Poor
        } else if value >= good {
            Verdict::Good
        } else if value >= fair {
            Verdict::Fair
        } else {
            Verdict::Poor
        };
        self.push(block, measure, value, unit, format!("> {good}"), v);
    }

    /// Nearer zero is better.
    pub fn within(&mut self, block: &str, measure: &str, value: f64, unit: &'static str, good: f64, fair: f64) {
        let a = value.abs();
        let v = if value.is_nan() {
            Verdict::Poor
        } else if a <= good {
            Verdict::Good
        } else if a <= fair {
            Verdict::Fair
        } else {
            Verdict::Poor
        };
        self.push(block, measure, value, unit, format!("within {good}"), v);
    }

    /// Good inside `lo..=hi`, fair inside the wider pair.
    #[allow(clippy::too_many_arguments)]
    pub fn between(
        &mut self,
        block: &str,
        measure: &str,
        value: f64,
        unit: &'static str,
        good: (f64, f64),
        fair: (f64, f64),
    ) {
        let v = if value.is_nan() {
            Verdict::Poor
        } else if value >= good.0 && value <= good.1 {
            Verdict::Good
        } else if value >= fair.0 && value <= fair.1 {
            Verdict::Fair
        } else {
            Verdict::Poor
        };
        self.push(block, measure, value, unit, format!("{}..{}", good.0, good.1), v);
    }

    pub fn info(&mut self, block: &str, measure: &str, value: f64, unit: &'static str, note: &str) {
        self.push(block, measure, value, unit, note.into(), Verdict::Info);
    }

    /// A yes-or-no finding: 1 is the good answer.
    pub fn yes(&mut self, block: &str, measure: &str, yes: bool, want: &str) {
        self.push(block, measure, yes as u8 as f64, "", want.into(), if yes { Verdict::Good } else { Verdict::Poor });
    }
}

fn number(v: f64) -> String {
    if v.is_nan() {
        "n/a".into()
    } else if v.is_infinite() {
        if v > 0.0 {
            "inf".into()
        } else {
            "-inf".into()
        }
    } else if v == 0.0 || v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 10.0 {
        format!("{v:.1}")
    } else if v.abs() >= 0.1 {
        format!("{v:.2}")
    } else {
        format!("{v:.4}")
    }
}

fn json(rows: &[Row]) -> String {
    let mut out = format!("{{\"sample_rate\": {}, \"rows\": [\n", tatum_core::SAMPLE_RATE);
    for (i, r) in rows.iter().enumerate() {
        let value = if r.value.is_finite() { format!("{}", r.value) } else { "null".into() };
        let _ = writeln!(
            out,
            "{{\"id\": \"{} | {}\", \"value\": {}, \"unit\": \"{}\", \"good\": \"{}\", \"verdict\": \"{}\"}}{}",
            r.block,
            r.measure,
            value,
            r.unit,
            r.good,
            r.verdict.word().to_lowercase(),
            if i + 1 < rows.len() { "," } else { "" }
        );
    }
    out.push_str("]}\n");
    out
}

/// The values of an earlier run, by id, read back from the JSON this writes:
/// one row a line, so no parser is needed.
fn read_before(path: &str) -> Vec<(String, f64)> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        std::process::exit(2)
    });
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("{\"id\": \"") else { continue };
        let Some((id, rest)) = rest.split_once("\", \"value\": ") else { continue };
        let Some((value, _)) = rest.split_once(", \"unit\"") else { continue };
        out.push((id.to_string(), value.parse().unwrap_or(f64::NAN)));
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut json_path, mut before, mut only) = (None, None, None);
    let mut i = 0;
    while i < args.len() {
        let take = |i: usize| {
            args.get(i + 1).cloned().unwrap_or_else(|| {
                eprintln!("{} needs a value", args[i]);
                std::process::exit(2)
            })
        };
        match args[i].as_str() {
            "--json" => json_path = Some(take(i)),
            "--before" => before = Some(take(i)),
            "--only" => only = Some(take(i)),
            other => {
                eprintln!("unknown argument {other}; --json <file>, --before <file>, --only <section>");
                std::process::exit(2);
            }
        }
        i += 2;
    }

    type Section = (&'static str, fn(&mut Report));
    let sections: [Section; 14] = [
        ("oscillators", sources::oscillators),
        ("filters", filters::run),
        ("envelopes", sources::envelopes),
        ("nonlinear", effects::nonlinear),
        ("modulation", sources::modulation),
        ("time", effects::time_based),
        ("reverb", reverb::run),
        ("voices", mixing::voices),
        ("modules", mixing::modules),
        ("analog", analog::run_section),
        ("stereo", stereo::run_section),
        ("master", master::run),
        // Four whole examples rendered three times each: minutes. Only by
        // name too, `--only master` (which runs the rows above as well).
        ("master songs", master::songs),
        // Timings: they depend on the machine and on what else it is doing,
        // so they run only when asked for by name, `--only cpu`.
        ("cpu", mixing::cpu),
    ];
    let mut report = Report::default();
    let started = std::time::Instant::now();
    for (name, run) in sections {
        if only.as_deref().map_or(name != "cpu" && name != "master songs", |o| name.starts_with(o)) {
            run(&mut report);
        }
    }

    let before = before.map(|p| read_before(&p));
    println!("tatum quality: the engine's building blocks at {} Hz\n", tatum_core::SAMPLE_RATE);
    let wb = report.rows.iter().map(|r| r.block.len()).max().unwrap_or(5).max(5);
    let wm = report.rows.iter().map(|r| r.measure.len()).max().unwrap_or(7).max(7);
    let head = if before.is_some() { "    before ->      found" } else { "     found" };
    println!("{:wb$}  {:wm$}  {head}  {:5}  {:14}  verdict", "block", "measure", "unit", "good");
    let mut last = String::new();
    for r in &report.rows {
        let block = if r.block == last { "" } else { &r.block };
        last = r.block.clone();
        let found = match &before {
            Some(b) => {
                let id = format!("{} | {}", r.block, r.measure);
                let old = b.iter().find(|(i, _)| *i == id).map_or("new".into(), |(_, v)| number(*v));
                format!("{old:>10} -> {:>10}", number(r.value))
            }
            None => format!("{:>10}", number(r.value)),
        };
        println!("{block:wb$}  {:wm$}  {found}  {:5}  {:14}  {}", r.measure, r.unit, r.good, r.verdict.word());
    }
    let count = |v: Verdict| report.rows.iter().filter(|r| r.verdict == v).count();
    println!(
        "\n{} rows: {} good, {} fair, {} poor, {} info; {:.1} s",
        report.rows.len(),
        count(Verdict::Good),
        count(Verdict::Fair),
        count(Verdict::Poor),
        count(Verdict::Info),
        started.elapsed().as_secs_f32()
    );
    if let Some(path) = json_path {
        if let Err(e) = std::fs::write(&path, json(&report.rows)) {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        }
    }
}

// ── What every section builds its signals with ──

use tatum_core::dsl;
use tatum_core::graph::voice::Instrument;
use tatum_core::graph::GraphTemplate;
use tatum_core::song_engine::SongEngine;
use tatum_core::BLOCK_SIZE;

/// An `instrument { }` graph compiled from its body.
pub fn graph(body: &str) -> Result<GraphTemplate, String> {
    let src = format!(
        "tempo 120\ninstrument i {{\n{body}\n}}\npattern p {{ C3 }}\ntrack t {{ play p using i out > master }}\n"
    );
    let ast = dsl::parse(&src).map_err(|e| format!("{e:?}"))?;
    let song = dsl::compiler::compile(&ast).map_err(|e| format!("{e:?}"))?;
    Ok(song.instruments[0].as_graph().ok_or("not a graph")?.clone())
}

/// Strike `notes` together on a fresh instrument and render `samples`.
pub fn play(body: &str, notes: &[u8], samples: usize) -> Vec<f32> {
    let mut inst = Instrument::new(graph(body).unwrap_or_else(|e| panic!("{body}\n{e}")));
    for &n in notes {
        inst.note_on(n, 1.0);
    }
    run(&mut inst, samples)
}

/// Render `samples` more from an instrument.
pub fn run(inst: &mut Instrument, samples: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(samples);
    let mut block = [0.0f32; BLOCK_SIZE];
    while out.len() < samples {
        // Never a sample more than asked: the next call carries on from here.
        let n = (samples - out.len()).min(BLOCK_SIZE);
        inst.process_block(&mut block[..n]);
        out.extend_from_slice(&block[..n]);
    }
    out
}

/// A whole song rendered for `bars`, at the gain written (the output stage
/// still holds the ceiling).
pub fn song(src: &str, bars: u32) -> (Vec<f32>, Vec<f32>) {
    let mut engine = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{src}\n{e}"));
    engine.set_output_gain(1.0);
    engine.render(bars)
}

/// Seconds as samples at the engine's rate.
pub fn secs(s: f64) -> usize {
    (s * dsp::FS) as usize
}
