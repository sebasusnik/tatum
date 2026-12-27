//! Node registry — every effect and graph node the DSL accepts in a chain
//! (`out > saturate(0.3) > master`, `master { in > eq(...) > out }`) or in an
//! `instrument { }` graph, with its arguments, ranges and defaults.
//!
//! The compiler validates node arguments against this table, so a misspelled
//! option or an out-of-range value is a compile error instead of a default
//! applied in silence. The CLI and MCP render it as documentation.

extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::format;

use crate::dsl::ast::Param;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Source,
    Envelope,
    Filter,
    Effect,
    Util,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Source => "source",
            Category::Envelope => "envelope",
            Category::Filter => "filter",
            Category::Effect => "effect",
            Category::Util => "util",
        }
    }
}

/// One argument: positional (by order) or named (`key=value`).
#[derive(Debug, Clone, Copy)]
pub struct Arg {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub doc: &'static str,
    /// It counts things, so it only takes whole numbers: a fraction is a
    /// compile error that says so, the reference lists it as whole, and the
    /// designer's slider steps by one. Written `arg!(whole "bursts", ...)`.
    /// An argument that rounds a fraction by itself is not one of these.
    pub whole: bool,
}

impl Arg {
    /// What is wrong with `v` for this argument of `node`, if anything: out
    /// of its range, or a fraction where it counts.
    fn problem(&self, node: &str, v: f32) -> Option<String> {
        if v < self.min || v > self.max {
            Some(format!("{}: {} = {} is out of range ({}..{})", node, self.name, v, self.min, self.max))
        } else if self.whole && v != crate::math::floor(v) {
            Some(format!(
                "{}: {}={} is not a whole number; it takes one from {} to {}",
                node, self.name, v, self.min, self.max
            ))
        } else {
            None
        }
    }

    /// Its range as the reference shows it: `1..8`, or `1..8 in whole numbers`.
    fn range(&self) -> String {
        format!("{}..{}{}", self.min, self.max, if self.whole { " in whole numbers" } else { "" })
    }

    /// Resolve a number written with a unit against this argument. Node
    /// arguments are already in real units, so a suffix is a scale plus a check
    /// that the author meant the unit the argument actually uses.
    ///
    /// `makeup` is why this exists: it is a linear gain, and all fourteen uses
    /// in the corpus wrote it as if it were dB. `makeup=6db` now says so.
    pub fn value_from_quantity(&self, value: f32, suffix: &str) -> Result<f32, String> {
        let doc = self.doc;
        let is_hz = doc.starts_with("Hz");
        let is_ms = doc.starts_with("ms");
        let is_db = doc.starts_with("dB");
        let is_linear_gain = doc.starts_with("linear gain");
        // A share of something, written as a percentage of it: the delay's
        // `wow` and `flutter`, and the kick's `vary` and `vary_pitch`.
        let is_share = doc.starts_with("share");
        let resolved = match suffix {
            "%" if is_share => Some(value / 100.0),
            "hz" if is_hz => Some(value),
            "khz" if is_hz => Some(value * 1000.0),
            "ms" if is_ms => Some(value),
            "s" | "sec" if is_ms => Some(value * 1000.0),
            "db" if is_db => Some(value),
            "db" if is_linear_gain => Some(crate::math::pow(10.0, value / 20.0)),
            _ => None,
        };
        match resolved {
            Some(v) => Ok(v),
            None if is_share => Err(format!(
                "'{}' takes % or a plain {}..{} ({}), not '{}'",
                self.name, self.min, self.max, self.doc, suffix
            )),
            None => {
                let accepts = if is_hz {
                    "hz or khz"
                } else if is_ms {
                    "ms or s"
                } else if is_db || is_linear_gain {
                    "db"
                } else {
                    "no unit"
                };
                Err(format!("'{}' takes {} ({}), not '{}'", self.name, accepts, self.doc, suffix))
            }
        }
    }
}

