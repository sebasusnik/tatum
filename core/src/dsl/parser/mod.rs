//! Tokens in, a `Song` out, or every error found on the way.
//!
//! Recursive descent, one method per construct, in an `impl Parser` split
//! across one file per kind of block. Here: the parser itself, the token
//! helpers every block leans on, and the top level that hands each keyword to
//! the block that reads it.

extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::format;

use crate::dsl::ast::*;
use crate::dsl::error::ParseError;
use crate::dsl::lexer::{Dots, Token, Span};

mod automation;
mod blocks;
mod globals;
mod instrument;
mod module;
mod pattern;
mod resolve;
mod track;

/// Recursive descent parser for .synth files.
pub struct Parser {
    tokens: Vec<Span>,
    pos: usize,
    errors: Vec<ParseError>,
    /// What the dots of the source said: see `tokenize_with_dots`.
    dots: Dots,
    /// Where the `reverb` lines last wrote `size=` and `damp=`, and what:
    /// the settings the song plays with, checked against the reverb's 0..1
    /// once every line is read (a later line may write the number again).
    reverb_ranged: [Option<(usize, usize, &'static str, f32)>; 2],
    /// Reserved words taken as node names by an `as` in the instrument being
    /// read: where one is wired later, the error says it is a name.
    reserved_names: Vec<String>,
    /// The notes written inside tracks (`play { ... }`), as patterns.
    inline: Vec<PatternDef>,
    /// The scene being read, for the names of the patterns inside it.
    scene: Option<String>,
}

impl Parser {
    pub fn new(tokens: Vec<Span>) -> Self {
        Self {
            tokens,
            pos: 0,
            errors: Vec::new(),
            dots: Dots::default(),
            reverb_ranged: [None, None],
            reserved_names: Vec::new(),
            inline: Vec::new(),
            scene: None,
        }
    }

    /// The same parser, told where the dots were.
    pub fn with_dots(mut self, dots: Dots) -> Self {
        self.dots = dots;
        self
    }

    /// Whether the token about to be read was written against a dot: the
    /// `b` of `a.b`.
    fn after_a_dot(&self) -> bool {
        let s = self.span();
        s.col > 1 && self.dots.lone.contains(&(s.line, s.col - 1))
    }

    /// How many digits the number about to be read has after its point.
    fn decimals(&self) -> usize {
        let s = self.span();
        let at = self.dots.decimals.binary_search_by_key(&(s.line, s.col), |d| (d.0, d.1));
        at.map_or(1, |i| self.dots.decimals[i].2)
    }

    // ── Helpers ──

    fn peek(&self) -> &Token {
        if self.pos < self.tokens.len() {
            &self.tokens[self.pos].token
        } else {
            &Token::Eof
        }
    }

    fn span(&self) -> &Span {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn advance(&mut self) -> &Token {
        let tok = &self.tokens[self.pos.min(self.tokens.len() - 1)].token;
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek(), Token::Newline) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, expected: &Token) -> bool {
        self.skip_newlines();
        if core::mem::discriminant(self.peek()) == core::mem::discriminant(expected) {
            self.advance();
            true
        } else {
            let s = self.span();
            self.errors.push(ParseError {
                line: s.line,
                col: s.col,
                message: format!("expected {}, got {}", describe_token(expected), describe_token(self.peek())),
            });
            false
        }
    }

    /// A node label after `as`. Naming an autopan `pan` or a mixer `mix` is the
    /// obvious thing to write, and those are keyword tokens, so a plain
    /// identifier is too narrow here.
    fn expect_node_label(&mut self) -> Option<String> {
        self.skip_newlines();
        let name = match self.peek() {
            Token::Pan => "pan",
            Token::Level => "level",
            Token::Velocity => "velocity",
            _ => return self.expect_ident(),
        };
        self.advance();
        Some(String::from(name))
    }

    fn expect_ident(&mut self) -> Option<String> {
        let from = self.pos;
        self.skip_newlines();
        match self.peek().clone() {
            Token::Ident(s) => {
                let s = s.clone();
                self.advance();
                Some(s)
            }
            // Also accept keywords that could be used as identifiers in certain contexts
            Token::In | Token::Out | Token::Mix | Token::Master => {
                let name = match self.peek() {
                    Token::In => String::from("in"),
                    Token::Out => String::from("out"),
                    Token::Mix => String::from("mix"),
                    Token::Master => String::from("master"),
                    _ => unreachable!(),
                };
                self.advance();
                Some(name)
            }
            // `x`, `X` and `o` lex as drum hits but are fine as names outside patterns.
            Token::DrumHit | Token::DrumAccent | Token::DrumGhost(_) => {
                let name = match self.peek() {
                    Token::DrumHit => String::from("x"),
                    Token::DrumAccent => String::from("X"),
                    Token::DrumGhost(c) => String::from(*c),
                    _ => String::from("o"),
                };
                self.advance();
                Some(name)
            }
            _ => {
                // Missing from the line that wanted it, not from the next.
                self.pos = from;
                let s = self.span();
                self.errors.push(ParseError {
                    line: s.line,
                    col: s.col,
                    message: format!("expected identifier, got {}", describe_token(self.peek())),
                });
                None
            }
        }
    }

    fn expect_number(&mut self) -> Option<f32> {
        let from = self.pos;
        self.skip_newlines();
        if let Token::Number(n) = self.peek() {
            let n = *n;
            self.advance();
            Some(n)
        } else if let Token::Quantity(n, suffix) = self.peek().clone() {
            // Do not silently drop the unit: say where units are allowed.
            let s = self.span();
            self.errors.push(ParseError {
                line: s.line, col: s.col,
                message: format!(
                    "'{}{}' has a unit, but this takes a plain number. Units work on module parameters and effect arguments.",
                    n, suffix
                ),
            });
            self.advance();
            Some(n)
        } else {
            self.pos = from;
            let s = self.span();
            self.errors.push(ParseError {
                line: s.line,
                col: s.col,
                message: format!("expected number, got {}", describe_token(self.peek())),
            });
            None
        }
    }

    /// A named argument's value, which may carry a unit (`cutoff=2khz`).
    fn named_arg_value(&mut self, kind: &str, name: &str) -> Option<f32> {
        // A minus sign used to drop out of the unit path entirely.
        let negative = matches!(self.peek(), Token::Rest) && matches!(self.peek_ahead(1), Token::Quantity(_, _));
        if negative {
            self.advance();
        }
        if let Token::Note(note) = self.peek().clone() {
            if !negative {
                return self.note_as_hz(kind, Some(name), 0, &note);
            }
        }
        if let Token::Quantity(raw, suffix) = self.peek().clone() {
            let raw = if negative { -raw } else { raw };
            let sp = self.span();
            let (l, c) = (sp.line, sp.col);
            self.advance();
            return match self.resolve_arg_quantity(kind, Some(name), 0, raw, &suffix) {
                Ok(v) => Some(v),
                Err(message) => {
                    self.errors.push(ParseError { line: l, col: c, message });
                    None
                }
            };
        }
        let (line, col) = {
            let sp = self.span();
            (sp.line, sp.col)
        };
        let value = self.parse_expr_value();
        // A compressor's makeup is a linear gain inside, and a bare number
        // there was read as one: `makeup=4` is +12 dB. Every use in the corpus
        // once wrote it meaning decibels, so it takes decibels, said as such.
        if kind == "compressor" && name == "makeup" {
            if let Some(v) = value.filter(|v| *v > 0.0) {
                let db = 20.0 * crate::math::log10(v);
                self.errors.push(ParseError { line, col, message: format!(
                    "makeup takes decibels: write `makeup={db:.1}db` for what `makeup={v}` did (a gain of {v}), or `makeup={v}db` if you meant {v} dB"
                ) });
            } else {
                self.errors.push(ParseError {
                    line,
                    col,
                    message: String::from("makeup takes decibels, like `makeup=3db`"),
                });
            }
            return None;
        }
        value
    }

    /// A note name written where a node's argument is a frequency, as that
    /// note's frequency: `kick(A1)` is 55 Hz. Anywhere else it is an error
    /// that says what the argument takes. Consumes the note either way.
    fn note_as_hz(&mut self, kind: &str, name: Option<&str>, index: usize, note: &str) -> Option<f32> {
        let sp = self.span();
        let (line, col) = (sp.line, sp.col);
        self.advance();
        let arg = crate::nodes::arg_at(kind, name, index);
        let message = match arg {
            Some(a) if a.doc.starts_with("Hz") => {
                if crate::dsl::compiler::notes::note_in_midi_range(note) {
                    let midi = crate::dsl::compiler::notes::note_name_to_midi(note);
                    return Some(crate::math::midi_to_freq(midi));
                }
                format!("{} is not a MIDI note (C-1 to G9)", note)
            }
            Some(a) => format!("'{}' is a note, and {} takes {}, not a frequency", note, a.name, a.doc),
            None => format!(
                "'{}' is a note, but {} has no argument there to take it",
                note,
                if kind.is_empty() { "this" } else { kind }
            ),
        };
        self.errors.push(ParseError { line, col, message });
        None
    }

    fn resolve_arg_quantity(
        &self,
        kind: &str,
        name: Option<&str>,
        index: usize,
        raw: f32,
        suffix: &str,
    ) -> Result<f32, String> {
        match crate::nodes::arg_at(kind, name, index) {
            Some(arg) => arg.value_from_quantity(raw, suffix),
            None => Err(format!(
                "'{}{}' carries a unit, but {} has no argument there to give it meaning",
                raw,
                suffix,
                if kind.is_empty() { "this" } else { kind }
            )),
        }
    }

    /// Optional `*N` after a tie or rest: `..*15` is fifteen ties.
    fn repeat_count(&mut self) -> usize {
        if !matches!(self.peek(), Token::Star) {
            return 1;
        }
        self.advance();
        match self.peek().clone() {
            Token::Number(n) if (1.0..=256.0).contains(&n) => {
                self.advance();
                n as usize
            }
            _ => {
                let s = self.span();
                let (l, c) = (s.line, s.col);
                self.errors.push(ParseError {
                    line: l,
                    col: c,
                    message: String::from("expected a count 1..256 after '*'"),
                });
                // `*0`: the 0 is the count, not a degree after it.
                if matches!(self.peek(), Token::Number(_)) {
                    self.advance();
                }
                1
            }
        }
    }

    fn at_block_end(&self) -> bool {
        matches!(self.peek(), Token::RBrace | Token::Eof)
    }

    /// The token `n` places ahead, without consuming anything.
    fn peek_ahead(&self, n: usize) -> &Token {
        let i = (self.pos + n).min(self.tokens.len().saturating_sub(1));
        &self.tokens[i].token
    }

    fn peek_past_newlines(&self) -> &Token {
        let mut i = self.pos;
        while i < self.tokens.len() && matches!(self.tokens[i].token, Token::Newline) {
            i += 1;
        }
        &self.tokens[i.min(self.tokens.len() - 1)].token
    }

    /// True when the tokens after the current one look like `ident =`.
    fn next_is_key_value(&self) -> bool {
        let n = self.tokens.len();
        let i = self.pos + 1;
        i + 1 < n && matches!(self.tokens[i].token, Token::Ident(_)) && matches!(self.tokens[i + 1].token, Token::Eq)
    }

    /// After a top-level error, skip the rest of the line so one mistake
    /// produces one diagnostic instead of one per token.
    fn recover_to_line_end(&mut self) {
        while !matches!(self.peek(), Token::Newline | Token::Eof) {
            self.pos += 1;
        }
    }

    /// A line that sets one thing, `tempo 120`. One that went wrong says so
    /// once: what is left of it is not read as a line of its own.
    fn one_line(&mut self, read: impl FnOnce(&mut Self)) {
        let (line, before) = (self.span().line, self.errors.len());
        self.advance();
        read(self);
        if self.errors.len() > before && self.span().line == line {
            self.recover_to_line_end();
        }
    }

    /// What the lexer could make nothing of, where the line has no other
    /// error: one there most likely comes from the same slip. A character that
    /// passes for another is the slip itself, and goes in place of the rest.
    fn report_strays(&mut self) {
        let is_use = |line: usize| {
            self.tokens.iter().any(|s| s.line == line && matches!(&s.token, Token::Ident(w) if w == "use"))
        };
        for (line, col, text) in core::mem::take(&mut self.dots.strays) {
            // `use "techno"`, a kit's name in the quotes of a file's.
            if text == "\"" && is_use(line) {
                continue;
            }
            if let Some(meant) = looks_like(&text) {
                self.errors.retain(|e| e.line != line);
                let message = format!("'{}' is not the character it looks like; write `{}`", text, meant);
                self.errors.push(ParseError { line, col, message });
            } else if !self.errors.iter().any(|e| e.line == line) {
                self.errors.push(ParseError { line, col, message: stray_message(&text) });
            }
        }
    }

    /// To the end of the line, but not past the end of the block it is in.
    fn skip_line_of_block(&mut self) {
        let mut open = 0;
        loop {
            match self.peek() {
                Token::Newline | Token::Eof => break,
                Token::RBrace if open == 0 => break,
                Token::LBrace => open += 1,
                Token::RBrace => open -= 1,
                _ => {}
            }
            self.advance();
        }
    }

    fn parse_expr_value(&mut self) -> Option<f32> {
        // Handles negative values and simple arithmetic
        let negative = if matches!(self.peek(), Token::Rest) {
            self.advance();
            true
        } else {
            false
        };

        let val = self.expect_number()?;
        let val = if negative { -val } else { val };

        // Check for * or + continuation
        if matches!(self.peek(), Token::Star) {
            self.advance();
            let rhs = self.expect_number().unwrap_or(1.0);
            Some(val * rhs)
        } else if matches!(self.peek(), Token::Plus) {
            self.advance();
            let rhs = self.expect_number().unwrap_or(0.0);
            Some(val + rhs)
        } else {
            Some(val)
        }
    }

    // ── Top-level ──

    pub fn parse_song(mut self) -> Result<Song, Vec<ParseError>> {
        let mut song = Song {
            globals: Globals::default(),
            buses: Vec::new(),
            instruments: Vec::new(),
            module_defs: Vec::new(),
            patterns: Vec::new(),
            tracks: Vec::new(),
            bus_chains: Vec::new(),
            master: None,
            scenes: Vec::new(),
            arrangement: Vec::new(),
            grooves: Vec::new(),
            midi: Vec::new(),
            automations: Vec::new(),
            perform: Default::default(),
            chords: Vec::new(),
            kits: Vec::new(),
            plain_tracks: Vec::new(),
        };
        // Where the first top-level `auto` is, for the error if the song
        // turns out to have scenes.
        let mut first_auto: Option<(usize, usize)> = None;
        // Kits that are not there. Every name the song takes from one would
        // be an error too, and is not one.
        let mut no_kit: Vec<ParseError> = Vec::new();

        loop {
            self.skip_newlines();
            match self.peek().clone() {
                Token::Eof => break,
                Token::Tempo => self.one_line(|p| p.parse_tempo(&mut song.globals)),
                Token::Meter => self.one_line(|p| p.parse_meter(&mut song.globals)),
                Token::Scale => self.one_line(|p| p.parse_scale(&mut song.globals)),
                Token::Sidechain => self.one_line(|p| p.parse_sidechain(&mut song.globals)),
                Token::Swing => self.one_line(|p| p.parse_swing(&mut song.globals)),
                Token::Humanize => self.one_line(|p| p.parse_humanize(&mut song.globals)),
                Token::Bus => {
                    self.advance();
                    self.parse_bus_decl(&mut song.buses);
                }
                Token::Instrument => {
                    self.advance();
                    self.parse_instrument(&mut song.instruments);
                }
                Token::Module => {
                    self.advance();
                    self.parse_module_def(&mut song.module_defs);
                }
                Token::Pattern => {
                    self.advance();
                    self.parse_pattern_or_scene(&mut song);
                }
                Token::Track => {
                    self.advance();
                    self.parse_track(&mut song.tracks);
                }
                Token::Master => {
                    self.advance();
                    self.parse_master(&mut song);
                }
                Token::Arrange => {
                    self.advance();
                    self.parse_arrange(&mut song.arrangement);
                }
                Token::Scene => {
                    self.advance();
                    self.parse_scene(&mut song.scenes);
                }
                Token::Auto => {
                    let s = self.span();
                    first_auto.get_or_insert((s.line, s.col));
                    self.advance();
                    self.parse_automation(&mut song.automations, true);
                }
                // A bare identifier followed by { could be a bus chain or groove block
                Token::Ident(ref name) if name == "gain_comp" => {
                    self.advance();
                    song.globals.gain_comp = self.expect_number().map(|v| v.clamp(0.0, 1.0));
                }
                Token::Ident(ref name) if name == "groove" => {
                    self.advance();
                    self.parse_groove(&mut song.grooves);
                }
                // `midi {` would otherwise read as a bus chain named midi.
                Token::Ident(ref name) if name == "midi" && matches!(self.peek_ahead(1), Token::LBrace) => {
                    self.advance();
                    self.parse_midi(&mut song.midi, &mut song.perform);
                }
                // `perform drop {`: a scene of a performance.
                Token::Ident(ref name)
                    if name == "perform"
                        && matches!(
                            self.peek_ahead(1),
                            Token::Ident(_) | Token::DrumHit | Token::DrumAccent | Token::DrumGhost(_)
                        )
                        && matches!(self.peek_ahead(2), Token::LBrace) =>
                {
                    self.advance();
                    self.parse_perform(&mut song.perform);
                }
                Token::Ident(ref name) if name == "keyboard" && matches!(self.peek_ahead(1), Token::LBrace) => {
                    self.advance();
                    self.parse_keyboard(&mut song.perform);
                }
                // `delay key=value ...` / `reverb key=value ...` configure the global sends.
                // `reverb {` is still a bus chain, so only take this path on `ident =`.
                Token::Ident(ref name) if (name == "delay" || name == "reverb") && self.next_is_key_value() => {
                    let which = name.clone();
                    self.advance();
                    self.parse_send_fx_globals(&which, &mut song.globals);
                }
                // `use techno`: its tokens are already at the top (`with_kits`).
                Token::Ident(ref name) if name == "use" && matches!(self.peek_ahead(1), Token::Ident(_)) => {
                    self.advance();
                    let (line, col) = (self.span().line, self.span().col);
                    let kit = self.expect_ident().unwrap_or_default();
                    if crate::kits::named(&kit).is_none() {
                        let has: Vec<&str> = crate::kits::KITS.iter().map(|(n, _)| *n).collect();
                        no_kit.push(ParseError {
                            line,
                            col,
                            message: format!(
                                "there is no kit called '{}' (there is: {}). A file goes with its name in quotes, `use \"{}.synth\"`{}",
                                kit,
                                has.join(", "),
                                kit,
                                did_you_mean(&kit, &has)
                            ),
                        });
                    }
                    song.kits.push(kit);
                }
                // `chords 1'9 4'9`; one called `chords` can still play a pattern.
                Token::Ident(ref name)
                    if name == "chords"
                        && !matches!(self.peek_ahead(1), Token::LBrace)
                        && !matches!(self.peek_ahead(1), Token::Ident(w) if crate::dsl::chords::parse(w).is_none()) =>
                {
                    self.advance();
                    song.chords = self.parse_roots("`chords`", "`chords 1'9 4'9` or `chords Am9 Dm9`");
                    if matches!(self.peek(), Token::Comma) {
                        let (line, col) = (self.span().line, self.span().col);
                        let message =
                            String::from("`chords` takes them with a space between, no commas: `chords 1'9 4'9`");
                        self.errors.push(ParseError { line, col, message });
                        self.recover_to_line_end();
                    }
                }
                Token::Ident(_) if self.short_track_next() => self.parse_short_track(&mut song.tracks),
                Token::Ident(_) => {
                    self.try_parse_bus_chain_or_error(&mut song);
                }
                _ => {
                    let s = self.span().clone();
                    self.errors.push(ParseError {
                        line: s.line,
                        col: s.col,
                        message: format!("unexpected {} at top level", describe_token(&s.token)),
                    });
                    self.recover_to_line_end();
                }
            }
        }

        // A song with scenes has somewhere for a lane to live and a length
        // for it; one outside them would have neither a start nor an owner.
        if let (Some((line, col)), false) = (first_auto, song.scenes.is_empty()) {
            self.errors.push(ParseError {
                line,
                col,
                message: String::from(
                    "a top-level `auto` is for a song without scenes; this one has scenes, so put the lane inside the scene it belongs to (`scene build { auto ... }`), where it runs over the scene",
                ),
            });
        }

        // The reverb takes `size` and `damp` as 0..1 and says so (the one
        // before it clamped without a word, and `damp=40` played as 1):
        // judged on what the song ends up with, whichever line wrote it.
        for (line, col, key, v) in self.reverb_ranged.into_iter().flatten() {
            if !(0.0..=1.0).contains(&v) {
                self.errors.push(ParseError {
                    line,
                    col,
                    message: format!("reverb {key} {v} is outside 0..1 (write {key}=0.4 or {key}=40%, not 40)"),
                });
            }
        }

        if !no_kit.is_empty() {
            return Err(no_kit);
        }
        self.report_strays();
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        match resolve::resolve(&mut song, self.inline) {
            errors if errors.is_empty() => Ok(song),
            errors => Err(errors),
        }
    }
}

/// `. Did you mean 'four'?`, or nothing when no name of `known` is near.
pub(crate) fn did_you_mean(name: &str, known: &[&str]) -> String {
    crate::dsl::compiler::reach::closest(name, known).map(|n| format!(". Did you mean '{}'?", n)).unwrap_or_default()
}

/// The character of the language that one a phone or an editor puts in its
/// place passes for.
fn looks_like(text: &str) -> Option<&'static str> {
    Some(match text {
        "\u{2013}" | "\u{2014}" | "\u{2212}" => "-",
        "\u{2018}" | "\u{2019}" | "\u{b4}" | "`" => "'",
        "\u{266f}" => "#",
        "\u{266d}" => "b",
        "\u{2026}" => "..",
        _ => return None,
    })
}

/// What to say of something else no token could be made of.
fn stray_message(text: &str) -> String {
    if text == "." {
        String::from("a `.` by itself means nothing: a rest is `-`, and a note held is `..`")
    } else if text.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        format!("'{}' is not a number: it has more than one point", text)
    } else {
        format!("'{}' means nothing in a song; take it out", text)
    }
}

