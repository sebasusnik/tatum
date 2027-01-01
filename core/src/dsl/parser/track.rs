//! Tracks: what a track plays and through what, its arp, and the `>` chain
//! that routes it. A track defined twice keeps what the second one leaves out.

use alloc::string::String;
use alloc::vec::Vec;
use alloc::format;

use crate::dsl::ast::*;
use crate::dsl::error::ParseError;
use crate::dsl::lexer::{tokenize, Span, Token};

use super::{Parser, describe_token, did_you_mean};

/// The words of a track's options, for suggestions.
const OPTIONS: [&str; 13] = [
    "play",
    "using",
    "level",
    "pan",
    "gate",
    "velocity",
    "delay_send",
    "reverb_send",
    "sidechain",
    "arp",
    "choke",
    "out",
    "on",
];

/// The names of the modules, instruments and tracks of a source.
fn names_in(tokens: &[Span]) -> Vec<&str> {
    let name = |i: usize| match tokens.get(i).map(|s| &s.token) {
        Some(Token::Ident(n)) => Some(n.as_str()),
        _ => None,
    };
    let said = |(i, s): (usize, &Span)| match s.token {
        Token::Module => name(i + 2),
        Token::Instrument | Token::Track => name(i + 1),
        _ => None,
    };
    tokens.iter().enumerate().filter_map(said).collect()
}

impl Parser {
    // ── Track ──

    /// A redefinition only says what it changes; everything it leaves out
    /// keeps the value the earlier definition gave it. This is the same rule a
    /// scene track already follows, and without it a step of a live set that
    /// wants to move one fader has to restate the track's whole chain -- and
    /// then it owns that chain, so a later fix to the rig never reaches it.
    /// `play`, `using` and the `out >` chain read as unset when absent.
    fn merge_track(old: &TrackDef, mut new: TrackDef) -> TrackDef {
        new.inherit_play(old);
        TrackDef {
            name: new.name,
            line: new.line,
            play: new.play,
            play_also: new.play_also,
            written: new.written,
            play_line: new.play_line,
            transforms: new.transforms,
            using_instrument: if new.using_instrument.is_empty() {
                old.using_instrument.clone()
            } else {
                new.using_instrument
            },
            routing: if new.routing.is_empty() { old.routing.clone() } else { new.routing },
            velocity: new.velocity.or(old.velocity),
            level: new.level.or(old.level),
            pan: new.pan.or(old.pan),
            gate: new.gate.or(old.gate),
            delay_send: new.delay_send.or(old.delay_send),
            reverb_send: new.reverb_send.or(old.reverb_send),
            sidechain: new.sidechain.or(old.sidechain),
            sidechain_source: new.sidechain_source.or_else(|| old.sidechain_source.clone()),
            arp: new.arp.or_else(|| old.arp.clone()),
            choke: new.choke.or_else(|| old.choke.clone()),
        }
    }

