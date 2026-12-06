//! `instrument` blocks: the chain of nodes an instrument is built from, the
//! nodes defined inline in it, and the parameter list every node takes.

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::format;

use crate::dsl::ast::*;
use crate::dsl::error::ParseError;
use crate::dsl::lexer::Token;

use super::Parser;

impl Parser {
    // ── Instrument ──

    pub(super) fn parse_instrument(&mut self, instruments: &mut Vec<InstrumentDef>) {
        let line = Line(self.span().line);
        let name = match self.expect_ident() {
            Some(n) => n,
            None => return,
        };
        if !self.expect(&Token::LBrace) {
            return;
        }

        self.reserved_names.clear();
        let mut inst = InstrumentDef {
            name,
            line,
            gain: None,
            analog: None,
            spread: None,
            nodes: Vec::new(),
            connections: Vec::new(),
        };

        loop {
            self.skip_newlines();
            if self.at_block_end() {
                break;
            }

            // Check for instrument-level "gain <number>" property
            if let Token::Ident(ref word) = self.peek().clone() {
                if word == "gain" {
                    let saved = self.pos;
                    self.advance();
                    if let Token::Number(_) = self.peek() {
                        inst.gain = self.expect_number();
                        continue;
                    } else {
                        self.pos = saved;
                    }
                }
            }

            // "analog 25%" (or "analog 0.25"): a setting of the instrument, as `gain`.
            if let Some(share) = self.instrument_share("analog") {
                inst.analog = share;
                continue;
            }
            if let Some(share) = self.instrument_share("spread") {
                inst.spread = share;
                continue;
            }

            // Each line inside instrument is either:
            // 1. A node declaration + chain: "osc saw(55) as osc1"
            // 2. A connection chain: "osc1 > mix > lowpass(900) > out"
            // Either can end on a node's port: "lfo(0.3, 0.2) > osc1.width"
            self.parse_instrument_line(&mut inst);
        }

        self.expect(&Token::RBrace);
        instruments.push(inst);
    }

    /// An instrument's setting written as a share, `<word> 25%` or `<word>
    /// 0.25`: `Some(Some(share))` when the line is one, `Some(None)` when it
    /// is one and what is written is not a share (the error is recorded), and
    /// `None` when the line is something else -- a node called `<word>`.
    fn instrument_share(&mut self, word: &str) -> Option<Option<f32>> {
        if !matches!(self.peek(), Token::Ident(w) if w == word) {
            return None;
        }
        let (value, percent) = match self.peek_ahead(1).clone() {
            Token::Number(n) => (n, false),
            Token::Quantity(n, u) if u == "%" => (n / 100.0, true),
            Token::Quantity(n, u) => {
                self.advance();
                let s = self.span().clone();
                self.errors.push(ParseError {
                    line: s.line,
                    col: s.col,
                    message: format!("`{word} {n}{u}`: {word} is a share, written `{word} 25%` or `{word} 0.25`"),
                });
                self.advance();
                return Some(None);
            }
            _ => return None,
        };
        self.advance();
        let s = self.span().clone();
        self.advance();
        if !(0.0..=1.0).contains(&value) {
            let shown = if percent { format!("{}%", value * 100.0) } else { format!("{value}") };
            self.errors.push(ParseError {
                line: s.line,
                col: s.col,
                message: format!("`{word} {shown}` is outside 0%..100% (0..1)"),
            });
            return Some(None);
        }
        Some(Some(value))
    }

