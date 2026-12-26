//! Mistakes in the text that used to be dropped, or to be reported as
//! something else: a lock out of range, a reserved word as a node's name, a
//! bare `E7` read as a chord, and two instrument nodes that cost a graph per
//! voice.

use tatum_core::dsl;

fn lints(src: &str) -> Vec<(String, String, String)> {
    let song = dsl::parse(src).unwrap_or_else(|e| panic!("{e:?}"));
    dsl::lint::lint_song(&song).into_iter().map(|l| (String::from(l.code), l.message, l.hint)).collect()
}

fn found(src: &str, code: &str) -> Vec<(String, String)> {
    lints(src).into_iter().filter(|(c, _, _)| c == code).map(|(_, m, h)| (m, h)).collect()
}

// ── a step's `res=` is 0..1, as everywhere else ──────────────────────────────

fn lock_song(lock: &str) -> String {
    format!(
        "tempo 120\nmodule bass acid {{ cutoff 0.3 }}\n\npattern p {{\n  1.1:0.9{lock} - - -\n}}\ntrack t {{ play p using acid out > master }}\n"
    )
}

#[test]
fn a_step_res_over_one_is_an_error_with_its_line() {
    let errs = dsl::parse(&lock_song("(res=1.1)")).expect_err("res over 1");
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].line, 5, "{errs:?}");
    assert!(errs[0].message.contains("res = 1.1 is out of range (0..1)"), "{}", errs[0].message);
    let errs = dsl::parse(&lock_song("(res=-0.2)")).expect_err("res under 0");
    assert!(errs[0].message.contains("out of range (0..1)"), "{}", errs[0].message);
    // one mistake, one error: a unit already has its own
    let errs = dsl::parse(&lock_song("(res=80%)")).expect_err("res with a unit");
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].message.contains("has a unit"), "{}", errs[0].message);
    // the ends and the middle still parse
    for ok in ["(res=0)", "(res=0.5)", "(res=1)", "(cutoff=0.4, res=1, gate=0.5)"] {
        assert!(dsl::parse(&lock_song(ok)).is_ok(), "{ok}");
    }
}

// ── a reserved word cannot name a node ───────────────────────────────────────

fn graph(alias: &str) -> String {
    format!(
        "tempo 120\ninstrument x {{\n  osc saw(110) as {alias}\n  {alias} > adsr(0.01, 0.1, 0.5, 0.1) as e\n  e > out\n}}\npattern p {{ C3 - - - }}\ntrack t {{ play p using x out > master }}\n"
    )
}

#[test]
fn a_reserved_word_as_a_node_name_says_so() {
    for word in ["level", "pan", "velocity", "track", "as", "c3", "x4", "o", "g", "x", "X"] {
        let errs = dsl::parse(&graph(word)).expect_err(word);
        // `as level` is refused at the name and again where it is used; a
        // drum letter has always been taken after `as`, so only the use is
        let drum = matches!(word, "o" | "g" | "x" | "X");
        assert_eq!(errs.len(), if drum { 1 } else { 2 }, "{word}: {errs:?}");
        for e in &errs {
            assert!(e.message.contains(&format!("`{word}` is a reserved word")), "{word}: {}", e.message);
            assert!(e.message.contains("use another name"), "{word}: {}", e.message);
            assert!(!e.message.contains("DrumGhost") && !e.message.contains("got Level"), "{}", e.message);
        }
    }
    // `level = ...` at the head of a line is the same mistake
    let src = "tempo 120\ninstrument x {\n  level = osc saw(110)\n  level > out\n}\n";
    let errs = dsl::parse(src).expect_err("level =");
    assert!(errs[0].message.contains("`level` is a reserved word"), "{}", errs[0].message);
    assert_eq!(errs[0].line, 3);
    // an ordinary name goes on working, and a drum letter that nothing uses
    let unused = "tempo 120\ninstrument x {\n  osc saw(110) as o\n  osc saw(55) as lvl\n  lvl > out\n}\n";
    assert!(dsl::parse(unused).is_ok());
    assert!(dsl::parse(&graph("lvl")).is_ok());
}

