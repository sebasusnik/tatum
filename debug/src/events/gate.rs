//! The isolation gate: a figure that needs its event alone in its band and
//! time is a number only on an event that is.
//!
//! The estimators are right on a clean, isolated, tonal event and are not
//! robust on a mixture -- an event over a bed, two events over each other,
//! noise with the signal. Rather than each estimator guessing where its own
//! domain ends, every such figure passes the same three checks, stated per
//! figure in [`NEEDS`], or it is "not measurable" with the reason and the
//! numbers that decided it:
//!
//! 1. the event stands at least `over_db` over what was sounding before it
//!    in its own band (and, for a figure read from the whole spectrum,
//!    `wide_db` over what was sounding before it anywhere);
//! 2. nothing else starts inside the window the figure is read over: no
//!    onset of the detector's own onset function, run [`WEAK_DB`] under the
//!    event threshold so that a strike too quiet to be an event still
//!    counts, within `over_db` of the event's peak; and the event's own
//!    partial does not rise again there;
//! 3. the estimate holds under a perturbation: read a second time on
//!    another sub-band or another window (`inside::read` does this, each
//!    figure against its own tolerance), the two agree, or the figure is
//!    "unstable: X vs Y".
//!
//! A bound is a claim too, and is gated like a value.

use super::inside::Fig;
use super::{Event, SR};

/// How far under the event threshold the onset function is run again to
/// look for something else starting, dB.
pub const WEAK_DB: f32 = 12.0;

/// Within this of an event's peak, something starting is another strike.
pub const STRIKE_DB: f32 = 12.0;

/// Something that starts: an onset at the lower threshold.
#[derive(Clone, Copy, Debug)]
pub struct Weak {
    /// The sample its frame is centred on.
    pub n: usize,
    pub hz: f32,
    /// Its partial at its loudest in the first 300 ms.
    pub power: f32,
}

/// The stretch a figure is read over, from the event's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    /// Its first 20 ms: the onset.
    Onset,
    /// As far as the first stage's fall is read (30 dB at most).
    Fall,
    /// To where it is 20 dB down.
    To20,
    /// To where it is 40 dB down, or back in the bed: its whole length.
    To40,
    /// The stretch its pitch is read on: above -20 dB.
    Pitch,
    /// The frames of the spectrogram it touches.
    Span,
    /// 400 ms past where its first stage is 20 dB down.
    Tail,
}

impl Window {
    pub fn words(self) -> &'static str {
        match self {
            Window::Onset => "its first 20 ms",
            Window::Fall => "the fall its decay is read from",
            Window::To20 => "its fall to -20 dB",
            Window::To40 => "its whole length",
            Window::Pitch => "the stretch its pitch is read on (above -20 dB)",
            Window::Span => "every spectrum frame it touches",
            Window::Tail => "the 400 ms after its first stage is 20 dB down",
        }
    }
}

/// What a figure needs of its event.
pub struct Need {
    pub key: &'static str,
    /// dB the partial at its peak has to stand over what was in its own
    /// band in the 120 ms before it; 0 for a figure not read along the
    /// partial.
    pub over_db: f32,
    /// The same against the whole spectrum before it, for a figure read
    /// from the whole spectrum; 0 for a figure read in the partial's band.
    pub wide_db: f32,
    /// Nothing else may start inside the window within this of the event's
    /// peak. As far as the figure reads, except for what is itself a
    /// measure of what comes under or after the event (a second stage, a
    /// tail): there a quieter onset is what is being measured, and only
    /// one within 12 dB of the peak -- another strike -- is something else.
    pub starts_db: f32,
    pub window: Window,
    /// What the second reading is, and how close the two have to be.
    pub agree: &'static str,
}

const fn need(
    key: &'static str,
    over_db: f32,
    wide_db: f32,
    starts_db: f32,
    window: Window,
    agree: &'static str,
) -> Need {
    Need { key, over_db, wide_db, starts_db, window, agree }
}

const BAND: &str = "its own band and one half as wide again";
const BEDS: &str = "the bed over the stretch read before it and over the last half of that";