    fn parse_instrument_line(&mut self, inst: &mut InstrumentDef) {
        // Collect a chain of nodes/references separated by >
        // Each element is either:
        //   - A reference to existing node (identifier)
        //   - An inline node definition: kind(params) as alias
        let mut chain: Vec<ChainElement> = Vec::new();
        self.skip_newlines();
        let line = Line(self.span().line);

        loop {
            self.skip_newlines();
            if self.at_block_end() || matches!(self.peek(), Token::Newline) {
                break;
            }

            let elem = self.parse_chain_element();
            // Once something flows in, a word after the node is the port it
            // lands on, whether or not such a port exists. At the head of a
            // line only a dot makes it one (`f.res > out`), which the port
            // arm below then refuses: nothing comes out of a port.
            let elem = if chain.is_empty() && !self.after_a_dot() { elem } else { self.port_after(elem) };
            let is_port = matches!(elem, ChainElement::Port(..));
            chain.push(elem);

            // A port is where a modulation lands: nothing comes out of it.
            if is_port && matches!(self.peek(), Token::Arrow) {
                let s = self.span().clone();
                self.errors.push(ParseError {
                    line: s.line,
                    col: s.col,
                    message: String::from(
                        "a port ends the chain: what goes into `a.fm` moves a knob on `a`, it is not a signal that comes out the other side",
                    ),
                });
                self.recover_to_line_end();
                break;
            }

            // Check for > (chain continues)
            self.skip_newlines();
            if matches!(self.peek(), Token::Arrow) {
                self.advance();
            } else {
                break;
            }
        }

        // Process chain: create NodeDefs and ConnectionDefs
        let mut prev_name: Option<String> = None;
        for elem in chain {
            match elem {
                ChainElement::NodeDef(mut node_def) => {
                    // If the node has no alias, generate one
                    if node_def.alias.is_none() {
                        node_def.alias = Some(format!("_anon_{}", inst.nodes.len()));
                    }
                    let name = node_def.alias.clone().unwrap();
                    inst.nodes.push(node_def);
                    if let Some(ref prev) = prev_name {
                        inst.connections.push(ConnectionDef { from: prev.clone(), to: name.clone(), port: None, line });
                    }
                    prev_name = Some(name);
                }
                ChainElement::Ref(name) => {
                    if let Some(ref prev) = prev_name {
                        inst.connections.push(ConnectionDef { from: prev.clone(), to: name.clone(), port: None, line });
                    }
                    prev_name = Some(name);
                }
                ChainElement::Port(name, port) => {
                    match prev_name {
                        Some(ref prev) => inst.connections.push(ConnectionDef {
                            from: prev.clone(),
                            to: name.clone(),
                            port: Some(port),
                            line,
                        }),
                        None => self.errors.push(ParseError {
                            line: line.0,
                            col: 1,
                            message: format!(
                                "`{}.{}` is a port, where a modulation lands; wire something into it: `lfo(0.3, 0.2) > {}.{}`",
                                name, port, name, port
                            ),
                        }),
                    }
                    prev_name = Some(name);
                }
            }
        }
    }

    /// What `elem` becomes when a word follows it on its line: `x > f.word`,
    /// or `x > f word`. That word names a port of `f`, and one `f` does not
    /// have is for the compiler to refuse with the ports `f` does have. It
    /// used to end the chain and be dropped, so `lfo > f.resonance` wired the
    /// LFO into `f` as audio without a word.
    ///
    /// Written with a space, a word that opens a node (`a > b  osc saw(55)`,
    /// or the instrument's own `gain 0.8` after a chain) or that something
    /// flows out of (`a > b  c > d`, two chains on one line) is still the
    /// next thing on the line, as it always was; with a dot it is a port.
    fn port_after(&mut self, elem: ChainElement) -> ChainElement {
        if matches!(elem, ChainElement::Port(..)) {
            return elem;
        }
        let dotted = self.after_a_dot();
        let word = match self.peek().clone() {
            Token::Ident(w) => {
                // A drum node opens one with its parentheses, and with `as`
                // too: `hat as h` is the node missing them, which the next
                // element says, not a port of the node before it. The random
                // sources open one only with their parentheses.
                let opens_a_node = is_dsp_keyword(&w)
                    || (is_drum_node(&w) && matches!(self.peek_ahead(1), Token::LParen | Token::As))
                    || (needs_parens(&w) && matches!(self.peek_ahead(1), Token::LParen));
                let known = crate::graph::node::port::from_name(&w).is_some();
                let starts_a_chain = !known && matches!(self.peek_ahead(1), Token::Arrow);
                if !dotted && (opens_a_node || starts_a_chain) {
                    return elem;
                }
                w
            }
            Token::Newline | Token::Arrow | Token::RBrace | Token::Eof if !dotted => return elem,
            other if dotted => match word_of(&other) {
                Some(w) => w,
                None => {
                    let s = self.span().clone();
                    self.errors.push(ParseError {
                        line: s.line,
                        col: s.col,
                        message: String::from("after the dot comes the name of a port: `osc1.fm`, `filt.cutoff`"),
                    });
                    self.recover_to_line_end();
                    return elem;
                }
            },
            _ => return elem,
        };
        match elem {
            ChainElement::Ref(name) => {
                self.advance();
                ChainElement::Port(name, word)
            }
            ChainElement::NodeDef(def) => {
                let s = self.span().clone();
                let name = def.alias.clone().unwrap_or_else(|| def.kind.clone());
                self.errors.push(ParseError {
                    line: s.line,
                    col: s.col,
                    message: format!(
                        "`{}.{}`: a port goes on a node that already has its name; put `{} ... as {}` on a line of its own, then wire into `{}.{}`",
                        name, word, def.kind, name, name, word
                    ),
                });
                self.recover_to_line_end();
                ChainElement::NodeDef(def)
            }
            port => port,
        }
    }

