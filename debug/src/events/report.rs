//! What `tatum events` prints: one file's events and their spread, or two
//! files side by side with what differs most, as text or as JSON.
//!
//! A figure outside its estimator's domain is not printed as a number: it
//! is a bound ("< -40 dB") or "not measurable here", with the reason, and
//! `--against` gives no advice from it.

use std::fmt::Write as _;

use super::inside::{Fig, Shape};
use super::sustained::Sustained;
use super::{db, spread, Event, Report, Spread};
use crate::reference::note_name;

/// One thing measured on every event.
pub struct Measure {
    pub key: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub get: fn(&Event) -> Fig,
    /// The smallest difference between two files worth a line: in the
    /// measure's own unit, or as a ratio when `ratio`.
    pub least: f32,
    pub ratio: bool,
    /// What one reading of it can be off by where it is a value: its
    /// stated tolerance, in its unit or as a ratio. Two files differ in it
    /// only past both readings' tolerances together and `MARGIN` more.
    pub tol: f32,
}

/// A difference between two files is one only past the sum of both
/// readings' tolerances times this.
pub const MARGIN: f32 = 1.5;

/// Under this many events with the figure as a value (or as a bound) on
/// either side, nothing is said about a difference in it.
pub const MIN_EVENTS: usize = 3;

/// How many events a figure read once for a whole file counts as.
pub const FEW: usize = 4;

/// The difference a row has to show: past both tolerances and the margin,
/// and never under the least worth a line.
pub fn gate(least: f32, ratio: bool, tol_a: f32, tol_b: f32) -> f32 {
    if ratio {
        least.max((MARGIN * (tol_a.max(1.0).ln() + tol_b.max(1.0).ln())).exp())
    } else {
        least.max(MARGIN * (tol_a + tol_b))
    }
}

/// A figure that has a second, independent estimator: a difference in it
/// is said only when the second shows it too. `same`: the two move the
/// same way (a Q by decay and a Q by width; a faster decay is a shorter
/// fall). `strict`: with the second not measurable on both files, nothing
/// is said; otherwise the first stands alone there.
pub struct Second {
    pub key: &'static str,
    pub by: &'static str,
    pub same: bool,
    pub strict: bool,
}

pub const SECONDS: &[Second] = &[
    Second { key: "decay_db_ms", by: "t20_ms", same: false, strict: true },
    Second { key: "t20_ms", by: "decay_db_ms", same: false, strict: true },
    Second { key: "ring_q", by: "q", same: true, strict: true },
    Second { key: "q", by: "ring_q", same: true, strict: true },
    Second { key: "whole_decay_db_ms", by: "decay_db_ms", same: true, strict: false },
    Second { key: "tail_db", by: "stage2_db", same: true, strict: false },
];

#[allow(clippy::too_many_arguments)]
const fn m(
    key: &'static str,
    label: &'static str,
    unit: &'static str,
    get: fn(&Event) -> Fig,
    least: f32,
    ratio: bool,
    tol: f32,
) -> Measure {
    Measure { key, label, unit, get, least, ratio, tol }
}

fn length(e: &Event) -> Fig {
    e.inside.length
}

/// What an event stands over in its band is a bed only when it holds:
/// the ring of the event before it, still falling, is that event.
fn over_bed(e: &Event) -> Fig {
    match e.inside.overlap {
        Some(o) if o.starts_with("it starts while") => Fig::No(
            "what sounds in its band before it is falling: the event before it still rings there, and that is no bed",
        ),
        _ => Fig::Value(e.inside.over_bed_db),
    }
}

pub const MEASURES: &[Measure] = &[
    m("over_floor_db", "over its floor", "dB", |e| Fig::Value(e.over_floor_db), 4.0, false, 2.0),
    m("length_ms", "length", "ms", length, 1.3, true, 1.1),
    m("attack_ms", "attack 10-90%", "ms", |e| e.inside.attack_ms, 1.5, true, 1.1),
    m("burst_db", "burst over the resonance", "dB", |e| e.inside.burst_db, 4.0, false, 2.0),
    m("t20_ms", "fall to -20 dB", "ms", |e| e.inside.t20_ms, 1.3, true, 1.05),
    m("t40_ms", "fall to -40 dB", "ms", |e| e.inside.t40_ms, 1.3, true, 1.08),
    m("decay_db_ms", "decay (its first stage)", "dB/ms", |e| e.inside.decay_db_ms, 1.3, true, 1.03),
    m("decay_r2", "decay straightness", "r2", |e| e.inside.decay_r2, 0.1, false, 0.05),
    m("stage2_db", "second stage, at the peak", "dB", |e| e.inside.stage2_db, 4.0, false, 1.5),
    m("stage2_decay_db_ms", "second stage's decay", "dB/ms", |e| e.inside.stage2_decay_db_ms, 1.3, true, 1.05),
    m("whole_decay_db_ms", "decay of the whole sound", "dB/ms", |e| e.inside.whole_decay_db_ms, 1.3, true, 1.05),
    m("start_hz", "start pitch", "Hz", |e| e.inside.start, 1.12, true, 1.015),
    m("end_hz", "end pitch", "Hz", |e| e.inside.end, 1.12, true, 1.015),
    m("bend_st", "bend", "st", |e| e.inside.bend, 1.0, false, 0.3),
    m("abs_bend_st", "bend, either way", "st", |e| abs(e.inside.bend), 1.0, false, 0.3),
    m("bandwidth_hz", "-3 dB width", "Hz", |e| e.inside.bandwidth_hz, 1.4, true, 1.05),
    m("q", "Q (f / width)", "", |e| e.inside.q, 1.4, true, 1.05),
    m("ring_q", "Q (from the decay)", "", |e| e.inside.ring_q, 1.4, true, 1.03),
    m("tonal_db", "partial over the rest", "dB", |e| e.inside.tonal_db, 3.0, false, 1.0),
    m("h2_db", "2nd harmonic", "dB", |e| e.inside.h2_db, 5.0, false, 2.0),
    m("h3_db", "3rd harmonic", "dB", |e| e.inside.h3_db, 5.0, false, 2.0),
    m("over_bed_db", "over the bed in its band", "dB", over_bed, 4.0, false, 1.5),
    m("in_mix_db", "against the whole mix", "dB", |e| e.inside.in_mix_db, 3.0, false, 1.5),
    m("pan_db", "left over right", "dB", |e| Fig::Value(e.inside.pan_db), 2.0, false, 0.5),
    m("off_centre_db", "off centre, either side", "dB", |e| Fig::Value(e.inside.pan_db.abs()), 2.0, false, 0.5),
    m("side_mid_db", "side over mid in its band", "dB", |e| e.inside.side_mid_db, 4.0, false, 2.0),
    m("corr", "L/R correlation in its band", "", |e| e.inside.corr, 0.15, false, 0.1),
    m("tail_db", "tail beyond its decay", "dB", |e| e.inside.tail_db, 4.0, false, 1.5),
    m("centroid_hz", "centroid at the peak", "Hz", |e| e.inside.centroid_hz, 1.25, true, 1.05),
    m("centroid_move_st", "centroid by -12 dB", "st", |e| e.inside.centroid_move_st, 2.0, false, 1.0),
];

/// One reading's tolerance in a file: a glide's start is read within 8%
/// (and its bend within 1.5 st), a steady note's within 1.5%. A bound has
/// none: it is what holds whatever the reading was off by.
fn tol_in(r: &Report, me: &Measure) -> f32 {
    if matches!(population(r, me), Summary::AtMost(..) | Summary::AtLeast(..)) {
        return if me.ratio { 1.0 } else { 0.0 };
    }
    let mut bends: Vec<f32> = r.events.iter().map(|e| e.inside.bend_st.abs()).collect();
    bends.sort_by(f32::total_cmp);
    let glides = bends.get(bends.len() / 2).is_some_and(|b| *b > 1.0);
    match me.key {
        "start_hz" if glides => 1.08,
        "bend_st" | "abs_bend_st" if glides => 1.5,
        _ => me.tol,
    }
}

fn abs(f: Fig) -> Fig {
    match f {
        Fig::Value(v) => Fig::Value(v.abs()),
        Fig::AtMost(v) | Fig::AtLeast(v) => Fig::AtLeast(v.abs()),
        no => no,
    }
}

/// A measure over a file's events: their spread when most were read, a
/// bound when most were under what can be told, or why it was not read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Summary {
    Spread(Spread),
    AtMost(f32, usize),
    AtLeast(f32, usize),
    No(&'static str),
}

impl Summary {
    pub fn spread(&self) -> Option<Spread> {
        match self {
            Summary::Spread(s) => Some(*s),
            _ => None,
        }
    }

