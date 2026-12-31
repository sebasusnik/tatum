//! The screen's transform keys write the `play` line in the file, and the
//! save goes the same way as one from the editor: the code always says what
//! plays, and there is only one way a change reaches the engine.
//!
//! The line is found in the text and only its `play` clause is rewritten, so
//! the rest of the file -- spacing, comments, the other options on the line
//! -- is left as it was. A track the file does not define (a step of a set
//! that plays its rig's track) gets a one-line redefinition at the end, which
//! only says what it changes.

use tatum_core::dsl::ast::Transform;
use tatum_core::dsl::compiler::transform::with_words;
use tatum_core::dsl::transform_words::WORDS;

/// What a key does to the selected track's `play` line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    /// On if it is off, off if it is on.
    Toggle(Toggle),
    /// `shift` one step more or less; at 0 it goes away.
    Shift(i32),
    /// `up` one degree more or less; at 0 it goes away.
    Up(i32),
    /// `degrade`: off, 25%, 50%, off.
    Degrade,
    /// Every transform off; what the line plays stays.
    Clear,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Toggle {
    Rev,
    Fast,
    Slow,
    EveryRev,
}

impl Toggle {
    fn transform(self) -> Transform {
        match self {
            Toggle::Rev => Transform::Rev,
            Toggle::Fast => Transform::Fast(2),
            Toggle::Slow => Transform::Slow(2),
            Toggle::EveryRev => Transform::Every(4, Box::new(Transform::Rev)),
        }
    }
}

/// What a track's `play` clause says: the patterns, in the file's words, and
/// the transforms.
#[derive(Debug, Clone, PartialEq)]
pub struct Clause {
    /// `riff, turn`, or `{...}` where the track writes its notes in place:
    /// they are in the file and not here, so only the file's own text can be
    /// written back (`rewrite`).
    pub play: String,
    pub transforms: Vec<Transform>,
}

impl Clause {
    /// Read a clause the way the language does, by parsing it.
    pub fn parse(text: &str) -> Option<Clause> {
        let song = tatum_core::dsl::parse(&format!("track t {{ play {} }}", text)).ok()?;
        let t = song.tracks.first()?;
        Some(Clause { play: t.play_words(), transforms: t.transforms.clone() })
    }

    pub fn text(&self) -> String {
        with_words(self.play.clone(), &self.transforms)
    }

    pub fn apply(&mut self, op: Op) {
        let t = &mut self.transforms;
        match op {
            Op::Toggle(which) => {
                let want = which.transform();
                match t.iter().position(|x| *x == want) {
                    Some(i) => {
                        t.remove(i);
                    }
                    None => t.push(want),
                }
            }
            Op::Shift(d) => bump(
                t,
                d,
                |x| matches!(x, Transform::Shift(_)),
                |x| match x {
                    Transform::Shift(n) => Some(*n),
                    _ => None,
                },
                Transform::Shift,
            ),
            Op::Up(d) => bump(
                t,
                d,
                |x| matches!(x, Transform::Up { semitones: false, .. }),
                |x| match x {
                    Transform::Up { amount, semitones: false } => Some(*amount),
                    _ => None,
                },
                |n| Transform::Up { amount: n, semitones: false },
            ),
            Op::Degrade => {
                let at = t.iter().position(|x| matches!(x, Transform::Degrade(_)));
                match at.map(|i| (i, t[i].clone())) {
                    None => t.push(Transform::Degrade(0.25)),
                    Some((i, Transform::Degrade(p))) if p < 0.4 => t[i] = Transform::Degrade(0.5),
                    Some((i, _)) => {
                        t.remove(i);
                    }
                }
            }
            Op::Clear => t.clear(),
        }
    }
}

/// Move a numbered transform by `d`, adding it at `d` or removing it at 0.
fn bump(
    t: &mut Vec<Transform>,
    d: i32,
    is: impl Fn(&Transform) -> bool,
    value: impl Fn(&Transform) -> Option<i32>,
    make: impl Fn(i32) -> Transform,
) {
    match t.iter().position(is) {
        Some(i) => {
            let n = value(&t[i]).unwrap_or(0) + d;
            if n == 0 {
                t.remove(i);
            } else {
                t[i] = make(n);
            }
        }
        None => t.push(make(d)),
    }
}

/// Words that end a `play` clause: the track's other options.
const OPTIONS: [&str; 11] =
    ["using", "level", "pan", "gate", "velocity", "delay_send", "reverb_send", "sidechain", "arp", "choke", "out"];