    fn parse_chain_element(&mut self) -> ChainElement {
        match self.peek().clone() {
            // Special built-in nodes
            Token::Out => {
                self.advance();
                ChainElement::Ref(String::from("out"))
            }
            Token::In => {
                self.advance();
                ChainElement::Ref(String::from("in"))
            }
            Token::Mix => {
                self.advance();
                // "mix" could be a reference or a node def (if followed by params)
                ChainElement::Ref(String::from("mix"))
            }
            Token::Master => {
                self.advance();
                ChainElement::Ref(String::from("master"))
            }

            // `pan(...)`: the word is a track's own option everywhere else,
            // so it is the node only with its parentheses.
            Token::Pan if matches!(self.peek_ahead(1), Token::LParen) => {
                self.parse_inline_node_def(String::from("pan"))
            }

            // Identifier: could be a reference to existing node, or a DSP keyword
            Token::Ident(ref word) => {
                let word = word.clone();
                // Check if this is a DSP keyword (followed by parentheses = node creation)
                // `kick` and the rest of the kit (`tom`, `hat`, `snare`,
                // `clap`) are nodes only with their parentheses: a node named
                // `kick` (`pitch_osc ... as kick`) stays a name. So are the
                // random sources, whose words a song may have used as names.
                let is_dsp_keyword =
                    is_dsp_keyword(&word) || (needs_parens(&word) && matches!(self.peek_ahead(1), Token::LParen));

                if is_dsp_keyword {
                    self.parse_inline_node_def(word)
                } else if is_drum_node(&word) && matches!(self.peek_ahead(1), Token::As) {
                    // `hat as h`: the node was meant, as `noise as n` is one.
                    // Without its parentheses the word is a name, and a name
                    // takes no `as`, which said only "got As".
                    let s = self.span().clone();
                    self.errors.push(ParseError {
                        line: s.line,
                        col: s.col,
                        message: format!(
                            "`{word} as ...`: the {word} node is written with its parentheses, `{word}() as ...`"
                        ),
                    });
                    self.parse_inline_node_def(word)
                } else {
                    // Just a reference, or a port on one: `osc1.fm` (the
                    // dot is optional, as everywhere a name has parts).
                    self.advance();
                    if let Token::Ident(ref next) = self.peek().clone() {
                        if crate::graph::node::port::from_name(next).is_some() {
                            let port = next.clone();
                            self.advance();
                            return ChainElement::Port(word, port);
                        }
                    }
                    ChainElement::Ref(word)
                }
            }

            _ => {
                let s = self.span().clone();
                // The reserved-word message is for a word being used as a
                // NAME: one an `as` took in this instrument, or one written
                // `word = ...`. Any other stray keyword is not a name, and
                // saying so sends the reader the wrong way.
                if let Some(word) = reserved_word(&s.token) {
                    let a_name = self.reserved_names.contains(&word) || matches!(self.peek_ahead(1), Token::Eq);
                    if a_name {
                        // One error for the line, not one per token of it.
                        self.errors.push(ParseError { line: s.line, col: s.col, message: reserved_message(&word) });
                        // up to the end of the line or the block's `}`
                        while !matches!(self.peek(), Token::Newline | Token::Eof | Token::RBrace) {
                            self.pos += 1;
                        }
                        return ChainElement::Ref(String::from("_error"));
                    }
                }
                let message = if matches!(s.token, Token::Pan) {
                    String::from("`pan` is a node only with its parentheses: `pan(0.3)`")
                } else {
                    format!("expected node or identifier in chain, got {:?}", s.token)
                };
                self.errors.push(ParseError { line: s.line, col: s.col, message });
                self.advance();
                ChainElement::Ref(String::from("_error"))
            }
        }
    }

