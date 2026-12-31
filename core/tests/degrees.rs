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
