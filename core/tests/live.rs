//! The live session: what did not change in the text keeps its state in the
//! engine. Each test renders a song straight through and again with an edit
//! applied mid-way through a `LivePlayer`, then compares samples. Where the
//! edit does not touch what is audible, the two must be identical to the bit:
//! that is the only assertion that catches a swap landing a sample late, a
//! downbeat firing twice, a reverb tail starting over or a random sequence
//! rewinding.

use tatum_core::live::{Applied, LivePlanner, LivePlayer, Plan, FastOp};
use tatum_core::song_engine::{DslError, SongEngine};
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

const STEP: f32 = SAMPLE_RATE * 60.0 / 120.0 / 4.0;
const BAR: usize = (STEP * 16.0) as usize;

/// Kick, a held pad with both sends and a bus with a compressor: the state
/// that has to survive an edit (voices, reverb, delay, bus chain, master).
const LIVE: &str = r#"
tempo 120
scale A minor
swing 0.56
humanize 0.3
reverb size=1.0 damp=0.3 predelay=10
delay sync=dotted_eighth feedback=0.6

module beats kit { kick_level 1.0 }
module keys pad { voice_mode poly attack 10ms release 400ms cutoff 2khz }
module bass low { cutoff 0.4 }

pattern beat { kick: X - - - X - - - X - - - X - - - }
pattern hold { [1.3 3.3 5.3]:0.8 ..*15 }
pattern line { 1.1 - 1.3 -  1.5 - 1.3 -  1.1 - 1.3 -  1.5 - 1.3 - }

bus drums
drums { in > compressor(-8, ratio=4) > master }

track kick { play beat using kit level 0.8 out > drums }
track bass { play line using low level 0.6 delay_send 0.3 out > master }
track pad  { play hold using pad level 0.5 reverb_send 0.7 delay_send 0.5 out > master }
"#;

/// The same material arranged: two scenes, an automation sweep, a swap that
/// may land on a scene boundary or inside one.
fn arranged() -> String {
    format!("{}\n\
        scene a {{\n  auto low cutoff 0.2 > 0.8\n  track kick {{ play beat using kit level 0.8 }}\n  track bass {{ play line using low level 0.6 delay_send 0.3 }}\n  track pad {{ play hold using pad level 0.5 reverb_send 0.7 delay_send 0.5 }}\n}}\n\
        scene b {{ track pad {{ play hold using pad level 0.5 reverb_send 0.7 }} track kick {{ play beat using kit }} }}\n\
        arrange {{ a x4 b x4 }}\n", LIVE)
}

/// Structurally different, audibly identical: an unused pattern.
fn with_unused_pattern(src: &str) -> String {
    format!("{}\npattern unused {{ 1.1 - - - }}\n", src)
}

/// A live session levels the song once, when it loads it; straight through,
/// the same song gets the same gain.
fn render_straight(src: &str, bars: usize) -> (Vec<f32>, Vec<f32>) {
    let mut e = SongEngine::from_source(src).unwrap();
    e.set_output_gain(tatum_core::dsl::isolate::output_gain(src).unwrap());
    e.start();
    e.render_steps(bars * 16)
}