    pub fn median(&self) -> Option<f32> {
        self.spread().map(|s| s.median)
    }
}

/// The events a measure is taken over: every event that is not the echo
/// of another. A delay's repeats are found as events too; they are the
/// delay's, and a file with a delay on it does not have more notes, nor
/// quieter ones.
pub fn heard(r: &Report) -> Vec<&Event> {
    r.events.iter().filter(|e| e.repeat_of.is_none()).collect()
}

pub fn population(r: &Report, measure: &Measure) -> Summary {
    summarize(heard(r).into_iter().map(measure.get))
}

pub fn summarize(figs: impl Iterator<Item = Fig>) -> Summary {
    let (mut values, mut most, mut least, mut why) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for f in figs {
        match f {
            Fig::Value(v) if v.is_finite() => values.push(v),
            Fig::AtMost(v) if v.is_finite() => most.push(v),
            Fig::AtLeast(v) if v.is_finite() => least.push(v),
            Fig::No(w) => why.push(w),
            _ => {}
        }
    }
    let bounds = most.len() + least.len();
    if values.is_empty() && bounds == 0 {
        // The reason given most often.
        why.sort_unstable();
        let mut best = ("no events", 0usize);
        let mut i = 0;
        while i < why.len() {
            let j = (i..why.len()).find(|&j| why[j] != why[i]).unwrap_or(why.len());
            if j - i > best.1 {
                best = (why[i], j - i);
            }
            i = j;
        }
        return Summary::No(best.0);
    }
    if 2 * bounds > values.len() + bounds {
        let mid = |v: &[f32]| spread(v.iter().copied()).map_or(0.0, |s| s.median);
        return if most.len() >= least.len() {
            Summary::AtMost(mid(&most), most.len())
        } else {
            Summary::AtLeast(mid(&least), least.len())
        };
    }
    spread(values.into_iter()).map_or(Summary::No("no events"), Summary::Spread)
}

/// A number with as many decimals as its size leaves room for.
fn n(v: f32) -> String {
    let a = v.abs();
    if a >= 100.0 {
        format!("{v:.0}")
    } else if a >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

fn with_unit(v: f32, unit: &str) -> String {
    if unit.is_empty() || unit == "r2" {
        n(v)
    } else {
        format!("{} {unit}", n(v))
    }
}

/// One event's figure in the per-event table.
fn fig_cell(f: Fig) -> String {
    match f {
        Fig::Value(v) => n(v),
        Fig::AtMost(v) => format!("<{}", n(v)),
        Fig::AtLeast(v) => format!(">{}", n(v)),
        Fig::No(_) => "-".into(),
    }
}

fn head(r: &Report, name: &str) -> String {
    let repeats = r.events.len() - heard(r).len();
    let mut o = format!(
        "{name}: {:.1} s, {} event{} in {:.0}-{:.0} Hz ({}), {} a second",
        r.seconds,
        heard(r).len(),
        if heard(r).len() == 1 { "" } else { "s" },
        r.band.0,
        r.band.1,
        if r.band_given { "the band given" } else { "where the onsets are" },
        n(heard(r).len() as f32 / r.seconds.max(1e-3))
    );
    if repeats > 0 {
        let _ = write!(o, "; {repeats} more are repeats of those (a delay) and are not counted or measured as events");
    }
    if r.missed > 0 {
        let _ = write!(
            o,
            "; {} more onset{} within 12 dB of the events stand under the event threshold (`--threshold`) and are not events",
            r.missed,
            if r.missed == 1 { "" } else { "s" }
        );
    }
    o
}

fn shapes(r: &Report) -> String {
    let all = [Shape::Flat, Shape::Straight, Shape::FastThenSlow, Shape::SlowThenFast, Shape::Arch, Shape::Dip];
    let read: Vec<&Event> = r.events.iter().filter(|e| e.inside.bend.value().is_some()).collect();
    if read.is_empty() {
        return "not read: no event's pitch is measurable".into();
    }
    let total = read.len();
    let mut counts: Vec<(Shape, usize)> =
        all.iter().map(|&s| (s, read.iter().filter(|e| e.inside.shape == s).count())).filter(|c| c.1 > 0).collect();
    counts.sort_by_key(|c| std::cmp::Reverse(c.1));
    let falling = read.iter().filter(|e| e.inside.bend_st < -1.0).count();
    let rising = read.iter().filter(|e| e.inside.bend_st > 1.0).count();
    let words: Vec<String> = counts.iter().map(|(s, c)| format!("{} {}%", s.word(), c * 100 / total)).collect();
    format!(
        "{}; {}% fall and {}% rise by more than a semitone{}",
        words.join(", "),
        falling * 100 / total,
        rising * 100 / total,
        if total < r.events.len() { format!(" (of the {total} whose pitch is read)") } else { String::new() }
    )
}

fn wobbles(r: &Report) -> Option<(f32, f32, usize)> {
    let w: Vec<(f32, f32)> = r.events.iter().filter_map(|e| e.inside.wobble).collect();
    let rate = spread(w.iter().map(|w| w.0))?;
    let depth = spread(w.iter().map(|w| w.1))?;
    Some((rate.median, depth.median, w.len()))
}

/// The repeats as a delay: not when they are as loud as the event (a
/// pattern) or cannot be told from the notes' spacing.
fn delay_trusted(r: &Report) -> Option<&super::Delay> {
    r.delay.as_ref().filter(|d| d.ambiguous.is_none() && d.first_db <= -1.5)
}

fn delay_words(r: &Report) -> String {
    match &r.delay {
        None => format!("none found (looked for up to {:.1} s after each event)", super::inside::LONGEST_DELAY_S),
        Some(d) => {
            let mut s = format!("every {:.1} ms; the first {:.1} dB down", d.interval_ms, -d.first_db);
            if let Some(p) = d.per_repeat_db {
                let _ = write!(s, ", then {:.1} dB lost per repeat", -p);
            }
            let _ = write!(s, " (after {} of {} events)", d.confirmed, d.of);
            if let Some(why) = d.ambiguous {
                let _ = write!(s, ": ambiguous with the note grid ({why})");
            } else if d.first_db > -1.5 {
                s.push_str(": as loud as the event, so a pattern rather than an echo");
            }
            s
        }
    }
}

fn summary_cells(s: &Summary, unit: &str) -> (String, String, String) {
    match s {
        Summary::Spread(s) => (with_unit(s.median, unit), format!("{}..{}", n(s.low), n(s.high)), s.n.to_string()),
        Summary::AtMost(v, k) => (format!("< {}", with_unit(*v, unit)), "under its floor".into(), k.to_string()),
        Summary::AtLeast(v, k) => (format!("> {}", with_unit(*v, unit)), "past what is read".into(), k.to_string()),
        Summary::No(_) => (String::new(), String::new(), String::new()),
    }
}

/// The numbers behind a reason the gate gave, from the first event it gave
/// it on.
fn example(r: &Report, me: &Measure, why: &str) -> String {
    if !super::gate::is_gate_reason(why) {
        return String::new();
    }
    heard(r)
        .into_iter()
        .filter(|e| matches!((me.get)(e), Fig::No(w) if w == why))
        .find_map(|e| e.inside.detail(me.key).map(|w| format!(" (the event at {:.3} s: {w})", e.start_s)))
        .unwrap_or_default()
}

/// What `tatum events <wav>` prints.
pub fn describe(r: &Report, name: &str, first: usize) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "{}", head(r, name));
    if let Some(note) = r.note {
        let _ = writeln!(o, "  note: {note}");
    }
    if !r.events.is_empty() {
        let _ = writeln!(o, "  {:<26} {:>12}   {:<20} {:>4}", "", "median", "25%..75%", "n");
        for me in MEASURES {
            let s = population(r, me);
            if let Summary::No(why) = s {
                let _ = writeln!(o, "  {:<26} not measurable here: {why}{}", me.label, example(r, me, why));
                continue;
            }
            let (mid, range, count) = summary_cells(&s, me.unit);
            let _ = writeln!(o, "  {:<26} {:>12}   {:<20} {:>4}", me.label, mid, range, count);
        }
        let _ = writeln!(o, "  {:<26} {}", "pitch shape", shapes(r));
        if let Some((rate, depth, count)) = wobbles(r) {
            let _ = writeln!(
                o,
                "  {:<26} {:.1} Hz, {:.0} cents peak to peak (on {} of {} events)",
                "vibrato",
                rate,
                depth,
                count,
                r.events.len()
            );
        }
        let _ = writeln!(o, "  {:<26} {}", "repeats", delay_words(r));
        let alone = r.events.iter().filter(|e| e.inside.overlap.is_none()).count();
        if alone < r.events.len() {
            let _ = writeln!(
                o,
                "  {:<26} {} of {} events overlap another near their pitch: purity, harmonics, centroid, tail and width are not read on those",
                "overlap",
                r.events.len() - alone,
                r.events.len()
            );
        }
        let gated = r.events.iter().filter(|e| e.inside.refused.is_empty()).count();
        let _ = writeln!(
            o,
            "  {:<26} {} of {} events pass every check of the isolation gate; a figure refused on an event is `-` below and says why above",
            "alone",
            gated,
            r.events.len()
        );
        let _ = writeln!(o, "first {} events", first.min(heard(r).len()));
        let _ = writeln!(
            o,
            "  {:>3} {:>8} {:>7} {:>7} {:>7} {:>7} {:>6} {:>7} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6}",
            "#",
            "at s",
            "Hz",
            "bend st",
            "len ms",
            "att ms",
            "burst",
            "dB/ms",
            "Q",
            "tonal",
            "bed",
            "mix",
            "L-R",
            "tail"
        );
        for (i, e) in heard(r).into_iter().take(first).enumerate() {
            let x = &e.inside;
            let _ = writeln!(
                o,
                "  {:>3} {:>8.3} {:>7} {:>7} {:>7} {:>7} {:>6} {:>7} {:>6} {:>6} {:>6.1} {:>6} {:>+6.1} {:>6}",
                i + 1,
                e.start_s,
                fig_cell(x.start.map(|v| v.round())),
                fig_cell(x.bend),
                fig_cell(length(e).map(|v| v.round())),
                fig_cell(x.attack_ms),
                fig_cell(x.burst_db),
                fig_cell(x.decay_db_ms),
                fig_cell(x.q.map(|v| v.round())),
                fig_cell(x.tonal_db),
                x.over_bed_db,
                fig_cell(x.in_mix_db),
                x.pan_db,
                fig_cell(x.tail_db)
            );
        }
    }
    if let Some(s) = &r.sustained {
        o.push_str(&describe_sustained(s));
    } else if r.events.is_empty() {
        let _ = writeln!(o, "  no events, and nothing that holds: silence, or under half a second of sound");
    }
    let _ = writeln!(o, "clean");
    for line in r.clean.lines() {
        let _ = writeln!(o, "  {line}");
    }
    o
}

