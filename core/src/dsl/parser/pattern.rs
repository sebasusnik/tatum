//! Patterns: notes, degrees, chords and chord symbols, subdivisions,
//! ratchets, ties and rests, drum lanes, and the parameter locks a step can
//! carry.

use alloc::string::String;
use alloc::vec::Vec;
use alloc::format;

use crate::dsl::ast::*;
use crate::math;
use crate::dsl::error::ParseError;
use crate::dsl::lexer::{Span, Token};

use super::{Parser, describe_token, did_you_mean};

/// The lanes of a drum pattern, as an error lists them.
const DRUM_LANES: [&str; 9] = ["kick", "snare", "clap", "hat", "openhat", "tom", "tom2", "tom3", "crash"];

/// The most steps a row can have once its groups are written out: 256 bars.
const MAX_ROW_STEPS: usize = 4096;

/// Where a chord or a degree that does not say its octave is.
const OCTAVE: u8 = 3;

impl Parser {
    // ── Pattern ──

    pub(super) fn parse_pattern_or_scene(&mut self, song: &mut Song) {
        // "pattern" can be either a note pattern or a scene definition.
        let name = match self.expect_ident() {
            Some(n) => n,
            None => return,
        };
        if !self.expect(&Token::LBrace) {
            return;
        }

        // A scene's body starts with what only a scene has. Looking for a
        // `track` anywhere took a pattern whose brace never closed, and the
        // tracks under it, for a scene, and dropped its notes without a word.
        let mut first =
            self.tokens[self.pos.min(self.tokens.len())..].iter().map(|s| &s.token).filter(|t| **t != Token::Newline);
        let is_scene = match first.next() {
            Some(Token::Ident(_)) => matches!(first.next(), Some(Token::Eq)),
            word => matches!(word, Some(Token::Track | Token::Extends | Token::Tempo | Token::Auto)),
        };

        if is_scene {
            self.parse_scene_body(name, None, &mut song.scenes);
        } else {
            self.parse_pattern_body(name, &mut song.patterns);
        }
    }

