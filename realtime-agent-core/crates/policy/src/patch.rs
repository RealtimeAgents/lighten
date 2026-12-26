//! A writer's `// patch`, put into the policy: each function the patch declares at its top level
//! replaces the policy's function of that name where it stands, and a function the policy does
//! not have goes at the end, as does anything else the patch holds besides comments. A policy
//! revised step by step, a patch of one function each step, keeps its size.
//!
//! A change of a few lines need not write its function out: `// lines 41-43` and under it what
//! stands in their place, `// after 43` and under it what comes in there, by the numbers of the
//! source the writer was shown. Most of what a patch writes out is a copy, and a model takes as
//! long to copy as to think.
//!
//! The source is read here, in the core's process, without running it: a scan that knows
//! JavaScript's strings, template literals, comments and regular expressions well enough to tell
//! the braces of code from braces inside them.

use std::ops::Range;

/// `source` with `patch` put in, or why it cannot be.
pub fn apply(source: &str, patch: &str) -> Result<String, String> {
    let (functions, edits) = edits(patch)?;
    let source = edited(source, edits)?;
    Ok(replaced(&source, &functions))
}

/// Lines of the source, from 0, and what stands in their place.
struct Edit<'a> {
    lines: Range<usize>,
    text: Vec<&'a str>,
}

/// What a patch holds before the first line that names lines, and its edits.
fn edits(patch: &str) -> Result<(String, Vec<Edit<'_>>), String> {
    let mut before = Vec::new();
    let mut edits: Vec<Edit> = Vec::new();
    for line in patch.lines() {
        match place(line) {
            Some(lines) => edits.push(Edit {
                lines: lines?,
                text: Vec::new(),
            }),
            None => match edits.last_mut() {
                Some(edit) => edit.text.push(line),
                None => before.push(line),
            },
        }
    }
    Ok((before.join("\n"), edits))
}

/// The lines that `// lines 41-43`, `// line 41` or `// after 43` names; `None` for a line that is
/// none of these.
fn place(line: &str) -> Option<Result<Range<usize>, String>> {
    let words = line.trim().strip_prefix("//")?.trim().trim_end_matches(':');
    let (kind, numbers) = words.split_once(' ')?;
    let (first, last) = numbers.split_once('-').unwrap_or((numbers, numbers));
    let number = |text: &str| text.trim().parse::<usize>().ok();
    let (first, last) = (number(first)?, number(last)?);
    Some(match kind {
        "after" if first == last => Ok(first..first),
        "line" | "lines" if first >= 1 && first <= last => Ok(first - 1..last),
        "line" | "lines" => Err(format!("`{}` names no lines", line.trim())),
        _ => return None,
    })
}

fn edited(source: &str, mut edits: Vec<Edit>) -> Result<String, String> {
    let mut lines: Vec<&str> = source.lines().collect();
    edits.sort_by_key(|edit| (edit.lines.start, edit.lines.end));
    if let Some(edit) = edits.iter().find(|edit| edit.lines.end > lines.len()) {
        return Err(format!(
            "the patch names line {}, and the policy has {} lines",
            edit.lines.end,
            lines.len()
        ));
    }
    if let Some(two) = (edits.windows(2)).find(|two| two[1].lines.start < two[0].lines.end) {
        return Err(format!(
            "the patch changes line {} twice",
            two[1].lines.start + 1
        ));
    }
    // From the end back, so that the numbers of the lines before stay what they are.
    for edit in edits.into_iter().rev() {
        lines.splice(edit.lines, edit.text);
    }
    Ok(lines.join("\n"))
}

/// `source` with the functions of `patch` in the place of its own.
fn replaced(source: &str, patch: &str) -> String {
    let mut declared = functions(patch);
    // A name declared twice: the last declaration is the one that counts.
    let names: Vec<String> = declared.iter().map(|(name, _)| name.clone()).collect();
    let mut index = 0;
    declared.retain(|(name, _)| {
        index += 1;
        !names[index..].contains(name)
    });
    let mut out = source.to_string();
    let mut appended = Vec::new();
    // From the end of the source back, so that the spans not yet replaced stay where they are.
    let mut places: Vec<(Range<usize>, &str)> = Vec::new();
    for (name, span) in &declared {
        let text = &patch[span.clone()];
        match functions(source)
            .into_iter()
            .rev()
            .find(|(known, _)| known == name)
        {
            Some((_, at)) => places.push((at, text)),
            None => appended.push(text.to_string()),
        }
    }
    places.sort_by_key(|(at, _)| std::cmp::Reverse(at.start));
    for (at, text) in places {
        out.replace_range(at, text);
    }
    // What the patch holds besides its functions: kept unless it is only comments and spaces.
    let mut rest = String::new();
    let mut from = 0;
    for (_, span) in &declared {
        rest.push_str(&patch[from..span.start]);
        from = span.end;
    }
    rest.push_str(&patch[from..]);
    if has_code(&rest) {
        appended.insert(0, rest.trim().to_string());
    }
    for text in appended {
        out.push('\n');
        out.push_str(&text);
    }
    out
}

