//! Notes and chords by their place in the song's scale.

use tatum_core::dsl::{self, ast::Song, compiler};

const HEAD: &str = "tempo 130\nscale C# minor\nmodule bass low { cutoff 500hz }\nmodule keys pad { }\n";

fn parse(src: &str) -> Song {
    dsl::parse(&format!("{HEAD}{src}")).unwrap_or_else(|e| panic!("{e:?}\n{src}"))
}

/// Every pattern of `body` as the engine reads it.
fn steps(body: &str) -> Vec<String> {
    let c = compiler::compile(&parse(body)).unwrap_or_else(|e| panic!("{e:?}\n{body}"));
    c.patterns.iter().map(|p| format!("{:?}", p.steps)).collect()
}

/// `short` plays what `long` does, step by step.
fn same(short: &str, long: &str) {
    assert_eq!(steps(&format!("pattern p {{ {short} }}")), steps(&format!("pattern p {{ {long} }}")), "{short}");
}

/// The one mistake `body` makes: its line, counted from the body's first, and
/// what is said.
fn error(body: &str) -> (usize, String) {
    let e = dsl::parse(&format!("{HEAD}{body}")).expect_err(body);
    assert_eq!(e.len(), 1, "one mistake, one error: {e:?}");
    (e[0].line - HEAD.lines().count(), e[0].message.clone())
}

#[test]
fn a_degree_is_its_note_in_the_scale() {
    same("1.3 7.0 [1.3 3.3 5.3]:0.6 <1.4:0.5 ~2.4>", "C#3 B0 [C#3 E3 G#3]:0.6 <C#4:0.5 ~D#4>");
}

/// On its own a degree counts up from octave 3, where a chord with no octave
/// is; `1.0` still says octave 0.
#[test]
fn a_degree_without_its_octave_counts_up_from_octave_three() {
    same("1 7 8:0.6 14 [1 3 5 9] <1 ~10> ~5*2 1.0", "1.3 7.3 1.4:0.6 7.4 [1.3 3.3 5.3 2.4] <1.3 ~3.4> ~5.3*2 C#0");
    // A tie, a group and a chord symbol against it are what they were.
    same("{1..*2}*2 5 -*2", "1.3 .. .. 1.3 .. .. 5.3 - -");
    let figure = "pattern p { _ _+12 }\n";
    // The last three are what the track plays, moved or not.
    let bass = |on: &str| {
        let all = steps(&format!("{figure}track t {{ play p on {on} using low }}"));
        all[all.len() - 3..].to_vec()
    };
    assert_eq!(bass("1 4 8 octave -1"), bass("1.2 4.2 1.3"), "the track's register");
    // The line reads back as written.
    assert_eq!(
        parse(&format!("{figure}track t {{ play p on 1 8 1.0 5.2 using low }}")).tracks[0].play_words(),
        "p on 1 8 1.0 5.2"
    );
}

/// A number that is no degree used to go without a word, and the steps after
/// it came early; `1.10` was `1.1`.
#[test]
fn a_number_that_is_no_degree_is_an_error_where_it_is() {
    for (step, says) in [
        ("8.4:0.7", "an octave up is `1.5`"),
        ("[1.3 9.2:0.4]:0.6", "an octave up is `2.3`"),
        ("<1.3 ~8.4>", "an octave up is `1.5`"),
        ("0.4", "0.4 is not a degree"),
        ("15.2", "15.2 is not a degree"),
        ("0.45", "0.45 is not a degree"),
        ("15", "15 is not a degree"),
        ("0", "0 is not a degree"),
        ("1.10", "one digit for its octave"),
        ("1.25", "one digit for its octave"),
        ("b2.4", "`b2` is a note"),
    ] {
        let (line, message) = error(&format!("pattern p {{\n1.2 -\n{step} -\n}}"));
        assert_eq!(line, 3, "{step}: {message}");
        assert!(message.contains(says), "{step}: {message}");
    }
    let (_, message) = error("pattern p { _ }\ntrack t { play p on 1.2 8.2 using low }");
    assert!(message.contains("an octave up is `1.3`"), "{message}");
}

/// `'9` stacks thirds on the degree, all of them the scale's.
#[test]
fn a_size_after_a_degree_is_a_chord_of_the_scale() {
    same("1'5 2'5 3'5 4'5 5'5 6'5 7'5", "C#m/3 [D#3 F#3 A3] E/3 F#m/3 G#m/3 A/3 B/3");
    same("1'9:0.6(gate=0.5) 6'7/2 8'7 10'5/2", "C#m9:0.6(gate=0.5) Amaj7/2 C#m7/4 E/3");
    same("1'add9 4'11/2 4'13 6'6 1'6", "C#madd9 F#m11/2 F#m13 A6/3 [C#3 E3 G#3 A3]");
    // A type goes in the same place, and is as it says.
    same("1'm6 5'sus4 5'7sus4/2 5'dom7 7'dim7 1'maj", "C#m6 G#sus4 G#7sus4/2 G#7/3 Bdim7 C#/3");
    // The note alone, with all a note can carry.
    same("1'1 ~4'1/2:0.5 5'1*3 5'1(3,8)", "1 ~4.2:0.5 5*3 5(3,8)");
}

