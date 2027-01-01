//! What tatum says of a line with a slip in it: that there is one, on which
//! line, and what was most likely meant. Each of these used to say less: no
//! line, a token's name from inside the parser, three errors for one slip, or
//! nothing at all while the song played something else.

use tatum_core::dsl;

/// Every error of a source, parsed and compiled, as `(line, message)`.
fn errors(source: &str) -> Vec<(usize, String)> {
    match dsl::parse(source) {
        Err(errs) => errs.into_iter().map(|e| (e.line, e.message)).collect(),
        Ok(song) => match dsl::compiler::compile(&song) {
            Err(errs) => errs.into_iter().map(|e| (e.line, e.message)).collect(),
            Ok(_) => Vec::new(),
        },
    }
}

/// `text` after `use techno` has one error, on `line`, with `says` in it.
#[track_caller]
fn one(text: &str, line: usize, says: &str) {
    let errs = errors(&format!("use techno\n{text}\n"));
    assert_eq!(errs.len(), 1, "{text}: {errs:#?}");
    assert_eq!(errs[0].0, line, "{text}: {errs:#?}");
    assert!(errs[0].1.contains(says), "{text}: {}", errs[0].1);
}

#[track_caller]
fn fine(text: &str) {
    let errs = errors(&format!("use techno\n{text}\n"));
    assert!(errs.is_empty(), "{text}: {errs:#?}");
}

#[test]
fn a_name_nobody_has_says_where_and_which_one_is_near() {
    one("kick for", 2, "track 'kick': unknown pattern 'for'. Did you mean 'four'?");
    one("kick four, offbet", 2, "Did you mean 'offbeat'?");
    one("track kick {\n  level 0.5\n  play for\n}", 4, "Did you mean 'four'?");
    one("track zap { play four using kik }", 2, "unknown instrument 'kik'. Did you mean 'kick'?");
    one("kick four out > lw", 2, "no effect or bus called 'lw'. Did you mean 'low'?");
    one("kick four out > lowpas(800)", 2, "Did you mean 'lowpass'?");
    one("bass rolling sidechain 0.4 from=kik", 2, "Did you mean 'kick'?");
    one("sidechain 0.4 from=kik", 2, "Did you mean 'kick'?");
    one("scale A minr", 2, "Did you mean 'minor'?");
    one("scale H minor", 2, "'H' is not a root");
    one("master { in > lowpas(800) > out }", 2, "Did you mean 'lowpass'?");
    one("nowhere { in > lowpass(800) > out }", 2, "has no `bus nowhere`");
    // Nothing near is nothing suggested.
    let far = errors("use techno\nkick zzzzzz\n");
    assert!(!far[0].1.contains("Did you mean"), "{}", far[0].1);
}

#[test]
fn a_kit_nobody_has_is_the_one_error() {
    one("use tecno\ntecno_kick four", 2, "Did you mean 'techno'?");
    let errs = errors("use tecno\nkick four\nbass rolling\n");
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].0, 1);
}

#[test]
fn a_lane_on_nothing_is_told_before_its_units() {
    one("auto stb lp 200hz > 4khz over 4", 2, "no module or track named 'stb'. Did you mean 'stab'?");
    one("auto stab lpp 200hz > 4khz over 4", 2, "auto stab <node> <argument>");
    one(
        "module keys pad { }\ntrack wide { play { 1 - } using pad }\nauto wide cutoff 200hz > 4khz over 4",
        4,
        "`auto pad cutoff`",
    );
}

