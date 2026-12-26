//! The line with which a model reads the text of a whole page, where the shell can give it
//! ([`ra_protocol::Capability::PageText`]).

use crate::ParseError;
use crate::goals::first_word;

/// The line, as the instructions state it to a model on such a shell.
pub const GRAMMAR: &str = "\
  read N               the text of the whole page in front, also what is scrolled out of sight, part N of it (1 when left out): quicker and surer than scrolling through a long page; it comes with the next request, so write it in a reply without actions";

/// Which part a line asks for ([`crate::Family::Page`]), from 1.
pub fn parse(line: &str) -> Result<usize, ParseError> {
    match first_word(line).1 {
        "" => Ok(1),
        part => match part.parse() {
            Ok(part @ 1..) => Ok(part),
            _ => Err(ParseError(
                "write: read, or read 2 for the second part".into(),
            )),
        },
    }
}