/// Render `bars` through the player, loading `edits` (sample offset, source)
/// as the render passes each offset. Returns the audio and the bars swaps
/// landed on.
fn render_live(first: &str, edits: &[(usize, &str)], bars: usize) -> (Vec<f32>, Vec<f32>, Vec<usize>) {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(first, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
    assert_eq!(player.apply(plan), Applied::Loaded);
    player.start();
    let total = bars * BAR;
    let mut l = vec![0.0f32; total];
    let mut r = vec![0.0f32; total];
    let mut swaps = Vec::new();
    let mut next_edit = 0;
    let mut pos = 0;
    while pos < total {
        while next_edit < edits.len() && edits[next_edit].0 <= pos {
            let plan =
                planner.plan(edits[next_edit].1, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
            let applied = player.apply(plan);
            assert_ne!(applied, Applied::Stale, "a plan went stale");
            next_edit += 1;
        }
        let chunk = BLOCK_SIZE.min(total - pos);
        if let Some(bar) = player.process(&mut l[pos..pos + chunk], &mut r[pos..pos + chunk]) {
            swaps.push(bar);
        }
        while player.take_retired().is_some() {}
        pos += chunk;
    }
    (l, r, swaps)
}

fn first_difference(a: &[f32], b: &[f32]) -> Option<usize> {
    a.iter().zip(b).position(|(x, y)| x.to_bits() != y.to_bits())
}

fn assert_identical(reference: &(Vec<f32>, Vec<f32>), live: &(Vec<f32>, Vec<f32>), what: &str) {
    for (ch, (r, l)) in [(&reference.0, &live.0), (&reference.1, &live.1)].iter().enumerate() {
        if let Some(i) = first_difference(r, l) {
            panic!(
                "{}: channel {} differs from sample {} (bar {}, step {:.2}): {} vs {}",
                what,
                ch,
                i,
                i / BAR,
                (i % BAR) as f32 / STEP,
                r[i],
                l[i]
            );
        }
    }
}

#[test]
fn swap_to_the_same_song_is_bit_identical() {
    // An unused pattern is a structural change, so this goes through a full
    // swap at bar 4 with everything inherited. Swing and humanize are on, so
    // the random sequence and the fractional step clock must carry over too.
    let reference = render_straight(LIVE, 8);
    let edited = with_unused_pattern(LIVE);
    let (l, r, swaps) = render_live(LIVE, &[(3 * BAR + 1000, &edited)], 8);
    assert_eq!(swaps, vec![4], "swap landed on {:?}", swaps);
    assert_identical(&reference, &(l, r), "live mode");
}

#[test]
fn swap_inside_an_arranged_scene_is_bit_identical() {
    // Bar 2 is inside scene a, three bars into its automation sweep. The
    // sweep must continue from where it was, not restart.
    let src = arranged();
    let reference = render_straight(&src, 8);
    let edited = with_unused_pattern(&src);
    let (l, r, swaps) = render_live(&src, &[(BAR + 500, &edited)], 8);
    assert_eq!(swaps, vec![2]);
    assert_identical(&reference, &(l, r), "arranged, mid-scene");
}

#[test]
fn swap_on_a_scene_boundary_is_bit_identical() {
    // Bar 4 opens scene b: the straight run releases everything and applies
    // the scene there. The swap must do exactly that and no more.
    let src = arranged();
    let reference = render_straight(&src, 8);
    let edited = with_unused_pattern(&src);
    let (l, r, swaps) = render_live(&src, &[(3 * BAR + 2000, &edited)], 8);
    assert_eq!(swaps, vec![4]);
    assert_identical(&reference, &(l, r), "arranged, scene boundary");
}

/// Notes written inside a track have a name nobody wrote. It comes from the
/// track, so a track put above with notes of its own is not taken for this
/// one: the edit is heard as it is with every pattern named.
#[test]
fn a_track_above_one_with_its_notes_inside_leaves_it_playing() {
    const LINE: &str = "1.1 - 1.3 -  1.5 .. .. ..  .. .. .. -  1.5 - 1.3 -";
    const HOLD: &str = "[1.3 3.3 5.3]:0.8 ..*15";
    let named = LIVE.replace("1.1 - 1.3 -  1.5 - 1.3 -  1.1 - 1.3 -  1.5 - 1.3 -", LINE);
    let inside = LIVE
        .replace("play line using low", &format!("play {{ {LINE} }} using low"))
        .replace("play hold using pad", &format!("play {{ {HOLD} }} using pad"));
    assert!(!inside.contains("play line") && !inside.contains("play hold"));
    let at = 4 * BAR + BAR / 3;
    let named_edit =
        named.replace("track kick", "pattern g { E3 - G3 - }\ntrack ghost { play g using low level 0.2 }\ntrack kick");
    let inside_edit = inside
        .replace("track kick", "# a comment\n\ntrack ghost { play { E3 - G3 - } using low level 0.2 }\n\ntrack kick");
    let reference = render_live(&named, &[(at, &named_edit)], 8);
    let live = render_live(&inside, &[(at, &inside_edit)], 8);
    assert_eq!((live.2, reference.2), (vec![5], vec![5]), "the swap lands on the next bar");
    assert_identical(&(reference.0, reference.1), &(live.0, live.1), "a track above");
}

#[test]
fn changing_one_track_leaves_every_other_sample_untouched() {
    // The bass pattern changes at bar 4. Kick, pad, reverb and delay tails
    // did not change in the text, so with the bass silenced the render is
    // identical to the reference: nothing retriggered, no tail restarted,
    // no downbeat fired twice.
    //
    // Humanize stays on, and that is the point. It used to have to come out:
    // with one random stream for the whole song, a bass pattern with one more
    // note in it consumed one more draw and every kick and pad velocity after
    // bar 4 shifted. Each track draws from its own stream now, so an edit to
    // the bass cannot reach them.
    let quiet_bass = LIVE.replace("level 0.6 delay_send 0.3", "level 0.0");
    assert!(quiet_bass.contains("humanize 0.3"));
    let reference = render_straight(&quiet_bass, 8);
    let edited = quiet_bass.replace(
        "pattern line { 1.1 - 1.3 -  1.5 - 1.3 -  1.1 - 1.3 -  1.5 - 1.3 - }",
        "pattern line { 1.1 1.1 1.3 -  1.5 - 1.3 -  1.1 - 1.3 -  1.5 - 1.3 - }",
    );
    assert_ne!(edited, quiet_bass);
    let (l, r, swaps) = render_live(&quiet_bass, &[(3 * BAR + 100, &edited)], 8);
    assert_eq!(swaps, vec![4]);
    assert_identical(&reference, &(l, r), "bass pattern edit");
}

#[test]
fn a_changed_track_is_the_only_thing_that_changes() {
    // The pad track gets an insert at bar 4: the track cannot be inherited,
    // so its held chord is released on the (inherited) pad and retriggered
    // at the bar. The kick is inherited, so it must fire exactly where the
    // reference does, and only once.
    let reference = render_straight(LIVE, 8);
    let edited = LIVE.replace("delay_send 0.5 out > master", "delay_send 0.5 out > highpass(300) > master");
    assert_ne!(edited, LIVE);
    let (l, _, swaps) = render_live(LIVE, &[(3 * BAR + 100, &edited)], 8);
    assert_eq!(swaps, vec![4]);
    // Before the swap: identical.
    assert_eq!(first_difference(&reference.0[..4 * BAR], &l[..4 * BAR]), None);
    // The downbeat kick: same sample in both. The pad and its reverb never go
    // quiet, so the kick shows up as a sample-to-sample jump far bigger than
    // anything a pad makes. Take the biggest jump in the window as the onset
    // rather than everything over a fixed threshold -- the threshold used to
    // be 0.08, which is the kick's height at one particular humanized
    // velocity and stopped being true the moment the random stream changed.
    // The engine fires a step at the start of the block it falls in, so look
    // from a block before the bar.
    let from = 4 * BAR - 256;
    let onset = |x: &[f32]| -> (usize, f32) {
        let mut jumps: Vec<(usize, f32)> = (from..from + 1323).map(|i| (i, (x[i + 1] - x[i]).abs())).collect();
        jumps.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        (jumps[0].0, jumps[jumps.len() / 2].1)
    };
    let (ref_at, ref_median) = onset(&reference.0);
    let (live_at, _) = onset(&l);
    // It is a transient, not the loudest moment of a smooth signal.
    let ref_peak = (reference.0[ref_at + 1] - reference.0[ref_at]).abs();
    assert!(
        ref_peak > ref_median * 5.0,
        "no transient in the window: biggest jump {ref_peak:.4} against a median of {ref_median:.4}"
    );
    assert_eq!(live_at, ref_at, "the downbeat moved");
}

#[test]
fn the_fast_path_validates_like_check() {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(LIVE, player.generation()).unwrap();
    player.apply(plan);
    player.start();
    // In range: a fast op with the value resolved to an id, no swap.
    let edited = LIVE.replace("cutoff 0.4", "cutoff 0.5");
    match planner.plan(&edited, player.generation()).unwrap() {
        Plan::Fast { ops, .. } => {
            assert!(
                matches!(ops[..], [FastOp::ModuleParam { instrument: 2, value, .. }] if (value - 0.5).abs() < 1e-6),
                "{:?}",
                ops
            );
        }
        other => panic!("expected a fast plan, got {}", other.describe()),
    }
    // Out of range: the same error `tatum check` gives, not a silent clamp.
    let bad = LIVE.replace("cutoff 0.4", "cutoff 7.0");
    match planner.plan(&bad, player.generation()) {
        Err(DslError::Compile(errs)) => assert!(errs[0].message.contains("cutoff"), "{}", errs[0].message),
        Err(DslError::Parse(_)) => panic!("parse error, expected a compile error"),
        Ok(p) => panic!("out-of-range value produced a {} plan", p.describe()),
    }
}

#[test]
fn a_fast_edit_after_a_queued_swap_lands_on_the_new_engine() {
    // Two saves inside one bar: a structural edit (queued), then a level
    // change. The level belongs to the queued song, so it must be on the
    // engine that takes over, not on the one about to retire.
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(LIVE, player.generation()).unwrap();
    player.apply(plan);
    player.start();
    let mut l = [0.0f32; BLOCK_SIZE];
    let mut r = [0.0f32; BLOCK_SIZE];
    player.process(&mut l, &mut r); // past bar 0's line
    let structural = with_unused_pattern(LIVE);
    assert_eq!(player.apply(planner.plan(&structural, player.generation()).unwrap()), Applied::Queued);
    let level = structural.replace("level 0.8 out > drums", "level 0.3 out > drums");
    assert_eq!(player.apply(planner.plan(&level, player.generation()).unwrap()), Applied::Fast);
    assert!((player.engine().unwrap().track_level(0) - 0.8).abs() < 1e-6, "applied to the old engine");
    let mut swapped = None;
    for _ in 0..(BAR / BLOCK_SIZE + 2) {
        if let Some(b) = player.process(&mut l, &mut r) {
            swapped = Some(b);
        }
    }
    assert_eq!(swapped, Some(1));
    assert!((player.engine().unwrap().track_level(0) - 0.3).abs() < 1e-6);
    // And the planner now knows the swap landed: the next edit is fast on it.
    let again = level.replace("level 0.3 out > drums", "level 0.4 out > drums");
    assert_eq!(player.apply(planner.plan(&again, player.generation()).unwrap()), Applied::Fast);
    assert!((player.engine().unwrap().track_level(0) - 0.4).abs() < 1e-6);
    assert_eq!(player.blind_swaps(), 0);
}

#[test]
fn switching_which_pattern_a_track_plays_waits_for_the_bar() {
    // docs/DSL.md: only values apply instantly. `play` is what is played.
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(LIVE, player.generation()).unwrap());
    player.start();
    let edited = LIVE.replace("play line using low", "play hold using low");
    match planner.plan(&edited, player.generation()).unwrap() {
        Plan::Swap { .. } => {}
        other => panic!("expected a swap, got {}", other.describe()),
    }
}

#[test]
fn identical_text_is_reported_as_unchanged() {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(LIVE, player.generation()).unwrap());
    let spaced = LIVE.replace("level 0.8", "level  0.8");
    assert!(matches!(planner.plan(&spaced, player.generation()).unwrap(), Plan::Unchanged));
}

