//! The song is the same samples whatever block sizes it is asked for in.
//!
//! `tatum render` asks for blocks of 128. A sound card asks for its own
//! size, a set cuts its blocks at its steps and a quantized pad at its line,
//! and none of that may be heard. It was: an `auto` lane was read once per
//! block, so its stairs fell where the blocks did; a glide settled, a quiet
//! track went to sleep and a dropped track's instrument stopped at the end
//! of whatever block they were in; `keys` retuned its filters under the LFO
//! on a count that started again with every call. The same song at blocks of
//! 64 was up to -4 dB away from itself at 128.
//!
//! Each song here has one of those in it, and is rendered at 128 and at a
//! spread of other sizings; every sample has to have the same bits.

use tatum_core::song_engine::SongEngine;
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

/// The sizes of the blocks asked for, one after another.
#[derive(Clone, Copy, Debug)]
enum Sizes {
    Fixed(usize),
    /// A different size every block, from 1 to this one.
    Irregular(usize),
}

const SIZINGS: [Sizes; 9] = [
    Sizes::Fixed(1),
    Sizes::Fixed(7),
    Sizes::Fixed(64),
    Sizes::Fixed(100),
    Sizes::Fixed(127),
    Sizes::Fixed(512),
    Sizes::Fixed(1000),
    Sizes::Irregular(128),
    Sizes::Irregular(700),
];

/// Something done to the engine from outside on a given sample: every
/// sizing is cut there, as a player cuts its block where a pad lands.
type Hand = (usize, fn(&mut SongEngine));

fn render(src: &str, total: usize, sizes: Sizes, hands: &[Hand]) -> (Vec<f32>, Vec<f32>) {
    let mut e = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}"));
    let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
    e.start();
    let mut seed = 12345u32;
    let mut pos = 0;
    while pos < total {
        for (at, hand) in hands {
            if *at == pos {
                hand(&mut e);
            }
        }
        let want = match sizes {
            Sizes::Fixed(n) => n,
            Sizes::Irregular(most) => {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                1 + (seed >> 16) as usize % most
            }
        };
        let to_hand = hands.iter().map(|(at, _)| *at).filter(|at| *at > pos).min().unwrap_or(total);
        let n = want.min(total - pos).min(to_hand - pos);
        e.process_block_stereo(&mut l[pos..pos + n], &mut r[pos..pos + n]);
        pos += n;
    }
    (l, r)
}

/// `bars` of a song in 4/4 at `tempo`, in samples.
fn bars(tempo: f32, bars: f32) -> usize {
    (bars * 16.0 * SAMPLE_RATE * 60.0 / tempo / 4.0) as usize
}

fn assert_same_at_any_size_with(name: &str, src: &str, total: usize, hands: &[Hand]) {
    let (wl, wr) = render(src, total, Sizes::Fixed(BLOCK_SIZE), hands);
    let peak = wl.iter().chain(&wr).fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.01, "{name}: the song is silent ({peak})");
    for sizes in SIZINGS {
        let (l, r) = render(src, total, sizes, hands);
        let differs = |a: &[f32], b: &[f32]| a.iter().zip(b).position(|(x, y)| x.to_bits() != y.to_bits());
        if let Some(i) = differs(&wl, &l).or_else(|| differs(&wr, &r)) {
            let worst = wl.iter().zip(&l).chain(wr.iter().zip(&r)).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            panic!(
                "{name}: in blocks of {sizes:?} it differs from blocks of {BLOCK_SIZE}, first at sample {i} \
                 ({} against {}), by {:.1} dB re full scale at the most",
                l[i],
                wl[i],
                20.0 * worst.log10()
            );
        }
    }
}

fn assert_same_at_any_size(name: &str, src: &str, total: usize) {
    assert_same_at_any_size_with(name, src, total, &[]);
}

