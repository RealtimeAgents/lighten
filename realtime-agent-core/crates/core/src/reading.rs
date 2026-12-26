//! What an action names, looked for in the text read off the picture ([`crate::Config::find_text`]):
//! a game, a drawing, a remote desktop, a part of a page the system is told nothing of. The shell
//! reads the text ([`ra_protocol::Ocr`]), `locate.rs` asks for it once no control bears the name,
//! and this file compares.
//!
//! A line is what was named when it looks the same: letters that are drawn alike are one letter
//! (the skeletons of Unicode's UTS 39: `rn` and `m`, `O` and `0`, `l` and `I`), for the reading
//! takes them for each other, and case, signs and spaces count for nothing, an icon read as a
//! sign among them. How near two texts are is not asked: by any such score "Item 12" is nearer to
//! "Item 13" than "Start Game" is to the "Start Garne" that was read of it.
//!
//! What is named may be a part of a longer line, whose words can be another button's ("Reply" and
//! "Reply All"): it is taken only where the model's own point is on that line.

use ra_protocol::{OcrLine, Point, Rect};
use serde::Serialize;
use unicode_security::confusable_detection::skeleton;

use crate::locate::inside;

/// A place where the picture says what was looked for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Spot {
    /// As it was read.
    pub(crate) text: String,
    /// In the pixels of the frame that was read.
    pub(crate) rect: Rect,
    /// It is a part of a longer line.
    #[serde(skip)]
    pub(crate) part: bool,
}

/// Whether there is a word in `name` to look for.
pub(crate) fn says_something(name: &str) -> bool {
    !looks(name).is_empty()
}

/// Where `lines` say one of `names`: every line that is one of them; when none is, each part that
/// is one of the line `at` is on.
pub(crate) fn find(lines: &[OcrLine], names: &[&str], at: Point) -> Vec<Spot> {
    let looks_of = |text: &str| {
        looks(text)
            .into_iter()
            .map(|(c, _)| c)
            .collect::<Vec<char>>()
    };
    let mut names: Vec<Vec<char>> = names.iter().map(|name| looks_of(name)).collect();
    names.retain(|name| !name.is_empty());
    names.dedup();
    let whole = |line: &OcrLine| Spot {
        text: line.text.clone(),
        rect: line.rect,
        part: false,
    };
    let lines_of_it = lines
        .iter()
        .filter(|line| names.contains(&looks_of(&line.text)));
    let spots: Vec<Spot> = lines_of_it.map(whole).collect();
    if !spots.is_empty() {
        return spots;
    }
    let there = lines.iter().filter(|line| inside(&line.rect, at));
    there
        .flat_map(|line| names.iter().flat_map(|name| parts(line, name)))
        .collect()
}

/// The places in `line` that say `name`, in whole words. Where a word is, is told by how many
/// characters are before it: near enough for the middle of it to be on it.
fn parts(line: &OcrLine, name: &[char]) -> Vec<Spot> {
    let chars: Vec<char> = line.text.chars().collect();
    let looks = looks(&line.text);
    // Between two letters of one word nothing ends; Chinese has no spaces between its words.
    let joined =
        |a: usize, b: usize| chars[a].is_ascii_alphanumeric() && chars[b].is_ascii_alphanumeric();
    let ends = |k: usize| {
        let (Some((_, a)), Some((_, b))) = (k.checked_sub(1).map(|k| looks[k]), looks.get(k))
        else {
            return true;
        };
        a != *b && !(a + 1 == *b && joined(a, *b))
    };
    let each = line.rect.w / chars.len() as f64;
    (looks.windows(name.len()).enumerate())
        .filter(|(k, some)| {
            some.iter().map(|(c, _)| c).eq(name) && ends(*k) && ends(k + name.len())
        })
        .map(|(_, some)| {
            let (first, last) = (some[0].1, some[some.len() - 1].1);
            Spot {
                text: chars[first..=last].iter().collect(),
                rect: Rect {
                    x: line.rect.x + each * first as f64,
                    w: each * (last + 1 - first) as f64,
                    ..line.rect
                },
                part: true,
            }
        })
        .collect()
}

/// The letters and digits of `text` as they look, each with the place in it of the character it
/// is of.
fn looks(text: &str) -> Vec<(char, usize)> {
    let mut all = Vec::new();
    for (at, c) in text
        .chars()
        .enumerate()
        .filter(|(_, c)| c.is_alphanumeric())
    {
        let lower: String = c.to_lowercase().collect();
        let drawn: String = skeleton(&lower).flat_map(char::to_lowercase).collect();
        // A capital i is drawn as an l, and the case is not known.
        let one = |c| if c == 'i' { 'l' } else { c };
        all.extend((drawn.chars().filter(|c| c.is_alphanumeric())).map(|c| (one(c), at)));
    }
    all
}