    /// The name after `as`: any word that is not one the language keeps.
    fn expect_node_name(&mut self) -> Option<String> {
        self.skip_newlines();
        let s = self.span().clone();
        // `as o` and `as x` have always been taken (a name nothing uses is
        // harmless, and `expect_ident` says why); wiring to one is what the
        // error at the head of a chain is for.
        if !matches!(s.token, Token::DrumHit | Token::DrumAccent | Token::DrumGhost(_)) {
            if let Some(word) = reserved_word(&s.token) {
                self.errors.push(ParseError { line: s.line, col: s.col, message: reserved_message(&word) });
                self.advance();
                self.reserved_names.push(word.clone());
                return Some(word);
            }
        }
        let name = self.expect_ident();
        if let (Some(n), true) = (&name, reserved_word(&s.token).is_some()) {
            self.reserved_names.push(n.clone());
        }
        name
    }

    fn parse_inline_node_def(&mut self, kind: String) -> ChainElement {
        let line = Line(self.span().line);
        self.advance(); // consume the keyword

        let mut params = Vec::new();

        // Parse optional waveform argument for osc (before parentheses)
        if kind == "osc" || kind == "fixosc" || kind == "pitch_osc" {
            self.skip_newlines();
            if let Token::Ident(ref wf) = self.peek().clone() {
                if is_waveform(wf) {
                    let wf = wf.clone();
                    self.advance();
                    params.push(Param::Waveform(wf));
                }
            }
        }

        // Parse optional (params)
        if matches!(self.peek(), Token::LParen) {
            self.advance();
            self.parse_param_list_for(&mut params, &kind);
            self.expect(&Token::RParen);
        }

        // Parse optional "as alias"
        let alias = if matches!(self.peek(), Token::As) {
            self.advance();
            self.expect_node_name()
        } else {
            None
        };

        let node_def = NodeDef { kind, alias, params, line };
        ChainElement::NodeDef(node_def)
    }

