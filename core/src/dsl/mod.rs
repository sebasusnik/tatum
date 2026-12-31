pub mod ast;
pub mod error;
pub mod lexer;
pub mod parser;
pub mod compiler;
pub mod diff;
pub mod lint;
pub mod chords;
pub mod isolate;
pub mod transform_words;

use ast::Song;
use error::ParseResult;
use lexer::tokenize_with_dots;
use parser::Parser;

/// Parse a .synth source string into a Song AST.
pub fn parse(source: &str) -> ParseResult<Song> {
    let (tokens, dots) = tokenize_with_dots(source);
    let (tokens, dots) = crate::kits::with_kits(tokens, dots);
    let parser = Parser::new(tokens).with_dots(dots);
    parser.parse_song()
}