/// `text` with `track`'s `play` clause set to `clause`. `current` is what the
/// track plays now, for a file that does not define the track itself.
///
/// Notes written in the clause are never rewritten: where the file's line has
/// some, its patterns stay as they are, to the character, and only the
/// transforms after them change.
pub fn rewrite(text: &str, track: &str, clause: &Clause) -> Result<String, String> {
    // Where a scene says what its track plays, the top-level line would
    // change nothing that is heard.
    if in_a_scene(text, track) {
        return Err(format!("'{}' plays from its scenes in this file: write the transform on the scene's line", track));
    }
    let elsewhere = || {
        if clause.play.contains('{') {
            return Err(format!(
                "'{}' plays notes written inside it, on another line: write the transform there",
                track
            ));
        }
        Ok(())
    };
    let block = blocks(text, "track", Some(track)).pop();
    // `bass roll rev`, if it is the last to say what the track plays.
    if let Some(span) = short_plays(text, track).pop().filter(|s| block.is_none_or(|(start, _)| start < s.start)) {
        let written = &text[span.start..span.patterns];
        let play = if written.contains('{') {
            with_words(written.to_string(), &clause.transforms)
        } else {
            elsewhere()?;
            clause.text()
        };
        return Ok(format!("{}{}{}", &text[..span.start], play, &text[span.end..]));
    }
    if let Some((start, end)) = block {
        let block = &text[start..end];
        let new_block = match play_span(block) {
            Some(span) => {
                let written = &block[span.start..span.patterns];
                let play = if written.contains('{') {
                    with_words(written.to_string(), &clause.transforms)
                } else {
                    elsewhere()?;
                    clause.text()
                };
                format!("{}{}{}", &block[..span.start], play, &block[span.end..])
            }
            None => {
                elsewhere()?;
                let open = block.find('{').ok_or("the track block has no `{`")?;
                format!("{} play {}{}", &block[..=open], clause.text(), &block[open + 1..])
            }
        };
        return Ok(format!("{}{}{}", &text[..start], new_block, &text[end..]));
    }
    elsewhere()?;
    let mut out = text.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out += &format!("track {} {{ play {} }}\n", track, clause.text());
    Ok(out)
}

/// The end of the comment that starts at `i`: its newline, or the end.
fn past_comment(bytes: &[u8], i: usize) -> usize {
    bytes[i..].iter().position(|b| *b == b'\n').map_or(bytes.len(), |n| i + n)
}

/// The end of the word at `i`, as the language reads one: a name can hold a
/// `#` (`F#2`), which is no comment there, and a number cannot.
fn past_word(bytes: &[u8], i: usize) -> usize {
    let number = bytes[i].is_ascii_digit();
    bytes[i..].iter().position(|b| !(is_word(*b) || *b == b'#' && !number)).map_or(bytes.len(), |n| i + n)
}

/// Just past the brace that closes the one at `open`.
fn past_brace(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'#' => {
                i = past_comment(bytes, i);
                continue;
            }
            b if is_word(b) => {
                i = past_word(bytes, i);
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Byte ranges of the `KEYWORD NAME ... { ... }` blocks of `text`, outside any
/// other block, in order. Every name, if it is `None`.
fn blocks(text: &str, keyword: &str, name: Option<&str>) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'#' => i = past_comment(bytes, i),
            b'{' => i = past_brace(bytes, i).unwrap_or(bytes.len()),
            b if is_word(b) => {
                let start = i;
                i = past_word(bytes, i);
                if &bytes[start..i] != keyword.as_bytes() {
                    continue;
                }
                let head_end = bytes[i..].iter().position(|b| matches!(b, b'{' | b'#')).map_or(bytes.len(), |n| i + n);
                let said = text[i..head_end].split_whitespace().next();
                if bytes.get(head_end) == Some(&b'{') && (name.is_none() || said == name) {
                    let Some(end) = past_brace(bytes, head_end) else { break };
                    found.push((start, end));
                    i = end;
                }
            }
            _ => i += 1,
        }
    }
    found
}

/// The words after `play`: from `start`, the patterns up to `patterns`, and
/// the transforms up to `end`.
#[derive(Debug)]
struct Span {
    start: usize,
    patterns: usize,
    end: usize,
}

