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
