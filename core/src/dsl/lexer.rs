extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;

/// Suffixes the lexer will attach to a number. The parser decides whether the
/// suffix makes sense for the parameter it lands on.
pub const UNIT_SUFFIXES: &[&str] = &["hz", "khz", "ms", "s", "sec", "st", "deg", "x", "db", "%"];

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    // Keywords
    Tempo,
    Meter,
    Scale,
    Bus,
    Instrument,
    Module,
    Pattern,
    Track,
    Master,
    Arrange,
    Scene,
    Extends,
    Play,
    Using,
    Velocity,
    Level,
    Pan,
    As,
    In,
    Out,
    Mix,
    Sidechain,
    Swing,
    Humanize,
    Auto,

    // Literals
    Ident(String), // bass, osc1, etc
    Number(f32),   // 120, 0.01, 55
    /// A number written with a unit: `800hz`, `20ms`, `-12st`, `6db`, `80%`.
    /// The suffix is kept as written; the parser resolves it against the
    /// parameter it belongs to, because the same number means different things
    /// on a cutoff and on a gain.
    Quantity(f32, String),
    Note(String), // A1, C#4, G0
    /// `'9` after a degree: the chord on it. The word as written, `9`, `m9`.
    Size(String),
    DrumHit,         // x  (normal velocity 0.8)
    DrumAccent,      // X  (accent velocity 1.0)
    DrumGhost(char), // o or g  (ghost note velocity 0.35)
    Rest,            // -
    /// `<` opens a subdivision group: `<B4 C#5 D5>` splits one step into
    /// three. The closing `>` lexes as Arrow, which never appears inside a
    /// pattern body, so there is no ambiguity with a routing chain.
    LAngle,
    Tilde, // ~  (slide into this note)
    Tie,   // ..

    // Operators
    Arrow,    // >
    Eq,       // =
    Star,     // *
    Slash,    // /
    Plus,     // +
    Question, // ?  (probability modifier for drum hits)

    // Delimiters
    LBrace,   // {
    RBrace,   // }
    LBracket, // [
    RBracket, // ]
    LParen,   // (
    RParen,   // )
    Comma,    // ,
    Colon,    // :

    // Special
    Repeat(u32), // x2, x4
    Newline,

    Eof,
}

#[derive(Debug, Clone)]
pub struct Span {
    pub token: Token,
    pub line: usize,
    pub col: usize,
}

/// Tokenize source text into a stream of tokens.
pub fn tokenize(source: &str) -> Vec<Span> {
    tokenize_with_dots(source).0
}

/// What the dots of the source said and the tokens do not.
#[derive(Debug, Clone, Default)]
pub struct Dots {
    /// Where each lone `.` stood (line, column). A dot joins the parts of a
    /// name and makes no token, so `a.b` and `a b` read the same; an
    /// instrument's chain looks here to tell `f.gain`, a port that does not
    /// exist, from `f` followed by a `gain` node.
    pub lone: Vec<(usize, usize)>,
    /// Each number with other than one digit after its point: line, column
    /// and how many. As numbers `1.1` and `1.10` are one, and as degrees of
    /// the scale they are not. In the order of the source.
    pub decimals: Vec<(usize, usize, usize)>,
    /// What no token could be made of: `;`, `1.2.4`. Line, column and the
    /// text. The parser says so; left out in silence, the notes around it
    /// would play as if it had never been written.
    pub strays: Vec<(usize, usize, String)>,
}

