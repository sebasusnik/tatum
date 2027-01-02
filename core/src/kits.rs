//! `use techno`: sounds, figures and a mix that come with the engine, so a
//! first song is a few lines and there is no file to have. A kit is a
//! `.synth` like any other; a song writes over what it wants to change.

use alloc::vec::Vec;

use crate::dsl::lexer::{tokenize_with_dots, Dots, Span, Token};

/// Every kit by name. Songs depend on what is in one: see its first lines.
pub const KITS: &[(&str, &str)] =
    &[("techno", include_str!("kits/techno.synth")), ("psytrance", include_str!("kits/psytrance.synth"))];

pub fn named(name: &str) -> Option<&'static str> {
    KITS.iter().find(|(n, _)| *n == name).map(|(_, text)| *text)
}

/// The `use techno` lines of a source: the name, and its line and column.
/// `use "file"` is not one: whoever has the files reads those before this.
pub(crate) fn used(tokens: &[Span]) -> Vec<(&str, usize, usize)> {
    let is_use = |i: usize| matches!(&tokens[i].token, Token::Ident(w) if w == "use");
    let starts = |i: usize| i == 0 || matches!(tokens[i - 1].token, Token::Newline);
    (0..tokens.len().saturating_sub(1))
        .filter(|&i| is_use(i) && starts(i))
        .filter_map(|i| match &tokens[i + 1].token {
            Token::Ident(name) => Some((name.as_str(), tokens[i + 1].line, tokens[i + 1].col)),
            _ => None,
        })
        .collect()
}

/// `tokens` with those of its kits before them, wherever the `use` is: a kit
/// is what a song starts from, and the song has the last word. Every token of
/// a kit stands on the line of its `use`, in columns no line reaches.
pub(crate) fn with_kits(tokens: Vec<Span>, dots: Dots) -> (Vec<Span>, Dots) {
    let (mut all, mut all_dots) = (Vec::new(), Dots::default());
    for (name, line, _) in used(&tokens) {
        let Some(text) = named(name) else { continue };
        let (kit, kit_dots) = tokenize_with_dots(text);
        let col = |l: usize, c: usize| l * 1000 + c;
        all.extend(kit.into_iter().filter(|s| !matches!(s.token, Token::Eof)).map(|s| Span {
            col: col(s.line, s.col),
            line,
            ..s
        }));
        all_dots.lone.extend(kit_dots.lone.iter().map(|&(l, c)| (line, col(l, c))));
        all_dots.strays.extend(kit_dots.strays.into_iter().map(|(l, c, s)| (line, col(l, c), s)));
        all_dots.decimals.extend(kit_dots.decimals.iter().map(|&(l, c, n)| (line, col(l, c), n)));
    }
    if all.is_empty() {
        return (tokens, dots);
    }
    all.extend(tokens);
    all_dots.lone.extend(dots.lone);
    all_dots.strays.extend(dots.strays);
    all_dots.decimals.extend(dots.decimals);
    // Looked up by place.
    all_dots.decimals.sort_unstable();
    (all, all_dots)
}