/// The chord symbols and notes `chords` is in `scale`.
fn in_scale(scale: &str, chords: &str) -> String {
    let src = format!("module keys pad {{ }}\npattern p {{ {chords} }}\ntrack t {{ play p using pad }}\n{scale}");
    let song = dsl::parse(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let c = compiler::compile(&song).unwrap_or_else(|e| panic!("{e:?}"));
    format!("{:?}", c.patterns[0].steps)
}

/// The scale has the last word, with a symbol for the chord or without. It
/// can be on any line.
#[test]
fn a_scale_makes_chords_that_have_no_symbol() {
    // A flat ninth is just the scale's second.
    assert_eq!(in_scale("scale E phrygian", "1'9 2'7 5'7"), in_scale("", "[E3 G3 B3 D4 F4] Fmaj7/3 Bm7b5/3"));
    assert_eq!(in_scale("scale E phrygian_dominant", "1'7 7'm7"), in_scale("", "E7/3 Dm7/4"));
    assert_eq!(in_scale("", "1'5 6'7 5'7/2"), in_scale("scale C major", "C/3 Am7 G7/2"));
    // The octave is the degree's, `6'5/3` on `6.3`; a chord symbol's is C's.
    assert_eq!(in_scale("scale A minor", "6'5/3 [6.3 1.4 3.4]"), in_scale("", "F/4 F/4"));
}

/// `b2` is a semitone over the root in every scale: it counts from the major
/// one. Where the song's has that note the chord is the scale's, and where it
/// has not, a major one with a major seventh.
#[test]
fn a_flat_degree_counts_from_the_major_scale() {
    let is = |scale: &str, chords: &str, symbols: &str| {
        assert_eq!(in_scale(scale, chords), in_scale("", symbols), "{scale}: {chords}");
    };
    is("scale C# minor", "b2'5 b2'7 b2'9/2 b2'6 b5'7", "D/3 Dmaj7 Dmaj9/2 D6/3 Gmaj7");
    is("scale E phrygian", "b2'7 b2'9 b2'1", "Fmaj7/3 Fmaj9/3 F3");
    is("scale E phrygian", "b3'7 b6'7/2 b7'7", "G7/3 Cmaj7/3 Dm7/4");
    is("scale E locrian", "b5'7", "A#maj7");
    is("scale F# minor", "1'9 6'7/2 b2'7 5'7sus4/2", "F#m9 Dmaj7 Gmaj7 C#7sus4");
    // The sixth of a minor scale is flat already: both are that one.
    is("scale C# minor", "b6'7 b3'9 b7'7", "Amaj7 Emaj9 B7/3");
    same("b6'7 b3'9 b7'11", "6'7 3'9 7'11");
    is("scale C major", "b7'7 b6'9 b3'5", "A#maj7 G#maj9 D#/3");
    // A type is as it says, on the same note.
    is("scale E phrygian", "b2'm7 b2'dom7/2 b5'dim", "Fm7 F7/2 A#dim");
    // Its note alone goes wherever a note does; without the size it is B2.
    same("b2'1 b5'1/2:0.7 [1.3 b2'1:0.4] <1 ~b2'1/4> b2", "D3 G2:0.7 [C#3 D3:0.4] <C#3 ~D4> B2");
}

#[test]
fn a_chord_by_degree_fills_a_hole() {
    let figure = "pattern stab { _:0.7 .. - _:0.4(gate=0.3) }\npattern run { _ - _+12 [_ _+7] }\n";
    let same = |short: &str, long: &str| {
        let line = |on: &str| steps(&format!("{figure}track pad {{ play {on} using pad }}"));
        assert_eq!(line(short), line(long), "{short}");
    };
    same("stab on 1'9 4'9/2 b2'7 5'dom7 iter 4", "stab on C#m9 F#m9/2 Dmaj7 G#7/3 iter 4");
    // Only the `'` makes a chord: these are notes, and move like notes.
    same("run on 1 1.2 5'1/2 b2'1", "run on C#3 C#2 G#2 D3");
    let song = parse(&format!("{figure}track pad {{ play stab on 1'9 b2'7/2 5'sus4 1.2 4, run on 2 rev using pad }}"));
    assert_eq!(song.tracks[0].play_words(), "stab on 1'9 b2'7/2 5'sus4 1.2 4, run on 2");
}

#[test]
fn a_chord_by_degree_that_is_not_one_is_an_error() {
    for (body, says) in [
        ("pattern p { 1'8:0.5 - }", "`'8` is not a chord"),
        ("pattern p { 1' 9 }", "`'` is not a chord"),
        ("pattern p { 15'7 }", "15 is not a degree"),
        ("pattern p { 1.2'9 }", "after its size, like `1'9/2`"),
        ("pattern p { 1'9/12 }", "chord 1'9: expected an octave"),
        ("pattern p { A2'7 }", "`A2` is not a degree"),
        ("pattern p { b1'7 }", "`b1` is not a degree"),
        ("pattern p { b9'7 }", "`b9` is not a degree"),
        ("pattern p { Fm9'7 }", "unexpected `'7`"),
        ("pattern p { [1'9/2 C3] }", "`1'9/2` is a chord by itself"),
        ("pattern p { <1.3 4'5> }", "`4'5` is a chord by itself"),
        ("pattern p { _+12 }\ntrack t { play p on 1'9 using pad }", "this is a chord"),
        ("pattern p { _ }\ntrack t { play p on 1'9:0.5 using pad }", "go on the pattern's `_`"),
        ("pattern p { _ }\ntrack t { play p on 1'8 using pad }", "`'8` is not a chord"),
    ] {
        let (line, message) = error(body);
        assert_eq!(line, body.lines().count(), "{body}: {message}");
        assert!(message.contains(says), "{body}: {message}");
    }
}
