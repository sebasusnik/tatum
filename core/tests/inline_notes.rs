//! `play { ... }`: the notes written inside the track that plays them. It is
//! the named pattern with nothing to name, to the sample, and what is under
//! that: where the hidden name comes from, which instrument a track without
//! `using` gets, and that an error is still on the line it was made.

use tatum_core::dsl::{self, ast::Song, compiler, lint};
use tatum_core::song_engine::SongEngine;

const HEAD: &str = "tempo 130\nscale A minor\nhumanize 0.1\nmodule bass low { cutoff 500hz }\nmodule beats kit { }\n";

fn parse(src: &str) -> Song {
    dsl::parse(src).unwrap_or_else(|e| panic!("{e:?}\n{src}"))
}

fn render(src: &str) -> Vec<f32> {
    let mut engine = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let (l, r) = engine.render(4);
    [l, r].concat()
}

fn same(short: &str, long: &str) {
    let (a, b) = (render(&format!("{HEAD}{short}")), render(&format!("{HEAD}{long}")));
    assert!(a.iter().any(|s| s.abs() > 0.01), "silence proves nothing");
    assert_eq!(a.iter().zip(&b).position(|(x, y)| x.to_bits() != y.to_bits()), None, "first sample that differs");
}

fn warnings(src: &str) -> Vec<(&'static str, String)> {
    let song = parse(src);
    compiler::compile(&song).unwrap_or_else(|e| panic!("{e:?}"));
    lint::lint_song(&song).into_iter().map(|l| (l.code, l.message)).collect()
}

#[test]
fn notes_in_the_track_are_the_named_pattern() {
    same(
        "track bass { play { 1.2 - 3.2:0.6 .. } every 2 rev using low level 0.7 }
         track drums {
             using kit
             play {
                 kick: X - - -  X - - -
                 hat:  - - x -  - - x x
             }
         }",
        "pattern line { 1.2 - 3.2:0.6 .. }
         pattern beat {
             kick: X - - -  X - - -
             hat:  - - x -  - - x x
         }
         track bass { play line every 2 rev using low level 0.7 }
         track drums { play beat using kit }",
    );
}

/// In a list with others, and in a scene, where the instrument is the top
/// level's.
#[test]
fn notes_take_turns_and_go_in_scenes() {
    same(
        "pattern line { 1.2 - 3.2 - }
         track bass { play line, { 5.2 - 4.2 - }, { 6.2 .. } using low }
         scene a { track bass { } }
         scene b { track bass { play { 1.1 .. .. .. } } }
         arrange { a x2 b x2 }",
        "pattern line { 1.2 - 3.2 - }
         pattern two { 5.2 - 4.2 - }
         pattern three { 6.2 .. }
         pattern low_note { 1.1 .. .. .. }
         track bass { play line, two, three using low }
         scene a { track bass { play line, two, three using low } }
         scene b { track bass { play low_note using low } }
         arrange { a x2 b x2 }",
    );
}

#[test]
fn the_hidden_names_come_from_the_track_and_its_scene() {
    let song = parse(
        "pattern p { A2 }
         track lead { play { A2 }, p, { C3 } }
         scene drop { track lead { play { E3 } } }
         scene drop { track lead { play { G3 } } }",
    );
    let names: Vec<&str> = song.patterns.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["p", "{lead}", "{lead 2}", "{drop.lead}", "{drop 2.lead}"]);
    assert_eq!(song.tracks[0].play_words(), "{...}, p, {...}");
    assert_ne!(song.scenes[0].tracks[0].play, song.scenes[1].tracks[0].play, "two scenes of a name keep their notes");
}

/// A rig's notes replaced by a step's: the old ones are gone, and nothing
/// warns of a pattern nobody could name.
#[test]
fn a_redefinition_replaces_the_notes() {
    let src = "module bass low { }\ntrack bass { play { A2 }, { C3 } using low level 0.4 }\n";
    let song = parse(&format!("{src}track bass {{ play {{ E2 }} }}"));
    assert_eq!(song.patterns.len(), 1);
    assert_eq!((song.tracks[0].play.as_str(), song.tracks[0].level), ("{bass}", Some(0.4)));

    let named = format!("{src}pattern p {{ E2 }}\ntrack bass {{ play p }}");
    assert_eq!(parse(&named).patterns.len(), 1, "`play p` leaves the notes unplayed");
    assert!(!warnings(&named).iter().any(|(code, _)| *code == "unused_pattern"));
}

