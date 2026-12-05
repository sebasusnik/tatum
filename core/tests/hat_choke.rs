//! `choke <track>`: a note of one track cuts what another is sounding, as a
//! closed hat does an open one.
//!
//! The cut is the 4 ms fade a stolen voice gets, started on the sample the
//! choking note is struck. Each test renders a song with the line and without
//! it and compares samples; times are counted from the engine's rate, so the
//! same tests hold on a build at 22050 or 32000 Hz (`TATUM_SAMPLE_RATE`).

use tatum_core::graph::voice::Instrument;
use tatum_core::live::{Applied, LivePlanner, LivePlayer};
use tatum_core::song_engine::SongEngine;
use tatum_core::{BLOCK_SIZE, SAMPLE_RATE};

/// An open hat that rings for two seconds.
const RING: &str = "hat(decay=2000ms) as h\n  h > out";
/// A low sine with a long release and nothing that moves by itself: a step
/// in it is a cut, and two notes of it struck alike are the same samples.
const SINE: &str = "osc sine(110) as src\n  src > adsr(0.005, 0.1, 1.0, 2.0) as amp\n  amp > out";

const AT_0: &str = "C3 - - -  - - - -  - - - -  - - - -";
const AT_4: &str = "- - - -  C3 - - -  - - - -  - - - -";
const AT_8: &str = "- - - -  - - - -  C3 - - -  - - - -";
const AT_0_AND_4: &str = "C3 - - -  C3 - - -  - - - -  - - - -";
const AT_0_AND_8: &str = "C3 - - -  - - - -  C3 - - -  - - - -";

/// A closed hat of 20 ms on track `hat` and `ring` on track `open`, at 120
/// BPM: a step is an eighth of a second. `hat` and `open` are what each
/// track says after `using`.
fn song(ring: &str, closed: &str, open: &str, hat: &str, open_opts: &str) -> String {
    format!(
        r#"
tempo 120
instrument tick {{
  hat(decay=20ms) as h
  h > out
}}
instrument ring {{
  {ring}
}}
pattern closed {{ {closed} }}
pattern open {{ {open} }}
track hat  {{ play closed using tick {hat} }}
track open {{ play open using ring level 0.8 {open_opts} }}
"#
    )
}

fn render(src: &str, bars: u32) -> Vec<f32> {
    let mut e = SongEngine::from_source(src).unwrap_or_else(|err| panic!("{}", err));
    let (l, _) = e.render(bars);
    l
}

fn errors(src: &str) -> String {
    let song = match tatum_core::dsl::parse(src) {
        Ok(song) => song,
        Err(errs) => return errs.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("\n"),
    };
    match tatum_core::dsl::compiler::compile(&song) {
        Ok(_) => String::new(),
        Err(errs) => errs.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("\n"),
    }
}

fn ms(t: f32) -> usize {
    (t * 0.001 * SAMPLE_RATE) as usize
}