fn hz_label(hz: f32) -> String {
    if hz >= 1000.0 {
        format!("{}k", n(hz / 1000.0).trim_end_matches('0').trim_end_matches('.'))
    } else {
        format!("{hz:.0}")
    }
}

fn describe_sustained(s: &Sustained) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "sustained (partials read on the steadiest stretch, {:.1}-{:.1} s)", s.from_s, s.to_s);
    for chunk in s.thirds.chunks(10) {
        let _ = write!(o, "  third octaves ");
        for (hz, _) in chunk {
            let _ = write!(o, "{:>7}", hz_label(*hz));
        }
        let _ = write!(o, "\n  (dB of whole) ");
        for (_, v) in chunk {
            if *v <= THIRD_FLOOR_DB {
                let _ = write!(o, "{:>7}", format!("<{:.0}", THIRD_FLOOR_DB));
            } else {
                let _ = write!(o, "{v:>7.1}");
            }
        }
        let _ = writeln!(o);
    }
    if let Some(why) = &s.not_held {
        let _ = writeln!(
            o,
            "  not a held sound: {why}; its partials' motion, note and noise are not read as a held sound's (the events are)"
        );
        return o;
    }
    match s.hnr_db {
        Some(h) => {
            let _ = writeln!(
                o,
                "  partials over the rest     {}{:.1} dB; between them, {:.0} dB under the strongest (per bin)",
                if h >= HNR_TOP_DB { "> " } else { "" },
                h,
                s.noise_db
            );
        }
        None => {
            let _ = writeln!(o, "  partials over the rest     none stands over what lies between them");
        }
    }
    let _ = writeln!(o, "  note                       {}", notes_words(s));
    let _ = writeln!(o, "  {:>9} {:>7}   {:<22} pitch moves", "Hz", "dB", "level moves");
    for p in &s.partials {
        let rate = |r: Option<f32>| r.map_or(String::new(), |r| format!(" at {} Hz", n(r)));
        let level = format!("{} dB{}", n(p.am_db), rate(p.am_hz));
        let _ = writeln!(o, "  {:>9.1} {:>7.1}   {level:<22} {:.0} cents{}", p.hz, p.db, p.fm_cents, rate(p.fm_hz));
    }
    let beats: Vec<String> = s.beats.iter().map(|b| n(*b)).collect();
    let _ = writeln!(
        o,
        "  beats                      {}",
        if beats.is_empty() { "none".into() } else { format!("{} Hz", beats.join(", ")) }
    );
    let _ = writeln!(
        o,
        "  motion                     flux {:.3}; centroid {:.0} Hz, wandering {} st",
        s.flux,
        s.centroid_hz,
        n(s.centroid_move_st)
    );
    let _ = write!(o, "  width         ");
    for (hz, _, _) in &s.width {
        let _ = write!(o, "{:>7}", hz_label(*hz));
    }
    let _ = write!(o, "\n  (side-mid dB) ");
    for (_, v, _) in &s.width {
        let _ = write!(o, "{v:>7.1}");
    }
    let _ = write!(o, "\n  (correlation) ");
    for (_, _, c) in &s.width {
        let _ = write!(o, "{c:>7.2}");
    }
    let _ = writeln!(o);
    o
}

/// One row of the side-by-side table.
pub struct Row {
    pub key: String,
    pub label: String,
    pub unit: &'static str,
    pub a: Summary,
    pub b: Summary,
    /// B less A; for a ratio measure, B over A. Only between two spreads.
    pub difference: Option<f32>,
    /// Where one side is a bound and the other a value: the least B is
    /// past A by (B less A, or B over A), when the bound alone decides it;
    /// `None` when it does not.
    pub at_least: Option<f32>,
    pub ratio: bool,
    /// A difference to speak of: both sides values (or a bound against a
    /// value that decides) from `MIN_EVENTS` events or more each, each
    /// median outside the other's middle half, off by more than both
    /// readings' tolerances and the margin, and shown by the figure's
    /// second estimator where it has one.
    pub flagged: bool,
    /// Off by all that, but the second estimator (its label) does not show
    /// it: nothing is said.
    pub unconfirmed: Option<&'static str>,
    /// How many times the gate it is: what the lines are sorted by.
    pub weight: f32,
    /// Which way: 1 when B is past A, -1 when short of it, 0 when neither.
    pub way: i8,
}

/// What a summary says the median lies between: a spread's middle half,
/// or a bound's open side.
fn range_of(s: &Summary) -> Option<(f32, f32)> {
    match *s {
        Summary::Spread(x) => Some((x.low, x.high)),
        Summary::AtMost(v, _) => Some((f32::NEG_INFINITY, v)),
        Summary::AtLeast(v, _) => Some((v, f32::INFINITY)),
        Summary::No(_) => None,
    }
}

/// How many events a summary stands on.
fn count_of(s: &Summary) -> usize {
    match *s {
        Summary::Spread(x) => x.n,
        Summary::AtMost(_, k) | Summary::AtLeast(_, k) => k,
        Summary::No(_) => 0,
    }
}

/// A bound against a value: how far B is past A for certain, signed (B
/// less A, or B over A for a ratio), and how many gates that is; `None`
/// when the bound leaves it open, or when both sides are bounds. "Under
/// -30 dB" against -12 dB is at least 18 more.
fn decided(a: &Summary, b: &Summary, gate: f32, ratio: bool) -> Option<(f32, f32)> {
    if a.spread().is_none() && b.spread().is_none() {
        return None;
    }
    let ((alo, ahi), (blo, bhi)) = (range_of(a)?, range_of(b)?);
    if ratio {
        let up = (blo > 0.0 && ahi > 0.0 && ahi.is_finite()).then(|| blo / ahi).filter(|r| *r >= gate);
        let down = (alo > 0.0 && bhi > 0.0 && bhi.is_finite()).then(|| bhi / alo).filter(|r| *r <= 1.0 / gate);
        up.or(down).map(|r| (r, r.ln().abs() / gate.ln()))
    } else {
        let up = (blo - ahi).is_finite().then_some(blo - ahi).filter(|d| *d >= gate);
        let down = (bhi - alo).is_finite().then_some(bhi - alo).filter(|d| *d <= -gate);
        up.or(down).map(|d| (d, d.abs() / gate))
    }
}