/// A kit, a bass and a lead through a master lowpass; `top` goes before the
/// tracks, `lead` on the lead's track, `tail` after everything.
fn rig(top: &str, lead: &str, tail: &str) -> String {
    format!(
        r#"
tempo 140
{top}
module beats kit {{ }}
module bass low {{ cutoff 0.5 }}
instrument i {{
  osc saw(110) as a
  lowpass(900, 0.3) as f
  adsr(0.01, 0.2, 0.6, 0.1) as amp
  a > f
  f > amp
  amp > out
}}
pattern four {{
  kick: x - - - x - - - x - - - x - - -
  hat: - - x - - - x - - - x - - - x x
}}
pattern line {{ 1.1 - 1.3 - 1.5 - 1.3 - 1.1 - 1.3 - 1.5 - 1.3 - }}
pattern lead {{ C3 .. .. - E3 .. .. - G3 .. .. - E3 .. .. - }}
track kick {{ play four using kit level 0.8 }}
track bass {{ play line using low level 0.6 }}
track lead {{ play lead using i level 0.5 {lead} }}
master {{ in > lowpass(16khz, 0.3) > out }}
{tail}
"#
    )
}

/// A kick and a bass in two scenes: `a` has the kick alone, `b` both, and
/// `in_a` and `in_b` go inside them.
fn scenes(in_a: &str, in_b: &str) -> String {
    format!(
        r#"
tempo 140
sidechain 0.3
reverb size=0.7 damp=0.5
module beats kit {{ }}
module bass low {{ cutoff 0.5 }}
pattern four {{ kick: x - - - x - - - x - - - x - - - }}
pattern line {{ 1.1 - 1.3 - 1.5 - 1.3 - 1.1 - 1.3 - 1.5 - 1.3 - }}
track kick {{ play four using kit level 0.8 }}
track bass {{ play line using low level 0.6 reverb_send 0.3 }}
scene a {{ {in_a} track kick {{ play four using kit level 0.8 }} }}
scene b {{ {in_b} track kick {{ play four using kit level 0.5 }} track bass {{ play line using low level 0.6 reverb_send 0.3 }} }}
arrange {{ a x1 b x1 a x1 b x1 }}
"#
    )
}

#[test]
fn a_lane_on_the_master_chain() {
    let src = rig("", "", "auto master cutoff 500 > 12000 over 2");
    assert_same_at_any_size("auto master cutoff", &src, bars(140.0, 2.0));
}

#[test]
fn a_lane_on_a_track_level_that_starts_at_nothing() {
    // At level 0 a track is muted and the step clock fires nothing into it:
    // the lane's level has to be the track's for whole periods.
    let src = rig("", "", "auto lead level 0.0 > 0.0 > 0.8 > 0.0 > 0.0 > 0.6 over 2\nauto bass level 0.9 > 0.2 over 2");
    assert_same_at_any_size("auto level", &src, bars(140.0, 2.0));
}

#[test]
fn a_lane_on_an_instrument() {
    let src = rig("", "", "auto low cutoff 0.2 > 0.8 over 2");
    assert_same_at_any_size("auto cutoff", &src, bars(140.0, 2.0));
}

#[test]
fn lanes_on_the_sends_and_on_a_node_of_a_chain() {
    let src = rig(
        "delay sync=dotted_eighth feedback=0.5\nreverb size=0.7 damp=0.5",
        "delay_send 0.4 reverb_send 0.4 out > lowpass(2khz, 0.2) as lp > master",
        "auto reverb_mix 0 > 1 over 2\nauto delay_mix 1 > 0.2 over 2\nauto lead.lp wet 0 > 1 over 2",
    );
    assert_same_at_any_size("auto sends and wet", &src, bars(140.0, 2.0));
}

#[test]
fn lanes_under_swing_and_a_humanized_clock() {
    // A step that fires inside a period changes what the lanes read at its
    // end: the swing's next length and the jitter's next draw.
    let src = rig(
        "swing 0.62\nhumanize 0.3 timing 0.8",
        "",
        "auto master cutoff 500 > 12000 > 800 over 1\nauto lead level 0.1 > 0.9 > 0.2 over 1\nauto low cutoff 0.2 > 0.8 over 1",
    );
    assert_same_at_any_size("auto with swing and humanize", &src, bars(140.0, 2.0));
}