/// Look up one argument of a node by name, or by position among the positionals.
pub fn arg_at(kind: &str, name: Option<&str>, index: usize) -> Option<&'static Arg> {
    let def = lookup(kind)?;
    match name {
        Some(n) => def.named.iter().chain(def.positional.iter()).find(|a| a.name == n),
        None => def.positional.get(index),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NodeDefSpec {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub category: Category,
    pub positional: &'static [Arg],
    pub named: &'static [Arg],
    /// Accepts a waveform word (`saw`, `square`, ...) as an argument.
    pub waveform: bool,
    /// Accepts a rhythm division (`1/8`) as an argument.
    pub rhythm: bool,
    /// Usable in track / bus / master chains (not only inside `instrument` graphs).
    pub in_chains: bool,
    pub doc: &'static str,
}

macro_rules! arg {
    ($name:expr, $min:expr, $max:expr, $default:expr, $doc:expr) => {
        Arg { name: $name, min: $min, max: $max, default: $default, doc: $doc, whole: false }
    };
    (whole $name:expr, $min:expr, $max:expr, $default:expr, $doc:expr) => {
        Arg { name: $name, min: $min, max: $max, default: $default, doc: $doc, whole: true }
    };
}

const FILTER_ENV: &[Arg] = &[
    arg!("ea", 0.0, 10.0, 0.005, "envelope attack, seconds"),
    arg!("ed", 0.0, 10.0, 0.2, "envelope decay, seconds"),
    arg!("es", 0.0, 1.0, 0.0, "envelope sustain level"),
    arg!("er", 0.0, 10.0, 0.1, "envelope release, seconds"),
    arg!("edepth", -20000.0, 20000.0, 0.0, "envelope depth in Hz added to the cutoff"),
    arg!("lfo_bars", 0.0, 64.0, 0.0, "LFO cycle length in bars (tempo-synced); 0 = use lfo_hz"),
    arg!("lfo_hz", 0.0, 20.0, 0.0, "free LFO rate in Hz"),
    arg!("lfo_depth", 0.0, 20000.0, 0.0, "LFO sweep in Hz around the cutoff; 0 = off"),
];
const SVF_NAMED: &[Arg] = &[
    arg!("morph", 0.0, 1.0, 0.0, "mode: 0 lowpass, 0.5 notch, 1 highpass, crossfaded in between"),
    arg!("ring", 0.0, 500.0, 0.0, "ms the filter's own ringing takes to fall 60 dB once it is struck, in place of `resonance` (which is then not read): `ring=145ms`. The same time wherever the cutoff is and goes, and at any sample rate; resonance 1 is 44 ms at 1 kHz and 22 ms at 2 kHz. Never shorter than the filter rings at resonance 0. A longer ring is a narrower filter: as the `bandpass` (unity on its peak) one sample rings it 47 dB under itself at 67 ms and 53 dB at 145 ms, at any cutoff, so strike it harder (a `dust`'s `level=`) and put a `gain` after it; as the lowpass, highpass or notch what sits at the cutoff comes out Q times louder, Q being about 0.45 x the cutoff in Hz x the ring in seconds (36 dB at 145 ms and 1 kHz, 47 dB at 500 ms and 1 kHz, 60 dB at 5 kHz, up to 64 dB near a quarter of the sample rate), with nothing to limit it: use `bandpass`, or keep what goes in far down (`tatum check` warns above +24 dB). A `res=` step lock is not read either. 0 leaves the resonance in charge"),
    arg!("ea", 0.0, 10.0, 0.005, "envelope attack, seconds"),
    arg!("ed", 0.0, 10.0, 0.2, "envelope decay, seconds"),
    arg!("es", 0.0, 1.0, 0.0, "envelope sustain level"),
    arg!("er", 0.0, 10.0, 0.1, "envelope release, seconds"),
    arg!("edepth", -20000.0, 20000.0, 0.0, "envelope depth in Hz added to the cutoff"),
    arg!("lfo_bars", 0.0, 64.0, 0.0, "LFO cycle length in bars (tempo-synced); 0 = use lfo_hz"),
    arg!("lfo_hz", 0.0, 20.0, 0.0, "free LFO rate in Hz"),
    arg!("lfo_depth", 0.0, 20000.0, 0.0, "LFO sweep in Hz around the cutoff; 0 = off"),
];
const FILTER_POS: &[Arg] = &[
    arg!("cutoff", 20.0, 20000.0, 1000.0, "Hz"),
    // The curve is Q = 0.5 + resonance * 19.5, so this number climbs fast:
    // 0.01 is flat, 0.1 is already a 2.5 dB bump, 0.3 is a clear whistle. The
    // default used to be 0.5, which is a Q of 10 -- a resonant filter for
    // anyone who just wrote `lowpass(2000)`.
    arg!(
        "resonance",
        0.0,
        1.0,
        0.01,
        "0.01 is flat, 0.1 a bump, 0.3 a whistle, 1 a Q of 20 (Q = 0.5 + n*19.5); it does not sing: `ladder` does"
    ),
];
const LADDER_POS: &[Arg] = &[
    arg!("cutoff", 20.0, 20000.0, 1000.0, "Hz: where it resonates, and 12 dB down with no resonance; from 10 kHz up it opens faster than written, and 20 kHz is wide open (1 dB down at 6.6 kHz, 4.7 dB at 15 kHz)"),
    arg!(
        "resonance",
        0.0,
        1.0,
        0.01,
        "0 none, 0.3 a bump of 3 dB, 0.5 of 8 dB, 0.9 a whistle, 1 sings at the cutoff by itself"
    ),
];
const SVF_POS: &[Arg] = &[
    arg!("cutoff", 20.0, 20000.0, 1000.0, "Hz"),
    // As the biquads': 1 is the top, and it does not sing there.
    arg!("resonance", 0.0, crate::primitives::filter::SVF_RESONANCE_TOP, 0.01, "0.01 is flat, 0.1 a bump, 0.3 a whistle, 1 a Q of 20 (Q = 0.5 + n*19.5); it rings and dies with the sound, it does not sing by itself: `ladder` does"),
];
/// `pan=` on a source: where it sits, for two detuned oscillators to sit
/// left and right of each other.
const SOURCE_PAN: Arg = arg!(
    "pan",
    -1.0,
    1.0,
    0.0,
    "where this source sits, -1 left to 1 right, 0 the middle; any other makes the instrument stereo, and what it flows into then runs both channels. The middle of what the source puts out is the same wherever it sits, and a port it is wired into reads that middle; after a node that is not linear (a `ladder`, a `saturator`) the louder side is driven harder, up to 6 dB, and the middle is then no longer the unpanned sound"
);
const OSC_POS: &[Arg] = &[arg!("freq", 1.0, 20000.0, 440.0, "base frequency in Hz; notes retune it")];
const PULSE_WIDTH: Arg =
    arg!("width", 0.05, 0.95, 0.5, "pulse duty cycle, the share of each cycle spent high; pulse only");

pub const NODES: &[NodeDefSpec] = &[
    NodeDefSpec { name: "osc", aliases: &[], category: Category::Source, positional: OSC_POS,
        named: &[arg!("pitch", -48.0, 48.0, 0.0, "offset in semitones"),
                 PULSE_WIDTH,
                 arg!("pitch_env", -5000.0, 5000.0, 0.0, "Hz added to the note at its start, falling away with pitch_decay: the click on a pluck's attack"),
                 arg!("pitch_decay", 0.1, 2000.0, 5.0, "ms pitch_env takes to fall away, timed like an envelope stage"),
                 arg!("glide", 0.0, 5000.0, 0.0, "ms a note written `~note` takes to slide to its pitch from the one sounding, in a straight line in pitch and without starting again; written on any oscillator it slides the whole voice. 0 or unset, `~note` starts a new note"),
                 SOURCE_PAN],
        waveform: true, rhythm: false, in_chains: false,
        doc: "Oscillator that follows the played note. Waveform word: sine | saw | square | triangle | pulse. Has analog drift." },
    NodeDefSpec { name: "fixosc", aliases: &[], category: Category::Source, positional: OSC_POS, named: &[PULSE_WIDTH, SOURCE_PAN],
        waveform: true, rhythm: false, in_chains: false, doc: "Fixed-frequency oscillator (ignores the note), for metallic stacks." },
    NodeDefSpec { name: "pitch_osc", aliases: &[], category: Category::Source,
        positional: &[arg!("start_freq", 1.0, 20000.0, 300.0, "Hz at trigger"), arg!("end_freq", 1.0, 20000.0, 55.0, "Hz it decays to"), arg!("decay", 0.9, 0.99999, 0.995, "per-sample pitch decay factor, at 44.1 kHz")],
        named: &[
            arg!("decay", 0.9, 0.99999, 0.995, "per-sample pitch decay factor, at 44.1 kHz"),
            arg!("mid", 1.0, 20000.0, 20000.0, "Hz between start and end where a fast first stage hands over to the slow one; unset, one stage"),
            arg!("fast", 0.9, 0.99999, 0.99, "per-sample decay factor of the fast stage, start to mid, at 44.1 kHz"),
            PULSE_WIDTH,
        ],
        waveform: true, rhythm: false, in_chains: false,
        doc: "Pitch-sweeping oscillator for kicks and toms. `mid=` splits the sweep in two: a snap from start to mid at `fast=`, then the body from mid to end at `decay`: `pitch_osc sine(1200, 49, 0.9993, mid=160, fast=0.97)`." },
    NodeDefSpec { name: "kick", aliases: &[], category: Category::Source,
        positional: &[arg!("note", 20.0, 200.0, 50.0, "Hz the body settles on; a note name works too: kick(A1)")],
        named: &[
            arg!("start", 40.0, 5000.0, 800.0, "Hz the hit starts at, the top of the snap"),
            arg!("knee", 0.0, 2000.0, 0.0, "Hz where the snap hands over to the body, over the note by more than 10% and at most start; 0 or unset, three times the note"),
            arg!("snap", 0.1, 100.0, 6.0, "ms the snap takes to fall to within 10% of the knee"),
            arg!("chirp", 0.0, 12000.0, 0.0, "Hz of a third, fastest stage over the start: the tick of pitch in the first milliseconds of a hit; 0 or unset, none"),
            arg!("chirp_time", 0.1, 20.0, 1.0, "ms the chirp takes to fall to within 10% of the start"),
            arg!("body", 1.0, 1000.0, 60.0, "ms from the hit until the pitch is within 10% of the note: what `tatum analyze` reports as the sweep"),
            arg!("attack", 0.0, 20.0, 0.0, "ms the level takes to rise; 0 starts at full"),
            arg!("hold", 0.0, 2000.0, 60.0, "ms the body stays at full level before it falls"),
            arg!("sag", -24.0, 0.0, 0.0, "dB the level sinks across the hold, evenly in dB: a top that leans before the release takes it"),
            arg!("release", 5.0, 5000.0, 180.0, "ms from the end of the hold to -60 dB, where the voice ends"),
            arg!("phase", 0.0, 90.0, 0.0, "degrees the sine starts at: 0 rises from silence, 90 starts at the top, more punch and a click"),
            arg!("click", -80.0, 0.0, -80.0, "dB of a short noise click against the body; -80 is none"),
            arg!("tone", 500.0, 12000.0, 3000.0, "Hz the click is centred on"),
            arg!("drive", 0.0, 1.0, 0.0, "tanh saturation of the body, clean to heavy, at the same peak level; the tail saturates less than the hit"),
            arg!("vary", 0.0, 0.2, 0.0, "share the hold and the release sway by from hit to hit, slowly and the same on every play: 0.03 is 3%, the breath of a hypnotic pulse; 0, every hit the same"),
            arg!("vary_pitch", 0.0, 0.1, 0.0, "share the whole sweep sways by in pitch from hit to hit, slowly and the same on every play: 0.01 is about a sixth of a semitone; 0, every hit the same"),
            arg!("heard", 0.0, 1.0, 0.0, "1: the note given is the note the kick is heard as, the sweep included, and the note it settles on is found under it, a fourth under on the default shape; an error when 20 Hz is not low enough. A model from the arguments, drive included, that knows nothing of the click or of what comes after the node. 0: the note it settles on"),
        ],
        waveform: false, rhythm: false, in_chains: false,
        doc: "A whole kick in one node, written in the units a kick is thought in: the note it lands on, how long the snap and the body take in ms, and its level held then released. It plays every hit the same, sample for sample, whatever the note's length, unless `vary=` or `vary_pitch=` sway it, and the voice ends when it does. `kick(A1, body=70ms, hold=90ms, release=150ms)`. `chirp=` adds a third, faster stage on top for the tick of the attack, and `sag=` lets the held top lean. Write it with its parentheses, `kick()`, so a node named `kick` stays a name." },
    NodeDefSpec { name: "tom", aliases: &[], category: Category::Source,
        positional: &[arg!("note", 40.0, 1000.0, 110.0, "Hz the body settles on; a note name works too: tom(A2)")],
        named: &[
            arg!("start", 0.0, 4000.0, 0.0, "Hz the hit starts at, over the note by more than 10%; 0 or unset, 1.6 times the note"),
            arg!("drop", 1.0, 500.0, 40.0, "ms from the hit until the pitch is within 10% of the note"),
            arg!("hold", 0.0, 1000.0, 20.0, "ms the body stays at full level before it falls"),
            arg!("release", 5.0, 5000.0, 250.0, "ms from the end of the hold to -60 dB, where the voice ends"),
            arg!("click", -80.0, 0.0, -80.0, "dB of a short noise click against the body, the stick on the head; -80 is none"),
            arg!("tone", 500.0, 12000.0, 2500.0, "Hz the click is centred on"),
            arg!("drive", 0.0, 1.0, 0.0, "tanh saturation of the body, clean to heavy, at the same peak level; the tail saturates less than the hit"),
            arg!("vary", 0.0, 0.2, 0.0, "share the hold and the release sway by from hit to hit, slowly and the same on every play; 0, every hit the same"),
        ],
        waveform: false, rhythm: false, in_chains: false,
        doc: "A whole tom in one node: a sine that drops onto its note, held and then released, timed in ms. It is the kick's machinery with one fall, so it plays every hit the same, sample for sample, whatever the note's length, and the voice ends when it does. `tom(A2, drop=40ms, release=250ms)`; three of them a few notes apart are a set of toms. Write it with its parentheses, `tom()`, so a node named `tom` stays a name." },
    NodeDefSpec { name: "hat", aliases: &[], category: Category::Source,
        positional: &[],
        named: &[
            arg!("decay", 5.0, 5000.0, 60.0, "ms from the hit until it is 60 dB down, where the voice ends: 40 to 90 is closed, 250 and up is open"),
            arg!("band", 1000.0, 16000.0, 8000.0, "Hz the band it sounds in is centred on: its colour"),
            arg!("floor", 200.0, 12000.0, 6000.0, "Hz under which it is cut; lower lets the clank of the metal through"),
            arg!("noise", 0.0, 1.0, 0.3, "share of noise against the metal: 0 is the six square partials alone, 1 is noise alone; `noise=30%` reads the same as 0.3"),
            arg!("pitch", 100.0, 1000.0, 205.0, "Hz of the lowest of the six partials; the other five follow it"),
            arg!("vary", 0.0, 0.3, 0.0, "share the decay sways by from hit to hit, slowly and the same on every play; 0, every hit the same samples. Over 0, at any share, the metal also starts each hit from another of its 29 places, which is an accent from hit to hit that the share does not scale: about 1.5 dB either way on `hat()`, more on a hat of a few ms"),
        ],
        waveform: false, rhythm: false, in_chains: false,
        doc: "A whole hat in one node: six square partials that share no harmonic (the idea of the 606 and the 808) and noise, through a band and a highpass, falling 60 dB in `decay=` from the hit. The note's length does not cut it or stretch it, and the voice ends when it does: `hat(decay=45ms)` is closed and `hat(decay=320ms)` open on a step of any length. Not tuned to the note: any note plays it. Every hat comes out as loud as `hat()` whatever its band, floor, pitch and noise, and at any rate the engine is built for: the colour is not also the volume, and no hit goes over 0.95 of full scale: a peak higher than the ones its level was found from, late in a long hit or on one that sways, is held there, a few samples of a hit at the most (up to 3.9 dB off the top of a peak, measured). Its level is found when the line is compiled, at a cost that does not grow with `decay=`. On an engine built under 44.1 kHz the partials and the band are held under 0.45 of its rate. Write it with its parentheses, `hat()`, so a node named `hat` stays a name." },
    NodeDefSpec { name: "snare", aliases: &[], category: Category::Source,
        positional: &[arg!("note", 80.0, 500.0, 185.0, "Hz the body settles on; a note name works too: snare(F#3)")],
        named: &[
            arg!("snap", 0.5, 50.0, 8.0, "ms the body's pitch takes to drop onto the note from 1.7 times over it (to within 10%): short is a crack, long a thud"),
            arg!("body", 10.0, 2000.0, 120.0, "ms the body takes to fall 60 dB"),
            arg!("wires", 10.0, 3000.0, 180.0, "ms the wires take to fall 60 dB"),
            arg!("band", 500.0, 12000.0, 4500.0, "Hz the wires' noise is centred on"),
            arg!("balance", 0.0, 1.0, 0.5, "share of wires against body: 0 is the drum with its wires off, 1 the wires alone; `balance=60%` reads the same as 0.6"),
            arg!("drive", 0.0, 1.0, 0.0, "tanh saturation of the whole hit, clean to heavy, at the same peak level"),
            arg!("vary", 0.0, 0.3, 0.0, "share the body's and the wires' decays sway by from hit to hit, slowly and the same on every play; 0, every hit the same samples"),
        ],
        waveform: false, rhythm: false, in_chains: false,
        doc: "A whole snare in one node: a body of two sines a struck head's interval apart (the second 1.593 times the first, dying twice as fast) that drops onto its note, and noise in a band for the wires, each with its own decay. It plays whole whatever the note's length and the voice ends when both are 60 dB down. `snare(F#3, body=120ms, wires=180ms, balance=50%)`. Write it with its parentheses, `snare()`, so a node named `snare` stays a name." },
    NodeDefSpec { name: "clap", aliases: &[], category: Category::Source,
        positional: &[],
        named: &[
            arg!(whole "bursts", 1.0, 8.0, 4.0, "how many bursts of noise, the last one, which rings out, included"),
            arg!("spacing", 2.0, 50.0, 11.0, "ms from the start of one burst to the start of the next; each is 20 dB down when the next comes"),
            arg!("tail", 10.0, 3000.0, 220.0, "ms the last burst takes to fall 60 dB, where the voice ends"),
            arg!("band", 300.0, 8000.0, 1200.0, "Hz the noise is centred on"),
            arg!("vary", 0.0, 0.3, 0.0, "share the spacing and the tail sway by from hit to hit, each on its own slow drift and the same on every play; 0, every hit the same samples"),
        ],
        waveform: false, rhythm: false, in_chains: false,
        doc: "A whole clap in one node: a few short bursts of noise in a band, a few ms apart, as hands that do not land at once, and the last one ringing out. It plays whole whatever the note's length and the voice ends when the tail is 60 dB down. `clap(bursts=4, spacing=11ms, tail=220ms)`. Not tuned to the note: any note plays it. Write it with its parentheses, `clap()`, so a node named `clap` stays a name." },
    NodeDefSpec { name: "noise", aliases: &[], category: Category::Source, positional: &[], named: &[SOURCE_PAN],
        waveform: false, rhythm: false, in_chains: false, doc: "White noise." },
    NodeDefSpec { name: "lfo", aliases: &[], category: Category::Source,
        positional: &[arg!("rate", 0.01, 50.0, 1.0, "Hz"), arg!("depth", -1.0, 1.0, 0.5, "amplitude; under zero, the same curve upside down: it falls where it rose")],
        named: &[
            arg!("bars", 0.0, 64.0, 0.0, "cycle length in bars of the song, in place of `rate` (which is then not read): 2 is one cycle every two bars, 0.25 one a beat. The cycle is read off the song's position, not counted from the note; 0, the free lfo"),
            arg!("phase", 0.0, 1.0, 0.0, "share of the cycle gone by on a bar line where a cycle begins, for an lfo with `bars=`: 0 rises from the middle there, 25% is at its top, 50% falls from the middle, 75% is at its bottom"),
        ],
        waveform: true, rhythm: false, in_chains: false, doc: "Low-frequency oscillator as a control signal. A sine, starting again with each note; its `rate` port lets another modulator speed it up and slow it down. `shape=` gives it another curve, `lfo(2, 0.5, shape=tri)` (or the word alone, `lfo(2, 0.5, tri)`): `sine` rises from the middle, `tri` a triangle that does the same, `saw` a ramp that rises from the bottom and drops (with a depth under zero it falls and jumps up), `square` high for the first half then low, `sh` a sample-and-hold, one random value a cycle between -depth and depth, other values on every note and the same on every render. With `bars=` it keeps the song's time instead: `lfo(1, 1, bars=2) > filt.cutoff` (the first number, the rate, is then not read) sweeps the filter an octave either way once every two bars, whatever notes play. Every note and every voice reads the same point of the same cycle, taken from where the song is, so short notes each catch the sweep where it has got to, a track that sat out a scene comes back in step, and a scene's `tempo` or a tempo edit turns it with the bars; the same live as in a render. It has no `rate` port then. Every shape works with `bars=`; its `sh` holds one value a cycle, the same for every voice." },
    NodeDefSpec { name: "vel", aliases: &[], category: Category::Source,
        positional: &[arg!("depth", -8.0, 8.0, 1.0, "what a note at full velocity puts out, in what the port it goes into counts in: octaves on `cutoff` and `pitch`, a share on `amount`; under zero, a harder note takes the port further down")],
        named: &[], waveform: false, rhythm: false, in_chains: false,
        doc: "How hard the note was struck, as a control signal held for the note: its velocity (0 to 1) times `depth`. `vel(2) > filt.cutoff` opens the filter by up to two octaves on the loudest notes and leaves the softest where the cutoff is written; into a `gain`'s `amount` port it makes a part of the sound follow the velocity twice over. `vel(-0.6) > filt.cutoff` is the other way round: the loudest notes 0.6 of an octave darker. A voice's level follows the velocity already, without it. Write it with its parentheses, `vel()`, so a node named `vel` stays a name." },
    NodeDefSpec { name: "key", aliases: &[], category: Category::Source,
        positional: &[arg!("depth", -8.0, 8.0, 1.0, "what a note an octave over `from` puts out, in what the port it goes into counts in: 1 into a `cutoff` port and the filter follows the note octave for octave, 0.5 half as far, under zero the other way")],
        named: &[arg!("from", 8.0, 20000.0, 261.625_58, "Hz of the note it reads 0 on, where the port is left as written; a note name works too: from=F#2. Unset, middle C (C4)")],
        waveform: false, rhythm: false, in_chains: false,
        doc: "The pitch of the note, as a control signal: the octaves the note sits over `from` (under it, negative) times `depth`. `key(1, from=F#2) > filt.cutoff` makes the filter follow the note: the cutoff written is what F#2 plays through, a note an octave up plays through twice that, so the brightness against the note is the same up and down the keyboard. It reads the pitch the voice is at, so it follows a `~note` slide with the oscillators; it does not read an oscillator's own `pitch=` offset, its `pitch` port or `analog`'s detune. Write it with its parentheses, `key()`, so a node named `key` stays a name." },
    NodeDefSpec { name: "rand", aliases: &[], category: Category::Source,
        positional: &[arg!("spread", -8.0, 8.0, 1.0, "how far from zero a value can land, in what the port it goes into counts in: octaves on `cutoff` and `pitch`, a share on `amount`; under zero, every value on the other side of zero")],
        named: &[
            arg!("bias", -1.0, 1.0, 0.0, "which way the values go: 0 both ways (-spread..spread), 1 only up (0..spread), -1 only down"),
            arg!("glide", 0.0, 10000.0, 0.0, "ms a newly drawn value takes to arrive from the one before, in a straight line; 0 jumps. Only a value drawn through the `draw` port glides: a note starts on its own"),
        ],
        waveform: false, rhythm: false, in_chains: false,
        doc: "One random value per note, held for the note: wired to a port, every note gets its own pitch, cutoff or level. The same song renders the same values every time, and no two notes share one. With a `dust` in its `draw` port it draws again on every impulse. `rand(0.5) > filt.cutoff` opens or closes the filter by up to half an octave, differently on each note. Write it with its parentheses, `rand()`, so a node named `rand` stays a name." },
    NodeDefSpec { name: "wander", aliases: &[], category: Category::Source,
        positional: &[arg!("rate", 0.01, 50.0, 1.0, "Hz: new destinations a second, on average; the curve turns about two thirds as often"), arg!("depth", -8.0, 8.0, 0.5, "how far from zero it goes, in what the port it goes into counts in; under zero, the same curve upside down")],
        named: &[arg!("jitter", 0.0, 1.0, 0.5, "share of unevenness in when it picks a new destination: 0 a steady clock, 1 as uneven as it gets; `jitter=50%` reads the same as 0.5")],
        waveform: false, rhythm: false, in_chains: false,
        doc: "A smooth random curve between -depth and depth that never repeats, as a control signal: a sweep that is not an LFO's. It runs free from the moment the song starts, whether or not its track is playing, and every voice reads the same curve, so a new note finds it where the song is and a chord moves as one; the same song renders the same curve every time. `wander(0.2hz, 1) > filt.cutoff` drifts the filter an octave either way over tens of seconds. Write it with its parentheses." },
    NodeDefSpec { name: "dust", aliases: &[], category: Category::Source,
        positional: &[arg!("density", DUST_DENSITY.0, DUST_DENSITY.1, 5.0, "Hz: impulses a second, on average")],
        named: &[
            arg!("jitter", 0.0, 1.0, 1.0, "share of randomness in the gaps: 1 as a Geiger counter (the gaps spread as wide as their mean), 0 a steady clock; `jitter=80%` reads the same as 0.8"),
            arg!("spread", 0.0, 60.0, 0.0, "dB between the loudest impulse and the quietest, each one drawn anywhere between; 0, all alike"),
            arg!("level", -40.0, 40.0, 0.0, "dB of the loudest impulse against one sample at full scale. A filter rings far quieter than the one sample that struck it, the more so the lower it is tuned and the higher its resonance, so a ping wants 20 to 35"),
        ],
        waveform: false, rhythm: false, in_chains: false,
        doc: "Impulses at random moments, off the grid, inside one held note: into a resonant `svf` or `ladder` each is a ping, and into a `rand`'s `draw` port each gives the ping a pitch of its own -- bubbles. Each note plays a different stream, and the same song renders the same streams every time. `dust(6hz, spread=12db, level=30db) > svf(900, 0.9, bandpass) as ping`, and an envelope after the filter: a voice lasts as long as its envelopes, so a dust with none plays nothing (`ping > adsr(0.005, 0.1, 1, 0.4) as amp`, `amp > out`). Its `rate` port moves the density inside the range one can be written in, 0.01 to 2000 Hz. Write it with its parentheses." },
    NodeDefSpec { name: "adsr", aliases: &[], category: Category::Envelope,
        positional: &[arg!("attack", 0.0, 10.0, 0.01, "seconds"), arg!("decay", 0.0, 30.0, 0.1, "seconds to fall within 60 dB of the sustain; up to 30, for a control envelope that takes its time: a pitch falling for ten seconds"), arg!("sustain", 0.0, 1.0, 0.7, "level"), arg!("release", 0.0, 30.0, 0.3, "seconds")],
        named: &[], waveform: false, rhythm: false, in_chains: false, doc: "Amplitude envelope; the last envelope before `out` gates the voice." },
    NodeDefSpec { name: "perc", aliases: &[], category: Category::Envelope,
        positional: &[arg!("attack", 0.0, 10.0, 0.001, "seconds"), arg!("decay", 0.0, 10.0, 0.3, "seconds")],
        named: &[], waveform: false, rhythm: false, in_chains: false, doc: "Percussive envelope: attack, decay, no sustain." },
    NodeDefSpec { name: "lowpass", aliases: &[], category: Category::Filter, positional: FILTER_POS, named: FILTER_ENV,
        waveform: false, rhythm: false, in_chains: true, doc: "12 dB biquad lowpass with optional cutoff envelope." },
    NodeDefSpec { name: "highpass", aliases: &[], category: Category::Filter, positional: FILTER_POS, named: FILTER_ENV,
        waveform: false, rhythm: false, in_chains: true, doc: "12 dB biquad highpass; use it to keep pads out of the sub." },
    NodeDefSpec { name: "bandpass", aliases: &[], category: Category::Filter, positional: FILTER_POS, named: FILTER_ENV,
        waveform: false, rhythm: false, in_chains: true, doc: "Biquad bandpass, as wide as its Q says wherever it sits and at any sample rate (a band of Q 6 is `cutoff / 6` Hz wide between its -3 dB points)." },
    NodeDefSpec { name: "ladder", aliases: &[], category: Category::Filter, positional: LADDER_POS, named: FILTER_ENV,
        waveform: false, rhythm: false, in_chains: true, doc: "Moog-style 4-pole ladder lowpass with drive. `cutoff` is where its four poles are: 12 dB down there with no resonance (3 dB down at 0.43 of it), and where it resonates; at resonance 1 it sings at the cutoff by itself. It runs at four times the sample rate." },
    NodeDefSpec { name: "svf", aliases: &[], category: Category::Filter, positional: SVF_POS, named: SVF_NAMED,
        waveform: true, rhythm: false, in_chains: true,
        doc: "Oberheim SEM-style 12 dB state-variable filter: `morph=` turns it from lowpass (0) through a notch (0.5) to highpass (1), and the word `bandpass` makes it the bandpass instead. Its cutoff can move at audio rate and stay finite, which is what the `cutoff` port needs from an oscillator; it is not level-safe there: a fast modulator through a `gain` of several octaves onto noise or other broadband sound can raise the output many times over (17 times the static filter's peak, measured with noise and a square two octaves up at `gain(10)`, resonance 1), so keep the depth to an octave or two or turn the voice down: `svf(400, 0.4, morph=0.2)`." },
    NodeDefSpec { name: "mix", aliases: &[], category: Category::Util, positional: &[], named: &[],
        waveform: false, rhythm: false, in_chains: false, doc: "Sums every node routed into it." },
    NodeDefSpec { name: "pan", aliases: &[], category: Category::Util,
        positional: &[arg!("position", -1.0, 1.0, 0.0, "-1 left to 1 right, 0 the middle")], named: &[],
        waveform: false, rhythm: false, in_chains: false,
        doc: "Puts what flows through it somewhere between the speakers, inside an instrument: it makes the instrument stereo, a voice at a time. `amp > pan(-0.3) as place`, `place > out`. Its `pan` port adds to the position, so `rand(0.8) > place.pan` puts every note somewhere of its own and an `lfo` or a `wander` moves it. What is placed is `x*(1-p)` on the left and `x*(1+p)` on the right: its middle is the same wherever it is, so nothing is lost in mono; all the way to a side it is 6 dB up in that speaker, 3 more than a track's equal-power `pan`, and the other speaker has what the 120 Hz floor leaves of it (7 dB under at 220 Hz, 26 dB at 1760 Hz). Under 120 Hz an instrument keeps everything in the middle. Whatever comes after it in the graph (a filter, an envelope) runs both channels. Write it with its parentheses." },
    NodeDefSpec { name: "gain", aliases: &[], category: Category::Util,
        positional: &[arg!("amount", 0.0, 10.0, 1.0, "linear multiplier")], named: &[],
        waveform: false, rhythm: false, in_chains: true, doc: "Linear gain. Inside an instrument its `amount` port lets a control signal move it, and on a control signal's way to a port (and only there) the amount may be under zero, down to -10, which turns the signal upside down: `env > gain(-1) > filt.cutoff` closes the filter as the envelope rises." },
    NodeDefSpec { name: "saturate", aliases: &["drive"], category: Category::Effect,
        positional: &[arg!("drive", 0.0, 10.0, 1.0, "input gain into the tanh; 0.3 warm, 2 heavy")], named: &[],
        waveform: false, rhythm: false, in_chains: true, doc: "tanh soft clipping, run at four times the sample rate so that what it makes past the top of the band does not fold back. It lifts quiet sound (`tanh(x * drive) / tanh(drive)`: +2.4 dB at drive 1, +9.6 dB at drive 3) and leaves an offset from a lopsided wave." },
    NodeDefSpec { name: "tape", aliases: &[], category: Category::Effect,
        positional: &[arg!("amount", 0.0, 1.0, 0.5, "share of a tired machine: what every argument below that is not written takes its value from. 0 is a wire with a 20 Hz low cut, 30% a good machine, 60% a worn one, 1 a tired cassette; `tape(60%)` reads the same as 0.6")],
        named: &[
            arg!("drive", 0.0, 10.0, 0.75, "gain into the soft ceiling, `1.5 * amount` when not written (0.75 at 50%). Quiet sound passes at its level and loud sound is rounded, a little lopsided (even harmonics too), the highs first: what is over 4 kHz goes in 8 dB up and is brought back after. 0 takes the ceiling out"),
            arg!("top", 1000.0, 20000.0, 10954.0, "Hz of the roll-off at the top, 12 dB an octave and 3 dB down at it: `20 kHz * 0.3^amount` when not written (13.9 kHz at 30%, 9.7 kHz at 60%, 6 kHz at 1). Never over 0.45 of the engine's rate"),
            arg!("low", 5.0, 400.0, 35.0, "Hz of the low cut, 12 dB an octave, with the head bump just over it (`3 dB * amount`): `20 + 30 * amount` when not written (35 Hz at 50%, 50 Hz at 1)"),
            arg!("wow", 0.0, 1.0, 0.125, "share of a slow (~0.5 Hz), wandering drift of the speed, the `delay` node's own, on the whole signal: up to about ±25 cents at 1. `amount / 4` when not written (±3 cents at 50%); `wow=30%` reads the same as 0.3. With it the node is late by the swing (0.5 ms at 50%, 3.7 ms at `wow=1`)"),
            arg!("flutter", 0.0, 1.0, 0.1, "share of a fast (~7 Hz), irregular tremble of the speed, up to about ±14 cents at 1. `amount / 5` when not written"),
            arg!("hiss", -100.0, -20.0, -63.0, "dB the hiss stands under the peaks the signal has had lately (not under full scale: it is the same hiss wherever the node stands and whatever the song is levelled to). `-78 + 30 * amount` when not written (-69 at 30%, -60 at 60%, -48 at 1); -100 is none. It stays between notes and is shut once the signal has fallen as far under its peaks as the hiss is: silence in is silence out, half a second later. Inside an instrument it follows the note down instead, and ends with it"),
        ],
        waveform: false, rhythm: false, in_chains: true,
        doc: "A tape machine, for a track's chain, a bus or the master: a soft ceiling that the highs reach first, wow and flutter on the whole signal, a low cut with a head bump, a roll-off at the top, and hiss. `tape(50%)` sets all of it from one knob; a written argument holds its own value whatever the knob says: `tape(30%, hiss=-50db)`, `tape(60%, wow=0, flutter=0)`. Antialiased as `saturate` is (four times the rate), and unlike it nothing is lifted: quiet sound comes out at its level. Left and right share the wow but for half a percent of it, so the stereo breathes and the mono sum loses nothing to speak of. Each side's hiss is its own, the same every render, and drawn from the name of the track, bus or master the node stands in, not from its place. `wet=` under 1 blends the tape's colour (ceiling, band, hiss) with the clean sound, and the transport carries both: no comb at any `wet`, and the wow and flutter are whole at any `wet` above 0. The node is late by its transport's swing and the song does not make up for it: 0.3 ms at 30%, 0.6 ms at 60%, 1 ms at 100%, 3.7 ms at `wow=1`. On the master that is nothing; on one track or bus that part is that late against the rest, and two layers of one sound with a tape on one of them comb (from about 800 Hz at 60%): put the tape where both pass, or write `wow=0, flutter=0` (0.1 ms). Inside an instrument every voice is a machine of its own, started with the note: a chord's notes do not push each other into the ceiling, each has its own hiss, which goes down with the note, and each finds the wow at a place of its own. It costs every sounding voice what it costs a chain (about 80 ns a stereo sample at 44.1 kHz, 2.8 times a `saturate`) and 6.5 KB: on the track's chain is where one machine takes the whole part." },
    NodeDefSpec { name: "chorus", aliases: &[], category: Category::Effect,
        positional: &[arg!("mix", 0.0, 1.0, 0.3, "wet amount")],
        named: &[
            arg!("rate", 0.01, 20.0, 1.2, "Hz of the sweep: 0.5 a slow turn, 1.2 as it comes, 8 and up a shimmer (with a small `depth`)"),
            arg!("depth", 0.0, 20.0, 5.0, "ms the delayed copy sweeps each way around `delay`; with `rate` it sets the detune, about `11 cents * rate * depth` at the steepest (64 cents as it comes: 1.2 Hz, 5 ms). Held 2 samples short of `delay` when it is written longer"),
            arg!("delay", 1.0, 40.0, 25.0, "ms where the delayed copy rests: 25 is a doubling, 3 to 8 the short line of a string machine or a Juno, whose notches sit wider apart"),
            arg!("bbd", 0.0, 1.0, 0.0, "share of bucket-brigade character on the delayed copy: a soft ceiling (`tanh`), a 12 dB lowpass that falls from 18 kHz to 10 kHz at 50% and 6 kHz at 100%, and a 6 dB low cut at `100 Hz * bbd`. 0 is the clean chorus; `bbd=50%` reads the same as 0.5. No hiss: silence in is silence out"),
        ],
        waveform: false, rhythm: false, in_chains: true,
        doc: "Chorus: a delayed copy whose delay sweeps, mixed with the sound. In a chain it is stereo, left and right sweeping in opposite directions as in a Juno; inside an instrument it is one channel unless a `pan` made the instrument stereo. `chorus(0.5)` is the clean one it has always been; `chorus(0.5, rate=0.5hz, depth=1.8ms, delay=3.5ms, bbd=50%)` is slow, short and dark, the pad of a 1990s ambient record. It moves the whole band, bass too: `mono(120hz)` after it keeps the low end in the middle." },
    NodeDefSpec { name: "bitcrush", aliases: &[], category: Category::Effect,
        positional: &[arg!("bits", 1.0, 16.0, 8.0, "bit depth"), arg!("rate", 0.0, 1.0, 0.0, "sample-rate reduction, 0 = none")], named: &[],
        waveform: false, rhythm: false, in_chains: true, doc: "Bit and sample-rate reduction." },
    NodeDefSpec { name: "compressor", aliases: &[], category: Category::Effect,
        positional: &[arg!("threshold", -60.0, 0.0, -3.0, "dB")],
        named: &[arg!("ratio", 1.0, 20.0, 3.0, "n:1"), arg!("attack", 0.0, 500.0, 20.0, "ms"), arg!("release", 1.0, 2000.0, 100.0, "ms"), arg!("makeup", 0.0, 4.0, 1.0, "linear gain after compression, written in dB: makeup=6db, up to +12 dB")],
        waveform: false, rhythm: false, in_chains: true, doc: "Feed-forward compressor." },
    NodeDefSpec { name: "capture", aliases: &[], category: Category::Effect,
        positional: &[arg!("bars", 0.25, 16.0, 2.0, "bars of audio to record")],
        named: &[
            arg!("start", 0.0, 512.0, 0.0, "bar the recording starts on"),
            arg!("speed", 0.05, 4.0, 1.0, "playback rate; 0.5 is half speed and an octave down"),
            arg!("reverse", 0.0, 1.0, 0.0, "1 plays the window backwards"),
            arg!("mix", 0.0, 1.0, 1.0, "wet amount against the live signal"),
        ],
        waveform: false, rhythm: false, in_chains: true,
        doc: "Record a window of this chain and loop it back, stretched or reversed. Passes the signal through until the window is full." },
    NodeDefSpec { name: "limiter", aliases: &[], category: Category::Effect,
        positional: &[arg!("threshold", 0.1, 1.0, 0.95, "output ceiling")], named: &[],
        waveform: false, rhythm: false, in_chains: true, doc: "Lookahead peak limiter, for one track or bus; on the master it is left out, the engine limits every song itself." },
    NodeDefSpec { name: "tilt", aliases: &[], category: Category::Effect,
        positional: &[arg!("amount", -1.0, 1.0, 0.0, "positive = darker (lows up, highs down), negative = brighter; 6 dB each way at 1")], named: &[],
        waveform: false, rhythm: false, in_chains: true, doc: "One-knob tilt EQ around 800 Hz: a low shelf up and a high shelf down by `6 dB * amount`. `tilt(0.2)` is +1.2 dB at 100 Hz and -1.2 dB at 10 kHz." },
    NodeDefSpec { name: "eq", aliases: &[], category: Category::Effect, positional: &[],
        named: &[arg!("low", -12.0, 12.0, 0.0, "dB shelf at 200 Hz"), arg!("mid", -12.0, 12.0, 0.0, "dB peak at 1 kHz"), arg!("high", -12.0, 12.0, 0.0, "dB shelf at 8 kHz")],
        waveform: false, rhythm: false, in_chains: true, doc: "Three-band EQ." },
    NodeDefSpec { name: "bell", aliases: &[], category: Category::Effect,
        positional: &[arg!("freq", 20.0, 20000.0, 1000.0, "Hz at the centre"), arg!("gain", -24.0, 24.0, 0.0, "dB"), arg!("q", 0.1, 18.0, 1.0, "width: 0.7 broad, 1.5 a band, 6 a notch")],
        named: &[arg!("q", 0.1, 18.0, 1.0, "width: 0.7 broad, 1.5 a band, 6 a notch")],
        waveform: false, rhythm: false, in_chains: true,
        doc: "Parametric bell at any frequency: `bell(300hz, -4db, 1.5)` takes the box out of a kick, `bell(50hz, 2db, 1)` lifts its fundamental." },
    NodeDefSpec { name: "lowshelf", aliases: &[], category: Category::Effect,
        positional: &[arg!("freq", 20.0, 20000.0, 100.0, "Hz at the corner"), arg!("gain", -24.0, 24.0, 0.0, "dB")], named: &[],
        waveform: false, rhythm: false, in_chains: true, doc: "Low shelf at any frequency: `lowshelf(80hz, 3db)`." },
    NodeDefSpec { name: "highshelf", aliases: &[], category: Category::Effect,
        positional: &[arg!("freq", 20.0, 20000.0, 8000.0, "Hz at the corner"), arg!("gain", -24.0, 24.0, 0.0, "dB")], named: &[],
        waveform: false, rhythm: false, in_chains: true, doc: "High shelf at any frequency: `highshelf(5khz, -3db)`." },
    NodeDefSpec { name: "clip", aliases: &[], category: Category::Effect,
        positional: &[arg!("drive", 0.1, 20.0, 1.0, "gain into the ceiling; 2 clips 6 dB off the peaks")],
        named: &[arg!("ceiling", -24.0, 0.0, 0.0, "dB where it cuts"),
                 arg!("exact", 0.0, 1.0, 0.0, "1 cuts once more at the sample rate itself, so that no sample tops the ceiling; what that last cut makes folds back (see the description)")],
        waveform: false, rhythm: false, in_chains: true,
        doc: "Hard clipper, antialiased (four times the sample rate): everything under the ceiling passes at its level, what goes over is cut flat. The density of a club kick: `clip(2)`, then level it after. `saturate` rounds instead of cutting. What comes out has no harmonics past the top of the band and its phase is not kept near the top of it, so the samples are not held under the ceiling: a low wave (a kick, a bass) stays within 0.3 dB of it, a wave driven to a square tops it by 2 to 3 dB from 1 kHz up, and noise or a hat by 6 to 9 dB, cut or not. The output stage holds the peak of the song. `exact=1` holds every sample under the ceiling with one more cut, which folds back like a plain clip wherever it has work to do: a 5 kHz sine at drive 4 goes from -73 dBc to -24 dBc of tones that are no harmonic of it, a 100 Hz one stays clean." },
    NodeDefSpec { name: "transient", aliases: &[], category: Category::Effect,
        positional: &[arg!("attack", -24.0, 24.0, 0.0, "dB on the hit"), arg!("sustain", -24.0, 24.0, 0.0, "dB on the tail")], named: &[],
        waveform: false, rhythm: false, in_chains: true,
        doc: "Transient shaper: the hit and the tail turned up or down whatever the level. `transient(6db, -4db)` is a harder, shorter kick; a steady tone passes." },
    NodeDefSpec { name: "glue", aliases: &[], category: Category::Effect,
        positional: &[arg!("amount", 0.0, 1.0, 0.5, "share of what it can do: 0 nothing, 50% about a dB on average and three off what stands out most, 1 heavy; `glue(40%)` reads the same as 0.4")],
        named: &[arg!("ratio", 1.0, 20.0, 2.0, "n:1 over the knee"),
                 arg!("attack", 0.1, 300.0, 30.0, "ms; 30 lets the front of a hit through, 3 holds it"),
                 arg!("release", 0.0, 3000.0, 0.0, "ms; 0 follows the programme: quick after one hit, slow after a loud passage. A written one is at least 10 ms: anything from 0 up to 10 plays as 10"),
                 arg!("hp", 0.0, 1000.0, 120.0, "Hz of the highpass in front of the detector, so that the kick's body does not duck the mix; 0 takes it out. A written one is at least 20 Hz: anything from 0 up to 20 plays as 20")],
        waveform: false, rhythm: false, in_chains: true,
        doc: "Bus compressor for the master (or a bus) with no threshold to set: it works on what stands over the loudest fifth of a second the song has had lately, so it does the same to a mix at any level (down to about -85 dBFS), and a break under a drop is left alone. Level detector (not peak), soft knee of 6 dB, never more than `8 dB * amount`, no makeup: the output stage levels the song after it. `master { in > glue(50%) > out }`; `wet=0.5` makes it parallel. The first hit of a drop after an opening with no hit in it (quiet, steady or a riser) is held more than the ones after it (0.5 dB at 50%, 1.2 at 100%, never over the range) while the reference catches up; a sound that rises from nothing at the start by 3 dB a second or more (a fade-in, a slow attack) is taken as the same sound steady is, once 150 ms have told it from a hit." },
    NodeDefSpec { name: "mono", aliases: &[], category: Category::Effect,
        positional: &[arg!("freq", 20.0, 1000.0, 120.0, "Hz under which everything goes to the middle")], named: &[],
        waveform: false, rhythm: false, in_chains: true,
        doc: "Bass mono: the difference between left and right is cut under `freq` at 12 dB an octave (3 dB down at it) and the middle is not touched, so the mono sum is the same and a sub that a chorus or a reverb had spread plays from both speakers alike: `master { in > mono(120hz) > out }`. For a chain; inside an instrument, where a voice is one channel, it passes the sound." },
    NodeDefSpec { name: "delay", aliases: &[], category: Category::Effect,
        positional: &[arg!("feedback", 0.0, 0.95, 0.3, "repeat level: how much of each repeat goes round again")],
        named: &[arg!("wow", 0.0, 1.0, 0.0, "share of a slow (~0.5 Hz), wandering drift of the delay time: the repeats sag and rise in pitch, up to about ±25 cents at 1; `wow=30%` reads the same as 0.3"),
                 arg!("flutter", 0.0, 1.0, 0.0, "share of a fast (~7 Hz), irregular tremble of the delay time, up to about ±18 cents at 1; `flutter=20%` reads the same as 0.2"),
                 arg!("damp", 0.0, 1.0, 0.0, "share by which each repeat is darker than the one before: a lowpass (6 dB an octave) on what is fed back, at 20 kHz just over 0, 2.8 kHz at 0.5, 400 Hz at 1; 0 takes it out. `damp=50%` reads the same as 0.5"),
                 arg!("low", 0.0, 1.0, 0.0, "share by which each repeat is thinner than the one before: a highpass (6 dB an octave) on what is fed back, at 20 Hz just over 0, 140 Hz at 0.5, 1 kHz at 1; 0 takes it out"),
                 arg!("drive", 0.0, 10.0, 0.0, "gain into a tanh on what is fed back, taken off again after it (`tanh(x * drive) / drive`): loud repeats are rounded and held under `1 / drive`, quiet ones pass as they are, nothing is lifted; 1 warm, 4 heavy, 0 takes it out"),
                 arg!("offset", -0.1, 0.1, 0.0, "share of the division the time is off the grid by: `offset=1.1%` (the same as 0.011) plays every repeat 1.1% late, a dotted eighth of 416.7 ms at 108 BPM as 421.3 ms, and a negative one early; 0 is on the grid. It is a share of the division, so it leans the same way at every tempo")],
        waveform: false, rhythm: true, in_chains: true,
        doc: "Tempo-synced delay, wet only: `delay(1/8, 0.4)` repeats every eighth note of the song's tempo and follows it when it changes; `3/16` is a dotted eighth, `1/12` an eighth triplet, and with no division it is 1/4. On a track's own chain give it a `wet=` under 1, or the track is heard only as its echoes; on a bus that tracks send to, leave it. Left feeds right and right feeds left. `wow` and `flutter` give it a bucket-brigade wobble, left and right drifting apart: `delay(1/8, 0.5, wow=30%, flutter=15%)`. `damp`, `low` and `drive` work on what is fed back, so they add up repeat after repeat, the way a tape or dub echo wears a sound down: `delay(3/16, 0.6, damp=50%, low=30%, drive=2)`; the first repeat is the sound as it went in. The drive is not oversampled: what it makes past the top of the band folds back, and `damp` takes most of that off again. Every line holds 4 seconds in a chain and 2 inside an instrument, whatever the division and the tempo, so a division is halved (until it fits) only when it is longer than that at the tempo playing: in a chain 1/1 under 60 BPM plays as 1/2, in an instrument 1/1 under 120 BPM or 1/2 under 60. `offset=` takes the time off the grid, as an echo set by ear on a hardware unit sits: `delay(3/16, 0.65, offset=1.1%)` repeats 1.1% later than the dotted eighth each time round, so the echoes drift behind the beat (the ninth is a tenth of a division late) rather than land on it; what is halved when it does not fit is the division with its offset. The same live, after a tempo edit or through a set's tempo ramp, as in a render; `tatum check` warns of it at the song's slowest tempo (`delay_too_long`). Memory at 44.1 kHz: 1.4 MB for each delay in a chain; inside an instrument 0.7 MB for each voice, 11.3 MB for each track that plays the instrument (16 voices), and a note that starts clears its voice's line, so on a bus is the cheap place for an echo." },
    NodeDefSpec { name: "autopan", aliases: &[], category: Category::Effect,
        positional: &[arg!("depth", 0.0, 1.0, 0.5, "0 = still, 1 = full left/right")],
        named: &[arg!("bars", 0.0, 64.0, 0.0, "cycle length in bars (tempo-synced)"), arg!("hz", 0.0, 20.0, 0.25, "free rate in Hz when bars is 0")],
        waveform: false, rhythm: false, in_chains: true, doc: "Slow stereo movement: `autopan(0.6, bars=4)`." },
    NodeDefSpec { name: "autowah", aliases: &["envfilter"], category: Category::Effect,
        positional: &[arg!("sens", 0.0, 1.0, 0.7, "how far the envelope pushes the sweep")],
        named: &[arg!("base", 20.0, 8000.0, 300.0, "Hz the filter rests at"),
                 arg!("range", 0.0, 12000.0, 2200.0, "Hz the envelope sweeps it through"),
                 arg!("peak", 0.0, 1.0, 0.75, "resonance; near 1 the filter rings on every attack"),
                 arg!("attack", 0.0, 500.0, 8.0, "ms the follower takes to rise"),
                 arg!("release", 1.0, 4000.0, 200.0, "ms it takes to fall"),
                 arg!("down", 0.0, 1.0, 0.0, "1 sweeps downward instead of up"),
                 arg!("wobble", 0.0, 6000.0, 0.0, "Hz the cutoff rings back and forth by, dying with the note"),
                 arg!("wobble_hz", 0.1, 30.0, 5.0, "how fast it rings")],
        waveform: true, rhythm: false, in_chains: true,
        doc: "Envelope filter, the auto-wah: a resonant filter the signal sweeps with its own envelope. `autowah(0.8, base=250hz, range=2500hz, peak=0.8)`. Add `lowpass`, `bandpass` or `highpass` as a word to pick the mode." },
    NodeDefSpec { name: "panenv", aliases: &[], category: Category::Effect,
        positional: &[arg!("depth", 0.0, 1.0, 0.6, "0 = still, 1 = full left/right")],
        named: &[arg!("attack", 0.0, 500.0, 5.0, "ms the follower takes to rise"), arg!("release", 1.0, 4000.0, 300.0, "ms it takes to fall")],
        waveform: false, rhythm: false, in_chains: true,
        doc: "Pans by the signal's own envelope, not an LFO: loud goes one way, the decay walks back. `panenv(0.7, release=400)`." },
    NodeDefSpec { name: "phaser", aliases: &[], category: Category::Effect,
        positional: &[arg!("mix", 0.0, 1.0, 0.5, "wet amount")],
        named: &[arg!("bars", 0.0, 64.0, 0.0, "sweep cycle in bars (tempo-synced)"), arg!("hz", 0.0, 10.0, 0.3, "free sweep rate when bars is 0"), arg!("stages", 2.0, 12.0, 6.0, "allpass stages; more = deeper notches"), arg!("feedback", 0.0, 0.9, 0.4, "resonance of the notches"), arg!("depth", 0.0, 1.0, 1.0, "sweep range")],
        waveform: false, rhythm: false, in_chains: true, doc: "Swept allpass phaser, the liquid pad effect: `phaser(0.5, bars=4)`. Right channel runs a quarter cycle behind." },
    NodeDefSpec { name: "vowel", aliases: &[], category: Category::Effect,
        positional: &[],
        named: &[arg!("bars", 0.0, 64.0, 0.0, "morph cycle in bars (tempo-synced)"), arg!("hz", 0.0, 10.0, 0.25, "free morph rate when bars is 0"), arg!("mix", 0.0, 1.0, 1.0, "wet amount")],
        waveform: true, rhythm: false, in_chains: true, doc: "Formant filter: `vowel(a)` holds a vowel, `vowel(a, o, bars=2)` morphs between two. Words: a e i o u." },
    NodeDefSpec { name: "reverb", aliases: &[], category: Category::Effect,
        positional: &[arg!("size", 0.0, 1.0, 0.5, "room size / decay")], named: &[],
        waveform: false, rhythm: false, in_chains: true, doc: "Plate reverb, wet only; use it on a bus." },
    NodeDefSpec { name: "hall", aliases: &[], category: Category::Effect,
        positional: &[arg!("size", 0.0, 1.0, 0.5, "decay time: 0.6 s at 0, 1.3 at 0.5, 4.4 at 0.88, 14.5 at 1")],
        named: &[arg!("damp", 0.0, 1.0, 0.6, "share by which the highs die sooner than the middle: they last 0.9 of its time at 0, a quarter at 0.6, a tenth at 1"),
                 arg!("low", 0.0, 1.0, 0.0, "share by which the lows (under 200 Hz) die sooner than the middle: as long at 0, a quarter of its time at 1"),
                 arg!("mod", 0.0, 1.0, 0.3, "share of the slow breathing of the tank's lines (0.8 ms at 1) that keeps the tail from standing on a note; 0 stands still"),
                 arg!("predelay", 0.0, 100.0, 0.0, "ms of silence before the reverb starts"),
                 arg!("attack", 0.0, 300.0, 0.0, "ms over which the tail builds up instead of standing whole from the first 40 ms: the sound enters as eight copies spread over that time, each stronger than the last. 0: none, and the render is what it was"),
                 arg!("air", 0.0, 1.0, 0.0, "share by which the highs (over 3 kHz) outlast the middle: at 1 they last 1.5 times its time (at 6 kHz; more above it) whatever `damp` says, and part of the way below 1. 0: `damp` alone"),
                 arg!("grain", 0.0, 1.0, 0.0, "share of an early digital reverb in it: the top stops at 14 kHz falling to 9 at 1, the tank keeps few bits of each number (down to 7 at 1: a grit some 60 dB under the tail that rides it and ends with it), it is fed the sound itself and heard through 4 places a side so a click's first echoes come apart, and its lines breathe up to three times as far, twice as fast. 0: none")],
        waveform: false, rhythm: false, in_chains: true, doc: "Hall reverb, wet only; use it on a bus or a track's chain: `hall(0.6, damp=40%, predelay=20ms)`. Inside an instrument it is one reverb for every voice (3.4 MB per instrument, 5 MB with an `attack`, whose line every voice has its own) and its tail is cut when the note's envelope ends. Starts on the sound (1 ms), a dense, moving tail with nothing in common between left and right. A box of the early nineties: `hall(0.8, damp=20%, attack=120ms, grain=60%)`. The same reverb as the send's (the top-level `reverb` line)." },
];

/// A modulation input on a node inside an `instrument` graph: `src > a.fm`.
#[derive(Debug, Clone, Copy)]
pub struct Port {
    pub name: &'static str,
    pub doc: &'static str,
}

const OSC_PORTS: &[Port] = &[
    Port {
        name: "fm",
        doc: "linear FM, the cross-mod: 1.0 swings the frequency a whole carrier either way; stops at 0 Hz",
    },
    Port { name: "pitch", doc: "exponential pitch in octaves: 1.0 is an octave up, 1/12 a semitone" },
    Port { name: "sync", doc: "hard sync: restarts the cycle each time what comes in crosses zero going up" },
    Port { name: "width", doc: "added to `width=`, kept within 0.05..0.95: PWM; pulse only" },
];
const CUTOFF_PORT: Port =
    Port { name: "cutoff", doc: "octaves on top of the cutoff, retuned every sample: 1.0 is an octave up" };

/// The densities a `dust` takes, which its `rate` port stays inside.
const DUST_DENSITY: (f32, f32) = crate::graph::node::DustState::DENSITY;

const RATE_PORT: Port = Port {
    name: "rate",
    doc: "octaves on top of its rate: 1.0 is twice as fast, -1.0 half; one modulator moving another",
};

const ATTACK_PORT: Port = Port {
    name: "attack",
    doc: "octaves of time on top of the attack, read once as the note starts: 1.0 is twice as long, -1.0 half, within 4 either way",
};
const DECAY_PORT: Port = Port {
    name: "decay",
    doc: "octaves of time on top of the decay, read once as the note starts: `vel(1) > amp.decay` and the loudest notes ring twice as long",
};
const RELEASE_PORT: Port =
    Port { name: "release", doc: "octaves of time on top of the release, read once as the note starts" };
const HIT_DECAY_PORT: Port = Port {
    name: "decay",
    doc: "octaves of time on top of how long the hit rings (a kick's or a tom's hold and release, a hat's decay, a snare's body and wires, a clap's tail), read once as the hit starts: 1.0 is twice as long, within 4 either way",
};
const HIT_PITCH_PORT: Port = Port {
    name: "pitch",
    doc: "octaves on top of the hit's pitch (a kick's or a tom's whole sweep, a hat's partials, a snare's note), read once as the hit starts: 1/12 is a semitone up",
};

/// The ports each node has. A node not listed has none.
pub const PORTS: &[(&str, &[Port])] = &[
    ("osc", OSC_PORTS),
    ("fixosc", OSC_PORTS),
    // Not the biquads: a `lowpass`, `highpass` or `bandpass` retuned every
    // sample is unstable, and runs off to infinity under an oscillator.
    ("ladder", &[CUTOFF_PORT]),
    (
        "svf",
        &[
            CUTOFF_PORT,
            Port { name: "morph", doc: "added to `morph=`, kept within 0..1; not with `bandpass`" },
            Port {
                name: "ring",
                doc: "octaves of time on top of `ring=`, which has to be written: 1.0 rings twice as long, -1.0 half, within 4 either way and 0.5 ms to 500 ms",
            },
        ],
    ),
    ("adsr", &[ATTACK_PORT, DECAY_PORT, RELEASE_PORT]),
    ("perc", &[ATTACK_PORT, DECAY_PORT]),
    ("kick", &[HIT_DECAY_PORT, HIT_PITCH_PORT]),
    ("tom", &[HIT_DECAY_PORT, HIT_PITCH_PORT]),
    ("hat", &[HIT_DECAY_PORT, HIT_PITCH_PORT]),
    ("snare", &[HIT_DECAY_PORT, HIT_PITCH_PORT]),
    ("clap", &[HIT_DECAY_PORT]),
    ("lfo", &[RATE_PORT]),
    ("dust", &[RATE_PORT]),
    (
        "rand",
        &[Port {
            name: "draw",
            doc: "draws a new value each time what comes in rises through zero: `dust(5) as d`, `d > r.draw`",
        }],
    ),
    (
        "pan",
        &[Port {
            name: "pan",
            doc: "added to the position, kept within -1..1: a `rand` places each note, an `lfo` or a `wander` moves it",
        }],
    ),
    (
        "gain",
        &[Port {
            name: "amount",
            doc: "a share on top of the amount: 0.1 is 10% more, -0.5 half, -1 and under silence; tremolo, or a level that differs per note",
        }],
    ),
];

/// The nodes that put out a control signal rather than sound: wired into a
/// port they move it, and wired into the sound as well they would sit in it
/// as DC, which the compiler refuses.
pub fn is_control(kind: &str) -> bool {
    matches!(kind, "lfo" | "rand" | "wander" | "key")
}

/// The words that make an `svf` the bandpass.
pub const SVF_BANDPASS: &[&str] = &["bandpass", "bp"];

/// Whether a node written with these words has `port`, of the ports its kind
/// lists: `width` is a pulse's, and the bandpass `svf` has no `morph`. The
/// compiler and the sound designer both ask here, so they cannot disagree.
pub fn port_fits(port: &str, has_word: impl Fn(&str) -> bool) -> bool {
    match port {
        "width" => has_word("pulse"),
        "morph" => !SVF_BANDPASS.iter().any(|w| has_word(w)),
        _ => true,
    }
}

pub fn ports(kind: &str) -> &'static [Port] {
    let name = lookup(kind).map_or(kind, |d| d.name);
    PORTS.iter().find(|(n, _)| *n == name).map_or(&[], |(_, p)| p)
}

