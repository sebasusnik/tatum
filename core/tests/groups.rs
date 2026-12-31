//! `{ a b }*4` in a pattern: the steps between the braces, that many times.
//! It is what the author would have typed, so every test here is against the
//! pattern typed out.

use tatum_core::dsl::{self, ast::PatternDef};
use tatum_core::song_engine::SongEngine;

fn pattern(body: &str) -> PatternDef {
    let src = format!("pattern p {{ {body} }}");
    dsl::parse(&src).unwrap_or_else(|e| panic!("{e:?}\n{src}")).patterns.remove(0)
}

fn same(short: &str, long: &str) {
    assert_eq!(pattern(short), pattern(long), "{short}");
}

fn errors(src: &str) -> Vec<(usize, String)> {
    dsl::parse(src).expect_err("must not parse").into_iter().map(|e| (e.line, e.message)).collect()
}

#[test]
fn a_group_is_its_steps_written_out() {
    same("{A2 C3}*3", "A2 C3 A2 C3 A2 C3");
    same("E2 {A2 - .. }*2 C3", "E2 A2 - .. A2 - .. C3");
    same("{ A2 }*1", "A2");
    // Everything a step can be, with what it carries.
    same(
        "{1.2:0.7(cutoff=0.4) ~A2?0.5 [A2 C3]:0.6 Fm9/3 <A2 C3> E2*3 -*2 ..*2 C2(3,8)}*2",
        "1.2:0.7(cutoff=0.4) ~A2?0.5 [A2 C3]:0.6 Fm9/3 <A2 C3> E2*3 -*2 ..*2 C2(3,8) \
         1.2:0.7(cutoff=0.4) ~A2?0.5 [A2 C3]:0.6 Fm9/3 <A2 C3> E2*3 -*2 ..*2 C2(3,8)",
    );
}

#[test]
fn a_group_goes_inside_another() {
    same("{ {A2 -}*2 C3 }*2", "A2 - A2 - C3 A2 - A2 - C3");
    same("{ - {{E2}*2 A2}*2 }*2", "- E2 E2 A2 E2 E2 A2 - E2 E2 A2 E2 E2 A2");
}

#[test]
fn a_group_repeats_part_of_a_drum_lane() {
    same(
        "\n kick: {X - - -}*3 X - x -\n hat: { - - x:0.5\n o*2 }*4\n snare: {- - - - X - - -}*2\n",
        "\n kick: X - - - X - - - X - - - X - x -\n\
          hat: - - x:0.5 o*2 - - x:0.5 o*2 - - x:0.5 o*2 - - x:0.5 o*2\n\
          snare: - - - - X - - - - - - - X - - -\n",
    );
}

/// The rows around it are as they were; inside it a line end is a space.
#[test]
fn a_group_may_be_written_across_lines() {
    same("A2 -\n { C3 -   # one\n\n E3 - }*2\n A2 .. ", "A2 -\n C3 - E3 - C3 - E3 -\n A2 ..");
}

/// Also through the engine, where random draws count the steps.
#[test]
fn a_group_sounds_as_written_out() {
    let song = |p: &str| {
        format!(
            "tempo 130\nhumanize 0.2\nmodule bass low {{ cutoff 500hz }}\npattern p {{ {p} }}\n\
             track t {{ play p every 2 rev using low }}"
        )
    };
    let render = |p: &str| SongEngine::from_source(&song(p)).unwrap().render(4);
    let short = render("{ {A2 - C3?0.5 ..}*3 ~E3 G2 }*2");
    assert!(short.0.iter().any(|s| s.abs() > 0.01));
    let once = "A2 - C3?0.5 .. A2 - C3?0.5 .. A2 - C3?0.5 .. ~E3 G2";
    assert!(short == render(&format!("{once} {once}")));
}

#[test]
fn a_mistake_in_a_group_is_one_error_on_its_line() {
    for (src, line, says) in [
        ("pattern p {\n A2 -\n {C3 -} E3\n}", 3, "right after its brace"),
        ("pattern p {\n {C3 -}*0 E3\n}", 2, "count 1..256"),
        ("pattern p {\n { }*4\n}", 2, "no steps"),
        ("pattern p {\n {C3\n foo}*4\n}", 3, "'foo'"),
        ("pattern p {\n ~{C3 -}*4\n}", 2, "on the group's first"),
        ("pattern p {\n A2\n {{{A2 -}*200}*200}*200\n}", 3, "the most is 4096"),
        ("pattern p {\n A2 -\n C3 -\n\npattern q { A2 }\ntrack t { play p }", 1, "never closed"),
        ("pattern p {\n A2 -\n {C3 -\n\npattern q { A2 }\ntrack t { play p }", 3, "never closed"),
    ] {
        let e = errors(src);
        assert_eq!((e.len(), e[0].0), (1, line), "{src}\n{e:?}");
        assert!(e[0].1.contains(says), "{e:?}");
    }
}

/// One brace for two: the group took the pattern's. Each is told once, and the
/// tracks below are not read as part of it (they made the pattern a scene, and
/// the song played without it).
#[test]
fn a_brace_short_is_told_and_nothing_below_is_swallowed() {
    let e = errors("pattern p {\n A2 -\n {C3 -*2\n}\ntempo 120\npattern q { A2 }\ntrack t { play p }");
    assert_eq!(e.iter().map(|e| e.0).collect::<Vec<_>>(), [3, 1], "{e:?}");
}