    /// The steps up to the closing brace, into `patterns` under `name`.
    pub(super) fn parse_pattern_body(&mut self, name: String, patterns: &mut Vec<PatternDef>) {
        let mut rows: Vec<Vec<Step>> = Vec::new();
        let mut lane_labels: Vec<String> = Vec::new();
        let mut current_row: Vec<Step> = Vec::new();
        let mut first_row = true;
        let mut labeled_mode = false;
        let mut pending_slide = false;
        // The `{` groups open here, innermost last: where in the row each
        // starts, and where in the text its brace is.
        let mut groups: Vec<(usize, (usize, usize))> = Vec::new();
        // The pattern's own brace is the token before.
        let opened = self.tokens.get(self.pos.saturating_sub(1)).map_or((0, 0), |s| (s.line, s.col));
        let mut closed = true;

        let mut dotted = false;

        // Skip leading newlines only
        self.skip_newlines();

        loop {
            // `{ a b }*4`: the steps since its brace, four times over.
            if let (Some(&(from, at)), Token::RBrace) = (groups.last(), self.peek()) {
                self.advance();
                groups.pop();
                self.repeat_group(&mut current_row, from, at);
                continue;
            }
            // A block's word here means a brace was never closed; one error
            // at the brace, not one per word of the rest of the file.
            if self.starts_a_block() {
                let ((line, col), like) = match groups.last() {
                    Some(&(_, at)) => (at, "a group is `{ a b }*2`"),
                    None => (opened, "a pattern is `{ a b }`"),
                };
                self.errors.push(ParseError {
                    line,
                    col,
                    message: format!("{}: this `{{` is never closed; {}", PatternDef::said(&name), like),
                });
                rows.push(current_row);
                closed = false;
                break;
            }
            if self.at_block_end() {
                if !current_row.is_empty() {
                    rows.push(current_row);
                }
                break;
            }

            // At the start of a new row, check for labeled drum lane: ident ":"
            if current_row.is_empty() && groups.is_empty() {
                if let Token::Ident(ref label) = self.peek().clone() {
                    let saved_pos = self.pos;
                    let label = label.clone();
                    self.advance();
                    // `Fm9:0.6` at row start is a chord with velocity, not a drum
                    // lane, and so is `_:0.6` a note.
                    let is_chord = label == "_" || crate::dsl::chords::parse(&label).is_some();
                    if matches!(self.peek(), Token::Colon) && !is_chord {
                        if crate::dsl::compiler::drum_name_to_midi(&label) == 0 {
                            let at = &self.tokens[saved_pos];
                            self.errors.push(ParseError {
                                line: at.line,
                                col: at.col,
                                message: format!(
                                    "{}: unknown drum lane '{}' ({}){}",
                                    PatternDef::said(&name),
                                    label,
                                    DRUM_LANES.join(", "),
                                    did_you_mean(&label, &DRUM_LANES)
                                ),
                            });
                        }
                        self.advance(); // consume ':'
                        if first_row {
                            labeled_mode = true;
                        }
                        if labeled_mode {
                            lane_labels.push(label);
                        } else {
                            // Mixed mode: first row wasn't labeled but this one is — error
                            let s = self.span();
                            self.errors.push(ParseError {
                                line: s.line,
                                col: s.col,
                                message: format!("{}: mixed labeled/unlabeled rows", PatternDef::said(&name)),
                            });
                        }
                        first_row = false;
                        // Continue parsing the rest of this row normally
                        continue;
                    } else {
                        // Not a label — restore position
                        self.pos = saved_pos;
                    }
                }
                if first_row {
                    // First row is not labeled
                    first_row = false;
                }
            }

            // A dot joins names, and in here it joins nothing: `X.X.`, where
            // the rests were meant, played the hits alone.
            if self.after_a_dot() && !core::mem::replace(&mut dotted, true) {
                let (line, col) = (self.span().line, self.span().col - 1);
                self.errors.push(ParseError { line, col, message: super::stray_message(".") });
            }

            // A lane is one drum: a chord in it compiled, and played nothing.
            if labeled_mode {
                let symbol =
                    matches!(self.peek(), Token::Ident(w) if w != "_" && crate::dsl::chords::parse(w).is_some());
                if symbol || self.sized_next() || matches!(self.peek(), Token::LBracket) {
                    let (line, col) = (self.span().line, self.span().col);
                    let message = format!(
                        "{}: a drum lane plays its drum; a chord goes in a pattern of notes",
                        PatternDef::said(&name)
                    );
                    self.errors.push(ParseError { line, col, message });
                }
            }

            match self.peek().clone() {
                Token::LBrace => {
                    let (line, col) = (self.span().line, self.span().col);
                    if core::mem::take(&mut pending_slide) {
                        self.errors.push(ParseError {
                            line,
                            col,
                            message: format!(
                                "{}: `~` slides into one note; write it on the group's first, `{{ ~A2 ... }}`",
                                PatternDef::said(&name)
                            ),
                        });
                    }
                    groups.push((current_row.len(), (line, col)));
                    self.advance();
                }
                // Slide marker: `~1.5` glides into the note instead of retriggering
                Token::Tilde => {
                    self.advance();
                    pending_slide = true;
                }
                // Chord: [A3 C4 E4]:0.35(plock)
                Token::LBracket => {
                    self.advance(); // consume [
                    let mut notes = Vec::new();
                    loop {
                        match self.peek().clone() {
                            Token::RBracket => {
                                self.advance();
                                break;
                            }
                            Token::RBrace | Token::Eof => {
                                self.never_closed("[", "]");
                                break;
                            }
                            Token::Newline | Token::Comma => {
                                self.advance();
                            }
                            Token::Number(_) | Token::Note(_) if self.sized_next() => {
                                let note = self.sized_note();
                                let velocity = self.step_velocity();
                                notes.push(NoteStep { note, velocity, plock: PLock::default(), slide: false });
                            }
                            Token::Note(ref n) => {
                                let n = n.clone();
                                self.check_note_range(&n);
                                self.advance();
                                let vel = if matches!(self.peek(), Token::Colon) {
                                    self.advance();
                                    self.expect_number()
                                } else {
                                    None
                                };
                                notes.push(NoteStep {
                                    note: NoteRef::Absolute(n),
                                    velocity: vel,
                                    plock: PLock::default(),
                                    slide: false,
                                });
                            }
                            Token::Number(v) => {
                                let note = self.degree(v);
                                let velocity = self.step_velocity();
                                notes.push(NoteStep { note, velocity, plock: PLock::default(), slide: false });
                            }
                            Token::Ident(ref word) if word == "_" => {
                                let note = self.hole();
                                let velocity = self.step_velocity();
                                notes.push(NoteStep { note, velocity, plock: PLock::default(), slide: false });
                            }
                            other => self.not_in_a_group(&other, "[ ]"),
                        }
                    }
                    // Optional shared velocity after ]: [A3 C4 E4]:0.35
                    let velocity = if matches!(self.peek(), Token::Colon) {
                        self.advance();
                        self.expect_number()
                    } else {
                        None
                    };
                    let chance = self.step_chance();
                    // Optional plock after chord
                    let mut plock =
                        if matches!(self.peek(), Token::LParen) { self.parse_plock_params() } else { PLock::default() };
                    plock.probability = chance;
                    current_row.push(Step::Chord(ChordStep { notes, velocity, plock, bare_symbol: None }));
                }
                // `<B4 C#5 D5>` -- notes in sequence inside one step. The
                // closing `>` lexes as Arrow; a routing chain never appears in
                // a pattern body, so there is nothing to disambiguate.
                // `<x o - X>` on a drum lane: hits across one step, each at
                // its own velocity, a `-` a gap.
                Token::LAngle if labeled_mode => {
                    self.advance();
                    let mut hits: Vec<f32> = Vec::new();
                    loop {
                        match self.peek().clone() {
                            Token::Arrow => {
                                self.advance();
                                break;
                            }
                            Token::RBrace | Token::Eof | Token::Newline => {
                                self.never_closed("<", ">");
                                break;
                            }
                            Token::Comma => {
                                self.advance();
                            }
                            Token::DrumHit | Token::DrumAccent | Token::DrumGhost(_) => {
                                let default = match self.peek() {
                                    Token::DrumAccent => 1.0,
                                    Token::DrumGhost(_) => 0.35,
                                    _ => 0.8,
                                };
                                self.advance();
                                let v = if matches!(self.peek(), Token::Colon) {
                                    self.advance();
                                    self.expect_number().unwrap_or(default)
                                } else {
                                    default
                                };
                                hits.push(v);
                            }
                            Token::Rest => {
                                self.advance();
                                hits.push(0.0);
                            }
                            other => {
                                let (line, col) = (self.span().line, self.span().col);
                                let message = format!(
                                    "unexpected {} in a drum group; `<x - X>` holds hits and gaps",
                                    describe_token(&other)
                                );
                                self.errors.push(ParseError { line, col, message });
                                self.advance();
                            }
                        }
                    }
                    let sp = self.span();
                    if hits.is_empty() || hits.len() > crate::dsl::compiler::MAX_SUBDIV {
                        self.errors.push(ParseError {
                            line: sp.line,
                            col: sp.col,
                            message: format!(
                                "a drum group `<...>` holds 1 to {} hits and gaps",
                                crate::dsl::compiler::MAX_SUBDIV
                            ),
                        });
                    } else {
                        current_row.push(Step::DrumSub(hits));
                    }
                }
                Token::LAngle => {
                    self.advance();
                    let mut subs: Vec<NoteStep> = Vec::new();
                    let mut slide_next = false;
                    loop {
                        match self.peek().clone() {
                            Token::Arrow => {
                                self.advance();
                                break;
                            }
                            Token::RBrace | Token::Eof => {
                                self.never_closed("<", ">");
                                break;
                            }
                            Token::Newline | Token::Comma => {
                                self.advance();
                            }
                            Token::Tilde => {
                                self.advance();
                                slide_next = true;
                            }
                            Token::Number(_) | Token::Note(_) if self.sized_next() => {
                                let note = self.sized_note();
                                let velocity = self.step_velocity();
                                let slide = core::mem::take(&mut slide_next);
                                subs.push(NoteStep { note, velocity, plock: PLock::default(), slide });
                            }
                            Token::Note(ref nn) => {
                                let nn = nn.clone();
                                self.check_note_range(&nn);
                                self.advance();
                                let velocity = if matches!(self.peek(), Token::Colon) {
                                    self.advance();
                                    self.expect_number()
                                } else {
                                    None
                                };
                                subs.push(NoteStep {
                                    note: NoteRef::Absolute(nn),
                                    velocity,
                                    plock: PLock::default(),
                                    slide: core::mem::take(&mut slide_next),
                                });
                            }
                            Token::Ident(word) if word == "_" => {
                                let note = self.hole();
                                let velocity = self.step_velocity();
                                let slide = core::mem::take(&mut slide_next);
                                subs.push(NoteStep { note, velocity, plock: PLock::default(), slide });
                            }
                            Token::Number(v) => {
                                let note = self.degree(v);
                                let velocity = self.step_velocity();
                                let slide = core::mem::take(&mut slide_next);
                                subs.push(NoteStep { note, velocity, plock: PLock::default(), slide });
                            }
                            other => self.not_in_a_group(&other, "< >"),
                        }
                    }
                    let sp = self.span();
                    if subs.is_empty() {
                        self.errors.push(ParseError {
                            line: sp.line,
                            col: sp.col,
                            message: String::from("subdivision group `<...>` is empty: it needs at least one note"),
                        });
                    } else if subs.len() > crate::dsl::compiler::MAX_SUBDIV {
                        self.errors.push(ParseError {
                            line: sp.line,
                            col: sp.col,
                            message: format!(
                                "subdivision group has {} notes, the most one step can hold is {}",
                                subs.len(),
                                crate::dsl::compiler::MAX_SUBDIV
                            ),
                        });
                    } else {
                        // the group inherits the pending `~` for its first note
                        if core::mem::take(&mut pending_slide) {
                            subs[0].slide = true;
                        }
                        current_row.push(Step::Subdiv(subs));
                    }
                }
                // By degree: `1'9`, `b2'7/2:0.6`, and `b2'1` a note.
                Token::Number(_) | Token::Note(_) if self.sized_next() => match self.sized_degree().step {
                    Step::Note(n) => {
                        let slide = core::mem::take(&mut pending_slide);
                        self.note_steps(n.note, slide, &mut current_row);
                    }
                    Step::Chord(chord) => {
                        let step = self.chord_step(chord);
                        current_row.push(step);
                    }
                    _ => {}
                },
                Token::Note(ref n)
                    if note_is_chord_symbol(n)
                        || (self.peek_is_slash_next() && crate::dsl::chords::parse(n).is_some()) =>
                {
                    let n = n.clone();
                    self.advance();
                    if let Some(step) = self.chord_symbol_step(&n) {
                        current_row.push(step);
                    }
                }
                Token::Note(ref n) => {
                    let n = n.clone();
                    self.check_note_range(&n);
                    self.advance();
                    let slide = core::mem::take(&mut pending_slide);
                    self.note_steps(NoteRef::Absolute(n), slide, &mut current_row);
                }
                // Scale degree: 1.3 = degree 1, octave 3
                Token::Number(v) => {
                    let note = self.degree(v);
                    let slide = core::mem::take(&mut pending_slide);
                    self.note_steps(note, slide, &mut current_row);
                }
                // `_`: the note `play riff on A2 C3` puts here.
                Token::Ident(ref word) if word == "_" => {
                    if labeled_mode {
                        let (line, col) = (self.span().line, self.span().col);
                        self.errors.push(ParseError {
                            line,
                            col,
                            message: format!(
                                "{}: `_` is a note that `on` gives, and a drum lane plays its drum",
                                PatternDef::said(&name)
                            ),
                        });
                    }
                    let note = self.hole();
                    let slide = core::mem::take(&mut pending_slide);
                    self.note_steps(note, slide, &mut current_row);
                }
                Token::DrumHit | Token::DrumAccent | Token::DrumGhost(_) => {
                    let default_vel = match self.peek() {
                        Token::DrumAccent => 1.0,
                        Token::DrumGhost(_) => 0.35,
                        _ => 0.8, // DrumHit
                    };
                    self.advance();
                    // Optional probability: g?0.4 or x?0.5
                    let probability = if matches!(self.peek(), Token::Question) {
                        self.advance();
                        self.expect_number().unwrap_or(1.0)
                    } else {
                        1.0
                    };
                    // Optional velocity override: x:0.6
                    let velocity = if matches!(self.peek(), Token::Colon) {
                        self.advance();
                        self.expect_number().unwrap_or(default_vel)
                    } else {
                        default_vel
                    };
                    // Optional roll: x*3 (retrigger count within step)
                    let roll = if matches!(self.peek(), Token::Star) {
                        self.advance();
                        let n = self.expect_number().unwrap_or(1.0);
                        (n as u8).max(1)
                    } else {
                        1
                    };
                    let euclid = self.euclid();
                    let plock =
                        if matches!(self.peek(), Token::LParen) { self.parse_plock_params() } else { PLock::default() };
                    let hit = DrumStep { velocity, probability, roll, plock };
                    match euclid {
                        // `x(3,8)`: three hits spread as evenly as eight steps allow.
                        Some(hits) => {
                            for on in hits {
                                current_row.push(if on { Step::DrumHit(hit.clone()) } else { Step::Rest });
                            }
                        }
                        None => current_row.push(Step::DrumHit(hit)),
                    }
                }
                Token::Rest => {
                    self.advance();
                    let n = self.repeat_count();
                    for _ in 0..n {
                        current_row.push(Step::Rest);
                    }
                }
                Token::Tie => {
                    self.advance();
                    let n = self.repeat_count();
                    for _ in 0..n {
                        current_row.push(Step::Tie);
                    }
                }
                // Inside a group a new line is only a space: what is repeated
                // is the steps, in one row, as if written out.
                Token::Newline if !groups.is_empty() => {
                    self.advance();
                }
                Token::Newline => {
                    // A drum lane may be written across several lines. Ending
                    // the row at the first newline turned the continuation into
                    // an unlabelled row, which the compiler then dropped: the
                    // pattern compiled clean and played half of what was written.
                    let lane_continues = labeled_mode
                        && !current_row.is_empty()
                        && !self.next_line_starts_a_lane()
                        && !matches!(self.peek_past_newlines(), Token::RBrace | Token::Eof);
                    if !current_row.is_empty() && !lane_continues {
                        rows.push(current_row);
                        current_row = Vec::new();
                    }
                    self.advance();
                }
                // Chord symbol: Fm9, Dbmaj7/2, Csus4:0.6
                Token::Ident(ref word) if crate::dsl::chords::parse(word).is_some() => {
                    let word = word.clone();
                    self.advance();
                    if let Some(step) = self.chord_symbol_step(&word) {
                        current_row.push(step);
                    }
                }
                _ => {
                    let s = self.span();
                    let (l, c) = (s.line, s.col);
                    // `H4`, `T2`: written like a note, but no note has that letter.
                    let letter = matches!(self.peek(), Token::Ident(w) if {
                        let mut c = w.chars();
                        c.next().is_some_and(|l| ('H'..='Z').contains(&l))
                            && w.len() > 1
                            && c.all(|c| c.is_ascii_digit() || c == '#' || c == 'b')
                    });
                    self.errors.push(ParseError {
                        line: l,
                        col: c,
                        message: format!(
                            "{}: unexpected {} ({})",
                            PatternDef::said(&name),
                            describe_token(self.peek()),
                            if letter {
                                "the notes go from A to G"
                            } else {
                                "expected a note, degree, chord symbol, `-`, `..` or `~`"
                            }
                        ),
                    });
                    self.advance();
                }
            }
        }

        if closed {
            self.expect(&Token::RBrace);
        }
        if !lane_labels.is_empty() && lane_labels.len() != rows.len() {
            let s = self.span();
            self.errors.push(ParseError {
                line: s.line,
                col: s.col,
                message: format!(
                    "{}: {} lane labels but {} rows. Every row of a drum pattern needs its own `lane:` label.",
                    PatternDef::said(&name),
                    lane_labels.len(),
                    rows.len()
                ),
            });
        }
        let def = PatternDef { name, rows, lane_labels };
        match patterns.iter().position(|p| p.name == def.name) {
            Some(i) => patterns[i] = def,
            None => patterns.push(def),
        }
    }