fn row(key: &str, label: &str, unit: &'static str, a: Summary, b: Summary, gate: f32, ratio: bool) -> Row {
    let (av, bv) = (a.spread(), b.spread());
    let enough = count_of(&a) >= MIN_EVENTS && count_of(&b) >= MIN_EVENTS;
    let mut at_least = None;
    let (difference, weight, flagged, way) = match (av, bv) {
        (Some(x), Some(y)) => {
            // Each median outside the other's middle half: two files whose
            // own events vary as much as the files differ do not differ.
            let outside = (y.median < x.low || y.median > x.high) && (x.median < y.low || x.median > y.high);
            let way = if y.median > x.median { 1 } else { -1 };
            if ratio && x.median > 0.0 && y.median > 0.0 {
                let r = y.median / x.median;
                let w = r.ln().abs() / gate.ln();
                (Some(r), w, enough && outside && w >= 1.0, way)
            } else {
                let d = y.median - x.median;
                let w = d.abs() / gate;
                (Some(d), w, enough && outside && w >= 1.0, way)
            }
        }
        _ => match decided(&a, &b, gate, ratio) {
            Some((d, w)) => {
                at_least = Some(d);
                (None, w, enough, if (ratio && d > 1.0) || (!ratio && d > 0.0) { 1 } else { -1 })
            }
            None => (None, 0.0, false, 0),
        },
    };
    // Over silence both stand as far as the file's bit depth goes: 60 dB
    // against 40 says nothing about either sound.
    let alone = matches!(key, "over_bed_db" | "over_floor_db")
        && av.zip(bv).is_some_and(|(a, b)| a.median.min(b.median) > 35.0);
    let flagged = flagged && !alone;
    // With nothing on one side there is no ratio: the difference is shown.
    let ratio = if at_least.is_some() {
        ratio
    } else {
        ratio && av.zip(bv).is_some_and(|(a, b)| a.median > 0.0 && b.median > 0.0)
    };
    Row {
        key: key.into(),
        label: label.into(),
        unit,
        a,
        b,
        difference,
        at_least,
        ratio,
        flagged,
        unconfirmed: None,
        weight,
        way,
    }
}

/// Hold every flagged row that has a second estimator to it: the second
/// has to be off the same way by half its own gate or more.
fn confirm(rows: &mut [Row]) {
    let seen: Vec<(String, f32, i8, bool)> =
        rows.iter().map(|r| (r.key.clone(), r.weight, r.way, r.difference.is_some() || r.at_least.is_some())).collect();
    for r in rows.iter_mut().filter(|r| r.flagged) {
        let Some(second) = SECONDS.iter().find(|s| s.key == r.key) else { continue };
        let Some((_, weight, way, read)) = seen.iter().find(|s| s.0 == second.by) else { continue };
        let shows = *read && *weight >= 0.5 && (*way == r.way) == second.same;
        if (*read || second.strict) && !shows {
            r.flagged = false;
            r.unconfirmed = MEASURES.iter().find(|m| m.key == second.by).map(|m| m.label);
        }
    }
}

fn one(v: Option<f32>, why: &'static str) -> Summary {
    match v.filter(|v| v.is_finite()) {
        Some(v) => Summary::Spread(Spread { median: v, low: v, high: v, n: FEW }),
        None => Summary::No(why),
    }
}

/// Onsets under the event threshold that are no event's own, within
/// 20 dB of the events: strikes the count of events leaves out.
fn count_why(r: &Report) -> Option<&'static str> {
    (r.missed > 0).then_some(
        "onsets as loud as the events stand under the event threshold and are not counted: the count is not the sound's",
    )
}

/// Every measure of both files. A is the one B is held against.
pub fn rows(a: &Report, b: &Report) -> Vec<Row> {
    let mut out = Vec::new();
    if !a.events.is_empty() || !b.events.is_empty() {
        let per = |r: &Report| match count_why(r) {
            Some(why) => Summary::No(why),
            None => one(Some(heard(r).len() as f32 / r.seconds.max(1e-3)), "no events"),
        };
        out.push(row("per_second", "events a second", "", per(a), per(b), 1.3, true));
        for me in MEASURES {
            out.push(row(
                me.key,
                me.label,
                me.unit,
                population(a, me),
                population(b, me),
                gate(me.least, me.ratio, tol_in(a, me), tol_in(b, me)),
                me.ratio,
            ));
        }
        let (da, db) = (delay_trusted(a), delay_trusted(b));
        let why = "no repeats, or repeats that are a pattern or cannot be told from the notes";
        let d = |x: Option<f32>| one(x, why);
        out.push(row(
            "repeat_ms",
            "repeats every",
            "ms",
            d(da.map(|d| d.interval_ms)),
            d(db.map(|d| d.interval_ms)),
            1.03,
            true,
        ));
        out.push(row(
            "repeat_first_db",
            "first repeat",
            "dB",
            d(da.map(|d| d.first_db)),
            d(db.map(|d| d.first_db)),
            3.0,
            false,
        ));
        out.push(row(
            "repeat_loss_db",
            "each repeat after",
            "dB",
            d(da.and_then(|d| d.per_repeat_db)),
            d(db.and_then(|d| d.per_repeat_db)),
            1.5,
            false,
        ));
    }
    if let (Some(x), Some(y)) = (&a.sustained, &b.sustained) {
        out.extend(sustained_rows(x, y));
    }
    confirm(&mut out);
    out
}

/// A held sound's note in words: one note, detuned voices of one, several.
pub fn notes_words(s: &Sustained) -> String {
    let named = |f: f32| format!("{} Hz ({})", n(f), note_name(f));
    match s.notes.len() {
        0 => "none: no partials stand clear of what is between them".into(),
        1 => named(s.notes[0]),
        _ => {
            let cents = |a: f32, b: f32| (1200.0 * (a / b).log2()).abs();
            let all: Vec<String> = s.notes.iter().map(|f| named(*f)).collect();
            if s.notes.iter().all(|f| cents(*f, s.notes[0]) < 50.0) {
                format!(
                    "one note, its partials in series a few cents apart (detuned voices, or a vibrato): {}",
                    all.join(", ")
                )
            } else {
                format!(
                    "no one note: the partials fit {} series (a chord, or an inharmonic sound such as a bell): {}",
                    s.notes.len(),
                    all.join(", ")
                )
            }
        }
    }
}

/// How two held sounds can be held against each other: `same_note` when
/// one note explains each and they are within a quarter tone, `spectra`
/// when their spectra are of one kind (the same note, the same partials, or
/// noise against noise), or why they cannot be at all.
pub struct Comparable {
    pub same_note: bool,
    pub spectra: bool,
    /// Said when part of them is not compared, and why.
    pub why: Option<String>,
}

pub fn comparable(x: &Sustained, y: &Sustained) -> Comparable {
    let not = |why: String| Comparable { same_note: false, spectra: false, why: Some(why) };
    if let Some(w) = x.not_held.as_ref().map(|w| format!("A {w}")).or(y.not_held.as_ref().map(|w| format!("B {w}"))) {
        return not(format!("the held sounds are not compared: {w}"));
    }
    let same_note = x.f0.zip(y.f0).is_some_and(|(p, q)| (1200.0 * (p / q).log2()).abs() < 50.0);
    // The same partials: most of each one's partials, by level, have one
    // of the other's within a sixth of a semitone.
    let shared = |p: &Sustained, q: &Sustained| {
        let w = |db: f32| 10f32.powf(db / 20.0);
        let total: f32 = p.partials.iter().map(|a| w(a.db)).sum();
        let met: f32 = p
            .partials
            .iter()
            .filter(|a| q.partials.iter().any(|b| (1200.0 * (a.hz / b.hz).log2()).abs() < 17.0))
            .map(|a| w(a.db))
            .sum();
        total > 0.0 && met >= 0.6 * total
    };
    let noise = |s: &Sustained| s.notes.is_empty();
    let spectra = same_note || (noise(x) && noise(y)) || (shared(x, y) && shared(y, x));
    let why = if spectra {
        None
    } else {
        Some(format!(
            "their spectra are not compared band by band: A is {}, B is {}; a different note puts its partials in other bands",
            notes_words(x),
            notes_words(y)
        ))
    };
    let why = match (why, same_note) {
        (None, false) if !noise(x) || !noise(y) => Some(
            "the partials' level and pitch swing are not compared: one note does not explain both sounds".to_string(),
        ),
        (w, _) => w,
    };
    Comparable { same_note, spectra, why }
}