/// The tokens, and what the dots said.
pub fn tokenize_with_dots(source: &str) -> (Vec<Span>, Dots) {
    let mut dots = Dots::default();
    let mut tokens = Vec::new();
    let mut line = 1usize;
    let mut col = 1usize;
    let chars: Vec<char> = source.chars().collect();
    let len = chars.len();
    let mut i = 0;

    while i < len {
        let ch = chars[i];

        // Skip whitespace (except newlines)
        if ch == ' ' || ch == '\t' || ch == '\r' {
            i += 1;
            col += 1;
            continue;
        }

        // Newline
        if ch == '\n' {
            tokens.push(Span { token: Token::Newline, line, col });
            line += 1;
            col = 1;
            i += 1;
            continue;
        }

        // Comment: # to end of line
        if ch == '#' {
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }

        let start_col = col;

        // Two-char tokens
        if ch == '.' && i + 1 < len && chars[i + 1] == '.' {
            tokens.push(Span { token: Token::Tie, line, col: start_col });
            i += 2;
            col += 2;
            continue;
        }

        // Single-char tokens
        match ch {
            '<' => {
                tokens.push(Span { token: Token::LAngle, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '>' => {
                tokens.push(Span { token: Token::Arrow, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '=' => {
                tokens.push(Span { token: Token::Eq, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '*' => {
                tokens.push(Span { token: Token::Star, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '/' => {
                tokens.push(Span { token: Token::Slash, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '+' => {
                tokens.push(Span { token: Token::Plus, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '?' => {
                tokens.push(Span { token: Token::Question, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '{' => {
                tokens.push(Span { token: Token::LBrace, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '}' => {
                tokens.push(Span { token: Token::RBrace, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '[' => {
                tokens.push(Span { token: Token::LBracket, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            ']' => {
                tokens.push(Span { token: Token::RBracket, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '(' => {
                tokens.push(Span { token: Token::LParen, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            ')' => {
                tokens.push(Span { token: Token::RParen, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            ',' => {
                tokens.push(Span { token: Token::Comma, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            ':' => {
                tokens.push(Span { token: Token::Colon, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '-' => {
                tokens.push(Span { token: Token::Rest, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            '~' => {
                tokens.push(Span { token: Token::Tilde, line, col: start_col });
                i += 1;
                col += 1;
                continue;
            }
            _ => {}
        }

        // Number (including negative after context, and decimals)
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < len && chars[i + 1].is_ascii_digit()) {
            let start = i;
            // A `.` followed by another is a range or a tie (`0.1..0.6`), not
            // part of the number: read as one, the whole run failed to parse
            // and was dropped without a word.
            while i < len && (chars[i].is_ascii_digit() || (chars[i] == '.' && chars.get(i + 1) != Some(&'.'))) {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            // A unit suffix written against the number: `800hz`, `20ms`, `80%`.
            // Anything else stays a plain number, so note degrees and repeats
            // are untouched.
            let suffix_start = i;
            if i < len && chars[i] == '%' {
                i += 1;
            } else {
                while i < len && chars[i].is_ascii_alphabetic() {
                    i += 1;
                }
            }
            let suffix: String = chars[suffix_start..i].iter().collect::<String>().to_ascii_lowercase();
            if !suffix.is_empty() && !UNIT_SUFFIXES.contains(&suffix.as_str()) {
                // Not a unit: leave those characters for the identifier scanner.
                i = suffix_start;
            }
            let suffix: String = chars[suffix_start..i].iter().collect::<String>().to_ascii_lowercase();
            if let Ok(n) = s.parse::<f32>() {
                let decimals = s.split_once('.').map_or(0, |(_, d)| d.len());
                if decimals != 1 {
                    dots.decimals.push((line, start_col, decimals));
                }
                let token = if suffix.is_empty() { Token::Number(n) } else { Token::Quantity(n, suffix) };
                tokens.push(Span { token, line, col: start_col });
            } else {
                dots.strays.push((line, start_col, s));
            }
            col += i - start;
            continue;
        }

        // Identifier or keyword or note name
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < len && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '#') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let word_len = word.len();

            // Check for repeat pattern: x followed by digits (but only standalone "x2", "x4", etc)
            if word.starts_with('x') && word.len() > 1 && word[1..].chars().all(|c| c.is_ascii_digit()) {
                if let Ok(n) = word[1..].parse::<u32>() {
                    tokens.push(Span { token: Token::Repeat(n), line, col: start_col });
                    col += word_len;
                    continue;
                }
            }

            // Check for drum hit: standalone "x", accent "X", ghost "o"
            if word == "x" {
                tokens.push(Span { token: Token::DrumHit, line, col: start_col });
                col += word_len;
                continue;
            }
            if word == "X" {
                tokens.push(Span { token: Token::DrumAccent, line, col: start_col });
                col += word_len;
                continue;
            }
            if word == "o" || word == "g" {
                tokens.push(Span {
                    token: Token::DrumGhost(if word == "g" { 'g' } else { 'o' }),
                    line,
                    col: start_col,
                });
                col += word_len;
                continue;
            }

            // Check for note name: letter (A-G) + optional # + digit
            if is_note_name(&word) {
                tokens.push(Span { token: Token::Note(word), line, col: start_col });
                col += word_len;
                continue;
            }

            // Keywords
            let tok = match word.as_str() {
                "tempo" => Token::Tempo,
                "meter" => Token::Meter,
                "scale" => Token::Scale,
                "bus" => Token::Bus,
                "instrument" => Token::Instrument,
                "module" => Token::Module,
                "pattern" => Token::Pattern,
                "track" => Token::Track,
                "master" => Token::Master,
                "arrange" => Token::Arrange,
                "scene" => Token::Scene,
                "extends" => Token::Extends,
                "play" => Token::Play,
                "using" => Token::Using,
                "velocity" => Token::Velocity,
                "level" => Token::Level,
                "pan" => Token::Pan,
                "as" => Token::As,
                "in" => Token::In,
                "out" => Token::Out,
                "mix" => Token::Mix,
                "sidechain" => Token::Sidechain,
                "swing" => Token::Swing,
                "humanize" => Token::Humanize,
                "auto" => Token::Auto,
                "groove" => Token::Ident(word), // groove is parsed as ident, handled in parser
                _ => Token::Ident(word),
            };

            tokens.push(Span { token: tok, line, col: start_col });
            col += word_len;
            continue;
        }

        // A phone's keyboard puts the curly one in place of the straight.
        if matches!(ch, '\'' | '\u{2018}' | '\u{2019}') {
            let start = i + 1;
            i = start;
            while i < len && chars[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let word = chars[start..i].iter().collect();
            tokens.push(Span { token: Token::Size(word), line, col: start_col });
            col += i + 1 - start;
            continue;
        }

        if ch == '.' {
            dots.lone.push((line, col));
            // It joins the two halves of a name, `f.gain`, and nothing else.
            let part = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
            // `{...}` and `{_...}` are how a line shows notes written in place
            // (`TrackDef::play_words`), and it reads them back.
            let shown = chars.get(i + 1) == Some(&'}')
                && (chars[..i].ends_with(&['{', '.', '.']) || chars[..i].ends_with(&['_', '.', '.']));
            if !shown && (!part(i.checked_sub(1).and_then(|b| chars.get(b))) || !part(chars.get(i + 1))) {
                dots.strays.push((line, col, String::from(ch)));
            }
        } else if !passes_unsaid(ch) {
            dots.strays.push((line, col, String::from(ch)));
        }
        i += 1;
        col += 1;
    }

    tokens.push(Span { token: Token::Eof, line, col });
    (tokens, dots)
}

/// Spaces an editor or a web page puts in, and `|`, which reads as a bar line
/// between notes: nothing is lost by going past them.
fn passes_unsaid(ch: char) -> bool {
    ch == '|' || ch.is_whitespace() || matches!(ch, '\u{feff}' | '\u{200b}' | '\u{200c}' | '\u{200d}')
}

/// Check if a word looks like a note name: A-G, optional #/b, followed by a digit.
fn is_note_name(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return false;
    }

    // First char must be A-G
    let first = chars[0].to_ascii_uppercase();
    if !('A'..='G').contains(&first) {
        return false;
    }

    let mut i = 1;
    // Optional # or b
    if i < chars.len() && (chars[i] == '#' || chars[i] == 'b') {
        i += 1;
    }
    // Must have at least one digit
    if i >= chars.len() {
        return false;
    }
    // Remaining chars must all be digits
    chars[i..].iter().all(|c| c.is_ascii_digit())
}
