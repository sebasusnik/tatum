//! What `tatum render` hears while it renders is what `tatum debug` finds.

use tatum_core::song_engine::SongEngine;
use tatum_debug::Listener;

fn heard(src: &str) -> Vec<String> {
    let mut e = SongEngine::from_source(src).unwrap();
    let mut listener = Listener::new(&mut e);
    e.render_each(2, |e, l, r| listener.feed(e, l, r));
    listener.findings()
}

fn song(bass: &str) -> String {
    format!(
        r#"
tempo 120
scale A minor
module bass low {{ cutoff 0.5 sustain 0.9 }}
pattern line {{ {bass}:0.9 .. .. ..  .. .. .. ..  .. .. .. ..  .. .. .. .. }}
track bass {{ play line using low level 0.5 out > master }}
scene a {{ track bass {{ play line using low }} }}
arrange {{ a x2 }}
"#
    )
}

#[test]
fn a_clean_bass_is_heard_as_clean() {
    assert_eq!(heard(&song("A2")), Vec::<String>::new());
}

#[test]
fn a_bass_pitched_under_the_speakers_is_heard_there() {
    // E0 is 20.6 Hz.
    let h = heard(&song("E0"));
    assert!(h.iter().any(|l| l.starts_with("under 25 Hz") && l.contains("bass")), "{h:?}");
}

/// A reverb that ducks against the kick: a held low chord fills the tail and
/// the kick pulls it down on every beat. The returns used to take one duck
/// value per block, so their gain stepped every 128 samples when the kick
/// hit, and each step was a click on the tail.
#[test]
fn a_ducked_reverb_tail_does_not_click() {
    let src = r#"
tempo 122
scale F minor
sidechain 0.45 attack=1ms release=150ms
reverb size=0.88 damp=0.5 sidechain=0.8
module beats kit { kick_level 100% }
module keys pad { voice_mode poly cutoff 1.2khz attack 20ms release 1s }
pattern beat { kick: X - - - X - - - X - - - X - - - }
pattern hold { [F2 Ab2 C3]:0.8 .. .. .. .. .. .. .. .. .. .. .. .. .. .. .. }
track beat { play beat using kit out > master }
track pad  { play hold using pad level 0.2 reverb_send 1.0 sidechain 0 out > master }
scene a { track beat { play beat using kit } track pad { play hold using pad } }
arrange { a x4 }
"#;
    let mut e = SongEngine::from_source(src).unwrap();
    let mut listener = Listener::new(&mut e);
    e.render_each(4, |e, l, r| listener.feed(e, l, r));
    let h = listener.findings();
    assert!(!h.iter().any(|l| l.contains("reverb")), "{h:?}");
}

/// A plucked bass: a low saw through a filter that closes over each note. The
/// wave's own falling edge is steepest on the first cycle of a note and
/// rounder on every one after it, so it "stands out" from its neighbours, and
/// the listener's step rule took it for a click (`examples/live_set.synth`:
/// "clicks: bass at bar 1.0"). Nothing there jumps: the edge takes five
/// samples to fall.
#[test]
fn the_first_edge_of_a_plucked_bass_is_not_a_click() {
    for cutoff in ["39.905hz", "120hz", "400hz"] {
        let src = format!(
            r#"
tempo 120
scale A minor
module bass low {{ cutoff {cutoff} }}
pattern line {{ 1.1 - 1.3 -  1.5 - 1.3 -  1.2 - 1.3 -  1.5 - 1.3 - }}
track bass {{ play line using low level 0.6 out > master }}
"#
        );
        let h = heard(&src);
        assert!(!h.iter().any(|l| l.starts_with("clicks")), "cutoff {cutoff}: {h:?}");
    }
}

/// A rolling psy bass: short notes one after another, each starting on the
/// saw's falling edge with the filter thrown open, the edge a dozen samples
/// long and as tall as the note. Read coarsely enough to find a click that a
/// shaper has rounded, that edge is the one step for a long way round, on
/// every note (`examples/hitech_psy.synth`: 182 on the bass in 16 bars). It
/// is the sound itself: taller than a rounded step is long, and as tall as
/// the level around it.
#[test]
fn a_rolling_bass_whose_notes_start_on_an_edge_does_not_click() {
    let src = r#"
tempo 155
scale E minor
module bass psy {
    cutoff 34.756hz
    cutoff_env 1788.85hz
    resonance 0.62
    glide 0.02
    keytrack 0.5
    osc1_wave saw
    osc2_pitch 0.288st
    attack 1ms
    decay 1.57784ms
    sustain 0.35
    release 1.16418ms
}
pattern roll {
    1.1:0.80  1.1:0.42  1.1:0.62  1.1:0.38
    1.1:0.78  1.1:0.42  1.1:0.58  1.1:0.35
    1.1:0.80  1.1:0.42  1.1:0.62  1.1:0.38
    5.1:0.75  1.1:0.42  1.1:0.58  1.1:0.35
}
track bass { play roll using psy level 0.58 gate 0.30 out > saturate(0.35) > master }
"#;
    let h = heard(src);
    assert!(!h.iter().any(|l| l.starts_with("clicks")), "{h:?}");
}