/// The rows of two held sounds, of what can be held against each other.
fn sustained_rows(x: &Sustained, y: &Sustained) -> Vec<Row> {
    let mut out = Vec::new();
    let how = comparable(x, y);
    if x.not_held.is_some() || y.not_held.is_some() {
        return out;
    }
    let mut add = |key: String, label: String, unit: &'static str, p: Summary, q: Summary, least: f32, ratio: bool| {
        out.push(row(&key, &label, unit, p, q, least, ratio));
    };
    let v = |v: f32| one(Some(v), "-");
    if how.same_note {
        let mid = |s: &Sustained, f: fn(&super::sustained::Partial) -> f32| {
            spread(s.partials.iter().map(f)).map_or(0.0, |s| s.median)
        };
        let (fa, fb) = (mid(x, |p| p.fm_cents), mid(y, |p| p.fm_cents));
        // A vibrato spreads each partial over the bins beside it: what lies
        // between the partials is then not noise, and is not compared.
        // So does a tremolo: its side lines stand between the partials too.
        let (aa, ab) = (mid(x, |p| p.am_db), mid(y, |p| p.am_db));
        if (fa - fb).abs() < 8.0 && (aa - ab).abs() < 2.0 {
            // At the top of what is read it is a bound: nothing found
            // between the partials at all.
            let h = |s: &Sustained| match s.hnr_db {
                Some(h) if h >= HNR_TOP_DB => Summary::AtLeast(HNR_TOP_DB, FEW),
                h => one(h, "no partial stands over what is between them"),
            };
            add("sus_hnr_db".into(), "held: partials over the rest".into(), "dB", h(x), h(y), 3.0, false);
            add(
                "sus_noise_db".into(),
                "held: between the partials".into(),
                "dB",
                v(x.noise_db),
                v(y.noise_db),
                6.0,
                false,
            );
        }
        add(
            "sus_partials".into(),
            "held: partials found".into(),
            "",
            v(x.partials.len() as f32),
            v(y.partials.len() as f32),
            3.0,
            false,
        );
        add(
            "sus_am_db".into(),
            "held: partials' level swing".into(),
            "dB",
            v(mid(x, |p| p.am_db)),
            v(mid(y, |p| p.am_db)),
            2.0,
            false,
        );
        add("sus_fm_cents".into(), "held: partials' pitch swing".into(), "cents", v(fa), v(fb), 8.0, false);
    }
    if how.spectra {
        add("sus_flux".into(), "held: spectral flux".into(), "", v(x.flux), v(y.flux), 1.5, true);
        add("sus_centroid_hz".into(), "held: centroid".into(), "Hz", v(x.centroid_hz), v(y.centroid_hz), 1.25, true);
        add(
            "sus_centroid_wander_st".into(),
            "held: centroid wanders".into(),
            "st",
            v(x.centroid_move_st),
            v(y.centroid_move_st),
            1.0,
            false,
        );
        // A band at the floor of what is read is a bound, not a level.
        let third = |d: f32| if d <= THIRD_FLOOR_DB { Summary::AtMost(THIRD_FLOOR_DB, FEW) } else { v(d) };
        for (p, q) in x.thirds.iter().zip(&y.thirds) {
            if p.1 > -45.0 || q.1 > -45.0 {
                add(
                    format!("sus_third_{:.0}", p.0),
                    format!("held: 1/3 octave {} Hz", hz_label(p.0)),
                    "dB",
                    third(p.1),
                    third(q.1),
                    6.0,
                    false,
                );
            }
        }
    }
    let side = |d: f32| if d <= -85.0 { Summary::AtMost(-85.0, FEW) } else { v(d) };
    for (p, q) in x.width.iter().zip(&y.width) {
        if p.1 > -60.0 || q.1 > -60.0 {
            add(
                format!("sus_side_{:.0}", p.0),
                format!("held: side-mid at {} Hz", hz_label(p.0)),
                "dB",
                side(p.1),
                side(q.1),
                4.0,
                false,
            );
        }
    }
    out
}

/// The partials stand at most this far over what is between them, as read:
/// with nothing between them at all the figure stops here, and is a bound.
pub const HNR_TOP_DB: f32 = 89.5;

/// Third-octave levels this far under the whole and below are as good as
/// nothing: the band is empty, and "lift it 98 dB" is not advice.
pub const THIRD_FLOOR_DB: f32 = -100.0;

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn summary_cell(s: &Summary, unit: &str) -> String {
    match s {
        Summary::Spread(s) => with_unit(s.median, unit),
        Summary::AtMost(v, _) => format!("< {}", with_unit(*v, unit)),
        Summary::AtLeast(v, _) => format!("> {}", with_unit(*v, unit)),
        Summary::No(_) => "n/m".into(),
    }
}

/// What `tatum events a.wav --against b.wav` prints. A is the reference:
/// its own spread is what a difference is held against, and the advice says
/// what to change in B.
pub fn against(a: &Report, b: &Report, name_a: &str, name_b: &str) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "A  {}", head(a, name_a));
    let _ = writeln!(o, "B  {}", head(b, name_b));
    for (which, r) in [("A", a), ("B", b)] {
        if let Some(note) = r.note {
            let _ = writeln!(o, "   {which}: {note}");
        }
    }
    let rows = rows(a, b);
    let _ = writeln!(o, "{:<28} {:>12} {:>12} {:>12}", "", "A", "B", "B against A");
    let mut unread: Vec<String> = Vec::new();
    for r in &rows {
        let d = match (r.difference, r.at_least) {
            (Some(d), _) if r.ratio => format!("x{}", n(d)),
            (Some(d), _) => format!("{}{}", if d >= 0.0 { "+" } else { "" }, n(d)),
            (None, Some(d)) if r.ratio => format!("{}x{}", if d >= 1.0 { ">=" } else { "<=" }, n(d)),
            (None, Some(d)) => format!("{}{}", if d >= 0.0 { ">=+" } else { "<=" }, n(d)),
            (None, None) => "-".to_string(),
        };
        let _ = writeln!(
            o,
            "{:<28} {:>12} {:>12} {:>12}{}",
            r.label,
            summary_cell(&r.a, r.unit),
            summary_cell(&r.b, r.unit),
            d,
            if r.flagged {
                "  *"
            } else if r.unconfirmed.is_some() {
                "  ?"
            } else {
                ""
            }
        );
        for (which, s) in [("A", &r.a), ("B", &r.b)] {
            if let Summary::No(why) = s {
                if !r.key.starts_with("repeat_") {
                    unread.push(format!("{} ({which}): {why}", r.label));
                }
            }
        }
    }
    let _ = writeln!(
        o,
        "  *: a difference: {MIN_EVENTS} events or more a side with the figure as a value (or a bound against a value that decides: >= and <=, at least that far), each median outside the other file's middle half, off by more than both readings' tolerances and half as much again, and shown by the figure's second estimator where it has one. ?: off by that much, but the second estimator does not show it: nothing is said. n/m: not measurable here"
    );
    for r in rows.iter().filter(|r| r.unconfirmed.is_some()) {
        let _ = writeln!(o, "  ? {}: not shown by {}", r.label, r.unconfirmed.unwrap_or_default());
    }
    if !unread.is_empty() {
        let _ = writeln!(o, "not measurable here:");
        for u in unread {
            let _ = writeln!(o, "  {u}");
        }
    }
    if let (Some(x), Some(y)) = (&a.sustained, &b.sustained) {
        if let Some(why) = comparable(x, y).why {
            let _ = writeln!(o, "held: {why}");
        }
    }
    if !a.events.is_empty() && !b.events.is_empty() {
        let _ = writeln!(o, "pitch shape   A  {}", shapes(a));
        let _ = writeln!(o, "              B  {}", shapes(b));
    }
    let lines = advice(a, b, &rows, name_of(name_b));
    let _ = writeln!(o);
    if lines.is_empty() {
        let _ = writeln!(o, "nothing differs by enough to matter");
    } else {
        let _ = writeln!(o, "what differs most, B against A (what was measured, not what causes it):");
        for l in lines {
            let _ = writeln!(o, "  - {l}");
        }
    }
    for (which, r) in [("A", a), ("B", b)] {
        for f in r.clean.findings() {
            let _ = writeln!(o, "{which} is not clean: {f}");
        }
    }
    o
}

/// How an event's brightness goes as it falls, in words.
fn moves(v: f32) -> &'static str {
    if v < -1.0 {
        "darken"
    } else if v > 1.0 {
        "brighten"
    } else {
        "keep their brightness"
    }
}

/// Whether a file's side over mid is what its events' pan alone gives a
/// single coherent source, ((g - 1) / (g + 1))^2 with g the left over right
/// gain, within 2 dB: no width beyond the pan.
fn only_pan(r: &Report) -> bool {
    let me = |key: &str| MEASURES.iter().find(|m| m.key == key).and_then(|m| population(r, m).median());
    match (me("pan_db"), me("side_mid_db")) {
        (Some(pan), Some(side)) => {
            let g = 10f32.powf(pan / 20.0);
            let implied = db(((g - 1.0) / (g + 1.0)).powi(2)).max(-60.0);
            (side - implied).abs() < 2.0
        }
        _ => false,
    }
}