/// The second of `play a, b` was called unused.
#[test]
fn every_pattern_of_a_list_is_played() {
    let src = "module bass low { }\npattern a { A2 }\npattern b { C3 }\ntrack t { play a, b using low }";
    assert!(!warnings(src).iter().any(|(code, _)| *code == "unused_pattern"));
}

#[test]
fn a_track_that_names_no_instrument_gets_one_by_its_own_name() {
    let kind = |src: &str| {
        let song = parse(src);
        let t = &song.tracks[0];
        assert_eq!(t.using_instrument, t.name);
        let kind = song.module_defs.iter().find(|m| m.name == t.name).map(|m| (m.module_type.clone(), m.params.len()));
        (kind, song.plain_tracks.len())
    };
    // Its own, wherever in the file it is, and also for a named pattern.
    assert_eq!(kind("track low { play { A2 } }\nmodule bass low { cutoff 500hz }"), (Some(("bass".into(), 1)), 0));
    assert_eq!(kind("pattern p { A2 }\nmodule bass low { }\ntrack low { play p }"), (Some(("bass".into(), 0)), 0));
    assert_eq!(kind("instrument low { osc saw(110) as s\ns > out }\ntrack low { play { A2 } }"), (None, 0));
    // None: a plain one of the kind the notes ask for.
    assert_eq!(kind("track lead { play { [A3 C4] .. } }"), (Some(("keys".into(), 0)), 1));
    assert_eq!(kind("track drums { play { kick: X - } }"), (Some(("beats".into(), 0)), 1));
}

/// Two lines are a song, and a plain module is a module: a lane reaches it,
/// and `check` says what is playing.
#[test]
fn a_plain_instrument_plays_and_check_says_so() {
    let src = "track drums { play { kick: X - - - } }\ntrack lead { play { Am .. - E3 } }\n";
    assert!(render(src).iter().any(|s| s.abs() > 0.01));
    let said = warnings(src);
    let plain: Vec<&String> = said.iter().filter(|(c, _)| *c == "default_instrument").map(|(_, m)| m).collect();
    assert_eq!(plain.len(), 2, "{said:?}");
    assert!(plain[0].contains("'drums'") && plain[0].contains("`beats`"), "{plain:?}");

    let swept = format!("{src}auto lead cutoff 200hz > 4khz over 4\n");
    assert_ne!(render(&swept), render(src));
    let own = "track lead { play { Am .. - E3 } }\nmodule keys lead { cutoff 500hz }";
    assert!(!warnings(own).iter().any(|(c, _)| *c == "default_instrument"));
}

/// A pattern by name with no `using` is more likely a misspelt track, or a
/// forgotten word, than a wish for a default.
#[test]
fn a_named_pattern_still_needs_an_instrument() {
    let song = parse("pattern p { A2 }\nmodule bass low { }\ntrack lwo { play p }");
    let errs = compiler::compile(&song).err().expect("no instrument");
    assert!(errs[0].message.contains("track 'lwo': has no `using`"), "{errs:?}");
}

#[test]
fn an_error_inside_is_on_its_own_line() {
    let errors = |src: &str| -> Vec<(usize, String)> {
        dsl::parse(src).expect_err("must not parse").into_iter().map(|e| (e.line, e.message)).collect()
    };
    let e = errors("track lead {\n  play {\n    A2 - foo -\n  } rev\n  using low\n}\n");
    assert_eq!((e.len(), e[0].0), (1, 3), "{e:?}");
    assert!(e[0].1.contains("track 'lead'") && e[0].1.contains("'foo'"), "{e:?}");

    let e = errors("tempo 120\ntrack kick {\n  play { X - - - }\n}\n");
    assert_eq!((e.len(), e[0].0), (1, 3), "{e:?}");
    assert!(e[0].1.contains("which drum") && e[0].1.contains("kick: x"), "{e:?}");

    let e = errors("track lead { play riff, }\n");
    assert_eq!(e[0].0, 1, "{e:?}");
}