    /// One transform after `play <pattern>`, or `None` at the first word that
    /// is not one -- the track's next option. A word that looks like a
    /// misspelt transform is an error that says which one.
    pub(super) fn parse_transform(&mut self, track: &str) -> Option<Transform> {
        let Token::Ident(word) = self.peek().clone() else { return None };
        let (line, col) = {
            let at = self.span();
            (at.line, at.col)
        };
        let err = |p: &mut Self, message: String| {
            p.errors.push(ParseError { line, col, message: format!("track '{}': {}", track, message) });
        };
        let t = match word.as_str() {
            "rev" => {
                self.advance();
                Transform::Rev
            }
            "palindrome" => {
                self.advance();
                Transform::Every(2, alloc::boxed::Box::new(Transform::Rev))
            }
            "fast" | "slow" | "ply" | "iter" => {
                self.advance();
                let (lo, hi) = if word == "iter" { (2, 8) } else { (2, 4) };
                let n = self.count_after(track, &word, 2)?;
                if n < lo || n > hi {
                    err(self, format!("`{} {}`: takes {} to {}", word, n, lo, hi));
                }
                let n = n.clamp(lo, hi) as u8;
                match word.as_str() {
                    "fast" => Transform::Fast(n),
                    "slow" => Transform::Slow(n),
                    "ply" => Transform::Ply(n),
                    _ => Transform::Iter(n),
                }
            }
            "shift" => {
                self.advance();
                Transform::Shift(self.count_after(track, &word, 2)?)
            }
            "octave" => {
                self.advance();
                Transform::Octave(self.count_after(track, &word, -1)?)
            }
            "up" | "transpose" => {
                self.advance();
                let negative = matches!(self.peek(), Token::Rest);
                if negative {
                    self.advance();
                }
                let sign = if negative { -1 } else { 1 };
                match self.peek().clone() {
                    Token::Number(n) => {
                        self.advance();
                        // `transpose` counts semitones; `up` degrees unless it says `st`.
                        Transform::Up { amount: sign * n as i32, semitones: word == "transpose" }
                    }
                    Token::Quantity(n, unit) if unit == "st" => {
                        self.advance();
                        Transform::Up { amount: sign * n as i32, semitones: true }
                    }
                    _ => {
                        err(self, format!("`{}` needs a number: `up 2` is two degrees, `up 5st` five semitones", word));
                        return None;
                    }
                }
            }
            "degrade" => {
                self.advance();
                Transform::Degrade(self.fraction().unwrap_or(0.5))
            }
            "every" => {
                self.advance();
                let n = self.count_after(track, "every", 4)?;
                if n < 2 {
                    err(self, format!("`every {}`: takes 2 or more loops", n));
                }
                match self.parse_transform(track) {
                    Some(inner) => Transform::Every(n.max(2) as u32, alloc::boxed::Box::new(inner)),
                    None => {
                        err(self, format!("`every {}` needs a transform after it, like `every {} rev`", n, n));
                        return None;
                    }
                }
            }
            "sometimes" => {
                self.advance();
                let p = self.fraction().unwrap_or(0.5);
                match self.parse_transform(track) {
                    Some(inner) => Transform::Sometimes(p, alloc::boxed::Box::new(inner)),
                    None => {
                        err(self, String::from("`sometimes` needs a transform after it, like `sometimes 30% rev`"));
                        return None;
                    }
                }
            }
            other => {
                // `levl` is nearer to `level` than to any of these.
                let off = |w: &str| crate::params::levenshtein(other, w);
                let an_option = |t: &str| OPTIONS.iter().any(|o| off(o) < off(t) && off(o) < o.len());
                if let Some(close) = crate::dsl::transform_words::closest(other).filter(|t| !an_option(t)) {
                    err(self, format!("unknown transform '{}'. Did you mean '{}'?", other, close));
                    self.advance();
                    self.skip_line_of_block();
                }
                return None;
            }
        };
        if matches!(t, Transform::Every(_, ref inner) | Transform::Sometimes(_, ref inner) if matches!(**inner, Transform::Every(..) | Transform::Sometimes(..)))
        {
            err(
                self,
                String::from(
                    "`every` and `sometimes` take one plain transform after them, not another `every` or `sometimes`",
                ),
            );
        }
        Some(t)
    }

    /// The number a transform takes, `fast 2`. One that is missing is said
    /// once, and ends the line: `like` is one to show.
    fn count_after(&mut self, track: &str, word: &str, like: i32) -> Option<i32> {
        if matches!(self.peek_past_newlines(), Token::Number(_) | Token::Quantity(..) | Token::Rest) {
            return Some(self.signed_int().unwrap_or(0));
        }
        let (line, col) = (self.span().line, self.span().col);
        let message = format!("track '{}': `{}` takes a number after it, like `{} {}`", track, word, word, like);
        self.errors.push(ParseError { line, col, message });
        self.skip_line_of_block();
        None
    }

    /// An integer, with a leading `-` allowed.
    fn signed_int(&mut self) -> Option<i32> {
        let negative = matches!(self.peek(), Token::Rest);
        if negative {
            self.advance();
        }
        let n = self.expect_number()? as i32;
        Some(if negative { -n } else { n })
    }

    /// `30%` or `0.3`.
    fn fraction(&mut self) -> Option<f32> {
        match self.peek().clone() {
            Token::Quantity(n, unit) if unit == "%" => {
                self.advance();
                Some((n / 100.0).clamp(0.0, 1.0))
            }
            _ => self.expect_number().map(|n| n.clamp(0.0, 1.0)),
        }
    }

    /// A track that says nothing yet.
    fn blank_track(name: String) -> TrackDef {
        TrackDef {
            name,
            line: Line::default(),
            play: String::new(),
            play_also: Vec::new(),
            written: Vec::new(),
            play_line: Line::default(),
            transforms: Vec::new(),
            using_instrument: String::new(),
            velocity: None,
            level: None,
            pan: None,
            gate: None,
            routing: Vec::new(),
            delay_send: None,
            reverb_send: None,
            sidechain_source: None,
            sidechain: None,
            arp: None,
            choke: None,
        }
    }