    /// A `[` or a `<` with no end.
    fn never_closed(&mut self, open: &str, close: &str) {
        let (line, col) = (self.span().line, self.span().col);
        let message = format!("expected '{}': this '{}' is never closed", close, open);
        self.errors.push(ParseError { line, col, message });
    }

    /// Something in `[ ]` or `< >` that is no note, said and gone past.
    fn not_in_a_group(&mut self, token: &Token, group: &str) {
        let (line, col) = (self.span().line, self.span().col);
        let message = match token {
            Token::Ident(word) if crate::dsl::chords::parse(word).is_some() => {
                format!("`{}` is a chord by itself; inside `{}` go notes and degrees", word, group)
            }
            other => format!("unexpected {} inside `{}`; notes and degrees go there", describe_token(other), group),
        };
        self.errors.push(ParseError { line, col, message });
        self.advance();
        // `C4*2` in a group: the 2 is its count, not a degree.
        if matches!(token, Token::Star | Token::Question) && matches!(self.peek(), Token::Number(_)) {
            self.advance();
        }
    }

    /// The `*N` after a group's closing brace, and the steps from `from` on
    /// written that many times. `at` is where the group opened.
    fn repeat_group(&mut self, row: &mut Vec<Step>, from: usize, at: (usize, usize)) {
        let mut fail = |line, col, message| self.errors.push(ParseError { line, col, message });
        if row.len() == from {
            fail(at.0, at.1, String::from("this group `{ }` has no steps"));
        }
        if !matches!(self.tokens[self.pos.min(self.tokens.len() - 1)].token, Token::Star) {
            fail(at.0, at.1, String::from("a group says how many times it plays, right after its brace: `{ a b }*2`"));
            return;
        }
        let n = self.repeat_count();
        let steps = row.len() - from;
        // Groups go inside groups, so a short line could ask for any number.
        if from + steps * n > MAX_ROW_STEPS {
            self.errors.push(ParseError {
                line: at.0,
                col: at.1,
                message: format!(
                    "this group makes a row of {} steps; the most is {} ({} bars of 4/4)",
                    from + steps * n,
                    MAX_ROW_STEPS,
                    MAX_ROW_STEPS / 16
                ),
            });
            // Said once, not again by every group around it.
            row.truncate(from + 1);
            return;
        }
        for _ in 1..n {
            row.extend_from_within(from..from + steps);
        }
    }