/// A figure read to 20 dB under the peak needs the bed 20 dB under that
/// again; one read to 40 dB under, 10 dB more.
pub const NEEDS: &[Need] = &[
    need("burst_db", 40.0, 30.0, 40.0, Window::Onset, "what lasts read 10-15 ms and 15-20 ms on, within 3 dB"),
    need("t20_ms", 40.0, 0.0, 40.0, Window::To20, BAND),
    need("t40_ms", 50.0, 0.0, 50.0, Window::To40, BAND),
    need("length_ms", 50.0, 0.0, 50.0, Window::To40, "as the fall to -40 dB"),
    need("decay_db_ms", 40.0, 0.0, 40.0, Window::Fall, BAND),
    need("decay_r2", 40.0, 0.0, 40.0, Window::Fall, "as the decay"),
    need("ring_q", 40.0, 0.0, 40.0, Window::Fall, "as the decay"),
    need("stage2_db", 40.0, 0.0, STRIKE_DB, Window::To40, "as the decay"),
    need("stage2_decay_db_ms", 50.0, 0.0, STRIKE_DB, Window::To40, "as the decay"),
    need("whole_decay_db_ms", 0.0, 40.0, 40.0, Window::To20, "its power averaged over four cycles and over six"),
    need("start_hz", 40.0, 0.0, 40.0, Window::Pitch, BAND),
    need("end_hz", 40.0, 0.0, 40.0, Window::Pitch, BAND),
    need("bend_st", 40.0, 0.0, 40.0, Window::Pitch, "as the pitches"),
    need("bandwidth_hz", 40.0, 0.0, 40.0, Window::To40, BAND),
    need("q", 40.0, 0.0, 40.0, Window::To40, "as the width"),
    need("tonal_db", 40.0, 30.0, 40.0, Window::Span, BEDS),
    need("h2_db", 40.0, 30.0, 40.0, Window::Span, BEDS),
    need("h3_db", 40.0, 30.0, 40.0, Window::Span, BEDS),
    need("centroid_hz", 40.0, 30.0, 40.0, Window::Span, BEDS),
    need("centroid_move_st", 40.0, 30.0, 40.0, Window::Span, BEDS),
    need("tail_db", 40.0, 0.0, STRIKE_DB, Window::Tail, BAND),
];

/// The reasons a gated figure is refused, as its `Fig::No`; the numbers are
/// in the event's `refused`.
pub const UNDER: &str = "not alone: it does not stand far enough over what was sounding before it in its band";
pub const UNDER_WIDE: &str =
    "not alone: it does not stand far enough over what was sounding before it across the spectrum";
pub const STARTS: &str = "not alone: something else starts inside the stretch the figure is read over";
pub const RISES: &str = "not alone: the level in its own band rises again inside the stretch the figure is read over";
pub const UNSTABLE: &str = "unstable: a second reading of it, on another band or window, disagrees";

pub fn is_gate_reason(why: &str) -> bool {
    [UNDER, UNDER_WIDE, STARTS, RISES, UNSTABLE, NOISE].contains(&why)
}

/// What the gate knows of an event, read with it.
#[derive(Clone, Debug, Default)]
pub struct Alone {
    /// The partial at its peak over what was in its band before it, dB:
    /// `over_bed_db`, read clear of the band's own ringing ahead of the
    /// onset where that is all there is (it limits `over_bed_db` to 45 dB
    /// and up in silence).
    pub over_before_db: f32,
    /// The event's frame at its loudest over the spectrum of the bed before
    /// it, all bins together, dB; 99 with no bed in the file or silence.
    pub over_wide_db: f32,
    /// Its partial's power in the spectrogram at its loudest.
    pub peak_power: f32,
    /// Its partial's own level rising 3 dB or more out of a dip after its
    /// peak: (ms after its start, dB against its peak).
    pub rises: Vec<(f32, f32)>,
    /// Where each window ends, ms after the event's start.
    pub fall_ms: f32,
    pub to20_ms: f32,
    pub to40_ms: f32,
    pub pitch_ms: f32,
    pub span_ms: f32,
    pub tail_ms: f32,
    /// The band's own low-pass rings this long ahead of an onset, ms.
    pub smear_ms: f32,
    /// How far its pitch readings stray from the middle of each three, cents (median).
    pub scatter_cents: f32,
}

impl Alone {
    pub fn until_ms(&self, w: Window) -> f32 {
        match w {
            Window::Onset => 20.0,
            Window::Fall => self.fall_ms,
            Window::To20 => self.to20_ms,
            Window::To40 => self.to40_ms,
            Window::Pitch => self.pitch_ms,
            Window::Span => self.span_ms,
            Window::Tail => self.tail_ms,
        }
    }
}