    pub(super) fn parse_track(&mut self, tracks: &mut Vec<TrackDef>) {
        let line = Line(self.span().line);
        let name = match self.expect_ident() {
            Some(n) => n,
            None => return,
        };
        if !self.expect(&Token::LBrace) {
            return;
        }

        let mut track = TrackDef { line, ..Self::blank_track(name) };

        loop {
            self.skip_newlines();
            if self.at_block_end() {
                break;
            }

            self.parse_track_option(&mut track);
        }

        self.expect(&Token::RBrace);
        Self::define_track(tracks, track);
    }

    /// Whether a line that starts with a name is a track in short: `bass
    /// rolling`, `lead { 1 - 3 }`, `kick level 0.5`. A name and a `{` was a
    /// bus's chain first, and is one still unless the brace opens on notes.
    pub(super) fn short_track_next(&self) -> bool {
        match self.peek_ahead(1) {
            Token::Ident(_)
            | Token::Using
            | Token::Velocity
            | Token::Level
            | Token::Pan
            | Token::Sidechain
            | Token::Out => true,
            Token::LBrace => {
                let mut rest = self.tokens[self.pos + 2..].iter().map(|s| &s.token);
                let first = rest.by_ref().find(|t| !matches!(t, Token::Newline));
                match (first, rest.next()) {
                    (Some(Token::Ident(word)), after) => {
                        // A chain never has one of these after a word, so the
                        // word is a note with a mistake in it: `{ H4 - }`.
                        let a_step = |t: &Token| {
                            matches!(
                                t,
                                Token::Colon
                                    | Token::Rest
                                    | Token::Tie
                                    | Token::Note(_)
                                    | Token::Number(_)
                                    | Token::LBracket
                                    | Token::LAngle
                                    | Token::DrumHit
                                    | Token::DrumAccent
                                    | Token::DrumGhost(_)
                            )
                        };
                        after.is_some_and(a_step) || word == "_" || crate::dsl::chords::parse(word).is_some()
                    }
                    (Some(Token::In | Token::Arrow | Token::Out | Token::Master | Token::RBrace | Token::Eof), _) => {
                        false
                    }
                    (first, _) => first.is_some(),
                }
            }
            _ => false,
        }
    }

    /// `bass rolling octave -1 level 0.6`: `track bass { play ... }` on a line
    /// of its own. Only for an instrument or a track the song has: a name with
    /// a typo would be a new track that nobody asked for.
    pub(super) fn parse_short_track(&mut self, tracks: &mut Vec<TrackDef>) {
        let Token::Ident(name) = self.peek().clone() else { return };
        let (line, col) = (self.span().line, self.span().col);
        let names = self.names_to_play();
        if !names.contains(&name.as_str()) {
            const WORDS: [&str; 9] =
                ["tempo", "scale", "chords", "module", "instrument", "pattern", "track", "scene", "arrange"];
            let near = names
                .iter()
                .chain(WORDS.iter())
                .map(|w| (crate::params::levenshtein(&name, w), *w))
                .filter(|(d, w)| *d <= 2 && *d < w.len().min(name.len()))
                .min_by_key(|(d, _)| *d)
                .map(|(_, w)| format!(". Did you mean '{}'?", w))
                .or_else(|| {
                    // `kick four` with the `use` line still to write.
                    let kit = crate::kits::KITS
                        .iter()
                        .find(|(_, text)| names_in(&tokenize(text)).contains(&name.as_str()))?;
                    Some(format!(". The kit {} has one: put `use {}` first", kit.0, kit.0))
                })
                .unwrap_or_else(|| format!(". A new one starts with `track {} {{ ... }}`", name));
            self.errors.push(ParseError {
                line,
                col,
                message: format!(
                    "unexpected '{}' {}: no instrument or track of this song has that name, and it is not a word that starts a line{}",
                    name,
                    self.scene.as_ref().map_or_else(|| String::from("at top level"), |s| format!("in scene '{}'", s)),
                    near
                ),
            });
            self.skip_line_of_block();
            return;
        }
        self.advance();
        let mut track = TrackDef { line: Line(line), play_line: Line(line), ..Self::blank_track(name) };
        let option = matches!(self.peek(), Token::Ident(w)
            if matches!(w.as_str(), "gate" | "delay_send" | "reverb_send" | "arp" | "choke"));
        if !option && matches!(self.peek(), Token::Ident(_) | Token::LBrace) {
            self.parse_played(&mut track);
        }
        while !matches!(self.peek(), Token::Newline | Token::RBrace | Token::Eof) {
            self.parse_track_option(&mut track);
        }
        Self::define_track(tracks, track);
    }

    /// `bass` alone on a line of a scene: `track bass { }`.
    pub(super) fn lone_track_next(&self, name: &str) -> bool {
        matches!(self.peek_ahead(1), Token::Newline | Token::RBrace) && self.names_to_play().contains(&name)
    }