    pub(super) fn parse_param_list_for(&mut self, params: &mut Vec<Param>, kind: &str) {
        let mut positional = 0usize;
        loop {
            self.skip_newlines();
            if matches!(self.peek(), Token::RParen | Token::Eof) {
                break;
            }

            // Keywords that are also option names (`mix=0.5`, `level=`)
            let keyword_name = match self.peek() {
                Token::Mix => Some("mix"),
                Token::Level => Some("level"),
                Token::Pan => Some("pan"),
                Token::Velocity => Some("velocity"),
                _ => None,
            };
            if let Some(kn) = keyword_name {
                let saved_pos = self.pos;
                self.advance();
                if matches!(self.peek(), Token::Eq) {
                    self.advance();
                    if let Some(val) = self.named_arg_value(kind, kn) {
                        params.push(Param::Named(String::from(kn), val));
                    }
                    if matches!(self.peek(), Token::Comma) {
                        self.advance();
                    }
                    continue;
                }
                self.pos = saved_pos;
            }
            // Check for named param: name=value
            if let Token::Ident(name) = self.peek().clone() {
                let saved_pos = self.pos;
                self.advance();
                if matches!(self.peek(), Token::Eq) {
                    self.advance();
                    // `shape=tri`: an lfo's shape is a word, not a number.
                    if let (true, Token::Ident(word)) = (kind == "lfo" && name == "shape", self.peek().clone()) {
                        self.advance();
                        params.push(Param::Waveform(word));
                    } else if let Some(val) = self.named_arg_value(kind, &name) {
                        params.push(Param::Named(name, val));
                    }
                } else {
                    // Not named — restore and parse as positional
                    self.pos = saved_pos;
                    let shape = kind == "lfo" && crate::primitives::lfo::LfoWaveform::from_word(&name).is_some();
                    if is_waveform(&name) || is_vowel(&name) || is_filter_mode(&name) || shape {
                        self.advance();
                        params.push(Param::Waveform(name));
                    } else {
                        let s = self.span();
                        let (l, c) = (s.line, s.col);
                        self.errors.push(ParseError {
                            line: l,
                            col: c,
                            message: format!(
                                "unexpected '{}' in arguments (use name=value, a number, or a waveform word)",
                                name
                            ),
                        });
                        self.advance();
                    }
                }
            } else if matches!(self.peek(), Token::DrumGhost(_)) {
                // `o` lexes as a ghost hit; inside arguments it is the vowel word
                self.advance();
                params.push(Param::Waveform(String::from("o")));
            } else if matches!(self.peek(), Token::DrumHit | Token::DrumAccent) {
                let s = self.span();
                let (l, c) = (s.line, s.col);
                self.errors.push(ParseError {
                    line: l,
                    col: c,
                    message: String::from(
                        "unexpected 'x' in arguments (use name=value, a number, a waveform word or a vowel)",
                    ),
                });
                self.advance();
            } else if let Token::Note(note) = self.peek().clone() {
                // `kick(A1)`, `bell(A1, 2db)`: a note where the argument is in Hz.
                if let Some(hz) = self.note_as_hz(kind, None, positional, &note) {
                    params.push(Param::Float(hz));
                }
                positional += 1;
            } else if let Token::Quantity(raw, suffix) = self.peek().clone() {
                let sp = self.span();
                let (l, c) = (sp.line, sp.col);
                self.advance();
                match self.resolve_arg_quantity(kind, None, positional, raw, &suffix) {
                    Ok(v) => params.push(Param::Float(v)),
                    Err(message) => self.errors.push(ParseError { line: l, col: c, message }),
                }
                positional += 1;
                if matches!(self.peek(), Token::Comma) {
                    self.advance();
                }
                continue;
            } else if let Token::Number(_) = self.peek() {
                positional += 1;
                // Could be a number or a rhythm division (1/4)
                let n = self.expect_number().unwrap_or(0.0);
                if matches!(self.peek(), Token::Slash) {
                    self.advance();
                    let den = self.expect_number().unwrap_or(4.0);
                    params.push(Param::RhythmDiv(n as u8, den as u8));
                } else if matches!(self.peek(), Token::Star) {
                    // Expression: n * m
                    self.advance();
                    let m = self.expect_number().unwrap_or(1.0);
                    params.push(Param::Expr(Expr::Mul(Box::new(Expr::Num(n)), Box::new(Expr::Num(m)))));
                } else {
                    params.push(Param::Float(n));
                }
            } else if matches!(self.peek(), Token::Rest) {
                // Negative number: - followed by number
                self.advance();
                if let Token::Number(n) = self.peek() {
                    let n = *n;
                    self.advance();
                    positional += 1;
                    params.push(Param::Float(-n));
                } else if let Token::Quantity(raw, suffix) = self.peek().clone() {
                    let sp = self.span();
                    let (l, c) = (sp.line, sp.col);
                    self.advance();
                    match self.resolve_arg_quantity(kind, None, positional, -raw, &suffix) {
                        Ok(v) => params.push(Param::Float(v)),
                        Err(message) => self.errors.push(ParseError { line: l, col: c, message }),
                    }
                    positional += 1;
                }
            } else {
                break;
            }

            // Optional comma
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            }
        }
    }
}

// ── Helper enums ──

enum ChainElement {
    NodeDef(NodeDef),
    Ref(String),
    /// A node and one of its modulation ports: `osc1.fm`.
    Port(String, String),
}

