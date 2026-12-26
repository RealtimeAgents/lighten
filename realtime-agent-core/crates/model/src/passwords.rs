//! A password typed for the user is in no file a session writes: not in its records, not in its
//! saved requests. In its place stands how long it was. Only the shell knows for certain where a
//! typed text went, and says so once it is typed ([`ra_protocol::Way::passwords`]). Until then a
//! text that may go into a password field is hidden too, and what was written meanwhile is written
//! once more when the shell has said what it was.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use ra_commands::{Command, ParseError, Points, Space};
use ra_protocol::Action;
use serde_json::Value;

/// One of fewer characters is a part of too many other things (`1234`, an order's number): it
/// is left where numbers are numbers, in the commands that are no text and in what the screen shows.
const ANYWHERE: usize = 6;
/// One of fewer is left in sentences too ("a"), and hidden only where a text is typed.
const IN_SENTENCES: usize = 3;

/// The strings under these keys are words and names of ours, which whoever reads the files goes by.
const OURS: &[&str] = &[
    "agent", "by", "event", "id", "kind", "model", "role", "state", "status", "stopped", "type",
];
/// What the screen shows is under these.
const SCREEN: &[&str] = &["control", "elements", "frontmost"];

/// The passwords typed in a session, for all that writes its files.
#[derive(Clone, Default)]
pub struct Passwords(Arc<Mutex<Known>>);

#[derive(Default)]
struct Known {
    passwords: BTreeSet<String>,
    /// What may have been one: nobody said where it went.
    unsure: BTreeSet<String>,
    /// How many were ever in either.
    ever: usize,
    /// The texts that may turn out to have passwords in them.
    open: Vec<String>,
    /// What the last texts put into one password field, one after the other; `None` once a text
    /// ended elsewhere.
    begun: Option<String>,
    /// What to hide now, `None` while there is nothing.
    now: Option<Arc<Hides>>,
    /// The files the calls to models are kept in, each whole if it was written while a text was open.
    calls: Vec<(PathBuf, Option<Value>)>,
}

impl std::fmt::Debug for Passwords {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Passwords")
    }
}

impl Passwords {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().expect("no holder panics")
    }

    /// `text` is about to be typed, or a model wrote that it is to be, where a password field is
    /// about: it is hidden until it [`settled`](Self::settled).
    pub fn may_be(&self, text: &str) {
        let mut known = self.known();
        if !known.open.iter().any(|open| open == text) {
            known.open.push(text.to_string());
            known.changed();
        }
    }

    /// A model wrote `commands` where a password field is about: so may be the texts they type.
    pub fn may_be_in(&self, commands: &str) {
        for line in commands.lines().flat_map(ra_commands::lines_of) {
            if let Ok(Some(Command::Act(Action::Type { text }))) = read(&line) {
                self.may_be(&text);
            }
        }
    }

    /// What became of `text`: the pieces of it that went into a password field are hidden from now
    /// on, and the rest is no longer. When nobody says where it went, one that may have been a
    /// password stays hidden. Returns whether anything is hidden now, or shown, that was not.
    pub fn settled(&self, text: &str, passwords: Option<&[[u32; 2]]>) -> bool {
        let mut known = self.known();
        let open = known.open.len();
        known.open.retain(|open| open != text);
        let was_open = known.open.len() < open;
        match passwords {
            Some(pieces) => known.typed(text, pieces),
            None if was_open => known.is_unsure_of(text),
            None => return false,
        }
        known.changed();
        true
    }

    /// Nothing more is heard of the texts that are open: they stay hidden. Returns whether there
    /// was any.
    pub fn over(&self) -> bool {
        let mut known = self.known();
        let open = std::mem::take(&mut known.open);
        for text in &open {
            known.is_unsure_of(text);
        }
        if !open.is_empty() {
            known.changed();
        }
        !open.is_empty()
    }

    /// What to hide now, `None` while there is nothing.
    pub fn now(&self) -> Option<Arc<Hides>> {
        self.known().now.clone()
    }

    /// `text` as it may be shown.
    pub fn without<'a>(&self, text: &'a str) -> Cow<'a, str> {
        self.now().map_or(Cow::Borrowed(text), |now| now.text(text))
    }

    /// Writes a call to a model to its file.
    pub(crate) fn keep(&self, path: PathBuf, call: Value) -> std::io::Result<()> {
        loop {
            let hides = self.now();
            match &hides {
                None => write(&path, &call)?,
                Some(hides) => write(&path, &hides.call(call.clone()))?,
            }
            let mut known = self.known();
            // A password that was typed meanwhile is to be hidden in it too.
            if known.now.as_ref().map(Arc::as_ptr) == hides.as_ref().map(Arc::as_ptr) {
                let whole = (!known.open.is_empty()).then_some(call);
                known.calls.push((path, whole));
                return Ok(());
            }
        }
    }

    /// Writes the files of the calls again in which something is to be hidden now, or shown, that
    /// was not.
    pub fn calls_again(&self) {
        let (hides, calls) = {
            let mut known = self.known();
            let calls = known.calls.clone();
            if known.open.is_empty() {
                known.calls.iter_mut().for_each(|(_, whole)| *whole = None);
            }
            (known.now.clone(), calls)
        };
        for (path, whole) in calls {
            // A file somebody took away needs nothing hidden.
            let Ok(written) = std::fs::read_to_string(&path) else {
                continue;
            };
            let are_in = |hides: &Arc<Hides>| hides.are_in(&written);
            let call: Value = match whole {
                Some(call) => call,
                None if hides.as_ref().is_some_and(are_in) => {
                    serde_json::from_str(&written).expect("we wrote it")
                }
                None => continue,
            };
            let call = hides.iter().fold(call, |call, hides| hides.call(call));
            let mut new = path.clone().into_os_string();
            new.push(".new");
            let new = PathBuf::from(new);
            // One that cannot be written stays as it is, as one that could not be at first.
            let _ = write(&new, &call).and_then(|()| std::fs::rename(&new, &path));
        }
    }
}