/// What a difference in a measure is, in words: B past A, or short of it.
/// What was measured, never what might have caused it.
fn in_words(key: &str, more: bool) -> Option<&'static str> {
    Some(match (key, more) {
        ("tail_db", true) => "B keeps more in its band after its decay",
        ("tail_db", false) => "A keeps more in its band after its decay",
        ("stage2_db", true) => "B has a slower stage under its first that A has not, or has lower",
        ("stage2_db", false) => "A has a slower stage under its first that B has not, or has lower",
        ("burst_db", true) => "B starts with more above its partial",
        ("burst_db", false) => "A starts with more above its partial",
        ("tonal_db", true) => "B's events carry less beside their partial",
        ("tonal_db", false) => "B's events carry more beside their partial",
        ("h2_db" | "h3_db", true) => "B has more of it",
        ("h2_db" | "h3_db", false) => "B has less of it",
        ("attack_ms", true) => "B rises slower",
        ("attack_ms", false) => "B rises faster",
        ("decay_db_ms" | "whole_decay_db_ms", true) => "B dies away faster",
        ("decay_db_ms" | "whole_decay_db_ms", false) => "B rings longer",
        ("t20_ms" | "t40_ms" | "length_ms", true) => "B rings longer",
        ("t20_ms" | "t40_ms" | "length_ms", false) => "B dies away faster",
        ("ring_q" | "q", true) => "B's partial is the narrower, its resonance the sharper",
        ("ring_q" | "q", false) => "B's partial is the broader, its resonance the duller",
        ("bandwidth_hz", true) => "B's partial is the broader",
        ("bandwidth_hz", false) => "B's partial is the narrower",
        ("side_mid_db", true) => "B's events are wider",
        ("side_mid_db", false) => "B's events are narrower",
        ("centroid_hz", true) => "B is brighter at its peak",
        ("centroid_hz", false) => "B is darker at its peak",
        ("start_hz" | "end_hz", true) => "B is higher",
        ("start_hz" | "end_hz", false) => "B is lower",
        _ => return None,
    })
}

/// A bound against a value that decides a difference, as a sentence.
fn bound_line(r: &Row) -> Option<String> {
    let d = r.at_least?;
    let more = r.way > 0;
    let by = if r.ratio {
        if more {
            format!("at least {} times A's", n(d))
        } else {
            format!("at most {} of A's", n(d))
        }
    } else {
        format!("at least {} {} {}", n(d.abs()), r.unit, if more { "more" } else { "less" })
    };
    let mut line =
        format!("{}: B {} against A {}: B is {by}", r.label, summary_cell(&r.b, r.unit), summary_cell(&r.a, r.unit));
    if let Some(what) = in_words(&r.key, more) {
        line.push_str(": ");
        line.push_str(what);
    }
    Some(line)
}

/// The flagged third octaves of two held sounds, as one line a side.
fn thirds_lines(flagged: &[&Row]) -> Vec<String> {
    let thirds: Vec<&&Row> = flagged.iter().filter(|r| r.key.starts_with("sus_third_")).collect();
    let mut out = Vec::new();
    for more in [false, true] {
        let side: Vec<&&&Row> = thirds.iter().filter(|r| (r.way > 0) == more).collect();
        if side.is_empty() {
            continue;
        }
        let by: Vec<f32> = side.iter().filter_map(|r| r.difference.or(r.at_least).map(f32::abs)).collect();
        let least = by.iter().fold(f32::MAX, |m, v| m.min(*v));
        let most = by.iter().fold(0.0f32, |m, v| m.max(*v));
        let bounded = side.iter().any(|r| r.at_least.is_some());
        let names: Vec<&str> = side.iter().map(|r| r.label.trim_start_matches("held: 1/3 octave ")).collect();
        out.push(format!(
            "held spectrum, against its own level: B is {} A's in {} third octave{} ({}), by {}{} dB{}",
            if more { "over" } else { "under" },
            side.len(),
            if side.len() == 1 { "" } else { "s" },
            names.join(", "),
            if (most - least).abs() < 0.5 { String::new() } else { format!("{}..", n(least)) },
            n(most),
            if bounded { ", at least, where one of them has nothing there" } else { "" },
        ));
    }
    out
}