/// The universal chain-node option: dry/wet, where 0 bypasses.
pub const WET: &str = "wet";

/// Whether a node reads what is wired into its input. A source -- the
/// oscillators, the noise, the LFO, the whole drums -- makes its own signal
/// and reads nothing: the compiler refuses a plain connection into one, and
/// one in a chain of effects, and the designer offers neither. An envelope
/// does take input, through its VCA. A kind it does not know, it leaves to
/// the error that kind gets.
pub fn takes_input(kind: &str) -> bool {
    lookup(kind).is_none_or(|d| d.category != Category::Source)
}

pub fn lookup(kind: &str) -> Option<&'static NodeDefSpec> {
    NODES.iter().find(|n| n.name == kind || n.aliases.contains(&kind))
}

pub fn suggest(kind: &str) -> Option<&'static str> {
    let mut best: Option<(usize, &'static str)> = None;
    for n in NODES {
        let d = crate::params::levenshtein(kind, n.name);
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, n.name));
        }
    }
    best.filter(|(d, _)| *d <= (kind.len() / 3).max(2)).map(|(_, n)| n)
}

fn param_value(p: &Param) -> Option<f32> {
    match p {
        Param::Float(v) => Some(*v),
        Param::Expr(e) => Some(e.eval()),
        _ => None,
    }
}

