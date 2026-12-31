//! What a scene may leave out: a track's `play` and `using` come from the top
//! level, and `extends` starts the scene from another one. Both are the scene
//! written out in full, to the sample.

use tatum_core::dsl::{self, compiler, isolate::Isolation, isolate};
use tatum_core::song_engine::SongEngine;

const RIG: &str = r#"
tempo 140
scale C minor
humanize 0.1
module bass low { cutoff 500hz decay 200ms }
module bass alt { cutoff 2khz decay 60ms }
module keys pad { attack 5ms sustain 0.6 }
module beats kit { }
pattern four { kick: X - - - X - - - X - - - X - - - }
pattern busy { kick: X - x - X - - x X - x - X - x x }
pattern line { C2:0.9 - C2:0.6 - Eb2:0.8 - G2:0.7 - }
pattern turn { G2:0.9 - F2:0.6 - Eb2:0.8 - C2:0.7 - }
pattern wide { [C3 Eb3 G3]:0.6 ..*15 }
track drums { play four using kit level 0.9 }
track bass  { play line every 2 rev using low level 0.6 delay_send 0.2 }
track pad   { play wide using pad level 0.3 reverb_send 0.3 out > chorus(0.3) > master }
master { in > out }
"#;

fn render(src: &str) -> Vec<f32> {
    let mut engine = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let (l, r) = engine.render(4);
    [l, r].concat()
}

fn same(short: &str, long: &str) {
    let (a, b) = (render(&format!("{RIG}{short}")), render(&format!("{RIG}{long}")));
    assert!(a.iter().any(|s| s.abs() > 0.01), "silence proves nothing");
    let at = a.iter().zip(&b).position(|(x, y)| x.to_bits() != y.to_bits());
    assert_eq!(at, None, "first sample that differs");
}

fn parse_error(src: &str) -> (usize, String) {
    let errs = dsl::parse(src).expect_err("this must not parse");
    assert_eq!(errs.len(), 1, "one mistake, one error: {errs:?}");
    (errs[0].line, errs[0].message.clone())
}

fn compile_error(src: &str) -> String {
    let song = dsl::parse(src).expect("parses");
    let errs = compiler::compile(&song).err().expect("this must not compile");
    assert_eq!(errs.len(), 1, "one mistake, one error: {errs:?}");
    errs[0].message.clone()
}

#[test]
fn a_scene_track_plays_what_the_top_level_says_unless_it_says_otherwise() {
    same(
        "scene a { track bass { } track drums { level 0.5 } }
         scene b { track bass { play turn } track pad { using alt } }
         arrange { a x2 b x2 }",
        "scene a { track bass { play line every 2 rev using low } track drums { play four using kit level 0.5 } }
         scene b { track bass { play turn using low } track pad { play wide using alt } }
         arrange { a x2 b x2 }",
    );
}

/// A `play` of its own is as written: the top level's transforms stay behind.
#[test]
fn a_new_play_does_not_take_the_old_transforms() {
    let song = dsl::parse(&format!("{RIG}scene a {{ track bass {{ play turn }} }}")).unwrap();
    let t = &song.scenes[0].tracks[0];
    assert_eq!((t.play.as_str(), t.transforms.len(), t.using_instrument.as_str()), ("turn", 0, "low"));
}

/// The top level may come after the scene, or be redefined under it, as in a
/// step of a set.
#[test]
fn the_top_level_is_the_one_the_file_ends_with() {
    let song = dsl::parse(&format!("scene a {{ track bass {{ }} }}\n{RIG}track bass {{ play turn }}")).unwrap();
    assert_eq!(song.scenes[0].tracks[0].play, "turn");
}

#[test]
fn a_track_with_nothing_to_inherit_says_what_is_missing() {
    assert!(compile_error(&format!("{RIG}track x {{ play line }}")).contains("track 'x': has no `using`"));
    assert!(compile_error(&format!("{RIG}track x {{ using low }}")).contains("track 'x': has no `play`"));
    let e = compile_error(&format!("{RIG}scene a {{ track nope {{ }} }}"));
    assert!(e.contains("'nope' is not declared at top level"), "{e}");
}