    /// A word that only starts a block or a line at the top level: the end of
    /// a pattern that never closed.
    fn starts_a_block(&self) -> bool {
        matches!(
            self.peek(),
            Token::Eof
                | Token::Pattern
                | Token::Track
                | Token::Scene
                | Token::Module
                | Token::Instrument
                | Token::Arrange
                | Token::Tempo
        )
    }

    /// Is the token after the current one a `/`? (`E5/3` is a power chord, `E5` a note.)
    fn peek_is_slash_next(&self) -> bool {
        self.tokens.get(self.pos + 1).is_some_and(|s| matches!(s.token, Token::Slash))
    }

    /// After a chord symbol: optional `/octave`, `:velocity`, `(plocks)`.
    fn chord_symbol_step(&mut self, symbol: &str) -> Option<Step> {
        let (chord, _) = self.chord_symbol(symbol)?;
        Some(self.chord_step(chord))
    }

    /// A chord with the `:velocity` and `(plocks)` after it.
    fn chord_step(&mut self, mut chord: ChordStep) -> Step {
        chord.velocity = self.step_velocity();
        if matches!(self.peek(), Token::LParen) {
            chord.plock = self.parse_plock_params();
        }
        Step::Chord(chord)
    }

    /// A chord symbol's notes, with the `/octave` after it if there is one,
    /// and the symbol as written.
    fn chord_symbol(&mut self, symbol: &str) -> Option<(ChordStep, String)> {
        let written = self.slash_octave(symbol);
        let (has_octave, octave) = (written.is_some(), written.unwrap_or(OCTAVE));
        let midi = crate::dsl::chords::notes(symbol, octave)?;
        let notes = midi
            .into_iter()
            .map(|m| NoteStep { note: NoteRef::Midi(m), velocity: None, plock: PLock::default(), slide: false })
            .collect();
        // `E7` or `Eb9` with no octave after it is also a note of the top
        // octaves; the lint asks whether the pattern meant that.
        let ambiguous = !has_octave
            && symbol.chars().skip(1).all(|c| c.is_ascii_digit() || c == '#' || c == 'b')
            && crate::dsl::compiler::note_in_midi_range(symbol);
        let bare_symbol = if ambiguous { Some(String::from(symbol)) } else { None };
        let text = if has_octave { format!("{}/{}", symbol, octave) } else { String::from(symbol) };
        Some((ChordStep { notes, velocity: None, plock: PLock::default(), bare_symbol }, text))
    }