/// Check a node's arguments. Returns every problem found, empty when valid.
pub fn validate(kind: &str, params: &[Param]) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(spec) = lookup(kind) else {
        let mut msg = format!("unknown node '{}'", kind);
        if let Some(s) = suggest(kind) {
            msg.push_str(&format!(". Did you mean '{}'?", s));
        }
        errors.push(msg);
        return errors;
    };

    let mut positional_idx = 0usize;
    for p in params {
        match p {
            Param::Float(_) | Param::Expr(_) => {
                let v = param_value(p).unwrap_or(0.0);
                match spec.positional.get(positional_idx) {
                    Some(arg) => errors.extend(arg.problem(spec.name, v)),
                    None => errors.push(format!(
                        "{}: too many positional arguments ({} takes {})",
                        spec.name,
                        spec.name,
                        spec.positional.len()
                    )),
                }
                positional_idx += 1;
            }
            // `wet` is universal on anything that can sit in a chain: 0 bypasses
            // the node and skips its processing, 1 is the node alone, and the
            // values between blend it against the dry signal. It is the lever a
            // live set uses to switch an effect in and out without a swap, so it
            // has to exist on every node rather than the few that declare a
            // `mix` of their own -- and it is a different thing from those, which
            // are the node's internal wet amount.
            Param::Named(name, v) if name == WET && spec.in_chains => {
                if *v < 0.0 || *v > 1.0 {
                    errors.push(format!("{}: wet = {} is out of range (0..1)", spec.name, v));
                }
            }
            Param::Named(name, v) => match spec.named.iter().find(|a| a.name == name) {
                Some(arg) => errors.extend(arg.problem(spec.name, *v)),
                None => {
                    let known: Vec<&str> = spec.named.iter().map(|a| a.name).collect();
                    errors.push(if known.is_empty() {
                        format!("{}: takes no named options, got '{}'", spec.name, name)
                    } else {
                        format!("{}: unknown option '{}' (expected {})", spec.name, name, known.join(", "))
                    });
                }
            },
            Param::Waveform(w) => {
                if !spec.waveform {
                    errors
                        .push(format!("{}: unexpected word '{}' (arguments are numbers or name=value)", spec.name, w));
                }
            }
            Param::RhythmDiv(_, _) => {
                if !spec.rhythm {
                    errors.push(format!("{}: does not take a rhythm division", spec.name));
                }
            }
        }
    }
    errors
}

