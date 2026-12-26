//! The words, the apps and the kinds of files the shell's own rule goes by ([`crate::risk`]): data, not
//! code. The app's own are in `data/ask-first.json`, the words by language, with what only a PC has
//! under its name; the configuration adds to them under `safety.ask_first`, in the same shape, for a
//! language or an app that is not there.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock};

use ra_protocol::Does;
use ra_protocol::words::without_word_breaks;
use ra_words::{Wording, say};
use serde::Deserialize;
use serde_json::Value;

use crate::keyboard::System;

const FILE: &str = include_str!("../data/ask-first.json");

/// Apps, by the id a shell reports for them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Apps {
    pub chat: Vec<String>,
    pub mail: Vec<String>,
    pub browser: Vec<String>,
    pub terminal: Vec<String>,
    /// Those that show files, where the Delete key deletes them.
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Words {
    /// What sends, deletes, pays or shares: always asked about.
    pub ask: Vec<ControlName>,
    /// What changes or removes something.
    pub change: Vec<ControlName>,
    pub quit: Vec<ControlName>,
    pub close: Vec<ControlName>,
    /// With a word of `close`, all of a window and not one tab.
    pub whole_window: Vec<ControlName>,
    pub paste: Vec<ControlName>,
    /// In the name of a text field, that it is a terminal's.
    pub terminal: Vec<ControlName>,
    /// Of a button, that it sends what was written.
    pub send: Vec<ControlName>,
    /// What more of the words above say that they do, for the question about them.
    pub does: BTreeMap<Does, Vec<ControlName>>,
    /// The whole name of the field for whom a message goes to.
    pub recipient: Vec<ControlName>,
    /// How the name of the field begins that a mail is written in.
    pub letter: Vec<ControlName>,
    /// How the name begins of a page's field for writing a message, where Return sends it.
    pub message: Vec<ControlName>,
    /// The whole name of such a field, but of one in many a form too: it is taken for a chat's
    /// where the window has no other field to fill in.
    pub message_alone: Vec<ControlName>,
    /// How the names of other fields begin that begin much like these.
    pub not_message: Vec<ControlName>,
    /// In the name of a field that looks something up, as a browser's for the address: it is no
    /// part of a form.
    pub search: Vec<ControlName>,
    /// The words after which one does not count ("remove filter"). Where the verb comes last `verb_last` says it.
    pub not_before: HashMap<ControlName, Vec<ControlName>>,
    /// Those anywhere in the name with which one does not count.
    pub not_with: HashMap<ControlName, Vec<ControlName>>,
    /// Those one of which has to be there for one to count.
    pub only_with: HashMap<ControlName, Vec<ControlName>>,
    /// Of a language alone, in the file: where its verbs stand, when that is behind what they are about.
    verb_last: Option<VerbLast>,
}

/// How a language says what a button does where the verb comes last, as Japanese and Korean do: "写真を削除".
/// There a word of the lists counts where a name ends with it, whatever it is about; what only has it further
/// ahead is a thing: "削除済みの項目", "共有設定".
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VerbLast {
    /// What may follow the verb and leaves it one: "する" in "削除する".
    ends: Vec<String>,
    /// What ties it to another that is done with it, so that it counts further ahead too: "して" in
    /// "削除して続ける". But not before these: "している" is how something stands.
    joins: BTreeMap<String, Vec<String>>,
    /// Right behind these no verb counts: "未" in "未送信". One that ends with a space is a word of its own:
    /// "내 " ("my") is in "내 결제", and not in "안내 보내기".
    never_after: Vec<String>,
    /// The same for one verb. The empty text is all there is: the verb then counts alone.
    not_after: HashMap<String, Vec<String>>,
}

impl VerbLast {
    fn add(&mut self, more: Self) {
        self.ends.extend(more.ends);
        self.never_after.extend(more.never_after);
        for (join, not) in more.joins {
            self.joins.entry(join).or_default().extend(not);
        }
        for (verb, not) in more.not_after {
            self.not_after.entry(verb).or_default().extend(not);
        }
    }

