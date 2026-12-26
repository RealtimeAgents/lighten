//! The words for the kinds of controls. A model names what it acts on as a person does, "the Search
//! box" or "发送按钮", and the kind it ends with narrows the controls the name is looked for among
//! (`locate.rs`).
//!
//! The app's own are `control-words.json` beside this file, by language; the configuration's
//! `session.control_words`, in the same shape, adds to them.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use ra_protocol::ElementRole;
use ra_protocol::words::without_word_breaks;
use serde::{Deserialize, Serialize};

/// Those of one language, which is there for whoever reads the file: a name is looked at with the
/// words of all.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ControlWords {
    /// What may stand before a name and is no part of it: "the", "l'".
    pub articles: Vec<String>,
    pub kinds: Vec<Kind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "Written")]
pub struct Kind {
    /// In small letters.
    pub words: Vec<String>,
    /// The controls they mean. A box is any that text is typed into.
    pub roles: Vec<ElementRole>,
    /// What the words say the control is for, which stays in its name: "search" of "search box".
    /// Empty where they say the kind alone.
    pub keeps: String,
}

/// A kind as the file and the configuration have it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    words: Vec<String>,
    roles: Vec<ElementRole>,
    #[serde(default)]
    keeps: String,
}

impl TryFrom<Written> for Kind {
    type Error = String;

    fn try_from(written: Written) -> Result<Self, String> {
        let small = |word: &String| word.trim().to_lowercase();
        let words: Vec<String> = written.words.iter().map(small).collect();
        if written.roles.is_empty() || words.iter().any(String::is_empty) {
            return Err(format!(
                "control words {words:?}: a kind needs its words and at least one role"
            ));
        }
        Ok(Self {
            words,
            roles: written.roles,
            keeps: small(&written.keeps),
        })
    }
}

/// The app's own.
fn standard() -> &'static BTreeMap<String, ControlWords> {
    static STANDARD: LazyLock<BTreeMap<String, ControlWords>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("control-words.json")).expect("a test reads the file")
    });
    &STANDARD
}

/// `name` without its article and the kind it ends with, and that kind's controls: "the Search box"
/// is "search" among the text controls, "搜索框" is "搜索" among them, "Create" any control called
/// so. The longest kind counts, so that "check box" is not a "box"; of two alike the one of `own`,
/// the configuration's (`session.control_words`).
pub fn described<'a>(
    name: &str,
    own: &'a BTreeMap<String, ControlWords>,
) -> (String, Option<&'a [ElementRole]>) {
    let lower = name.trim().to_lowercase();
    let all = || standard().values().chain(own.values());
    let mut articles = all().flat_map(|words| &words.articles);
    let name = articles
        .find_map(|article| after(article, &lower))
        .unwrap_or(&lower);
    let kinds = all().flat_map(|words| &words.kinds);
    let fits = kinds.flat_map(|kind| {
        let words = kind.words.iter();
        words.filter_map(move |word| Some((word.len(), before(word, name)?, kind)))
    });
    // The last of those as long: the configuration's come after the app's.
    let Some((_, rest, kind)) = fits.max_by_key(|(length, ..)| *length) else {
        return (name.to_string(), None);
    };
    let parts = [rest, &kind.keeps].into_iter();
    let words: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    (words.join(" "), Some(&kind.roles))
}

/// What follows `article` in `name`. One that ends in a letter is a word of its own; "l'" is not.
fn after<'a>(article: &str, name: &'a str) -> Option<&'a str> {
    let rest = name.strip_prefix(&article.to_lowercase())?;
    let apart = rest.starts_with(' ') || !article.ends_with(char::is_alphanumeric);
    apart.then(|| rest.trim())
}

/// What stands before `kind` at the end of `name`. In a script with spaces between its words it is a
/// word of its own: "Inbox" is no box.
fn before<'a>(kind: &str, name: &'a str) -> Option<&'a str> {
    let rest = name.strip_suffix(kind)?;
    let apart = rest.is_empty() || rest.ends_with(' ') || kind.starts_with(without_word_breaks);
    apart.then(|| rest.trim())
}