    /// The number about to be read, as a degree of the scale: `1.3` is the
    /// first, in octave 3. Without the octave it counts up from there, `8` the
    /// first again, to `14`. One that is no degree is an error, and stands for
    /// the first so what follows it is read as written.
    fn degree(&mut self, v: f32) -> NoteRef {
        let (line, col) = (self.span().line, self.span().col);
        let degree = math::floor(v) as u8;
        let octave = ((v - math::floor(v)) * 10.0 + 0.5) as u8;
        // `b2.4` reads as the note B2 and a number.
        let after = self.tokens[..self.pos].last().and_then(|s| match &s.token {
            Token::Note(n) if s.line == line && s.col + n.len() == col => Some(n),
            _ => None,
        });
        if self.decimals() == 0 && (1..=14).contains(&degree) {
            self.advance();
            return NoteRef::Degree((degree - 1) % 7 + 1, OCTAVE + (degree - 1) / 7);
        }
        let wrong = if let (0, Some(note)) = (degree, after) {
            Some(format!(
                "`{}` is a note with its octave, not a degree, and takes no `.{}` after it; a flat degree is written `b2'1/3`",
                note, octave
            ))
        } else if !(1..=14).contains(&degree) {
            Some(format!("{} is not a degree of the scale: 1 to 7 and its octave, like `1.3`, or 1 to 14 alone", v))
        } else if self.decimals() > 1 {
            Some(String::from("a degree has one digit for its octave, 0 to 9, like `1.3`"))
        } else if degree > 7 {
            Some(format!(
                "{} is not a degree of the scale: with its octave one is 1 to 7, and an octave up is `{}.{}`",
                v,
                degree - 7,
                (octave + 1).min(9)
            ))
        } else {
            None
        };
        self.advance();
        if let Some(message) = wrong {
            self.errors.push(ParseError { line, col, message });
            return NoteRef::Degree(1, 3);
        }
        NoteRef::Degree(degree, octave)
    }