/// Markdown reference of every node.
pub fn markdown() -> String {
    let mut out = String::from("## effects and nodes\n\n");
    out.push_str("Used in chains (`out > saturate(0.3) > master`, buses, `master { in > ... > out }`) and,\n");
    out.push_str("for sources and envelopes, inside `instrument { }` graphs. Positional arguments in order,\n");
    out.push_str("then `name=value` options. Unknown names and out-of-range values are compile errors.\n\n");
    out.push('\n');
    out.push_str("Two options apply to every node that can sit in a chain, on top of the ones\n");
    out.push_str("listed below:\n\n");
    out.push_str("- `wet=` 0..1 (default 1) — dry/wet. At 0 the node is **bypassed**: it is not\n");
    out.push_str("  processed at all, so a chain of effects that are switched off costs nothing.\n");
    out.push_str("  At 1 it replaces the signal, and in between it is blended against the dry.\n");
    out.push_str("  Changing only `wet=` applies inside the bar with no hot-swap, so it is how a\n");
    out.push_str("  live set switches an effect in and out without restarting the voices.\n");
    out.push_str("  It is a different thing from the `mix` that `phaser` and `vowel` declare,\n");
    out.push_str("  which is those nodes' own internal wet amount.\n");
    out.push_str("- `as <name>` — name the node, after the closing parenthesis:\n");
    out.push_str("  `> autowah(0.9, base=450hz) as wah`. A name is what `auto <track>.<name> wet`\n");
    out.push_str("  points at, and it survives someone inserting another node earlier in the\n");
    out.push_str("  chain, which a position does not. Two nodes in one chain cannot share a name.\n\n");
    out.push_str("| node | where | arguments | options | description |\n");
    out.push_str("|------|-------|-----------|---------|-------------|\n");
    for n in NODES {
        let mut args: Vec<String> =
            n.positional.iter().map(|a| format!("`{}` {} (default {})", a.name, a.range(), a.default)).collect();
        if n.waveform {
            args.push(String::from("waveform word"));
        }
        if n.rhythm {
            args.push(String::from("division like `1/8`"));
        }
        let opts: Vec<String> =
            n.named.iter().map(|a| format!("`{}=` {} (default {}), {}", a.name, a.range(), a.default, a.doc)).collect();
        let name = if n.aliases.is_empty() {
            format!("`{}`", n.name)
        } else {
            format!("`{}` / `{}`", n.name, n.aliases.join("` / `"))
        };
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            name,
            if n.in_chains { "chain, graph" } else { "graph" },
            if args.is_empty() { String::from("none") } else { args.join("; ") },
            if opts.is_empty() { String::from("none") } else { opts.join("; ") },
            n.doc
        ));
    }
    out.push('\n');
    out.push_str("### modulation ports\n\n");
    out.push_str("Inside an `instrument` graph a connection can land on a node's port instead of its\n");
    out.push_str("input: `lfo(0.3, 0.2) > a.width` does not feed `a` a signal, it moves one of its knobs\n");
    out.push_str("every sample by the value coming in. Write the port after the node's name, with a dot\n");
    out.push_str("or a space; it ends the chain. Several connections into one port add up, and a `gain`\n");
    out.push_str("on the way sets how far: `b > gain(0.5) > a.fm`. An envelope nothing flows into, wired\n");
    out.push_str("towards a port, is a control source: `adsr(0.001, 0.4, 0, 0.2) as fenv` then\n");
    out.push_str("`fenv > gain(2) > filt.cutoff` sweeps two octaves per note. A port is one-way: a loop\n");
    out.push_str("through one (`a > a.fm`, or `a > b.fm` with `b > a.fm`) is refused like any other loop.\n");
    out.push_str("The biquads (`lowpass`, `highpass`, `bandpass`) have no `cutoff` port, because they go\n");
    out.push_str("unstable retuned every sample: use `svf` or `ladder`.\n\n");
    out.push_str("| node | port | what it does |\n");
    out.push_str("|------|------|--------------|\n");
    for (node, ports) in PORTS {
        for p in ports.iter() {
            out.push_str(&format!("| `{}` | `{}` | {} |\n", node, p.name, p.doc));
        }
    }
    out.push('\n');
    out.push_str("### arguments that move while the song plays\n\n");
    out.push_str("An `auto` lane or a knob names an argument of a node as `<owner> <node> <argument>`: the\n");
    out.push_str("owner is a track, a bus, `master` or an instrument, the node is the name it was given\n");
    out.push_str("with `as`, and the argument is one of these, in the unit and the range the table above\n");
    out.push_str("gives it (`auto bass echo feedback 20% > 90%`, `cc 71 > lead filt resonance 90%..30%`).\n");
    out.push_str("A value arriving is taken there over about 10 ms, so a step in the control is not a\n");
    out.push_str("step in the sound. Every node of a chain also has its `wet`. The arguments not listed\n");
    out.push_str("(a division, a count of stages, a time a line is built for) are set when the song is\n");
    out.push_str("built and do not move.\n\n");
    out.push_str("| node | moves |\n");
    out.push_str("|------|-------|\n");
    for n in NODES {
        let moves = crate::dsl::compiler::reach::movable_args(n.name);
        if !moves.is_empty() {
            out.push_str(&format!("| `{}` | `{}` |\n", n.name, moves.join("`, `")));
        }
    }
    out.push('\n');
    out.push_str("### instrument settings\n\n");
    out.push_str("Lines of an `instrument { }` that set the whole instrument rather than a node of it.\n\n");
    out.push_str("| setting | range | default | what it does |\n");
    out.push_str("|---------|-------|---------|--------------|\n");
    for s in INSTRUMENT_SETTINGS {
        out.push_str(&format!("| `{}` | {} | {} | {} |\n", s.name, s.range, s.default, s.doc));
    }
    out.push('\n');
    out.push_str("### the send reverb\n\n");
    out.push_str("The top-level `reverb` line sets the reverb every track's `reverb_send` feeds, a hall (a diffuser\n");
    out.push_str("into a feedback delay network): `reverb size=0.65 damp=0.5 predelay=15 low=20% mod=30%`.\n");
    out.push_str("`attack`, `air` and `grain` shape it and change nothing unless written.\n");
    out.push_str("`size` and `damp` outside 0..1 are an error. `type=hall`, from when the send had two reverbs,\n");
    out.push_str("is still read and changes nothing; `type=classic` is an error, that reverb is gone.\n\n");
    out.push_str("| option | range | default | what it does |\n");
    out.push_str("|--------|-------|---------|--------------|\n");
    for s in SEND_REVERB {
        out.push_str(&format!("| `{}` | {} | {} | {} |\n", s.name, s.range, s.default, s.doc));
    }
    out.push('\n');
    out
}