#[test]
fn keys_with_an_lfo_on_its_filter() {
    // The filters are retuned every few samples; the kit and the arp beside
    // it are there to cut the keys' rendering at their own notes.
    let src = r#"
tempo 140
module keys k { cutoff 0.5 lfo_rate 0.6 lfo_depth 0.6 spread 0.5 }
module fm bell { spread 0.4 }
module beats kit { }
pattern chords { C3 .. .. - E3 .. .. - G3 .. .. - E3 .. .. - }
pattern four {
  kick: x - - - x - - - x - - - x - - -
  hat: x x x x x x x x x x x x x x x x
}
track t { play chords using k level 0.6 }
track b { play chords using bell level 0.3 }
track d { play four using kit level 0.5 }
"#;
    assert_same_at_any_size("keys lfo", src, bars(140.0, 2.0));
}

#[test]
fn a_track_a_scene_drops_and_brings_back() {
    // The bass fades out over 10 ms when `a` comes round again, and its
    // oscillators run for as long as it is rendered: where they are when
    // `b` brings it back says how long that was.
    assert_same_at_any_size("scenes", &scenes("", ""), bars(140.0, 4.0));
}

#[test]
fn scenes_with_their_own_lanes_levels_and_sends() {
    let src = scenes(
        "reverb_mix = 0.2\nauto kick level 0.2 > 0.8",
        "reverb_mix = 0.9\nauto low cutoff 0.2 > 0.8\nauto bass level 0.0 > 0.8",
    );
    assert_same_at_any_size("scenes with lanes", &src, bars(140.0, 4.0));
}

#[test]
fn an_odd_tempo_puts_the_bar_lines_anywhere_in_a_block() {
    let src = scenes("auto kick level 0.2 > 0.8", "auto bass level 0.1 > 0.8").replace("tempo 140", "tempo 133.7");
    assert_same_at_any_size("scenes at 133.7", &src, bars(133.7, 4.0));
}

#[test]
fn a_fader_a_mute_and_a_played_note_land_on_their_sample() {
    // `pad` has no notes of its own: after a while of nothing it sleeps,
    // and a key wakes it in the middle of a period.
    let src = rig(
        "module keys soft { cutoff 0.6 }\npattern none { - - - - }\ntrack pad { play none using soft level 0.5 out > lowpass(3khz, 0.2, lfo_bars=1, lfo_depth=1500) > master }",
        "",
        "",
    );
    let at = |b: f32| bars(140.0, b) + 37;
    let hands: [Hand; 6] = [
        (at(0.9), |e| e.live_note_on(3, 60, 0.8)),
        (at(1.2), |e| e.live_note_off(3, 60)),
        (at(1.3), |e| e.set_track_level(2, 0.0)),
        (at(1.6), |e| e.set_track_level(2, 0.7)),
        (at(1.7), |e| e.set_track_muted(1, true)),
        (at(1.8), |e| e.set_track_muted(1, false)),
    ];
    let total = bars(140.0, 2.0);
    assert_same_at_any_size_with("hands", &src, total, &hands);
    // The key was heard: without it the song is another.
    let with = render(&src, total, Sizes::Fixed(BLOCK_SIZE), &hands).0;
    let without = render(&src, total, Sizes::Fixed(BLOCK_SIZE), &hands[2..]).0;
    assert!(with != without, "the played note changed nothing");
}

#[test]
fn a_loop_of_bars_takes_its_lanes_back_with_it() {
    let src = rig("", "", "auto master cutoff 500 > 12000 over 4\nauto lead level 0.1 > 0.9 over 4");
    let hands: [Hand; 2] = [(bars(140.0, 0.5) + 11, |e| e.loop_in()), (bars(140.0, 0.7) + 5, |e| e.loop_out(1))];
    assert_same_at_any_size_with("loop", &src, bars(140.0, 3.0), &hands);
}