fn write(path: &Path, call: &Value) -> std::io::Result<()> {
    std::fs::write(path, serde_json::to_vec_pretty(call).expect("plain JSON"))
}

/// The pieces of a typed text: a Tab or a line end may take the keyboard to another field.
fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split(['\t', '\n']).filter(|piece| !piece.is_empty())
}

impl Known {
    fn is_unsure_of(&mut self, text: &str) {
        for piece in pieces(text) {
            self.ever += usize::from(self.unsure.insert(piece.to_string()));
        }
    }

    fn typed(&mut self, text: &str, passwords: &[[u32; 2]]) {
        // Where it went is known now, of the rest too.
        for piece in pieces(text) {
            self.unsure.remove(piece);
        }
        let characters: Vec<char> = text.chars().collect();
        let mut begun = self.begun.take();
        for [from, to] in passwords.iter().map(|piece| piece.map(|at| at as usize)) {
            let to = to.min(characters.len());
            let piece: String = characters[from.min(to)..to].iter().collect();
            // One typed in several goes is the password as a whole.
            let before = begun.take().filter(|_| from == 0).unwrap_or_default();
            let whole = before + &piece;
            for password in [&piece, &whole] {
                self.ever += usize::from(self.passwords.insert(password.clone()));
            }
            begun = (to == characters.len()).then_some(whole);
        }
        self.begun = begun.filter(|_| !passwords.is_empty());
    }

    fn changed(&mut self) {
        let open = self.open.iter().flat_map(|text| pieces(text));
        let known = self
            .passwords
            .iter()
            .chain(&self.unsure)
            .map(String::as_str);
        let all: BTreeSet<&str> = known.chain(open).collect();
        self.now = (!all.is_empty()).then(|| {
            Arc::new(Hides {
                forms: Form::of(&all),
                ever: self.ever,
                open: !self.open.is_empty(),
            })
        });
    }
}

/// What to hide, at one moment.
pub struct Hides {
    /// The longest first: a password may be a part of another.
    forms: Vec<Form>,
    /// How many there have been in the session, without the texts that are open.
    pub ever: usize,
    /// There are texts among them that may turn out to be none.
    pub open: bool,
}

/// A password as it may stand in a file, with what stands there instead.
struct Form {
    text: String,
    instead: String,
    /// How many characters the password has.
    length: usize,
    /// It is all digits.
    number: bool,
}

/// What a line is, as far as a short password in it goes.
#[derive(Clone, Copy, PartialEq)]
enum Line {
    /// It types a text.
    Types,
    /// Another command: the numbers in it are places and times.
    Numbers,
    Sentence,
}

impl Hides {
    /// Whether any stands in `text`, which may be a line of JSON.
    pub fn are_in(&self, text: &str) -> bool {
        self.forms.iter().any(|form| text.contains(&form.text))
    }

    /// `text` without them.
    pub fn text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        self.without(text, false, false)
    }

    /// Hides them in every string of a record that is not a word of ours.
    pub fn record(&self, record: &mut Value) {
        self.within(record, "", (false, false));
    }

    /// A call as it may be kept.
    fn call(&self, mut call: Value) -> Value {
        if let Some(chunks) = call["response"]["chunks"].as_array_mut() {
            crate::archive::hide_in_pieces(chunks, |text| self.places(text, false, false));
        }
        self.record(&mut call);
        call
    }

    /// `screen`: it is what the screen shows; `typed`: it is what an action types.
    fn within(&self, value: &mut Value, key: &str, (screen, typed): (bool, bool)) {
        match value {
            Value::String(_) if OURS.contains(&key) || key.ends_with("_id") => {}
            Value::String(text) => {
                if let Cow::Owned(hidden) = self.without(text, screen, typed) {
                    *text = hidden;
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.within(item, key, (screen, typed));
                }
            }
            Value::Object(map) => {
                let types = map.get("kind").is_some_and(|kind| kind == "type");
                for (key, item) in map {
                    let screen = screen || SCREEN.contains(&key.as_str());
                    self.within(item, key, (screen, types && key == "text"));
                }
            }
            _ => {}
        }
    }

    fn without<'a>(&self, text: &'a str, screen: bool, typed: bool) -> Cow<'a, str> {
        let places = self.places(text, screen, typed);
        if places.is_empty() {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        for (place, instead) in places {
            out.push_str(&text[from..place.start]);
            out.push_str(instead);
            from = place.end;
        }
        out.push_str(&text[from..]);
        Cow::Owned(out)
    }

    /// Where they stand in `text`, in its order, with what is to stand there.
    fn places(&self, text: &str, screen: bool, typed: bool) -> Vec<(Range<usize>, &str)> {
        let mut places: Vec<(Range<usize>, &str)> = Vec::new();
        for form in &self.forms {
            if screen && form.length < ANYWHERE {
                continue;
            }
            for (from, _) in text.match_indices(&form.text) {
                let place = from..from + form.text.len();
                let free = |(other, _): &(Range<usize>, &str)| {
                    other.end <= place.start || place.end <= other.start
                };
                if whole(text, &place)
                    && places.iter().all(free)
                    && (typed || form.counts_at(text, &place))
                {
                    places.push((place, &form.instead));
                }
            }
        }
        places.sort_by_key(|(place, _)| place.start);
        places
    }
}