    /// What to say of a line that starts with the name of a track and is none:
    /// `bass` alone, or `kick X - - -`.
    pub(super) fn not_a_track_line(&self, name: &str) -> Option<String> {
        if !self.names_to_play().contains(&name) {
            return None;
        }
        Some(match self.peek_ahead(1) {
            Token::Newline | Token::Eof => {
                format!(
                    "'{}' needs something to play: a pattern's name after it, or its notes, `{} {{ ... }}`",
                    name, name
                )
            }
            Token::DrumHit
            | Token::DrumAccent
            | Token::DrumGhost(_)
            | Token::Rest
            | Token::Tie
            | Token::Tilde
            | Token::Note(_)
            | Token::Number(_)
            | Token::LBracket
            | Token::LAngle => format!("the notes of '{}' go in braces: `{} {{ ... }}`", name, name),
            _ => return None,
        })
    }

    /// The names of the file's modules, instruments and tracks, above and
    /// below.
    fn names_to_play(&self) -> Vec<&str> {
        names_in(&self.tokens)
    }

    /// One option of a track: `play ...`, `using ...`, `level 0.5`.
    fn parse_track_option(&mut self, track: &mut TrackDef) {
        match self.peek().clone() {
            Token::Play => {
                track.play_line = Line(self.span().line);
                self.advance();
                self.parse_played(track);
            }
            Token::Using => {
                self.advance();
                if let Some(inst) = self.expect_ident() {
                    track.using_instrument = inst;
                }
            }
            Token::Velocity => {
                self.advance();
                if let Some(v) = self.expect_number() {
                    track.velocity = Some(v);
                }
            }
            Token::Level => {
                self.advance();
                if let Some(v) = self.expect_number() {
                    track.level = Some(v);
                }
            }
            Token::Pan => {
                self.advance();
                // Pan can be negative (e.g., pan -0.5)
                let negative = if matches!(self.peek(), Token::Rest) {
                    self.advance();
                    true
                } else {
                    false
                };
                if let Some(v) = self.expect_number() {
                    track.pan = Some(if negative { -v } else { v });
                }
            }
            Token::Out => {
                // Parse routing chain: out > drive(0.2) > master
                self.parse_routing_chain(&mut track.routing);
            }
            Token::Ident(ref word) if word == "gate" => {
                self.advance();
                if let Some(v) = self.expect_number() {
                    track.gate = Some(v);
                }
            }
            Token::Ident(ref word) if word == "delay_send" => {
                self.advance();
                if let Some(v) = self.expect_number() {
                    track.delay_send = Some(v);
                }
            }
            Token::Ident(ref word) if word == "reverb_send" => {
                self.advance();
                if let Some(v) = self.expect_number() {
                    track.reverb_send = Some(v);
                }
            }
            // `sidechain` is a top-level keyword and also a track option.
            Token::Sidechain | Token::Ident(_)
                if matches!(self.peek(), Token::Sidechain)
                    || matches!(self.peek(), Token::Ident(ref w) if w == "sidechain") =>
            {
                self.advance();
                if let Some(v) = self.expect_number() {
                    track.sidechain = Some(v);
                }
                track.sidechain_source = self.parse_sidechain_source();
            }
            Token::Ident(ref word) if word == "arp" => {
                self.advance();
                track.arp = self.parse_arp_clause();
            }
            Token::Ident(ref word) if word == "choke" => {
                self.advance();
                track.choke = self.expect_ident();
            }
            other => {
                let sp = self.span();
                let (l, c) = (sp.line, sp.col);
                let word = if let Token::Ident(w) = &other { w.as_str() } else { "" };
                let message = if crate::dsl::transform_words::WORDS.contains(&word) || word == "palindrome" {
                    format!(
                        "track '{}': `{}` changes the pattern, so it goes right after its name, before `level` and the rest",
                        track.name, word
                    )
                } else if let Some(near) =
                    Some(did_you_mean(word, &OPTIONS)).filter(|n| !word.is_empty() && !n.is_empty())
                {
                    format!("track '{}': there is no option '{}'{}", track.name, word, near)
                } else {
                    format!(
                        "track '{}': unexpected {} (a track takes play, using, level, pan, gate, velocity, delay_send, reverb_send, sidechain, arp, choke or `out > ...`)",
                        track.name, describe_token(&other)
                    )
                };
                self.errors.push(ParseError { line: l, col: c, message });
                self.advance();
                self.skip_line_of_block();
            }
        }
    }

