//! `play riff on A2 C3`: one figure, and what its `_` is on each loop. It is
//! `play riff_a, riff_c` with neither written, so that is what every test
//! here plays it against.

use tatum_core::dsl::{self, ast::Song, compiler, lint};
use tatum_core::song_engine::SongEngine;

const HEAD: &str = "tempo 130\nscale A minor\nhumanize 0.1\nmodule bass low { cutoff 500hz }\nmodule keys pad { }\n";

fn parse(src: &str) -> Song {
    dsl::parse(src).unwrap_or_else(|e| panic!("{e:?}\n{src}"))
}

fn render(src: &str) -> Vec<f32> {
    let mut engine = SongEngine::from_source(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let (l, r) = engine.render(6);
    [l, r].concat()
}

fn same(short: &str, long: &str) {
    let (a, b) = (render(&format!("{HEAD}{short}")), render(&format!("{HEAD}{long}")));
    assert!(a.iter().any(|s| s.abs() > 0.01), "silence proves nothing");
    assert_eq!(a.iter().zip(&b).position(|(x, y)| x.to_bits() != y.to_bits()), None, "first sample that differs");
}

/// The one mistake `body` makes: its line, counted from the body's first, and
/// what is said.
fn error(body: &str) -> (usize, String) {
    let e = dsl::parse(&format!("{HEAD}{body}")).expect_err("must not parse");
    assert_eq!(e.len(), 1, "one mistake, one error: {e:?}");
    (e[0].line - HEAD.lines().count(), e[0].message.clone())
}

#[test]
fn a_figure_on_a_line_of_roots_is_one_pattern_each() {
    same(
        "pattern riff { _:0.9 - _:0.6 _+12 - _+7:0.5 ~_-5 .. }
         track bass { play riff on A2 F2 C#3 1.2 using low }",
        "pattern a { A2:0.9 - A2:0.6 A3 - E3:0.5 ~E2 .. }
         pattern f { F2:0.9 - F2:0.6 F3 - C3:0.5 ~C2 .. }
         pattern c { C#3:0.9 - C#3:0.6 C#4 - G#3:0.5 ~G#2 .. }
         pattern i { 1.2:0.9 - 1.2:0.6 A3 - E3:0.5 ~E2 .. }
         track bass { play a, f, c, i using low }",
    );
}

/// All a note can carry, and where a note can go.
#[test]
fn a_hole_is_a_note_wherever_a_note_goes() {
    same(
        "pattern riff { _?0.7(cutoff=0.8) _*3 [_ _+7]:0.6 .. <_ _+12:0.4 C3 ~_-12> {_ -}*2 _(3,8) A2 }
         track bass { play riff on E2 G2 using low }",
        "pattern e { E2?0.7(cutoff=0.8) E2*3 [E2 B2]:0.6 .. <E2 E3:0.4 C3 ~E1> E2 - E2 - E2(3,8) A2 }
         pattern g { G2?0.7(cutoff=0.8) G2*3 [G2 D3]:0.6 .. <G2 G3:0.4 C3 ~G1> G2 - G2 - G2(3,8) A2 }
         track bass { play e, g using low }",
    );
}

#[test]
fn a_chord_goes_where_a_note_would() {
    same(
        "pattern stab { _:0.7 .. - _:0.4(gate=0.3) }
         track pad { play stab on Dmaj9 Bm9/2 E7 C5/3 every 2 rev using pad }",
        "pattern d { Dmaj9:0.7 .. - Dmaj9:0.4(gate=0.3) }
         pattern b { Bm9/2:0.7 .. - Bm9/2:0.4(gate=0.3) }
         pattern e { E7/3:0.7 .. - E7/3:0.4(gate=0.3) }
         pattern c { C5/3:0.7 .. - C5/3:0.4(gate=0.3) }
         track pad { play d, b, e, c every 2 rev using pad }",
    );
}

/// The sign belongs to the `_` it touches; apart from it, `-` is a rest.
#[test]
fn a_minus_away_from_the_hole_is_a_rest() {
    let steps = |p: &str| parse(&format!("pattern riff {{ {p} }}")).patterns[0].rows[0].len();
    assert_eq!((steps("_-5"), steps("_ - 5.2"), steps("_ -"), steps("_:0.5 -*4")), (1, 3, 2, 5));
}

#[test]
fn on_goes_with_everything_a_play_line_has() {
    same(
        "pattern riff { _ - _+12 - }
         pattern turn { 1.2 2.2 3.2 5.2 }
         track bass { play riff on A2 F2, turn, { _ .. } on C3 G2 up 2 using low }
         track lead { play { _ - _+7 } on A3 using pad }
         scene a { track bass { } track lead { } }
         scene b { track bass { play riff on D2 E2 } track lead { play { _ } on A4 C5 } }
         arrange { a x4 b x2 }",
        "pattern ra { A2 - A3 - }
         pattern rf { F2 - F3 - }
         pattern turn { 1.2 2.2 3.2 5.2 }
         pattern c { C3 .. }
         pattern g { G2 .. }
         pattern l { A3 - E4 }
         pattern rd { D2 - D3 - }
         pattern re { E2 - E3 - }
         pattern la { A4 }
         pattern lc { [C5] }
         track bass { play ra, rf, turn, c, g up 2 using low }
         track lead { play l using pad }
         scene a { track bass { play ra, rf, turn, c, g up 2 using low } track lead { play l using pad } }
         scene b { track bass { play rd, re using low } track lead { play la, lc using pad } }
         arrange { a x4 b x2 }",
    );
}

/// The screen shows the line as written and writes it back; nothing calls the
/// figure, or a version of it, unused.
#[test]
fn the_line_reads_back_as_it_was_written() {
    let src = format!(
        "{HEAD}pattern riff {{ _ - _ - }}
         track bass {{ play riff on A2 Bm9/1 1.2 A2, {{ _ }} on C3 every 2 rev using low }}
         track two {{ play riff on A2 using low }}"
    );
    let song = parse(&src);
    let c = compiler::compile(&song).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(c.tracks[0].play_text, "riff on A2 Bm9/1 1.2 A2, {_...} on C3 every 2 rev");
    let names: Vec<&str> = song.patterns.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["{riff on A2}", "{riff on Bm9/1}", "{riff on 1.2}", "{{bass} on C3}"], "one of each");
    assert!(!lint::lint_song(&song).iter().any(|l| l.code == "unused_pattern"));

    // Nobody plays it: it compiles, and it is the one that is unused.
    let idle = parse(&format!("{HEAD}pattern riff {{ _ }}\npattern p {{ A2 }}\ntrack t {{ play p using low }}"));
    assert!(compiler::compile(&idle).is_ok());
    let said: Vec<_> = lint::lint_song(&idle).into_iter().filter(|l| l.code == "unused_pattern").collect();
    assert!(said.len() == 1 && said[0].message.contains("'riff'"), "{said:?}");
}

/// A pattern called as the track is not the notes inside the track.
#[test]
fn a_pattern_and_a_track_of_one_name_stay_two() {
    let song = parse("pattern bass { _ - }\ntrack bass { play bass on A2, { _ .. } on A2 }");
    assert_ne!(song.tracks[0].play, song.tracks[0].play_also[0]);
}

#[test]
fn a_mistake_is_one_error_on_the_line_that_makes_it() {
    let riff = "pattern riff { _ _+12 }\npattern plain { A2 }\npattern in { [_ C3] }\npattern slid { A2 ~_ }\npattern high { _+48 }\n";
    for (line, says) in [
        ("track t { using low\nplay riff }", "nothing says which note it is"),
        ("track t { using low\nplay plain on A2 }", "has no `_`"),
        ("track t { using low\nplay riff on }", "needs a note"),
        ("track t { using low\nplay riff on Am }", "this is a chord"),
        ("track t { using low\nplay in on Am }", "stands alone"),
        ("track t { using low\nplay slid on Am }", "slides into one note"),
        ("track t { using low\nplay high on G6 }", "outside what MIDI can play"),
        ("track t { using low\nplay riff on C10 }", "above what MIDI can play"),
        ("track t { using low\nplay riff on 9.2 }", "not a degree"),
        ("track t { using low\nplay riff on A2:0.5 }", "go on the pattern's `_`"),
        ("pattern d {\nkick: x _ x }", "a drum lane plays its drum"),
        ("pattern d {\n_+99 }", "up to 48"),
        ("midi {\npad 36 > latch t play riff }\ntrack t { play plain using low }", "a pad has no `on`"),
        ("midi {\npad 36 > latch t play riff on A2\n}\ntrack t { play plain using low }", "goes on a track's"),
    ] {
        let (at, message) = error(&format!("{riff}{line}"));
        assert_eq!(at, riff.lines().count() + 2, "{line}: {message}");
        assert!(message.contains(says), "{line}: {message}");
    }
    // A scene plays what the top level does, and does not say it again.
    let (at, _) = error(&format!("{riff}track t {{ play riff using low }}\nscene a {{ track t {{ }} }}"));
    assert_eq!(at, 6);
    // A name that is not there is still the error it was.
    let song = parse(&format!("{HEAD}track t {{ play rif on A2 using low }}"));
    assert!(compiler::compile(&song).err().unwrap()[0].message.contains("unknown pattern 'rif'"));
}

/// Past what a line can alternate between, the error says the line.
#[test]
fn more_roots_than_a_line_can_hold_is_an_error() {
    let roots = "A2 ".repeat(65);
    let song = parse(&format!("{HEAD}pattern riff {{ _ }}\ntrack t {{ play riff on {roots} using low }}"));
    let e = compiler::compile(&song).err().expect("too many");
    assert!(e[0].message.contains("65 versions of the pattern; the most is 64"), "{e:?}");
}

/// A screen that lights the note a track is on needs its place in the list:
/// the same chord may be written twice.
#[test]
fn a_track_says_which_place_of_its_list_it_is_on() {
    let mut e = SongEngine::from_source(
        "tempo 120\nmodule keys pad {}\ntrack pad { play { _ -*15 } on Gm9 Gm9 Cm9 Gm9 every 2 rev using pad out > master }\n",
    )
    .expect("compiles");
    e.start();
    let (mut l, mut r) = ([0.0f32; tatum_core::BLOCK_SIZE], [0.0f32; tatum_core::BLOCK_SIZE]);
    let mut seen = Vec::new();
    while seen.len() < 6 {
        e.process_block_stereo(&mut l, &mut r);
        if seen.len() < e.current_bar() + 1 {
            seen.push(e.track_alternative(0));
        }
    }
    assert_eq!(seen, [0, 1, 2, 3, 0, 1]);
}
