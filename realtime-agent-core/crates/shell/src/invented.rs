//! What a speech model writes down where nobody spoke: thanks for watching, a mark for music.
//! The Mac's `InventedText.swift`.

use std::collections::BTreeMap;

/// By language. Data, one file for all shells.
const PHRASES: &str = include_str!("../data/invented-text.json");

/// Whether nothing of `text` was said; `more` are the user's own such phrases (`voice.invented`).
pub fn is_invented(text: &str, more: &[String]) -> bool {
    let words = without_marks(text);
    if !words.chars().any(char::is_alphanumeric) {
        return true;
    }
    let said = plain(&words);
    let all: BTreeMap<String, Vec<String>> =
        serde_json::from_str(PHRASES).expect("a test reads the file");
    let mut all = all.values().flatten().chain(more);
    all.any(|phrase| plain(phrase) == said)
}

/// Without `[Music]`, `(applause)`, `*laughs*` and notes.
fn without_marks(text: &str) -> String {
    let close = |open: char| match open {
        '[' => Some(']'),
        '(' => Some(')'),
        '（' => Some('）'),
        '【' => Some('】'),
        '*' => Some('*'),
        _ => None,
    };
    let mut rest = text;
    let mut words = String::new();
    while let Some(letter) = rest.chars().next() {
        let after = &rest[letter.len_utf8()..];
        let end = close(letter).and_then(|close| Some((after.find(close)?, close.len_utf8())));
        rest = match end {
            Some((end, close)) => &after[end + close..],
            None => after,
        };
        words.push(match end {
            Some(_) => ' ',
            None => letter,
        });
    }
    words
}

fn plain(text: &str) -> String {
    let letters = text.chars().filter(|letter| letter.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}