/// Why `need` is not met on event `i`, with the numbers; `None` when it is.
fn refusal(
    events: &[Event],
    i: usize,
    need: &Need,
    weak: &[Weak],
    hop: usize,
    gap_ms: f32,
) -> Option<(&'static str, String)> {
    let e = &events[i];
    let x = &e.inside;
    if x.alone.over_before_db < need.over_db {
        return Some((
            UNDER,
            format!(
                "it stands {:.0} dB over what was sounding in its band in the 120 ms before it; this figure needs {:.0}",
                x.alone.over_before_db, need.over_db
            ),
        ));
    }
    if x.alone.over_wide_db < need.wide_db {
        return Some((
            UNDER_WIDE,
            format!(
                "it stands {:.0} dB over what was sounding across the spectrum before it; this figure, read from the whole spectrum, needs {:.0}",
                x.alone.over_wide_db, need.wide_db
            ),
        ));
    }
    let until = x.alone.until_ms(need.window);
    // Its own partial rising again matters as far down as a figure read
    // along it reads; to one read from the whole spectrum only as another
    // strike does (noise that comes with the event, its own reverb, makes
    // the partial's level flutter 30 and 40 dB down, and is the event's).
    let own = need.over_db > 0.0;
    let rise_db = if need.wide_db > 0.0 { STRIKE_DB } else { need.starts_db };
    if let Some(&(t, db)) = x.alone.rises.iter().find(|r| own && r.0 <= until && r.1 > -rise_db) {
        return Some((
            RISES,
            format!(
                "the level in its band rises again {t:.0} ms after its start, to {:.0} dB under its peak, inside {} ({until:.0} ms)",
                -db,
                need.window.words()
            ),
        ));
    }
    // An onset is in the first half of the window of the frame its flux
    // peaks on. The event's own is one of them, within the gap of its frame;
    // the band rings ahead of the next one by its smear.
    let start_n = e.start_s * SR;
    let onset = |w: &Weak| w.n as f32 - 2.0 * hop as f32;
    let from = e.ridge.frame as f32 * hop as f32 + 2.0 * hop as f32 + gap_ms * 0.001 * SR;
    let to = start_n + (until + x.alone.smear_ms) * 0.001 * SR;
    let wide = need.wide_db > 0.0;
    weak.iter()
        .filter(|w| onset(w) > from && onset(w) <= to)
        .filter(|w| wide || (12.0 * (w.hz / x.end_hz.max(1.0)).log2()).abs() < 12.0)
        .map(|w| (w, 10.0 * (w.power.max(1e-30) / x.alone.peak_power.max(1e-30)).log10()))
        .find(|(_, db)| *db > -need.starts_db)
        .map(|(w, db)| {
            (
                STARTS,
                format!(
                    "something else starts {:.0} ms after it ({:.0} Hz, {} its peak), inside {} ({until:.0} ms)",
                    (onset(w) - start_n) * 1000.0 / SR,
                    w.hz,
                    if db >= 0.0 { format!("{db:.0} dB over") } else { format!("{:.0} dB under", -db) },
                    need.window.words()
                ),
            )
        })
}

/// Hold every gated figure of every event to its need: one that fails is
/// `Fig::No` with the gate's reason, whatever it read, and the numbers that
/// decided it go to the event's `refused`.
pub(crate) fn apply(events: &mut [Event], weak: &[Weak], hop: usize, gap_ms: f32) {
    for i in 0..events.len() {
        let mut out: Vec<(&'static str, &'static str, String)> = Vec::new();
        for need in NEEDS {
            let x = &events[i].inside;
            // Noise in the band is no partial: nothing read along it holds.
            let along = need.over_db > 0.0 && (need.wide_db == 0.0 || need.key == "h2_db" || need.key == "h3_db");
            let noise = along && x.alone.scatter_cents > SCATTER_CENTS;
            let why = if noise {
                Some((
                    NOISE,
                    format!(
                        "its pitch readings scatter {:.0} cents from one to the next; a partial's stay within {SCATTER_CENTS:.0}",
                        x.alone.scatter_cents
                    ),
                ))
            } else {
                refusal(events, i, need, weak, hop, gap_ms)
            };
            if let Some((why, detail)) = why {
                out.push((need.key, why, detail));
            }
        }
        let x = &mut events[i].inside;
        for (key, why, detail) in out {
            if let Some(f) = x.fig_mut(key) {
                *f = Fig::No(why);
            }
            x.refused.retain(|r| r.0 != key);
            x.refused.push((key, detail));
        }
    }
}

/// Past this from one pitch reading to the next (the middle of each three
/// taken out, so a glide or a vibrato is not scatter), the band holds
/// noise, not a partial.
pub const SCATTER_CENTS: f32 = 25.0;
pub const NOISE: &str = "its band holds noise, not one partial: nothing read along a partial holds";