    /// The `/2` after a chord.
    fn slash_octave(&mut self, symbol: &str) -> Option<u8> {
        if !matches!(self.peek(), Token::Slash) {
            return None;
        }
        self.advance();
        if let Token::Number(n) = *self.peek() {
            if (0.0..=8.0).contains(&n) {
                self.advance();
                return Some(n as u8);
            }
        }
        let (line, col) = (self.span().line, self.span().col);
        self.errors.push(ParseError {
            line,
            col,
            message: format!("chord {}: expected an octave 0..8 after '/'", symbol),
        });
        Some(OCTAVE)
    }

    /// Whether what is about to be read has a `'9` after it.
    fn sized_next(&self) -> bool {
        matches!(self.tokens.get(self.pos + 1), Some(Span { token: Token::Size(_), .. }))
    }

    /// `1'9`, `b2'7/2`, `5'dom7`: the chord on a degree, or with `'1` its note
    /// alone. A mistake is an error and stands for the first degree.
    fn sized_degree(&mut self) -> Root {
        let (line, col) = (self.span().line, self.span().col);
        let Some(Token::Size(size)) = self.tokens.get(self.pos + 1).map(|s| s.token.clone()) else {
            unreachable!("only after `sized_next`")
        };
        let mut wrong = None;
        let (word, degree, flat) = match self.peek().clone() {
            Token::Number(v) if self.decimals() == 0 => {
                let NoteRef::Degree(degree, octave) = self.degree(v) else { unreachable!() };
                (format!("{}", v), degree + 7 * (octave - OCTAVE), false)
            }
            Token::Note(n) => {
                self.advance();
                let degree = n.strip_prefix('b').and_then(|d| d.parse().ok()).filter(|d| (2..=7).contains(d));
                if degree.is_none() {
                    wrong = Some(format!("`{}` is not a degree: `'{}` goes after 1 to 14 or b2 to b7", n, size));
                }
                (n, degree.unwrap_or(1), true)
            }
            _ => {
                self.advance();
                wrong = Some(format!("the octave of a chord goes after its size, like `1'{}/2`", size));
                (String::new(), 1, false)
            }
        };
        self.advance();
        let mut text = format!("{}'{}", word, size);
        let written = self.slash_octave(&text);
        if let Some(octave) = written {
            text += &format!("/{}", octave);
        }
        let octave = written.unwrap_or(OCTAVE) + (degree - 1) / 7;
        let notes = crate::dsl::chords::on_degree((degree - 1) % 7 + 1, octave, flat, &size).unwrap_or_else(|| {
            wrong.get_or_insert(format!(
                "`'{}` is not a chord: after a degree go 5, 6, 7, 9, 11, 13 or add9 of the scale, 1 for the note alone, or a type like m9, dom7 or sus4",
                size
            ));
            vec![NoteRef::Degree(1, OCTAVE)]
        });
        if let Some(message) = wrong {
            self.errors.push(ParseError { line, col, message });
        }
        let mut notes: Vec<NoteStep> = notes
            .into_iter()
            .map(|note| NoteStep { note, velocity: None, plock: PLock::default(), slide: false })
            .collect();
        let step = if notes.len() == 1 {
            Step::Note(notes.remove(0))
        } else {
            Step::Chord(ChordStep { notes, velocity: None, plock: PLock::default(), bare_symbol: None })
        };
        Root { step, text }
    }

    /// `b2'1` inside `[ ]` or `< >`, where a chord does not go.
    fn sized_note(&mut self) -> NoteRef {
        let (line, col) = (self.span().line, self.span().col);
        let root = self.sized_degree();
        if let Step::Note(n) = root.step {
            return n.note;
        }
        self.errors.push(ParseError {
            line,
            col,
            message: format!("`{}` is a chord by itself; inside `[ ]` and `< >` go notes and degrees", root.text),
        });
        NoteRef::Degree(1, OCTAVE)
    }

    /// `:0.8` after a note.
    fn step_velocity(&mut self) -> Option<f32> {
        if !matches!(self.peek(), Token::Colon) {
            return None;
        }
        self.advance();
        self.expect_number()
    }