/// The functions `source` declares at its top level: each name, and the span from `function`
/// (or `async`) to its closing brace.
fn functions(source: &str) -> Vec<(String, Range<usize>)> {
    (declarations(source).into_iter())
        .filter(|declared| declared.function)
        .map(|mut declared| (declared.names.remove(0), declared.span))
        .collect()
}

/// A function, or a `const`, `let` or `var` statement, at a policy's top level.
pub(crate) struct Declared {
    /// One of a function; all that the statement declares.
    pub names: Vec<String>,
    pub span: Range<usize>,
    pub function: bool,
}

/// What `source` declares at its top level, in its order.
pub(crate) fn declarations(source: &str) -> Vec<Declared> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut depth = 0usize;
    // The last significant character and the word it ended, outside strings and comments.
    let mut last: Option<u8> = None;
    let mut word = String::new();
    let mut line_since_last = false;
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        if let Some(end) = skip(bytes, at, last, &word) {
            at = end;
            last = Some(b'x');
            word.clear();
            continue;
        }
        if c.is_ascii_whitespace() {
            line_since_last |= c == b'\n';
            at += 1;
            continue;
        }
        if is_word(c) {
            let start = at;
            while at < bytes.len() && is_word(bytes[at]) {
                at += 1;
            }
            let this = &source[start..at];
            let statement = last.is_none_or(|last| {
                matches!(last, b';' | b'}' | b'{') || (line_since_last && !continues(last))
            }) || word == "async" && this == "function";
            if depth == 0
                && this == "function"
                && statement
                && let Some((name, end)) = declaration(source, at)
            {
                let begin = if word == "async" {
                    source[..start].trim_end().len() - "async".len()
                } else {
                    start
                };
                found.push(Declared {
                    names: vec![name],
                    span: begin..end,
                    function: true,
                });
                at = end;
                last = Some(b'}');
                word.clear();
                line_since_last = false;
                continue;
            }
            if depth == 0 && statement && matches!(this, "const" | "let" | "var") {
                let (names, end) = values(source, at);
                found.push(Declared {
                    names,
                    span: start..end,
                    function: false,
                });
                at = end;
                last = Some(b';');
                word.clear();
                line_since_last = false;
                continue;
            }
            last = Some(bytes[at - 1]);
            word = this.to_string();
            line_since_last = false;
            continue;
        }
        match c {
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        last = Some(c);
        word.clear();
        line_since_last = false;
        at += 1;
    }
    found
}

/// After `const`, `let` or `var` at `at`: the names declared, and the end of the statement, its
/// `;` or the line that finishes it. A name inside a pattern (`const {a, b} = ...`) counts.
fn values(source: &str, at: usize) -> (Vec<String>, usize) {
    let bytes = source.as_bytes();
    let mut names = Vec::new();
    let mut last: Option<u8> = None;
    let mut word = String::new();
    // Before the `=` of each declarator stand its names; after it, its value.
    let mut naming = true;
    // The brackets open of a pattern.
    let mut open = 0usize;
    let mut i = at;
    let mut end = at;
    while i < bytes.len() {
        let c = bytes[i];
        if let Some(past) = skip(bytes, i, last, &word) {
            // A comment ends no value and is none.
            if !source[i..].starts_with("//") && !source[i..].starts_with("/*") {
                last = Some(b'x');
                word.clear();
                end = past;
            }
            i = past;
            continue;
        }
        let ends = c == b'\n' && open == 0 && last.is_some_and(|last| !continues(last));
        if ends && !goes_on(&source[i..]) {
            return (names, end);
        }
        match c {
            _ if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b';' => return (names, i + 1),
            b'=' => naming = false,
            b',' => naming = true,
            b'{' | b'[' if naming => open += 1,
            b'}' | b']' => open = open.saturating_sub(1),
            b'{' | b'[' | b'(' if !naming => {
                let close = match c {
                    b'{' => b'}',
                    b'[' => b']',
                    _ => b')',
                };
                i = matching(bytes, i, c, close).unwrap_or(bytes.len());
                last = Some(close);
                word.clear();
                end = i;
                continue;
            }
            _ if is_word(c) => {
                let start = i;
                while i < bytes.len() && is_word(bytes[i]) {
                    i += 1;
                }
                word = source[start..i].to_string();
                if naming {
                    names.push(word.clone());
                }
                last = Some(bytes[i - 1]);
                end = i;
                continue;
            }
            _ => {}
        }
        last = Some(c);
        word.clear();
        i += 1;
        end = i;
    }
    (names, end)
}

/// Whether the statement a line ended goes on in the next one, which begins `rest`: with an
/// operator or a dot.
fn goes_on(rest: &str) -> bool {
    let rest = rest.trim_start();
    !rest.starts_with("//")
        && !rest.starts_with("/*")
        && (rest.bytes().next()).is_some_and(|c| b".?:=,&|+-*/%<>)]}".contains(&c))
}