/// The `play` clause of a track's block: up to its next option, the end of
/// the line, a comment or the block's `}`. The braces of notes written in the
/// clause are inside it, whatever they hold.
fn play_span(block: &str) -> Option<Span> {
    let bytes = block.as_bytes();
    let blank = |b: u8| b == b' ' || b == b'\t';
    let skip = |mut i: usize, over: &dyn Fn(u8) -> bool| {
        while i < bytes.len() && over(bytes[i]) {
            i += 1;
        }
        i
    };
    let mut i = block.find('{')? + 1;
    // To the `play`, past comments and the braces of whatever is before it.
    loop {
        match *bytes.get(i)? {
            b'#' => i = past_comment(bytes, i),
            b'{' => i = past_brace(bytes, i)?,
            b if is_word(b) => {
                let start = i;
                i = past_word(bytes, i);
                if &block[start..i] == "play" {
                    break;
                }
            }
            _ => i += 1,
        }
    }
    // The pattern may be on the next line, here and after a comma.
    i = skip(i, &|b| b.is_ascii_whitespace());
    let start = i;
    let (mut end, mut patterns) = (start, None);
    // A pattern is due: whatever the word is, it is a name.
    let mut due = true;
    while i < bytes.len() && !matches!(bytes[i], b'\n' | b'}' | b'#') {
        let at = i;
        match bytes[i] {
            b'{' => i = past_brace(bytes, i)?,
            b',' => i += 1,
            _ => i = skip(i, &|b| !b.is_ascii_whitespace() && !matches!(b, b'{' | b'}' | b',')),
        }
        let word = &block[at..i];
        if !due && OPTIONS.contains(&word) {
            break;
        }
        if !due && patterns.is_none() && (WORDS.contains(&word) || word == "palindrome") {
            patterns = Some(end);
        }
        due = word == ",";
        end = i;
        i = if due { skip(i, &|b| b.is_ascii_whitespace()) } else { skip(i, &blank) };
    }
    Some(Span { start, patterns: patterns.unwrap_or(end), end })
}

/// What `track`'s own lines play, `bass roll rev`, outside any block: where
/// each says so in `text`, in order. `bass level 0.5` says nothing of it.
fn short_plays(text: &str, track: &str) -> Vec<Span> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let (mut i, mut first) = (0, true);
    while i < bytes.len() {
        match bytes[i] {
            b'#' => i = past_comment(bytes, i),
            b'{' => i = past_brace(bytes, i).unwrap_or(bytes.len()),
            b if is_word(b) => {
                let start = i;
                i = past_word(bytes, i);
                if !std::mem::take(&mut first) || &text[start..i] != track {
                    continue;
                }
                let rest = text[i..].trim_start_matches([' ', '\t']);
                let word = rest.trim_start_matches(|c: char| c == '{' || c.is_whitespace());
                let word = &word[..past_word_or_none(word)];
                let says = rest.starts_with('{') && word != "in"
                    || rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && !OPTIONS.contains(&word);
                if !says {
                    continue;
                }
                // Read as the block it stands for.
                const OPEN: &str = "{ play ";
                if let Some(s) = play_span(&format!("{}{}", OPEN, rest)) {
                    let at = |p: usize| text.len() - rest.len() + p - OPEN.len();
                    i = at(s.end);
                    found.push(Span { start: at(s.start), patterns: at(s.patterns), end: at(s.end) });
                }
            }
            b => {
                first = b == b'\n' || first && b.is_ascii_whitespace();
                i += 1;
            }
        }
    }
    found
}

fn past_word_or_none(text: &str) -> usize {
    if text.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
        past_word(text.as_bytes(), 0)
    } else {
        0
    }
}