#[test]
fn a_word_out_of_place_says_where_it_goes() {
    one("kick four levl 0.5", 2, "there is no option 'levl'. Did you mean 'level'?");
    one("track kick { levl 0.5 }", 2, "Did you mean 'level'?");
    one("kick four rv", 2, "Did you mean 'rev'?");
    one("kick four level 0.5 rev", 2, "goes right after its name");
    one("kick four fast", 2, "like `fast 2`");
    one("kick four shift level 0.5", 2, "like `shift 2`");
    one("bass", 2, "needs something to play");
    one("kick X - - -", 2, "go in braces: `kick { ... }`");
    one("lead riff level 0.5 pan\nkick four", 2, "expected number, got end of line");
    one("track zap { play four using\n}", 2, "expected identifier, got end of line");
    one("lead { C4 - E4 -\n\n", 2, "this `{` is never closed");
    one("scale C\nkick four", 2, "like `scale A minor`");
    one("swing 60%", 2, "has a unit");
    one("tempo fast", 2, "expected number, got 'fast'");
    one("chords 1,9", 2, "no commas");
    one("scene a { kick four }\narrange a x4", 3, "arrange { intro x4 drop x8 }");
    one("scene a { kick four }\nscene b { kick for }\narrange { a x4 b }", 3, "Did you mean 'four'?");
    one("scene intro { kick four }\narrange {\n  intor x4\n}", 4, "Did you mean 'intro'?");
    one("scene a { kick X - - - }\narrange { a x4 }", 2, "go in braces");
    one("scene a { level 0.5 }\narrange { a x4 }", 2, "scene 'a': unexpected 'level'");
    one("master { in > lowpass 800 > out }", 2, "goes in its parentheses");
}

/// A song with no `use` yet is told of it where that is what is missing.
#[test]
fn a_name_from_a_kit_says_which_kit() {
    let errs = errors("kick four\nzap { 1 - }\n");
    assert!(errs[0].1.contains("put `use techno` first"), "{errs:#?}");
    assert!(errs[1].1.contains("starts with `track zap { ... }`"), "{errs:#?}");
}

/// A track of the song that does not compile is not, on top of that, a track
/// its scenes play and the song does not have.
#[test]
fn a_scene_does_not_repeat_the_error_of_its_track() {
    one("kick for\nscene a { kick level 0.5 }\narrange { a x4 }", 2, "Did you mean 'four'?");
}

#[test]
fn notes_with_a_slip_do_not_play_without_it() {
    one("lead { [Am9 E4] - }", 2, "`Am9` is a chord by itself");
    one("lead { <Am9 C5> - }", 2, "`Am9` is a chord by itself");
    one("lead { <A3 - C4> - }", 2, "unexpected '-' inside `< >`");
    one("lead { <A3*2 C4> - }", 2, "unexpected '*' inside `< >`");
    one("lead { [A3 C4 }", 2, "'[' is never closed");
    one("lead { <A3 C4 }", 2, "'<' is never closed");
    one("lead { C4* - }", 2, "how many times");
    one("lead { H4 - }", 2, "track 'lead': unexpected 'H4' (the notes go from A to G)");
    one("lead { 1.2.4 - }", 2, "'1.2.4' is not a number");
    one("kick { kik: X - - - }", 2, "track 'kick': unknown drum lane 'kik'");
    one("kick { kick: Am9 - - - }", 2, "a drum lane plays its drum");
    one("kick { kick: [A3 C4] - - - }", 2, "a drum lane plays its drum");
    one("kick { kick: <X 3> - - - }", 2, "in a drum group");
}

#[test]
fn a_character_that_means_nothing_is_an_error() {
    one("lead { C4 ; E4 - }", 2, "';' means nothing");
    one("lead { C4 @ E4 $ - }", 2, "'@' means nothing");
    one("kick four rev;", 2, "';' means nothing");
    // What a phone or an editor types by itself.
    one("lead { C4 \u{2013} E4 }", 2, "write `-`");
    one("lead { 1\u{b4}9 - }", 2, "write `'`");
    one("lead riff on 1\u{b4}m9 4'9", 2, "write `'`");
    // A dot is a rest in other places.
    one("lead { C4...E4... }", 2, "a rest is `-`");
    one("lead { C4.E4. }", 2, "a rest is `-`");
}

/// What was gone past in silence and loses nothing still is.
#[test]
fn what_loses_nothing_is_still_let_by() {
    fine("lead { [A3, C4] - }");
    fine("lead { C4 - | E4 - }");
    fine("lead { C4\u{a0}- }");
    fine("lead { [A3\n C4] - }");
    // What an iPhone types for `1'9`.
    fine("chords 1\u{2019}9 4\u{2019}9");
    fine("use \"techno\"\nkick four");
    fine("auto stab.filt.cutoff 200hz > 4khz over 4");
    fine("lead { c4 - Am9:.5 }");
}