#[test]
fn stopping_takes_the_queued_engine_at_once() {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(LIVE, player.generation()).unwrap());
    player.start();
    let edited = with_unused_pattern(LIVE);
    assert_eq!(player.apply(planner.plan(&edited, player.generation()).unwrap()), Applied::Queued);
    player.stop();
    assert!(!player.running());
    assert!(!player.has_pending());
    assert_eq!(player.engine().unwrap().pattern_count(), 4);
    assert!(player.take_retired().is_some());
}

#[test]
fn two_tracks_on_one_module_both_keep_their_voices_across_a_swap() {
    // The engine gives every track that names a module its own copy, under
    // the same name. Inheriting by name alone paired both copies with the
    // first old one, so the second track retriggered at every swap. Copies
    // pair by occurrence now, and the render stays identical.
    let src = "tempo 120\nscale A minor\nmodule keys pad { voice_mode poly attack 10ms release 400ms cutoff 2khz }\npattern hold { [1.3 3.3 5.3]:0.8 ..*15 }\npattern high { [1.5 3.5]:0.6 ..*15 }\ntrack a { play hold using pad level 0.5 out > master }\ntrack b { play high using pad level 0.5 out > master }\nmaster { in > out }\n";
    let reference = render_straight(src, 6);
    let edited = with_unused_pattern(src);
    let (l, r, swaps) = render_live(src, &[(2 * BAR + 100, &edited)], 6);
    assert_eq!(swaps, vec![3]);
    assert_identical(&reference, &(l, r), "two tracks on one module");

    // And a value edit on the module reaches every copy: the live render
    // after the edit equals a straight render of the edited song.
    let cut = src.replace("cutoff 2khz", "cutoff 500hz");
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(src, player.generation()).unwrap());
    player.start();
    assert_eq!(player.apply(planner.plan(&cut, player.generation()).unwrap()), Applied::Fast);
    // At the gain the session measured when it loaded `src`: edits keep it.
    let mut e = SongEngine::from_source(&cut).unwrap();
    e.set_output_gain(tatum_core::dsl::isolate::output_gain(src).unwrap());
    e.start();
    let (expected, _) = e.render_steps(16);
    let mut got = vec![0.0f32; BAR];
    let mut scratch = vec![0.0f32; BAR];
    let mut pos = 0;
    while pos < BAR {
        let chunk = BLOCK_SIZE.min(BAR - pos);
        player.process(&mut got[pos..pos + chunk], &mut scratch[pos..pos + chunk]);
        pos += chunk;
    }
    let first = first_difference(&expected, &got);
    assert_eq!(first, None, "the cutoff edit did not reach every copy (differs at {:?})", first);
}

/// Two songs with nothing in common: only drums, and only a held chord.
const DRUMS_ONLY: &str = "tempo 120\nmodule beats kit { kick_level 1.0 }\npattern beat { kick: X - - - X - - - X - - - X - - - }\ntrack kick { play beat using kit out > master }\n";
const CHORD_ONLY: &str = "tempo 120\nscale A minor\nmodule keys pad { voice_mode poly attack 5ms cutoff 3khz }\npattern hold { [1.3 3.3 5.3]:0.8 ..*15 }\ntrack pad { play hold using pad out > master }\n";

/// Play `DRUMS_ONLY`, swap to `CHORD_ONLY` with a blend of `blend_bars`, and
/// return, per bar after the swap, how much of the output is the kick: its
/// energy under 120 Hz, where the chord has none.
fn kick_per_bar_after_swap(blend_bars: f32) -> Vec<f64> {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(DRUMS_ONLY, player.generation()).unwrap());
    player.start();
    let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    for _ in 0..BAR / BLOCK_SIZE {
        player.process(&mut l, &mut r);
    }
    let mut plan = planner.plan(CHORD_ONLY, player.generation()).unwrap();
    if let Plan::Swap { blend_bars: b, .. } = &mut plan {
        *b = blend_bars;
    }
    player.apply(plan);
    while player.process(&mut l, &mut r).is_none() {}
    let mut lows = Vec::new();
    let (mut a, mut b) = (0.0f32, 0.0f32);
    let k = 1.0 - (-std::f32::consts::TAU * 120.0 / SAMPLE_RATE).exp();
    for _ in 0..5 {
        let mut e = 0.0f64;
        for _ in 0..BAR / BLOCK_SIZE {
            player.process(&mut l, &mut r);
            for &x in &l {
                a += (x - a) * k;
                b += (a - b) * k;
                e += (b as f64).powi(2);
            }
        }
        lows.push(e);
        while player.take_retired().is_some() {}
    }
    lows
}