/// A line of an `instrument { }` that sets the instrument itself.
pub struct InstrumentSetting {
    pub name: &'static str,
    pub range: &'static str,
    pub default: &'static str,
    pub doc: &'static str,
}

/// The options of the top-level `reverb` line.
pub const SEND_REVERB: &[InstrumentSetting] = &[
    InstrumentSetting {
        name: "size",
        range: "0..1 (or 0%..100%)",
        default: "0.3",
        doc: "Decay time: about 0.6 s at 0, 0.9 at 0.3, 1.3 at 0.5, 2.1 at 0.7, 4.4 at 0.88, 14.5 at 1.",
    },
    InstrumentSetting {
        name: "damp",
        range: "0..1 (or 0%..100%)",
        default: "0.6",
        doc: "How much sooner the highs die: over 3 kHz they last a share of the middle's time, 0.9 of it at 0, a quarter at 0.6, a tenth at 1, whatever the size.",
    },
    InstrumentSetting {
        name: "predelay",
        range: "0..100 (ms)",
        default: "0",
        doc: "Silence before the reverb starts, in milliseconds. At 0 it starts on the sound (1 ms after it).",
    },
    InstrumentSetting {
        name: "sidechain",
        range: "0..1",
        default: "0",
        doc: "How far the return ducks against the kick.",
    },
    InstrumentSetting {
        name: "low",
        range: "0%..100% (or 0..1)",
        default: "0",
        doc: "How much sooner the lows (under 200 Hz) die than the middle: as long at 0, half its time at 67%, a quarter at 100%. Keeps a long tail from filling the bass.",
    },
    InstrumentSetting {
        name: "mod",
        range: "0%..100% (or 0..1)",
        default: "30%",
        doc: "How far four of the tank's lines breathe in length (0.8 ms at 100%, each at its own rate under 1 Hz), so no resonance stays on a note. 0 stands still. A pass through a breathing line bends the pitch by up to 2 cents at 30% and 8 at 100%: high settings waver like a chorus.",
    },
    InstrumentSetting {
        name: "attack",
        range: "0..300 (ms)",
        default: "0",
        doc: "The tail builds up over this many milliseconds instead of standing whole 40 ms after the sound: the sound enters the reverb as eight copies spread over that time, each stronger than the last, so the reverb is some 15 dB down at first and at its level when the time is up. It leaves the hit clear without the gap a `predelay` makes. 0: none.",
    },
    InstrumentSetting {
        name: "air",
        range: "0%..100% (or 0..1)",
        default: "0",
        doc: "How far the highs (over 3 kHz) outlast the middle: at 100% they last 1.5 times its time (at 6 kHz; a little more above it, about 1.7 times at the very top) whatever `damp` says, and part of the way below 100%. With `damp` alone they never last longer than 0.9 of it. 0: `damp` alone.",
    },
    InstrumentSetting {
        name: "grain",
        range: "0%..100% (or 0..1)",
        default: "0",
        doc: "How much of an early digital reverb it is. The top stops at 14 kHz falling to 9 kHz at 100%; the tank keeps few bits of each number (down to 7 at 100%), a grit some 60 dB under the tail that rides it and ends with it; it is fed the sound itself and heard through 4 places a side instead of 16, so a click's first echoes come apart; and its lines breathe up to three times as far and twice as fast, read coarsely, so the highs waver. 0: none.",
    },
];