    /// What may follow a note -- its chance, velocity, locks, a Euclidean
    /// rhythm or a ratchet -- and the steps they make of it, onto `row`.
    fn note_steps(&mut self, note: NoteRef, slide: bool, row: &mut Vec<Step>) {
        let chance = self.step_chance();
        let velocity = self.step_velocity();
        let chance = chance.or(self.step_chance());
        let euclid = self.euclid();
        let mut plock = if matches!(self.peek(), Token::LParen) { self.parse_plock_params() } else { PLock::default() };
        plock.probability = chance;
        let is_degree = matches!(note, NoteRef::Degree(..));
        let base = NoteStep { note, velocity, plock, slide };
        // A degree has always let a `*N` after its `(3,8)` go by.
        let ratchet = if euclid.is_none() || is_degree { self.parse_ratchet_count() } else { 1 };
        if let Some(hits) = euclid {
            row.extend(hits.into_iter().map(|hit| if hit { Step::Note(base.clone()) } else { Step::Rest }));
        } else if ratchet > 1 {
            // `A4*3` -- the same note three times inside the step. The drum
            // lanes already spell a roll this way; this is the same idea for
            // pitches, desugared into a subdivision group so the engine only
            // has to know about one thing.
            let mut subs = vec![base];
            for _ in 1..ratchet {
                subs.push(NoteStep { slide: false, ..subs[0].clone() });
            }
            row.push(Step::Subdiv(subs));
        } else {
            row.push(Step::Note(base));
        }
    }

    /// `_`, `_+7`, `_-12`: semitones over what `on` gives, or under it. The
    /// sign is written against the `_`, since `_ - 1.2` is a note, a rest and
    /// a note.
    fn hole(&mut self) -> NoteRef {
        let at = self.pos;
        self.advance();
        let touching = |i: usize, len: usize| matches!((self.tokens.get(i), self.tokens.get(i + 1)), (Some(a), Some(b)) if a.line == b.line && a.col + len == b.col);
        let sign = match self.peek() {
            Token::Plus => 1,
            Token::Rest => -1,
            _ => return NoteRef::Hole(0),
        };
        let Some(Token::Number(n)) = self.tokens.get(at + 2).map(|s| s.token.clone()) else {
            return NoteRef::Hole(0);
        };
        if !touching(at, 1) || !touching(at + 1, 1) {
            return NoteRef::Hole(0);
        }
        let (line, col) = (self.span().line, self.span().col);
        self.pos = at + 3;
        if n > 48.0 || n != math::floor(n) {
            self.errors.push(ParseError {
                line,
                col,
                message: format!("`_` moves by whole semitones, up to 48 (four octaves), not {}", n),
            });
            return NoteRef::Hole(0);
        }
        NoteRef::Hole(sign * n as i8)
    }

    /// `on A2 C3 Fm9 4'7`, after a pattern on a `play` line: what fills its `_`,
    /// one loop each. Empty where there is no `on`.
    pub(super) fn parse_on(&mut self, track: &str) -> Vec<Root> {
        if !matches!(self.peek(), Token::Ident(w) if w == "on") {
            return Vec::new();
        }
        self.advance();
        self.parse_roots(&format!("track '{}': `on`", track), "`on A2 C3` or `on 1'9 4'9`")
    }

    /// The notes and chords after `on` or `chords`. `who` says it in an error,
    /// and `like` how it is written.
    pub(super) fn parse_roots(&mut self, who: &str, like: &str) -> Vec<Root> {
        let mut roots = Vec::new();
        loop {
            let single = |note| Step::Note(NoteStep { note, velocity: None, plock: PLock::default(), slide: false });
            let root = match self.peek().clone() {
                Token::Number(_) | Token::Note(_) if self.sized_next() => Some(self.sized_degree()),
                Token::Note(n)
                    if !note_is_chord_symbol(&n)
                        && !(self.peek_is_slash_next() && crate::dsl::chords::parse(&n).is_some()) =>
                {
                    self.check_note_range(&n);
                    self.advance();
                    Some(Root { step: single(NoteRef::Absolute(n.clone())), text: n })
                }
                Token::Note(word) | Token::Ident(word) if crate::dsl::chords::parse(&word).is_some() => {
                    self.advance();
                    self.chord_symbol(&word).map(|(chord, text)| Root {
                        // Asked for as a chord: nothing to warn about.
                        step: Step::Chord(ChordStep { bare_symbol: None, ..chord }),
                        text,
                    })
                }
                Token::Number(v) => {
                    let text = if self.decimals() == 0 { format!("{}", v) } else { format!("{:.1}", v) };
                    Some(Root { step: single(self.degree(v)), text })
                }
                _ => break,
            };
            if matches!(self.peek(), Token::Colon | Token::LParen | Token::Star | Token::Question) {
                let (line, col) = (self.span().line, self.span().col);
                self.errors.push(ParseError {
                    line,
                    col,
                    message: format!(
                        "{} takes notes and chords alone; velocity, locks and repeats go on the pattern's `_`, like `_:0.9`",
                        who
                    ),
                });
                while !matches!(self.peek(), Token::Newline | Token::RBrace | Token::Eof) {
                    self.advance();
                }
                return Vec::new();
            }
            roots.extend(root);
        }
        if roots.is_empty() {
            let (line, col) = (self.span().line, self.span().col);
            self.errors.push(ParseError {
                line,
                col,
                message: format!("{} needs a note, a degree or a chord after it, like {}", who, like),
            });
        }
        roots
    }