/// Human-readable token for error messages.
fn describe_token(t: &Token) -> String {
    match t {
        Token::Ident(s) => format!("'{}'", s),
        Token::Number(n) => format!("number {}", n),
        Token::Quantity(n, u) => format!("'{}{}'", n, u),
        Token::Note(n) => format!("note {}", n),
        Token::Size(s) => format!("`'{}`", s),
        Token::DrumHit => String::from("'x'"),
        Token::DrumAccent => String::from("'X'"),
        Token::DrumGhost(_) => String::from("'o'"),
        Token::LBrace => String::from("'{'"),
        Token::RBrace => String::from("'}'"),
        Token::Newline => String::from("end of line"),
        Token::Eof => String::from("end of file"),
        Token::LBracket => String::from("'['"),
        Token::RBracket => String::from("']'"),
        Token::LParen => String::from("'('"),
        Token::RParen => String::from("')'"),
        Token::LAngle => String::from("'<'"),
        Token::Arrow => String::from("'>'"),
        Token::Comma => String::from("','"),
        Token::Colon => String::from("':'"),
        Token::Eq => String::from("'='"),
        Token::Star => String::from("'*'"),
        Token::Slash => String::from("'/'"),
        Token::Plus => String::from("'+'"),
        Token::Question => String::from("'?'"),
        Token::Rest => String::from("'-'"),
        Token::Tie => String::from("'..'"),
        Token::Tilde => String::from("'~'"),
        Token::Repeat(n) => format!("'x{}'", n),
        // What is left are the language's own words: `Tempo` is `tempo`.
        other => format!("'{}'", format!("{:?}", other).to_lowercase()),
    }
}