pub const INSTRUMENT_SETTINGS: &[InstrumentSetting] = &[
    InstrumentSetting {
        name: "gain",
        range: "any number",
        default: "1",
        doc: "Linear gain on every voice: `gain 0.5`. How loud the instrument is before the track's `level`. The designer's knob goes from 0 to 10.",
    },
    InstrumentSetting {
        name: "spread",
        range: "0%..100% (or 0..1)",
        default: "0",
        doc: "How far across the field the notes held together sit: `spread 60%`. They are always as far left as right: two notes a pair, a third in the middle, the next two a pair further out, and so on (the pairs at 100%: 40%, 70%, all the way, then 20%), so a chord of any count is as loud on one side as on the other. A note stays where it is, except the one a joining note leaves no place for (the middle note when a chord goes from three to four), which moves over 50 ms; notes struck together are placed before they are heard. One note alone is in the middle, so a line of single notes stays centred, and a chord sits the same way every time it is struck. It places the voices and changes nothing else: a `chorus`, `autopan`, `panenv`, `phaser`, `delay` or `reverb` inside the instrument stays the mono node it is (only a `pan` node or a `pan=` makes those run both channels), so the mono sum is the instrument without `spread` whatever it holds, to rounding (155 dB under the signal). Under 120 Hz the side falls away (9.5 dB down at 60 Hz) and what is left of it never puts a sound on the other side. 0 or unset: mono, and the render is what it was.",
    },
    InstrumentSetting {
        name: "analog",
        range: "0%..100% (or 0..1)",
        default: "0",
        doc: "How far the voices differ from each other and wander, as an analog polysynth's do: `analog 25%`. At 100% a voice sits up to 14 cents off the note and each oscillator 4 more, a filter's cutoff 8% and its resonance 0.04 off what is written, envelope times 10% and level 0.8 dB apart from card to card (a note plays on card `n mod 8`); each note starts its oscillators anywhere in their cycle, with its own attack and decay (5%) and level (0.4 dB); over time the oscillators' drift reaches 6 cents instead of 2 and cutoff (3%), pulse width (2% of the cycle) and level (0.5 dB) wander slowly. All in proportion below 100%: 25% is a well-kept instrument, 60% a tired one. Drum nodes, `pitch_osc` and `fixosc` keep their pitch and phase; oscillators tied by `fm` or `sync` are tuned and started as one. 0 or unset: nothing runs and the render is what it was.",
    },
];