#[test]
fn extends_is_the_scene_written_out_in_full() {
    same(
        "scene verse { track drums { } track bass { level 0.4 pan -0.3 } }
         scene drop { extends verse track drums { play busy } track bass { level 0.7 } track pad { } }
         scene out { extends drop track drums { level 0 } track pad { arp up rate=16 } }
         arrange { verse x1 drop x2 out x1 }",
        "scene verse { track drums { play four } track bass { play line every 2 rev level 0.4 pan -0.3 } }
         scene drop { track drums { play busy } track bass { play line every 2 rev level 0.7 pan -0.3 } track pad { play wide } }
         scene out { track drums { play busy level 0 } track bass { play line every 2 rev level 0.7 pan -0.3 }
                     track pad { play wide arp up rate=16 } }
         arrange { verse x1 drop x2 out x1 }",
    );
}

/// On the scene's own line or inside it, before the tracks or after.
#[test]
fn extends_can_sit_in_either_place() {
    let read = |scene: &str| {
        let src = format!("{RIG}scene verse {{ track drums {{ }} track bass {{ level 0.4 }} }}\n{scene}");
        dsl::parse(&src).unwrap_or_else(|e| panic!("{e:?}")).scenes.pop().unwrap()
    };
    let inside = read("scene drop { extends verse track bass { level 0.7 } }");
    assert_eq!(inside.tracks.len(), 2);
    assert_eq!(inside, read("scene drop extends verse { track bass { level 0.7 } }"));
    assert_eq!(inside, read("scene drop { track bass { level 0.7 } extends verse }"));
}

/// A lane runs over the length of its scene, so the parent's stay with it,
/// and so do its tempo and overrides.
#[test]
fn extends_takes_the_tracks_and_nothing_else() {
    let song = dsl::parse(&format!(
        "{RIG}scene verse {{ tempo 90 reverb_mix = 0.5 auto low cutoff 0.1 > 0.9 track bass {{ }} }}
         scene drop {{ extends verse }}"
    ))
    .unwrap();
    let drop = &song.scenes[1];
    assert_eq!(drop.tracks, song.scenes[0].tracks);
    assert!(drop.tempo.is_none() && drop.overrides.is_empty() && drop.automations.is_empty());
}

#[test]
fn extends_of_a_scene_that_is_not_above_is_an_error_on_its_line() {
    let (line, e) = parse_error("scene verse { }\nscene drop {\n  extends vers\n}\n");
    assert_eq!(line, 3);
    assert!(e.contains("scene 'drop': extends 'vers'") && e.contains("Did you mean 'verse'?"), "{e}");

    let (line, e) = parse_error("scene drop extends verse { }\nscene verse { }\n");
    assert_eq!(line, 1);
    assert!(e.contains("further down"), "{e}");

    let (line, e) = parse_error("scene drop {\nextends drop }\n");
    assert_eq!(line, 2);
    assert!(e.contains("itself"), "{e}");

    let (line, e) = parse_error("scene a { }\nscene b { }\nscene c {\nextends a\nextends b\n}\n");
    assert_eq!(line, 5);
    assert!(e.contains("already extends 'a'"), "{e}");
}

/// `--mute` reads the song after the scene is whole, so an inherited track is
/// silenced as one written in the scene is.
#[test]
fn mute_reaches_an_inherited_track() {
    let src = format!("{RIG}scene a {{ track drums {{ }} track bass {{ }} }} scene b {{ extends a }}");
    let iso = Isolation { solo: vec![], mute: vec!["bass".into()] };
    let song = isolate::compile(&src, &iso).unwrap();
    let level = |s: usize, t: &str| song.scenes[s].tracks.iter().find(|x| x.name == t).unwrap().level;
    assert_eq!((level(1, "bass"), level(1, "drums")), (0.0, 0.9));
}