/// The flagged rows as sentences, the furthest off first. Each says what
/// was measured in both files and which way they differ; none says what
/// to turn, because a difference has more than one cause and the tool
/// measures only the difference. The one exception is a figure that is
/// its cause: a delay's time, send and feedback, read from repeats that
/// are copies of their events.
pub fn advice(a: &Report, b: &Report, rows: &[Row], _name_b: &str) -> Vec<String> {
    let mut flagged: Vec<&Row> = rows.iter().filter(|r| r.flagged).collect();
    flagged.sort_by(|x, y| y.weight.total_cmp(&x.weight));
    let has = |key: &str| flagged.iter().any(|r| r.key == key);
    let cell = |key: &str, side: u8| {
        rows.iter().find(|r| r.key == key).map(|r| summary_cell(if side == 0 { &r.a } else { &r.b }, r.unit))
    };
    let mut out = Vec::new();
    // The width, octave by octave, is one thing to say; so is the spectrum.
    let sides: Vec<&&Row> = flagged.iter().filter(|r| r.key.starts_with("sus_side_")).collect();
    let mut said_width = false;
    let mut said_thirds = false;
    for r in &flagged {
        if out.len() >= 12 {
            break;
        }
        if r.key.starts_with("sus_third_") {
            if !said_thirds {
                said_thirds = true;
                out.extend(thirds_lines(&flagged));
            }
            continue;
        }
        // One thing said once: the decay by its rate (its fall time beside
        // it), the Q by the decay (its width beside it), the level by the
        // mix where there is one.
        let said_elsewhere = match r.key.as_str() {
            "t20_ms" => has("decay_db_ms"),
            "q" => has("ring_q"),
            "over_bed_db" => has("in_mix_db"),
            "whole_decay_db_ms" => has("decay_db_ms") || has("t20_ms"),
            "bend_st" => has("abs_bend_st"),
            "pan_db" => has("off_centre_db"),
            "bandwidth_hz" => has("q") || has("ring_q"),
            _ => false,
        };
        if said_elsewhere {
            continue;
        }
        if r.at_least.is_some() {
            if let Some(line) = bound_line(r) {
                out.push(line);
            }
            continue;
        }
        let (Some(x), Some(y)) = (r.a.median(), r.b.median()) else { continue };
        if r.key.starts_with("sus_side_") && sides.len() >= 3 {
            if !said_width {
                said_width = true;
                let mid =
                    |f: fn(&Row) -> Option<f32>| spread(sides.iter().filter_map(|r| f(r))).map_or(0.0, |s| s.median);
                let (wa, wb) = (mid(|r| r.a.median()), mid(|r| r.b.median()));
                out.push(format!(
                    "width: over {} octaves B's side sits {} dB against its mid, A's {} dB: B is {}",
                    sides.len(),
                    n(wb),
                    n(wa),
                    if wb < wa {
                        if wb < -60.0 {
                            "mono"
                        } else {
                            "narrower"
                        }
                    } else {
                        "wider"
                    }
                ));
            }
            continue;
        }
        let more = y > x;
        let words = in_words(&r.key, more).unwrap_or("");
        let line = match r.key.as_str() {
            // What stood in its band before an event may be a bed, or the
            // event before it: what was measured is the level over it.
            "over_bed_db" => format!(
                "B's events start {} dB over what was still sounding in their own band, A's {} dB over",
                n(y),
                n(x)
            ),
            "in_mix_db" => {
                let place = |v: f32| {
                    if v >= 0.0 {
                        format!("{} dB over", n(v))
                    } else {
                        format!("{} dB under", n(-v))
                    }
                };
                format!(
                    "level: B's events sit {} the mix around them; A's sit {}: B's stand {} dB {} against it",
                    place(y),
                    place(x),
                    n((y - x).abs()),
                    if more { "higher" } else { "lower" }
                )
            }
            "attack_ms" => format!("attack {} ms against {} ms: {words}", n(y), n(x)),
            "burst_db" => format!(
                "the first 5 ms carry {} dB above the partial, beyond what its own onset puts there, against {} dB: {words}",
                n(y),
                n(x)
            ),
            "decay_db_ms" => format!(
                "decay {} dB/ms against {} (the fall to -20 dB: {} against {}): {words}",
                n(y),
                n(x),
                cell("t20_ms", 1).unwrap_or_default(),
                cell("t20_ms", 0).unwrap_or_default()
            ),
            "t20_ms" => format!("fall to -20 dB {} ms against {} ms: {words}", n(y), n(x)),
            "whole_decay_db_ms" => format!("the whole sound falls {} dB/ms against {}: {words}", n(y), n(x)),
            "ring_q" => format!(
                "Q {:.0} against {:.0} from the decay ({} against {} from the partial's width): {words}",
                y,
                x,
                cell("q", 1).unwrap_or_default(),
                cell("q", 0).unwrap_or_default()
            ),
            "q" => format!("Q {:.0} against {:.0} from the partial's width: {words}", y, x),
            "tonal_db" => format!(
                "the partial stands {} dB over the rest of what the event adds (bed and its own skirt taken off) against {} dB: {words}",
                n(y),
                n(x)
            ),
            "h2_db" | "h3_db" => format!(
                "{} harmonic at {} dB against {} dB, each against its partial: {words}",
                if r.key == "h2_db" { "2nd" } else { "3rd" },
                n(y),
                n(x)
            ),
            "off_centre_db" => format!("B's events sit {} dB off centre, A's {} dB", n(y), n(x)),
            "pan_db" => format!("left over right {} dB against {} dB", n(y), n(x)),
            // A level difference alone puts side in: that is the pan, said on its own line.
            "side_mid_db" if only_pan(a) && only_pan(b) => continue,
            "side_mid_db" => {
                format!("side over mid in the events' band {} dB against {} dB: {words}", n(y), n(x))
            }
            "tail_db" => {
                let share = |v: f32| 100.0 * 10f32.powf(v / 10.0);
                format!(
                    "after its decay B keeps {:.1}% of an event's energy in its band beyond what the decay itself leaves ({} dB), A {:.1}% ({} dB): {words}",
                    share(y),
                    n(y),
                    share(x),
                    n(x)
                )
            }
            "stage2_db" => format!(
                "a slower stage under the first: at {} dB against {} dB, each against its peak",
                n(y),
                n(x)
            ),
            "stage2_decay_db_ms" => format!("the second stage falls {} dB/ms against {}", n(y), n(x)),
            "centroid_hz" => format!("brightness: the events' centroid is {:.0} Hz against {:.0} Hz: {words}", y, x),
            "centroid_move_st" => format!(
                "the centroid moves {} st over an event's fall against {} st: B's events {} as they fall, A's {}",
                n(y),
                n(x),
                moves(y),
                moves(x)
            ),
            "abs_bend_st" => format!("bend {} st against {} st, either way", n(y), n(x)),
            "bend_st" => format!("bend {} st against {} st", n(y), n(x)),
            "start_hz" => format!("start pitch {:.0} Hz against {:.0} Hz: {words}", y, x),
            "end_hz" => format!("end pitch {:.0} Hz against {:.0} Hz: {words}", y, x),
            "length_ms" => format!("length {:.0} ms against {:.0} ms: {words}", y, x),
            "per_second" => format!("{} events a second against {}", n(y), n(x)),
            // Read from repeats that are copies of their events: these are
            // the delay's own time, send and feedback.
            "repeat_ms" => format!("repeats every {:.1} ms against {:.1} ms: the delay's time", y, x),
            "repeat_first_db" => {
                format!("the first repeat is {} dB down against {} dB: the delay's send", n(-y), n(-x))
            }
            "repeat_loss_db" => format!("each repeat loses {} dB against {} dB: the delay's feedback", n(-y), n(-x)),
            "sus_hnr_db" => format!(
                "held: partials stand {} dB over what is between them against {} dB: B has {} between its partials",
                n(y),
                n(x),
                if more { "less" } else { "more" }
            ),
            "sus_noise_db" => format!(
                "held: between the partials, {} dB against {} dB, each under its strongest partial",
                n(y),
                n(x)
            ),
            "sus_partials" => format!("held: {:.0} partials found against {:.0}", y, x),
            "sus_am_db" => format!(
                "held: the partials' level swings {} dB against {} dB: B's move {}",
                n(y),
                n(x),
                if more { "more" } else { "less" }
            ),
            "sus_fm_cents" => format!(
                "held: the partials' pitch swings {:.0} cents against {:.0}: B's move {}",
                y,
                x,
                if more { "more" } else { "less" }
            ),
            "sus_flux" => format!(
                "held: the spectrum changes {} a frame against {}: B {}",
                n(y),
                n(x),
                if more { "moves more" } else { "is more static" }
            ),
            "sus_centroid_hz" => format!(
                "held: the centroid is {:.0} Hz against {:.0} Hz: B is {}",
                y,
                x,
                if more { "brighter" } else { "darker" }
            ),
            "sus_centroid_wander_st" => format!(
                "held: the centroid wanders {} st against {} st (its standard deviation over time): B's spectrum {}",
                n(y),
                n(x),
                if more { "moves more" } else { "holds stiller" }
            ),
            k if k.starts_with("sus_side_") => format!(
                "{}: {} dB against {} dB: B is {} there",
                r.label,
                n(y),
                n(x),
                if more { "wider" } else { "narrower" }
            ),
            _ => continue,
        };
        out.push(line);
    }
    // Repeats in one file and none in the other: said when the repeats are
    // copies of their events, quieter by a steady step, on most of them.
    let enough = heard(a).len() >= MIN_EVENTS && heard(b).len() >= MIN_EVENTS;
    let found = |d: &super::Delay| {
        format!(
            "every {:.1} ms, the first {} dB down (after {} of {} events)",
            d.interval_ms,
            n(-d.first_db),
            d.confirmed,
            d.of
        )
    };
    match (delay_trusted(a), delay_trusted(b)) {
        (Some(d), None) if enough && b.delay.is_none() => {
            out.push(format!("A's events repeat {}; no repeats are found in B", found(d)))
        }
        (None, Some(d)) if enough && a.delay.is_none() => {
            out.push(format!("B's events repeat {}; no repeats are found in A", found(d)))
        }
        _ => {}
    }
    out
}

// ── JSON ──