/// Whether a `scene` block in the text says what the track plays. One that
/// only names the track plays the top-level line.
fn in_a_scene(text: &str, track: &str) -> bool {
    blocks(text, "scene", None).into_iter().any(|(start, end)| {
        let scene = &text[start..end];
        let inside = scene.find('{').map_or("", |open| &scene[open + 1..scene.len() - 1]);
        !short_plays(inside, track).is_empty()
            || blocks(inside, "track", Some(track)).into_iter().any(|(a, b)| play_span(&inside[a..b]).is_some())
    })
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `bass roll` is a track too, wherever it stands.
    #[test]
    fn a_track_in_one_line_is_rewritten_where_it_is() {
        let rev = |text: &str, play: &str| rewrite(text, "bass", &clause(&format!("{play} rev")));
        let head = "module bass bass { }\n# bass roll\nchords 1 4\n";
        for (line, play, after) in [
            ("bass roll", "roll", "bass roll rev"),
            ("  bass roll, a slow 2 level 0.5 # low", "roll, a", "  bass roll, a rev level 0.5 # low"),
            ("bass roll on 1'9 b2'7", "roll on 1'9 b2'7", "bass roll on 1'9 b2'7 rev"),
        ] {
            let out = rev(&format!("{head}{line}\npad hold\n"), play).unwrap();
            assert_eq!(out, format!("{head}{after}\npad hold\n"));
        }
        let out = rev("bass { 1 - # one\n 3 } level 0.4\n", "{ 1 }").unwrap();
        assert_eq!(out, "bass { 1 - # one\n 3 } rev level 0.4\n");
        // The last to say it is the one heard.
        let out = rev("bass roll\ntrack bass { play a }\n", "a").unwrap();
        assert_eq!(out, "bass roll\ntrack bass { play a rev }\n");
        let out = rev("track bass { play a }\nbass roll\nbass level 0.2\n", "roll").unwrap();
        assert_eq!(out, "track bass { play a }\nbass roll rev\nbass level 0.2\n");
        assert!(rev("bass roll\nscene s { bass a }\n", "roll").is_err(), "the scene's line is the one heard");
        assert!(rev("bass roll\nscene s { bass }\n", "roll").is_ok());
    }

    fn clause(s: &str) -> Clause {
        Clause::parse(s).unwrap()
    }

    #[test]
    fn keys_toggle_and_bump_transforms() {
        let mut c = clause("acid");
        c.apply(Op::Toggle(Toggle::Rev));
        c.apply(Op::Toggle(Toggle::EveryRev));
        c.apply(Op::Shift(1));
        c.apply(Op::Shift(1));
        c.apply(Op::Up(-1));
        assert_eq!(c.text(), "acid rev every 4 rev shift 2 up -1");
        c.apply(Op::Toggle(Toggle::Rev));
        c.apply(Op::Up(1));
        c.apply(Op::Degrade);
        assert_eq!(c.text(), "acid every 4 rev shift 2 degrade 25%");
        c.apply(Op::Degrade);
        c.apply(Op::Degrade);
        c.apply(Op::Clear);
        assert_eq!(c.text(), "acid");
    }

    #[test]
    fn only_the_play_clause_of_the_line_changes() {
        let text =
            "use \"_rig.synth\"\n# the acid\ntrack acid   { play acid_riff16 level 0.6 }\ntrack hats { play h }\n";
        let out = rewrite(text, "acid", &clause("acid_riff16 every 4 rev")).unwrap();
        assert_eq!(
            out,
            "use \"_rig.synth\"\n# the acid\ntrack acid   { play acid_riff16 every 4 rev level 0.6 }\ntrack hats { play h }\n"
        );
        let back = rewrite(&out, "acid", &clause("acid_riff16")).unwrap();
        assert_eq!(back, text);
    }

    #[test]
    fn a_choke_after_the_play_clause_stays_where_it_is() {
        let text = "track hat { play h choke open }\n";
        assert_eq!(rewrite(text, "hat", &clause("h rev")).unwrap(), "track hat { play h rev choke open }\n");
    }

    #[test]
    fn a_play_at_the_end_of_a_block_keeps_its_brace() {
        let text = "track t { level 0.5 play p}\n";
        assert_eq!(rewrite(text, "t", &clause("p rev")).unwrap(), "track t { level 0.5 play p rev}\n");
    }

    #[test]
    fn a_track_the_file_does_not_define_gets_a_line_of_its_own() {
        let text = "use \"_rig.synth\"\ntempo 132\n";
        let out = rewrite(text, "roll", &clause("roll_move fast 2")).unwrap();
        assert_eq!(out, "use \"_rig.synth\"\ntempo 132\ntrack roll { play roll_move fast 2 }\n");
    }

    #[test]
    fn a_block_without_play_gets_one() {
        let text = "track t {\n    level 0.5\n}\n";
        let out = rewrite(text, "t", &clause("p shift 1")).unwrap();
        assert!(out.starts_with("track t { play p shift 1\n"), "{}", out);
        assert!(tatum_core::dsl::parse(&format!(
            "pattern p {{ A2 }}\nmodule bass b {{}}\n{}",
            out.replace("level", "using b level")
        ))
        .is_ok());
    }

    const LEAD: &str =
        "module bass low { }\npattern x { A2 }\npattern q { A2 }\npattern riff { A2 }\npattern turn { A2 }\n\
                        track lead { using low }\ntrack u { using low play q }\n";

    /// A key pressed on a track that writes its notes in place changes what is
    /// done to them, and never the notes: every op, on lines written every way.
    #[test]
    fn a_key_never_touches_notes_written_in_the_line() {
        let notes_on = "{ _:0.9 - _ [E3 C3] }";
        let notes = "{\n        A2:0.9 - {C3 -}*2   # rev } level\n        E3*2 .. - -\n    }";
        let ops = [
            Op::Toggle(Toggle::Rev),
            Op::Toggle(Toggle::Fast),
            Op::Toggle(Toggle::EveryRev),
            Op::Shift(2),
            Op::Up(-1),
            Op::Degrade,
            Op::Clear,
        ];
        for line in [
            format!("# track lead {{ play x }}\ntrack lead {{ using low play {notes} level 0.5 }}\n"),
            format!(
                "track lead {{\n    # play this\n    play {notes} shift 1\n    level 0.5\n}}\ntrack u {{ play q }}\n"
            ),
            format!("track lead {{ play {notes_on} on A2 F#2 Bm9/1 1.2 5 4'9/2 rev level 0.3 using low }}\n"),
            format!("track lead {{ play riff, {notes},\n  turn slow 2 }}\n"),
        ] {
            // What the screen hands back is what the engine says it plays.
            let song = tatum_core::dsl::parse(&format!("{LEAD}{line}")).unwrap();
            let playing = tatum_core::dsl::compiler::compile(&song).unwrap().tracks.remove(0).play_text;
            let mut clause = clause(&playing);
            clause.apply(Op::Clear);
            let mut text = line.clone();
            for op in ops {
                clause.apply(op);
                text = rewrite(&text, "lead", &clause).unwrap();
                assert!(
                    text.contains(notes) || text.contains(&format!("{notes_on} on A2 F#2 Bm9/1 1.2 5 4'9/2")),
                    "{text}"
                );
                let song = tatum_core::dsl::parse(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
                assert_eq!(song.tracks[0].transforms, clause.transforms, "{text}");
                assert_eq!(song.tracks[0].level, tatum_core::dsl::parse(&line).unwrap().tracks[0].level);
            }
            let plain = line.replace(" shift 1", "").replace(" slow 2", "").replace(" rev level 0.3", " level 0.3");
            assert_eq!(text, plain, "cleared, the line is as it was");
        }
    }

    /// The screen plays what was last loaded; the file may have moved on, or
    /// the notes may be in the rig.
    #[test]
    fn notes_that_are_not_in_the_line_are_not_made_up() {
        for text in ["use \"_rig.synth\"\n", "track lead { level 0.4 }\n", "track lead { play riff }\n"] {
            let err = rewrite(text, "lead", &clause("{...} rev")).unwrap_err();
            assert!(err.contains("notes written inside it"), "{err}");
        }
        // Written since: the line's notes win over the name it had.
        let out = rewrite("track lead { play { A2 - } }\n", "lead", &clause("riff rev")).unwrap();
        assert_eq!(out, "track lead { play { A2 - } rev }\n");
    }

    #[test]
    fn a_list_that_goes_on_the_next_line_is_replaced_whole() {
        let out = rewrite("track t { play a,\n    b rev level 1 }\n", "t", &clause("a, b fast 2")).unwrap();
        assert_eq!(out, "track t { play a, b fast 2 level 1 }\n");
    }

    /// A scene that only names the track plays the top-level line, so the key
    /// is heard there.
    #[test]
    fn a_track_a_scene_inherits_is_rewritten() {
        let text = "track t { play p }\nscene s { track t { level 0.2 } }\nscene u extends s { track v { play p } }\n";
        let out = rewrite(text, "t", &clause("p rev")).unwrap();
        assert!(out.starts_with("track t { play p rev }\n"), "{out}");
    }

    #[test]
    fn a_track_its_scenes_play_is_not_rewritten() {
        let text = "track t { play p }\nscene s { track t { play p } }\n";
        let err = rewrite(text, "t", &clause("p rev")).unwrap_err();
        assert!(err.contains("scene"), "{}", err);
        // Another track of the same file, outside every scene, still can be.
        let text = "track t { play p }\ntrack u { play q }\nscene s { track t { play p } }\n";
        assert!(rewrite(text, "u", &clause("q rev")).is_ok());
    }
}

#[cfg(test)]
mod demo {
    use super::*;

    /// The demo defines each track twice: the rig, and the live line under
    /// it. The keys change the live line.
    #[test]
    fn the_live_line_is_the_one_that_changes() {
        let text =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/transform_demo.synth")).unwrap();
        let mut c = Clause::parse("rest").unwrap();
        c.apply(Op::Toggle(Toggle::EveryRev));
        let out = rewrite(&text, "acid", &c).unwrap();
        assert!(out.contains("track acid  { play rest every 4 rev }"), "the live line: {}", &out[out.len() - 400..]);
        assert!(out.contains("track acid  { play rest using acid level 0.5"), "the rig's line is untouched");
        assert!(tatum_core::dsl::parse(&out).is_ok());
    }
}
