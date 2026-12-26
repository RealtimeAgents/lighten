//! What the core and the process of a policy's JavaScript write to each other, over the
//! process's standard input and output: frames of a length (four bytes, little-endian), a kind
//! (one byte) and a body.

use std::io::{self, Read, Write};

/// To the process: load this policy. The body is JSON, `{tools, source, limits}`.
pub(crate) const LOAD: u8 = b'l';
/// To the process: call a function. The body is its name, a line feed, and its JSON argument.
pub(crate) const CALL: u8 = b'c';
/// To the process: the answer to its question, as JSON.
pub(crate) const ANSWER: u8 = b'a';
/// To the process: its question has no answer; the body says why.
pub(crate) const REFUSED: u8 = b'e';
/// From the process: the policy loaded (`{"ok": [the names of its functions]}`) or did not
/// (`{"error": why}`).
pub(crate) const LOADED: u8 = b'L';
/// From the process: a question of the policy's. The body is its name, a line feed, and its
/// JSON arguments.
pub(crate) const QUERY: u8 = b'Q';
/// From the process: the call is over: `{"ok": json}`, `{"thrown": message}`, `{"timeout":
/// true}` or `{"memory": true}`.
pub(crate) const RESULT: u8 = b'R';

/// The longest frame either side reads: a controls table of a large window is well under it.
pub(crate) const MOST_FRAME: usize = 16 << 20;

pub(crate) fn write_frame(out: &mut impl Write, kind: u8, body: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(body.len() + 5);
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.push(kind);
    frame.extend_from_slice(body);
    out.write_all(&frame)?;
    out.flush()
}

/// The next frame, or `None` at the end of the input.
pub(crate) fn read_frame(input: &mut impl Read) -> io::Result<Option<(u8, Vec<u8>)>> {
    let mut head = [0u8; 5];
    match input.read_exact(&mut head) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let length = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if length > MOST_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("a frame of {length} bytes"),
        ));
    }
    let mut body = vec![0u8; length];
    input.read_exact(&mut body)?;
    Ok(Some((head[4], body)))
}

/// A body of a name, a line feed and the rest.
pub(crate) fn split(body: &[u8]) -> Option<(&str, &str)> {
    std::str::from_utf8(body).ok()?.split_once('\n')
}

pub(crate) fn joined(name: &str, rest: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(name.len() + rest.len() + 1);
    body.extend_from_slice(name.as_bytes());
    body.push(b'\n');
    body.extend_from_slice(rest.as_bytes());
    body
}