#[test]
fn a_stray_keyword_on_an_instrument_line_is_not_called_a_name() {
    let reserved =
        |errs: &[dsl::error::ParseError]| errs.iter().filter(|e| e.message.contains("reserved word")).count();
    // an instrument missing its `}`: the lines after it are not names
    let src = "tempo 120\ninstrument x {\n  osc saw(110) as o1\n  o1 > out\n\npattern p { C3 - - - }\npattern q { C3 - - - }\ntrack t { play p using x out > master }\n";
    let errs = dsl::parse(src).expect_err("unclosed");
    assert_eq!(reserved(&errs), 0, "{errs:?}");
    // `pan` without its parentheses
    let src =
        "tempo 120\ninstrument x {\n  osc saw(110) as o1\n  o1 > adsr(0.01, 0.1, 0.5, 0.1) as e\n  e > pan > out\n}\n";
    let errs = dsl::parse(src).expect_err("pan");
    assert_eq!(reserved(&errs), 0, "{errs:?}");
    assert!(errs.iter().any(|e| e.message.contains("pan(0.3)")), "{errs:?}");
    // `level 0.8`, written like `gain 0.8`
    let src = "tempo 120\ninstrument x {\n  osc saw(110) as o1\n  level 0.8\n  o1 > out\n}\n";
    let errs = dsl::parse(src).expect_err("level 0.8");
    assert_eq!(reserved(&errs), 0, "{errs:?}");
    // a reserved word named on a one-line block leaves the `}` alone
    let src = "tempo 120\ninstrument x { osc saw(110) as level  level > out }\npattern p { C3 - - - }\ntrack t { play p using x out > master }\n";
    let errs = dsl::parse(src).expect_err("one line");
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert!(errs.iter().all(|e| e.line == 2), "{errs:?}");
}

// ── `E7` is a chord, and the design check says so ────────────────────────────

fn chords(body: &str) -> String {
    format!(
        "tempo 120\nmodule keys pad {{ voice_mode poly }}\npattern p {{\n  {body}\n}}\ntrack t {{ play p using pad out > master }}\n"
    )
}

#[test]
fn a_bare_octave_7_token_warns_unless_the_pattern_writes_chords() {
    let w = found(&chords("C6:0.7 - E7:0.4 - G7:0.35 - E7 -"), "chord_or_note");
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].0.contains("`E7`, `G7`") && w[0].0.contains("read as the chords"), "{}", w[0].0);
    assert!(w[0].1.contains("[E7]") && w[0].1.contains("E7/3"), "{}", w[0].1);
    // Eb9 is a note too (G9 is the top of MIDI)
    assert_eq!(found(&chords("C4 - Eb9 .. - -"), "chord_or_note").len(), 1);
    // a progression of nothing but such chords is not warned
    assert!(found(&chords("Eb9 .. - -"), "chord_or_note").is_empty());
    assert!(found(&chords("C7 .. - - F7 .. - - G7 .. - - C7 .. - -"), "chord_or_note").is_empty());
    // a pattern that writes chords as chords is not warned
    assert!(found(&chords("Fm9 .. - - C7 .. - -"), "chord_or_note").is_empty());
    assert!(found(&chords("C7 .. - - Fm9 .. - -"), "chord_or_note").is_empty());
    // an octave says what it is, and so do the brackets
    assert!(found(&chords("C7/3 .. - -"), "chord_or_note").is_empty());
    assert!(found(&chords("[E7] - - -"), "chord_or_note").is_empty());
    // C8 is a note; Eb11 cannot be one
    assert!(found(&chords("C8 - - -"), "chord_or_note").is_empty());
    assert!(found(&chords("Eb11 .. - -"), "chord_or_note").is_empty());
}

#[test]
fn the_ways_out_of_the_warning_mean_what_they_say() {
    use tatum_core::dsl::ast::{NoteRef, Step};
    let step = |body: &str| {
        let song = dsl::parse(&chords(body)).expect("parse");
        match song.patterns[0].rows[0][0].clone() {
            Step::Chord(c) => c,
            other => panic!("{other:?}"),
        }
    };
    // `[E7]` is the note E7 (MIDI 100), `E7/3` the chord from E3
    let note = step("[E7] - - -");
    assert_eq!(note.notes.len(), 1);
    assert_eq!(note.notes[0].note, NoteRef::Absolute("E7".into()));
    let chord = step("E7/3 - - -");
    assert_eq!(chord.notes.len(), 4, "a dominant seventh");
    assert_eq!(chord.notes[0].note, NoteRef::Midi(52));
    // bare, it is the chord from octave 3, as it always was
    assert_eq!(step("E7 - - -").notes[0].note, NoteRef::Midi(52));
}