/// The words of a text: names, keywords and numbers.
pub(crate) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
        .filter(|word| !word.is_empty())
}

/// After `function` at `at`: the name, and the end of the declaration's body.
fn declaration(source: &str, at: usize) -> Option<(String, usize)> {
    let bytes = source.as_bytes();
    let mut i = at;
    let blank = |i: &mut usize| {
        while *i < bytes.len() && (bytes[*i].is_ascii_whitespace() || bytes[*i] == b'*') {
            *i += 1;
        }
    };
    blank(&mut i);
    let start = i;
    while i < bytes.len() && is_word(bytes[i]) {
        i += 1;
    }
    let name = source[start..i].to_string();
    if name.is_empty() {
        return None;
    }
    blank(&mut i);
    let params = matching(bytes, i, b'(', b')')?;
    let mut i = params;
    blank(&mut i);
    let body = matching(bytes, i, b'{', b'}')?;
    Some((name, body))
}

/// From the opening `open` at `at`, the index after the `close` that matches it.
fn matching(bytes: &[u8], at: usize, open: u8, close: u8) -> Option<usize> {
    if bytes.get(at) != Some(&open) {
        return None;
    }
    let mut depth = 0usize;
    let mut last: Option<u8> = None;
    let mut word = String::new();
    let mut i = at;
    while i < bytes.len() {
        if let Some(end) = skip(bytes, i, last, &word) {
            i = end;
            last = Some(b'x');
            word.clear();
            continue;
        }
        let c = bytes[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if is_word(c) {
            let start = i;
            while i < bytes.len() && is_word(bytes[i]) {
                i += 1;
            }
            word = String::from_utf8_lossy(&bytes[start..i]).into_owned();
            last = Some(bytes[i - 1]);
            continue;
        }
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
        last = Some(c);
        word.clear();
        i += 1;
    }
    None
}

/// When a string, a template literal, a comment or a regular expression starts at `at`: the
/// index after it. `last` and `word` are the significant character and word before it, which
/// tell a regular expression from a division.
fn skip(bytes: &[u8], at: usize, last: Option<u8>, word: &str) -> Option<usize> {
    let c = bytes[at];
    let next = bytes.get(at + 1).copied();
    match c {
        b'"' | b'\'' => {
            let mut i = at + 1;
            while i < bytes.len() && bytes[i] != c && bytes[i] != b'\n' {
                i += if bytes[i] == b'\\' { 2 } else { 1 };
            }
            Some((i + 1).min(bytes.len()))
        }
        b'`' => Some(template(bytes, at + 1)),
        b'/' if next == Some(b'/') => {
            let end = bytes[at..].iter().position(|&b| b == b'\n');
            Some(end.map_or(bytes.len(), |end| at + end))
        }
        b'/' if next == Some(b'*') => {
            let end = bytes[at + 2..].windows(2).position(|pair| pair == b"*/");
            Some(end.map_or(bytes.len(), |end| at + 2 + end + 2))
        }
        b'/' if regex_may_start(last, word) => {
            let mut i = at + 1;
            let mut class = false;
            while i < bytes.len() && bytes[i] != b'\n' {
                match bytes[i] {
                    b'\\' => i += 1,
                    b'[' => class = true,
                    b']' => class = false,
                    b'/' if !class => break,
                    _ => {}
                }
                i += 1;
            }
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            Some(i.min(bytes.len()))
        }
        _ => None,
    }
}

/// From inside a template literal, the index after its closing backquote; code in `${ }` is
/// scanned as code.
fn template(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'`' => return i + 1,
            b'$' if bytes.get(i + 1) == Some(&b'{') => {
                i = matching(bytes, i + 1, b'{', b'}').unwrap_or(bytes.len());
            }
            _ => i += 1,
        }
    }
    bytes.len()
}

/// A `/` after this is a regular expression, not a division.
fn regex_may_start(last: Option<u8>, word: &str) -> bool {
    const BEFORE: &[u8] = b"(,=:[!&|?{};+-*%<>~^";
    const WORDS: [&str; 10] = [
        "return", "typeof", "case", "do", "else", "in", "of", "new", "delete", "throw",
    ];
    match last {
        None => true,
        Some(last) => BEFORE.contains(&last) || WORDS.contains(&word),
    }
}

/// A line that ends with this goes on to the next one: an operator or an opening.
fn continues(last: u8) -> bool {
    b"=(,:?!&|+-*/%<>[~^.".contains(&last)
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80
}

/// Whether `text` holds anything besides comments and spaces.
fn has_code(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let comment = bytes[i] == b'/' && matches!(bytes.get(i + 1), Some(b'/' | b'*'));
        match comment.then(|| skip(bytes, i, None, "")).flatten() {
            Some(end) => i = end,
            None => return true,
        }
    }
    false
}