#[test]
fn a_blend_keeps_the_old_song_under_the_new_one_until_it_ends() {
    let cut = kick_per_bar_after_swap(0.0);
    let blend = kick_per_bar_after_swap(4.0);
    // The chord leaves a little under 120 Hz too; a plain swap is that and
    // no kick from the first bar on.
    let chord = cut[4];
    assert!(cut[0] < chord * 1.2, "{cut:?}");
    // A four-bar blend: the kick plays through the first half, hands the low
    // end over at the midpoint (the bass swap), and after four bars what is
    // left is the chord alone.
    assert!(blend[0] > chord * 5.0 && blend[1] > chord * 5.0, "{blend:?}");
    assert!(blend[3] < blend[0] / 4.0, "no bass swap: {blend:?}");
    assert!((blend[4] - chord).abs() < chord * 0.05, "the old engine outlived the blend: {blend:?}");
}

#[test]
fn a_blend_retires_the_old_engine_when_it_ends() {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(DRUMS_ONLY, player.generation()).unwrap());
    player.start();
    let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
    let mut plan = planner.plan(CHORD_ONLY, player.generation()).unwrap();
    if let Plan::Swap { blend_bars, .. } = &mut plan {
        *blend_bars = 1.0;
    }
    player.apply(plan);
    let mut retired = 0;
    for _ in 0..(3 * BAR) / BLOCK_SIZE {
        player.process(&mut l, &mut r);
        while player.take_retired().is_some() {
            retired += 1;
        }
    }
    assert_eq!(player.swaps(), 1);
    assert_eq!(retired, 1, "the old engine comes back for dropping once the blend is over");
}

/// A `play` line that transforms by the loop keeps counting its loops across
/// a save: `every 4 rev` still reverses the fourth bar, not the fourth after
/// the edit. An edit that changes nothing audible has to be bit-identical.
#[test]
fn a_save_does_not_restart_the_loop_count() {
    let song = LIVE.replace("play line using low", "play line every 4 rev using low");
    let reference = render_straight(&song, 9);
    let edited = with_unused_pattern(&song);
    let (l, r, swaps) = render_live(&song, &[(BAR * 5 / 2, &edited)], 9);
    assert!(!swaps.is_empty(), "the edit never landed");
    assert_identical(&reference, &(l, r), "every 4 rev across a save");
}

/// Loops of different lengths cannot be counted back out of the step: the
/// count itself has to cross the save. One bar, then two, alternating.
#[test]
fn a_save_keeps_the_place_in_loops_of_different_lengths() {
    let song = format!(
        "{}\npattern long {{ 1.5 - - - 1.3 - - - 1.1 - - - - - - -  1.5 - 1.3 - 1.1 - - - - - - - - - - - }}\n",
        LIVE.replace("play line using low", "play line, long using low")
    );
    let reference = render_straight(&song, 11);
    let edited = with_unused_pattern(&song);
    let (l, r, swaps) = render_live(&song, &[(BAR * 9 / 2, &edited)], 11);
    assert!(!swaps.is_empty(), "the edit never landed");
    assert_identical(&reference, &(l, r), "alternating loops across a save");
}