// ── a hall or a capture inside an instrument ─────────────────────────────────

fn with_node(node: &str) -> String {
    format!(
        "tempo 120\ninstrument x {{\n  osc saw(110) as o1\n  o1 > {node} as fx\n  fx > adsr(0.01, 0.1, 0.5, 0.1) as e\n  e > out\n}}\npattern p {{ C3 - - - }}\ntrack t {{ play p using x out > master }}\n"
    )
}

#[test]
fn hall_and_capture_inside_an_instrument_warn() {
    let w = found(&with_node("hall(0.5)"), "hall_in_instrument");
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].0.contains("about 3.4 MB each at 44.1 kHz") && w[0].0.contains("tail is cut"), "{}", w[0].0);
    assert!(w[0].1.contains("reverb_send") && w[0].1.contains("track chain"), "{}", w[0].1);
    // with an `attack` every voice's hall has that line too: 16 x 103 KB more
    let w = found(&with_node("hall(0.5, attack=120ms)"), "hall_in_instrument");
    assert!(w[0].0.contains("about 5 MB with its `attack` each at 44.1 kHz"), "{}", w[0].0);
    let w = found(&with_node("hall(0.5, attack=0ms)"), "hall_in_instrument");
    assert!(w[0].0.contains("about 3.4 MB each at 44.1 kHz"), "{}", w[0].0);
    let w = found(&with_node("capture(2)"), "capture_in_instrument");
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].0.contains("22.6 MB"), "{}", w[0].0);
    // neither is flagged where it belongs, or for the other
    assert!(found(&with_node("hall(0.5)"), "capture_in_instrument").is_empty());
    assert!(found(&with_node("chorus(0.5)"), "hall_in_instrument").is_empty());
    let bus = "tempo 120\nbus room\nroom { in > hall(0.5) > capture(2) > out }\n";
    assert!(found(bus, "hall_in_instrument").is_empty());
    assert!(found(bus, "capture_in_instrument").is_empty());
}

// ── `mix=`, `level=`, `pan=`, `velocity=` named, then a comma ────────────────

#[test]
fn a_named_keyword_argument_may_be_followed_by_a_comma() {
    // in an instrument graph
    for node in ["vowel(a, mix=0.5, bars=2)", "vowel(a, o, mix=0.5, bars=2)"] {
        let src = with_node(node);
        dsl::parse(&src).unwrap_or_else(|e| panic!("{node}: {e:?}"));
        dsl::compiler::compile(&dsl::parse(&src).unwrap()).unwrap_or_else(|e| panic!("{node}: {e:?}"));
    }
    // `level=` first on a source node
    let dust = "tempo 120\ninstrument d {\n  dust(level=30db, jitter=0.5) as s\n  s > adsr(0.01, 0.1, 0.5, 0.1) as e\n  e > out\n}\n";
    dsl::parse(dust).unwrap_or_else(|e| panic!("{e:?}"));
    // and in a track chain
    let chain = "tempo 120\nmodule bass acid { cutoff 0.3 }\npattern p { C3 - - - }\n\
                 track t { play p using acid out > vowel(a, mix=0.5, bars=2) > master }\n";
    let song = dsl::parse(chain).unwrap_or_else(|e| panic!("{e:?}"));
    dsl::compiler::compile(&song).unwrap_or_else(|e| panic!("{e:?}"));
    // the value is the one written, not the default
    let src = with_node("vowel(a, mix=0.25, bars=2)");
    let song = dsl::parse(&src).unwrap();
    let node = song.instruments[0].nodes.iter().find(|n| n.kind == "vowel").unwrap();
    assert!(
        node.params.iter().any(|p| matches!(p, dsl::ast::Param::Named(n, v) if n == "mix" && (*v - 0.25).abs() < 1e-6)),
        "{:?}",
        node.params
    );
}