impl Form {
    fn of(passwords: &BTreeSet<&str>) -> Vec<Self> {
        let mut forms: Vec<Self> = passwords.iter().flat_map(|one| Self::all(one)).collect();
        forms.sort_by_key(|form| std::cmp::Reverse(form.text.len()));
        forms
    }

    /// As it is, as a `type` line writes it, and each of the two in a JSON string, which may be
    /// in a JSON string itself: a tool's arguments are.
    fn all(password: &str) -> Vec<Self> {
        let length = password.chars().count();
        let of = if length == 1 {
            "character"
        } else {
            "characters"
        };
        let json = |text: &str| {
            let quoted = Value::from(text).to_string();
            quoted[1..quoted.len() - 1].to_string()
        };
        let written = [password.to_string(), ra_commands::escape(password)];
        let texts: BTreeSet<String> = written
            .into_iter()
            .flat_map(|text| {
                let once = json(&text);
                [json(&once), once, text]
            })
            .collect();
        let form = |text| Self {
            text,
            instead: format!("[{length} {of}, a password]"),
            length,
            number: password.bytes().all(|byte| byte.is_ascii_digit()),
        };
        texts.into_iter().map(form).collect()
    }

    /// Whether what stands at `place` is the password and not a short text that is like it.
    fn counts_at(&self, text: &str, place: &Range<usize>) -> bool {
        if self.length >= ANYWHERE {
            return true;
        }
        let from = text[..place.start].rfind('\n').map_or(0, |end| end + 1);
        let to = text[place.end..]
            .find('\n')
            .map_or(text.len(), |end| place.end + end);
        match line(&text[from..to]) {
            Line::Types => true,
            Line::Numbers => false,
            Line::Sentence => {
                self.length >= IN_SENTENCES
                    && !(self.number && beside_a_number(&text[from..to], place.start - from))
            }
        }
    }
}

/// A line as a command, wherever its points are.
fn read(line: &str) -> Result<Option<Command>, ParseError> {
    let space = Space {
        points: Points::Pixels,
        image: [u32::MAX; 2],
        from: [0.0; 2],
    };
    ra_commands::parse(line, &space)
}

fn line(text: &str) -> Line {
    match read(text) {
        Ok(Some(Command::Act(Action::Type { .. }))) => Line::Types,
        Ok(Some(
            Command::Act(_)
            | Command::Numbered { .. }
            | Command::Zoom(_)
            | Command::WaitUntil { .. },
        )) => Line::Numbers,
        _ => Line::Sentence,
    }
}

/// Whether the number at `at` stands beside another one, as in `at 1234, 500`: it is a place.
fn beside_a_number(line: &str, at: usize) -> bool {
    let between = |c: char| c == ' ' || c == ',';
    let number = line[at..].bytes().take_while(u8::is_ascii_digit).count();
    let before = line[..at].trim_end_matches(between);
    let after = line[at + number..].trim_start_matches(between);
    before.len() < at && before.ends_with(|c: char| c.is_ascii_digit())
        || after.len() < line.len() - at - number && after.starts_with(|c: char| c.is_ascii_digit())
}

/// Whether what stands at `place` is no part of a longer word. The `t` of a `\t` before it, as a
/// `type` line writes a Tab, is none. A script without capitals is taken for one that puts no
/// space between words.
fn whole(text: &str, place: &Range<usize>) -> bool {
    let of_a_word =
        |c: char| c.is_ascii_alphanumeric() || c == '_' || c.is_lowercase() || c.is_uppercase();
    let joined =
        |a: Option<char>, b: Option<char>| a.is_some_and(of_a_word) && b.is_some_and(of_a_word);
    let (before, there, after) = (
        &text[..place.start],
        &text[place.clone()],
        &text[place.end..],
    );
    let escape = before.ends_with(['n', 'r', 't']) && before[..before.len() - 1].ends_with('\\');
    (escape || !joined(before.chars().next_back(), there.chars().next()))
        && !joined(there.chars().next_back(), after.chars().next())
}
