//! Words in what a person reads, whatever script it is written in.

use unicode_segmentation::UnicodeSegmentation;

/// Whether `c` is of a script written without spaces between words.
pub fn without_word_breaks(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3040..=0x30FF | 0xAC00..=0xD7A3
        | 0xFF66..=0xFF9F
        // Ideographs.
        | 0x3005..=0x3007 | 0x3021..=0x3029 | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        | 0x20000..=0x3FFFF)
}

/// Whether `shown`, a question as the user saw it, has `name` in it as words of its own: "Book
/// the ticket?" does not name the button "OK".
pub fn has_as_words(shown: &str, name: &str) -> bool {
    let (shown, name) = (shown.to_lowercase(), name.to_lowercase());
    let letters: Vec<&str> = shown.graphemes(true).collect();
    let wanted: Vec<&str> = name.graphemes(true).collect();
    if wanted.is_empty() {
        return false;
    }
    let part_of_a_word = |at: usize| {
        letters[at]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() && !without_word_breaks(c))
    };
    let splits =
        |at: usize| at > 0 && at < letters.len() && part_of_a_word(at - 1) && part_of_a_word(at);
    letters
        .windows(wanted.len())
        .enumerate()
        .any(|(at, there)| there == wanted && !splits(at) && !splits(at + wanted.len()))
}

/// What stands in quotation marks in `text`, as an app writes a file's name in a sentence, in the marks
/// of whatever language.
pub fn quoted(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        loop {
            let (at, opens) = (rest.char_indices()).find(|(_, sign)| !closes(*sign).is_empty())?;
            let inside = &rest[at + opens.len_utf8()..];
            let Some((name, after)) = inside.split_once(closes(opens)) else {
                rest = inside;
                continue;
            };
            rest = after;
            return Some(name.trim());
        }
    })
}

/// The marks that end what `sign` begins; none for a sign that begins nothing.
fn closes(sign: char) -> &'static [char] {
    match sign {
        '"' => &['"'],
        '\u{201c}' => &['\u{201d}'],
        '\u{201e}' => &['\u{201c}', '\u{201d}'],
        '\u{2018}' => &['\u{2019}'],
        '\u{201a}' => &['\u{2018}', '\u{2019}'],
        '\u{ab}' => &['\u{bb}'],
        '\u{bb}' => &['\u{ab}'],
        '\u{2039}' => &['\u{203a}'],
        '\u{300c}' => &['\u{300d}'],
        '\u{300e}' => &['\u{300f}'],
        _ => &[],
    }
}