fn js(v: f32) -> String {
    if v.is_finite() {
        let s = format!("{v:.4}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" {
            "0".into()
        } else {
            s.into()
        }
    } else {
        "null".into()
    }
}

fn jo(v: Option<f32>) -> String {
    v.map_or("null".into(), js)
}

fn jstr(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// A summary as JSON: the spread, or `median: null` with the bound or the reason.
fn json_summary(s: &Summary, unit: &str) -> String {
    match s {
        Summary::Spread(s) => format!(
            "{{\"unit\":{},\"median\":{},\"p25\":{},\"p75\":{},\"n\":{}}}",
            jstr(unit),
            js(s.median),
            js(s.low),
            js(s.high),
            s.n
        ),
        Summary::AtMost(v, k) => {
            format!("{{\"unit\":{},\"median\":null,\"at_most\":{},\"n\":{k}}}", jstr(unit), js(*v))
        }
        Summary::AtLeast(v, k) => {
            format!("{{\"unit\":{},\"median\":null,\"at_least\":{},\"n\":{k}}}", jstr(unit), js(*v))
        }
        Summary::No(why) => format!("{{\"unit\":{},\"median\":null,\"why\":{},\"n\":0}}", jstr(unit), jstr(why)),
    }
}

fn json_report(r: &Report, name: &str) -> String {
    let mut o = String::from("{");
    let _ = write!(
        o,
        "\"file\":{},\"seconds\":{},\"band_hz\":[{},{}],\"band_given\":{},\"events_per_second\":{},\"repeats_not_counted\":{},\"onsets_under_threshold\":{},\"note\":{}",
        jstr(name),
        js(r.seconds),
        js(r.band.0),
        js(r.band.1),
        r.band_given,
        js(heard(r).len() as f32 / r.seconds.max(1e-3)),
        r.events.len() - heard(r).len(),
        r.missed,
        r.note.map_or("null".into(), jstr)
    );
    o.push_str(",\"measures\":{");
    for (i, me) in MEASURES.iter().enumerate() {
        let _ = write!(
            o,
            "{}{}:{}",
            if i == 0 { "" } else { "," },
            jstr(me.key),
            json_summary(&population(r, me), me.unit)
        );
    }
    o.push('}');
    match wobbles(r) {
        Some((rate, depth, count)) => {
            let _ = write!(o, ",\"vibrato\":{{\"hz\":{},\"cents\":{},\"events\":{count}}}", js(rate), js(depth));
        }
        None => o.push_str(",\"vibrato\":null"),
    }
    match &r.delay {
        Some(d) => {
            let _ = write!(
                o,
                ",\"repeats\":{{\"interval_ms\":{},\"first_db\":{},\"per_repeat_db\":{},\"confirmed\":{},\"of\":{},\"pattern\":{},\"ambiguous\":{}}}",
                js(d.interval_ms),
                js(d.first_db),
                jo(d.per_repeat_db),
                d.confirmed,
                d.of,
                d.first_db > -1.5,
                d.ambiguous.map_or("null".into(), jstr)
            );
        }
        None => o.push_str(",\"repeats\":null"),
    }
    o.push_str(",\"events\":[");
    for (i, e) in r.events.iter().enumerate() {
        let _ = write!(
            o,
            "{}{{\"start_s\":{},\"end_s\":{},\"shape\":{},\"tail_clear\":{},\"overlap\":{},\"repeat_of\":{}",
            if i == 0 { "" } else { "," },
            js(e.start_s),
            js(e.end_s),
            jstr(e.inside.shape.word()),
            e.inside.tail_clear,
            e.inside.overlap.map_or("null".into(), jstr),
            e.repeat_of.map_or("null".into(), |k| k.to_string())
        );
        let mut limits = Vec::new();
        for me in MEASURES {
            let f = (me.get)(e);
            let _ = write!(o, ",{}:{}", jstr(me.key), jo(f.value()));
            match f {
                Fig::Value(_) => {}
                Fig::AtMost(v) => limits.push(format!("{}:{{\"at_most\":{}}}", jstr(me.key), js(v))),
                Fig::AtLeast(v) => limits.push(format!("{}:{{\"at_least\":{}}}", jstr(me.key), js(v))),
                Fig::No(why) => {
                    let detail = e.inside.detail(me.key).filter(|_| super::gate::is_gate_reason(why));
                    limits.push(format!(
                        "{}:{{\"why\":{},\"detail\":{}}}",
                        jstr(me.key),
                        jstr(why),
                        detail.map_or("null".into(), jstr)
                    ))
                }
            }
        }
        let _ = write!(o, ",\"limits\":{{{}}}", limits.join(","));
        match e.inside.wobble {
            Some((rate, depth)) => {
                let _ = write!(o, ",\"vibrato_hz\":{},\"vibrato_cents\":{}", js(rate), js(depth));
            }
            None => o.push_str(",\"vibrato_hz\":null,\"vibrato_cents\":null"),
        }
        o.push('}');
    }
    o.push(']');
    match &r.sustained {
        None => o.push_str(",\"sustained\":null"),
        Some(s) => {
            let _ = write!(
                o,
                ",\"sustained\":{{\"from_s\":{},\"to_s\":{},\"not_held\":{},\"hnr_db\":{},\"noise_db\":{},\"f0_hz\":{},\"notes_hz\":[{}],\"note\":{},\"flux\":{},\"centroid_hz\":{},\"centroid_move_st\":{}",
                js(s.from_s),
                js(s.to_s),
                s.not_held.as_deref().map_or("null".into(), jstr),
                jo(s.hnr_db),
                js(s.noise_db),
                jo(s.f0),
                s.notes.iter().map(|f| js(*f)).collect::<Vec<_>>().join(","),
                jstr(&notes_words(s)),
                js(s.flux),
                js(s.centroid_hz),
                js(s.centroid_move_st)
            );
            let list = |v: Vec<String>| format!("[{}]", v.join(","));
            let _ = write!(
                o,
                ",\"third_octaves\":{}",
                list(
                    s.thirds
                        .iter()
                        .map(|t| if t.1 <= THIRD_FLOOR_DB {
                            format!("{{\"hz\":{},\"db\":null,\"at_most\":{}}}", js(t.0), js(THIRD_FLOOR_DB))
                        } else {
                            format!("{{\"hz\":{},\"db\":{}}}", js(t.0), js(t.1))
                        })
                        .collect()
                )
            );
            let _ = write!(
                o,
                ",\"partials\":{}",
                list(
                    s.partials
                        .iter()
                        .map(|p| format!(
                            "{{\"hz\":{},\"db\":{},\"am_db\":{},\"am_hz\":{},\"fm_cents\":{},\"fm_hz\":{}}}",
                            js(p.hz),
                            js(p.db),
                            js(p.am_db),
                            jo(p.am_hz),
                            js(p.fm_cents),
                            jo(p.fm_hz)
                        ))
                        .collect()
                )
            );
            let _ = write!(o, ",\"beats_hz\":{}", list(s.beats.iter().map(|b| js(*b)).collect()));
            let _ = write!(
                o,
                ",\"width\":{}}}",
                list(
                    s.width
                        .iter()
                        .map(|w| format!(
                            "{{\"hz\":{},\"side_mid_db\":{},\"correlation\":{}}}",
                            js(w.0),
                            js(w.1),
                            js(w.2)
                        ))
                        .collect()
                )
            );
        }
    }
    let c = &r.clean;
    let _ = write!(
        o,
        ",\"clean\":{{\"dc_db\":{},\"dc_floor_db\":{},\"aliasing_looked_for\":{},\"aliasing_unread\":{}",
        js(c.dc_db),
        js(c.dc_floor_db),
        c.alias_unread.is_none(),
        c.alias_unread.map_or("null".into(), jstr)
    );
    match &c.alias {
        Some(a) => {
            let _ = write!(
                o,
                ",\"aliasing\":{{\"db\":{},\"f0_hz\":{},\"at_s\":{},\"harmonic\":{},\"lands_hz\":{},\"harmonic_db\":{},\"lines\":{}}}",
                js(a.db),
                js(a.f0),
                js(a.at_s),
                a.worst.0,
                js(a.worst.1),
                js(a.worst.2),
                a.lines
            );
        }
        None => o.push_str(",\"aliasing\":null"),
    }
    match &c.alias_floor {
        Some((examined, floor, stray)) => {
            let _ = write!(
                o,
                ",\"aliasing_examined\":{{\"folds\":{examined},\"floor_db\":{},\"lines_under_six\":{stray}}}",
                js(*floor)
            );
        }
        None => o.push_str(",\"aliasing_examined\":null"),
    }
    let steps: Vec<String> =
        c.steps.iter().map(|s| format!("{{\"at_s\":{},\"db\":{}}}", js(s.at_s), js(s.db))).collect();
    let _ = write!(o, ",\"steps\":[{}]", steps.join(","));
    match &c.zipper {
        Some(z) => {
            let _ = write!(o, ",\"zipper\":{{\"period_samples\":{},\"db\":{}}}", z.period, js(z.db));
        }
        None => o.push_str(",\"zipper\":null"),
    }
    match &c.buzz {
        Some(b) => {
            let _ = write!(o, ",\"quiet\":{{\"hz\":{},\"db\":{},\"at_s\":{}}}", js(b.hz), js(b.db), js(b.at_s));
        }
        None => o.push_str(",\"quiet\":null"),
    }
    let found: Vec<String> = c.findings().iter().map(|f| jstr(f)).collect();
    let _ = write!(o, ",\"findings\":[{}]}}", found.join(","));
    o.push('}');
    o
}

/// One file as JSON.
pub fn json(r: &Report, name: &str) -> String {
    let mut o = json_report(r, name);
    o.push('\n');
    o
}

/// Two files as JSON: each as `json` gives it, the rows of the table, and the advice.
pub fn json_against(a: &Report, b: &Report, name_a: &str, name_b: &str) -> String {
    let rows = rows(a, b);
    let mut o = format!("{{\"a\":{},\"b\":{},\"rows\":[", json_report(a, name_a), json_report(b, name_b));
    let bound = |s: &Summary| match s {
        Summary::Spread(_) => "null".to_string(),
        Summary::AtMost(v, _) => format!("{{\"at_most\":{}}}", js(*v)),
        Summary::AtLeast(v, _) => format!("{{\"at_least\":{}}}", js(*v)),
        Summary::No(why) => format!("{{\"why\":{}}}", jstr(why)),
    };
    for (i, r) in rows.iter().enumerate() {
        let _ = write!(
            o,
            "{}{{\"key\":{},\"label\":{},\"unit\":{},\"a\":{},\"b\":{},\"a_limit\":{},\"b_limit\":{},\"{}\":{},\"at_least\":{},\"flagged\":{},\"unconfirmed_by\":{}}}",
            if i == 0 { "" } else { "," },
            jstr(&r.key),
            jstr(&r.label),
            jstr(r.unit),
            jo(r.a.median()),
            jo(r.b.median()),
            bound(&r.a),
            bound(&r.b),
            if r.ratio { "b_over_a" } else { "b_less_a" },
            jo(r.difference),
            jo(r.at_least),
            r.flagged,
            r.unconfirmed.map_or("null".into(), jstr)
        );
    }
    let lines: Vec<String> = advice(a, b, &rows, name_of(name_b)).iter().map(|l| jstr(l)).collect();
    let held = match (&a.sustained, &b.sustained) {
        (Some(x), Some(y)) => comparable(x, y).why.map_or("null".into(), |w| jstr(&w)),
        _ => "null".into(),
    };
    let _ = writeln!(o, "],\"advice\":[{}],\"held_not_compared\":{held}}}", lines.join(","));
    o
}