/// Adding a word to a `play` line is an edit to what plays: it has to swap.
/// Comparing the pattern's name alone took `play line rev` after `play line`
/// for no change, and the screen showed a transform nobody heard.
#[test]
fn a_transform_added_on_a_save_is_heard() {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(LIVE, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
    player.apply(plan);
    player.start();
    let edited = LIVE.replace("play line using low", "play line rev using low");
    let plan = planner.plan(&edited, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
    // It used to come back `Fast` with nothing in it: "applied instantly",
    // and nothing changed.
    assert_eq!(player.apply(plan), Applied::Queued, "a transform added on a save has to swap on the next bar");
}

/// Mute and solo from the keyboard: a mute by name, a solo that mutes the
/// rest, and the same solo again putting back what was muted before it.
#[test]
fn mute_and_solo_from_the_keyboard() {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(LIVE, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
    player.apply(plan);
    player.start();
    let muted = |player: &LivePlayer| -> Vec<bool> {
        let e = player.engine().unwrap();
        (0..e.track_count()).map(|i| e.track_muted(i)).collect()
    };
    // kick, bass, pad
    for p in planner.toggle_mute("pad", player.generation()) {
        player.apply(p);
    }
    assert_eq!(muted(&player), vec![false, false, true]);
    for p in planner.toggle_solo("bass", player.generation()) {
        player.apply(p);
    }
    assert_eq!(muted(&player), vec![true, false, true]);
    assert_eq!(planner.soloed(), ["bass".to_string()]);
    for p in planner.toggle_solo("bass", player.generation()) {
        player.apply(p);
    }
    assert_eq!(muted(&player), vec![false, false, true], "the solo off puts back the mute from before it");
    for p in planner.toggle_mute("pad", player.generation()) {
        player.apply(p);
    }
    assert_eq!(muted(&player), vec![false, false, false]);
}

/// A track a `hold` pad plays is out until the pad is held; `m` from the
/// keyboard brings it in as if held, and again takes it out.
#[test]
fn the_keyboard_brings_in_a_track_a_hold_pad_plays() {
    let song = format!("{LIVE}\nmidi {{\n  pad 44 > hold pad\n}}\n");
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    player.apply(planner.plan(&song, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json())));
    player.start();
    let pad_muted = |player: &LivePlayer| player.engine().unwrap().track_muted(2);
    // The engine starts with it out: the planner says so on the first mute.
    for p in planner.toggle_mute("kick", player.generation()) {
        player.apply(p);
    }
    assert!(pad_muted(&player), "a hold track is out until held");
    for p in planner.toggle_mute("pad", player.generation()) {
        player.apply(p);
    }
    assert!(!pad_muted(&player), "m brings it in");
    for p in planner.toggle_mute("pad", player.generation()) {
        player.apply(p);
    }
    assert!(pad_muted(&player), "and m again takes it out");
}

/// A group soloed together: only its tracks sound.
#[test]
fn a_group_can_be_soloed() {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(LIVE, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
    player.apply(plan);
    let group = ["kick".to_string(), "pad".to_string()];
    for p in planner.toggle_solo_group(&group, player.generation()) {
        player.apply(p);
    }
    let e = player.engine().unwrap();
    assert_eq!((0..e.track_count()).map(|i| e.track_muted(i)).collect::<Vec<_>>(), vec![false, true, false]);
    for p in planner.toggle_solo_group(&group, player.generation()) {
        player.apply(p);
    }
    let e = player.engine().unwrap();
    assert!((0..e.track_count()).all(|i| !e.track_muted(i)), "the same group again takes the solo off");
}

/// A knob tried on a parameter moves it at once, with no `midi` line: what
/// the screen does while a knob is being chosen.
#[test]
fn a_knob_tried_on_a_track_moves_it_without_a_midi_line() {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(LIVE, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
    player.apply(plan);
    player.start();
    let before = player.engine().unwrap().track_level(1);
    let turn = planner.try_knob("bass.level", 0, player.generation());
    assert!(!turn.plans.is_empty(), "the level should move");
    assert!(turn.readings[0].starts_with("bass level"), "{:?}", turn.readings);
    for p in turn.plans {
        player.apply(p);
    }
    let after = player.engine().unwrap().track_level(1);
    assert!(after < before, "level {} should drop below {}", after, before);
    assert!(planner.try_knob("nothing.here", 64, player.generation()).plans.is_empty());
}

/// Keeping a knob writes a `midi` line: the save that brings it is taken
/// without a swap, and the knob moves its target from then on.
#[test]
fn a_midi_line_added_on_a_save_maps_the_knob_at_once() {
    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(LIVE, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
    player.apply(plan);
    player.start();
    assert!(planner.knob(74, 10, player.generation()).plans.is_empty());
    let mapped = format!("{}\nmidi {{\n    cc 74 > bass level\n}}\n", LIVE);
    let plan = planner.plan(&mapped, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
    assert!(!matches!(plan, Plan::Swap { .. }), "a new knob should not rebuild the song");
    player.apply(plan);
    let turn = planner.knob(74, 10, player.generation());
    assert!(!turn.plans.is_empty(), "cc 74 should move the bass now");
}

/// A `wander` is where the song is. An instrument that is edited is built
/// again, and its curve used to start again with it, from the top, in the
/// middle of the song. The new engine now counts on from the old one's
/// sample, so the edited instrument's curve is where it would have been.
/// It is on the pitch here, which an edit to the release does not move.
#[test]
fn an_edited_instrument_finds_its_wander_where_the_song_is() {
    let song = "tempo 120\n\
        instrument i {\n  osc sine(220) as src\n  wander(2hz, 1) as w\n  w > src.pitch\n  src > adsr(0.01, 0.2, 1, 0.05) as amp\n  amp > out\n}\n\
        pattern p { C4 ..*13 - - }\n\
        track t { play p using i out > master }\n";
    let edited = song.replace("adsr(0.01, 0.2, 1, 0.05)", "adsr(0.01, 0.2, 1, 0.08)");
    let straight = render_straight(song, 6).0;
    let (live, _, swaps) = render_live(song, &[(BAR + 1000, &edited)], 6);
    assert_eq!(swaps, vec![2]);
    let pitch = |buf: &[f32]| {
        let ups: Vec<f32> = (1..buf.len())
            .filter(|&i| buf[i - 1] < 0.0 && buf[i] >= 0.0)
            .map(|i| (i - 1) as f32 + buf[i - 1] / (buf[i - 1] - buf[i]))
            .collect();
        (ups.len() - 1) as f32 * SAMPLE_RATE / (ups[ups.len() - 1] - ups[0])
    };
    let window = (0.05 * SAMPLE_RATE) as usize;
    let mut apart = 0.0f32;
    for bar in 2..6 {
        for seconds in [0.1f32, 0.5, 0.9, 1.4] {
            let at = bar * BAR + (seconds * SAMPLE_RATE) as usize;
            let (here, there) = (pitch(&live[at..at + window]), pitch(&straight[at..at + window]));
            assert!(
                (here / there - 1.0).abs() < 0.003,
                "bar {bar}, {seconds} s in: {here} Hz after the edit, {there} Hz played straight"
            );
            let top = (seconds * SAMPLE_RATE) as usize;
            apart = apart.max((here / pitch(&straight[top..top + window]) - 1.0).abs());
        }
    }
    assert!(apart > 0.05, "the curve never left where it starts: {apart}");
}

/// An `lfo(bars=)` reads its cycle off the bars the song has played, and
/// the song here played its first two at another tempo. The engine an edit
/// builds counts its samples on from the old one's; it takes the bars over
/// too, or the cycle would be where a song at 120 BPM from the top has it.
#[test]
fn an_edited_instrument_finds_its_bar_lfo_on_the_bars_the_song_has_played() {
    let song = "tempo 120\n\
        instrument i {\n  osc sine(220) as src\n  lfo(1, 0.5, bars=2) as l\n  l > src.pitch\n  src > adsr(0.01, 0.2, 1, 0.05) as amp\n  amp > out\n}\n\
        pattern p { C4 ..*13 - - }\n\
        track t { play p using i out > master }\n\
        scene a { tempo 150 track t { play p using i } }\n\
        scene b { tempo 120 track t { play p using i } }\n\
        arrange { a x2 b x6 }\n";
    let edited = song.replace("adsr(0.01, 0.2, 1, 0.05)", "adsr(0.01, 0.2, 1, 0.08)");
    let straight = render_straight(song, 8).0;
    // Two bars at 150 BPM are 3.2 s; the edit comes in on the bar line at 5.2 s.
    let (live, _, swaps) = render_live(song, &[((5.0 * SAMPLE_RATE) as usize, &edited)], 6);
    assert_eq!(swaps, vec![3]);
    let pitch = |buf: &[f32], seconds: f32| {
        let at = (seconds * SAMPLE_RATE) as usize;
        let w = &buf[at..at + (0.03 * SAMPLE_RATE) as usize];
        let ups: Vec<f32> = (1..w.len())
            .filter(|&i| w[i - 1] < 0.0 && w[i] >= 0.0)
            .map(|i| (i - 1) as f32 + w[i - 1] / (w[i - 1] - w[i]))
            .collect();
        (ups.len() - 1) as f32 * SAMPLE_RATE / (ups[ups.len() - 1] - ups[0])
    };
    let mut span = (f32::MAX, 0.0f32);
    for bar in 1..4 {
        for into in [0.2f32, 0.8, 1.4] {
            let t = 3.2 + bar as f32 * 2.0 + into;
            let (here, there) = (pitch(&live, t), pitch(&straight, t));
            assert!((here / there - 1.0).abs() < 0.003, "{t} s: {here} Hz after the edit, {there} Hz played straight");
            span = (span.0.min(here), span.1.max(here));
        }
    }
    assert!(span.1 / span.0 > 1.5, "the cycle moves the pitch: {span:?}");
}

/// The same in 3/4: a bar of the song is 1.5 s, and an `lfo(bars=1)` is on
/// the song's bar lines before the edit, after it, and the same as played
/// straight (the engine an edit builds takes the bars over in its own meter).
#[test]
fn an_edited_bar_lfo_in_three_four_stays_on_the_songs_bar_lines() {
    let song = "tempo 120\nmeter 3/4\n\
        instrument i {\n  osc sine(220) as src\n  lfo(1, 0.5, bars=1) as l\n  l > src.pitch\n  src > adsr(0.01, 0.2, 1, 0.05) as amp\n  amp > out\n}\n\
        pattern p { C4 ..*11 }\n\
        track t { play p using i out > master }\n";
    let edited = song.replace("adsr(0.01, 0.2, 1, 0.05)", "adsr(0.01, 0.2, 1, 0.08)");
    // 7 "bars" of 2 s is 14 s; the edit lands on the bar line at 6 s.
    let straight = {
        let mut e = SongEngine::from_source(song).unwrap();
        e.set_output_gain(tatum_core::dsl::isolate::output_gain(song).unwrap());
        e.start();
        e.render_steps(7 * 16).0
    };
    let (live, _, swaps) = render_live(song, &[((5.0 * SAMPLE_RATE) as usize, &edited)], 7);
    assert_eq!(swaps.len(), 1);
    let pitch = |buf: &[f32], seconds: f32| {
        let at = (seconds * SAMPLE_RATE) as usize;
        let w = &buf[at..at + (0.03 * SAMPLE_RATE) as usize];
        let ups: Vec<f32> = (1..w.len())
            .filter(|&i| w[i - 1] < 0.0 && w[i] >= 0.0)
            .map(|i| (i - 1) as f32 + w[i - 1] / (w[i - 1] - w[i]))
            .collect();
        (ups.len() - 1) as f32 * SAMPLE_RATE / (ups[ups.len() - 1] - ups[0])
    };
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for n in 0..24 {
        let t = 0.37 + n as f32 * 0.43;
        let (here, there) = (pitch(&live, t), pitch(&straight, t));
        // The swap restarts the oscillator's phase, which moves a 30 ms read of a gliding pitch by a few tenths of a percent.
        assert!((here / there - 1.0).abs() < 0.012, "{t} s: {here} Hz live, {there} Hz straight");
        // log2 of the pitch less the cycle is a constant on the bar lines.
        let off = here.log2() - 0.5 * (std::f32::consts::TAU * (t + 0.015) / 1.5).sin();
        lo = lo.min(off);
        hi = hi.max(off);
    }
    assert!(hi - lo < 0.03, "the live cycle is off the 1.5 s bar line: {lo}..{hi}");
}

/// A low held chord into the send, and nothing else: whatever an edit does
/// to the reverb is all there is to hear.
const WASH: &str = r#"
tempo 120
scale A minor
reverb size=0.9 damp=0.3
module keys pad { voice_mode poly attack 300ms release 400ms cutoff 600hz }
pattern hold { [1.2 3.2 5.2]:0.8 ..*15 }
track pad { play hold using pad level 0.3 reverb_send 0.9 out > master }
"#;

/// The sharpest corner of `x`: the biggest change of slope between samples.
fn sharpest(x: &[f32]) -> f32 {
    x.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max)
}

/// An edit to the `reverb` line of a playing song bends the tail that is
/// sounding: the reverb crosses the swap with what it holds and glides to
/// the new line's settings. It used to be built again, empty, so the tail
/// was cut at the bar and the reverb started over on a chord half held.
/// With a chain on the return too: the chain's text did not change, so it
/// crosses with its filters where they were (new, at rest, they stepped
/// under the tail: a corner 7 times the bar line's through a lowpass).
#[test]
fn an_edit_to_the_reverb_line_bends_the_tail_and_does_not_cut_it() {
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let at = 4 * BAR;
    // Times, not samples: the engine also builds at 22050 and 32000 Hz.
    let ms = |t: f32| (t * SAMPLE_RATE / 1000.0) as usize;
    let around = at - ms(14.0)..at + ms(90.0);
    for chain in [
        "",
        "reverb_return { in > lowpass(1200, 0.05) > out }",
        "reverb_return { in > highpass(300, 0.05) > out }",
        "reverb_return { in > lowpass(1200, 0.05, lfo_bars=4, lfo_depth=800) > autopan(0.4, bars=2) > out }",
    ] {
        let song = format!("{WASH}{chain}\n");
        let reference = render_straight(&song, 8);
        let edits = [
            "reverb size=0.3 damp=0.3",
            "reverb size=0.9 damp=0.3 mod=31%",
            "reverb size=0.2 damp=1 predelay=90",
            "reverb size=0.9 damp=0.9 low=80% mod=0%",
            "reverb size=0.9 damp=0.3 predelay=40",
        ];
        // Every edit on the bare return, the first three through a chain.
        for edit in &edits[..if chain.is_empty() { 5 } else { 3 }] {
            let what = format!("`{edit}` with `{chain}`");
            let edited = song.replace("reverb size=0.9 damp=0.3", edit);
            let (l, _, swaps) = render_live(&song, &[(3 * BAR + 100, &edited)], 8);
            assert_eq!(swaps, vec![4], "{what}");
            assert_eq!(first_difference(&reference.0[..at - BLOCK_SIZE], &l[..at - BLOCK_SIZE]), None, "{what}");
            // No click: the bar line is no sharper than in the song nobody
            // edited (the chord is struck again there in both).
            let (corner, plain) = (sharpest(&l[around.clone()]), sharpest(&reference.0[around.clone()]));
            assert!(corner < plain * 1.3, "{what}: a corner of {corner} at the swap, {plain} without the edit");
            // The tail is still there right after it: within 1.5 dB of the
            // unedited song over the first 90 ms (cut, it was 3.6 dB down).
            let kept = rms(&l[at..at + ms(90.0)]) / rms(&reference.0[at..at + ms(90.0)]);
            assert!(kept > 0.84 && kept < 1.19, "{what}: the tail after the swap is {kept} of the unedited one");
        }
    }
    // And the new line is what plays from there on: three bars later the
    // song sounds as the edited text played from the start does.
    let reference = render_straight(WASH, 8);
    let edited = WASH.replace("reverb size=0.9 damp=0.3", "reverb size=0.3 damp=0.3");
    let (l, _, _) = render_live(WASH, &[(3 * BAR + 100, &edited)], 8);
    // (At the level the session set when it loaded the first text.)
    let mut straight = SongEngine::from_source(&edited).unwrap();
    straight.set_output_gain(tatum_core::dsl::isolate::output_gain(WASH).unwrap());
    straight.start();
    let (short, _) = straight.render_steps(8 * 16);
    let (now, want, was) = (rms(&l[7 * BAR..]), rms(&short[7 * BAR..]), rms(&reference.0[7 * BAR..]));
    assert!(want < was * 0.9, "the two sizes are not told apart: {want} against {was}");
    assert!((now / want - 1.0).abs() < 0.05, "after the edit {now}, the edited song {want}, the old one {was}");
}

/// The sends are four texts, and an edit to one leaves the other three what
/// they hold. One chord into a long delay and nothing into the reverb: an
/// edit to the `reverb` line, or to the reverb's return chain, is not heard
/// at all, to the bit. (One flag stood for all four, and the echoes stopped
/// at the bar line because a reverb number had moved.)
#[test]
fn an_edit_to_the_reverb_leaves_the_delay_its_echoes() {
    let song = r#"
tempo 120
scale A minor
reverb size=1.0 damp=0.3
delay sync=quarter feedback=0.85
delay_return { in > highpass(300, 0.05) > out }
reverb_return { in > lowpass(1200, 0.05) > out }
module keys pad { voice_mode poly attack 5ms release 100ms cutoff 2khz }
pattern once { [1.3 3.3 5.3]:0.8 -*127 }
track pad { play once using pad level 0.4 delay_send 0.9 out > master }
"#;
    let reference = render_straight(song, 8);
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    assert!(rms(&reference.0[5 * BAR..6 * BAR]) > 1e-4, "no echoes to keep");
    for (from, to) in [
        ("reverb size=1.0 damp=0.3", "reverb size=0.5 damp=0.3 predelay=20"),
        ("reverb_return { in > lowpass(1200, 0.05) > out }", "reverb_return { in > lowpass(900, 0.05) > out }"),
    ] {
        let edited = song.replace(from, to);
        assert_ne!(edited, song);
        let (l, r, swaps) = render_live(song, &[(3 * BAR + 100, &edited)], 8);
        assert_eq!(swaps, vec![4], "{to}");
        assert_identical(&reference, &(l, r), to);
    }
    // And the other way: the delay's own line edited, the reverb's tail and
    // its return are what they were. The chord into the reverb this time.
    let wet = song.replace("delay_send 0.9", "reverb_send 0.9");
    let reference = render_straight(&wet, 8);
    assert!(rms(&reference.0[5 * BAR..6 * BAR]) > 1e-4, "no tail to keep");
    for (from, to) in [
        ("delay sync=quarter feedback=0.85", "delay sync=eighth feedback=0.5"),
        ("delay_return { in > highpass(300, 0.05) > out }", "delay_return { in > highpass(500, 0.05) > out }"),
    ] {
        let edited = wet.replace(from, to);
        assert_ne!(edited, wet);
        let (l, r, swaps) = render_live(&wet, &[(3 * BAR + 100, &edited)], 8);
        assert_eq!(swaps, vec![4], "{to}");
        assert_identical(&reference, &(l, r), to);
    }
}

/// Two cases where the reverb does not cross a swap, both on purpose.
/// A scene that starts frozen holds the tail it was given when the `reverb`
/// line is the same; under a different `reverb` line it starts from its own
/// reverb, which has heard nothing yet, and not from the tail of other
/// settings held for as long as the scene lasts. And an edited return chain
/// is a new chain with its filters at rest: the reverb starts with it, as
/// the edited text played from there would, instead of arriving in it at
/// full level.
#[test]
fn a_frozen_start_and_an_edited_return_start_their_own_reverb() {
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let song = r#"
tempo 120
scale A minor
reverb size=0.9 damp=0.3
module keys pad { voice_mode poly attack 20ms release 100ms cutoff 800hz }
pattern hold { [1.2 3.2 5.2]:0.8 ..*15 }
pattern rest { -*16 }
track pad { play hold using pad level 0.3 reverb_send 0.9 out > master }
scene bloom { track pad { play hold using pad } }
scene held { reverb_freeze = 1 track pad { play rest using pad } }
arrange { bloom x4 held x4 }
"#;
    let reference = render_straight(song, 8);
    let held = rms(&reference.0[6 * BAR..8 * BAR]);
    assert!(held > 1e-3, "the frozen scene holds nothing: {held}");
    // The same `reverb` line, something else edited: the freeze holds the
    // tail it was given, as the song played straight does.
    let same = with_unused_pattern(song);
    let (l, r, swaps) = render_live(song, &[(3 * BAR + 100, &same)], 8);
    assert_eq!(swaps, vec![4]);
    assert_identical(&reference, &(l, r), "frozen, the same reverb line");
    // Another `reverb` line: the frozen scene starts from its own reverb.
    let other = song.replace("reverb size=0.9 damp=0.3", "reverb size=0.4 damp=0.8");
    let (l, _, swaps) = render_live(song, &[(3 * BAR + 100, &other)], 8);
    assert_eq!(swaps, vec![4]);
    // (Not silence: the new engine takes over at the start of the block the
    // bar line falls in, so its reverb hears the chord for what is left of
    // that block before the scene freezes it. How much depends on where in
    // the block the line falls, which the rate decides: under 5% of the
    // carried tail's level at 44.1 kHz, 9% at 32 kHz.)
    let own = rms(&l[6 * BAR..8 * BAR]);
    assert!(own < held * 0.2, "another reverb's tail is held: {own} against {held}");

    // An edited return chain: the new chain is what plays from the bar on.
    // Shut, here, so the tail the old one let through is gone.
    let chained = format!("{WASH}reverb_return {{ in > lowpass(1200, 0.05) > out }}\n");
    let edited = chained.replace("lowpass(1200, 0.05)", "gain(0)");
    let reference = render_straight(&chained, 8);
    let (l, _, swaps) = render_live(&chained, &[(3 * BAR + 100, &edited)], 8);
    assert_eq!(swaps, vec![4]);
    let mut straight = SongEngine::from_source(&edited).unwrap();
    straight.set_output_gain(tatum_core::dsl::isolate::output_gain(&chained).unwrap());
    straight.start();
    let (want, _) = straight.render_steps(8 * 16);
    let (now, want, was) = (rms(&l[7 * BAR..]), rms(&want[7 * BAR..]), rms(&reference.0[7 * BAR..]));
    assert!(want < was * 0.9, "the two chains are not told apart: {want} against {was}");
    assert!((now / want - 1.0).abs() < 0.05, "after the edit {now}, the edited song {want}, the old one {was}");
}

/// `type=hall` written on the `reverb` line of a playing song is no edit:
/// the send has one reverb, and the word chooses nothing.
#[test]
fn writing_type_hall_on_a_playing_song_changes_nothing() {
    let reference = render_straight(WASH, 6);
    let edited = WASH.replace("reverb size=0.9 damp=0.3", "reverb type=hall size=0.9 damp=0.3");
    assert_ne!(edited, WASH);
    let (l, r, _) = render_live(WASH, &[(2 * BAR + 100, &edited)], 6);
    assert_identical(&reference, &(l, r), "type=hall added");
}

/// One hat a bar, heard as it is and through a bus that is only a
/// `delay(1/8)` with no feedback: each bar is the hat and one echo of it.
fn echoed(tempo: u32) -> String {
    format!(
        "tempo {tempo}\nmodule beats kit {{ hihat_level 1.0 hihat_decay 0.02 }}\n\
         pattern b {{ hat: X - - - - - - - - - - - - - - - }}\n\
         bus echo\necho {{ in > delay(1/8, 0) > master }}\n\
         track dry {{ play b using kit out > master }}\n\
         track wet {{ play b using kit out > echo }}\n"
    )
}

/// How long after each hat its echo comes, in seconds, for every hat from
/// `from` on: the gaps between bursts that are under half a second (the
/// next hat is a bar away).
fn echo_gaps(l: &[f32], from: usize) -> Vec<f32> {
    let peak = l.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak > 0.0, "rendered silence");
    let quiet = (SAMPLE_RATE * 0.03) as usize;
    let mut starts = Vec::new();
    let mut last_loud: Option<usize> = None;
    for (i, s) in l.iter().enumerate() {
        if s.abs() > peak * 0.1 {
            if last_loud.is_none_or(|p| i - p > quiet) {
                starts.push(i);
            }
            last_loud = Some(i);
        }
    }
    starts
        .windows(2)
        .filter(|w| w[0] >= from)
        .map(|w| (w[1] - w[0]) as f32 / SAMPLE_RATE)
        .filter(|gap| *gap < 0.5)
        .collect()
}

/// The `tempo` line edited down while the song plays: a chain delay plays
/// the division it is written with at the new tempo, as a render of the
/// edited text does. Its line was cut to the tempo the engine was built at
/// (an eighth at 120 BPM and a fifth to spare, 0.3 s), an eighth at 90 is a
/// third of a second, and so it played a sixteenth for the rest of the
/// session. Both ways the edit can arrive: as a value on the engine that
/// plays, and with something else changed, on a new engine that takes the
/// bus over from the old one because the bus's own text is the same.
#[test]
fn a_tempo_edited_down_live_keeps_the_delay_its_division() {
    let offline = SongEngine::from_source(&echoed(90)).unwrap().render(3).0;
    let rendered = echo_gaps(&offline, 0);
    assert!(rendered.len() >= 2, "{rendered:?}");
    let eighth = 240.0 / 90.0 / 8.0;
    assert!(rendered.iter().all(|g| (g - eighth).abs() < 0.002), "a render at 90 BPM: {rendered:?}");

    let slower = echoed(90);
    let slower_and_more = with_unused_pattern(&slower);
    for (what, edit) in [("the tempo line alone", &slower), ("the tempo and a pattern", &slower_and_more)] {
        let (l, _, _) = render_live(&echoed(120), &[(BAR + BAR / 2, edit)], 10);
        // From two bars after the edit: the echo of the bar it fell in is
        // not what is asked about.
        let live = echo_gaps(&l, 4 * BAR);
        assert!(live.len() >= 2, "{what}: {live:?}");
        for gap in &live {
            assert!(
                (gap - rendered[0]).abs() < 0.002,
                "{what}: live the echo is {gap} s after the hat, and a render of the same text has it at {} s ({live:?})",
                rendered[0]
            );
        }
    }
}

/// Where a hall can stand: the send's reverb (the `reverb` line), a `hall`
/// on a track's chain, and a `hall` inside an instrument. `ATTACK` is where
/// its attack is written, in each one's own words.
const HALLS: [(&str, &str, &str); 3] = [
    (
        "the reverb line",
        " attack=MS",
        r#"
tempo 120
scale A minor
reverb size=0.9 damp=0.3ATTACK
module keys pad { voice_mode poly attack 300ms release 400ms cutoff 600hz }
pattern hold { [1.2 3.2 5.2]:0.8 ..*15 }
track pad { play hold using pad level 0.3 reverb_send 0.9 out > master }
"#,
    ),
    (
        "a hall on a track",
        ", attack=MSms",
        r#"
tempo 120
scale A minor
module keys pad { voice_mode poly attack 300ms release 400ms cutoff 600hz }
pattern hold { [1.2 3.2 5.2]:0.8 ..*15 }
track pad { play hold using pad level 0.3 out > hall(0.9, damp=30%ATTACK) > master }
"#,
    ),
    (
        "a hall in an instrument",
        ", attack=MSms",
        r#"
tempo 120
instrument wash { osc saw(110) > adsr(0.3, 0.1, 0.8, 0.4) > hall(0.9, damp=30%ATTACK) > out }
pattern hold { C2 ..*15 }
track pad { play hold using wash level 0.3 out > master }
"#,
    ),
];

/// An `attack` written, taken away or changed on a hall of a playing song,
/// while its tail rings: the song plays on through the swap and to the end
/// of the crossfade, and from there it is the edited song. `attack` is the
/// one setting of the hall that owns memory (its line), and the send's
/// reverb crosses the swap by trading settings with the new engine's: it
/// took the new one's line and left it the attack, and the engine being
/// retired, which plays on through the crossfade with that hall, read a line
/// it no longer held (the audio thread panicked on the bar after
/// `attack=120` was typed on the `reverb` line of a song that had none).
#[test]
fn an_attack_edited_while_the_tail_rings_plays_on() {
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let ms = |t: f32| (t * SAMPLE_RATE / 1000.0) as usize;
    for (place, word, song) in HALLS {
        let with = |attack: u32| {
            let written = if attack == 0 { String::new() } else { word.replace("MS", &attack.to_string()) };
            song.replace("ATTACK", &written)
        };
        // One edit, on bar 4: written, taken away, changed. And all three in
        // a row, so each also starts from a hall an edit has been through.
        for attacks in [&[0, 120][..], &[120, 0], &[120, 250], &[0, 120, 250, 0, 250]] {
            let what = format!("{place}, attack {attacks:?}");
            let texts: Vec<String> = attacks.iter().map(|&a| with(a)).collect();
            let edits: Vec<(usize, &str)> =
                texts[1..].iter().enumerate().map(|(k, text)| ((3 + k) * BAR + 100, text.as_str())).collect();
            let bars = 4 + edits.len() + 3;
            let reference = render_straight(&texts[0], bars);
            let (l, r, swaps) = render_live(&texts[0], &edits, bars);
            assert_eq!(swaps, (4..4 + edits.len()).collect::<Vec<_>>(), "{what}");
            let at = 4 * BAR;
            assert_eq!(first_difference(&reference.0[..at - BLOCK_SIZE], &l[..at - BLOCK_SIZE]), None, "{what}");
            let top = reference.0.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(
                l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 2.0 * top),
                "{what}: not the song any more (its peak unedited is {top})"
            );
            // The send's reverb crosses with its tail: right after the
            // first swap the song is as loud as it was.
            if place == "the reverb line" {
                let kept = rms(&l[at..at + ms(90.0)]) / rms(&reference.0[at..at + ms(90.0)]);
                assert!(kept > 0.84 && kept < 1.19, "{what}: the tail after the swap is {kept} of the unedited one");
            }
            // Three bars after the last edit it is the edited song: as the
            // last text sounds played from the start (at the level the
            // session set when it loaded the first).
            let mut straight = SongEngine::from_source(texts.last().unwrap()).unwrap();
            straight.set_output_gain(tatum_core::dsl::isolate::output_gain(&texts[0]).unwrap());
            straight.start();
            let (want, _) = straight.render_steps(bars * 16);
            let last = (bars - 1) * BAR..bars * BAR;
            let (now, want) = (rms(&l[last.clone()]), rms(&want[last]));
            assert!(
                now > 1e-4 && (now / want - 1.0).abs() < 0.1,
                "{what}: after the edits {now}, the edited song {want}"
            );
        }
    }
}