    /// Whether `verb` is what `piece`, a name or a part of one, says is done.
    fn says(&self, piece: &str, verb: &ControlName) -> bool {
        let any = |of: &[String], is: &dyn Fn(&str) -> bool| of.iter().any(|one| is(one));
        // Without spaces what follows in another writing is a file's name, or keys, and no part of the word.
        let own = |c: char| match verb.unspaced {
            true => without_word_breaks(c),
            false => c.is_alphanumeric(),
        };
        let none = Vec::new();
        let not_after = self.not_after.get(&verb.plain).unwrap_or(&none);
        piece.match_indices(&verb.plain).any(|(at, _)| {
            let (before, after) = (&piece[..at], &piece[at + verb.plain.len()..]);
            let inside =
                |next: Option<char>| !verb.unspaced && next.is_some_and(char::is_alphanumeric);
            if inside(before.chars().next_back()) || inside(after.chars().next()) {
                return false;
            }
            let behind = |one: &str| match before.strip_suffix(one) {
                Some(more) if one.ends_with(' ') => more.is_empty() || more.ends_with(' '),
                Some(_) => !before.is_empty(),
                None => false,
            };
            if any(&self.never_after, &behind) || any(not_after, &behind) {
                return false;
            }
            let rest = after.trim_matches(|c: char| !c.is_alphanumeric());
            !after.chars().any(own)
                || any(&self.ends, &|end| rest == end)
                || self.joins.iter().any(|(join, not)| {
                    let next = after.strip_prefix(join.as_str());
                    next.is_some_and(|next| !any(not, &|one| next.starts_with(one)))
                })
        })
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Lists {
    apps: Apps,
    words: BTreeMap<String, Words>,
    unsaved_marks: Vec<String>,
    programs: Vec<String>,
}

#[derive(Deserialize)]
struct File {
    #[serde(flatten)]
    all: Lists,
    /// A PC's, whose apps have other ids and whose menus have some other words.
    #[serde(default)]
    windows: Lists,
    /// Those of a Linux desktop, by the classes of their windows.
    #[serde(default)]
    linux: Lists,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AskFirst {
    pub apps: Apps,
    pub words: Words,
    /// What a window's title begins or ends with while it has changes that are not saved.
    pub unsaved_marks: Vec<String>,
    /// How the names of files end that run, or put a program on the computer, when they are opened.
    pub programs: Vec<String>,
    /// The languages whose verbs come last, for the words that are added to one later.
    verb_last: BTreeMap<String, Arc<VerbLast>>,
}

static STANDARD: LazyLock<[AskFirst; 2]> = LazyLock::new(|| {
    let file: File = serde_json::from_str(FILE).expect("a test reads the file");
    let mut mac = AskFirst::default();
    mac.add(file.all);
    let mut pc = mac.clone();
    pc.add(file.windows);
    pc.add(file.linux);
    [mac, pc]
});

impl AskFirst {
    /// The app's own.
    pub fn standard(system: System) -> Self {
        let [mac, pc] = &*STANDARD;
        match system {
            System::Mac => mac,
            // A program of the one system runs on the other too, by its own name.
            System::Windows | System::Linux => pc,
        }
        .clone()
    }

    /// The app's own and what the configuration adds, or why its part is not used.
    pub fn with(system: System, added: &Value) -> Result<Self, Wording> {
        let mut lists = Self::standard(system);
        if !added.is_null() {
            let more = Lists::deserialize(added)
                .map_err(|error| say!("start.ask_first", why = error.to_string()))?;
            lists.add(more);
        }
        Ok(lists)
    }

    fn add(&mut self, more: Lists) {
        for (list, more) in [
            (&mut self.apps.chat, more.apps.chat),
            (&mut self.apps.mail, more.apps.mail),
            (&mut self.apps.browser, more.apps.browser),
            (&mut self.apps.terminal, more.apps.terminal),
            (&mut self.apps.files, more.apps.files),
            (&mut self.unsaved_marks, more.unsaved_marks),
            (&mut self.programs, more.programs),
        ] {
            list.extend(more);
        }
        let words = &mut self.words;
        for (language, more) in more.words {
            if let Some(rule) = more.verb_last {
                let known = self.verb_last.entry(language.clone()).or_default();
                Arc::make_mut(known).add(rule);
            }
            let rule = self.verb_last.get(&language);
            let verb = |word| ControlName {
                verb_last: rule.cloned(),
                ..word
            };
            for (list, more) in [
                (&mut words.ask, more.ask),
                (&mut words.change, more.change),
                (&mut words.quit, more.quit),
                (&mut words.close, more.close),
                (&mut words.paste, more.paste),
                (&mut words.send, more.send),
            ] {
                list.extend(more.into_iter().map(verb));
            }
            for (list, more) in [
                (&mut words.whole_window, more.whole_window),
                (&mut words.terminal, more.terminal),
                (&mut words.message, more.message),
                (&mut words.message_alone, more.message_alone),
                (&mut words.not_message, more.not_message),
                (&mut words.search, more.search),
                (&mut words.recipient, more.recipient),
                (&mut words.letter, more.letter),
            ] {
                list.extend(more);
            }
            for (does, more) in more.does {
                let list = words.does.entry(does).or_default();
                list.extend(more.into_iter().map(verb));
            }
            for (by, more) in [
                (&mut words.not_before, more.not_before),
                (&mut words.not_with, more.not_with),
                (&mut words.only_with, more.only_with),
            ] {
                for (word, others) in more {
                    by.entry(verb(word)).or_default().extend(others);
                }
            }
        }
    }
}

/// A control's name, or a word of the lists, as the two are compared.
#[derive(Debug, Clone, Deserialize)]
#[serde(from = "String")]
pub struct ControlName {
    pub plain: String,
    words: Vec<String>,
    unspaced: bool,
    /// The parts of a name that each say something of their own.
    pieces: Vec<String>,
    /// Of a verb in the lists, where its language has it last.
    verb_last: Option<Arc<VerbLast>>,
}

/// The same characters are a verb of Chinese and one of Japanese: they are two words.
impl PartialEq for ControlName {
    fn eq(&self, other: &Self) -> bool {
        self.plain == other.plain && self.verb_last.is_some() == other.verb_last.is_some()
    }
}

impl Eq for ControlName {}

impl Hash for ControlName {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.plain.hash(state);
        self.verb_last.is_some().hash(state);
    }
}

/// The parts of a name: "Delete: photo 1" has two, and "Send (⌘↩)" one, for what stands in brackets says more of
/// what is before them.
fn pieces(plain: &str) -> Vec<String> {
    let mut open = 0usize;
    let without_brackets: String = plain
        .chars()
        .filter(|c| match c {
            '(' | '（' => {
                open += 1;
                false
            }
            ')' | '）' => {
                open = open.saturating_sub(1);
                false
            }
            _ => open == 0,
        })
        .collect();
    let whole = match without_brackets.chars().any(char::is_alphanumeric) {
        true => without_brackets.as_str(),
        false => plain,
    };
    let ends = |c: char| ":：,，、。.;；?？!！|—–\n".contains(c);
    let all = whole.split(ends).flat_map(|part| part.split(" - "));
    let all = all.map(str::trim).filter(|part| !part.is_empty());
    all.map(String::from).collect()
}

impl From<String> for ControlName {
    fn from(name: String) -> Self {
        Self::new(&name)
    }
}

impl ControlName {
    pub fn new(name: &str) -> Self {
        let plain = name.to_lowercase().replace('’', "'").trim().to_string();
        let words = plain
            .split(|c: char| !c.is_alphanumeric() && c != '\'')
            .filter(|word| !word.is_empty())
            .map(String::from)
            .collect();
        let unspaced = plain.chars().any(without_word_breaks);
        Self {
            pieces: pieces(&plain),
            plain,
            words,
            unspaced,
            verb_last: None,
        }
    }

    /// Where `word` stands in the name, by its words. One in writing without spaces counts at the
    /// beginning only, and where the verb comes last a verb as what the name says is done ([`VerbLast`]).
    fn places(&self, word: &Self) -> Vec<usize> {
        if let Some(rule) = &word.verb_last {
            return match self.pieces.iter().any(|piece| rule.says(piece, word)) {
                true => vec![0],
                false => Vec::new(),
            };
        }
        if word.unspaced {
            return match self.plain.starts_with(&word.plain) {
                true => vec![0],
                false => Vec::new(),
            };
        }
        if word.words.is_empty() {
            return Vec::new();
        }
        self.words
            .windows(word.words.len())
            .enumerate()
            .filter(|(_, there)| *there == word.words)
            .map(|(place, _)| place)
            .collect()
    }

    /// Whether the name begins with `words` as they are written, signs and all: `message #` begins
    /// "Message #general", and no "Message subject".
    pub fn starts(&self, words: &Self) -> bool {
        let letter = |c: char| c.is_alphanumeric() && !without_word_breaks(c);
        let ends = |rest: &str| {
            let (last, next) = (words.plain.chars().next_back(), rest.chars().next());
            !(last.is_some_and(letter) && next.is_some_and(letter))
        };
        self.plain.strip_prefix(&words.plain).is_some_and(ends)
    }

    /// Whether the name is `words` and nothing more, but for the signs after it.
    pub fn is_only(&self, words: &Self) -> bool {
        self.plain.trim_end_matches(|c: char| !c.is_alphanumeric()) == words.plain
    }

    pub fn begins(&self, word: &Self) -> bool {
        self.places(word).first() == Some(&0)
    }

    pub fn mentions(&self, word: &Self) -> bool {
        match word.unspaced {
            true => self.plain.contains(&word.plain),
            false => !self.places(word).is_empty(),
        }
    }

    /// Whether a word in writing without spaces is anywhere in the name.
    pub fn holds(&self, word: &Self) -> bool {
        word.unspaced && self.mentions(word)
    }

    fn goes_on(&self, word: &Self, place: usize, next: &[Self]) -> bool {
        // What may follow a verb that comes last is said for its language as a whole.
        if word.verb_last.is_some() {
            return false;
        }
        if word.unspaced {
            let rest = Self::new(&self.plain[word.plain.len()..]);
            return next.iter().any(|next| rest.begins(next));
        }
        let rest = &self.words[place + word.words.len()..];
        next.iter()
            .any(|next| !next.words.is_empty() && rest.starts_with(&next.words))
    }

    /// The first word of `list` the name says in the meaning the list has it for, if any.
    pub fn says<'a>(&self, list: &'a [Self], lists: &Words) -> Option<&'a str> {
        let none = Vec::new();
        let others = |by: &'_ HashMap<Self, Vec<Self>>, word: &Self| by.get(word).cloned();
        let mut first: Option<(usize, &str)> = None;
        for word in list {
            let places = self.places(word);
            let with = others(&lists.not_with, word).unwrap_or_default();
            if places.is_empty() || with.iter().any(|other| self.mentions(other)) {
                continue;
            }
            if let Some(needed) = lists.only_with.get(word)
                && !needed.iter().any(|needed| self.mentions(needed))
            {
                continue;
            }
            let next = lists.not_before.get(word).unwrap_or(&none);
            let counts = |place: &&usize| !self.goes_on(word, **place, next);
            let Some(place) = places.iter().find(counts) else {
                continue;
            };
            if first.is_none_or(|(before, _)| *place < before) {
                first = Some((*place, &word.plain));
            }
        }
        first.map(|(_, word)| word)
    }
}