/// The word a token was written as, for the ones a port could be mistaken
/// for: `f.mix`, `f.level`, `f.out`.
fn word_of(token: &Token) -> Option<String> {
    let word = match token {
        Token::Ident(w) | Token::Note(w) => return Some(w.clone()),
        Token::Out => "out",
        Token::In => "in",
        Token::Mix => "mix",
        Token::Master => "master",
        Token::Level => "level",
        Token::Pan => "pan",
        Token::Velocity => "velocity",
        Token::Scale => "scale",
        Token::Swing => "swing",
        Token::Sidechain => "sidechain",
        _ => return None,
    };
    Some(String::from(word))
}

/// The drum nodes: a whole piece of the kit in one node. They are words
/// people name their own nodes by (`... as hat`), so they are nodes only when
/// written with parentheses.
pub(crate) fn is_drum_node(word: &str) -> bool {
    matches!(word, "kick" | "tom" | "hat" | "snare" | "clap")
}

/// Check if a word is a DSP keyword (node type that can be instantiated):
/// any node of the table (`crate::nodes::NODES`), by its name or an alias,
/// but for the ones that need their parentheses (see `needs_parens`). `mix`
/// is a token of its own. This was a list kept by hand, and `phaser`,
/// `vowel`, `autopan`, `autowah`, `panenv` and `capture` were missing from
/// it: the graph compiler built them and the reference listed them, and
/// inside an `instrument { }` they did not parse.
fn is_dsp_keyword(word: &str) -> bool {
    !needs_parens(word) && crate::nodes::lookup(word).is_some()
}

/// The nodes that are one only when written with their parentheses, so that
/// a node or a track named with the same word stays a name: `kick()`, and
/// `rand()`, `wander()`, `dust()`, `vel()`, `key()`. (`pan()` too, which is a word of its own:
/// a track's `pan`.)
fn needs_parens(word: &str) -> bool {
    is_drum_node(word) || matches!(word, "rand" | "wander" | "dust" | "vel" | "key")
}

/// Vowel words accepted by the `vowel` node.
fn is_vowel(word: &str) -> bool {
    matches!(word, "a" | "e" | "i" | "o" | "u")
}

/// Check if a word is a waveform name.
fn is_waveform(word: &str) -> bool {
    matches!(word, "sine" | "saw" | "square" | "triangle" | "pulse")
}

/// Filter modes, for the nodes that take one as a bare word (`autowah`).
fn is_filter_mode(word: &str) -> bool {
    matches!(word, "lowpass" | "bandpass" | "highpass" | "lp" | "bp" | "hp")
}

/// The word of a token the language keeps for itself (a block keyword, a
/// track option, a drum letter or something that reads as a note), which a
/// node cannot be named. `master`, `in`, `out` and `mix` are not here: they
/// are names in a graph already.
fn reserved_word(t: &Token) -> Option<String> {
    let w = match t {
        Token::Tempo => "tempo",
        Token::Meter => "meter",
        Token::Scale => "scale",
        Token::Bus => "bus",
        Token::Instrument => "instrument",
        Token::Module => "module",
        Token::Pattern => "pattern",
        Token::Track => "track",
        Token::Arrange => "arrange",
        Token::Scene => "scene",
        Token::Extends => "extends",
        Token::Play => "play",
        Token::Using => "using",
        Token::Velocity => "velocity",
        Token::Level => "level",
        Token::Pan => "pan",
        Token::As => "as",
        Token::Sidechain => "sidechain",
        Token::Swing => "swing",
        Token::Humanize => "humanize",
        Token::Auto => "auto",
        Token::DrumHit => "x",
        Token::DrumAccent => "X",
        Token::DrumGhost(c) => return Some(c.to_string()),
        Token::Note(n) => return Some(n.clone()),
        Token::Repeat(n) => return Some(format!("x{n}")),
        _ => return None,
    };
    Some(w.to_string())
}

fn reserved_message(word: &str) -> String {
    let suggestion = match word {
        "level" => String::from("lvl"),
        "pan" => String::from("panner"),
        w => format!("{w}_node"),
    };
    format!(
        "`{word}` is a reserved word (a keyword, a drum letter or a note name) and cannot name a node; use another name, such as `{suggestion}`"
    )
}