/// The sample step `n` of the bar starts on. Whole at every rate for the
/// steps used here (4 and 8).
fn step(n: usize) -> usize {
    (n as f32 * SAMPLE_RATE / 8.0) as usize
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

fn first_difference(a: &[f32], b: &[f32]) -> Option<usize> {
    a.iter().zip(b.iter()).position(|(x, y)| x != y)
}

/// The first sample that sounds.
fn onset(x: &[f32]) -> usize {
    x.iter().position(|v| *v != 0.0).expect("it sounds")
}

/// How many samples of silence a note of `body` starts with, played on the
/// instrument alone: a sine starts at zero, and so does an envelope. A note
/// first heard at `n` in a render was struck at `n` less this.
fn silent_start(body: &str) -> usize {
    let src = format!("tempo 120\ninstrument i {{\n{body}\n}}\npattern p {{ C3 }}\ntrack t {{ play p using i }}\n");
    let ast = tatum_core::dsl::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let song = tatum_core::dsl::compiler::compile(&ast).unwrap_or_else(|e| panic!("{e:?}"));
    let mut inst = Instrument::new(song.instruments[0].as_graph().expect("a graph").clone());
    inst.note_on(48, 0.8);
    let mut block = [0.0f32; BLOCK_SIZE];
    inst.process_block(&mut block);
    onset(&block)
}

#[test]
fn the_closed_hat_cuts_the_open_one_on_its_own_sample() {
    let plain = render(&song(RING, AT_4, AT_0, "level 0.8", ""), 1);
    let choked = render(&song(RING, AT_4, AT_0, "level 0.8 choke open", ""), 1);
    // The sample the closed hat is struck on, from a render of it alone.
    let hit = onset(&render(&song(RING, AT_4, "- - - -", "level 0.8", ""), 1))
        - silent_start("hat(decay=20ms) as h\n  h > out");
    // Not a sample differs before the closed hat, and the fade starts on it.
    assert_eq!(first_difference(&plain, &choked), Some(hit), "the cut starts with the closed hat");
    // Once the closed hat (20 ms) and the fade (4 ms) are over there is nothing left.
    let after = hit + ms(60.0)..hit + ms(1000.0);
    assert!(rms(&plain[after.clone()]) > 1e-3, "left alone the open hat rings on: {}", rms(&plain[after.clone()]));
    assert_eq!(peak(&choked[after]), 0.0, "choked, it is gone");
}

#[test]
fn the_cut_is_a_fade_of_four_milliseconds_and_not_a_step() {
    // The choking track at `level 0`: it is not heard and still chokes, so
    // what is rendered is the choked sound alone.
    let plain = render(&song(SINE, AT_4, AT_0, "level 0", ""), 1);
    let choked = render(&song(SINE, AT_4, AT_0, "level 0 choke open", ""), 1);
    // The sample step 4 is struck on, from a note of the same sine there.
    let hit = onset(&render(&song(SINE, AT_4, AT_4, "level 0", ""), 1)) - silent_start(SINE);
    assert_eq!(first_difference(&plain, &choked), Some(hit), "the same up to step 4, and cut there");
    assert!(rms(&plain[hit..hit + ms(100.0)]) > 0.01, "the note is still sounding when it is cut");

    // Gone 4 ms later, to the sample, at every rate.
    let fade = ms(4.0);
    assert!(peak(&choked[hit + fade - ms(1.0)..hit + fade - 2]) > 0.0, "still fading just before 4 ms");
    assert_eq!(peak(&choked[hit + fade + 1..]), 0.0, "nothing after 4 ms");

    // On the way it only falls: half of what it would have been at 2 ms.
    let mut last = 1.0f32;
    for i in hit..hit + fade {
        if plain[i].abs() < 0.01 {
            continue;
        }
        let g = choked[i] / plain[i];
        assert!(g <= last + 1e-3 && g >= -1e-3, "the gain goes {last} -> {g} at {} samples", i - hit);
        last = g;
    }
    let half = hit + fade / 2;
    let mid = (half - fade / 16..half + fade / 16)
        .filter(|&i| plain[i].abs() > 0.01)
        .map(|i| (choked[i] / plain[i] - 0.5).abs())
        .fold(1.0f32, f32::min);
    assert!(mid < 0.05, "half way down at 2 ms: the nearest it comes to a half there is {mid} off");

    // No click: the wave moves no faster in a sample than the sine did.
    let calm = max_step(&plain[hit - ms(50.0)..hit]);
    let cut = max_step(&choked[hit - 1..hit + fade + 2]);
    assert!(cut <= calm * 1.05, "a step of {cut} in the cut; the note alone moves {calm} a sample");
}

#[test]
fn a_choked_track_struck_again_plays_whole() {
    let choked = render(&song(SINE, AT_4, AT_0_AND_8, "level 0 choke open", ""), 1);
    let alone = render(&song(SINE, AT_4, AT_8, "level 0", ""), 1);
    let again = onset(&alone);
    assert!(again >= step(8), "the reference strikes on step 8");
    assert_eq!(peak(&choked[again - ms(100.0)..again]), 0.0, "silent between the cut and the next note");
    assert_eq!(first_difference(&choked[again..], &alone[again..]), None, "the note after a choke is a note like any");
}

#[test]
fn a_note_struck_on_the_same_step_as_the_choke_is_not_cut() {
    // Closed and open on one step: the open hat before it is cut, this one plays.
    let choked = render(&song(SINE, AT_4, AT_0_AND_4, "level 0 choke open", ""), 1);
    let alone = render(&song(SINE, AT_4, AT_4, "level 0", ""), 1);
    let hit = onset(&alone);
    let settled = hit + ms(4.0) + 1;
    assert!(rms(&choked[settled..settled + ms(200.0)]) > 0.01, "the new note sounds");
    assert_eq!(
        first_difference(&choked[settled..], &alone[settled..]),
        None,
        "after the fade it is the new note alone, whole"
    );
}

#[test]
fn a_track_may_choke_itself_and_then_plays_one_note_at_a_time() {
    let mono = render(&song(SINE, "- - - -", AT_0_AND_4, "level 0", "choke open"), 1);
    let alone = render(&song(SINE, "- - - -", AT_4, "level 0", ""), 1);
    let settled = onset(&alone) + ms(4.0) + 1;
    assert_eq!(first_difference(&mono[settled..], &alone[settled..]), None);
}

#[test]
fn it_is_the_same_every_run() {
    let src = song(RING, "C3 C3 C3 C3  C3 C3 C3 C3", "- - C3 -  - - C3 -", "level 0.8 choke open", "");
    assert_eq!(render(&src, 2), render(&src, 2));
}

#[test]
fn choke_names_a_track_that_plays_an_instrument() {
    let e = errors(&song(RING, AT_4, AT_0, "choke opne", ""));
    assert!(e.contains("choke 'opne' names no track (tracks: hat, open)"), "{e}");

    let kit = r#"
tempo 120
module beats kit { }
instrument tick {
  hat() as h
  h > out
}
pattern k { kick: X - - - }
pattern c { C3 - - - }
track drums { play k using kit }
track hat { play c using tick choke drums }
"#;
    let e = errors(kit);
    assert!(e.contains("needs both tracks to play an `instrument`, and 'drums' plays the module 'kit'"), "{e}");

    let scene = format!(
        "{}scene a {{ track hat {{ play closed using tick choke hat }} track open {{ play open using ring }} }}\n",
        song(RING, AT_4, AT_0, "choke open", "")
    );
    let e = errors(&scene);
    assert!(e.contains("cannot set `choke` in a scene"), "{e}");
    // Saying again what the track says is not a change.
    let same = scene.replace("choke hat", "choke open");
    assert_eq!(errors(&same), "");
}

/// A key or a pad played into the choking track chokes as its pattern does.
#[test]
fn a_note_played_live_into_the_track_chokes_too() {
    let run = |src: &str| {
        let mut e = SongEngine::from_source(src).unwrap_or_else(|err| panic!("{}", err));
        e.start();
        let (mut l, mut r) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        let mut out = Vec::new();
        for block in 0..ms(600.0) / BLOCK_SIZE {
            if block == ms(200.0) / BLOCK_SIZE {
                e.live_note_on(0, 48, 0.8);
            }
            e.process_block_stereo(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        out
    };
    // The closed hat's pattern is rests, and its track is not heard.
    let plain = run(&song(SINE, "- - - -", AT_0, "level 0", ""));
    let choked = run(&song(SINE, "- - - -", AT_0, "level 0 choke open", ""));
    assert!(rms(&plain[ms(300.0)..]) > 0.01, "left alone the note rings on");
    assert_eq!(peak(&choked[ms(300.0)..]), 0.0, "the key cut it");
    assert_eq!(first_difference(&plain[..ms(190.0)], &choked[..ms(190.0)]), None, "and nothing before the key");
}

/// A swap in a live session: the line added while the song plays holds from
/// the bar the swap lands on, and not before.
#[test]
fn the_line_added_live_chokes_from_the_swap_on() {
    // An open hat of 300 ms, so that nothing rings across a bar line.
    let ring = "hat(decay=300ms) as h\n  h > out";
    let closed = "- - - -  C3 - - -  - - - -  C3 - - -";
    let open = "- - C3 -  - - - -  - - C3 -  - - - -";
    let plain = song(ring, closed, open, "level 0.8", "");
    let choked = song(ring, closed, open, "level 0.8 choke open", "");
    let bar = step(16);
    let bars = 4;

    let gain = tatum_core::dsl::isolate::output_gain(&plain).unwrap();
    let straight = |src: &str| {
        let mut e = SongEngine::from_source(src).unwrap();
        e.set_output_gain(gain);
        e.start();
        e.render_steps(bars * 16).0
    };
    let (was, will) = (straight(&plain), straight(&choked));
    assert_ne!(was[2 * bar..], will[2 * bar..], "the line is heard in the last two bars");

    let mut planner = LivePlanner::new();
    let mut player = LivePlayer::new();
    let plan = planner.plan(&plain, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
    assert_eq!(player.apply(plan), Applied::Loaded);
    player.start();
    let total = bars * bar;
    let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
    let mut pos = 0;
    let mut edited = false;
    let mut swapped = Vec::new();
    while pos < total {
        if !edited && pos >= bar + 1000 {
            let plan = planner.plan(&choked, player.generation()).unwrap_or_else(|e| panic!("{}", e.to_json()));
            assert_ne!(player.apply(plan), Applied::Stale);
            edited = true;
        }
        let chunk = BLOCK_SIZE.min(total - pos);
        if let Some(b) = player.process(&mut l[pos..pos + chunk], &mut r[pos..pos + chunk]) {
            swapped.push(b);
        }
        while player.take_retired().is_some() {}
        pos += chunk;
    }
    assert_eq!(swapped, vec![2], "the edit lands on bar 2");
    assert_eq!(first_difference(&l[..2 * bar], &was[..2 * bar]), None, "as it was before the swap");
    assert_eq!(first_difference(&l[2 * bar..], &will[2 * bar..]), None, "choked from the swap on");
}