    /// After `play`: `riff`, or `a, b, c`, one loop of each in turn, or the notes
    /// themselves, `{ ... }`; what goes in their `_`, `on A2 C3`; then
    /// what is done to them.
    fn parse_played(&mut self, track: &mut TrackDef) {
        let mut written = Vec::new();
        let mut inline = 0;
        loop {
            self.skip_newlines();
            let pattern = if matches!(self.peek(), Token::LBrace) {
                self.advance();
                inline += 1;
                let name = PatternDef::inline_name(self.scene.as_deref(), &track.name, inline);
                let mut inlines = core::mem::take(&mut self.inline);
                self.parse_pattern_body(name.clone(), &mut inlines);
                self.inline = inlines;
                Some(name)
            } else {
                self.expect_ident()
            };
            let on = self.parse_on(&track.name);
            written.extend(pattern.map(|pattern| PlayItem { pattern, on }));
            if !matches!(self.peek(), Token::Comma) {
                break;
            }
            self.advance();
        }
        let mut names = written.iter().map(|i| i.pattern.clone());
        track.play = names.next().unwrap_or_default();
        track.play_also = names.collect();
        track.written = written;
        track.transforms.clear();
        while let Some(t) = self.parse_transform(&track.name) {
            track.transforms.push(t);
        }
    }

    /// Put a track in a list of them, on top of one of the same name.
    pub(super) fn define_track(tracks: &mut Vec<TrackDef>, track: TrackDef) {
        // A later definition of the same name REPLACES the earlier one, in
        // place. In place matters: the order of these lists is the order the
        // engine builds and mixes them, and a live swap inherits state by
        // position as well as by name, so reordering on a redefinition would
        // hand a voice's state to a different voice. This is what lets a file
        // say `use "rig.synth"` and then override three tracks, instead of
        // every step of a set carrying a copy of the whole rig.
        match tracks.iter().position(|t| t.name == track.name) {
            Some(i) => tracks[i] = Self::merge_track(&tracks[i], track),
            None => tracks.push(track),
        }
    }

    /// `arp <mode> [rate=N] [gate=F] [octaves=N]` — mode is up, down, updown or off.
    fn parse_arp_clause(&mut self) -> Option<ArpDef> {
        let mode = self.expect_ident()?;
        let mut def = ArpDef { mode, rate: None, gate: None, octaves: None };
        while let Token::Ident(key) = self.peek().clone() {
            // Only consume `ident =` pairs; a bare ident belongs to the next clause.
            let saved = self.pos;
            self.advance();
            if !matches!(self.peek(), Token::Eq) {
                self.pos = saved;
                break;
            }
            self.advance();
            let value = match self.expect_number() {
                Some(v) => v,
                None => break,
            };
            match key.as_str() {
                "rate" => def.rate = Some(value),
                "gate" => def.gate = Some(value),
                "octaves" => def.octaves = Some(value),
                other => {
                    let s = self.span();
                    let (l, c) = (s.line, s.col);
                    self.errors.push(ParseError {
                        line: l,
                        col: c,
                        message: format!("arp: unknown option '{}' (expected rate, gate, octaves)", other),
                    });
                }
            }
        }
        Some(def)
    }

    fn parse_routing_chain(&mut self, routing: &mut Vec<RoutingNode>) {
        // Consume "out"
        self.advance();

        loop {
            // A chain may wrap: `out > a(..)\n    > b(..) > master`. Only swallow
            // the newlines when a `>` really follows, so a chain that simply ends
            // still hands the newline back to the track body.
            if matches!(self.peek(), Token::Newline) && matches!(self.peek_past_newlines(), Token::Arrow) {
                self.skip_newlines();
            }
            if !matches!(self.peek(), Token::Arrow) {
                break;
            }
            self.advance(); // >
            self.skip_newlines(); // `>` at end of line, node on the next

            let kind = match self.peek().clone() {
                Token::Ident(ref name) => {
                    let n = name.clone();
                    self.advance();
                    n
                }
                Token::Master => {
                    self.advance();
                    String::from("master")
                }
                other => {
                    let s = self.span();
                    let (l, c) = (s.line, s.col);
                    self.errors.push(ParseError {
                        line: l,
                        col: c,
                        message: format!(
                            "routing: expected an effect or destination after '>', got {}",
                            describe_token(&other)
                        ),
                    });
                    break;
                }
            };

            let mut params = Vec::new();
            if matches!(self.peek(), Token::LParen) {
                self.advance();
                self.parse_param_list_for(&mut params, &kind);
                self.expect(&Token::RParen);
            }

            let label = if matches!(self.peek(), Token::As) {
                self.advance();
                self.expect_node_label()
            } else {
                None
            };

            routing.push(RoutingNode { kind, params, label });
        }
    }
}