    /// Parse per-step parameter locks: `(cutoff=80, edepth=5000, res=0.8, gate=0.4)`
    fn parse_plock_params(&mut self) -> PLock {
        self.advance(); // consume LParen
        let mut plock = PLock::default();

        loop {
            self.skip_newlines();
            if matches!(self.peek(), Token::RParen | Token::Eof) {
                break;
            }

            if let Token::Ident(name) = self.peek().clone() {
                let saved_pos = self.pos;
                self.advance();
                if matches!(self.peek(), Token::Eq) {
                    self.advance();
                    let errors_before = self.errors.len();
                    if let Some(val) = self.parse_expr_value() {
                        match name.as_str() {
                            "cutoff" => plock.cutoff = Some(val),
                            "edepth" => plock.env_depth = Some(val),
                            "res" => {
                                // The resonance of every filter a lock reaches is 0..1;
                                // out of it, the filter clamped it without a word.
                                // a value with a unit (`80%`) already has its error
                                if self.errors.len() == errors_before && !(0.0..=1.0).contains(&val) {
                                    let sp = self.tokens[saved_pos].clone();
                                    self.errors.push(ParseError {
                                        line: sp.line,
                                        col: sp.col,
                                        message: format!("step lock res = {} is out of range (0..1)", val),
                                    });
                                }
                                plock.resonance = Some(val)
                            }
                            "gate" => plock.gate = Some(val),
                            other => {
                                let sp = self.tokens[saved_pos].clone();
                                self.errors.push(ParseError {
                                    line: sp.line,
                                    col: sp.col,
                                    message: format!(
                                        "unknown step parameter '{}'. A step lock takes cutoff, edepth, res or gate",
                                        other
                                    ),
                                });
                            }
                        }
                    }
                } else {
                    self.pos = saved_pos;
                    break;
                }
            } else {
                break;
            }

            if matches!(self.peek(), Token::Comma) {
                self.advance();
            }
        }

        self.expect(&Token::RParen);
        plock
    }

    /// A note name past the top of MIDI (G9) is an error at the note;
    /// `C999` used to play as C4.
    fn check_note_range(&mut self, name: &str) {
        if !crate::dsl::compiler::note_in_midi_range(name) {
            let (line, col) = {
                let s = self.span();
                (s.line, s.col)
            };
            self.errors.push(ParseError {
                line,
                col,
                message: format!("note {} is above what MIDI can play (G9 is the top)", name),
            });
        }
    }

    /// `?0.5` after a note: the chance it sounds.
    fn step_chance(&mut self) -> Option<f32> {
        if !matches!(self.peek(), Token::Question) {
            return None;
        }
        self.advance();
        self.expect_number().map(|p| p.clamp(0.0, 1.0))
    }

    /// `(3,8)` or `(3,8,2)` after a hit or a note: a Euclidean rhythm, `k`
    /// onsets spread as evenly as `n` steps allow, rotated `r` steps. `(`
    /// followed by a name is a lock instead, and is left alone.
    fn euclid(&mut self) -> Option<Vec<bool>> {
        if !matches!(self.peek(), Token::LParen) {
            return None;
        }
        let Some(Token::Number(_)) = self.tokens.get(self.pos + 1).map(|t| t.token.clone()) else {
            return None;
        };
        self.advance();
        let k = self.expect_number().unwrap_or(0.0) as i64;
        self.expect(&Token::Comma);
        let n = self.expect_number().unwrap_or(0.0) as i64;
        let r = if matches!(self.peek(), Token::Comma) {
            self.advance();
            self.expect_number().unwrap_or(0.0) as i64
        } else {
            0
        };
        self.expect(&Token::RParen);
        if !(1..=64).contains(&n) || !(0..=n).contains(&k) {
            let sp = self.span();
            self.errors.push(ParseError {
                line: sp.line,
                col: sp.col,
                message: format!("euclidean rhythm ({},{}): needs 0 <= hits <= steps <= 64", k, n),
            });
            return Some(Vec::new());
        }
        Some((0..n).map(|i| ((i - r).rem_euclid(n) * k) % n < k).collect())
    }

    /// `*N` after a note: repeat it N times inside the step. Returns 1 when
    /// there is no `*`, and clamps to what one step can hold.
    fn parse_ratchet_count(&mut self) -> usize {
        if !matches!(self.peek(), Token::Star) {
            return 1;
        }
        self.advance();
        match self.peek() {
            Token::Number(v) => {
                let n = *v as usize;
                self.advance();
                n.clamp(1, crate::dsl::compiler::MAX_SUBDIV)
            }
            _ => {
                let (line, col) = (self.span().line, self.span().col);
                let message = String::from("a `*` after a note says how many times it plays in its step, like `A4*3`");
                self.errors.push(ParseError { line, col, message });
                1
            }
        }
    }

    /// The next token, looking past newlines (without consuming them).
    /// In a drum pattern, does a new lane start after the newlines ahead?
    /// `hat:` begins one; anything else is the current lane continuing onto
    /// another line.
    fn next_line_starts_a_lane(&self) -> bool {
        let mut i = self.pos;
        while i < self.tokens.len() && matches!(self.tokens[i].token, Token::Newline) {
            i += 1;
        }
        if i + 1 >= self.tokens.len() {
            return false;
        }
        matches!(self.tokens[i].token, Token::Ident(_)) && matches!(self.tokens[i + 1].token, Token::Colon)
    }
}

/// `C7`, `Db9`, `F#11`: a note token whose "octave" is 7 or more is read as a
/// chord symbol (real notes above octave 6 are not used in patterns).
fn note_is_chord_symbol(token: &str) -> bool {
    let digits: String = token.chars().skip_while(|c| !c.is_ascii_digit()).collect();
    match digits.parse::<u32>() {
        Ok(n) => n >= 7 && crate::dsl::chords::parse(token).is_some(),
        Err(_) => false,
    }
}