/// JSON reference of every node.
pub fn json() -> String {
    let arg_json = |a: &Arg| {
        // `whole` is there only where it is true: the arguments that count.
        format!(
            "{{\"name\": \"{}\", \"min\": {}, \"max\": {}, \"default\": {}, {}\"doc\": \"{}\"}}",
            a.name,
            a.min,
            a.max,
            a.default,
            if a.whole { "\"whole\": true, " } else { "" },
            a.doc.replace('"', "\\\"")
        )
    };
    let mut out = String::from("[\n");
    for n in NODES.iter() {
        let pos: Vec<String> = n.positional.iter().map(arg_json).collect();
        let named: Vec<String> = n.named.iter().map(arg_json).collect();
        let aliases: Vec<String> = n.aliases.iter().map(|a| format!("\"{}\"", a)).collect();
        let ports: Vec<String> = ports(n.name)
            .iter()
            .map(|p| format!("{{\"name\": \"{}\", \"doc\": \"{}\"}}", p.name, p.doc.replace('"', "\\\"")))
            .collect();
        let moves: Vec<String> =
            crate::dsl::compiler::reach::movable_args(n.name).iter().map(|a| format!("\"{}\"", a)).collect();
        out.push_str(&format!(
            "  {{\"name\": \"{}\", \"aliases\": [{}], \"category\": \"{}\", \"in_chains\": {}, \"waveform\": {}, \"rhythm\": {}, \"positional\": [{}], \"named\": [{}], \"ports\": [{}], \"moves\": [{}], \"doc\": \"{}\"}}{}\n",
            n.name, aliases.join(", "), n.category.as_str(), n.in_chains, n.waveform, n.rhythm,
            pos.join(", "), named.join(", "), ports.join(", "), moves.join(", "), n.doc.replace('"', "\\\""),
            ","
        ));
    }
    // The lines that set a whole instrument, as rows of their own kind: a
    // reader of this list learns they exist, and one that only knows nodes
    // finds the fields it reads on every row.
    for (i, s) in INSTRUMENT_SETTINGS.iter().enumerate() {
        out.push_str(&format!(
            "  {{\"name\": \"{}\", \"aliases\": [], \"category\": \"instrument setting\", \"in_chains\": false, \"waveform\": false, \"rhythm\": false, \"positional\": [], \"named\": [], \"ports\": [], \"range\": \"{}\", \"default\": \"{}\", \"doc\": \"{}\"}}{}\n",
            s.name, s.range, s.default, s.doc.replace('"', "\\\""),
            if i + 1 < INSTRUMENT_SETTINGS.len() { "," } else { "" }
        ));
    }
    out.push_str("]\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::ast::Param;

    #[test]
    fn valid_and_invalid_arguments() {
        assert!(validate("compressor", &[Param::Float(-8.0), Param::Named("ratio".into(), 4.0)]).is_empty());
        let e = validate("compressor", &[Param::Float(-8.0), Param::Named("ration".into(), 4.0)]);
        assert!(e[0].contains("unknown option 'ration'"), "{:?}", e);
        let e = validate("saturate", &[Param::Float(0.3), Param::Float(1.0)]);
        assert!(e[0].contains("too many positional"), "{:?}", e);
        let e = validate("limiter", &[Param::Float(1.5)]);
        assert!(e[0].contains("out of range"), "{:?}", e);
        let e = validate("saturat", &[]);
        assert!(e[0].contains("Did you mean 'saturate'"), "{:?}", e);
        assert!(validate("drive", &[Param::Float(0.5)]).is_empty(), "alias");
        assert!(validate("delay", &[Param::RhythmDiv(1, 8), Param::Float(0.4)]).is_empty());
        let e = validate("reverb", &[Param::RhythmDiv(1, 8)]);
        assert!(e[0].contains("rhythm division"), "{:?}", e);
    }

    /// The JSON list carries the lines that set a whole instrument, after
    /// the nodes, and is still one well-formed list.
    #[test]
    fn the_json_has_the_instrument_settings() {
        let j = json();
        for s in INSTRUMENT_SETTINGS {
            let row = format!("{{\"name\": \"{}\", \"aliases\": [], \"category\": \"instrument setting\"", s.name);
            assert!(j.contains(&row), "`{}` is not in the JSON", s.name);
        }
        assert!(j.contains("\"name\": \"analog\""));
        // One row a line between the brackets, a comma after each but the last.
        let rows: Vec<&str> = j.lines().filter(|l| l.starts_with("  {")).collect();
        assert_eq!(rows.len(), NODES.len() + INSTRUMENT_SETTINGS.len());
        assert_eq!(j.lines().count(), rows.len() + 2);
        for (i, r) in rows.iter().enumerate() {
            assert_eq!(r.ends_with("},"), i + 1 < rows.len(), "row {i}: {r}");
            assert_eq!(r.matches('{').count(), r.matches('}').count());
            assert_eq!(r.matches('[').count(), r.matches(']').count());
        }
    }

    /// An argument that counts takes whole numbers only, and everything that
    /// shows the table says so: the error, the reference and the JSON.
    #[test]
    fn an_argument_that_counts_takes_whole_numbers() {
        let bursts = arg_at("clap", Some("bursts"), 0).unwrap();
        assert!(bursts.whole);
        for v in 1..=8 {
            assert!(validate("clap", &[Param::Named("bursts".into(), v as f32)]).is_empty(), "bursts={v}");
        }
        let e = validate("clap", &[Param::Named("bursts".into(), 3.513)]);
        assert_eq!(e, ["clap: bursts=3.513 is not a whole number; it takes one from 1 to 8"]);
        // Out of range is still said as out of range.
        let e = validate("clap", &[Param::Named("bursts".into(), 9.0)]);
        assert!(e[0].contains("out of range (1..8)"), "{e:?}");
        assert!(markdown().contains("`bursts=` 1..8 in whole numbers (default 4), how many bursts"), "the reference");
        assert!(json().contains("\"name\": \"bursts\", \"min\": 1, \"max\": 8, \"default\": 4, \"whole\": true,"));
        // The only one today. `phaser`'s `stages` and `bitcrush`'s `bits`
        // take a fraction (the first drops it, the second crushes to it), so
        // they are not marked, and what they compile to has not changed.
        let whole: Vec<&str> = NODES
            .iter()
            .flat_map(|n| n.positional.iter().chain(n.named.iter()).filter(|a| a.whole).map(|a| a.name))
            .collect();
        assert_eq!(whole, ["bursts"]);
        assert!(validate("phaser", &[Param::Float(0.5), Param::Named("stages".into(), 5.5)]).is_empty());
        assert!(validate("bitcrush", &[Param::Float(7.5)]).is_empty());
    }
}
