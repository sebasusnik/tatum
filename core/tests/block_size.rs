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
fn a_voice_with_something_late_after_its_envelope() {
    // A `saturate` runs at four times the rate and comes out a few samples
    // late: when the envelope has run out the voice still holds those, and
    // it is let go at the end of a stretch, not of whatever call it was in.
    let src = r#"
tempo 140
instrument kick {
  pitch_osc sine(300, 55, 0.995) as body
  body > perc(0.001, 0.12) as env
  env > saturate(2.0) as sat
  sat > out
}
module beats kit { }
pattern k { x:0.95 - - - x:0.8 - - - x:0.9 - - - x:0.8 - x:0.5 - }
pattern hats { hat: x x x x x x x x x x x x x x x x }
track kick { play k using kick level 0.7 }
track hats { play hats using kit level 0.3 }
"#;
    assert_same_at_any_size("a late node after the envelope", src, bars(140.0, 2.0));
}

#[test]
fn a_muted_arp_beside_keys_with_an_lfo() {
    // A muted track's arp is given its chord and stands still, about to
    // fire, until the period is over: the engine renders that stretch a
    // sample at a time, and the keys beside it retune on every one.
    let src = r#"
tempo 150
humanize 0.03 timing 0.007
module keys drone { voice_mode poly detune 0.2 cutoff 726hz resonance 0.3 lfo_target cutoff lfo_waveform triangle lfo_sync bars_12 lfo_depth 0.2 }
module keys bells { cutoff 2khz }
module beats kit { }
pattern low { [E2 B2]:0.5 ..*7 [F2 C3]:0.5 ..*7 }
pattern up { [E3 B3 E4]:0.55 ..*5 - - [F3 C4 F4]:0.55 ..*3 - - - - }
pattern four { kick: x - - - x - - - x - - - x - - - }
track drone { play low using drone level 0.4 }
track arp { play up using bells level 0.0 arp up rate=16 gate=0.4 octaves=2 }
track drums { play four using kit level 0.6 }
"#;
    assert_same_at_any_size("a muted arp", src, bars(150.0, 2.0));
}

#[test]
fn a_track_with_nothing_to_play_that_gets_something() {
    // The bass has a bar of rests in `a`: after a while of nothing it is
    // put to rest, in a period the hats cut into stretches, and its
    // oscillators stop where that falls. `b` gives it notes.
    let src = r#"
tempo 165
swing 0.53
humanize 0.10
sidechain 0.2
module beats kit { }
module bass low { cutoff 0.5 }
pattern beat {
  kick: x - - - - - x - - - x - - - - -
  hat: x x x x x x x x x x x x x x x x
  snare: - - - - x - - - - - - - x - - x
}
pattern none { - - - - }
pattern line { 1.1 - 1.3 - 1.5 - 1.3 - 1.1 - 1.3 - 1.5 - 1.3 - }
track drums { play beat using kit level 0.8 }
track bass { play line using low level 0.6 }
scene a { track drums { play beat using kit level 0.8 } track bass { play none using low level 0.6 } }
scene b { track drums { play beat using kit level 0.8 } track bass { play line using low level 0.6 } }
arrange { b x1 a x1 b x1 a x1 b x1 }
"#;
    assert_same_at_any_size("rests then notes", src, bars(165.0, 5.0));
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
fn an_arrangement_that_ends_before_the_render_does() {
    // The engine stops on the bar line the arrangement ends on, and what
    // the output stage still holds of the last samples comes out to the
    // end of that period: not to the end of whatever block it was in.
    let src = scenes("", "").replace("tempo 140", "tempo 133.7");
    assert_same_at_any_size("the end of the arrangement", &src, bars(133.7, 4.5));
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

/// The player a live session renders through hands the engine whatever it
/// is asked for (up to a block at a time): with no pad pressed and nothing
/// queued, the song through it is the same at any size too.
#[test]
fn the_live_player_plays_the_same_at_any_size() {
    use tatum_core::live::{Applied, LivePlanner, LivePlayer};
    let src =
        scenes("reverb_mix = 0.2\nauto kick level 0.2 > 0.8", "auto low cutoff 0.2 > 0.8\nauto bass level 0.0 > 0.8");
    let total = bars(140.0, 4.0);
    let play = |sizes: Sizes| {
        let mut planner = LivePlanner::new();
        let mut player = LivePlayer::new();
        let plan = planner.plan(&src, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
        assert_eq!(player.apply(plan), Applied::Loaded);
        player.start();
        let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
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
            let n = want.min(BLOCK_SIZE).min(total - pos);
            player.process(&mut l[pos..pos + n], &mut r[pos..pos + n]);
            pos += n;
        }
        (l, r)
    };
    let whole = play(Sizes::Fixed(BLOCK_SIZE));
    assert!(whole.0.iter().any(|v| v.abs() > 0.01), "the player is silent");
    for sizes in [Sizes::Fixed(1), Sizes::Fixed(64), Sizes::Fixed(100), Sizes::Irregular(128)] {
        let cut = play(sizes);
        let at =
            whole.0.iter().zip(&cut.0).chain(whole.1.iter().zip(&cut.1)).position(|(a, b)| a.to_bits() != b.to_bits());
        assert!(at.is_none(), "the player in blocks of {sizes:?} differs from blocks of {BLOCK_SIZE} at {at:?}");
    }
}
