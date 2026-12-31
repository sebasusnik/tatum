//! `bass roll` for `track bass { play roll }`, and `chords`, one line of
//! harmony for every track that names no note of its own. Each short song is
//! played against the long one it stands for.

use tatum_core::dsl::{self, ast::Song, compiler};
use tatum_core::song_engine::SongEngine;

const HEAD: &str = "tempo 130
scale C# minor
module bass bass { cutoff 500hz }
module keys pad { }
module keys lead { voice_mode unison }
module beats drums { }
pattern hook { - _:0.9 _:0.6 - - _:0.7 - - }
pattern roll { - _:0.7 _+12:0.9 _:0.7 }
pattern two  { _ .. .. .. .. .. .. .. .. .. .. .. .. .. .. -  - - - - _ - - - - - - - _ - - - }
";

fn parse(src: &str) -> Song {
    dsl::parse(&format!("{HEAD}{src}")).unwrap_or_else(|e| panic!("{e:?}\n{src}"))
}

fn render(body: &str, bars: u32) -> Vec<f32> {
    let src = format!("{HEAD}{body}");
    let mut engine = SongEngine::from_source(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let (l, r) = engine.render(bars);
    [l, r].concat()
}

fn same(short: &str, long: &str) {
    let (a, b) = (render(short, 5), render(long, 5));
    assert!(a.iter().any(|s| s.abs() > 0.01), "silence proves nothing");
    assert_eq!(a.iter().zip(&b).position(|(x, y)| x.to_bits() != y.to_bits()), None, "first sample that differs");
}

/// The one mistake `body` makes: its line, counted from the body's first, and
/// what is said.
fn error(body: &str) -> (usize, String) {
    let e = dsl::parse(&format!("{HEAD}{body}")).expect_err(body);
    assert_eq!(e.len(), 1, "one mistake, one error: {e:?}");
    (e[0].line - HEAD.lines().count(), e[0].message.clone())
}

#[test]
fn a_track_on_one_line_is_its_block() {
    let short = parse(
        "drums { kick: x - - -\n clap: - - x - } level 0.9 sidechain 0
         bass roll on 1.2 4.2 every 4 rev using bass level 0.6 gate 0.5
         pad hook on 1'9, { 1 - 3 } arp up rate=16 delay_send 0.2 out > saturate(0.3) > master
         lead { Am9 - _:0.5 } on 3
         lead level 0.5",
    );
    let long = parse(
        "track drums { play { kick: x - - -\n clap: - - x - } level 0.9 sidechain 0 }
         track bass { play roll on 1.2 4.2 every 4 rev using bass level 0.6 gate 0.5 }
         track pad { play hook on 1'9, { 1 - 3 } arp up rate=16 delay_send 0.2 out > saturate(0.3) > master }
         track lead { play { Am9 - _:0.5 } on 3 level 0.5 }",
    );
    assert_eq!(short, long);
}

#[test]
fn a_scene_has_them_too() {
    let short = parse(
        "drums { kick: x - - - }\nbass { 1 - }\npad { 1 3 }
         scene a { drums\n pad }
         scene b extends a { bass { 5 - } level 0.4\n pad level 0.2\n reverb_mix = 0.3 }
         arrange { a x2 b x2 }",
    );
    let long = parse(
        "track drums { play { kick: x - - - } }\ntrack bass { play { 1 - } }\ntrack pad { play { 1 3 } }
         scene a { track drums { }\n track pad { } }
         scene b extends a { track bass { play { 5 - } level 0.4 }\n track pad { level 0.2 }\n reverb_mix = 0.3 }
         arrange { a x2 b x2 }",
    );
    assert_eq!(short.scenes, long.scenes);
    assert_eq!(short.arrangement, long.arrangement);
}

/// What a name and a brace meant before, they mean.
#[test]
fn a_bus_keeps_its_chain() {
    let s = parse(
        "bus bass\nbass { in > glue() > master }\nbass\n{ in > drive(0.2) > master }\nbass { }\n
         bass { compress(0.3) > master }",
    );
    assert!(s.tracks.is_empty(), "{:?}", s.tracks);
    assert_eq!(s.bus_chains[0].chain[0].kind, "compress");
}

#[test]
fn a_name_nobody_has_is_an_error() {
    for (body, says) in [
        ("bas roll on 1", "Did you mean 'bass'?"),
        ("kick four", "unexpected 'kick' at top level: no instrument or track of this song has that name"),
        ("scene s { kick four }", "unexpected 'kick' in scene 's'"),
        ("lede { 1 - }", "Did you mean 'lead'?"),
        ("patern foo", "Did you mean 'pattern'?"),
        ("\nbass roll on 1 wat", "track 'bass'"),
        ("chords", "`chords` needs a note, a degree or a chord"),
        ("chords Am9:0.4 1", "`chords` takes notes and chords alone"),
        ("bass roll", "nothing says which note it is"),
    ] {
        let (line, message) = error(body);
        assert!(message.contains(says), "{body}: {message}");
        assert_eq!(line, body.matches('\n').count() + 1, "{body}");
    }
}

/// A chord lasts a bar whatever the length of the figure on it: a pad has the
/// chord, a voice alone its root, and a `bass` the root an octave under.
#[test]
fn chords_go_with_the_bar() {
    same(
        "chords 1'9 F#m9 b2'7 5\nbass roll\npad hook level 0.5\nlead two level 0.3",
        "track bass { play roll on C#2 C#2 C#2 C#2 F#2 F#2 F#2 F#2 D2 D2 D2 D2 G#2 G#2 G#2 G#2 }
         track pad  { play hook on 1'9 1'9 F#m9 F#m9 b2'7 b2'7 G#3 G#3 level 0.5 }
         track lead { play {
             C#3 .. .. .. .. .. .. .. .. .. .. .. .. .. .. -  - - - - F#3 - - - - - - - F#3 - - -
             D3 .. .. .. .. .. .. .. .. .. .. .. .. .. .. -  - - - - G#3 - - - - - - - G#3 - - -
         } level 0.3 }",
    );
    // A bar of six sixteenths and a half, and a figure that is slower.
    same("meter 3/4\nchords 1 4\npad { _ - - } slow 2", "meter 3/4\ntrack pad { play { _ - - } on 1 1 4 4 slow 2 }");
}

#[test]
fn a_track_that_says_its_notes_keeps_them() {
    same(
        "chords 1'9 4'9\nbass roll on G1\npad hook, { A3 - - -  - - - - }\ndrums { kick: x - - - }",
        "track bass { play roll on G1 }
         track pad { play { - 1'9:0.9 1'9:0.6 - - 1'9:0.7 - - }, { A3 - - -  - - - - },
                          { - 4'9:0.9 4'9:0.6 - - 4'9:0.7 - - }, { A3 - - -  - - - - } }
         track drums { play { kick: x - - - } }",
    );
    // An `instrument` is a bass by its name.
    same(
        "instrument sub_bass { osc sine(55) as s\n s > adsr(0.01, 0.1, 0.8, 0.05) > out }\nchords 1'9 4'9\nsub_bass { _ - _ - }",
        "instrument sub_bass { osc sine(55) as s\n s > adsr(0.01, 0.1, 0.8, 0.05) > out }
         track sub_bass { play { _ - _ - } on C#2 C#2 C#2 C#2 F#2 F#2 F#2 F#2 }",
    );
    // The arpeggiator walks the chord, on one voice too.
    same("chords 1'9 4'9\nlead { _ .. .. .. }\nlead arp up", {
        "track lead { play { _ .. .. .. } on 1'9 1'9 1'9 1'9 4'9 4'9 4'9 4'9 arp up }"
    });
}

/// The line reads back as it was written, and one chord is one pattern.
#[test]
fn what_it_says_is_kept() {
    let song = parse("chords 1'9\npad hook\nbass roll rev");
    assert_eq!(song.tracks[0].play_words(), "hook");
    assert_eq!((song.tracks[0].play.as_str(), song.tracks[0].play_also.len()), ("{hook on 1'9}", 0));
    assert_eq!(song.tracks[1].play, "{roll on C#2}");
    assert_eq!(song.chords[0].text, "1'9");
    // A module called `chords` can play a pattern, and a bus have a chain.
    let song = parse("module keys chords { }\nchords two\nchords { in > glue() > master }\nchords 1");
    assert_eq!((song.tracks.len(), song.bus_chains.len(), song.chords.len()), (1, 1, 1));
}

/// A figure that would take a hundred loops to come round is told apart from
/// one that takes a few.
#[test]
fn a_figure_that_never_fits_the_bar_says_so() {
    assert!(compiler::compile(&parse("chords 1 4 5\npad { _ - - - - - }")).is_ok());
    let (_, message) = error("chords 1 4 5 6 1 4 5\npad { _ - - - - - - - - - - - - }");
    assert!(message.contains("never comes round with the 7 bars of `chords`"), "{message}");
}
